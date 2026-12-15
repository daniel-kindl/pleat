//! Extended grapheme cluster boundaries on a rope (UAX #29).
//!
//! The rope stores its text in chunks, and a cluster can span two chunks.
//! `GraphemeCursor` reads the text one chunk at a time and asks for the
//! neighbouring chunk when it needs more context, so the text is never
//! copied into one string.

use ropey::Rope;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

/// The first cluster boundary after `offset`, or the text length if there is
/// none. `offset` must be a character boundary.
pub fn next_boundary(rope: &Rope, offset: usize) -> usize {
    let len = rope.len_bytes();
    if offset >= len {
        return len;
    }
    let (mut chunk, mut chunk_start, _, _) = rope.chunk_at_byte(offset);
    let mut cursor = GraphemeCursor::new(offset, len, true);
    loop {
        match cursor.next_boundary(chunk, chunk_start) {
            Ok(Some(boundary)) => return boundary,
            Ok(None) => return len,
            Err(GraphemeIncomplete::NextChunk) => {
                chunk_start += chunk.len();
                chunk = rope.chunk_at_byte(chunk_start).0;
            }
            Err(GraphemeIncomplete::PreContext(context_end)) => {
                let (context, context_start, _, _) = rope.chunk_at_byte(context_end - 1);
                cursor.provide_context(context, context_start);
            }
            Err(GraphemeIncomplete::PrevChunk | GraphemeIncomplete::InvalidOffset) => {
                unreachable!("forward grapheme search asked for a previous chunk or a bad offset")
            }
        }
    }
}

/// The last cluster boundary before `offset`, or 0 if there is none.
/// `offset` must be a character boundary.
pub fn previous_boundary(rope: &Rope, offset: usize) -> usize {
    if offset == 0 {
        return 0;
    }
    let (mut chunk, mut chunk_start, _, _) = rope.chunk_at_byte(offset);
    let mut cursor = GraphemeCursor::new(offset, rope.len_bytes(), true);
    loop {
        match cursor.prev_boundary(chunk, chunk_start) {
            Ok(Some(boundary)) => return boundary,
            Ok(None) => return 0,
            Err(GraphemeIncomplete::PrevChunk) => {
                let (previous, previous_start, _, _) = rope.chunk_at_byte(chunk_start - 1);
                chunk = previous;
                chunk_start = previous_start;
            }
            Err(GraphemeIncomplete::PreContext(context_end)) => {
                let (context, context_start, _, _) = rope.chunk_at_byte(context_end - 1);
                cursor.provide_context(context, context_start);
            }
            Err(GraphemeIncomplete::NextChunk | GraphemeIncomplete::InvalidOffset) => {
                unreachable!("backward grapheme search asked for a next chunk or a bad offset")
            }
        }
    }
}
