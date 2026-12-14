//! Bounded host-local plugin transport for the packaged sync protocol.
use super::{canonical_root, key, Failure, Result, BAD, FORBIDDEN};
use crate::hub::Hub;
use overprint_backplane::host::{BoxFuture, PluginResponse, PluginTransport};
use serde_json::Value;
use std::{collections::HashMap, path::Path, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
fn error() -> Failure {
    Failure(
        "503 Service Unavailable",
        "KiCad sync is unavailable. Open the PCB and enable Overprint sync in KiCad.",
    )
}
struct Transport;
impl PluginTransport for Transport {
    fn call<'a>(
        &'a self,
        port: u16,
        origin: &'a str,
        token: &'a str,
        method: &'a str,
        path: &'a str,
        limit: usize,
    ) -> BoxFuture<'a, Result<PluginResponse>> {
        Box::pin(async move {
            if !(43190..43200).contains(&port)
                || !["GET", "POST"].contains(&method)
                || !["/v1/discover", "/v1/pair", "/v1/status", "/v1/snapshot"].contains(&path)
                || origin.contains(['\r', '\n'])
                || token.contains(['\r', '\n'])
                || limit > 25_000_000
            {
                return Err(Failure(BAD, "Invalid KiCad plugin request."));
            }
            call(port, origin, token, method, path, limit).await
        })
    }
}
pub(super) async fn operation(hub: &Hub, root: &Path, input: &Value) -> Result<Value> {
    if crate::copy::on() {
        return Err(Failure(FORBIDDEN, crate::copy::HOME_ONLY));
    }
    key(hub, root, input["path"].as_str().unwrap_or(""))?;
    overprint_backplane::sync::operation(
        &hub.cfg.home,
        &origin(hub)?,
        &canonical_root(root)?,
        input,
        &Transport,
    )
    .await
}
fn origin(hub: &Hub) -> Result<String> {
    let port = hub
        .cfg
        .listen
        .rsplit(':')
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(error)?;
    Ok(format!("http://127.0.0.1:{port}"))
}
async fn call(
    port: u16,
    origin: &str,
    token: &str,
    method: &str,
    path: &str,
    limit: usize,
) -> Result<PluginResponse> {
    let work = async {
        let mut socket = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|_| error())?;
        let auth = if token.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {token}\r\n")
        };
        let request=format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nX-Overprint-Pairing: 1\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n");
        socket
            .write_all(request.as_bytes())
            .await
            .map_err(|_| error())?;
        let mut bytes = Vec::new();
        let end;
        loop {
            let mut chunk = [0; 4096];
            let n = socket.read(&mut chunk).await.map_err(|_| error())?;
            if n == 0 {
                return Err(error());
            }
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                end = at + 4;
                break;
            }
            if bytes.len() > 16384 {
                return Err(error());
            }
        }
        if end > 16384 {
            return Err(error());
        }
        let header = std::str::from_utf8(&bytes[..end]).map_err(|_| error())?;
        let mut lines = header.split("\r\n");
        let status = lines
            .next()
            .and_then(|s| s.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .ok_or_else(error)?;
        let mut headers = HashMap::new();
        for line in lines.filter(|s| !s.is_empty()) {
            let (name, value) = line.split_once(':').ok_or_else(error)?;
            let name = name.to_ascii_lowercase();
            if headers.insert(name, value.trim().to_string()).is_some() {
                return Err(error());
            }
        }
        if headers.contains_key("transfer-encoding") {
            return Err(error());
        }
        let length = headers
            .get("content-length")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| *n <= limit)
            .ok_or_else(error)?;
        let mut body = bytes.split_off(end);
        if body.len() > length {
            return Err(error());
        }
        let got = body.len();
        body.resize(length, 0);
        socket
            .read_exact(&mut body[got..])
            .await
            .map_err(|_| error())?;
        Ok(PluginResponse {
            status,
            headers,
            body,
        })
    };
    tokio::time::timeout(Duration::from_secs(80), work)
        .await
        .map_err(|_| error())?
}
