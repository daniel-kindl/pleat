//! A file as the editor reads it.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::strings;
use pleat_files::external::Known;
use pleat_files::{FileFormat, ReadOnlyReason, TextEncoding};
use pleat_kernel::Buffer;

/// A file's text with the format it was read in.
#[derive(Default)]
pub struct Document {
    pub(super) buffer: Buffer,
    pub(super) format: FileFormat,
    /// Set when the file must not be saved over (spec R-008).
    pub(super) read_only: Option<ReadOnlyReason>,
    /// What was known of the file when it was read.
    pub(super) known: Known,
}

impl Document {
    /// What was read of a file, in `encoding` or in the detected one.
    fn of((bytes, known): (Vec<u8>, Known), encoding: Option<TextEncoding>) -> Self {
        let decoded = pleat_files::decode(bytes, encoding);
        Self {
            buffer: Buffer::from_text(&decoded.text),
            format: decoded.format,
            read_only: decoded.read_only,
            known,
        }
    }

    /// Whether it is a file, and no new document.
    pub fn is_file(&self) -> bool {
        self.known != Known::Absent
    }

    /// An untitled document with a text of Pleat.
    pub(super) fn with_text(text: &str) -> Self {
        Self {
            buffer: Buffer::from_text(text),
            ..Self::default()
        }
    }
}

/// Reads the file named at startup. A missing file gives an empty UTF-8
/// document; save creates it.
///
/// # Errors
///
/// Fails if the file cannot be read.
pub fn load(path: &Path) -> io::Result<Document> {
    match read_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Document::default()),
        result => result,
    }
}

/// Reads an existing file and detects its encoding: a missing file is an
/// error, as when the file picked in the Open dialog is gone before it is
/// read.
///
/// # Errors
///
/// Fails if the file cannot be read. Bytes that are invalid in the encoding
/// do not fail: the document opens read-only.
pub fn read_file(path: &Path) -> io::Result<Document> {
    read_file_as(path, None)
}

static FILES_READ: AtomicUsize = AtomicUsize::new(0);

/// How many files the process has read as documents, for the smoke driver
/// (AC-029).
pub fn files_read() -> usize {
    FILES_READ.load(Ordering::Relaxed)
}

/// Reads an existing file in `encoding`, or in the detected one.
pub fn read_file_as(path: &Path, encoding: Option<TextEncoding>) -> io::Result<Document> {
    FILES_READ.fetch_add(1, Ordering::Relaxed);
    pleat_files::external::read(path).map(|read| Document::of(read, encoding))
}

/// Reads the file that is open, whatever is at its path by now.
pub(super) fn read_open(file: &File) -> io::Result<Document> {
    FILES_READ.fetch_add(1, Ordering::Relaxed);
    pleat_files::external::read_open(file).map(|read| Document::of(read, None))
}

/// Whether `text` differs from what its file holds: `file` is the file's
/// text, or None for an untitled document. A file that does not exist yet,
/// like an untitled document, holds nothing; one that cannot be read
/// counts as different, so nothing is lost on a guess.
pub fn differs_from_file(text: &str, file: Option<io::Result<String>>) -> bool {
    match file {
        Some(Ok(file)) => file != text,
        Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => true,
        None | Some(Err(_)) => !text.is_empty(),
    }
}

/// The encoding's name, and whether a BOM is written.
pub fn format_name(format: FileFormat) -> String {
    let name = format.encoding.name();
    if format.bom {
        strings::with_bom(&name)
    } else {
        name.to_owned()
    }
}

/// The warning a read-only document shows. Offsets count bytes from the
/// start of the file.
pub fn read_only_warning(reason: ReadOnlyReason, format: FileFormat) -> String {
    let encoding = format.encoding.name();
    let problem = match reason {
        ReadOnlyReason::InvalidBytes { offset } => strings::invalid_bytes(&encoding, &offset),
        ReadOnlyReason::WouldChange { offset } => strings::would_change(&encoding, &offset),
    };
    strings::read_only(&problem)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{load, read_file};

    #[test]
    fn text_differs_from_its_file_only_when_edits_would_be_lost() {
        use std::io;
        let missing = || Some(Err(io::Error::from(io::ErrorKind::NotFound)));
        let unreadable = || Some(Err(io::Error::from(io::ErrorKind::PermissionDenied)));
        assert!(!super::differs_from_file("a", Some(Ok("a".to_owned()))));
        assert!(super::differs_from_file("a", Some(Ok("b".to_owned()))));
        // A file not created yet holds nothing, as an untitled document.
        assert!(!super::differs_from_file("", missing()));
        assert!(super::differs_from_file("a", missing()));
        assert!(!super::differs_from_file("", None));
        assert!(super::differs_from_file("a", None));
        assert!(super::differs_from_file("", unreadable()));
    }

    #[test]
    fn only_the_startup_file_may_be_missing() {
        let missing = std::env::temp_dir().join("pleat-test-no-such-file.txt");
        assert_eq!(
            load(&missing).map(|document| document.buffer.text()).ok(),
            Some(String::new())
        );
        assert_eq!(
            read_file(&missing)
                .map(|_| ())
                .map_err(|error| error.kind()),
            Err(io::ErrorKind::NotFound)
        );
    }
}
