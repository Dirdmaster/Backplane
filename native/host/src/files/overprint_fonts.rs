//! Offline font catalogue. Files are selected by immutable identity, never client paths.
use super::{Failure, Result, BAD, CONFLICT};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};

pub fn request(target: &str) -> Result<Value> {
    if target.len() > 3000 || target.contains('#') {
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
    let p = |key| crate::google::oauth::param(query, key);
    let mut family: Value = serde_json::from_str(include_str!(
        "../../../../assets/overprint/fonts/manifest.json"
    ))
    .expect("font manifest");
    if path.ends_with("/catalog") {
        let q = p("q");
        let offset = p("offset");
        let offset = if offset.is_empty() {
            0
        } else {
            offset
                .parse::<usize>()
                .map_err(|_| Failure(BAD, "Invalid font offset."))?
        };
        if q.len() > 100 || q.chars().any(char::is_control) || offset > 99999 {
            return Err(Failure(BAD, "Invalid font search."));
        }
        for variant in family["variants"].as_array_mut().unwrap() {
            variant.as_object_mut().unwrap().remove("file");
        }
        let found = "geist".contains(&q.trim().to_lowercase());
        let total = usize::from(found);
        let families = if found && offset == 0 {
            vec![family]
        } else {
            vec![]
        };
        return Ok(response(
            "application/json",
            json!({"families":families,"total":total,"offset":offset})
                .to_string()
                .as_bytes(),
        ));
    }
    if p("family") != "Geist" || p("version") != "v1" {
        return Err(Failure(
            CONFLICT,
            "Choose an installed font from the catalogue. Existing text outlines remain available.",
        ));
    }
    let variant = p("variant");
    let id = p("id");
    let selected = family["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["variant"] == variant && v["id"] == id)
        .ok_or(Failure(
            CONFLICT,
            "This font version is unavailable. Select it again.",
        ))?;
    let bytes: &[u8] = match selected["variant"].as_str() {
        Some("regular") => {
            include_bytes!("../../../../assets/overprint/fonts/geist-latin-400.woff")
        }
        Some("700") => include_bytes!("../../../../assets/overprint/fonts/geist-latin-700.woff"),
        _ => unreachable!(),
    };
    Ok(response("font/woff", bytes))
}
fn response(content_type: &str, bytes: &[u8]) -> Value {
    json!({"ok":true,"status":200,"contentType":content_type,"body":STANDARD.encode(bytes)})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immutable_font_identity_and_bounded_catalogue() {
        let manifest: Value = serde_json::from_str(include_str!(
            "../../../../assets/overprint/fonts/manifest.json"
        ))
        .unwrap();
        for v in manifest["variants"].as_array().unwrap() {
            let r = request(&format!(
                "/api/fonts/file?family=Geist&version=v1&variant={}&id={}",
                v["variant"].as_str().unwrap(),
                v["id"].as_str().unwrap()
            ))
            .unwrap();
            let bytes = STANDARD.decode(r["body"].as_str().unwrap()).unwrap();
            assert_eq!(super::super::digest(&bytes), v["id"]);
        }
        assert!(request("/api/fonts/catalog?q=Geist&q=other").is_err());
        assert!(request("/api/fonts/file?family=../secret").is_err());
        let r = request("/api/fonts/catalog?q=Geist&offset=0").unwrap();
        let body: Value =
            serde_json::from_slice(&STANDARD.decode(r["body"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(body["total"], 1);
        assert!(body["families"][0]["variants"][0].get("file").is_none());
    }
}
