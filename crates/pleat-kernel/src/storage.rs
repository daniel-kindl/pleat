//! Text storage behind the buffer (spec R-006).
//!
//! [`TextBuffer`](crate::TextBuffer) keeps its text in a [`TextStorage`]. The
//! rope is the default backend; another backend implements the same trait and
//! passes the same contract tests, so the edit semantics of the buffer do not
//! depend on the backend.

use std::fmt::Debug;
use std::ops::Range;

use ropey::Rope;

/// Storage for the text of a buffer.
///
/// All offsets are UTF-8 byte offsets. The buffer checks every offset and
/// range before it calls a method that takes one: an offset is at most
/// [`len`](Self::len) and lies on a character boundary, unless the method
/// says otherwise. Lines end at LF, CRLF or CR (spec R-008); an empty text
/// has one line, and a final line break starts an empty last line.
/// [`Default`] gives storage with an empty text.
pub trait TextStorage: Clone + Debug + Default {
    /// Storage that holds `text`.
    fn from_text(text: &str) -> Self;

    /// The text length in bytes.
    fn len(&self) -> usize;

    /// Whether the text is empty.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether `offset` (at most [`len`](Self::len)) lies on a character
    /// boundary.
    fn is_char_boundary(&self, offset: usize) -> bool;

    /// The byte at `offset`, which is below [`len`](Self::len) but need not
    /// be a character boundary.
    fn byte(&self, offset: usize) -> u8;

    /// The text in a checked `range`.
    fn slice(&self, range: Range<usize>) -> String;

    /// Appends the whole text to `out`.
    fn write_to(&self, out: &mut String);

    /// Replaces the text in a checked `range` with `text`.
    fn splice(&mut self, range: Range<usize>, text: &str);

    /// The number of lines.
    fn len_lines(&self) -> usize;

    /// The byte offset where `line` (below [`len_lines`](Self::len_lines))
    /// starts.
    fn line_to_byte(&self, line: usize) -> usize;

    /// The line that holds `offset`. A line break belongs to the line it
    /// ends; the end of the text belongs to the last line.
    fn byte_to_line(&self, offset: usize) -> usize;

    /// The text length in UTF-16 code units.
    fn len_utf16(&self) -> usize;

    /// The UTF-16 code unit offset of byte offset `offset`.
    fn byte_to_utf16(&self, offset: usize) -> usize;

    /// The byte offset of UTF-16 offset `utf16` (at most
    /// [`len_utf16`](Self::len_utf16)); one between the two halves of a
    /// surrogate pair gives the start of that character.
    fn utf16_to_byte(&self, utf16: usize) -> usize;

    /// The chunk that holds byte `offset`, and the byte offset where the
    /// chunk starts. `offset` need not be a character boundary. At
    /// [`len`](Self::len) of a non-empty text, the last chunk; for an empty
    /// text, `("", 0)`. Chunks are non-empty unless the text is empty, start
    /// and end on character boundaries, and cover the text in order.
    fn chunk_at(&self, offset: usize) -> (&str, usize);
}

/// The default backend: a Ropey rope.
#[derive(Clone, Debug, Default)]
pub struct RopeStorage {
    rope: Rope,
}

impl TextStorage for RopeStorage {
    fn from_text(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
        }
    }

    fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        self.rope.char_to_byte(self.rope.byte_to_char(offset)) == offset
    }

    fn byte(&self, offset: usize) -> u8 {
        self.rope.byte(offset)
    }

    fn slice(&self, range: Range<usize>) -> String {
        self.rope.byte_slice(range).to_string()
    }

    fn write_to(&self, out: &mut String) {
        out.reserve(self.rope.len_bytes());
        for chunk in self.rope.chunks() {
            out.push_str(chunk);
        }
    }

    fn splice(&mut self, range: Range<usize>, text: &str) {
        let start = self.rope.byte_to_char(range.start);
        let end = self.rope.byte_to_char(range.end);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
    }

    fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    fn line_to_byte(&self, line: usize) -> usize {
        self.rope.line_to_byte(line)
    }

    fn byte_to_line(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset)
    }

    fn len_utf16(&self) -> usize {
        self.rope.len_utf16_cu()
    }

    fn byte_to_utf16(&self, offset: usize) -> usize {
        self.rope.char_to_utf16_cu(self.rope.byte_to_char(offset))
    }

    fn utf16_to_byte(&self, utf16: usize) -> usize {
        self.rope.char_to_byte(self.rope.utf16_cu_to_char(utf16))
    }

    fn chunk_at(&self, offset: usize) -> (&str, usize) {
        let (chunk, start, _, _) = self.rope.chunk_at_byte(offset);
        (chunk, start)
    }
}
