//! Host-controlled private staging and native KiCad process execution.
use super::{canonical_root, io_error, read, Failure, Result, BAD, FORBIDDEN, PCB_LIMIT};
use crate::{
    hub::Hub,
    plat::fs::{self as platform, DirBuilderExt, OpenOptionsExt},
};
use overprint_backplane::host::{BoxFuture, NativeHost};
use serde_json::Value;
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
static SEQ: AtomicU64 = AtomicU64::new(0);
// This permit follows the blocking process even if its requesting future is cancelled.
static EXPORTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
struct Host<'a>(&'a Arc<Hub>);
impl NativeHost for Host<'_> {
    fn observe<'a>(&'a self, root: &'a Path, input: &'a Value) -> BoxFuture<'a, Result<Value>> {
        Box::pin(super::observe::observe(self.0, root, input))
    }
    fn export<'a>(
        &'a self,
        source: String,
        original: Option<PathBuf>,
        root: &'a Path,
    ) -> BoxFuture<'a, Result<Vec<u8>>> {
        Box::pin(export(self.0, source, original, root))
    }
}
pub(super) async fn package(hub: &Arc<Hub>, root: &Path, input: &Value) -> Result<Value> {
    if crate::copy::on() {
        return Err(Failure(FORBIDDEN, crate::copy::HOME_ONLY));
    }
    overprint_backplane::native::package(&Host(hub), &canonical_root(root)?, input).await
}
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
        for (name, bytes) in overprint_backplane::resources::native_files()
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

async fn export(
    hub: &Arc<Hub>,
    source: String,
    original: Option<PathBuf>,
    root: &Path,
) -> Result<Vec<u8>> {
    let slot = EXPORTS.try_acquire().map_err(|_| {
        Failure(
            "503 Service Unavailable",
            "Two native exports are already running. Retry shortly.",
        )
    })?;
    let home = hub.cfg.home.clone();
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
        .env_remove(overprint_backplane::fonts::KEY_ENV);
    if !runtime.cli.is_empty() {
        cmd.env("SILK_KICAD_CLI", runtime.cli);
    }
    if let Some(original) = original {
        let checked = super::checked_file(
            root,
            original
                .strip_prefix(root)
                .map_err(|_| Failure(BAD, "Native model source leaves this project."))?
                .to_str()
                .ok_or(Failure(BAD, "Invalid model path."))?,
            false,
        )?;
        if checked != original {
            return Err(Failure(BAD, "Native model source changed."));
        }
        cmd.arg(original).arg(root);
    }
    let (ran, temp) = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        (
            crate::proc::probe_output_result(cmd, Duration::from_secs(60)),
            temp,
        )
    })
    .await
    .map_err(|_| Failure("503 Service Unavailable", "Native export stopped."))?;
    if !matches!(ran,Ok(ref o) if o.status.success()) {
        return Err(Failure(
            "503 Service Unavailable",
            "Native export failed. Install KiCad 10 with pcbnew, or set BACKPLANE_KICAD_PYTHON.",
        ));
    }
    let bytes = tokio::task::spawn_blocking(move || {
        let result = read(&output, PCB_LIMIT, false);
        drop(temp);
        result
    })
    .await
    .map_err(|_| Failure("500 Internal Server Error", "Native export stopped."))??
    .ok_or(Failure(BAD, "Native export returned no package."))?;
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staged_snapshot_is_private_and_removed() {
        let home = crate::plat::tmp::dir("silk-native");
        let temp = Temporary::prepare(&home, "synthetic PCB").unwrap();
        let path = temp.0.clone();
        assert_eq!(
            fs::read_to_string(path.join("board.kicad_pcb")).unwrap(),
            "synthetic PCB"
        );
        for (name, bytes) in overprint_backplane::resources::native_files() {
            assert_eq!(fs::read(path.join(name)).unwrap(), *bytes);
        }
        drop(temp);
        assert!(!path.exists());
    }
}
