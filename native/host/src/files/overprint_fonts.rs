//! Runtime Google Fonts access. No bundled fonts, keys or shared hosted proxy.
use super::{digest, key, Failure, Result, BAD, BUSY, CONFLICT, FORBIDDEN};
use crate::hub::Hub;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    path::Path,
    process::Stdio,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Semaphore,
};
const FONT_LIMIT: usize = 4_000_000;
const CATALOG_LIMIT: usize = 10_000_000;
const KEY_ENV: &str = "BACKPLANE_GOOGLE_FONTS_API_KEY";
static FETCHES: Semaphore = Semaphore::const_new(2);
struct Catalogue {
    key_hash: String,
    until: Instant,
    families: Vec<Value>,
}
static CATALOGUE: OnceLock<Mutex<Option<Catalogue>>> = OnceLock::new();
fn unavailable() -> Failure {
    Failure("503 Service Unavailable","Google Fonts is unavailable. Check the hub's API key and network connection. Saved text outlines remain available.")
}
fn api_key(value: Option<String>) -> Result<String> {
    let key = value.unwrap_or_default().trim().to_string();
    if key.is_empty() {
        return Err(Failure("503 Service Unavailable","Google Fonts is not configured. Set BACKPLANE_GOOGLE_FONTS_API_KEY on the hub; see docs/SILK.md for setup. Saved text outlines remain available."));
    }
    if key.len() > 256
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(unavailable());
    }
    Ok(key)
}
fn valid_variant(s: &str) -> bool {
    let weight = s.strip_suffix("italic").unwrap_or(s);
    s == "regular"
        || s == "italic"
        || weight
            .parse::<u16>()
            .is_ok_and(|n| (100..=900).contains(&n) && n % 100 == 0)
}
fn valid_version(s: &str) -> bool {
    s.strip_prefix('v')
        .is_some_and(|v| !v.is_empty() && v.len() <= 8 && v.bytes().all(|b| b.is_ascii_digit()))
}
fn request(target: &str) -> Result<(&str, &str)> {
    if target.len() > 3000 || target.contains('#') || target.chars().any(char::is_control) {
        return Err(Failure(BAD, "Invalid font request."));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let allowed: &[&str] = match path {
        "/api/fonts/catalog" => &["q", "offset"],
        "/api/fonts/file" => &["family", "variant", "version", "id"],
        _ => return Err(Failure(BAD, "Unknown font request.")),
    };
    let mut seen = std::collections::HashSet::new();
    for pair in query.split('&').filter(|s| !s.is_empty()) {
        let (k, _) = pair
            .split_once('=')
            .ok_or(Failure(BAD, "Invalid font parameters."))?;
        if !allowed.contains(&k) || !seen.insert(k) {
            return Err(Failure(BAD, "Invalid font parameters."));
        }
    }
    let p = |k| crate::google::oauth::param(query, k);
    for k in allowed {
        let v = p(k);
        if v.len() > 200 || v.chars().any(char::is_control) {
            return Err(Failure(BAD, "Invalid font parameter."));
        }
    }
    if path.ends_with("catalog") {
        let offset = p("offset");
        if p("q").len() > 100
            || (!offset.is_empty() && !offset.parse::<usize>().is_ok_and(|n| n <= 99999))
        {
            return Err(Failure(BAD, "Invalid font search."));
        }
    } else {
        let id = p("id");
        if p("family").is_empty()
            || !valid_variant(&p("variant"))
            || !valid_version(&p("version"))
            || id.len() != 64
            || !id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(Failure(BAD, "Choose a font version from the catalogue."));
        }
    }
    Ok((path, query))
}
fn font_url(value: &str) -> Option<String> {
    let path = value
        .strip_prefix("https://fonts.gstatic.com/s/")
        .or_else(|| value.strip_prefix("http://fonts.gstatic.com/s/"))?;
    if path.len() > 1900
        || !path.ends_with(".ttf")
        || !path[..path.len() - 4]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'/')
    {
        return None;
    }
    Some(format!("https://fonts.gstatic.com/s/{path}"))
}
fn normalize(bytes: &[u8]) -> Result<Vec<Value>> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| unavailable())?;
    let items = value["items"]
        .as_array()
        .filter(|a| a.len() <= 5000)
        .ok_or_else(unavailable)?;
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in items {
        let family = item["family"].as_str().unwrap_or("");
        let version = item["version"].as_str().unwrap_or("");
        let category = item["category"].as_str().unwrap_or("");
        if family.trim().is_empty()
            || family.len() > 200
            || seen.contains(family)
            || !valid_version(version)
            || !["serif", "sans-serif", "monospace", "display", "handwriting"].contains(&category)
            || !item["subsets"]
                .as_array()
                .is_some_and(|a| a.iter().any(|s| s == "latin"))
        {
            continue;
        }
        let mut variants = Vec::new();
        let mut names = std::collections::HashSet::new();
        for variant in item["variants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !valid_variant(variant) || !names.insert(variant) {
                continue;
            }
            if let Some(url) = item["files"][variant].as_str().and_then(font_url) {
                variants.push(json!({"variant":variant,"id":digest(url.as_bytes()),"url":url}));
            }
        }
        if !variants.is_empty() {
            seen.insert(family.to_string());
            result.push(
                json!({"family":family,"version":version,"category":category,"variants":variants}),
            );
        }
    }
    Ok(result)
}
fn validate_font(bytes: &[u8]) -> Result<()> {
    if bytes.len() < 12 || !bytes.starts_with(b"\0\x01\0\0") {
        return Err(unavailable());
    }
    let count = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    if count == 0 || count > 512 || 12 + 16 * count > bytes.len() {
        return Err(unavailable());
    }
    for i in 0..count {
        let p = 12 + 16 * i;
        let offset = u32::from_be_bytes(bytes[p + 8..p + 12].try_into().unwrap()) as u64;
        let len = u32::from_be_bytes(bytes[p + 12..p + 16].try_into().unwrap()) as u64;
        if &bytes[p..p + 4] == b"fvar" || offset + len > bytes.len() as u64 {
            return Err(unavailable());
        }
    }
    Ok(())
}
fn response(content_type: &str, bytes: &[u8]) -> Value {
    json!({"ok":true,"status":200,"contentType":content_type,"body":STANDARD.encode(bytes)})
}
pub async fn serve(hub: &Hub, root: &Path, input: &Value) -> Result<Value> {
    key(hub, root, input["path"].as_str().unwrap_or(""))?;
    if crate::copy::on() {
        return Err(Failure(FORBIDDEN, crate::copy::HOME_ONLY));
    }
    let target = input["request"].as_str().unwrap_or("");
    request(target)?;
    let key = api_key(std::env::var(KEY_ENV).ok())?;
    handle(target, &key).await
}
async fn handle(target: &str, key: &str) -> Result<Value> {
    let (path, query) = request(target)?;
    let _slot = FETCHES.try_acquire().map_err(|_| BUSY)?;
    let key_hash = digest(key.as_bytes());
    let cache = CATALOGUE.get_or_init(Default::default);
    let cached = {
        cache
            .lock()
            .unwrap()
            .as_ref()
            .filter(|c| c.key_hash == key_hash && c.until > Instant::now())
            .map(|c| c.families.clone())
    };
    let families = if let Some(f) = cached {
        f
    } else {
        let bytes = fetch(
            "https://www.googleapis.com/webfonts/v1/webfonts?sort=popularity&subset=latin",
            Some(key),
            CATALOG_LIMIT,
        )
        .await?;
        let families = normalize(&bytes)?;
        *cache.lock().unwrap() = Some(Catalogue {
            key_hash,
            until: Instant::now() + Duration::from_secs(3600),
            families: families.clone(),
        });
        families
    };
    let p = |k| crate::google::oauth::param(query, k);
    if path.ends_with("catalog") {
        let q = p("q").trim().to_lowercase();
        let offset = p("offset").parse::<usize>().unwrap_or(0);
        let matches: Vec<_> = families
            .into_iter()
            .filter(|f| {
                f["family"]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q)
            })
            .collect();
        let total = matches.len();
        let result: Vec<_> = matches
            .into_iter()
            .skip(offset)
            .take(40)
            .map(|mut f| {
                for v in f["variants"].as_array_mut().unwrap() {
                    v.as_object_mut().unwrap().remove("url");
                }
                f
            })
            .collect();
        return Ok(response(
            "application/json",
            json!({"families":result,"total":total,"offset":offset})
                .to_string()
                .as_bytes(),
        ));
    }
    let selected = families
        .iter()
        .find(|f| f["family"] == p("family") && f["version"] == p("version"))
        .and_then(|f| f["variants"].as_array())
        .and_then(|a| {
            a.iter()
                .find(|v| v["variant"] == p("variant") && v["id"] == p("id"))
        })
        .ok_or(Failure(
            CONFLICT,
            "This font version is unavailable. Choose it again; existing artwork is unchanged.",
        ))?;
    let bytes = fetch(selected["url"].as_str().unwrap(), None, FONT_LIMIT).await?;
    validate_font(&bytes)?;
    Ok(response("font/ttf", &bytes))
}
async fn fetch(url: &str, key: Option<&str>, limit: usize) -> Result<Vec<u8>> {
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_key_is_actionable_and_has_no_fallback() {
        let Err(Failure(_, message)) = api_key(None) else {
            panic!("key required")
        };
        assert!(message.contains(KEY_ENV));
        assert!(message.contains("docs/SILK.md"));
        assert!(api_key(Some("bad\nheader".into())).is_err());
    }
    #[test]
    fn bounded_requests_cannot_choose_upstream_or_send_a_key() {
        assert!(request("/api/fonts/catalog?q=Geist&offset=0").is_ok());
        for r in [
            "https://evil.test/api/fonts/catalog",
            "/api/fonts/catalog?key=private",
            "/api/fonts/catalog?q=a&q=b",
            "/api/fonts/catalog?offset=100000",
            "/api/fonts/catalog?q=%0a",
            "/api/fonts/file?family=Geist",
        ] {
            assert!(request(r).is_err(), "{r}");
        }
        assert!(font_url("http://fonts.gstatic.com/s/geist/v1/test.ttf").is_some());
        for u in [
            "https://evil.test/x.ttf",
            "https://fonts.gstatic.com.evil.test/s/a.ttf",
            "https://fonts.gstatic.com/s/../x.ttf",
            "https://fonts.gstatic.com/s/x.ttf?key=secret",
        ] {
            assert!(font_url(u).is_none());
        }
    }
    #[test]
    fn catalogue_identity_and_static_font_validation() {
        let bytes=json!({"items":[{"family":"Test","category":"sans-serif","version":"v1","subsets":["latin"],"variants":["regular","regular","700"],"files":{"regular":"http://fonts.gstatic.com/s/test/v1/a.ttf","700":"https://evil.test/x.ttf"}}]}).to_string();
        let families = normalize(bytes.as_bytes()).unwrap();
        assert_eq!(families.len(), 1);
        assert_eq!(families[0]["variants"].as_array().unwrap().len(), 1);
        assert_eq!(
            families[0]["variants"][0]["id"],
            digest(b"https://fonts.gstatic.com/s/test/v1/a.ttf")
        );
        assert!(validate_font(b"not a font").is_err());
        let mut font = vec![0u8; 28];
        font[..6].copy_from_slice(&[0, 1, 0, 0, 0, 1]);
        font[12..16].copy_from_slice(b"head");
        assert!(validate_font(&font).is_ok());
        font[12..16].copy_from_slice(b"fvar");
        assert!(validate_font(&font).is_err());
    }
    #[tokio::test]
    #[ignore = "requires operator's BACKPLANE_GOOGLE_FONTS_API_KEY and network"]
    async fn online_operator_key_fetches_fonts() {
        let key = api_key(std::env::var(KEY_ENV).ok()).unwrap();
        let catalogue = handle("/api/fonts/catalog?q=Geist&offset=0", &key)
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(
            &STANDARD
                .decode(catalogue["body"].as_str().unwrap())
                .unwrap(),
        )
        .unwrap();
        let family = value["families"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["family"] == "Geist")
            .unwrap();
        let variant = family["variants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["variant"] == "700")
            .unwrap();
        let target = format!(
            "/api/fonts/file?family=Geist&variant=700&version={}&id={}",
            family["version"].as_str().unwrap(),
            variant["id"].as_str().unwrap()
        );
        let file = handle(&target, &key).await.unwrap();
        assert!(
            STANDARD
                .decode(file["body"].as_str().unwrap())
                .unwrap()
                .len()
                > 1000
        );
    }
}
