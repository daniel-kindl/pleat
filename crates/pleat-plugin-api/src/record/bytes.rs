//! Reads and writes the bytes of a record: its header, numbers and spans.

use crate::{ABI_VERSION, Refusal, Status};

pub const HEADER_SIZE: usize = 16;

/// The little-endian `u32` at `at`.
pub fn word(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
}

/// A record whose header is checked: its bytes hold at least the fixed part.
pub struct View<'a> {
    pub bytes: &'a [u8],
    /// What the record is, for the messages.
    pub what: &'static str,
}

impl<'a> View<'a> {
    /// Steps 1 to 5 of section 3.4.
    pub fn new(
        bytes: &'a [u8],
        magic: [u8; 4],
        fixed: usize,
        what: &'static str,
    ) -> Result<Self, Refusal> {
        let view = Self { bytes, what };
        let size_error = || view.refuse(Status::BadSize, "has a bad size");
        let header = bytes.get(..HEADER_SIZE).ok_or_else(size_error)?;
        if header[..4] != magic {
            return Err(view.refuse(Status::BadMagic, "has a wrong magic number"));
        }
        if header[4..6] != ABI_VERSION.to_le_bytes() {
            return Err(view.refuse(Status::BadVersion, "has another ABI version"));
        }
        if header[6..8] != [0; 2] || header[12..] != [0; 4] {
            return Err(view.invalid("has a reserved field that is not 0"));
        }
        if bytes.len() < fixed || word(bytes, 8) != Some(bytes.len()) {
            return Err(size_error());
        }
        Ok(view)
    }

    pub fn refuse(&self, status: Status, reason: &str) -> Refusal {
        Refusal::new(status, format!("{} {reason}", self.what))
    }

    pub fn invalid(&self, reason: &str) -> Refusal {
        self.refuse(Status::InvalidArgument, reason)
    }

    /// Step 6: the count at `at`, at most `limit`.
    pub fn count(&self, at: usize, limit: usize) -> Result<usize, Refusal> {
        word(self.bytes, at)
            .filter(|&count| count <= limit)
            .ok_or_else(|| {
                self.refuse(
                    Status::LimitExceeded,
                    &format!("has more than {limit} entries"),
                )
            })
    }

    /// The little-endian `u64` at `at`, which lies inside the fixed part or
    /// an array that fits.
    pub fn long(&self, at: usize) -> u64 {
        let mut long = [0; 8];
        long.copy_from_slice(&self.bytes[at..at + 8]);
        u64::from_le_bytes(long)
    }

    /// The same for a `u32`.
    pub fn int(&self, at: usize) -> u32 {
        let mut int = [0; 4];
        int.copy_from_slice(&self.bytes[at..at + 4]);
        u32::from_le_bytes(int)
    }

    /// Step 7: the bytes that the span at `at` names, which start at `data`
    /// or later.
    pub fn span(&self, at: usize, data: usize) -> Result<&'a [u8], Refusal> {
        let bytes = match (word(self.bytes, at), word(self.bytes, at + 4)) {
            (Some(0), Some(0)) => Some(&[][..]),
            (Some(start), Some(length)) if start >= data && length > 0 => start
                .checked_add(length)
                .and_then(|end| self.bytes.get(start..end)),
            _ => None,
        };
        bytes.ok_or_else(|| self.refuse(Status::BadLength, "names text outside its data"))
    }

    /// The rules of section 3.3 for a protocol string.
    pub fn protocol(&self, text: &str) -> Result<(), Refusal> {
        if text.starts_with('\u{feff}') || text.contains('\0') {
            return Err(self.invalid("holds text with a byte order mark or a U+0000"));
        }
        Ok(())
    }

    /// Refuses a field without the identifier it must have.
    pub fn identifier(&self, text: &str) -> Result<(), Refusal> {
        if text.is_empty() {
            return Err(self.invalid("has no identifier"));
        }
        Ok(())
    }

    /// The revision and the range that the input of a highlighter or a
    /// transform has at the same places.
    pub fn place(&self) -> Result<(u64, u64, u64), Refusal> {
        let (revision, start, end) = (self.long(24), self.long(32), self.long(40));
        if revision == 0 {
            return Err(self.invalid("has revision 0"));
        }
        if start > end {
            return Err(self.invalid("starts after it ends"));
        }
        Ok((revision, start, end))
    }

    /// Step 8.
    pub fn utf8(&self, text: &'a [u8]) -> Result<&'a str, Refusal> {
        std::str::from_utf8(text)
            .map_err(|_| self.refuse(Status::InvalidUtf8, "holds text that is not UTF-8"))
    }
}

/// A record in the making. A message is far smaller than 4 GiB, so every
/// length fits 32 bits; a larger record gets a size that no reader takes.
pub struct Writer {
    pub bytes: Vec<u8>,
}

impl Writer {
    pub fn new(magic: [u8; 4]) -> Self {
        let mut bytes = magic.to_vec();
        bytes.extend(ABI_VERSION.to_le_bytes());
        // Flags, the size that `finish` sets, and the reserved field.
        bytes.resize(HEADER_SIZE, 0);
        Self { bytes }
    }

    pub fn word(&mut self, value: usize) {
        self.int(u32::try_from(value).unwrap_or(u32::MAX));
    }

    pub fn int(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn long(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn span(&mut self, start: usize, text: &str) {
        self.word(if text.is_empty() { 0 } else { start });
        self.word(text.len());
    }

    pub fn finish(mut self) -> Vec<u8> {
        let size = u32::try_from(self.bytes.len()).unwrap_or(u32::MAX);
        self.bytes[8..12].copy_from_slice(&size.to_le_bytes());
        self.bytes
    }
}
