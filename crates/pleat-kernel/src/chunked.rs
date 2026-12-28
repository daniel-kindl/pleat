//! The second storage backend (spec R-006): the text as a list of UTF-8
//! chunks of bounded size, each with its own line break and UTF-16 counts.
//!
//! The editor does not use it. It proves that [`TextStorage`] does not
//! depend on the rope: it passes the same contract suite as
//! [`RopeStorage`](crate::RopeStorage). Lookups walk the chunk list, so they
//! cost time linear in the number of chunks.

use std::ops::Range;

use crate::storage::TextStorage;

/// A text in chunks of at most about `MAX` bytes.
///
/// Every chunk starts and ends on a character boundary, and no chunk ends
/// between the CR and the LF of a CRLF, so each chunk counts its own line
/// breaks. A chunk can exceed `MAX` by less than one character, or by the LF
/// of a CRLF. Only the text of an empty storage has an empty chunk.
#[derive(Clone, Debug)]
pub struct ChunkedStorage<const MAX: usize = 1024> {
    chunks: Vec<Chunk>,
    len: usize,
}

#[derive(Clone, Debug, Default)]
struct Chunk {
    text: String,
    breaks: usize,
    utf16: usize,
}

impl Chunk {
    fn new(text: String) -> Self {
        Self {
            breaks: line_breaks(&text),
            utf16: text.encode_utf16().count(),
            text,
        }
    }
}

/// The line breaks in `text`: LF, CR and CRLF, a CRLF counted once. A CR at
/// the end counts, because no chunk ends inside a CRLF.
fn line_breaks(text: &str) -> usize {
    let bytes = text.as_bytes();
    bytes
        .iter()
        .enumerate()
        .filter(|&(index, &byte)| {
            byte == b'\n' || (byte == b'\r' && bytes.get(index + 1) != Some(&b'\n'))
        })
        .count()
}

/// The end offsets of the line breaks in `text`, in order.
fn break_ends(text: &str) -> impl Iterator<Item = usize> + '_ {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().filter_map(move |(index, &byte)| {
        let ends = byte == b'\n' || (byte == b'\r' && bytes.get(index + 1) != Some(&b'\n'));
        ends.then_some(index + 1)
    })
}

impl<const MAX: usize> Default for ChunkedStorage<MAX> {
    fn default() -> Self {
        Self {
            chunks: vec![Chunk::default()],
            len: 0,
        }
    }
}

impl<const MAX: usize> ChunkedStorage<MAX> {
    /// Splits `text` into chunks of at most about `MAX` bytes.
    fn split(text: &str) -> Vec<Chunk> {
        let mut chunks = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let mut end = MAX.max(1).min(rest.len());
            while !rest.is_char_boundary(end) {
                end += 1;
            }
            if rest.as_bytes()[end - 1] == b'\r' && rest.as_bytes().get(end) == Some(&b'\n') {
                end += 1;
            }
            chunks.push(Chunk::new(rest[..end].to_owned()));
            rest = &rest[end..];
        }
        chunks
    }

    /// The index of the chunk that holds byte `offset`, and where it starts.
    /// At the end of the text, the last chunk.
    fn locate(&self, offset: usize) -> (usize, usize) {
        let mut start = 0;
        for (index, chunk) in self.chunks.iter().enumerate() {
            let end = start + chunk.text.len();
            if offset < end || index + 1 == self.chunks.len() {
                return (index, start);
            }
            start = end;
        }
        unreachable!("the chunk list is never empty")
    }
}

impl<const MAX: usize> TextStorage for ChunkedStorage<MAX> {
    fn from_text(text: &str) -> Self {
        let chunks = Self::split(text);
        if chunks.is_empty() {
            return Self::default();
        }
        Self {
            chunks,
            len: text.len(),
        }
    }

    fn len(&self) -> usize {
        self.len
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        let (index, start) = self.locate(offset);
        self.chunks[index].text.is_char_boundary(offset - start)
    }

    fn byte(&self, offset: usize) -> u8 {
        let (index, start) = self.locate(offset);
        self.chunks[index].text.as_bytes()[offset - start]
    }

    fn slice(&self, range: Range<usize>) -> String {
        let mut out = String::with_capacity(range.len());
        let mut start = 0;
        for chunk in &self.chunks {
            let end = start + chunk.text.len();
            if end > range.start && start < range.end {
                let from = range.start.max(start) - start;
                let to = range.end.min(end) - start;
                out.push_str(&chunk.text[from..to]);
            }
            start = end;
        }
        out
    }

    fn write_to(&self, out: &mut String) {
        out.reserve(self.len);
        for chunk in &self.chunks {
            out.push_str(&chunk.text);
        }
    }

    fn splice(&mut self, range: Range<usize>, text: &str) {
        // Rebuild the chunks that the range touches, with the neighbour on
        // each side, so that a CRLF that the edit joins or splits at a chunk
        // edge is never left across two chunks.
        let (first, first_start) = self.locate(range.start);
        let (last, _) = self.locate(range.end);
        let from = first.saturating_sub(1);
        let to = (last + 1).min(self.chunks.len() - 1);
        let from_start = if from < first {
            first_start - self.chunks[from].text.len()
        } else {
            first_start
        };
        let mut joined = String::new();
        for chunk in &self.chunks[from..=to] {
            joined.push_str(&chunk.text);
        }
        let local = range.start - from_start..range.end - from_start;
        joined.replace_range(local, text);
        let rebuilt = Self::split(&joined);
        self.chunks.splice(from..=to, rebuilt);
        if self.chunks.is_empty() {
            self.chunks.push(Chunk::default());
        }
        self.len = self.len - range.len() + text.len();
    }

    fn len_lines(&self) -> usize {
        self.chunks.iter().map(|chunk| chunk.breaks).sum::<usize>() + 1
    }

    fn line_to_byte(&self, line: usize) -> usize {
        if line == 0 {
            return 0;
        }
        let mut seen = 0;
        let mut start = 0;
        for chunk in &self.chunks {
            if seen + chunk.breaks >= line {
                let end = break_ends(&chunk.text)
                    .nth(line - seen - 1)
                    .unwrap_or_else(|| unreachable!("the chunk counts this break"));
                return start + end;
            }
            seen += chunk.breaks;
            start += chunk.text.len();
        }
        self.len
    }

    fn byte_to_line(&self, offset: usize) -> usize {
        let mut line = 0;
        let mut start = 0;
        for chunk in &self.chunks {
            let end = start + chunk.text.len();
            if offset < end {
                return line
                    + break_ends(&chunk.text)
                        .take_while(|&break_end| start + break_end <= offset)
                        .count();
            }
            line += chunk.breaks;
            start = end;
        }
        line
    }

    fn len_utf16(&self) -> usize {
        self.chunks.iter().map(|chunk| chunk.utf16).sum()
    }

    fn byte_to_utf16(&self, offset: usize) -> usize {
        let (index, start) = self.locate(offset);
        let before: usize = self.chunks[..index].iter().map(|chunk| chunk.utf16).sum();
        before
            + self.chunks[index].text[..offset - start]
                .encode_utf16()
                .count()
    }

    fn utf16_to_byte(&self, utf16: usize) -> usize {
        let mut units = 0;
        let mut start = 0;
        for chunk in &self.chunks {
            if units + chunk.utf16 > utf16 {
                for (offset, character) in chunk.text.char_indices() {
                    let next = units + character.len_utf16();
                    if next > utf16 {
                        return start + offset;
                    }
                    units = next;
                }
            }
            units += chunk.utf16;
            start += chunk.text.len();
        }
        self.len
    }

    fn chunk_at(&self, offset: usize) -> (&str, usize) {
        let (index, start) = self.locate(offset);
        (&self.chunks[index].text, start)
    }
}

#[cfg(test)]
mod tests {
    use super::{ChunkedStorage, TextStorage};

    type Tiny = ChunkedStorage<4>;

    fn chunks(storage: &Tiny) -> Vec<&str> {
        storage
            .chunks
            .iter()
            .map(|chunk| chunk.text.as_str())
            .collect()
    }

    #[test]
    fn chunks_hold_whole_characters_and_whole_crlf() {
        let storage = Tiny::from_text("ab\r\ncd\u{1F469}e\r\n");
        assert_eq!(chunks(&storage), ["ab\r\n", "cd\u{1F469}", "e\r\n"]);
        assert_eq!(storage.len_lines(), 3);
    }

    #[test]
    fn a_crlf_over_the_size_stays_in_the_chunk_of_its_cr() {
        assert_eq!(chunks(&Tiny::from_text("abc\r\nxy")), ["abc\r\n", "xy"]);
    }

    #[test]
    fn an_edit_fills_the_rest_of_its_chunk_from_the_next_one() {
        let mut storage = Tiny::from_text("abcdefgh");
        storage.splice(1..3, "");
        assert_eq!(chunks(&storage), ["adef", "gh"]);
    }

    #[test]
    fn an_edit_that_joins_cr_and_lf_across_chunks_keeps_them_together() {
        let mut storage = Tiny::from_text("abc\rxyz\ndef");
        // Removing `xyz` puts the CR before the LF: one CRLF, one break.
        storage.splice(4..7, "");
        let mut text = String::new();
        storage.write_to(&mut text);
        assert_eq!(text, "abc\r\ndef");
        assert_eq!(storage.len_lines(), 2);
        assert!(chunks(&storage).iter().all(|chunk| !chunk.ends_with('\r')));
    }

    #[test]
    fn an_edit_that_empties_the_text_leaves_one_empty_chunk() {
        let mut storage = Tiny::from_text("abcdefgh");
        storage.splice(0..8, "");
        assert_eq!(chunks(&storage), [""]);
        assert_eq!(storage.chunk_at(0), ("", 0));
        assert_eq!(storage.len_lines(), 1);
    }

    #[test]
    fn lookups_cross_chunk_edges() {
        let storage = Tiny::from_text("a\u{1F469}b\ncd\re");
        // Chunks: "a\u{1F469}" (5 bytes), "b\ncd", "\re".
        assert_eq!(storage.byte_to_line(5), 0);
        assert_eq!(storage.byte_to_line(7), 1);
        assert_eq!(storage.line_to_byte(2), 10);
        assert_eq!(storage.byte_to_utf16(5), 3);
        assert_eq!(storage.utf16_to_byte(2), 1);
        assert!(!storage.is_char_boundary(2));
        assert_eq!(storage.chunk_at(5), ("b\ncd", 5));
    }
}
