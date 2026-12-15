//! The `mdimg` protocol: a tab may load the images its document refers to,
//! by their position in that list and in no other way. Every open of a
//! document gets a random token that its image URLs carry, so no text, in this
//! document or another, can write a URL that reaches a tab's images.

use std::path::PathBuf;

use tauri::http::{HeaderValue, Response, StatusCode, header};

/// A fresh token for one open of a document: 128 random bits, in hex.
pub fn new_token() -> String {
    let mut bytes = [0u8; 16];
    // Without the system's randomness the application cannot keep tabs apart.
    getrandom::fill(&mut bytes).expect("no system randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The start of the image URLs for one open of a tab's document. The tab picks
/// whose list is read; the token is the proof that the URL came from that open
/// (and keeps the webview from showing an image it cached for another one).
pub fn url_base(tab: u64, token: &str) -> String {
    // WebView2 offers custom schemes as `http://{scheme}.localhost`.
    let origin = if cfg!(windows) {
        "http://mdimg.localhost"
    } else {
        "mdimg://localhost"
    };
    format!("{origin}/{tab}/{token}/")
}

/// The tab an image URL path names, and the rest of the path, which keeps its
/// leading `/`: `/3/1/0` is tab 3, `/1/0`.
pub fn split_tab(uri_path: &str) -> Option<(u64, &str)> {
    let rest = uri_path.strip_prefix('/')?;
    let end = rest.find('/')?;
    let tab = &rest[..end];
    if tab.is_empty() || !tab.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((tab.parse().ok()?, &rest[end..]))
}

/// The entry of `allow` named by `/{token}/{index}`, where `token` must be the
/// document's own. There is no form without it.
pub fn lookup<'a>(allow: &'a [PathBuf], token: &str, uri_path: &str) -> Option<&'a PathBuf> {
    let (given, index) = uri_path.strip_prefix('/')?.split_once('/')?;
    if token.is_empty() || given != token {
        return None;
    }
    if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    allow.get(index.parse::<usize>().ok()?)
}

/// The answer for the file [`lookup`] found, 404 without one.
pub fn respond(path: Option<PathBuf>) -> Response<Vec<u8>> {
    let found = path.and_then(|path| Some((std::fs::read(&path).ok()?, path)));
    let Some((body, path)) = found else {
        let mut response = Response::new(Vec::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        return response;
    };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    if let Ok(mime) = HeaderValue::from_str(mime.as_ref()) {
        headers.insert(header::CONTENT_TYPE, mime);
    }
    for (name, value) in [
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // The document chooses these files. Should the webview ever open one as
        // a page, it gets no scripts and no origin.
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; sandbox",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn allow() -> Vec<PathBuf> {
        vec![PathBuf::from("a.png"), PathBuf::from("b.png")]
    }

    #[test]
    fn image_allowlist_rejects_out_of_range_index() {
        let allow = allow();
        assert_eq!(lookup(&allow, "tok", "/tok/1"), Some(&allow[1]));
        assert_eq!(lookup(&allow, "tok", "/tok/2"), None);
        assert_eq!(lookup(&allow, "tok", "/tok/99999999999999999999999"), None);
        assert_eq!(lookup(&[], "tok", "/tok/0"), None);
    }

    #[test]
    fn image_allowlist_takes_only_the_token_and_an_index() {
        let allow = allow();
        assert_eq!(lookup(&allow, "tok", "/tok/0"), Some(&allow[0]));
        for path in [
            "",
            "/",
            "/0",
            "/1",
            "/7/1",
            "/TOK/1",
            "/to/1",
            "/tokk/1",
            "//1",
            "/tok/",
            "/tok/a.png",
            "/tok/+1",
            "/tok/-1",
            "/tok/ 1",
            "/tok/1/",
            "/tok/0x1",
            "/tok/1.png",
            "/tok/%30",
            "/tok/../0",
            "/tok/1/0",
        ] {
            assert_eq!(lookup(&allow, "tok", path), None, "{path:?}");
        }
        // A document with no token yet has no images to give.
        assert_eq!(lookup(&allow, "", "//0"), None);
    }

    #[test]
    fn tokens_are_long_random_and_url_safe() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn image_urls_carry_the_tab_and_token() {
        let base = url_base(2, "ab12");
        if cfg!(windows) {
            assert_eq!(base, "http://mdimg.localhost/2/ab12/");
        } else {
            assert_eq!(base, "mdimg://localhost/2/ab12/");
        }
    }

    #[test]
    fn the_tab_comes_first_in_the_path() {
        assert_eq!(split_tab("/3/1/0"), Some((3, "/1/0")));
        assert_eq!(split_tab("/3/0"), Some((3, "/0")));
        for path in [
            "",
            "/",
            "/3",
            "//1/0",
            "/x/1/0",
            "/+3/1/0",
            "/-3/1/0",
            "/3a/0",
            "/99999999999999999999999/0",
        ] {
            assert_eq!(split_tab(path), None, "{path:?}");
        }
    }

    #[test]
    fn responds_with_the_file_and_its_type() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("圖.svg");
        fs::write(&file, b"<svg/>").unwrap();
        let response = respond(Some(file));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"<svg/>");
        let header = |name| response.headers()[name].to_str().unwrap().to_string();
        assert_eq!(header(header::CONTENT_TYPE), "image/svg+xml");
        assert_eq!(header(header::CACHE_CONTROL), "no-store");
        assert_eq!(header(header::X_CONTENT_TYPE_OPTIONS), "nosniff");
        // Opened as a page of its own, a file must not run anything.
        assert!(header(header::CONTENT_SECURITY_POLICY).ends_with("sandbox"));
    }

    #[test]
    fn responds_404_without_a_file() {
        let dir = tempdir().unwrap();
        for path in [None, Some(dir.path().join("gone.png"))] {
            let response = respond(path);
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            assert!(response.body().is_empty());
        }
    }
}
