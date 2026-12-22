//! Reads the manifest's JSON from a plugin's file without running,
//! validating or loading it (`docs/abi/v1.md`, sections 3.4, 7.12 and 12;
//! R-015). Every read is checked, so a malformed file is refused and never
//! read past its end.

mod library;

use pleat_plugin_api::{Refusal, Status};

use crate::manifest::Kind;
pub use library::Target;

/// The custom section that holds the manifest blob.
const SECTION: &[u8] = b"pleat.manifest.v1";
/// The preamble of a core module; a component differs in its last 4 bytes.
const CORE_MODULE: &[u8] = b"\0asm\x01\0\0\0";
/// The header of a record.
const HEADER_SIZE: usize = 16;
/// The fixed part of a manifest blob: the header and the JSON's span.
const BLOB_SIZE: usize = 24;
/// The most bytes a manifest blob may take.
const MAX_BLOB_SIZE: usize = 65_536;

/// The start of every WASM file.
const WASM: &[u8] = b"\0asm";

/// What kind of plugin `file` is, and its manifest's JSON. A native plugin
/// must be a library for `target`.
pub fn manifest_json<'a>(file: &'a [u8], target: &Target) -> Result<(Kind, &'a str), Refusal> {
    if let Some(section) = library::section(file, target) {
        return Ok((Kind::Native, blob_json(section?)?));
    }
    if let Some(module) = file.strip_prefix(CORE_MODULE) {
        return Ok((Kind::Wasm, blob_json(custom_section(module)?)?));
    }
    Err(incompatible(if file.starts_with(WASM) {
        "the file is not a WASM core module"
    } else {
        "the file is neither a WASM core module nor a native library"
    }))
}

fn incompatible(reason: &str) -> Refusal {
    Refusal::new(Status::Incompatible, reason.to_owned())
}

/// The content of the manifest section in the sections of a WASM module.
fn custom_section(mut rest: &[u8]) -> Result<&[u8], Refusal> {
    let mut found = None;
    while let Some((&id, after)) = rest.split_first() {
        rest = after;
        let mut content = take_sized(&mut rest).ok_or_else(cut_off)?;
        if id == 0 && take_sized(&mut content).ok_or_else(cut_off)? == SECTION {
            if found.is_some() {
                return Err(invalid(
                    "the file has more than one manifest section `pleat.manifest.v1`",
                ));
            }
            found = Some(content);
        }
    }
    found.ok_or_else(|| invalid("the file has no manifest section `pleat.manifest.v1`"))
}

fn invalid(reason: &str) -> Refusal {
    Refusal::new(Status::InvalidArgument, reason.to_owned())
}

fn cut_off() -> Refusal {
    Refusal::new(
        Status::BadLength,
        "a section of the WASM file is cut off or has a bad length".to_owned(),
    )
}

/// Takes a LEB128 length and that many bytes from the front of `rest`.
fn take_sized<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let mut size: u32 = 0;
    for shift in [0, 7, 14, 21, 28] {
        let (&byte, after) = rest.split_first()?;
        *rest = after;
        let bits = u32::from(byte & 0x7f);
        // The fifth byte holds the last 4 of 32 bits.
        if shift == 28 && byte > 0x0f {
            return None;
        }
        size |= bits << shift;
        if byte < 0x80 {
            let (taken, after) = rest.split_at_checked(usize::try_from(size).ok()?)?;
            *rest = after;
            return Some(taken);
        }
    }
    None
}

/// The JSON of the manifest blob at the start of `section`, checked in the
/// order of section 3.4.
fn blob_json(section: &[u8]) -> Result<&str, Refusal> {
    let refuse = |status, what: &str| Refusal::new(status, format!("the manifest blob {what}"));
    let word = |at: usize| -> Option<u32> {
        let bytes = section.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let size_error = || refuse(Status::BadSize, "has a bad size");
    if section.len() < HEADER_SIZE {
        return Err(size_error());
    }
    if !section.starts_with(b"PLMD") {
        return Err(refuse(Status::BadMagic, "has a wrong magic number"));
    }
    // The version and the flags share a word.
    let version_and_flags = word(4).ok_or_else(size_error)?;
    if version_and_flags & 0xffff != 1 {
        return Err(refuse(Status::BadVersion, "has another ABI version"));
    }
    if version_and_flags >> 16 != 0 || word(12) != Some(0) {
        return Err(refuse(
            Status::InvalidArgument,
            "has a reserved field that is not 0",
        ));
    }
    let size = word(8).and_then(|size| usize::try_from(size).ok());
    let size = size.filter(|size| (BLOB_SIZE..=section.len()).contains(size));
    let (blob, padding) = section.split_at(size.ok_or_else(size_error)?);
    if blob.len() > MAX_BLOB_SIZE {
        return Err(refuse(Status::LimitExceeded, "is larger than 65536 bytes"));
    }
    let span = || -> Option<&[u8]> {
        let start = usize::try_from(word(16)?).ok()?;
        let length = usize::try_from(word(20)?).ok()?;
        match (start, length) {
            (0, 0) => Some(&[]),
            (_, 0) => None,
            (start, _) if start < BLOB_SIZE => None,
            _ => blob.get(start..start.checked_add(length)?),
        }
    };
    let json = span().ok_or_else(|| refuse(Status::BadLength, "names JSON outside itself"))?;
    let json = std::str::from_utf8(json)
        .map_err(|_| refuse(Status::InvalidUtf8, "holds JSON that is not UTF-8"))?;
    if padding.iter().any(|&byte| byte != 0) {
        return Err(refuse(
            Status::InvalidArgument,
            "is followed by bytes that are not 0",
        ));
    }
    Ok(json)
}
