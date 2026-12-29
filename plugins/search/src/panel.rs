//! The tree of the panel.

use std::fmt::Write;

use pleat_plugin_sdk::Node;
use pleat_strings::search as strings;

use crate::results::{MOST_HITS, PAGE, Source};
use crate::search::{Search, State};

/// The theme tokens of the styles.
pub const STYLES: [&str; 4] = ["text", "muted", "warning", "accent"];
const TEXT: u32 = 0;
const MUTED: u32 = 1;
const WARNING: u32 = 2;
const ACCENT: u32 = 3;

/// The action numbers.
pub const QUERY: u16 = 1;
pub const SCOPE: u16 = 2;
pub const EXPRESSION: u16 = 3;
pub const CASE: u16 = 4;
pub const PREVIOUS: u16 = 5;
pub const NEXT: u16 = 6;
/// That of the first result on the page.
pub const FIRST: u16 = 100;

/// How many pages have their own numbers for the results.
pub const PAGES: usize = 300;

/// The most bytes of a path or a problem that the panel shows.
const MOST_NAME: usize = 200;

/// What the user chose for the next search.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub in_folders: bool,
    pub is_expression: bool,
    pub matches_case: bool,
}

/// The tree with the results from the first number of `shown` on. The second one is the
/// place of their page, for the numbers of the buttons. `texts` are the lines of those
/// that were read already.
pub fn draw(
    options: Options,
    search: Option<&Search>,
    shown: (usize, usize),
    texts: &[String],
) -> Node {
    let mark = |is_on| if is_on { "\u{25a0}" } else { "\u{25a1}" };
    let scope = if options.in_folders {
        strings::IN_FOLDERS
    } else {
        strings::IN_DOCUMENT
    };
    let choice = |action, text: String| {
        let text = Node::text(text).style(MUTED);
        Node::button(action, vec![text])
    };
    let expression = mark(options.is_expression);
    let case = mark(options.matches_case);
    let mut nodes = vec![
        Node::input(QUERY, ""),
        choice(SCOPE, scope.to_owned()),
        choice(EXPRESSION, strings::regular_expression(&expression)),
        choice(CASE, strings::match_case(&case)),
    ];
    if let Some(search) = search {
        nodes.push(state(search));
        add_pages(&mut nodes, search, shown.0);
        add_results(&mut nodes, search, shown, texts);
        for problem in &search.problems {
            nodes.push(Node::text(cut(problem)).style(WARNING));
        }
        if search.more_problems > 0 {
            let count = grouped(search.more_problems);
            let text = strings::not_searched(&count);
            nodes.push(Node::text(text).style(WARNING));
        }
    }
    Node::column(nodes)
}

fn state(search: &Search) -> Node {
    let results = &search.results;
    let count = counted(results.len(), strings::RESULT, strings::RESULTS);
    let (text, style) = match &search.state {
        State::Runs => (strings::searching(&count), MUTED),
        State::Done if results.len() == 0 => (strings::NO_RESULTS.to_owned(), MUTED),
        State::Done if search.document.is_some() => (count, MUTED),
        State::Done => {
            let files = counted(results.files(), strings::FILE, strings::FILES);
            (strings::count_in_files(&count, &files), MUTED)
        }
        State::Full if results.len() >= MOST_HITS => (strings::stopped_over(&count), WARNING),
        State::Full => (strings::stopped_files(&count), WARNING),
        State::Stopped => (strings::stopped(&count), MUTED),
        State::Old if search.document.is_some() => (strings::TEXT_CHANGED.to_owned(), WARNING),
        State::Old => (strings::folders_changed(&count), WARNING),
        State::Failed(problem) => (cut(problem), WARNING),
    };
    Node::text(text).style(style)
}

fn add_pages(nodes: &mut Vec<Node>, search: &Search, first: usize) {
    let count = search.results.len();
    if count <= PAGE {
        return;
    }
    let end = count.min(first + PAGE);
    let place = strings::page(&grouped(first + 1), &grouped(end), &grouped(count));
    nodes.push(Node::text(place).style(MUTED));
    let button = |action, text| Node::button(action, vec![Node::text(text).style(ACCENT)]);
    if first > 0 {
        nodes.push(button(PREVIOUS, strings::PREVIOUS_PAGE));
    }
    if end < count {
        nodes.push(button(NEXT, strings::NEXT_PAGE));
    }
}

/// Each file with its results on the page.
fn add_results(
    nodes: &mut Vec<Node>,
    search: &Search,
    (first, page): (usize, usize),
    texts: &[String],
) {
    let mut last = None;
    let numbers = (FIRST..).skip(page * PAGE);
    for (index, action) in (0..PAGE).zip(numbers) {
        let Some((source, hit)) = search.results.get(first + index) else {
            return;
        };
        if last.as_ref() != Some(&source) {
            if let Source::File { root, path } = &source {
                nodes.push(Node::text(cut(&search.path(*root, path))).style(ACCENT));
            }
            last = Some(source);
        }
        let place = Node::text(format!("{}:{}", hit.line, hit.shown)).style(MUTED);
        // The user can stop the job that reads the lines.
        let text = texts.get(index).map_or("\u{2026}", String::as_str);
        let row = Node::row(vec![place, Node::text(text).style(TEXT)]);
        nodes.push(Node::button(action, vec![row]));
    }
}

/// The end of a long text, which has the name of the file.
fn cut(text: &str) -> String {
    if text.len() <= MOST_NAME {
        return text.to_owned();
    }
    let start = text.ceil_char_boundary(text.len() - MOST_NAME);
    format!("\u{2026}{}", &text[start..])
}

fn counted(count: usize, one: &str, many: &str) -> String {
    let what = if count == 1 { one } else { many };
    format!("{} {what}", grouped(count))
}

/// A number with a comma between its thousands.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push(',');
        }
        let _ = write!(text, "{digit}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{MOST_NAME, cut, grouped};

    #[test]
    fn a_large_number_has_groups() {
        for (number, text) in [(0, "0"), (999, "999"), (1_000, "1,000")] {
            assert_eq!(grouped(number), text);
        }
        assert_eq!(grouped(1_000_000), "1,000,000");
    }

    #[test]
    fn a_long_path_shows_its_end() {
        let path = "\u{e9}".repeat(MOST_NAME) + "/a.txt";
        let shown = cut(&path);
        assert!(shown.starts_with('\u{2026}') && shown.ends_with("\u{e9}/a.txt"));
        assert!(shown.len() <= MOST_NAME + 3);
        assert_eq!(cut("a.txt"), "a.txt");
    }
}
