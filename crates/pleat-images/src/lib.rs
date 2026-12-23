//! The pictures of a panel (plan increment 11c3, spec R-017;
//! `docs/abi/v1.md`, section 7.8).
//!
//! A plugin or a document names the file, so neither the name nor what is in
//! the file is trusted. [`load`] reads no file outside the folder. A second
//! process of Pleat decodes what it read, because a picture can keep a decoder
//! busy for ever, use up the memory or make it panic, which ends the process.
//! That one ends itself after [`TIME_LIMIT`]. It opens no window and writes no
//! file.

mod decode;
mod inside;
mod process;

use std::path::Path;

pub use decode::Space;
pub use image::{Frame, RgbaImage};
pub use inside::MOST_BYTES;
pub use process::{DECODER, TIME_LIMIT, run_decoder};

/// A decoded picture.
pub struct Picture {
    /// Its pixels as GPUI has them: blue, green, red and alpha.
    pub frame: Frame,
    /// How wide it wants to be drawn, in logical pixels.
    pub width: f32,
    /// How high it wants to be drawn, in logical pixels.
    pub height: f32,
}

/// Reads the picture at `path`, which is relative to `folder` and has `/`
/// between its parts, for a place of the size `space`. `program` is Pleat's
/// own file, which decodes it. This takes up to [`TIME_LIMIT`].
///
/// # Errors
///
/// A reason for the user, without the path.
pub fn load(program: &Path, folder: &Path, path: &str, space: Space) -> Result<Picture, String> {
    let bytes = inside::read(folder, path)?;
    process::decode(program, &bytes, space)
}
