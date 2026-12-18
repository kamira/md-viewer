//! An image's width and height from its header, read the way the webview's
//! decoders read it, from the first [`HEADER_BYTES`] of the file and nothing
//! more. Nothing is decoded.
//!
//! The formats are the ones the webview (Chromium) shows, told apart by their
//! first bytes as it does, whatever the file is called. A file of one of them
//! whose size cannot be read here is [`Header::Unknown`]: held back, not
//! taken for small. The cases the decoders accept and a plain header reader
//! misses are handled: fill bytes and stray bytes between JPEG segments, a GIF
//! whose first frame is larger than its logical screen, an icon whose
//! embedded PNG or bitmap is larger than its directory says, BMPs stored top
//! down.

use serde::Serialize;

use crate::limits::IMAGE_HEADER_BYTES;

/// How much of a file is read for its header. A JPEG's frame header comes
/// after its other segments (Exif, colour profiles), which rarely take more.
pub const HEADER_BYTES: usize = IMAGE_HEADER_BYTES;

/// An image's width and height in pixels.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dimensions {
    pub width: u64,
    pub height: u64,
}

impl Dimensions {
    pub fn pixels(self) -> u64 {
        self.width.saturating_mul(self.height)
    }

    fn new(width: impl Into<u64>, height: impl Into<u64>) -> Self {
        Dimensions {
            width: width.into(),
            height: height.into(),
        }
    }

    fn max(self, other: Dimensions) -> Dimensions {
        Dimensions {
            width: self.width.max(other.width),
            height: self.height.max(other.height),
        }
    }
}

/// What the start of a file says about its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Header {
    /// An image the webview decodes, this large.
    Size(Dimensions),
    /// An image the webview decodes, whose size could not be read here.
    Unknown,
    /// Not one of those: SVG (no fixed size), or a file the webview does not
    /// show as an image.
    NotRaster,
}

/// The header of the image `data` starts with. `data` may be the whole file
/// or only its first [`HEADER_BYTES`]; nothing past those is looked at.
pub fn read(data: &[u8]) -> Header {
    let data = &data[..data.len().min(HEADER_BYTES)];
    let size = if data.starts_with(PNG) {
        png(data)
    } else if data.starts_with(b"\xff\xd8\xff") {
        jpeg(data)
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        gif(data)
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        webp(data)
    } else if data.starts_with(b"BM") {
        bmp(data, 0)
    } else if data.starts_with(b"\0\0\x01\0") || data.starts_with(b"\0\0\x02\0") {
        icon(data)
    } else if is_avif(data) {
        imagesize::blob_size(data)
            .ok()
            .map(|size| Dimensions::new(size.width as u64, size.height as u64))
    } else {
        return Header::NotRaster;
    };
    match size {
        Some(size) if size.width > 0 && size.height > 0 => Header::Size(size),
        _ => Header::Unknown,
    }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn be16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn le16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn le32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn le24(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at + 3)?;
    Some(u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16)
}

/// The first chunk is IHDR; animation frames must fit in it.
fn png(data: &[u8]) -> Option<Dimensions> {
    if data.get(12..16)? != b"IHDR" {
        return None;
    }
    Some(Dimensions::new(be32(data, 16)?, be32(data, 20)?))
}

/// Walks the segments to the first frame header, finding each marker as
/// libjpeg does: any bytes up to an `FF`, any number of `FF` fill bytes, then
/// the marker. Each byte is looked at once at most.
fn jpeg(data: &[u8]) -> Option<Dimensions> {
    let mut at = 2;
    loop {
        while *data.get(at)? != 0xff {
            at += 1;
        }
        while *data.get(at)? == 0xff {
            at += 1;
        }
        let marker = data[at];
        at += 1;
        match marker {
            // Not a marker: an `FF` that stands for itself.
            0x00 => {}
            // Markers without a length.
            0x01 | 0xd0..=0xd8 => {}
            // The image ends or its data starts with no frame header before.
            0xd9 | 0xda => return None,
            // Start of frame (every kind but DHT, JPG and DAC, which share
            // the range): precision, then height and width.
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                return Some(Dimensions::new(be16(data, at + 5)?, be16(data, at + 3)?));
            }
            _ => {
                let len = usize::from(be16(data, at)?);
                if len < 2 {
                    return None;
                }
                at += len;
            }
        }
    }
}

/// The logical screen, grown to hold the first frame as the webview does.
fn gif(data: &[u8]) -> Option<Dimensions> {
    let screen = Dimensions::new(le16(data, 6)?, le16(data, 8)?);
    let flags = *data.get(10)?;
    let mut at = 13;
    if flags & 0x80 != 0 {
        at += 3 << ((flags & 7) + 1);
    }
    loop {
        match *data.get(at)? {
            // Extension: a label, then sub-blocks up to an empty one.
            0x21 => {
                at += 2;
                loop {
                    let len = usize::from(*data.get(at)?);
                    at += 1 + len;
                    if len == 0 {
                        break;
                    }
                }
            }
            // The first image descriptor.
            0x2c => {
                let right = u32::from(le16(data, at + 1)?) + u32::from(le16(data, at + 5)?);
                let bottom = u32::from(le16(data, at + 3)?) + u32::from(le16(data, at + 7)?);
                return Some(screen.max(Dimensions::new(right, bottom)));
            }
            // No frame at all: nothing larger than the screen is decoded.
            0x3b => return Some(screen),
            _ => return None,
        }
    }
}

fn webp(data: &[u8]) -> Option<Dimensions> {
    match data.get(12..16)? {
        // Lossy: a key frame's start code, then 14-bit width and height.
        b"VP8 " => {
            if data.get(23..26)? != b"\x9d\x01\x2a" {
                return None;
            }
            Some(Dimensions::new(
                le16(data, 26)? & 0x3fff,
                le16(data, 28)? & 0x3fff,
            ))
        }
        // Lossless: a signature byte, then width and height less one, 14 bits each.
        b"VP8L" => {
            if *data.get(20)? != 0x2f {
                return None;
            }
            let bits = le32(data, 21)?;
            Some(Dimensions::new(
                (bits & 0x3fff) + 1,
                ((bits >> 14) & 0x3fff) + 1,
            ))
        }
        // Extended: the canvas, which every frame must fit in.
        b"VP8X" => Some(Dimensions::new(le24(data, 24)? + 1, le24(data, 27)? + 1)),
        _ => None,
    }
}

/// A bitmap file, or (with `at` its offset) the bitmap header an icon embeds,
/// which has no file header and gives the height of image and mask together.
fn bmp(data: &[u8], at: usize) -> Option<Dimensions> {
    let (header, in_icon) = if at == 0 { (14, false) } else { (at, true) };
    let size = le32(data, header)?;
    let (width, height) = if size == 12 {
        // OS/2: 16-bit width and height.
        (
            u64::from(le16(data, header + 4)?),
            u64::from(le16(data, header + 6)?),
        )
    } else {
        // Signed: a negative height is a bitmap stored top down.
        let width = le32(data, header + 4)? as i32;
        let height = le32(data, header + 8)? as i32;
        (width.unsigned_abs().into(), height.unsigned_abs().into())
    };
    let height = if in_icon { height.div_ceil(2) } else { height };
    Some(Dimensions::new(width, height))
}

/// An icon or cursor: every entry, at the larger of what the directory says
/// and what the PNG or bitmap it embeds says, since the webview may decode
/// any of them.
fn icon(data: &[u8]) -> Option<Dimensions> {
    let count = le16(data, 4)?;
    if count == 0 {
        return None;
    }
    let mut largest = Dimensions::new(0u64, 0u64);
    for entry in 0..usize::from(count) {
        let at = 6 + 16 * entry;
        let side = |byte: u8| if byte == 0 { 256 } else { u64::from(byte) };
        let listed = Dimensions::new(side(*data.get(at)?), side(*data.get(at + 1)?));
        let offset = usize::try_from(le32(data, at + 12)?).ok()?;
        let image = data.get(offset..)?;
        let embedded = if image.starts_with(PNG) {
            png(image)?
        } else {
            bmp(data, offset)?
        };
        largest = largest.max(listed).max(embedded);
    }
    Some(largest)
}

/// An ISO base media file whose brands name AVIF, the only one of them the
/// webview decodes.
fn is_avif(data: &[u8]) -> bool {
    if data.get(4..8) != Some(b"ftyp") {
        return false;
    }
    let end = be32(data, 0).map_or(0, |len| (len as usize).min(data.len()));
    data.get(8..end).is_some_and(|brands| {
        brands
            .as_chunks::<4>()
            .0
            .iter()
            .any(|brand| brand == b"avif" || brand == b"avis")
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut png = PNG.to_vec();
        png.extend(b"\0\0\0\x0dIHDR");
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        png
    }

    /// Start of image, an APP0 segment, then a baseline frame header.
    pub fn jpeg_header(width: u16, height: u16) -> Vec<u8> {
        let mut jpeg = b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0".to_vec();
        jpeg.extend(sof(width, height));
        jpeg
    }

    fn sof(width: u16, height: u16) -> Vec<u8> {
        let mut sof = b"\xff\xc0\0\x11\x08".to_vec();
        sof.extend(height.to_be_bytes());
        sof.extend(width.to_be_bytes());
        sof.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9]);
        sof
    }

    pub fn gif_header(screen: (u16, u16), frame: (u16, u16, u16, u16)) -> Vec<u8> {
        let mut gif = b"GIF89a".to_vec();
        gif.extend(screen.0.to_le_bytes());
        gif.extend(screen.1.to_le_bytes());
        // A global colour table of two entries.
        gif.extend([0x80, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff]);
        // A graphic control extension, then the frame.
        gif.extend([0x21, 0xf9, 4, 0, 0, 0, 0, 0, 0x2c]);
        for n in [frame.0, frame.1, frame.2, frame.3] {
            gif.extend(n.to_le_bytes());
        }
        gif.extend([0, 2, 2, 0x4c, 1, 0, 0x3b]);
        gif
    }

    fn size(width: u64, height: u64) -> Header {
        Header::Size(Dimensions { width, height })
    }

    #[test]
    fn reads_png_and_gif() {
        assert_eq!(read(&png_header(30_000, 20_000)), size(30_000, 20_000));
        assert_eq!(
            read(&gif_header((640, 480), (0, 0, 640, 480))),
            size(640, 480)
        );
    }

    #[test]
    fn a_gif_is_as_large_as_its_first_frame() {
        // A one-pixel screen does not shrink the frame the webview decodes.
        let gif = gif_header((1, 1), (0, 0, 30_000, 20_000));
        assert_eq!(read(&gif), size(30_000, 20_000));
        // Nor does an offset frame.
        let gif = gif_header((100, 100), (40_000, 50_000, 20_000, 10_000));
        assert_eq!(read(&gif), size(60_000, 60_000));
        // A GIF cut off before its first frame cannot be measured.
        let gif = gif_header((1, 1), (0, 0, 30_000, 20_000));
        assert_eq!(read(&gif[..20]), Header::Unknown);
    }

    #[test]
    fn a_jpeg_frame_header_is_found_past_fill_and_stray_bytes() {
        assert_eq!(read(&jpeg_header(30_000, 20_000)), size(30_000, 20_000));
        let plain = jpeg_header(30_000, 20_000);
        let sof_at = plain.len() - sof(1, 1).len();
        for (what, at, extra) in [
            ("fill byte before the frame", sof_at, &b"\xff"[..]),
            ("many fill bytes", sof_at, b"\xff\xff\xff\xff"),
            ("stray byte before the frame", sof_at, b"\0"),
            ("stray bytes before the frame", sof_at, b"junk"),
            ("fill byte after start of image", 2, b"\xff"),
        ] {
            let mut jpeg = plain.clone();
            jpeg.splice(at..at, extra.iter().copied());
            assert_eq!(read(&jpeg), size(30_000, 20_000), "{what}");
        }
        // Every kind of frame header, and none of the markers that share the range.
        for marker in [
            0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf,
        ] {
            let mut jpeg = plain.clone();
            jpeg[sof_at + 1] = marker;
            assert_eq!(read(&jpeg), size(30_000, 20_000), "{marker:x}");
        }
        // A table segment before the frame header is skipped.
        let mut jpeg = plain.clone();
        jpeg.splice(sof_at..sof_at, *b"\xff\xc4\0\x04\x01\x02");
        assert_eq!(read(&jpeg), size(30_000, 20_000));
    }

    #[test]
    fn a_jpeg_without_a_frame_header_in_reach_is_unknown() {
        let plain = jpeg_header(30_000, 20_000);
        let sof_at = plain.len() - sof(1, 1).len();
        // The scan starts before any frame header.
        let mut jpeg = plain[..sof_at].to_vec();
        jpeg.extend(b"\xff\xda\0\x02");
        jpeg.extend(sof(30_000, 20_000));
        assert_eq!(read(&jpeg), Header::Unknown);
        // Cut short, or a frame header past what is read.
        assert_eq!(read(&plain[..sof_at + 4]), Header::Unknown);
        let mut far = plain[..sof_at].to_vec();
        while far.len() < HEADER_BYTES {
            far.extend(b"\xff\xe1\xff\xff");
            far.resize(far.len() + 0xfffd, 0);
        }
        far.extend(sof(30_000, 20_000));
        assert_eq!(read(&far), Header::Unknown);
        // A height left for later (DNL), which the decoder refuses.
        assert_eq!(read(&jpeg_header(30_000, 0)), Header::Unknown);
    }

    #[test]
    fn reads_webp() {
        let mut lossy = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a".to_vec();
        lossy.extend(16_000u16.to_le_bytes());
        lossy.extend(12_000u16.to_le_bytes());
        assert_eq!(read(&lossy), size(16_000, 12_000));

        let mut lossless = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec();
        lossless.extend((16_383u32 | 9_999 << 14).to_le_bytes());
        assert_eq!(read(&lossless), size(16_384, 10_000));

        let mut extended = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        extended.extend(&29_999u32.to_le_bytes()[..3]);
        extended.extend(&19_999u32.to_le_bytes()[..3]);
        assert_eq!(read(&extended), size(30_000, 20_000));

        assert_eq!(read(b"RIFF\0\0\0\0WEBPVP8Q\0\0\0\0"), Header::Unknown);
    }

    #[test]
    fn reads_bmp_stored_either_way_and_os2() {
        let bmp = |header: Vec<u8>| {
            let mut bmp = b"BM\0\0\0\0\0\0\0\0\0\0\0\0".to_vec();
            bmp.extend(header);
            bmp
        };
        let info = |width: i32, height: i32| {
            let mut info = 40u32.to_le_bytes().to_vec();
            info.extend(width.to_le_bytes());
            info.extend(height.to_le_bytes());
            info
        };
        assert_eq!(read(&bmp(info(640, 480))), size(640, 480));
        // Top down: a negative height.
        assert_eq!(read(&bmp(info(640, -480))), size(640, 480));
        assert_eq!(read(&bmp(info(30_000, -20_000))), size(30_000, 20_000));
        let mut os2 = 12u32.to_le_bytes().to_vec();
        os2.extend(640u16.to_le_bytes());
        os2.extend(480u16.to_le_bytes());
        assert_eq!(read(&bmp(os2)), size(640, 480));
    }

    /// An icon (`kind` 1) or cursor (2) of one entry that lists `listed` and
    /// embeds `image` right after the directory.
    fn icon_of(kind: u8, listed: u8, image: &[u8]) -> Vec<u8> {
        let mut icon = vec![0, 0, kind, 0, 1, 0, listed, listed, 0, 0, 1, 0, 32, 0];
        icon.extend((image.len() as u32).to_le_bytes());
        icon.extend(22u32.to_le_bytes());
        icon.extend(image);
        icon
    }

    #[test]
    fn an_icon_is_as_large_as_what_it_embeds() {
        // Icon and cursor, with a PNG larger than the directory says.
        for kind in [1, 2] {
            let icon = icon_of(kind, 16, &png_header(30_000, 20_000));
            assert_eq!(read(&icon), size(30_000, 20_000), "{kind}");
        }
        // An embedded bitmap gives image and mask together.
        let mut info = 40u32.to_le_bytes().to_vec();
        info.extend(32i32.to_le_bytes());
        info.extend(64i32.to_le_bytes());
        assert_eq!(read(&icon_of(1, 32, &info)), size(32, 32));
        // 0 in the directory means 256.
        assert_eq!(read(&icon_of(1, 0, &info)), size(256, 256));
        // An entry pointing past what is read cannot be measured.
        let mut icon = icon_of(1, 16, &png_header(16, 16));
        icon[18..22].copy_from_slice(&(HEADER_BYTES as u32).to_le_bytes());
        assert_eq!(read(&icon), Header::Unknown);
    }

    #[test]
    fn tells_avif_from_other_media_files() {
        let mut mp4 = 24u32.to_be_bytes().to_vec();
        mp4.extend(b"ftypisom\0\0\x02\0isommp41");
        assert_eq!(read(&mp4), Header::NotRaster);
        let mut avif = 24u32.to_be_bytes().to_vec();
        avif.extend(b"ftypavif\0\0\0\0mif1miaf");
        // No `ispe` box follows: an AVIF whose size cannot be read.
        assert_eq!(read(&avif), Header::Unknown);
    }

    #[test]
    fn other_files_are_not_raster_images() {
        for data in [
            &b""[..],
            b"<svg width=\"99999\" height=\"99999\"/>",
            b"<?xml version=\"1.0\"?><svg/>",
            b"plain text",
            b"%PDF-1.7",
        ] {
            assert_eq!(read(data), Header::NotRaster, "{data:?}");
        }
        // Recognised but too short to measure.
        for data in [
            &b"\x89PNG\r\n\x1a\n"[..],
            b"\xff\xd8\xff",
            b"GIF89a\x01",
            b"BM",
            b"\0\0\x01\0\0\0",
        ] {
            assert_eq!(read(data), Header::Unknown, "{data:?}");
        }
    }
}
