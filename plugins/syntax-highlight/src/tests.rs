use crate::{Language, Spans, Style, part};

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
        marked += &format!("⟨{letter} {}⟩", &text[range.clone()]);
        at = range.end;
    }
    marked + &text[at..]
}

/// Compares the text without the brackets in `expected` with its spans.
fn check(language: Language, expected: &str) {
    let mut text = String::new();
    let mut rest = expected;
    while let Some((before, after)) = rest.split_once('⟨') {
        text += before;
        // The letter and the space.
        rest = &after[2..];
        let Some((inside, after)) = rest.split_once('⟩') else {
            panic!("{expected}");
        };
        text += inside;
        rest = after;
    }
    text += rest;
    assert_eq!(marked(&text, &language.spans(&text)), expected);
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
        "'outer: ⟨k loop⟩ { ⟨k break⟩ 'outer; } '\\",
        "\u{e9}t\u{e9} ⟨t \u{c9}t\u{e9}⟩ 😀 ⟨l \"😀\"⟩ ⟨c // \u{e9}\r⟩\nx",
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
        "a ⟨c <!-- b\n# c\n-->⟩ ⟨l `d`⟩\n⟨k # e⟩\r\nf",
        "⟨l ```⟩\n⟨l open⟩",
        "``` a ` b\ntext",
    ] {
        check(
            Language::Markdown,
            &expected.replace("`` ` ``", "⟨l `` ` ``⟩"),
        );
    }
}

/// A file of each language, longer than what the plugin reads before a part,
/// with comments and strings over several lines.
fn long(language: Language) -> String {
    let piece = match language {
        Language::Rust => {
            "/* one\n \" two */\npub fn a(b: &str) -> u8 {\n    let c = \"d\n    /* e\";\n    1\n}\n"
        }
        Language::Markdown => {
            "# One\n\n```rust\n# two\n```\n\n- three `four`\n<!-- five\n# six\n-->\n"
        }
        Language::Toml => "# one\n[two]\nthree = \"\"\"\nfour = 5\n\"\"\"\nsix = [\n  7,\n]\n",
        Language::Json => "{\"one\": [2, true,\n\"three\"]}\n",
    };
    piece.repeat(200_000 / piece.len())
}

/// AC-046: a part has the colors that it has in the whole text.
#[test]
fn a_part_has_the_colors_of_the_whole() {
    let before = usize::try_from(crate::BEFORE).unwrap_or_else(|error| panic!("{error}"));
    for (language, name, ..) in Language::ALL {
        let text = long(language);
        let whole = language.spans(&text);
        // Each place of one piece of the text, far from its beginning.
        for asked in 150_000..150_200 {
            let from = asked - before;
            let end = asked + 3_000;
            let spans = part(language, &text[from..end], false, asked - from);
            let expected = whole.iter();
            let expected = expected
                .filter(|(range, _)| range.end > asked && range.end <= end - 100)
                .map(|(range, style)| (range.start - from..range.end - from, *style));
            let expected: Vec<_> = expected.collect();
            assert!(expected.len() > 50, "{name}");
            assert_eq!(spans[..expected.len()], expected, "{name} at {asked}");
        }
    }
}

/// Each text gives spans that the host takes, also a broken one.
#[test]
fn any_text_has_sorted_spans() {
    let parts = [
        "\"", "'", "`", "```", "\"\"\"", "'''", "\\", "/*", "*/", "//", "r#", "b", "#", "[", "]",
        "(", ")", "{", "}", "<", ">", "<!--", "-->", "~~~", "-", "1", ".", "=", ":", "e", "\n",
        "\r", " ", "\u{e9}", "😀", "fn", "true", ",", "+", "_",
    ];
    let mut random = 1_u32;
    for _ in 0..20_000 {
        let mut text = String::new();
        for _ in 0..random % 24 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            text += parts[(random >> 16) as usize % parts.len()];
        }
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        for (language, ..) in Language::ALL {
            let spans = language.spans(&text);
            // It also checks the order and the character boundaries.
            let marked = marked(&text, &spans);
            assert!(marked.len() >= text.len());
            for asked in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
                part(language, &text, false, asked);
            }
        }
    }
}
