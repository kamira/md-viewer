//! What a document may ask of the application before the user is asked first.
//! Every limit is here, and none is a setting: they keep a hostile document
//! from hanging or crashing the application, not from showing something.

/// How deeply the document's HTML may nest. The sanitizer takes time that
/// grows with the square of the depth; a deeper document is offered as plain
/// text instead.
pub const MAX_NESTING: usize = 500;

/// The largest image file loaded without the user asking for it.
pub const MAX_IMAGE_BYTES: u64 = 50 * 1024 * 1024;

/// The most image data one document loads without the user asking: every
/// reference counts, the same file again too, since each is read on its own.
pub const MAX_IMAGES_TOTAL_BYTES: u64 = 300 * 1024 * 1024;

/// The largest diagram source drawn without the user asking for it. Drawing
/// takes time that grows with the source, and the frontend's drawings hold
/// up the whole window meanwhile.
pub const MAX_DIAGRAM_BYTES: usize = 100 * 1024;
