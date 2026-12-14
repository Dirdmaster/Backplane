//! Host-controlled HTTP execution for the packaged font provider.
use super::{key, Failure, Result, FORBIDDEN};
use crate::hub::Hub;
use overprint_backplane::fonts::KEY_ENV;
use overprint_backplane::host::{BoxFuture, FontTransport};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
fn unavailable() -> Failure {
    Failure("503 Service Unavailable", "Google Fonts is unavailable. Check the hub's API key and network connection. Saved text outlines remain available.")
}
struct Transport;
impl FontTransport for Transport {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        key: Option<&'a str>,
        limit: usize,
    ) -> BoxFuture<'a, Result<Vec<u8>>> {
        Box::pin(fetch(url, key, limit))
    }
}
pub async fn serve(hub: &Hub, root: &Path, input: &serde_json::Value) -> Result<serde_json::Value> {
    key(hub, root, input["path"].as_str().unwrap_or(""))?;
    if crate::copy::on() {
        return Err(Failure(FORBIDDEN, crate::copy::HOME_ONLY));
    }
    overprint_backplane::fonts::serve(
        &Transport,
        input["request"].as_str().unwrap_or(""),
        std::env::var(KEY_ENV).ok(),
    )
    .await
}
async fn fetch(url: &str, key: Option<&str>, limit: usize) -> Result<Vec<u8>> {
    // The host grants network access only to the package's documented provider.
    let catalog = url.split('?').next() == Some("https://www.googleapis.com/webfonts/v1/webfonts")
        && !url.contains(['\r', '\n', '#']);
    let font = url.starts_with("https://fonts.gstatic.com/s/")
        && !url.contains(['\r', '\n', '#', '?'])
        && !url.contains("..")
        && url.ends_with(".ttf");
    if (!catalog && !font) || (key.is_some() && !catalog) || limit > 10_000_000 {
        return Err(unavailable());
    }
    let curl = crate::net::tailnet::curl_cli().ok_or_else(unavailable)?;
    // Only the pipe contains the key. It is absent from argv, URLs, files and errors.
    let mut child = crate::proc::tokio_cmd(crate::proc::Kind::Net, curl)
        .env_remove(KEY_ENV)
        .args([
            "--disable",
            "--silent",
            "--show-error",
            "--globoff",
            "--proto",
            "=https",
            "--max-time",
            "10",
            "--max-filesize",
            &limit.to_string(),
            "--write-out",
            "\n%{http_code}",
            "--url",
            url,
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| unavailable())?;
    let mut stdin = child.stdin.take().ok_or_else(unavailable)?;
    let mut stdout = child.stdout.take().ok_or_else(unavailable)?;
    let config = key
        .map(|k| format!("header = \"x-goog-api-key: {k}\"\n"))
        .unwrap_or_default();
    let work = async {
        stdin
            .write_all(config.as_bytes())
            .await
            .map_err(|_| unavailable())?;
        stdin.shutdown().await.map_err(|_| unavailable())?;
        drop(stdin);
        let mut bytes = Vec::new();
        (&mut stdout)
            .take((limit + 5) as u64)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| unavailable())?;
        if bytes.len() > limit + 4 {
            return Err(unavailable());
        }
        if !child.wait().await.map_err(|_| unavailable())?.success() || !bytes.ends_with(b"\n200") {
            return Err(unavailable());
        }
        bytes.truncate(bytes.len() - 4);
        Ok(bytes)
    };
    tokio::time::timeout(Duration::from_secs(12), work)
        .await
        .map_err(|_| unavailable())?
}
