//! A fast look at the lines of a document for places between two blocks. The parser
//! takes too long to read all of a large document (`docs/abi/v1.md`, section 11.15).
//!
//! It only finds a place that is surely right, and stops where it is not sure. Then the
//! parser goes on.

/// A line that begins a block of the document itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub offset: usize,
    /// The number of the line.
    pub line: usize,
}

/// The places in `text`, which begins with a block. `lines` are where its lines begin.
///
/// A place is a line after an empty one that begins with neither a space nor the mark
/// of a quote or an item: what is inside of an item has at least two spaces. So only a
/// fence and some blocks of HTML of the document itself can go on there.
pub fn places(text: &str, lines: &[usize]) -> Vec<Place> {
    let mut places = Vec::new();
    // The character and the length of the fence that is open.
    let mut fence: Option<(u8, usize)> = None;
    // A quote or an item can go on.
    let mut is_inside = false;
    // A block of HTML can go on, up to an empty line.
    let mut is_html = false;
    let mut was_empty = false;
    for (line, start) in lines.iter().copied().enumerate() {
        let end = lines.get(line + 1).copied().unwrap_or(text.len());
        let bytes = text.as_bytes()[start..end].trim_ascii_end();
        let spaces = bytes.iter().take_while(|byte| **byte == b' ').count();
        let content = &bytes[spaces..];
        let Some(first) = content.first().copied() else {
            if fence.is_none() {
                (was_empty, is_html) = (true, false);
            }
            continue;
        };
        let count = content.iter().take_while(|byte| **byte == first).count();
        if let Some((mark, length)) = fence {
            // For the parser, only spaces can be behind the marks.
            let line = text[start..end].trim_end_matches(['\r', '\n']);
            let is_end = count == content.len() && line.trim_end_matches(' ').len() == bytes.len();
            if spaces < 4 && first == mark && count >= length && is_end {
                fence = None;
            }
            continue;
        }
        let is_mark = matches!(first, b'-' | b'+' | b'*' | b'>' | b'0'..=b'9');
        if std::mem::take(&mut was_empty) && spaces == 0 && first != b'\t' && !is_mark {
            places.push(Place {
                offset: start,
                line,
            });
            is_inside = false;
        }
        if spaces > 3 {
            continue;
        }
        is_inside |= is_mark;
        let is_fence = match first {
            b'`' => count > 2 && !content[count..].contains(&b'`'),
            b'~' => count > 2,
            _ => false,
        };
        if is_fence {
            if is_inside || is_html {
                break;
            }
            fence = Some((first, count));
        }
        if first == b'<' {
            if goes_over_empty_lines(content) {
                break;
            }
            is_html = true;
        }
    }
    places
}

/// Whether a block of HTML can begin so that does not end at an empty line.
fn goes_over_empty_lines(line: &[u8]) -> bool {
    let has = |name: &[u8]| {
        let own = line.get(1..=name.len());
        own.is_some_and(|own| own.eq_ignore_ascii_case(name))
    };
    has(b"!") || has(b"?") || has(b"pre") || has(b"script") || has(b"style") || has(b"textarea")
}
