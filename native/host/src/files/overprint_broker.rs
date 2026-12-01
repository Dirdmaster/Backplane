//! One authority per canonical PCB across threads: a live pane or one background job.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

#[derive(Default)]
struct Slot {
    owner: String,
    seen: Option<Instant>,
    background: bool,
    pending: Option<(Value, oneshot::Sender<Value>)>,
    delivered: bool,
    generation: u64,
}
#[derive(Default)]
pub struct Broker(Mutex<HashMap<String, Slot>>, AtomicU64);
/// Dispatch owns cleanup even if its caller is cancelled. The token outlives slot recreation.
pub struct Dispatch<'a> {
    pub receiver: Option<oneshot::Receiver<Value>>,
    pub ownership: Ownership<'a>,
}
pub struct Ownership<'a> {
    broker: &'a Broker,
    key: String,
    generation: u64,
}
impl Drop for Ownership<'_> {
    fn drop(&mut self) {
        self.broker.finish(&self.key, self.generation);
    }
}
static BROKER: OnceLock<Broker> = OnceLock::new();
pub fn get() -> &'static Broker {
    BROKER.get_or_init(Broker::default)
}
fn fresh(slot: &Slot) -> bool {
    slot.seen
        .is_some_and(|t| t.elapsed() < Duration::from_secs(8))
}
fn expire(slot: &mut Slot) {
    if !fresh(slot) {
        slot.owner.clear();
        slot.pending.take();
        slot.delivered = false;
    }
}
impl Broker {
    pub fn route(&self, key: &str, input: &Value) -> Result<Value, String> {
        let client = input["client"]
            .as_str()
            .filter(|v| !v.is_empty() && v.len() <= 128)
            .ok_or("Invalid editor identity.")?;
        let mut slots = self.0.lock().unwrap();
        slots.retain(|_, s| s.background || fresh(s) || s.pending.is_some());
        let slot = slots.entry(key.into()).or_default();
        expire(slot);
        match input["op"].as_str().unwrap_or("") {
            "connect" => {
                if slot.background {
                    return Ok(json!({"ok":true,"reopen":true}));
                }
                if !slot.owner.is_empty() && slot.owner != client {
                    return Err(
                        "Another editor owns this board. Close it or wait for its lease to expire."
                            .into(),
                    );
                }
                slot.owner = client.into();
                slot.seen = Some(Instant::now());
                Ok(json!({"ok":true}))
            }
            op => {
                if slot.owner != client || !fresh(slot) {
                    return Err("Editor lease expired. Reconnect before editing.".into());
                }
                slot.seen = Some(Instant::now());
                match op {
                    "poll" => {
                        let command = if slot.delivered {
                            Value::Null
                        } else {
                            slot.delivered = true;
                            slot.pending
                                .as_ref()
                                .map(|(v, _)| v.clone())
                                .unwrap_or(Value::Null)
                        };
                        Ok(json!({"ok":true,"command":command}))
                    }
                    "reply" => {
                        let Some((command, _)) = slot.pending.as_ref() else {
                            return Err("This command is no longer pending.".into());
                        };
                        if command["id"] != input["id"]
                            || command["deadline"].as_u64().unwrap_or(0) <= now()
                        {
                            return Err("This command expired. Inspect again.".into());
                        }
                        let (_, tx) = slot.pending.take().unwrap();
                        let _ = tx.send(input["result"].clone());
                        slot.delivered = false;
                        Ok(json!({"ok":true}))
                    }
                    "disconnect" => {
                        slot.owner.clear();
                        slot.seen = None;
                        slot.pending.take();
                        Ok(json!({"ok":true}))
                    }
                    _ => Err("Unknown editor operation.".into()),
                }
            }
        }
    }
    pub fn dispatch(&self, key: &str, command: Value) -> Result<Dispatch<'_>, String> {
        let mut slots = self.0.lock().unwrap();
        let slot = slots.entry(key.into()).or_default();
        expire(slot);
        if slot.background || slot.pending.is_some() {
            return Err("An artwork command is already running. Inspect before retrying.".into());
        }
        let generation = self.1.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        slot.generation = generation;
        let ownership = Ownership {
            broker: self,
            key: key.into(),
            generation,
        };
        if fresh(slot) {
            let (tx, rx) = oneshot::channel();
            slot.pending = Some((command, tx));
            slot.delivered = false;
            Ok(Dispatch {
                receiver: Some(rx),
                ownership,
            })
        } else {
            slot.background = true;
            Ok(Dispatch {
                receiver: None,
                ownership,
            })
        }
    }
    fn finish(&self, key: &str, generation: u64) {
        let mut slots = self.0.lock().unwrap();
        if let Some(s) = slots
            .get_mut(key)
            .filter(|slot| slot.generation == generation)
        {
            s.background = false;
            s.pending.take();
            s.delivered = false;
        }
    }
}
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn exclusive_owner_delivers_once_and_refuses_late_reply() {
        let b = Broker::default();
        let req = |op: &str, c: &str| json!({"op":op,"client":c});
        b.route("board", &req("connect", "one")).unwrap();
        assert!(b.route("board", &req("connect", "two")).is_err());
        let job = b
            .dispatch("board", json!({"id":"a","deadline":now()+1000}))
            .unwrap();
        let rx = job.receiver.unwrap();
        assert!(b.dispatch("board", json!({})).is_err());
        assert_eq!(
            b.route("board", &req("poll", "one")).unwrap()["command"]["id"],
            "a"
        );
        assert!(b.route("board", &req("poll", "one")).unwrap()["command"].is_null());
        b.route(
            "board",
            &json!({"op":"reply","client":"one","id":"a","result":{"ok":true}}),
        )
        .unwrap();
        assert_eq!(rx.await.unwrap()["ok"], true);
        assert!(b
            .route("board", &json!({"op":"reply","client":"one","id":"a"}))
            .is_err());
    }
    #[test]
    fn background_owns_closed_board_and_expired_editor_cannot_reply() {
        let b = Broker::default();
        let background = b.dispatch("board", json!({})).unwrap();
        assert!(background.receiver.is_none());
        assert_eq!(
            b.route("board", &json!({"op":"connect","client":"one"}))
                .unwrap()["reopen"],
            true
        );
        drop(background);
        b.route("board", &json!({"op":"connect","client":"one"}))
            .unwrap();
        b.0.lock().unwrap().get_mut("board").unwrap().seen =
            Some(Instant::now() - Duration::from_secs(9));
        assert!(b
            .route("board", &json!({"op":"reply","client":"one","id":"a"}))
            .is_err());
        assert!(b.dispatch("board", json!({})).unwrap().receiver.is_none());
    }

    #[tokio::test]
    async fn old_cleanup_cannot_cancel_a_new_dispatch() {
        let b = Broker::default();
        b.route("board", &json!({"op":"connect","client":"one"}))
            .unwrap();
        let old = b
            .dispatch("board", json!({"id":"a","deadline":now()+1000}))
            .unwrap();
        b.route(
            "board",
            &json!({"op":"reply","client":"one","id":"a","result":{"ok":true}}),
        )
        .unwrap();
        assert!(old.receiver.unwrap().await.unwrap()["ok"] == true);
        let next = b
            .dispatch("board", json!({"id":"b","deadline":now()+1000}))
            .unwrap();
        drop(old.ownership);
        assert!(
            b.dispatch("board", json!({"id":"c"})).is_err(),
            "cleanup of A must leave B exclusive"
        );
        assert_eq!(
            b.route("board", &json!({"op":"poll","client":"one"}))
                .unwrap()["command"]["id"],
            "b"
        );
        drop(next);
    }
    #[tokio::test]
    async fn old_cleanup_cannot_release_a_recreated_slot() {
        let b = Broker::default();
        b.route("board", &json!({"op":"connect","client":"one"}))
            .unwrap();
        let old = b
            .dispatch("board", json!({"id":"a","deadline":now()+1000}))
            .unwrap();
        b.route(
            "board",
            &json!({"op":"reply","client":"one","id":"a","result":{"ok":true}}),
        )
        .unwrap();
        b.0.lock().unwrap().get_mut("board").unwrap().seen =
            Some(Instant::now() - Duration::from_secs(9));
        b.route("other", &json!({"op":"connect","client":"two"}))
            .unwrap();
        let next = b.dispatch("board", json!({"id":"b"})).unwrap();
        assert!(next.receiver.is_none());
        drop(old);
        assert!(
            b.dispatch("board", json!({"id":"c"})).is_err(),
            "slot recreation must not reuse A's cleanup authority"
        );
        drop(next);
    }
}
