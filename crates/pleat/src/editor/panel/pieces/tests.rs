use pleat_kernel::Buffer;
use pleat_plugins::{Node, NodeKind, Outline, Part, PartRender, TextStyle, Tree};

use super::{Ask, MOST_TREES, Pieces, SPACE};

const VIEW: (f32, f32) = (400., 200.);
/// Each paragraph of the documents here, which is a part, and its height.
const PARAGRAPH: &str = "some words\n\n";
const HIGH: f32 = 30.;

/// A renderer whose parts are the paragraphs. `=` in one is the name `n`, and `?`
/// looks it up. One that begins with `[` shows only the value of that name, so mostly
/// nothing, as definitions of links do, and nothing for a value with `0`.
fn outline(text: &str, asked: &Outline) -> Vec<Part> {
    let mut at = asked.start.offset;
    let mut parts = Vec::new();
    while parts.len() < 100 {
        let rest = &text[at..];
        let length = rest.find("\n\n").map_or(rest.len(), |end| end + 2);
        let own = &rest[..length];
        let is_end = length == rest.len();
        let defines = own.contains('=').then(|| ("n".to_owned(), own.to_owned()));
        parts.push(Part {
            length,
            seen: length + usize::from(is_end),
            state: None,
            defines: defines.into_iter().collect(),
            uses: own
                .contains('?')
                .then(|| "n".to_owned())
                .into_iter()
                .collect(),
        });
        at += length;
        if is_end || asked.ends.iter().any(|end| end.offset == at) {
            break;
        }
    }
    parts
}

fn tree(text: &str, part: &PartRender) -> Tree {
    let own = &text[part.start.offset..part.start.offset + part.length];
    let names: String = part.names.iter().map(|(_, value)| value.as_str()).collect();
    Tree {
        revision: None,
        nodes: vec![Node {
            kind: NodeKind::Text(TextStyle::PLAIN),
            parent: None,
            style: 0,
            text: if own.starts_with('[') {
                if names.contains('0') {
                    String::new()
                } else {
                    names
                }
            } else {
                format!("{}{names}", own.trim())
            },
        }],
    }
}

/// A view with its document, and what the renderer was asked.
struct View {
    buffer: Buffer,
    pieces: Pieces,
    asked: Vec<Ask>,
}

impl View {
    fn of(text: &str) -> Self {
        let mut buffer = Buffer::from_text(text);
        buffer.take_changes();
        let pieces = Pieces::new((1, 0), buffer.len());
        let mut view = Self {
            buffer,
            pieces,
            asked: Vec::new(),
        };
        view.settle();
        view
    }

    /// What a frame shows: each text and where it begins.
    fn frame(&mut self) -> Vec<(String, f32)> {
        let placed = self.pieces.place(VIEW, |tree, may_be, _| {
            tree.map_or_else(
                // What is known to show nothing hides nothing without its tree.
                || (if may_be > 0. { "?" } else { "" }.to_owned(), may_be),
                |tree| {
                    let text = tree.nodes[0].text.clone();
                    let height = if text.is_empty() { 0. } else { HIGH };
                    (text, height)
                },
            )
        });
        let placed = placed.into_iter();
        placed.map(|placed| (placed.item, placed.top)).collect()
    }

    fn answer(&mut self) -> bool {
        let Some(ask) = self.pieces.next_question() else {
            return false;
        };
        let text = self.buffer.text();
        match &ask {
            Ask::Outline(asked) => self.pieces.take_outline(outline(&text, asked)),
            Ask::Part(part) => self.pieces.take_tree(tree(&text, part)),
        }
        self.asked.push(ask);
        assert!(self.asked.len() < 10_000, "it does not end");
        true
    }

    /// Frames and answers until nothing is missing.
    fn settle(&mut self) -> Vec<(String, f32)> {
        self.frame();
        while self.answer() {
            self.frame();
        }
        self.frame()
    }

    fn edit(&mut self, range: std::ops::Range<usize>, text: &str) {
        let result = self.buffer.replace(range, text);
        result.unwrap_or_else(|error| panic!("{error}"));
        let changes = self.buffer.take_changes();
        let key = (1, self.buffer.revision());
        self.pieces.follow(key, changes, self.buffer.len());
        self.asked.clear();
    }

    /// How many outlines and how many trees were asked for.
    fn count(&self) -> (usize, usize) {
        let is_part = |ask: &&Ask| matches!(ask, Ask::Part(_));
        let trees = self.asked.iter().filter(is_part).count();
        (self.asked.len() - trees, trees)
    }
}

/// A document whose paragraphs have numbers of four digits.
fn numbered(count: usize) -> String {
    let lines: Vec<_> = (0..count)
        .map(|number| format!("{number:04}\n\n"))
        .collect();
    lines.concat()
}

fn numbers(shown: &[(String, f32)]) -> Vec<&str> {
    shown.iter().map(|(text, _)| text.as_str()).collect()
}

#[test]
fn a_short_document_begins_below_its_space() {
    let mut view = View::of(&PARAGRAPH.repeat(3));
    let shown = view.frame();
    let expected = [0., 1., 2.].map(|line| ("some words".to_owned(), SPACE + line * HIGH));
    assert_eq!(shown, expected);
    // The parts were known before the first tree.
    assert!(matches!(view.asked[0], Ask::Outline(_)));
    assert_eq!(view.count(), (1, 3));
    // There is nothing to scroll.
    for distance in [500., -500., 3.] {
        view.pieces.scroll_by(distance);
        assert_eq!(view.frame(), expected);
    }
    view.pieces.go_to_end();
    assert_eq!(view.frame(), expected);
}

/// The end of a render can come before the next frame.
#[test]
fn a_frame_measures_the_first_tree_before_others_are_asked_for() {
    let text = numbered(1_000);
    let mut buffer = Buffer::from_text(&text);
    buffer.take_changes();
    let pieces = Pieces::new((1, 0), buffer.len());
    let mut view = View {
        buffer,
        pieces,
        asked: Vec::new(),
    };
    view.frame();
    while view.answer() {}
    assert_eq!(view.count().1, 1);
    view.frame();
    while view.answer() {}
    assert!((7..=10).contains(&view.count().1), "{:?}", view.count());
}

#[test]
fn a_long_document_is_shown_to_its_end() {
    let mut view = View::of(&numbered(1_000));
    assert_eq!(view.frame()[0], ("0000".to_owned(), SPACE));
    // Those that are visible and the one below, but not the others.
    let (_, trees) = view.count();
    assert!((7..=10).contains(&trees), "{trees} trees");
    view.pieces.go_to_end();
    let shown = view.settle();
    let last = shown.last().cloned();
    assert_eq!(last, Some(("0999".to_owned(), VIEW.1 - SPACE - HIGH)));
    let screens = view.pieces.take_work().screens;
    assert!(screens < 2., "{screens}");
    view.pieces.go_to_start();
    assert_eq!(view.settle()[0], ("0000".to_owned(), SPACE));
}

#[test]
fn each_step_shows_what_comes_next() {
    let mut view = View::of(&numbered(200));
    let mut before = view.settle();
    for distance in [42., 150., 42., 190., -42., -150., -190., 1., -1.] {
        view.pieces.scroll_by(distance);
        let shown = view.settle();
        for (text, top) in &shown {
            if let Some((_, old)) = before.iter().find(|(old, _)| old == text) {
                assert!((old - distance - top).abs() < 0.01, "{text}: {old} {top}");
            }
        }
        let (first, last) = (shown[0].1, shown[shown.len() - 1].1);
        assert!(first <= SPACE && last + HIGH >= VIEW.1, "{first} {last}");
        let screens = view.pieces.take_work().screens;
        assert!(screens < 3., "{screens}");
        before = shown;
    }
}

#[test]
fn an_edit_asks_for_what_it_changed() {
    let mut view = View::of(&numbered(1_000));
    let shown = view.settle();
    view.edit(6 * 3..6 * 3, "x");
    // The old one stays, and the view says so.
    assert_eq!(view.frame(), shown);
    assert!(view.pieces.is_outdated());
    let new = view.settle();
    assert_eq!(
        numbers(&new)[..5],
        ["0000", "0001", "0002", "x0003", "0004"]
    );
    assert_eq!(view.count(), (1, 1));
    assert!(!view.pieces.is_outdated());

    // One far below asks for no tree, and nothing visible is old.
    view.edit(6 * 800..6 * 800, "x");
    assert!(!view.pieces.is_outdated());
    assert_eq!(view.settle(), new);
    assert_eq!(view.count(), (1, 0));
}

#[test]
fn an_edit_above_the_view_moves_nothing() {
    let mut view = View::of(&numbered(1_000));
    view.pieces.scroll_by(3_000.);
    view.settle();
    view.pieces.scroll_by(11.);
    let shown = view.settle();
    assert!(numbers(&shown)[0] > "0050", "{shown:?}");
    view.edit(6..12, "a\n\nb\n\nc\n\n");
    assert_eq!(view.frame(), shown);
    assert_eq!(view.settle(), shown);
    assert_eq!(view.count(), (1, 0));
    assert!(view.buffer.undo());
    let changes = view.buffer.take_changes();
    view.pieces.follow((1, 9), changes, view.buffer.len());
    assert_eq!(view.settle(), shown);
}

#[test]
fn a_name_changes_only_the_parts_that_use_it() {
    let text = format!("a ?\n\n{}=1\n\n", numbered(300));
    let mut view = View::of(&text);
    assert_eq!(numbers(&view.frame())[..2], ["a ?=1\n\n", "0000"]);
    view.edit(text.len() - 3..text.len() - 2, "2");
    let shown = view.settle();
    assert_eq!(numbers(&shown)[..2], ["a ?=2\n\n", "0000"]);
    assert_eq!(view.count(), (1, 1));
}

#[test]
fn another_width_keeps_the_place_and_the_trees() {
    let mut view = View::of(&numbered(300));
    view.pieces.scroll_by(1_000.);
    let shown = view.settle();
    view.asked.clear();
    let placed = view.pieces.place((200., 200.), |tree, may_be, _| {
        tree.map_or_else(
            || (String::new(), may_be),
            |tree| (tree.nodes[0].text.clone(), 2. * HIGH),
        )
    });
    assert_eq!(placed[0].item, shown[0].0);
    assert!((placed[0].top - 2. * shown[0].1).abs() < 0.01);
    assert!(!view.answer(), "{:?}", view.asked);
}

#[test]
fn the_view_keeps_few_trees() {
    let mut view = View::of(&numbered(1_000));
    for _ in 0..100 {
        view.pieces.scroll_by(150.);
        view.settle();
        assert!(view.pieces.trees().count() <= MOST_TREES);
    }
}

#[test]
fn a_renderer_that_failed_is_asked_after_the_next_edit() {
    let mut view = View::of(&numbered(20));
    view.edit(0..0, "x");
    assert!(view.pieces.next_question().is_some());
    view.pieces.fail();
    assert_eq!(view.pieces.next_question(), None);
    view.edit(0..0, "y");
    assert_eq!(view.settle()[0].0, "yx0000");
}

#[test]
fn a_text_that_is_read_anew_keeps_its_place() {
    let mut view = View::of(&numbered(300));
    view.pieces.scroll_by(1_000.);
    let shown = view.settle();
    view.pieces.follow((1, 7), None, view.buffer.len());
    assert_eq!(view.settle(), shown);
    // Another document begins at its beginning.
    view.pieces.follow((2, 0), None, view.buffer.len());
    assert_eq!(view.settle()[0], ("0000".to_owned(), SPACE));
}

#[test]
fn another_instance_is_asked_for_all_of_it() {
    let mut view = View::of(&numbered(300));
    view.pieces.scroll_by(1_000.);
    let shown = view.settle();
    view.asked.clear();
    view.pieces.fail();
    view.pieces.forget();
    // The old trees stay until the new ones come.
    assert_eq!(view.frame(), shown);
    assert!(view.pieces.is_outdated());
    assert_eq!(view.settle(), shown);
    let (outlines, trees) = view.count();
    assert!(outlines >= 3 && trees >= shown.len(), "{:?}", view.count());
    assert!(!view.pieces.is_outdated());
}

/// AC-035: at each place of a long document, few parts are drawn and laid out.
#[test]
fn a_document_of_100_000_lines_lays_out_what_is_visible() {
    let text: Vec<_> = (0..50_000)
        .map(|number| format!("{number:05}\n\n"))
        .collect();
    let text = text.concat();
    assert_eq!(text.lines().count(), 100_000);
    let mut view = View::of(&text);
    view.pieces.take_work();
    // The paragraphs that the view shows, `hidden` from the top of the document on, which
    // has a space there. Each is where it belongs.
    let expected = |hidden: f32| -> Vec<(String, f32)> {
        let place = |number: u16| f32::from(number).mul_add(HIGH, SPACE) - hidden;
        let visible = |top: &f32| top + HIGH > 0. && *top < VIEW.1;
        let shown = (0..50_000).map(|number| (format!("{number:05}"), place(number)));
        shown.filter(|(_, top)| visible(top)).collect()
    };
    let check = |view: &mut View, hidden: f32| {
        let shown = view.settle();
        let expected = expected(hidden);
        assert_eq!(numbers(&shown), numbers(&expected), "{hidden}");
        // A place far from the beginning is not exact to a hundredth.
        let mut both = shown.iter().zip(&expected);
        assert!(
            both.all(|((_, top), (_, own))| (top - own).abs() < 1.),
            "{hidden}: {shown:?}"
        );
        assert!(!view.answer(), "{hidden}");
        assert_eq!(view.frame(), shown, "{hidden}");
        let work = view.pieces.take_work();
        assert!(work.trees <= 20 && work.screens < 3., "{hidden}: {work:?}");
        view.asked.clear();
    };
    for place in 0..100_u8 {
        view.pieces.go_to_start();
        let distance = f32::from(place) * 15_000.;
        view.pieces.scroll_by(distance);
        check(&mut view, distance);
    }
    // And up again, from one to the other.
    for place in (0..99_u8).rev() {
        view.pieces.scroll_by(-15_000.);
        check(&mut view, f32::from(place) * 15_000.);
    }
    view.edit(text.len() - 4..text.len() - 4, "x");
    view.pieces.go_to_end();
    view.settle();
    assert_eq!(view.count().0, 1);
}

/// A document can begin with thousands of definitions, which show nothing.
#[test]
fn parts_that_show_nothing_do_not_hide_the_others() {
    for count in [64, 3_000] {
        let nothing = "[a]: b\n[c]: d\n\n".repeat(count);
        let mut view = View::of(&format!("{nothing}{}", numbered(300)));
        let visible = |view: &mut View| -> Vec<(String, f32)> {
            let shown = view.settle().into_iter();
            shown.filter(|(text, _)| !text.is_empty()).collect()
        };
        let shown = visible(&mut view);
        assert_eq!(shown[0], ("0000".to_owned(), SPACE), "{count}");
        assert_eq!(shown.len(), 7);
        // That they are empty is known also when their trees are gone.
        view.asked.clear();
        view.pieces.go_to_end();
        assert_eq!(
            visible(&mut view).last().map(|(text, _)| text.as_str()),
            Some("0299")
        );
        view.pieces.go_to_start();
        assert_eq!(visible(&mut view), shown);
        assert!(view.count().1 < 40, "{:?}", view.count());
        // One that shows something now is not empty any more.
        let place = nothing.len() / 2;
        view.edit(place..place, "x\n\n");
        assert_eq!(visible(&mut view)[0], ("x".to_owned(), SPACE));
    }
}

#[test]
fn a_part_that_showed_nothing_is_asked_again_for_a_new_name() {
    let text = format!("{}{}n\n\n", "[?\n\n".repeat(100), numbered(300));
    let mut view = View::of(&text);
    let is_there = |shown: &[(String, f32)], text: &str| shown.iter().any(|(own, _)| own == text);
    assert!(is_there(&view.settle(), "0000"));
    view.edit(text.len() - 2..text.len() - 2, "=");
    let shown = view.settle();
    assert_eq!(shown[0], ("n=\n\n".to_owned(), SPACE));
    assert!(!is_there(&shown, "0000"));

    // The same after the definition that counted is gone.
    let text = text + "0=\n\n1=\n\n";
    let mut view = View::of(&text);
    assert!(is_there(&view.settle(), "0000"));
    let place = text.len() - 7;
    view.edit(place..place + 1, "x");
    assert_eq!(view.settle()[0], ("1=\n\n".to_owned(), SPACE));
}

/// A document of `count` parts that are `high`, each with this tree. Asks at most `most`
/// times, and returns what the last frame shows: how many nodes each tree has.
fn settle_with(count: usize, high: f32, most: usize, tree: &dyn Fn() -> Tree) -> Vec<usize> {
    let text = numbered(count);
    let mut pieces = Pieces::new((1, 0), text.len());
    let mut asked = 0;
    loop {
        let placed = pieces.place(VIEW, |tree, may_be, _| {
            tree.map_or((usize::MAX, may_be), |tree| (tree.nodes.len(), high))
        });
        let Some(ask) = pieces.next_question() else {
            return placed.into_iter().map(|placed| placed.item).collect();
        };
        asked += 1;
        assert!(asked <= most, "it does not end");
        match ask {
            Ask::Outline(asked) => pieces.take_outline(outline(&text, &asked)),
            Ask::Part(_) => pieces.take_tree(tree()),
        }
    }
}

/// A tree of `count` nodes with a text of `length` bytes.
fn large_tree(count: usize, length: usize) -> Tree {
    let node = |text: String| Node {
        kind: NodeKind::Text(TextStyle::PLAIN),
        parent: None,
        style: 0,
        text,
    };
    let mut nodes = vec![node("a".repeat(length))];
    nodes.resize_with(count, || node(String::new()));
    Tree {
        revision: None,
        nodes,
    }
}

/// Two such trees are more than a view keeps, and the window draws neither.
#[test]
fn trees_that_are_too_large_are_asked_for_once() {
    let shown = settle_with(2, HIGH, 3, &|| large_tree(1, 9_000_000));
    assert_eq!(shown, [0, 0]);
}

/// All that is visible is kept, also if it is more than a view keeps otherwise.
#[test]
fn large_trees_that_are_visible_together_are_asked_for_once() {
    let shown = settle_with(60, 3.1, 61, &|| large_tree(4_096, 65_000));
    assert_eq!(shown, [4_096; 60]);
}

/// A high display with small letters shows more lines than a view keeps trees otherwise.
#[test]
fn each_part_that_is_visible_gets_its_tree() {
    let shown = settle_with(1_000, 2., 150, &|| large_tree(1, 1));
    assert_eq!(shown, [1; 96]);
}

/// A tree that shows a name goes when nothing defines that name any more.
#[test]
fn a_part_that_shows_nothing_again_is_asked_again() {
    let text = format!("[?\n\n{}n\n\n", numbered(300));
    let mut view = View::of(&text);
    let before = view.settle();
    assert_eq!(before[0], (String::new(), SPACE));
    let place = text.len() - 2;
    for _ in 0..2 {
        view.edit(place..place, "=");
        assert_eq!(view.settle()[0], ("n=\n\n".to_owned(), SPACE));
        view.edit(place..place + 1, "");
        assert_eq!(view.settle(), before);
        assert!(!view.pieces.is_outdated());
    }
}
