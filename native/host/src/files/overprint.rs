//! Thread-scoped KiCad source and Bend-compatible Overprint sidecars.
use crate::{
    api::{Body, Fut, HttpHandler, HttpReply},
    auth::Req,
    hub::Hub,
    plat::fs::{self as platform},
};
use overprint_backplane::storage::{checked_file, digest, io_error, read, ART_LIMIT, PCB_LIMIT};
use overprint_backplane::{broker, Failure, Result, BAD, CONFLICT, FORBIDDEN, LARGE, MISSING};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::{io::AsyncReadExt, sync::Semaphore};

#[path = "overprint_fonts.rs"]
mod fonts;
#[path = "overprint_native.rs"]
mod native;
#[path = "overprint_observe.rs"]
mod observe;
#[path = "overprint_sync.rs"]
mod sync;
#[path = "overprint_tools.rs"]
pub mod tools;
static SLOTS: Semaphore = Semaphore::const_new(4);
const BUSY: Failure = Failure(
    "503 Service Unavailable",
    "Overprint storage is busy. Retry shortly.",
);

fn reply(result: Result<Value>) -> HttpReply {
    let (status, value) = match result {
        Ok(v) => ("200 OK", v),
        Err(Failure(status, message)) => (status, json!({"ok":false,"error":message})),
    };
    HttpReply {
        status,
        ctype: "application/json; charset=utf-8".into(),
        extra: "Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n".into(),
        body: value.to_string().into_bytes(),
    }
}

pub const HOST_PROTOCOL: u32 = 1;
pub const SDK: Option<(&[u8], &[u8])> = Some(overprint_backplane::resources::SDK);

pub struct Pane;
impl HttpHandler for Pane {
    fn routes(&self) -> &'static [&'static str] {
        &["/overprint-pane"]
    }
    fn call<'a>(&'a self, _: &'a Arc<Hub>, req: &'a Req) -> Fut<'a, HttpReply> {
        Box::pin(async move {
            if req.method != "GET" {
                return HttpReply::text("405 Method Not Allowed", "GET only");
            }
            if let Err(error) = overprint_backplane::resources::check_host_protocol(HOST_PROTOCOL) {
                return reply(Err(error));
            }
            let (mime, bytes) = if req.route() == "/overprint-pane/theme.css" {
                let styles = include_str!("../../../../assets/web/style.css");
                (
                    "text/css; charset=utf-8",
                    styles
                        .split_once("/* A thread's activity")
                        .map_or(styles, |(tokens, _)| tokens)
                        .as_bytes(),
                )
            } else if let Some(asset) = overprint_backplane::resources::asset(req.route()) {
                (asset.content_type, asset.body)
            } else {
                return HttpReply::text("404 Not Found", "Unknown Overprint asset.");
            };
            let mut response = HttpReply::ok(mime, bytes.to_vec());
            response.extra = concat!(
                "Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n",
                "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; ",
                "img-src 'self' data: blob:; font-src 'self' data: blob:; connect-src 'self'; worker-src 'self' blob:; ",
                "base-uri 'none'; frame-ancestors 'self'; form-action 'none'\r\n"
            ).into();
            response
        })
    }
}

pub struct Routes;
impl HttpHandler for Routes {
    fn routes(&self) -> &'static [&'static str] {
        &["/overprint"]
    }
    fn takes_body(&self) -> bool {
        true
    }
    fn call<'a>(&'a self, _: &'a Arc<Hub>, _: &'a Req) -> Fut<'a, HttpReply> {
        Box::pin(async { HttpReply::text("405 Method Not Allowed", "POST only") })
    }
    fn call_body<'a>(
        &'a self,
        hub: &'a Arc<Hub>,
        req: &'a Req,
        mut body: Body<'a>,
    ) -> Fut<'a, HttpReply> {
        Box::pin(async move {
            if let Err(error) = overprint_backplane::resources::check_host_protocol(HOST_PROTOCOL) {
                return reply(Err(error));
            }
            if req.route() != "/overprint" {
                return reply(Err(Failure(MISSING, "Unknown Overprint route.")));
            }
            if body.len > ART_LIMIT + 8192 {
                return reply(Err(Failure(
                    LARGE,
                    "Artwork documents are limited to 20 MB.",
                )));
            }
            if !req
                .header("content-type")
                .split(';')
                .next()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
            {
                return reply(Err(Failure(
                    "415 Unsupported Media Type",
                    "Send an application/json request.",
                )));
            }
            let Ok(slot) = SLOTS.try_acquire() else {
                return reply(Err(BUSY));
            };
            let mut bytes = Vec::new();
            let read = tokio::time::timeout(Duration::from_secs(20), async {
                body.proceed().await?;
                body.read_to_end(&mut bytes).await
            })
            .await;
            if !matches!(read, Ok(Ok(n)) if n as u64 == body.len) {
                return reply(Err(Failure(BAD, "Incomplete Overprint request.")));
            }
            // Parse once, off the async I/O runtime. Keep the slot through the blocking work.
            let parsed =
                tokio::task::spawn_blocking(move || serde_json::from_slice::<Value>(&bytes)).await;
            let Ok(Ok(input)) = parsed else {
                return reply(Err(Failure(BAD, "Invalid Overprint request.")));
            };
            let thread = input["thread"].as_str().unwrap_or("");
            if !hub
                .model()
                .await
                .threads
                .get(thread)
                .is_some_and(|t| !t.deleted)
            {
                return reply(Err(Failure(MISSING, "Choose a local project thread.")));
            }
            let Some(root) = super::root_of(hub, thread)
                .await
                .filter(|p| p.is_absolute())
            else {
                return reply(Err(Failure(MISSING, "This thread has no project folder.")));
            };
            if matches!(
                input["op"].as_str(),
                Some("connect" | "poll" | "reply" | "disconnect")
            ) {
                let key = match key(hub, &root, input["path"].as_str().unwrap_or("")) {
                    Ok(k) => k,
                    Err(e) => return reply(Err(e)),
                };
                let result = broker::get().route(&key, &input);
                if input["op"] == "poll" && result.as_ref().is_ok_and(|v| v["command"].is_null()) {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                if input["op"] == "connect" && result.as_ref().is_ok_and(|v| v["reopen"] == true) {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                return match result {
                    Ok(v) => reply(Ok(v)),
                    Err(e) => HttpReply::ok(
                        "application/json",
                        json!({"ok":false,"error":e}).to_string().into_bytes(),
                    ),
                };
            }
            if matches!(input["op"].as_str(), Some("discover" | "pair" | "snapshot")) {
                drop(slot);
                return reply(sync::operation(hub, &root, &input).await);
            }
            if input["op"] == "observe" {
                drop(slot);
                return reply(observe::observe(hub, &root, &input).await);
            }
            if input["op"] == "font" {
                drop(slot);
                return reply(fonts::serve(hub, &root, &input).await);
            }
            if input["op"] == "package" {
                drop(slot);
                return reply(native::package(hub, &root, &input).await);
            }
            if input["op"] == "save" && crate::copy::on() {
                return reply(Err(Failure(FORBIDDEN, crate::copy::HOME_ONLY)));
            }
            tokio::task::spawn_blocking(move || {
                let _slot = slot;
                reply(operation(&root, &input))
            })
            .await
            .unwrap_or_else(|_| {
                reply(Err(Failure(
                    "500 Internal Server Error",
                    "Overprint storage stopped.",
                )))
            })
        })
    }
}

fn canonical_root(root: &Path) -> Result<std::path::PathBuf> {
    platform::canonicalize(Path::new(&super::kicad::canonical::design_root(
        &root.to_string_lossy(),
    )))
    .map_err(io_error)
}
fn key(hub: &Hub, root: &Path, rel: &str) -> Result<String> {
    overprint_backplane::storage::key(&hub.cfg.home, &canonical_root(root)?, rel)
}
fn operation(root: &Path, input: &Value) -> Result<Value> {
    overprint_backplane::storage::operation(&canonical_root(root)?, input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct SaveLock(std::path::PathBuf);
    impl Drop for SaveLock {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> SaveLock {
        let mut nonce = [0; 8];
        platform::random(&mut nonce).unwrap();
        let root =
            std::env::temp_dir().join(format!("bp-overprint-{:x}", u64::from_ne_bytes(nonce)));
        fs::create_dir(&root).unwrap();
        SaveLock(root)
    }

    #[test]
    fn hardware_worktree_uses_the_canonical_board_and_sidecar() {
        let fixture = fixture();
        let main = &fixture.0;
        let lane = main.join(".backplane/worktrees/code-lane");
        fs::create_dir_all(&lane).unwrap();
        fs::write(main.join("board.kicad_pcb"), b"canonical board").unwrap();
        fs::write(lane.join("board.kicad_pcb"), b"stale code copy").unwrap();
        let opened = operation(&lane, &json!({"op":"open","path":"board.kicad_pcb"})).unwrap();
        assert_eq!(opened["source"], "canonical board");
        let saved = operation(&lane, &json!({"op":"save","path":"board.kicad_pcb", "sourceHash":opened["sourceHash"], "revision":null,
            "document":{"version":1,"board":{},"side":"front","artwork":[]}})).unwrap();
        assert_eq!(saved["ok"], true);
        assert!(main.join("board.overprint").exists());
        assert!(!lane.join("board.overprint").exists());
        assert_eq!(
            fs::read(lane.join("board.kicad_pcb")).unwrap(),
            b"stale code copy"
        );
        fs::remove_file(main.join("board.overprint")).unwrap();
        fs::remove_file(main.join("board.kicad_pcb")).unwrap();
        fs::remove_dir_all(main.join(".backplane")).unwrap();
    }
}
