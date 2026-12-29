use pleat_fixtures::Damage;
use pleat_plugin_sdk::{ImageFolder, Node, TextStyle};

use crate::{links, tree};

/// The examples of a specification: a text and the HTML that it gives, between
/// two lines of 32 backticks. An arrow stands for a tab.
fn examples(spec: &str) -> Vec<(String, String)> {
    let fence = "`".repeat(32);
    let mut lines = spec.lines();
    let mut examples = Vec::new();
    while let Some(line) = lines.next() {
        if line != format!("{fence} example") {
            continue;
        }
        let mut part = |end: &str| -> String {
            let lines = lines.by_ref().take_while(|line| *line != end);
            lines.map(|line| line.replace('→', "\t") + "\n").collect()
        };
        examples.push((part("."), part(&fence)));
    }
    examples
}

/// AC-033: the parser alone, without an extension, gives the HTML of each
/// example of the pinned specification.
#[test]
fn the_parser_passes_the_commonmark_suite() {
    let examples = examples(include_str!("../tests/commonmark-0.31.2.txt"));
    assert_eq!(examples.len(), 652);
    // Two ways to write the same.
    let same = |html: &str| {
        let html = html.replace(" />", ">").replace("/>", ">");
        html.replace("&quot;", "\"").replace(">\n<", "><")
    };
    for (index, (source, expected)) in examples.iter().enumerate() {
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new(source));
        assert_eq!(
            same(&html),
            same(expected),
            "example {}: {source}",
            index + 1
        );
    }
}

/// The tree of a whole text, whose blocks are these.
fn check(source: &str, blocks: Vec<Node>) {
    let mut spaced = Vec::new();
    for block in blocks {
        if !spaced.is_empty() {
            spaced.push(Node::text(" "));
        }
        spaced.push(block);
    }
    let tree = tree::draw(source, true, || false);
    assert_eq!(tree, Some(Node::column(spaced)), "{source}");
}

fn words(text: &str) -> Node {
    Node::text(text)
}

fn paragraph(text: &str) -> Node {
    Node::paragraph(vec![words(text)])
}

fn link(text: &str) -> Node {
    Node::styled(text, TextStyle::UNDERLINED).style(1)
}

fn item(mark: &str, blocks: Vec<Node>) -> Node {
    Node::row(vec![words(mark).style(3), Node::column(blocks)])
}

#[test]
fn each_part_of_a_text_has_its_look() {
    let bold = |text| Node::styled(text, TextStyle::BOLD);
    let code = |text| Node::styled(text, TextStyle::MONOSPACED).style(2);
    let title = |text, level| Node::styled(text, TextStyle::BOLD.and(TextStyle::heading(level)));
    check(
        "# A\n\nb\nc  \nd\n\ne\n===\n###### f",
        vec![
            Node::paragraph(vec![title("A", 1)]),
            paragraph("b c\nd"),
            Node::paragraph(vec![title("e", 1)]),
            Node::paragraph(vec![title("f", 6)]),
        ],
    );
    let both = TextStyle::BOLD.and(TextStyle::ITALIC);
    check(
        "a *b **c*** `d` ~~e~~ &amp; \\*",
        vec![Node::paragraph(vec![
            words("a "),
            Node::styled("b ", TextStyle::ITALIC),
            Node::styled("c", both),
            words(" "),
            code("d"),
            words(" "),
            Node::styled("e", TextStyle::STRUCK),
            words(" & *"),
        ])],
    );
    check(
        "[a](b) <https://c.d> **www.e.f**",
        vec![Node::paragraph(vec![
            link("a"),
            words(" "),
            link("https://c.d"),
            words(" "),
            Node::styled("www.e.f", TextStyle::UNDERLINED.and(TextStyle::BOLD)).style(1),
        ])],
    );
    check(
        "> a\n>\n> b\n\n```rust\nc\n\nd\n```\n\n    e\n\n---",
        vec![
            Node::left_border(
                3,
                vec![Node::column(vec![
                    paragraph("a"),
                    words(" "),
                    paragraph("b"),
                ])],
            ),
            Node::left_border(1, vec![code("c\n\nd")]),
            Node::left_border(1, vec![code("e")]),
            Node::border(1, Vec::new()),
        ],
    );
    check(
        "- a\n  1. b\n  2. c\n- [x] d\n- [ ] e",
        vec![Node::column(vec![
            item(
                "\u{2022}",
                vec![
                    paragraph("a"),
                    Node::column(vec![
                        item("1.", vec![paragraph("b")]),
                        item("2.", vec![paragraph("c")]),
                    ]),
                ],
            ),
            item("\u{2611}", vec![paragraph("d")]),
            item("\u{2610}", vec![paragraph("e")]),
        ])],
    );
    // What comes after the text of an item without a space.
    let title = Node::styled(
        "b",
        TextStyle::PLAIN
            .and(TextStyle::BOLD)
            .and(TextStyle::heading(1)),
    );
    check(
        "- a\n  # b\n- c\n  ***",
        vec![Node::column(vec![
            item(
                "\u{2022}",
                vec![paragraph("a"), Node::paragraph(vec![title])],
            ),
            item(
                "\u{2022}",
                vec![paragraph("c"), Node::border(1, Vec::new())],
            ),
        ])],
    );
    let cell = |text| Node::column(vec![Node::paragraph(vec![text])]);
    check(
        "| a | b |\n| --- | :-: |\n| c |\n| d | e | f |",
        vec![Node::table(
            2,
            vec![
                vec![cell(bold("a")), cell(bold("b"))],
                vec![cell(words("c")), Node::column(Vec::new())],
                vec![cell(words("d")), cell(words("e"))],
            ],
        )],
    );
}

/// R-033: HTML is a text, and an image from elsewhere is only named.
#[test]
fn nothing_runs_and_nothing_is_loaded() {
    let html = |text| Node::styled(text, TextStyle::MONOSPACED).style(3);
    check(
        "<script>alert(1)</script>\n\na <b onclick=\"x\">c</b>",
        vec![
            html("<script>alert(1)</script>"),
            paragraph("a <b onclick=\"x\">c</b>"),
        ],
    );
    let image = |path| Node::image(ImageFolder::Document, path);
    check(
        "a ![b](c%20d.png) e\n\n[![f](g/h.svg)](i)",
        vec![
            paragraph("a "),
            image("c d.png"),
            paragraph(" e"),
            image("g/h.svg"),
        ],
    );
    for (source, shown) in [
        ("![a](https://b.c/d.png)", "a (https://b.c/d.png)"),
        ("![](//b.c/d.png)", "//b.c/d.png"),
        ("![a](../b.png)", "a (../b.png)"),
        ("![a](%2e%2e/b.png)", "a (%2e%2e/b.png)"),
        ("![a](file:///b.png)", "a (file:///b.png)"),
        ("![a *b* `c`](d.gif)", "a b c (d.gif)"),
        ("![a ![b](c.png)](d.gif)", "a b (d.gif)"),
        ("![a](<>)", "a"),
    ] {
        check(source, vec![Node::paragraph(vec![words(shown).style(3)])]);
    }
}

/// The addresses of GitHub Flavored Markdown, section 6.9.
#[test]
fn an_address_needs_no_mark() {
    for expected in [
        "⟨www.commonmark.org⟩",
        "Visit ⟨www.commonmark.org/help⟩ for more information.",
        "Visit ⟨www.commonmark.org⟩. Visit ⟨www.commonmark.org/a.b⟩.",
        "⟨www.google.com/search?q=Markup+(business)⟩ (⟨www.google.com/search?q=Markup+(business)⟩)",
        "⟨www.google.com/search?q=Markup+(business)⟩)) (⟨www.google.com/search?q=Markup+(business)⟩",
        "⟨www.google.com/search?q=(business))+ok⟩",
        "⟨www.google.com/search?q=commonmark&hl=en⟩ ⟨www.google.com/search?q=commonmark⟩&hl;",
        "⟨www.commonmark.org/he⟩<lp",
        "(Visit ⟨https://encrypted.google.com/search?q=Markup+(business)⟩)",
        "Anonymous FTP is available at ⟨ftp://foo.bar.baz⟩.",
        "⟨foo@bar.baz⟩",
        "hello@mail+xyz.example isn't valid, but ⟨hello+xyz@mail.example⟩ is.",
        "⟨a.b-c_d@a.b⟩ ⟨a.b-c_d@a.b⟩. a.b-c_d@a.b- a.b-c_d@a.b_",
        "awww.a.b xhttp://a.b http://a https:/a.b www. http://a_b.c ://a.b @a.b",
        "⟨HTTP://A.B⟩ é(⟨www.é.é⟩",
        "_www.a_b.c_⟨www.d⟩ _www._www.a_b_c",
        "⟨https://a.b/(c&d;)⟩&e;&f;)",
    ] {
        let text = expected.replace(['⟨', '⟩'], "");
        let mut marked = String::new();
        let mut at = 0;
        for link in links::find(&text) {
            marked += &text[at..link.start];
            marked = marked + "⟨" + &text[link.clone()] + "⟩";
            at = link.end;
        }
        assert_eq!(marked + &text[at..], expected);
    }
}

/// How deep a tree is, how many nodes it has and how much text, as the window
/// counts them.
fn size(tree: &Node) -> (usize, usize, usize) {
    let mut most = (0, 0, 0);
    let mut open = vec![(1, tree)];
    while let Some((level, node)) = open.pop() {
        most = (most.0.max(level), most.1 + 1, most.2 + node.content().len());
        open.extend(node.children().iter().map(|node| (level + 1, node)));
    }
    most
}

/// The window draws no larger tree at all.
#[test]
fn a_long_text_ends_within_the_limits_of_a_view() {
    let deep = "> - ".repeat(400) + "a";
    let nested: String = (0..200)
        .map(|level| " ".repeat(level * 2) + "- a\n")
        .collect();
    let row = "| a ".repeat(100) + "|\n";
    let wide = row.clone() + &"| - ".repeat(100) + "|\n" + &row.repeat(100);
    for source in [
        deep,
        nested + "\n| a |\n| - |\n| b |",
        wide,
        "a\n\n".repeat(20_000),
        "*a* b ".repeat(10_000),
        "a@b.c ".repeat(3_000),
        ">\n\n".repeat(1_366),
        ">\n\n".repeat(20_000),
        "> #\n\n".repeat(10_000),
        "-\n".repeat(10_000),
        "|a|\n|-|\n\n".repeat(5_000),
        "* * *\n".repeat(10_000),
        "a@b.c ".repeat(10_000),
        "> - ".repeat(17) + &"a@b.c ".repeat(10_000),
        "- a\n".repeat(10_000),
        "a".repeat(65_536),
        "> ".repeat(30) + &"a ".repeat(32_000),
        format!("![{}](b)", "a ".repeat(32_000)),
        "```\n".to_owned() + &"a\n".repeat(32_000),
        "\u{e9}![a](b.png)".repeat(5_000),
    ] {
        let tree = tree::draw(&source, true, || false);
        let (levels, nodes, text) = size(&tree.unwrap_or_else(|| Node::text("")));
        let start: String = source.chars().take(20).collect();
        assert!(levels <= 64, "{start}: {levels} levels");
        assert!(nodes <= 4_096, "{start}: {nodes} nodes");
        assert!(text <= 65_536, "{start}: {text} bytes");
    }
}

#[test]
fn a_view_says_that_the_text_goes_on() {
    let end = Node::text("The document goes on. This view shows only its beginning.").style(3);
    let expected = Node::column(vec![paragraph("a"), words(" "), end]);
    assert_eq!(tree::draw("a\n", false, || false), Some(expected));
    assert_eq!(tree::draw("a\n", true, || true), None);
}

#[test]
fn a_view_says_that_it_has_no_place_for_more_addresses() {
    let tree = tree::draw(&"a@b.c ".repeat(3_000), true, || false);
    let last = tree.as_ref().and_then(|tree| tree.children().last());
    assert!(last.is_some_and(|last| last.content().starts_with("The document goes on.")));
}

/// Each of these took a time that grows with the square of its length, which is
/// more than a view may compute.
#[test]
fn a_long_text_of_almost_addresses_takes_a_short_time() {
    let ends = "https://a.b/".to_owned() + &"&zz;".repeat(1_000_000);
    assert_eq!(links::find(&ends), std::slice::from_ref(&(0..12)));
    assert_eq!(links::find(&"_www.".repeat(1_000_000)), []);
    let dots = "_www.".repeat(500_000) + &".".repeat(1_000_000);
    assert_eq!(links::find(&dots), []);
}

#[test]
fn a_line_that_is_longer_than_a_view_shows_its_beginning() {
    assert_eq!(crate::beginning("a\nb"), "a\n");
    for text in ["b".repeat(65_536), "a\n".to_owned() + &"b".repeat(5_000)] {
        assert_eq!(crate::beginning(&text), text);
    }
    let source = "\u{e9}".repeat(32_768);
    let tree = tree::draw(&source, false, || false);
    let (_, _, text) = size(&tree.unwrap_or_else(|| Node::text("")));
    assert!((59_000..=60_100).contains(&text), "{text} bytes");
}

/// AC-044: a view of any text stays within the limits of the window, and each
/// address is a part of the text.
#[test]
fn damaged_texts_have_a_view_within_its_limits() {
    let examples = examples(include_str!("../tests/commonmark-0.31.2.txt"));
    let parts = [
        "> ",
        "- ",
        "1. ",
        "# ",
        "```",
        "~~~\n",
        "|",
        "|-|-|\n",
        "[a](b)",
        "![",
        "](",
        "**",
        "_",
        "~~",
        "<!--",
        "&amp;",
        "[x] ",
        "\t",
        "\r\n",
        "\0",
        "\u{308}",
        "www.a.b",
        "https://a.b/(",
        "a@b.c",
    ];
    for seed in 0..4_000 {
        let mut damage = Damage::new(seed, &parts);
        let count = 1 + damage.below(8);
        let source: String = (0..count)
            .map(|_| examples[damage.below(examples.len())].0.as_str())
            .collect();
        // Damage alone does not make a text that is deep.
        let part = parts[damage.below(parts.len())];
        let depth = damage.below(4) / 3 * damage.below(200);
        let source = damage.text(&(part.repeat(depth) + &source));
        // Nor one that is longer than a view.
        let source = source.repeat(1 + damage.below(40) / 39 * 1_000);
        let tree = tree::draw(&source, true, || false);
        let (levels, nodes, text) = size(&tree.unwrap_or_else(|| panic!("seed {seed}: no view")));
        assert!(levels <= 64, "seed {seed}: {levels} levels");
        assert!(nodes <= 4_096, "seed {seed}: {nodes} nodes");
        assert!(text <= 65_536, "seed {seed}: {text} bytes");
        let mut end = 0;
        for link in links::find(&source) {
            assert!(link.start >= end && link.end > link.start, "seed {seed}");
            assert!(source.get(link.clone()).is_some(), "seed {seed}: {link:?}");
            end = link.end;
        }
    }
}
