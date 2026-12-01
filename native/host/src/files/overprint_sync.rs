//! Hub-side proxy for the KiCad plugin v3 discovery and explicit native approval.
//! Phones never contact their own loopback, and pairing credentials stay on the hub.
use super::{digest, key, native, Failure, Result, BAD, CONFLICT, FORBIDDEN};
use crate::hub::Hub;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
static SYNCS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
const LIMIT: usize = 25_000_000;
#[derive(Clone)]
struct Pair {
    port: u16,
    token: String,
    origin: String,
    board_id: String,
    name: String,
    until: Instant,
}
static PAIRS: OnceLock<Mutex<HashMap<String, Pair>>> = OnceLock::new();
fn pairs() -> &'static Mutex<HashMap<String, Pair>> {
    PAIRS.get_or_init(Default::default)
}
fn error() -> Failure {
    Failure(
        "503 Service Unavailable",
        "KiCad sync is unavailable. Open the PCB and enable Overprint sync in KiCad.",
    )
}
struct Response {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}
async fn call(
    port: u16,
    origin: &str,
    token: &str,
    method: &str,
    path: &str,
    limit: usize,
) -> Result<Response> {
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
        Ok(Response {
            status,
            headers,
            body,
        })
    };
    tokio::time::timeout(Duration::from_secs(80), work)
        .await
        .map_err(|_| error())?
}
fn json_response(response: Response) -> Result<Value> {
    if response.status != 200 {
        return Err(Failure(CONFLICT,"KiCad declined or expired this connection. Approve the connection in KiCad and try again."));
    }
    serde_json::from_slice(&response.body).map_err(|_| error())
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
fn port(input: &Value) -> Result<u16> {
    input["port"]
        .as_u64()
        .filter(|p| (43190..43200).contains(p))
        .map(|p| p as u16)
        .ok_or(Failure(BAD, "Choose a discovered KiCad connection."))
}
fn board_name(path: &str) -> &str {
    path.rsplit('/')
        .next()
        .unwrap_or("")
        .strip_suffix(".kicad_pcb")
        .unwrap_or("")
}
fn validate_status(status: &Value, selected: &Pair) -> Result<()> {
    if status["version"] != 1
        || status["boardId"] != selected.board_id
        || status["boardName"] != selected.name
        || selected.until <= Instant::now()
    {
        return Err(Failure(
            CONFLICT,
            "The selected KiCad board changed or its session expired. Pair again.",
        ));
    }
    Ok(())
}
pub(super) async fn operation(hub: &Hub, root: &Path, input: &Value) -> Result<Value> {
    if crate::copy::on() {
        return Err(Failure(FORBIDDEN, crate::copy::HOME_ONLY));
    }
    let _slot = SYNCS.try_acquire().map_err(|_| {
        Failure(
            "503 Service Unavailable",
            "KiCad sync is busy. Retry shortly.",
        )
    })?;
    let path = input["path"].as_str().unwrap_or("");
    let k = key(hub, root, path)?;
    let origin = origin(hub)?;
    if input["op"] == "discover" {
        let mut pending = tokio::task::JoinSet::new();
        for port in 43190..43200 {
            let origin = origin.clone();
            pending.spawn(async move {let response=tokio::time::timeout(Duration::from_secs(2),call(port,&origin,"","GET","/v1/discover",16384)).await.ok()?.ok()?;let v=json_response(response).ok()?; (v["service"]=="overprint-sync" && v["version"]==3).then(||json!({"port":port,"requiresApproval":v["requiresApproval"],"boardName":v["boardName"]}))});
        }
        let mut boards = vec![];
        while let Some(result) = pending.join_next().await {
            if let Ok(Some(board)) = result {
                boards.push(board);
            }
        }
        boards.sort_by_key(|v| v["port"].as_u64());
        return Ok(json!({"ok":true,"connections":boards}));
    }
    let before = native::opened(root, input).await?;
    native::fresh(&before, input)?;
    if input["op"] == "pair" {
        let port = port(input)?;
        let discovered =
            json_response(call(port, &origin, "", "GET", "/v1/discover", 16384).await?)?;
        if discovered["service"] != "overprint-sync" || discovered["version"] != 3 {
            return Err(error());
        }
        let paired = json_response(call(port, &origin, "", "POST", "/v1/pair", 16384).await?)?;
        let token = paired["token"]
            .as_str()
            .filter(|s| {
                s.len() >= 20
                    && s.len() <= 256
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            .ok_or_else(error)?;
        if paired["version"] != 1
            || paired["origin"] != origin
            || paired["url"] != format!("http://127.0.0.1:{port}")
        {
            return Err(error());
        }
        let status = json_response(call(port, &origin, token, "GET", "/v1/status", 16384).await?)?;
        let name = board_name(path);
        let id = status["boardId"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .ok_or_else(error)?;
        if status["version"] != 1 || status["boardName"] != name {
            return Err(Failure(CONFLICT,"The PCB selected in KiCad does not match this board. Open the matching PCB and pair again."));
        }
        let pair = Pair {
            port,
            token: token.into(),
            origin,
            board_id: id.into(),
            name: name.into(),
            until: Instant::now() + Duration::from_secs(30 * 60),
        };
        native::fresh(&native::opened(root, input).await?, &before)?;
        let mut saved = pairs().lock().unwrap();
        saved.retain(|_, p| p.until > Instant::now());
        saved.insert(k, pair);
        return Ok(
            json!({"ok":true,"boardId":id,"boardName":name,"expiresAt":status["expiresAt"]}),
        );
    }
    if input["op"] != "snapshot" {
        return Err(Failure(BAD, "Unknown KiCad sync operation."));
    }
    let selected = pairs().lock().unwrap().get(&k).cloned().ok_or(Failure(
        CONFLICT,
        "Pair this board with KiCad before syncing.",
    ))?;
    let status = json_response(
        call(
            selected.port,
            &selected.origin,
            &selected.token,
            "GET",
            "/v1/status",
            16384,
        )
        .await?,
    )?;
    validate_status(&status, &selected)?;
    let response = call(
        selected.port,
        &selected.origin,
        &selected.token,
        "POST",
        "/v1/snapshot",
        LIMIT,
    )
    .await?;
    if response.status != 200
        || response.headers.get("x-overprint-board-id") != Some(&selected.board_id)
        || response.headers.get("x-overprint-sha256") != Some(&digest(&response.body))
        || !response.body.starts_with(b"PK\x03\x04")
    {
        return Err(Failure(
            CONFLICT,
            "KiCad returned an invalid snapshot. Sync again.",
        ));
    }
    let status = json_response(
        call(
            selected.port,
            &selected.origin,
            &selected.token,
            "GET",
            "/v1/status",
            16384,
        )
        .await?,
    )?;
    validate_status(&status, &selected)?;
    native::fresh(&native::opened(root, input).await?, &before)?;
    Ok(
        json!({"ok":true,"package":STANDARD.encode(response.body),"source":{"boardId":selected.board_id,"boardName":selected.name,"expiresAt":status["expiresAt"]}}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_ports_and_selected_board_are_fixed() {
        for n in [0, 80, 43189, 43200, 65535] {
            assert!(port(&json!({"port":n})).is_err());
        }
        assert_eq!(port(&json!({"port":43190})).unwrap(), 43190);
        let pair = Pair {
            port: 43190,
            token: "private".into(),
            origin: "http://127.0.0.1:3799".into(),
            board_id: "a".into(),
            name: "board".into(),
            until: Instant::now() + Duration::from_secs(1),
        };
        assert!(validate_status(
            &json!({"version":1,"boardId":"a","boardName":"board"}),
            &pair
        )
        .is_ok());
        assert!(validate_status(
            &json!({"version":1,"boardId":"b","boardName":"board"}),
            &pair
        )
        .is_err());
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    #[tokio::test]
    async fn plugin_transport_sends_bootstrap_header_and_bounds_content_length() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        let responder = tokio::spawn(async move {
            for i in 0..2 {
                let (mut socket, _) = server.accept().await.unwrap();
                let mut request = vec![];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    let mut b = [0; 1024];
                    let n = socket.read(&mut b).await.unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&b[..n]);
                }
                let request = String::from_utf8(request).unwrap();
                assert!(request.contains("Origin: http://127.0.0.1:3799\r\n"));
                assert!(request.contains("X-Overprint-Pairing: 1\r\n"));
                let response = if i == 0 {
                    "HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\n{}"
                } else {
                    "HTTP/1.0 200 OK\r\nContent-Length: 99999999\r\n\r\n"
                };
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        assert_eq!(
            json_response(
                call(
                    port,
                    "http://127.0.0.1:3799",
                    "",
                    "GET",
                    "/v1/discover",
                    16384
                )
                .await
                .unwrap()
            )
            .unwrap(),
            json!({})
        );
        assert!(call(
            port,
            "http://127.0.0.1:3799",
            "",
            "GET",
            "/v1/discover",
            16384
        )
        .await
        .is_err());
        responder.await.unwrap();
    }
}

#[cfg(test)]
mod flow_tests {
    use super::*;
    #[tokio::test]
    async fn v3_pairing_and_snapshot_keep_credentials_on_hub_and_reject_mid_sync_changes() {
        let home = crate::plat::tmp::dir("silk-sync-home");
        let root = crate::plat::tmp::dir("silk-sync-board");
        std::fs::write(root.join("board.kicad_pcb"), "(kicad_pcb)").unwrap();
        let hub = Hub::start(
            crate::hub::Cfg {
                home: home.to_path_buf(),
                version: "test".into(),
                commit: "test".into(),
                listen: "127.0.0.1:3799".into(),
                os: "test".into(),
                arch: "test".into(),
            },
            std::sync::Arc::new(crate::presenter::Canned { reply: json!({}) }),
        )
        .await
        .unwrap();
        let mut listener = None;
        for port in (43190..43200).rev() {
            if let Ok(server) =
                tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await
            {
                listener = Some(server);
                break;
            }
        }
        let server = listener.expect("one free plugin discovery port");
        let port = server.local_addr().unwrap().port();
        let path = root.join("board.kicad_pcb");
        let responder = tokio::spawn(async move {
            let mut snapshots = 0;
            loop {
                let (mut socket, _) = server.accept().await.unwrap();
                let mut bytes = vec![];
                while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
                    let mut b = [0; 1024];
                    let n = socket.read(&mut b).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&b[..n]);
                }
                let request = String::from_utf8(bytes).unwrap();
                assert!(request.contains("X-Overprint-Pairing: 1\r\n"));
                let route = request.split_whitespace().nth(1).unwrap();
                let mut extra = String::new();
                let body=match route {
                    "/v1/discover"=>json!({"service":"overprint-sync","version":3,"requiresApproval":true}).to_string().into_bytes(),
                    "/v1/pair"=>json!({"version":1,"url":format!("http://127.0.0.1:{port}"),"origin":"http://127.0.0.1:3799","token":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}).to_string().into_bytes(),
                    "/v1/status"=> {assert!(request.contains("Authorization: Bearer AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\r\n"));json!({"version":1,"boardId":"selected","boardName":"board","expiresAt":"2099-01-01T00:00:00Z"}).to_string().into_bytes()},
                    "/v1/snapshot"=> {snapshots+=1;if snapshots==2{std::fs::write(&path,"(kicad_pcb changed)").unwrap();}let body=b"PK\x03\x04synthetic snapshot".to_vec();extra=format!("X-Overprint-Board-Id: selected\r\nX-Overprint-Sha256: {}\r\n",digest(&body));body},
                    _=>panic!("unexpected plugin route")
                };
                socket
                    .write_all(
                        format!(
                            "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n{extra}\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        let listed = operation(
            &hub,
            &root,
            &json!({"op":"discover","path":"board.kicad_pcb"}),
        )
        .await
        .unwrap();
        assert!(listed["connections"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["port"] == port));
        let mut input = native::opened(&root, &json!({"path":"board.kicad_pcb"}))
            .await
            .unwrap();
        input["op"] = json!("pair");
        input["port"] = json!(port);
        let paired = operation(&hub, &root, &input).await.unwrap();
        assert_eq!(paired["boardId"], "selected");
        assert!(paired.get("token").is_none());
        input["op"] = json!("snapshot");
        let snapshot = operation(&hub, &root, &input).await.unwrap();
        assert_eq!(snapshot["source"]["boardId"], "selected");
        assert!(snapshot.get("token").is_none());
        assert!(!root.join("board.overprint").exists());
        assert_eq!(
            operation(&hub, &root, &input).await.unwrap_err().0,
            CONFLICT
        );
        responder.abort();
        pairs()
            .lock()
            .unwrap()
            .remove(&key(&hub, &root, "board.kicad_pcb").unwrap());
    }
}
