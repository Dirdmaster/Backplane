//! Read-only native packages from an isolated saved PCB, with pre/post freshness checks.
use super::{digest, io_error, operation, read, Failure, Result, BAD, CONFLICT, LARGE, PCB_LIMIT};
use crate::{
    hub::Hub,
    plat::fs::{self as platform, DirBuilderExt, OpenOptionsExt},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::sync::Semaphore;
static JOBS: Semaphore = Semaphore::const_new(2);
static SEQ: AtomicU64 = AtomicU64::new(0);
const FILES: &[(&str, &[u8])] = &[
    (
        "compat.py",
        include_bytes!("../../../../assets/overprint/native/compat.py"),
    ),
    (
        "secure_models.py",
        include_bytes!("../../../../assets/overprint/native/secure_models.py"),
    ),
    (
        "export.py",
        include_bytes!("../../../../assets/overprint/native/export.py"),
    ),
    (
        "exporter.py",
        include_bytes!("../../../../assets/overprint/native/exporter.py"),
    ),
    (
        "fabrication.py",
        include_bytes!("../../../../assets/overprint/native/fabrication.py"),
    ),
    (
        "models.py",
        include_bytes!("../../../../assets/overprint/native/models.py"),
    ),
];
struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Temporary {
    fn prepare(home: &Path, source: &str) -> Result<Self> {
        let parent = home.join("cache/overprint");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&parent)
            .map_err(io_error)?;
        let mut nonce = [0u8; 16];
        platform::random(&mut nonce).map_err(io_error)?;
        let path = parent.join(format!(
            "export-{}-{}",
            hex::encode(nonce),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(io_error)?;
        let temp = Self(path);
        for (name, bytes) in FILES
            .iter()
            .copied()
            .chain(std::iter::once(("board.kicad_pcb", source.as_bytes())))
        {
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(temp.0.join(name))
                .map_err(io_error)?;
            file.write_all(bytes).map_err(io_error)?;
        }
        Ok(temp)
    }
}
pub(super) async fn opened(root: &Path, input: &Value) -> Result<Value> {
    let root = root.to_owned();
    let input = json!({"op":"open","path":input["path"]});
    tokio::task::spawn_blocking(move || operation(&root, &input))
        .await
        .map_err(|_| Failure("500 Internal Server Error", "Artwork storage stopped."))?
}
pub(super) fn fresh(before: &Value, expected: &Value) -> Result<()> {
    if before["sourceHash"] != expected["sourceHash"] || before["revision"] != expected["revision"]
    {
        return Err(Failure(
            CONFLICT,
            "Board or saved artwork changed. Refresh or reopen before continuing.",
        ));
    }
    Ok(())
}
fn python() -> PathBuf {
    if let Some(path) = std::env::var_os("BACKPLANE_KICAD_PYTHON").filter(|s| !s.is_empty()) {
        return path.into();
    }
    #[cfg(target_os = "macos")]
    {
        let p=PathBuf::from("/Applications/KiCad/KiCad.app/Contents/Frameworks/Python.framework/Versions/Current/bin/python3");
        if p.is_file() {
            return p;
        }
    }
    #[cfg(windows)]
    {
        let p = PathBuf::from(r"C:\Program Files\KiCad\10.0\bin\python.exe");
        if p.is_file() {
            return p;
        }
    }
    "python3".into()
}
pub(super) async fn package(hub: &Arc<Hub>, root: &Path, input: &Value) -> Result<Value> {
    if crate::copy::on() {
        return Err(Failure("403 Forbidden", crate::copy::HOME_ONLY));
    }
    let _slot = JOBS.try_acquire().map_err(|_| {
        Failure(
            "503 Service Unavailable",
            "Two native exports are already running. Retry shortly.",
        )
    })?;
    let before = opened(root, input).await?;
    fresh(&before, input)?;
    let home = hub.cfg.home.clone();
    let live = if input["geometryHash"].is_string() {
        let snapshot = super::observe::observe(hub, root, &json!({"path":input["path"]})).await?;
        if snapshot["mode"] != "ipc" || snapshot["geometryHash"] != input["geometryHash"] {
            return Err(Failure(
                CONFLICT,
                "The live KiCad board changed. Wait for Silk to sync before exporting.",
            ));
        }
        Some(snapshot)
    } else {
        None
    };
    let source = live.as_ref().unwrap_or(&before)["source"]
        .as_str()
        .ok_or(Failure(BAD, "The PCB source is unavailable."))?
        .to_string();
    let temp = tokio::task::spawn_blocking(move || Temporary::prepare(&home, &source))
        .await
        .map_err(|_| {
            Failure(
                "500 Internal Server Error",
                "Could not prepare native export.",
            )
        })??;
    let runtime = super::super::kicad::ipc::runtime(hub).await;
    let output = temp.0.join("board.overprint-board");
    let mut cmd = crate::proc::std_cmd(crate::proc::Kind::Local, python());
    cmd.arg(temp.0.join("export.py"))
        .arg(temp.0.join("board.kicad_pcb"))
        .arg(&output)
        .current_dir(&temp.0)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("BACKPLANE_GOOGLE_FONTS_API_KEY");
    if !runtime.cli.is_empty() {
        cmd.env("SILK_KICAD_CLI", runtime.cli);
    }
    if input["models"] == true {
        let design = super::super::kicad::canonical::design_root(&root.to_string_lossy());
        let original = super::checked_file(
            Path::new(&design),
            input["path"].as_str().unwrap_or(""),
            false,
        )?;
        cmd.arg(original).arg(design);
    }
    let (ran, temp) = tokio::task::spawn_blocking(move || {
        let _slot = _slot;
        let ran = crate::proc::probe_output_result(cmd, Duration::from_secs(60));
        (ran, temp)
    })
    .await
    .map_err(|_| Failure("503 Service Unavailable", "Native export stopped."))?;
    if !matches!(ran,Ok(ref o) if o.status.success()) {
        return Err(Failure(
            "503 Service Unavailable",
            "Native export failed. Install KiCad 10 with pcbnew, or set BACKPLANE_KICAD_PYTHON.",
        ));
    }
    let bytes = tokio::task::spawn_blocking(move || read(&output, PCB_LIMIT, false))
        .await
        .map_err(|_| Failure("500 Internal Server Error", "Native export stopped."))??
        .ok_or(Failure(BAD, "Native export returned no package."))?;
    if bytes.len() > 25_000_000 || !bytes.starts_with(b"PK\x03\x04") {
        return Err(Failure(
            LARGE,
            "KiCad returned an invalid or oversized package.",
        ));
    }
    fresh(&opened(root, input).await?, &before)?;
    if let Some(snapshot) = live {
        let after = super::observe::observe(hub, root, &json!({"path":input["path"]})).await?;
        if after["mode"] != snapshot["mode"] || after["geometryHash"] != snapshot["geometryHash"] {
            return Err(Failure(
                CONFLICT,
                "KiCad changed during export. Sync and export again.",
            ));
        }
    }
    Ok(
        json!({"ok":true,"package":STANDARD.encode(&bytes),"sha256":digest(&bytes),"sourceHash":before["sourceHash"],"revision":before["revision"]}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn freshness_covers_both_source_and_artwork() {
        let a = json!({"sourceHash":"pcb1","revision":"art1"});
        assert!(fresh(&a, &a).is_ok());
        assert!(fresh(&a, &json!({"sourceHash":"pcb2","revision":"art1"})).is_err());
        assert!(fresh(&a, &json!({"sourceHash":"pcb1","revision":"art2"})).is_err());
    }
    #[test]
    fn staged_snapshot_is_private_and_removed() {
        let home = crate::plat::tmp::dir("silk-native");
        let temp = Temporary::prepare(&home, "synthetic PCB").unwrap();
        let path = temp.0.clone();
        assert_eq!(
            fs::read_to_string(path.join("board.kicad_pcb")).unwrap(),
            "synthetic PCB"
        );
        let manifest: Value = serde_json::from_str(include_str!(
            "../../../../assets/overprint/native/manifest.json"
        ))
        .unwrap();
        for (name, bytes) in FILES {
            assert_eq!(digest(bytes), manifest[*name]);
        }
        drop(temp);
        assert!(!path.exists());
    }
}
