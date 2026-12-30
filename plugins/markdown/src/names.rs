//! The names of the links that a part defines and looks up (`docs/abi/v1.md`,
//! section 11.15).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use pulldown_cmark::{BrokenLink, Event, LinkType, Parser, Tag};
use unicase::UniCase;

use crate::state::State;
use crate::tree::extensions;

/// What Pleat takes of a part.
const MOST_NAMES: usize = 256;
const MOST_LENGTH: usize = 4_096;
/// The end of an address that is longer.
const CUT: char = '\u{2026}';

/// The one way to write a label: the parser compares them without case, with the same
/// table.
pub fn name(label: &str) -> String {
    UniCase::new(label).to_folded_case()
}

/// Whether the link names a definition by its label.
pub const fn is_by_name(link: LinkType) -> bool {
    matches!(
        link,
        LinkType::Reference
            | LinkType::ReferenceUnknown
            | LinkType::Collapsed
            | LinkType::CollapsedUnknown
            | LinkType::Shortcut
            | LinkType::ShortcutUnknown
    )
}

/// Reads `text`, whose labels are in `names`. The first ones of `text` itself count
/// only if they are not there.
pub fn parser<'a>(
    text: &'a str,
    names: &'a HashMap<String, String>,
) -> Parser<
    'a,
    impl FnMut(BrokenLink<'a>) -> Option<(pulldown_cmark::CowStr<'a>, pulldown_cmark::CowStr<'a>)>,
> {
    let known = move |link: BrokenLink<'a>| {
        let address = names.get(&name(&link.reference))?;
        Some((address.as_str().into(), "".into()))
    };
    Parser::new_with_broken_link_callback(text, extensions(), Some(known))
}

/// The address of a definition. Only an image shows it. One that is too long gets a mark at
/// its end, so that nobody takes it for the whole one.
fn address(own: &str) -> String {
    if own.len() <= MOST_LENGTH {
        return own.to_owned();
    }
    let end = own.floor_char_boundary(MOST_LENGTH - CUT.len_utf8());
    let mut address = own[..end].to_owned();
    address.push(CUT);
    address
}

/// The names that a part defines, with their addresses, and those that it looks up.
pub fn of_part(source: &str, state: &State) -> (Vec<(String, String)>, Vec<String>) {
    if !source.contains('[') {
        return (Vec::new(), Vec::new());
    }
    let text = state.opening() + source;
    let used = RefCell::new(Vec::new());
    let missing = |link: BrokenLink| {
        used.borrow_mut().push(name(&link.reference));
        None
    };
    let parser = Parser::new_with_broken_link_callback(&text, extensions(), Some(missing));
    let definitions = parser.reference_definitions().iter();
    let mut found: Vec<_> = definitions
        .map(|(label, link)| (link.span.start, name(label), address(&link.dest)))
        .collect();
    found.sort_unstable();
    for event in parser {
        if let Event::Start(Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. }) =
            event
            && is_by_name(link_type)
        {
            used.borrow_mut().push(name(&id));
        }
    }
    let mut known = HashSet::new();
    let mut defines = Vec::new();
    for (_, name, address) in found {
        if name.len() <= MOST_LENGTH && defines.len() < MOST_NAMES && known.insert(name.clone()) {
            defines.push((name, address));
        }
    }
    known.clear();
    let mut looked_up = Vec::new();
    for name in used.into_inner() {
        if name.len() <= MOST_LENGTH && looked_up.len() < MOST_NAMES && known.insert(name.clone()) {
            looked_up.push(name);
        }
    }
    (defines, looked_up)
}
