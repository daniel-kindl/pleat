//! Open and save without a UI (spec R-005). UTF-8 only for now: encodings,
//! byte order marks other than UTF-8's and atomic save come with R-008 and
//! R-011 (plan increment 8).

use std::io;
use std::path::Path;

use crate::{TextBuffer, TextStorage};

impl<S: TextStorage> TextBuffer<S> {
    /// Reads the UTF-8 file at `path` into a new buffer, byte for byte: line
    /// breaks and a UTF-8 byte order mark stay as they are.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be read, or with
    /// [`io::ErrorKind::InvalidData`] if it is not UTF-8.
    pub fn open(path: &Path) -> io::Result<Self> {
        let bytes = std::fs::read(path)?;
        let text = String::from_utf8(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the file is not UTF-8; other encodings are not supported yet",
            )
        })?;
        Ok(Self::from_text(&text))
    }

    /// Writes the text to `path`, byte for byte. A plain write; atomic save
    /// comes with R-011.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        std::fs::write(path, self.text())
    }
}
