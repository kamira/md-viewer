//! The `mdimg` protocol: a tab may load the images its document refers to,
//! by their position in that list and in no other way. Every open of a
//! document gets a random token that its image URLs carry, so no text, in this
//! document or another, can write a URL that reaches a tab's images.
//!
//! An image too large, or one past what the document may load in all, is
//! listed but not loaded until the user asks for it (see [`crate::limits`]).
//! Large is counted twice: the file's bytes, and the pixels its header gives,
//! which is what the webview decodes. Only the start of the file is read for
//! the header (see [`crate::image_header`]).

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::http::{HeaderValue, Response, StatusCode, header};

pub use crate::image_header::Dimensions;
use crate::image_header::{self, HEADER_BYTES, Header};
use crate::limits::{
    MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, MAX_IMAGES_TOTAL_BYTES, MAX_IMAGES_TOTAL_PIXELS,
};

/// Why an image waits for the user.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Blocked {
    /// The file alone is larger than [`MAX_IMAGE_BYTES`].
    TooLarge,
    /// It would take the document's images past [`MAX_IMAGES_TOTAL_BYTES`].
    TotalTooLarge,
    /// Its header gives more than [`MAX_IMAGE_PIXELS`].
    TooManyPixels,
    /// It would take the document's images past [`MAX_IMAGES_TOTAL_PIXELS`].
    TotalTooManyPixels,
    /// It is an image the webview decodes, but its size could not be read
    /// from its first [`HEADER_BYTES`]: it might be of any size.
    UnknownSize,
}

/// The header of the file at `path`, from its first [`HEADER_BYTES`]. A
/// file that cannot be read is no image at all to the webview either.
pub fn header(path: &Path) -> Header {
    let mut start = Vec::new();
    match File::open(path).and_then(|file| file.take(HEADER_BYTES as u64).read_to_end(&mut start)) {
        Ok(_) => image_header::read(&start),
        Err(_) => Header::NotRaster,
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Load {
    /// Within the limits.
    Yes,
    /// Not until the user asks.
    Blocked(Blocked),
    /// The user asked for it: of any size.
    UserAllowed,
}

/// One image reference of a document: the file and whether it is loaded.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub path: PathBuf,
    /// The file's size when the document was rendered.
    pub bytes: u64,
    /// Its dimensions then, if its header gave them.
    pub dimensions: Option<Dimensions>,
    pub load: Load,
}

impl Image {
    /// What the page is told about the image, if it is held back.
    pub fn blocked(&self, index: usize) -> Option<BlockedImage> {
        match self.load {
            Load::Blocked(reason) => Some(BlockedImage {
                index,
                bytes: self.bytes,
                dimensions: self.dimensions,
                reason,
            }),
            _ => None,
        }
    }
}

/// An image held back: the page shows a placeholder in its place.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BlockedImage {
    pub index: usize,
    pub bytes: u64,
    pub dimensions: Option<Dimensions>,
    pub reason: Blocked,
}

/// A document's images in order, and how much of them is loaded.
#[derive(Default)]
pub struct Images {
    list: Vec<Image>,
    total: u64,
    total_pixels: u64,
    /// Each file's header is read once per render, however often it is
    /// referred to.
    headers: HashMap<(PathBuf, u64), Header>,
}

impl Images {
    /// Lists the reference and returns its index, reading the file's header
    /// for its dimensions. Each reference counts towards the totals, the same
    /// file again too: each is read and decoded on its own.
    pub fn add(&mut self, path: PathBuf, bytes: u64) -> usize {
        // A file past the byte limit waits anyway; its header is not needed.
        let header = if bytes > MAX_IMAGE_BYTES {
            Header::NotRaster
        } else {
            *self
                .headers
                .entry((path.clone(), bytes))
                .or_insert_with(|| header(&path))
        };
        self.add_with_header(path, bytes, header)
    }

    /// As [`Images::add`], with the header already read.
    pub fn add_with_header(&mut self, path: PathBuf, bytes: u64, header: Header) -> usize {
        // SVG and files the webview does not decode count no pixels.
        let (dimensions, pixels) = match header {
            Header::Size(dimensions) => (Some(dimensions), dimensions.pixels()),
            Header::Unknown | Header::NotRaster => (None, 0),
        };
        let load = if bytes > MAX_IMAGE_BYTES {
            Load::Blocked(Blocked::TooLarge)
        } else if header == Header::Unknown {
            Load::Blocked(Blocked::UnknownSize)
        } else if pixels > MAX_IMAGE_PIXELS {
            Load::Blocked(Blocked::TooManyPixels)
        } else if self.total + bytes > MAX_IMAGES_TOTAL_BYTES {
            Load::Blocked(Blocked::TotalTooLarge)
        } else if self.total_pixels + pixels > MAX_IMAGES_TOTAL_PIXELS {
            Load::Blocked(Blocked::TotalTooManyPixels)
        } else {
            self.total += bytes;
            self.total_pixels += pixels;
            Load::Yes
        };
        self.list.push(Image {
            path,
            bytes,
            dimensions,
            load,
        });
        self.list.len() - 1
    }

    pub fn into_list(self) -> Vec<Image> {
        self.list
    }
}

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
/// document's own. There is no form without it. An image held back is not
/// found.
pub fn lookup<'a>(allow: &'a [Image], token: &str, uri_path: &str) -> Option<&'a Image> {
    let (given, index) = uri_path.strip_prefix('/')?.split_once('/')?;
    if token.is_empty() || given != token {
        return None;
    }
    if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    allow
        .get(index.parse::<usize>().ok()?)
        .filter(|image| !matches!(image.load, Load::Blocked(_)))
}

/// The file, unless it is larger than [`MAX_IMAGE_BYTES`], or its header gives
/// more than [`MAX_IMAGE_PIXELS`] or no size, and `any_size` is off. The size is checked
/// before reading, and no more than the limit is read, should the file grow
/// meanwhile; the pixels are checked again on what was read, should the file
/// have been replaced since the document was rendered.
fn read_image(path: &Path, any_size: bool) -> Result<Vec<u8>, StatusCode> {
    let file = File::open(path).map_err(|_| StatusCode::NOT_FOUND)?;
    let len = file.metadata().map_err(|_| StatusCode::NOT_FOUND)?.len();
    let limit = if any_size { u64::MAX } else { MAX_IMAGE_BYTES };
    if len > limit {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let mut body = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    file.take(limit.saturating_add(1))
        .read_to_end(&mut body)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    if body.len() as u64 > limit {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    if !any_size {
        match image_header::read(&body) {
            Header::Size(size) if size.pixels() > MAX_IMAGE_PIXELS => {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Header::Unknown => return Err(StatusCode::PAYLOAD_TOO_LARGE),
            _ => {}
        }
    }
    Ok(body)
}

/// The answer for the image [`lookup`] found, 404 without one. A file larger
/// than [`MAX_IMAGE_BYTES`] is read only if the user allowed it.
pub fn respond(image: Option<Image>) -> Response<Vec<u8>> {
    let found = image.ok_or(StatusCode::NOT_FOUND).and_then(|image| {
        let any_size = image.load == Load::UserAllowed;
        Ok((read_image(&image.path, any_size)?, image.path))
    });
    let (body, path) = match found {
        Ok(found) => found,
        Err(status) => {
            let mut response = Response::new(Vec::new());
            *response.status_mut() = status;
            return response;
        }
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

    fn image(path: impl Into<PathBuf>, load: Load) -> Image {
        Image {
            path: path.into(),
            bytes: 1,
            dimensions: None,
            load,
        }
    }

    fn allow() -> Vec<Image> {
        vec![image("a.png", Load::Yes), image("b.png", Load::Yes)]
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
        let response = respond(Some(image(file, Load::Yes)));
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
        for path in [None, Some(image(dir.path().join("gone.png"), Load::Yes))] {
            let response = respond(path);
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            assert!(response.body().is_empty());
        }
    }

    #[test]
    fn an_image_held_back_is_not_found() {
        let allow = vec![
            image("a.png", Load::Blocked(Blocked::TooLarge)),
            image("b.png", Load::UserAllowed),
        ];
        assert_eq!(lookup(&allow, "tok", "/tok/0"), None);
        assert_eq!(lookup(&allow, "tok", "/tok/1"), Some(&allow[1]));
    }

    #[test]
    fn images_past_the_limits_are_held_back() {
        let mib = 1024 * 1024;
        let mut images = Images::default();
        let big = images.add("big.png".into(), MAX_IMAGE_BYTES + 1);
        let at_limit = images.add("edge.png".into(), MAX_IMAGE_BYTES);
        let list = images.into_list();
        assert_eq!(list[big].load, Load::Blocked(Blocked::TooLarge));
        assert_eq!(list[at_limit].load, Load::Yes);
        assert_eq!(
            list[big].blocked(big),
            Some(BlockedImage {
                index: big,
                bytes: MAX_IMAGE_BYTES + 1,
                dimensions: None,
                reason: Blocked::TooLarge
            })
        );
        assert_eq!(list[at_limit].blocked(at_limit), None);

        // The same 40 MB file, referred to again and again: each counts.
        let mut images = Images::default();
        let indices: Vec<usize> = (0..9)
            .map(|_| images.add("same.png".into(), 40 * mib))
            .collect();
        let list = images.into_list();
        let loaded = MAX_IMAGES_TOTAL_BYTES / (40 * mib);
        for (n, &i) in indices.iter().enumerate() {
            let expected = if (n as u64) < loaded {
                Load::Yes
            } else {
                Load::Blocked(Blocked::TotalTooLarge)
            };
            assert_eq!(list[i].load, expected, "reference {n}");
        }
    }

    #[test]
    fn a_held_back_image_does_not_use_up_the_total() {
        let mut images = Images::default();
        images.add("huge.png".into(), MAX_IMAGES_TOTAL_BYTES * 2);
        let small = images.add("small.png".into(), 10);
        assert_eq!(images.into_list()[small].load, Load::Yes);
    }

    #[test]
    fn an_oversized_file_is_read_only_when_the_user_allowed_it() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("big.png");
        // Sparse: the size is what counts, not the content.
        File::create(&file)
            .unwrap()
            .set_len(MAX_IMAGE_BYTES + 1)
            .unwrap();
        for load in [Load::Yes, Load::Blocked(Blocked::TooLarge)] {
            let response = respond(Some(image(&file, load)));
            assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
            assert!(response.body().is_empty());
        }
        let response = respond(Some(image(&file, Load::UserAllowed)));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body().len() as u64, MAX_IMAGE_BYTES + 1);
    }

    use crate::image_header::tests::{gif_header, jpeg_header, png_header};

    fn size(width: u64, height: u64) -> Header {
        Header::Size(Dimensions { width, height })
    }

    /// Headers only, each saying 30,000 × 20,000 pixels (600 million), some
    /// written the ways a plain header reader misses.
    fn bomb_headers() -> Vec<(&'static str, Vec<u8>)> {
        let (w, h) = (30_000u16, 20_000u16);
        let png = png_header(w.into(), h.into());
        let gif = gif_header((w, h), (0, 0, w, h));
        // The logical screen says one pixel; the webview decodes the frame.
        let small_screen_gif = gif_header((1, 1), (0, 0, w, h));

        // Extended WebP: width and height less one, 24 bits each.
        let mut webp = b"RIFF\x1e\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        webp.extend(&(u32::from(w) - 1).to_le_bytes()[..3]);
        webp.extend(&(u32::from(h) - 1).to_le_bytes()[..3]);

        let jpeg = jpeg_header(w, h);
        // A fill byte before the frame header, which decoders skip.
        let mut padded_jpeg = jpeg.clone();
        let sof = padded_jpeg.len() - 21;
        padded_jpeg.insert(sof, 0xff);

        // A cursor whose directory says 16 × 16 around a large PNG.
        let mut cursor = vec![0, 0, 2, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
        cursor.extend((png.len() as u32).to_le_bytes());
        cursor.extend(22u32.to_le_bytes());
        cursor.extend(&png);

        vec![
            ("png", png),
            ("gif", gif),
            ("small-screen.gif", small_screen_gif),
            ("webp", webp),
            ("jpeg", jpeg),
            ("padded.jpeg", padded_jpeg),
            ("cur", cursor),
        ]
    }

    #[test]
    fn dimensions_come_from_the_header_alone() {
        for (format, data) in bomb_headers() {
            assert_eq!(image_header::read(&data), size(30_000, 20_000), "{format}");
        }
    }

    #[test]
    fn images_with_too_many_pixels_are_held_back() {
        let dir = tempdir().unwrap();
        let mut images = Images::default();
        for (format, data) in bomb_headers() {
            let file = dir.path().join(format!("bomb.{format}"));
            fs::write(&file, &data).unwrap();
            let i = images.add(file, data.len() as u64);
            let list = &images.list;
            assert_eq!(
                list[i].load,
                Load::Blocked(Blocked::TooManyPixels),
                "{format}"
            );
            assert_eq!(
                list[i].dimensions.map(Dimensions::pixels),
                Some(600_000_000)
            );
        }
        // At the limit is loaded; SVG and other files count no pixels.
        let edge = images.add_with_header("edge.png".into(), 1, size(10_000, 10_000));
        let svg = images.add_with_header("a.svg".into(), 1, Header::NotRaster);
        let list = images.into_list();
        assert_eq!(list[edge].load, Load::Yes);
        assert_eq!(list[svg].load, Load::Yes);
    }

    #[test]
    fn an_image_whose_size_cannot_be_read_is_held_back() {
        let dir = tempdir().unwrap();
        let mut images = Images::default();
        let jpeg = jpeg_header(30_000, 20_000);
        for (name, data) in [
            // Cut off before its frame header.
            ("cut.jpg", jpeg[..jpeg.len() - 15].to_vec()),
            ("cut.png", b"\x89PNG\r\n\x1a\n".to_vec()),
            ("cut.gif", b"GIF89a\x01\0\x01\0".to_vec()),
        ] {
            let file = dir.path().join(name);
            fs::write(&file, &data).unwrap();
            let i = images.add(file, data.len() as u64);
            assert_eq!(
                images.list[i].load,
                Load::Blocked(Blocked::UnknownSize),
                "{name}"
            );
            assert_eq!(images.list[i].dimensions, None);
        }
        // SVG and text are not raster images: loaded as before.
        for (name, data) in [
            ("a.svg", &b"<svg width=\"99999\" height=\"99999\"/>"[..]),
            ("a.txt", b"text"),
        ] {
            let file = dir.path().join(name);
            fs::write(&file, data).unwrap();
            let i = images.add(file, data.len() as u64);
            assert_eq!(images.list[i].load, Load::Yes, "{name}");
        }
    }

    /// A JPEG of nothing but tiny segments, with no frame header: a reader
    /// that seeks segment by segment through a buffered file reads all of it,
    /// once per reference.
    fn slow_jpeg(bytes: usize) -> Vec<u8> {
        let mut jpeg = b"\xff\xd8".to_vec();
        while jpeg.len() < bytes {
            jpeg.extend(b"\xff\xe0\0\x02");
        }
        jpeg
    }

    #[test]
    fn a_file_is_read_once_and_only_its_start() {
        use std::time::{Duration, Instant};
        let dir = tempdir().unwrap();
        let file = dir.path().join("slow.jpg");
        let bytes = 50 * 1024 * 1024 - 2;
        fs::write(&file, slow_jpeg(bytes)).unwrap();
        let start = Instant::now();
        let mut images = Images::default();
        for _ in 0..200 {
            images.add(file.clone(), bytes as u64);
        }
        let took = start.elapsed();
        // A debug build on a shared runner; it took about 9 s a reference.
        assert!(took < Duration::from_secs(20), "{took:?}");
        assert_eq!(images.headers.len(), 1);
        assert!(
            images
                .list
                .iter()
                .all(|image| image.load == Load::Blocked(Blocked::UnknownSize))
        );
        // Served, its header is read from the start only too.
        let start = Instant::now();
        let response = respond(Some(image(&file, Load::Yes)));
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn the_same_path_at_another_size_is_read_again() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.png");
        fs::write(&file, png_header(10, 10)).unwrap();
        let mut images = Images::default();
        images.add(file.clone(), 33);
        images.add(file.clone(), 33);
        images.add(file, 34);
        assert_eq!(images.headers.len(), 2);
    }

    #[test]
    fn a_held_back_image_does_not_use_up_the_pixel_total() {
        let mut images = Images::default();
        images.add_with_header("huge.png".into(), 10, size(100_000, 100_000));
        images.add_with_header("unknown.jpg".into(), 10, Header::Unknown);
        // 100 million pixels each: five fill the total, and nothing fits after.
        let fits: Vec<usize> = (0..5)
            .map(|_| images.add_with_header("a.png".into(), 10, size(10_000, 10_000)))
            .collect();
        let second = images.add_with_header("b.png".into(), 10, size(1, 1));
        let list = images.into_list();
        for i in fits {
            assert_eq!(list[i].load, Load::Yes);
        }
        assert_eq!(
            list[second].load,
            Load::Blocked(Blocked::TotalTooManyPixels)
        );
    }

    #[test]
    fn a_file_replaced_by_one_with_too_many_pixels_is_read_only_when_the_user_allowed_it() {
        let dir = tempdir().unwrap();
        let unknown = jpeg_header(1, 1)[..20].to_vec();
        for (format, data) in bomb_headers().into_iter().chain([("unknown.jpg", unknown)]) {
            let file = dir.path().join(format!("swapped.{format}"));
            fs::write(&file, &data).unwrap();
            let response = respond(Some(image(&file, Load::Yes)));
            assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE, "{format}");
            assert!(response.body().is_empty());
            let response = respond(Some(image(&file, Load::UserAllowed)));
            assert_eq!(response.status(), StatusCode::OK, "{format}");
            assert_eq!(response.body(), &data);
        }
    }

    #[test]
    fn a_file_at_the_limit_is_read() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("edge.png");
        File::create(&file)
            .unwrap()
            .set_len(MAX_IMAGE_BYTES)
            .unwrap();
        let response = respond(Some(image(&file, Load::Yes)));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body().len() as u64, MAX_IMAGE_BYTES);
    }
}
