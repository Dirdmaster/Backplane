//! One authority per canonical PCB across threads: a live pane or one background job.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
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
}
#[derive(Default)]
pub struct Broker(Mutex<HashMap<String, Slot>>);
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
    pub fn dispatch(
        &self,
        key: &str,
        command: Value,
    ) -> Result<Option<oneshot::Receiver<Value>>, String> {
        let mut slots = self.0.lock().unwrap();
        let slot = slots.entry(key.into()).or_default();
        expire(slot);
        if slot.background || slot.pending.is_some() {
            return Err("An artwork command is already running. Inspect before retrying.".into());
        }
        if fresh(slot) {
            let (tx, rx) = oneshot::channel();
            slot.pending = Some((command, tx));
            slot.delivered = false;
            Ok(Some(rx))
        } else {
            slot.background = true;
            Ok(None)
        }
    }
    pub fn finish(&self, key: &str) {
        let mut slots = self.0.lock().unwrap();
        if let Some(s) = slots.get_mut(key) {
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
        let rx = b
            .dispatch("board", json!({"id":"a","deadline":now()+1000}))
            .unwrap()
            .unwrap();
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
        assert!(b.dispatch("board", json!({})).unwrap().is_none());
        assert_eq!(
            b.route("board", &json!({"op":"connect","client":"one"}))
                .unwrap()["reopen"],
            true
        );
        b.finish("board");
        b.route("board", &json!({"op":"connect","client":"one"}))
            .unwrap();
        b.0.lock().unwrap().get_mut("board").unwrap().seen =
            Some(Instant::now() - Duration::from_secs(9));
        assert!(b
            .route("board", &json!({"op":"reply","client":"one","id":"a"}))
            .is_err());
        assert!(b.dispatch("board", json!({})).unwrap().is_none());
    }
}
