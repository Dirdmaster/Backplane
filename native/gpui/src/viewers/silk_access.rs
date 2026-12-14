//! Silk resource authorization comes from the same package that serves the editor.
pub(super) fn authenticated(base: &str, url: &str) -> bool {
    overprint_backplane::resources::authenticated(base, url)
}
pub(super) fn local(base: &str, url: &str) -> bool {
    overprint_backplane::resources::local(base, url)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packaged_editor_resources_share_the_native_auth_policy() {
        let base = "https://hub.test:443";
        for asset in overprint_backplane::resources::assets() {
            assert!(
                authenticated(base, &format!("https://hub.test{}", asset.route)),
                "{}",
                asset.route
            );
        }
        for url in [
            "https://hub.test.evil/overprint",
            "https://other.test/overprint",
            "https://hub.test/ws",
            "https://hub.test/overprint-pane/../token",
        ] {
            assert!(!authenticated(base, url), "{url}");
        }
    }
    #[test]
    fn memory_resources_never_receive_credentials() {
        let base = "http://127.0.0.1:40468";
        for url in [
            "blob:http://127.0.0.1:40468/id",
            "data:image/png;base64,AA==",
        ] {
            assert!(local(base, url));
            assert!(!authenticated(base, url));
        }
        assert!(!local(base, "blob:http://evil/id"));
    }
}
