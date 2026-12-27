//! The addresses that GitHub Flavored Markdown finds in a text without any
//! mark (its section 6.9).

use std::ops::Range;

/// Where the addresses in `text` are, sorted.
pub fn find(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let bytes = text.as_bytes();
    let mut at = 0;
    let mut bad = 0;
    while let Some(next) = bytes[at..]
        .iter()
        .position(|byte| matches!(byte, b':' | b'w' | b'W' | b'@'))
    {
        let mark = at + next;
        at = mark + 1;
        let first = found.last().map_or(0, |last: &Range<usize>| last.end);
        let link = match bytes[mark] {
            b':' => with_scheme(text, first, mark, &mut bad),
            b'@' => mail(text, first, mark),
            _ => begins(text, first, mark)
                .then(|| end_of_address(text, mark, "www.", &mut bad))
                .flatten()
                .map(|end| mark..end),
        };
        if let Some(link) = link {
            at = link.end;
            found.push(link);
        }
    }
    found
}

/// Whether an address can begin at `at`: at the beginning, after a blank or
/// after one of `*`, `_`, `~` and `(`.
fn begins(text: &str, first: usize, at: usize) -> bool {
    let before = text[first..at].chars().next_back();
    if before.is_none() && first > 0 {
        return false;
    }
    before.is_none_or(|c| c.is_whitespace() || matches!(c, '*' | '_' | '~' | '('))
}

/// The address with the colon at `colon`, as in `https://a.b`.
fn with_scheme(text: &str, first: usize, colon: usize, bad: &mut usize) -> Option<Range<usize>> {
    for scheme in ["https", "http", "ftp"] {
        let Some(start) = colon.checked_sub(scheme.len()) else {
            continue;
        };
        let has_scheme = text
            .get(start..colon)
            .is_some_and(|before| before.eq_ignore_ascii_case(scheme));
        if start >= first && has_scheme && begins(text, first, start) {
            let end = end_of_address(text, colon, "://", bad)?;
            return Some(start..end);
        }
    }
    None
}

/// The end of the address whose domain comes after `mark` at `at`, if it is a
/// valid one.
///
/// No domain that begins before `bad` is valid. Without that, a long domain with
/// many beginnings would be read again for each of them.
fn end_of_address(text: &str, at: usize, mark: &str, bad: &mut usize) -> Option<usize> {
    let begin = text.get(at..at + mark.len())?;
    if !begin.eq_ignore_ascii_case(mark) {
        return None;
    }
    let start = at + mark.len();
    if start < *bad {
        return None;
    }
    let rest = &text[start..];
    let is_domain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    let domain = &rest[..rest.find(|c| !is_domain(c)).unwrap_or(rest.len())];
    let domain = domain.trim_end_matches('.');
    let mut parts = domain.rsplit('.');
    let (last, before) = (parts.next()?, parts.next());
    // `www.` is a part itself.
    let has_two = before.is_some() || mark == "www.";
    let has_mark = last.contains('_') || before.is_some_and(|part| part.contains('_'));
    if last.is_empty() || !has_two || has_mark {
        // Each that begins before its last two parts ends with the same two.
        let two = before.map_or(domain.len(), |part| part.len() + 1 + last.len());
        *bad = start + domain.len() - two + 1;
        return None;
    }
    let is_out = |c: char| c.is_whitespace() || c == '<';
    let address = &rest[..rest.find(is_out).unwrap_or(rest.len())];
    Some(start + without_end(address).len())
}

/// The address without what belongs to the sentence around it.
fn without_end(mut address: &str) -> &str {
    let count = |text: &str, mark| text.bytes().filter(|byte| *byte == mark).count();
    // Neither `&copy;` nor the marks below have one that opens.
    let open = count(address, b'(');
    let mut closed = count(address, b')');
    while let Some(last) = address.chars().next_back() {
        let shorter = &address[..address.len() - last.len_utf8()];
        match last {
            '?' | '!' | '.' | ',' | ':' | '*' | '_' | '~' | '\'' | '"' => address = shorter,
            ')' if closed > open => {
                closed -= 1;
                address = shorter;
            }
            ';' => {
                // `&copy;` after an address is a character of the text.
                let name = shorter.trim_end_matches(|c: char| c.is_ascii_alphanumeric());
                if name.len() == shorter.len() || !name.ends_with('&') {
                    return address;
                }
                address = &name[..name.len() - 1];
            }
            _ => break,
        }
    }
    address
}

/// The address with the `@` at `at`, as in `a.b@c.d`.
fn mail(text: &str, first: usize, at: usize) -> Option<Range<usize>> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+');
    let name = text[first..at].trim_end_matches(is_name);
    let start = first + name.len();
    let is_domain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let rest = &text[at + 1..];
    let domain = &rest[..rest.find(|c| !is_domain(c)).unwrap_or(rest.len())];
    let domain = domain.trim_end_matches('.');
    let is_valid = start < at && domain.contains('.') && !domain.ends_with(['-', '_']);
    is_valid.then(|| start..at + 1 + domain.len())
}
