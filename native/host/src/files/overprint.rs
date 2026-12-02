//! Thread-scoped KiCad source and Bend-compatible Overprint sidecars.
use crate::{
    api::{Body, Fut, HttpHandler, HttpReply},
    auth::Req,
    hub::Hub,
    plat::fs::{self as platform, OpenOptionsExt},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{io::AsyncReadExt, sync::Semaphore};

#[path = "overprint_broker.rs"]
mod broker;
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

const PCB_LIMIT: u64 = 25 << 20;
const ART_LIMIT: u64 = 20 << 20;
const SCAN_LIMIT: usize = 10_000;
static SLOTS: Semaphore = Semaphore::const_new(4);

#[derive(Debug)]
struct Failure(&'static str, &'static str);
type Result<T> = std::result::Result<T, Failure>;
const BAD: &str = "400 Bad Request";
const FORBIDDEN: &str = "403 Forbidden";
const MISSING: &str = "404 Not Found";
const CONFLICT: &str = "409 Conflict";
const LARGE: &str = "413 Payload Too Large";
const BUSY: Failure = Failure(
    "503 Service Unavailable",
    "Overprint storage is busy. Retry shortly.",
);

fn io_error(error: io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::NotFound => Failure(MISSING, "The board or artwork file is missing."),
        io::ErrorKind::PermissionDenied => Failure(FORBIDDEN, "The hub cannot access this file."),
        _ => Failure(
            "500 Internal Server Error",
            "The hub could not read or write the artwork files.",
        ),
    }
}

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

pub const SDK: Option<(&[u8], &[u8])> = include!(concat!(env!("OUT_DIR"), "/overprint_sdk.rs"));

pub struct Pane;
impl HttpHandler for Pane {
    fn routes(&self) -> &'static [&'static str] { &["/overprint-pane"] }

    fn call<'a>(&'a self, _: &'a Arc<Hub>, req: &'a Req) -> Fut<'a, HttpReply> {
        Box::pin(async move {
            if req.method != "GET" {
                return HttpReply::text("405 Method Not Allowed", "GET only");
            }
            let Some((sdk, notices)) = SDK else {
                return HttpReply::text("404 Not Found", "This Backplane hub has no Overprint SDK.");
            };
            let (mime, body): (&str, &[u8]) = match req.route() {
                "/overprint-pane/" => ("text/html; charset=utf-8", include_bytes!("../../../../assets/overprint/index.html")),
                "/overprint-pane/theme.css" => {
                    let styles = include_str!("../../../../assets/web/style.css");
                    ("text/css; charset=utf-8", styles.split_once("/* A thread's activity").map_or(styles, |(tokens, _)| tokens).as_bytes())
                }
                "/overprint-pane/pane.css" => ("text/css; charset=utf-8", include_bytes!("../../../../assets/overprint/pane.css")),
                "/overprint-pane/pane.js" => ("text/javascript; charset=utf-8", include_bytes!("../../../../assets/overprint/pane.js")),
                "/overprint-pane/source.js" => ("text/javascript; charset=utf-8", include_bytes!("../../../../assets/overprint/source.js")),
                "/overprint-pane/board-sync.js" => ("text/javascript; charset=utf-8", include_bytes!("../../../../assets/overprint/board-sync.js")),
                "/overprint-pane/geometry.js" => ("text/javascript; charset=utf-8", include_bytes!("../../../../assets/overprint/geometry.js")),
                "/overprint-pane/agent.js" => ("text/javascript; charset=utf-8", include_bytes!("../../../../assets/overprint/agent.js")),
                "/overprint-pane/background.js" => ("text/javascript; charset=utf-8", include_bytes!("../../../../assets/overprint/background.js")),
                "/overprint-pane/background.html" => ("text/html; charset=utf-8", include_bytes!("../../../../assets/overprint/background.html")),
                "/overprint-pane/fonts.js" => ("text/javascript; charset=utf-8", include_bytes!("../../../../assets/overprint/fonts.js")),
                "/overprint-pane/editor.js" => ("text/javascript; charset=utf-8", sdk),
                "/overprint-pane/notices.txt" => ("text/plain; charset=utf-8", notices),
                _ => return HttpReply::text("404 Not Found", "Unknown Overprint asset."),
            };
            let mut response = HttpReply::ok(mime, body.to_vec());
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
            if matches!(input["op"].as_str(), Some("connect" | "poll" | "reply" | "disconnect")) {
                let key = match key(hub, &root, input["path"].as_str().unwrap_or("")) { Ok(k) => k, Err(e) => return reply(Err(e)) };
                let result = broker::get().route(&key, &input);
                if input["op"] == "poll" && result.as_ref().is_ok_and(|v| v["command"].is_null()) {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                if input["op"] == "connect" && result.as_ref().is_ok_and(|v|v["reopen"]==true) { tokio::time::sleep(Duration::from_millis(250)).await; }
                return match result { Ok(v) => reply(Ok(v)), Err(e) => HttpReply::ok("application/json", json!({"ok":false,"error":e}).to_string().into_bytes()) };
            }
            if matches!(input["op"].as_str(), Some("discover" | "pair" | "snapshot")) { drop(slot); return reply(sync::operation(hub, &root, &input).await); }
            if input["op"] == "observe" { drop(slot); return reply(observe::observe(hub, &root, &input).await); }
            if input["op"] == "font" { drop(slot); return reply(fonts::serve(hub, &root, &input).await); }
            if input["op"] == "package" { drop(slot); return reply(native::package(hub, &root, &input).await); }
            if input["op"] == "save" && crate::copy::on() { return reply(Err(Failure(FORBIDDEN, crate::copy::HOME_ONLY))); }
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

fn key(hub: &Hub, root: &Path, rel: &str) -> Result<String> {
    let root = platform::canonicalize(Path::new(&super::kicad::canonical::design_root(&root.to_string_lossy()))).map_err(io_error)?;
    let path = checked_file(&root, rel, false)?;
    if !rel.ends_with(".kicad_pcb") { return Err(Failure(BAD, "Choose a KiCad PCB.")); }
    Ok(format!("{}:{}", hub.cfg.home.display(), path.display()))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn visible(name: &str) -> bool {
    super::ops::plain_name(name)
        && !name.chars().any(|c| c.is_control() || c == ':')
        && !name.ends_with([' ', '.'])
        && !super::ops::zip_skip(name)
}

fn checked_file(root: &Path, rel: &str, missing: bool) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        if !visible(part) {
            return Err(Failure(FORBIDDEN, "Invalid board path."));
        }
        path.push(part);
        let leaf = parts.peek().is_none();
        match fs::symlink_metadata(&path) {
            Ok(m) if (leaf && m.is_file()) || (!leaf && m.is_dir()) => {
                let resolved = platform::canonicalize(&path).map_err(io_error)?;
                if !resolved.starts_with(root) {
                    return Err(Failure(FORBIDDEN, "The path leaves this thread's folder."));
                }
            }
            Ok(_) => {
                return Err(Failure(
                    FORBIDDEN,
                    "Overprint opens regular files and folders only.",
                ))
            }
            Err(e) if leaf && missing && e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(e)),
        }
    }
    Ok(path)
}

fn read(path: &Path, limit: u64, missing: bool) -> Result<Option<Vec<u8>>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(platform::O_NOFOLLOW | platform::O_NONBLOCK)
        .open(path);
    let file = match file {
        Ok(file) => file,
        Err(e) if missing && e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(e)),
    };
    let meta = file.metadata().map_err(io_error)?;
    if !meta.is_file() {
        return Err(Failure(FORBIDDEN, "Overprint opens regular files only."));
    }
    if meta.len() > limit {
        return Err(Failure(LARGE, "This file exceeds the supported size."));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > limit {
        return Err(Failure(LARGE, "This file exceeds the supported size."));
    }
    Ok(Some(bytes))
}

fn scan(
    dir: &Path,
    prefix: &str,
    depth: usize,
    remaining: &mut usize,
    boards: &mut Vec<String>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        if *remaining == 0 {
            break;
        }
        *remaining -= 1;
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|n| visible(n)) else {
            continue;
        };
        let Ok(ty) = entry.file_type() else { continue };
        let rel = format!("{prefix}{name}");
        if ty.is_file() && name.ends_with(".kicad_pcb") {
            boards.push(rel);
        } else if ty.is_dir() && depth < 8 && !matches!(name, "dist" | "build" | "target") {
            let _ = scan(
                &entry.path(),
                &format!("{rel}/"),
                depth + 1,
                remaining,
                boards,
            );
        }
    }
    Ok(())
}

struct SaveLock(PathBuf);
impl Drop for SaveLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("artwork"));
        let _ = fs::remove_dir(&self.0);
    }
}

fn operation(root: &Path, input: &Value) -> Result<Value> {
    let design = super::kicad::canonical::design_root(&root.to_string_lossy());
    let root = platform::canonicalize(Path::new(&design)).map_err(io_error)?;
    let op = input["op"].as_str().unwrap_or("");
    if op == "list" {
        let mut boards = Vec::new();
        let mut remaining = SCAN_LIMIT;
        scan(&root, "", 0, &mut remaining, &mut boards).map_err(io_error)?;
        boards.sort();
        return Ok(json!({"ok":true,"boards":boards,"truncated":remaining==0}));
    }
    if !matches!(op, "open" | "save") {
        return Err(Failure(BAD, "Unknown Overprint operation."));
    }
    let rel = input["path"].as_str().unwrap_or("");
    let stem = rel
        .strip_suffix(".kicad_pcb")
        .ok_or(Failure(BAD, "Choose a KiCad PCB."))?;
    let sidecar = format!("{stem}.overprint");
    let pcb = checked_file(&root, rel, false)?;
    let art = checked_file(&root, &sidecar, true)?;
    let source = || {
        read(&checked_file(&root, rel, false)?, PCB_LIMIT, false)?
            .ok_or(Failure(MISSING, "The PCB is missing."))
    };
    let saved = || read(&checked_file(&root, &sidecar, true)?, ART_LIMIT, true);
    if op == "open" {
        let bytes = source()?;
        let hash = digest(&bytes);
        let source =
            String::from_utf8(bytes).map_err(|_| Failure(BAD, "The PCB is not UTF-8 text."))?;
        let previous = saved()?;
        let revision = previous.as_deref().map(digest);
        let document = previous
            .as_deref()
            .map(serde_json::from_slice::<Value>)
            .transpose()
            .map_err(|_| Failure(BAD, "The saved Overprint document is not valid JSON."))?;
        return Ok(
            json!({"ok":true,"path":rel,"file":sidecar,"source":source,"sourceHash":hash,"revision":revision,"document":document}),
        );
    }
    let doc = &input["document"];
    if doc["version"].as_u64() != Some(1)
        || !doc["board"].is_object()
        || !doc["artwork"].is_array()
        || !matches!(doc["side"].as_str(), Some("front" | "back"))
    {
        return Err(Failure(BAD, "Invalid Overprint document."));
    }
    let bytes = serde_json::to_vec(doc).map_err(|_| Failure(BAD, "Invalid Overprint document."))?;
    if bytes.len() as u64 > ART_LIMIT {
        return Err(Failure(LARGE, "Artwork documents are limited to 20 MB."));
    }

    let parent = pcb.parent().expect("validated project file");
    let lock = parent.join(format!(
        "{}.lock",
        art.file_name().unwrap().to_string_lossy()
    ));
    fs::create_dir(&lock).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            Failure(CONFLICT, "Another save is in progress. Retry shortly.")
        } else {
            io_error(e)
        }
    })?;
    let lock = SaveLock(lock);
    let temporary = lock.0.join("artwork");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .map_err(io_error)?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(io_error)?;
    drop(file);
    // Both preconditions are checked under the same lock used by Bend, immediately before replacement.
    if input["sourceHash"].as_str() != Some(digest(&source()?).as_str()) {
        return Err(Failure(
            CONFLICT,
            "The PCB changed. Refresh the board before saving.",
        ));
    }
    let revision = saved()?.as_deref().map(digest);
    if input.get("revision") != Some(&json!(revision)) {
        return Err(Failure(
            CONFLICT,
            "Artwork changed in another session. Download your edits before reopening.",
        ));
    }
    platform::rename(&temporary, &checked_file(&root, &sidecar, true)?).map_err(io_error)?;
    // The rename has committed. Don't report a failed write if this platform cannot flush directories.
    let _ = platform::sync_dir(parent);
    Ok(json!({"ok":true,"file":sidecar,"revision":digest(&bytes)}))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(fs::read(lane.join("board.kicad_pcb")).unwrap(), b"stale code copy");
        fs::remove_file(main.join("board.overprint")).unwrap();
        fs::remove_file(main.join("board.kicad_pcb")).unwrap();
        fs::remove_dir_all(main.join(".backplane")).unwrap();
    }

    #[test]
    fn compare_and_replace_never_touches_the_pcb() {
        let fixture = fixture();
        let root = &fixture.0;
        let pcb = root.join("board.kicad_pcb");
        let sidecar = root.join("board.overprint");
        let board = b"(kicad_pcb)";
        fs::write(&pcb, board).unwrap();
        let open = json!({"op":"open","path":"board.kicad_pcb"});
        let first = operation(root, &open).unwrap();
        assert_eq!(first["revision"], Value::Null);
        let mut save = json!({"op":"save","path":"board.kicad_pcb","sourceHash":first["sourceHash"],
            "revision":null,"document":{"version":1,"board":{},"side":"front","artwork":[]}});
        let saved = operation(root, &save).unwrap();
        let bytes = fs::read(&sidecar).unwrap();
        assert_eq!(fs::read(&pcb).unwrap(), board);
        let second = operation(root, &open).unwrap();
        assert_eq!(second["document"], save["document"]);
        assert_eq!(second["revision"], saved["revision"]);

        save["document"]["side"] = json!("back");
        assert_eq!(operation(root, &save).unwrap_err().0, CONFLICT);
        save["revision"] = saved["revision"].clone();
        fs::write(&pcb, b"(kicad_pcb changed)").unwrap();
        assert_eq!(operation(root, &save).unwrap_err().0, CONFLICT);
        assert_eq!(fs::read(&sidecar).unwrap(), bytes);
        assert_eq!(fs::read(&pcb).unwrap(), b"(kicad_pcb changed)");
        assert!(!root.join("board.overprint.lock").exists());
        fs::remove_file(pcb).unwrap();
        fs::remove_file(sidecar).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn refuses_paths_and_links_outside_the_thread() {
        let root = fixture();
        let other = fixture();
        let pcb = other.0.join("outside.kicad_pcb");
        fs::write(&pcb, b"outside").unwrap();
        let link = root.0.join("link");
        let board_link = root.0.join("linked.kicad_pcb");
        platform::symlink(&other.0, &link).unwrap();
        platform::symlink(&pcb, &board_link).unwrap();
        assert_eq!(
            operation(&root.0, &json!({"op":"list"})).unwrap()["boards"],
            json!([])
        );
        for path in [
            "../outside.kicad_pcb",
            "link/outside.kicad_pcb",
            "linked.kicad_pcb",
            pcb.to_str().unwrap(),
        ] {
            assert_eq!(
                operation(&root.0, &json!({"op":"open","path":path}))
                    .unwrap_err()
                    .0,
                FORBIDDEN
            );
        }
        fs::write(root.0.join("board.kicad_pcb"), b"inside").unwrap();
        platform::symlink(&pcb, &root.0.join("board.overprint")).unwrap();
        assert_eq!(
            operation(&root.0, &json!({"op":"open","path":"board.kicad_pcb"}))
                .unwrap_err()
                .0,
            FORBIDDEN
        );
        for p in [
            link,
            board_link,
            pcb,
            root.0.join("board.overprint"),
            root.0.join("board.kicad_pcb"),
        ] {
            fs::remove_file(p).unwrap();
        }
    }
}
