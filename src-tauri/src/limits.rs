//! What a document may ask of the application before the user is asked first.
//! Every limit is here, and none is a setting: they keep a hostile document
//! from hanging or crashing the application, not from showing something.

/// How deeply the document's HTML may nest. The sanitizer takes time that
/// grows with the square of the depth; a deeper document is offered as plain
/// text instead.
pub const MAX_NESTING: usize = 500;

/// How many more elements than bytes the document's HTML may make. Every tag
/// takes at least three bytes, so only the parser copying elements over and
/// over (reopening formatting elements that an outer end tag closed) can make
/// more elements than the HTML has bytes; a few kilobytes of that make tens of
/// megabytes for the sanitizer. Such a document is offered as plain text too.
pub const EXTRA_ELEMENTS: usize = 10_000;

/// The most elements `html_len` bytes of HTML may make.
pub fn max_elements(html_len: usize) -> usize {
    html_len.saturating_add(EXTRA_ELEMENTS)
}

/// The sanitizer's work for an element grows with the depth it is opened at.
/// The depths of all the elements together may come to this much per byte of
/// HTML, and [`EXTRA_DEPTHS`] more: ordinary documents stay far below it (a
/// megabyte of them nesting ten deep comes to about three per byte), while
/// elements copied again and again hundreds deep go past it within a few
/// kilobytes.
pub const DEPTHS_PER_BYTE: usize = 64;
pub const EXTRA_DEPTHS: usize = 1_000_000;

/// Attributes the parser copies come with every copy: one `<b title="…">`
/// reopened before every text after it brings its title again each time, so
/// the sanitizer's output grows with the square of the input while the
/// elements stay few. The attributes of all elements together, names and
/// values, may take the HTML's own bytes and this much more; ordinary documents
/// write every attribute they have, and the parser's few copies of them fit.
pub const EXTRA_ATTRIBUTE_BYTES: usize = 1024 * 1024;

/// The most bytes the attributes of all elements of `html_len` bytes of HTML may add up to.
pub fn max_attribute_bytes(html_len: usize) -> usize {
    html_len.saturating_add(EXTRA_ATTRIBUTE_BYTES)
}

/// The most the depths of all elements of `html_len` bytes of HTML may add up to.
pub fn max_depths(html_len: usize) -> usize {
    html_len
        .saturating_mul(DEPTHS_PER_BYTE)
        .saturating_add(EXTRA_DEPTHS)
}

/// The largest image file loaded without the user asking for it.
pub const MAX_IMAGE_BYTES: u64 = 50 * 1024 * 1024;

/// The most image data one document loads without the user asking: every
/// reference counts, the same file again too, since each is read on its own.
pub const MAX_IMAGES_TOTAL_BYTES: u64 = 300 * 1024 * 1024;

/// The most pixels an image may have to load without the user asking. The
/// file size says little of what the webview decodes: a few megabytes of PNG,
/// GIF, WebP or JPEG can stand for tens of thousands of pixels each way, which
/// the webview decodes at four bytes a pixel. 100 million pixels (10,000 ×
/// 10,000, about 400 MB decoded) is well beyond any photo or screenshot.
pub const MAX_IMAGE_PIXELS: u64 = 100_000_000;

/// The most pixels the images of one document load in all without the user
/// asking: about 2 GB decoded. Each reference counts, as for
/// [`MAX_IMAGES_TOTAL_BYTES`]. An image whose size the header does not give
/// (SVG, or a format not recognised) counts no pixels.
pub const MAX_IMAGES_TOTAL_PIXELS: u64 = 500_000_000;

/// How much of an image file is read for its width and height. A JPEG may
/// put other segments (Exif, colour profiles) before its frame header; an
/// image whose size is not found within this much is held back.
pub const IMAGE_HEADER_BYTES: usize = 1024 * 1024;

/// The largest diagram source drawn without the user asking for it. Drawing
/// takes time that grows with the source, and the frontend's drawings hold
/// up the whole window meanwhile.
pub const MAX_DIAGRAM_BYTES: usize = 100 * 1024;
