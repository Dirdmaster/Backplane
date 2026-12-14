//! Silk's private resource boundary, independent of CEF so it can be tested without Chromium.
fn origin(base: &str) -> &str {
    base.strip_suffix(":443").filter(|_| base.starts_with("https://"))
        .or_else(|| base.strip_suffix(":80").filter(|_| base.starts_with("http://")))
        .unwrap_or(base)
}

/// Only these hub resources receive the bearer token. Fonts use the `/overprint` bridge.
pub(super) fn authenticated(base: &str, url: &str) -> bool {
    url.strip_prefix(origin(base)).is_some_and(|path| matches!(
        path.split(['?', '#']).next().unwrap_or(""),
        "/overprint" | "/overprint-pane/" | "/overprint-pane/theme.css" |
        "/overprint-pane/pane.css" | "/overprint-pane/pane.js" | "/overprint-pane/editor.js" |
        "/overprint-pane/source.js" | "/overprint-pane/board-sync.js" | "/overprint-pane/agent.js" |
        "/overprint-pane/fonts.js" | "/overprint-pane/geometry.js" | "/overprint-pane/background.js" |
        "/overprint-pane/background.html" | "/overprint-pane/notices.txt"
    ))
}

/// In-memory board images, models and downloads carry no authorization header.
pub(super) fn local(base: &str, url: &str) -> bool {
    url.strip_prefix("blob:").and_then(|u| u.strip_prefix(origin(base))).is_some_and(|p| p.starts_with('/')) ||
        ["data:image/png;", "data:image/jpeg;", "data:image/webp;", "data:image/svg+xml;"].iter().any(|p| url.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_pane_module_is_allowed_without_opening_other_hub_routes() {
        let base = "https://hub.test:443";
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/overprint");
        for entry in std::fs::read_dir(assets).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "js") {
                assert!(authenticated(base, &format!("https://hub.test/overprint-pane/{}", path.file_name().unwrap().to_str().unwrap())), "{}", path.display());
            }
        }
        assert!(authenticated(base, "https://hub.test/overprint?thread=one"));
        for url in ["https://hub.test.evil/overprint", "https://hub.test@evil/overprint", "https://other.test/overprint", "https://hub.test/ws", "https://hub.test/overprint-pane/../token", "https://hub.test/overprint-pane/unknown.js"] {
            assert!(!authenticated(base, url), "{url}");
        }
    }
    #[test]
    fn memory_resources_never_receive_credentials() {
        let base = "http://127.0.0.1:40468";
        for url in ["blob:http://127.0.0.1:40468/id", "data:image/png;base64,AA==", "data:image/svg+xml;base64,AA=="] {
            assert!(local(base, url)); assert!(!authenticated(base, url));
        }
        for url in ["blob:http://evil/id", "blob:http://127.0.0.1:40468.evil/id", "data:text/html;base64,AA==", "http://evil/image.png"] { assert!(!local(base, url)); }
    }
}
