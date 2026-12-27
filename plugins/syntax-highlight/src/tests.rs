use std::fmt::Write as _;
use std::ops::Range;

use crate::cursor::{Cursor, WINDOW};
use crate::state::State;
use crate::{Found, Language, MOST, Spans, Style, find, needed};

/// The spans of a whole text.
fn spans(language: Language, text: &str) -> Spans {
    let mut cursor = Cursor::new(text, true);
    let mut state = State::default();
    while cursor.at() < text.len() {
        let before = cursor.at();
        language.step(&mut state, &mut cursor);
        assert!(cursor.at() > before, "{language:?} at {before}");
        assert_eq!(State::read(&state.write()), Some(state));
    }
    cursor.spans
}

/// The text with its spans in brackets, each with the letter of its style.
fn marked(text: &str, spans: &Spans) -> String {
    let mut marked = String::new();
    let mut at = 0;
    for (range, style) in spans {
        let letter = match style {
            Style::Keyword => 'k',
            Style::Type => 't',
            Style::Literal => 'l',
            Style::Comment => 'c',
        };
        assert!(at <= range.start && range.start < range.end, "{spans:?}");
        marked += &text[at..range.start];
        let _ = write!(marked, "⟨{letter} {}⟩", &text[range.clone()]);
        at = range.end;
    }
    marked + &text[at..]
}

/// The text without the brackets in `expected`, and the spans that they say.
fn pinned(expected: &str) -> (String, Spans) {
    let mut text = String::new();
    let mut spans = Spans::new();
    let mut rest = expected;
    while let Some((before, after)) = rest.split_once('⟨') {
        text += before;
        let style = match after.as_bytes()[0] {
            b'k' => Style::Keyword,
            b't' => Style::Type,
            b'l' => Style::Literal,
            _ => Style::Comment,
        };
        // The letter and the space.
        let Some((inside, after)) = after[2..].split_once('⟩') else {
            panic!("{expected}");
        };
        let start = text.len();
        text += inside;
        spans.push((start..text.len(), style));
        rest = after;
    }
    (text + rest, spans)
}

/// All that end a line in the editor.
const LINE_BREAKS: [&str; 3] = ["\n", "\r", "\r\n"];

/// Compares the spans of a text with those in `expected`, with each line break.
fn check(language: Language, expected: &str) {
    for line_break in LINE_BREAKS {
        let expected = expected.replace('\n', line_break);
        let (text, _) = pinned(&expected);
        assert_eq!(marked(&text, &spans(language, &text)), expected);
    }
}

#[test]
fn rust() {
    for expected in [
        "⟨c //! A crate.⟩\n⟨k use⟩ std::fmt;\n#[derive(⟨t Debug⟩)]\n⟨k pub⟩ ⟨k struct⟩ ⟨t Point⟩<⟨t T⟩> { x: ⟨t T⟩ }",
        "⟨k fn⟩ f<'a>(x: &'a ⟨t str⟩) -> ⟨t Vec⟩<⟨t u8⟩> { x.len() == ⟨l 0x1F_u8⟩ }",
        "⟨c /* a /* b */ c */⟩ ⟨k let⟩ y = ⟨l 1.5e-3⟩..⟨l 2⟩; ⟨l 1⟩.max(⟨l 0xE⟩-⟨l 3⟩)",
        "⟨l \"a \\\" b\n c\"⟩ ⟨l 'x'⟩ ⟨l '\\''⟩ ⟨l '\u{e9}'⟩ ⟨l b'\\n'⟩ ⟨l b\"x\"⟩ ⟨l c\"x\"⟩",
        "⟨l r\"\\\"⟩ ⟨l r#\"a \" b\"#⟩ ⟨l br##\"x\"# y\"##⟩ r#type r#fn",
        "⟨k const⟩ MAX_SIZE: ⟨t usize⟩ = ⟨t Self⟩x; ⟨k Self⟩::MAX; ⟨k true⟩ println!()",
        "'outer: ⟨k loop⟩ { ⟨k break⟩ 'outer; } ⟨l '\\⟩",
        "\u{e9}t\u{e9} ⟨t \u{c9}t\u{e9}⟩ 😀 ⟨l \"😀\"⟩ ⟨c // \u{e9}⟩\nx",
        "⟨c /* open⟩",
        "⟨l r#\"open\"⟩",
    ] {
        check(Language::Rust, &expected.replace("⟨t Self⟩x", "⟨t Selfx⟩"));
    }
}

#[test]
fn toml() {
    for expected in [
        "⟨c # a⟩\n⟨k [package]⟩\n⟨t name⟩ = ⟨l \"x # y\"⟩ ⟨c # b⟩\n⟨t a⟩.⟨t \"b c\"⟩.⟨t d⟩ = ⟨k true⟩",
        "⟨k [[bin]]⟩\n⟨k [a.\"]\".b]⟩ ⟨c # c⟩\n⟨t 1⟩ = ⟨l 2⟩",
        "⟨t x⟩ = { ⟨t version⟩ = ⟨l \"1\"⟩, ⟨t optional⟩ = ⟨k false⟩ }",
        "⟨t x⟩ = [\n  ⟨l 1.5⟩, ⟨l -2⟩, ⟨l +3e-4⟩,\n  [⟨l 'a\\'⟩], ⟨k inf⟩,\n]\n⟨k [y]⟩",
        "⟨t t⟩ = ⟨l 2026-12-27T10:20:30.5Z⟩\n⟨t u⟩ = ⟨l 10:20:30⟩",
        "⟨t s⟩ = ⟨l \"\"\"\na \"b\" \\\"\"\" c\n[no]\n\"\"\"\"⟩\n⟨t t⟩ = ⟨l '''\\'''⟩",
        "⟨t 1⟩.⟨t 2⟩ = ⟨l 3.4⟩\n⟨t a⟩ = [\n⟨l 1.5⟩, ⟨l 2⟩]\n⟨t b⟩.⟨t 1⟩ = ⟨l 2⟩",
        "⟨t 1⟩ . ⟨t name⟩ = ⟨l 2⟩\n⟨t 1⟩. ⟨t \"a\"⟩\t.\t⟨t 2⟩ . ⟨t 3⟩ = ⟨l 1.⟩",
        "⟨t e⟩ = ⟨l \"\"⟩\n⟨t f⟩ = ⟨l \"open⟩\n⟨t g⟩ = ⟨l 1⟩",
    ] {
        check(Language::Toml, expected);
    }
}

#[test]
fn json() {
    for expected in [
        "{ ⟨t \"a\\\"b\"⟩ : [⟨l 1⟩, ⟨l -2.5E+3⟩, ⟨k true⟩, ⟨k null⟩, ⟨l \"\u{e9}\"⟩], ⟨t \"c\"⟩:\n{} }",
        "⟨l \"open⟩\n⟨l 1⟩ yes",
    ] {
        check(Language::Json, expected);
    }
}

#[test]
fn markdown() {
    for expected in [
        "⟨k # Title⟩\n\nA `` ` `` text with ⟨l `code`⟩ and \\`no code`.\n#no title\n⟨k ##⟩",
        "⟨k -⟩ a\n  ⟨k 1.⟩ b\n⟨k *⟩ [c](⟨t https://a.b/(c)⟩) ⟨t <https://d.e>⟩ <b>\n-no\n⟨c ---⟩\n⟨c * * *⟩",
        "⟨c >⟩ ⟨c >⟩ ⟨k ## quote⟩\n⟨c >⟩ text",
        "⟨l ```rust⟩\n⟨l # no title⟩\n⟨l ~~~⟩\n⟨l ```⟩\n⟨k # title⟩",
        "⟨l ~~~~⟩\n⟨l ~~~⟩\n⟨l ~~~~~⟩\ntext",
        // Code in an item, whose line begins after the mark.
        "⟨k -⟩⟨l  ```rust⟩\n⟨l   # code⟩\n⟨l   ```⟩\n⟨k # title⟩",
        "⟨k 1.⟩ ⟨k -⟩⟨l  ~~~⟩\n⟨l a⟩\n⟨l ~~~⟩\n⟨k -⟩ ⟨k # title⟩\n⟨k -⟩ ⟨c ***⟩",
        // A quote in code is code, and code in a quote ends with it.
        "⟨l ```⟩\n⟨l > ```⟩\n⟨l a⟩\n⟨l ```⟩\n⟨k # title⟩",
        "⟨l > ```⟩\n⟨l > > ```⟩\n⟨l > a⟩\n⟨l > ```⟩\n⟨c >⟩ ⟨k # title⟩",
        "⟨k -⟩⟨l  > ~~~⟩\n⟨l   > a⟩\n⟨k # title⟩\ntext",
        "a ⟨c <!-- b\n# c\n-->⟩ ⟨l `d`⟩\n⟨k # e⟩\nf",
        "⟨l ```⟩\n⟨l open⟩",
        "``` a ` b\ntext",
        "a<[b](⟨t c⟩) 1<⟨l `d`⟩",
    ] {
        check(
            Language::Markdown,
            &expected.replace("`` ` ``", "⟨l `` ` ``⟩"),
        );
    }
}

/// The style of each byte.
fn styles(length: usize, spans: &Spans) -> Vec<Option<Style>> {
    let mut styles = vec![None; length];
    for (range, style) in spans {
        styles[range.clone()].fill(Some(*style));
    }
    styles
}

/// What Pleat keeps between two calls: a place, how much of the text says so,
/// and the state there.
type Marks = Vec<(usize, usize, State)>;

/// The spans of `part`, asked for as Pleat does it: again and again, from the
/// last mark before it.
fn ask(language: Language, text: &str, part: &Range<usize>, kept: &mut Marks) -> Spans {
    loop {
        let known = kept.iter().rfind(|(at, ..)| *at <= part.start);
        let (begin, state) = known.map_or((0, State::default()), |(at, _, state)| (*at, *state));
        let inside = part.start - begin..part.end - begin;
        let end = text.floor_char_boundary(begin + needed(&inside));
        let is_last = end == text.len();
        let Found {
            spans,
            marks,
            again,
        } = find(language, state, &text[begin..end], is_last, &inside);
        // Pleat refuses two marks at one place.
        let places: Vec<_> = marks.iter().map(|(at, _)| *at).collect();
        assert!(places.is_sorted_by(|a, b| a < b), "{places:?}");
        if again {
            let mut nearer = marks.iter().map(|(at, _)| begin + at);
            let is_nearer = nearer.any(|at| begin < at && at <= part.start);
            assert!(spans.is_empty() && is_nearer, "{part:?}");
        }
        for (at, state) in marks {
            let at = begin + at;
            assert!(text.is_char_boundary(at));
            kept.retain(|(other, ..)| *other != at);
            kept.push((at, at + WINDOW + 1, state));
        }
        kept.sort_unstable_by_key(|(at, ..)| *at);
        if !again {
            let spans = spans.into_iter();
            let spans = spans.map(|(range, style)| (begin + range.start..begin + range.end, style));
            return spans.collect();
        }
    }
}

fn check_part(language: Language, text: &str, part: &Range<usize>, kept: &mut Marks) {
    let expected = styles(text.len(), &spans(language, text));
    let found = styles(text.len(), &ask(language, text, part, kept));
    let is_same = found[part.clone()] == expected[part.clone()];
    assert!(is_same, "{language:?} {part:?}");
}

struct Random(u32);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as usize % end
    }

    /// A part of a text, as long as Pleat asks for.
    fn part(&mut self, text: &str) -> Range<usize> {
        let start = text.floor_char_boundary(self.below(text.len()));
        start..text.floor_char_boundary(start + self.below(16_385))
    }

    fn piece(&mut self) -> &'static str {
        PIECES[self.below(PIECES.len())]
    }
}

const PIECES: [&str; 42] = [
    "\"", "'", "`", "```", "\"\"\"", "'''", "\\", "/*", "*/", "//", "r#", "b", "#", "[", "]", "(",
    ")", "{", "}", "<", ">", "<!--", "-->", "~~~", "-", "1", ".", "=", ":", "e", "\n", "\r", " ",
    "\u{e9}", "😀", "fn", "true", ",", "+", "_", "](", "*",
];

/// Each text gives spans that the host takes, also a broken one.
#[test]
fn any_text_has_sorted_spans() {
    let mut random = Random(1);
    for _ in 0..20_000 {
        let count = random.below(24);
        let text: String = (0..count).map(|_| random.piece()).collect();
        for (language, ..) in Language::ALL {
            // It also checks the order and the character boundaries.
            let marked = marked(&text, &spans(language, &text));
            assert!(marked.len() >= text.len());
        }
    }
}

/// AC-046: a part has the colors that it has in the whole text, wherever it is
/// and whatever was edited before.
#[test]
fn a_part_has_the_colors_of_the_whole() {
    let lines = [
        "/* one\n \" two */\npub fn a(b: &str) -> u8 {\n    let c = \"d\n    /* e\";\n    1\n}\n",
        "# One\n\n```rust\n# two\n```\n\n- three `four`\n<!-- five\n# six\n-->\n",
        "# one\n[two]\nthree = \"\"\"\nfour = 5\n\"\"\"\nsix = [\n  7,\n]\n",
        "{\"one\": [2, true,\n\"three\"]}\n",
        // A line that is longer than a step sees.
        "\u{e9}`b` ",
    ];
    let mut random = Random(7);
    for (language, ..) in Language::ALL {
        for line in lines {
            let mut text = line.repeat(200_000 / line.len());
            let mut kept = Marks::new();
            for _ in 0..12 {
                let part = random.part(&text);
                check_part(language, &text, &part, &mut kept);
                // Pleat drops the marks that have seen what an edit changes.
                let at = text.floor_char_boundary(random.below(text.len()));
                let end = text.floor_char_boundary(at + random.below(9));
                text.replace_range(at..end, random.piece());
                kept.retain(|(_, seen, _)| *seen <= at);
            }
        }
    }
}

/// Texts before and after an edit: the language, the text, what the edit takes
/// away and puts there, and the text after it. `…` is a long part whose colors
/// nobody compares, so what follows it is asked for from a mark.
const EDITS: [(Language, &str, &str, &str, &str); 12] = [
    (
        Language::Rust,
        "fn a() {…⟨k let⟩ b = ⟨l 1⟩; ⟨c // c⟩\n⟨k let⟩ d;",
        "fn",
        "/* fn",
        "/* fn a() {…⟨c let b = 1; // c\nlet d;⟩",
    ),
    (
        Language::Rust,
        "/*…⟨c */⟩ ⟨k fn⟩ b",
        "*/",
        "* /",
        "/*…⟨c * / fn b⟩",
    ),
    (
        Language::Rust,
        "…⟨k let⟩ b = ⟨l \"c\"⟩;\n⟨k let⟩ d;",
        "c\"",
        "c",
        "…⟨k let⟩ b = ⟨l \"c;\nlet d;⟩",
    ),
    (
        Language::Rust,
        "…⟨c // b let c⟩",
        " let",
        "\nlet",
        "…⟨c // b⟩\n⟨k let⟩ c",
    ),
    (
        Language::Toml,
        "b = '''…⟨l '''⟩\n⟨k [c]⟩",
        "'''\n[",
        "''\n[",
        "b = '''…⟨l ''\n[c]⟩",
    ),
    (
        Language::Toml,
        "…⟨t b⟩ = ⟨l 1⟩ ⟨c # c⟩\n⟨t d⟩ = ⟨k true⟩",
        "# c\n",
        "# c ",
        "…⟨t b⟩ = ⟨l 1⟩ ⟨c # c d = true⟩",
    ),
    (
        Language::Toml,
        "…⟨t 1⟩ . ⟨t name⟩ = ⟨l 2⟩",
        ". ",
        "= ",
        "…⟨t 1⟩ = ⟨t name⟩ = ⟨l 2⟩",
    ),
    (
        Language::Json,
        "…⟨t \"b\"⟩: ⟨l \"c\"⟩, ⟨k true⟩",
        ":",
        ",",
        "…⟨l \"b\"⟩, ⟨l \"c\"⟩, ⟨k true⟩",
    ),
    (
        Language::Json,
        "…⟨t \"b\"⟩: ⟨l 1⟩,\n⟨k null⟩",
        "b\"",
        "b",
        "…⟨l \"b: 1,⟩\n⟨k null⟩",
    ),
    (
        Language::Markdown,
        "```\n…⟨l ```⟩\n⟨k # b⟩",
        "```\n#",
        "``\n#",
        "```\n…⟨l ``⟩\n⟨l # b⟩",
    ),
    (
        Language::Markdown,
        "…⟨k # b⟩\n⟨k -⟩ ⟨l `c`⟩",
        "# ",
        "#",
        "…#b\n⟨k -⟩ ⟨l `c`⟩",
    ),
    (
        Language::Markdown,
        "b…⟨k # c⟩\n⟨l `d`⟩",
        "b",
        "<!--",
        "<!--…⟨c # c\n`d`⟩",
    ),
];

/// AC-046: the colors are the pinned ones before an edit, after it and after its
/// undo, though Pleat asks for the changed part alone, from the marks that the
/// edit left.
#[test]
fn an_edit_gives_the_pinned_colors() {
    for line_break in LINE_BREAKS {
        // It leaves nothing open and ends with a line.
        let long = format!("a,{line_break}").repeat(20_000);
        let full = |text: &str| text.replace('\n', line_break).replace('…', &long);
        for (language, before, old, new, after) in EDITS {
            let [before, old, new, after] = [before, old, new, after].map(full);
            let (mut text, _) = pinned(&before);
            assert_eq!(text.matches(&old).count(), 1, "{old}");
            let at = text.find(&old).unwrap_or_default();
            let mut kept = Marks::new();
            for (expected, from, to) in [
                (&before, &old, &new),
                (&after, &new, &old),
                (&before, &old, &new),
            ] {
                let (expected, colors) = pinned(expected);
                assert_eq!(text, expected);
                let start = text.find(&long).unwrap_or_default() + long.len();
                let found = ask(language, &text, &(start..text.len()), &mut kept);
                assert!(kept.iter().any(|(mark, ..)| *mark > 0));
                let found = &styles(text.len(), &found)[start..];
                let colors = &styles(text.len(), &colors)[start..];
                assert_eq!(found, colors, "{language:?} {from:?} {to:?}");
                text.replace_range(at..at + from.len(), to);
                kept.retain(|(_, seen, _)| *seen <= at);
                // Only an edit in front of the long part leaves no mark.
                assert_eq!(kept.is_empty(), at < start, "{language:?} {from:?}");
            }
        }
    }
}

/// What opened long before a part gives it its color.
#[test]
fn what_is_open_reaches_far() {
    for (language, open, line, style) in [
        (Language::Rust, "/*", "fn a() {}\n", Style::Comment),
        (Language::Rust, "r##\"", "\"# fn a\n", Style::Literal),
        (Language::Toml, "a = '''", "[b]\n", Style::Literal),
        (Language::Markdown, "~~~\n", "# a\n```\n", Style::Literal),
        (Language::Markdown, "<!--", "# a\n", Style::Comment),
    ] {
        let text = open.to_owned() + &line.repeat(1_000_000 / line.len());
        let part = text.len() - 3_000..text.len();
        let found = ask(language, &text, &part, &mut Marks::new());
        let found = styles(text.len(), &found);
        for (byte, found) in text.bytes().zip(found).skip(part.start) {
            let is_open = byte == b'\n' || found == Some(style);
            assert!(is_open, "{language:?} {open}");
        }
    }
}

/// A step that sees that a quote has ended goes on, so that no two marks are at one
/// place.
#[test]
fn a_quote_that_ends_leaves_one_mark() {
    for shorter in 0..16 {
        let mut text = "> ~~~\n".to_owned();
        text += &format!("> {}\n", "a".repeat(2_052 - shorter));
        text += &format!("> {}\n", "a".repeat(2_045)).repeat(7);
        let end = text.len();
        text += &"a".repeat(20_000);
        for start in [end - 1, end, end + 1] {
            let part = start..start + 16_384;
            check_part(Language::Markdown, &text, &part, &mut Marks::new());
        }
    }
}

/// The longest part that Pleat asks for, in one long string.
#[test]
fn a_long_part_is_reached_in_a_long_string() {
    let text = "\"".to_owned() + &"a".repeat(300_000);
    for (language, ..) in Language::ALL {
        check_part(language, &text, &(200_000..216_384), &mut Marks::new());
    }
}

/// The longest part and two steps before it are not too much for one call, so
/// a call that does not reach its part always gets nearer.
const _: () = assert!(MOST >= 16_384 + 2 * WINDOW);
