//! The file of a checkpoint: the text in UTF-8, then a short header (path,
//! encoding, BOM), then the header's length.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use super::Checkpoint;
use crate::{FileFormat, TextEncoding};
use pleat_strings::files as strings;

const MAGIC: &str = "pleat-checkpoint 1";

/// The bytes of a checkpoint: the text, the header and the header's length
/// as 8 bytes, little-endian. The text comes first, so its buffer is reused.
pub fn encode(checkpoint: Checkpoint) -> Vec<u8> {
    let path = checkpoint
        .path
        .as_deref()
        .map_or_else(|| "-".to_owned(), |path| hex(&path_bytes(path)));
    let header = format!(
        "{MAGIC}\npath {path}\nencoding {}\nbom {}\n",
        checkpoint.format.encoding.name(),
        u8::from(checkpoint.format.bom)
    );
    let mut bytes = checkpoint.text.into_bytes();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(
        &u64::try_from(header.len())
            .unwrap_or(u64::MAX)
            .to_le_bytes(),
    );
    bytes
}

pub fn decode(mut bytes: Vec<u8>) -> io::Result<Checkpoint> {
    let (path, format, start) = decode_header(&bytes)?;
    bytes.truncate(start);
    let text = String::from_utf8(bytes).map_err(|_| damaged())?;
    Ok(Checkpoint { path, format, text })
}

pub fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, strings::CHECKPOINT_DAMAGED)
}

/// The path and format in the header at the end of `bytes`, and where the
/// header starts: the text's length.
pub fn decode_header(bytes: &[u8]) -> io::Result<(Option<PathBuf>, FileFormat, usize)> {
    let footer = bytes.len().checked_sub(8).ok_or_else(damaged)?;
    let length: [u8; 8] = bytes[footer..].try_into().map_err(|_| damaged())?;
    let length = usize::try_from(u64::from_le_bytes(length)).map_err(|_| damaged())?;
    let start = footer.checked_sub(length).ok_or_else(damaged)?;
    let header = std::str::from_utf8(&bytes[start..footer]).map_err(|_| damaged())?;
    let mut lines = header.lines();
    if lines.next() != Some(MAGIC) {
        return Err(damaged());
    }
    let mut field = |name: &str| {
        lines
            .next()
            .and_then(|line| line.strip_prefix(name))
            .and_then(|line| line.strip_prefix(' '))
            .map(str::to_owned)
            .ok_or_else(damaged)
    };
    let path = match field("path")?.as_str() {
        "-" => None,
        text => Some(path_from_bytes(&unhex(text).ok_or_else(damaged)?).ok_or_else(damaged)?),
    }
    // A relative path names a file against a working folder that is gone:
    // the text is recovered as untitled rather than saved over another file.
    .filter(|path| path.is_absolute());
    let encoding_name = field("encoding")?;
    let encoding = TextEncoding::ALL
        .into_iter()
        .find(|encoding| encoding.name() == encoding_name)
        .ok_or_else(damaged)?;
    let bom = match field("bom")?.as_str() {
        "0" => false,
        "1" => true,
        _ => return Err(damaged()),
    };
    Ok((path, FileFormat { encoding, bom }, start))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// A path's bytes as the OS stores them, so any path survives the trip.
#[cfg(unix)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)] // Windows can fail: an odd byte count.
fn path_from_bytes(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(OsString::from_vec(bytes.to_vec())))
}

#[cfg(windows)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn path_from_bytes(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let wide: Vec<u16> = pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
    Some(PathBuf::from(OsString::from_wide(&wide)))
}
