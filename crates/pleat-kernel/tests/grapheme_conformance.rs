//! Unicode 18 grapheme cluster conformance (spec R-008, AC-008, plan
//! increment 8a): every case of the pinned `GraphemeBreakTest.txt` must give
//! the same caret stops for the kernel's grapheme movement, left and right.
//! The file is checked in with its SHA-256 so the data cannot drift.

use pleat_kernel::{Buffer, Selection};

const DATA: &str = include_str!("data/GraphemeBreakTest-18.0.0.txt");
const SHA256: &str = "b0cf047ee94485bbdc846de2b902f5f8a815f6b674f9d04223cddadd91c9df31";

/// One test line: the text and the byte offsets where clusters break,
/// both ends included.
fn parse(line: &str) -> Option<(String, Vec<usize>)> {
    let data = line.split('#').next()?.trim();
    if data.is_empty() {
        return None;
    }
    let mut text = String::new();
    let mut breaks = Vec::new();
    for token in data.split_whitespace() {
        match token {
            "÷" => breaks.push(text.len()),
            "×" => {}
            hex => {
                let value =
                    u32::from_str_radix(hex, 16).unwrap_or_else(|error| panic!("{hex}: {error}"));
                text.push(
                    char::from_u32(value).unwrap_or_else(|| panic!("{hex} is not a scalar value")),
                );
            }
        }
    }
    Some((text, breaks))
}

fn stops_right(text: &str) -> Vec<usize> {
    let mut buffer = Buffer::from_text(text);
    let mut stops = vec![0];
    while buffer.selection().head() < text.len() {
        let before = buffer.selection().head();
        buffer.move_right(false);
        let after = buffer.selection().head();
        assert!(
            after > before,
            "{text:?}: the caret did not move right from {before}"
        );
        stops.push(after);
    }
    stops
}

fn stops_left(text: &str) -> Vec<usize> {
    let mut buffer = Buffer::from_text(text);
    buffer
        .set_selection(Selection::caret(text.len()))
        .unwrap_or_else(|error| panic!("{error}"));
    let mut stops = vec![text.len()];
    while buffer.selection().head() > 0 {
        let before = buffer.selection().head();
        buffer.move_left(false);
        let after = buffer.selection().head();
        assert!(
            after < before,
            "{text:?}: the caret did not move left from {before}"
        );
        stops.push(after);
    }
    stops.reverse();
    stops
}

#[test]
fn the_data_is_the_pinned_unicode_18_file() {
    assert!(DATA.starts_with("# GraphemeBreakTest-18.0.0.txt"));
    assert_eq!(pleat_fixtures::to_hex(&sha256(DATA.as_bytes())), SHA256);
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

#[test]
fn caret_stops_match_every_unicode_18_case() {
    let mut cases = 0;
    let mut failures = Vec::new();
    for (number, line) in DATA.lines().enumerate() {
        let Some((text, breaks)) = parse(line) else {
            continue;
        };
        cases += 1;
        let right = stops_right(&text);
        let left = stops_left(&text);
        if right != breaks || left != breaks {
            failures.push(format!(
                "line {}: {} want {breaks:?}, right {right:?}, left {left:?}",
                number + 1,
                line.split('#').next().unwrap_or_default().trim()
            ));
        }
    }
    assert_eq!(cases, 853, "every case of the file ran");
    assert!(
        failures.is_empty(),
        "{} of {cases} cases fail:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
