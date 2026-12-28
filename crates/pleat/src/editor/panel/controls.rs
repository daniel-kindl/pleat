//! The buttons and the input lines of a panel, and the one that the keyboard is on
//! (plan increments 13d and 13e, `docs/abi/v1.md`, section 11.13).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{FocusHandle, Pixels, px};
use pleat_plugins::{Did, Node, NodeKind};

use crate::editor::text_line::TextLine;

/// See the module.
pub(super) struct Controls {
    pub focus: FocusHandle,
    choice: Choice,
    /// The input lines by their action numbers.
    lines: Lines,
    /// Counts the trees.
    tree: u64,
    /// The one that the last frame drew.
    drawn: Cell<u64>,
    /// Whether the next frame brings the chosen one into view.
    pub follows: Rc<Cell<bool>>,
}

/// The most bytes of an input line.
const MOST_INPUT: usize = 4_096;

/// An input line of the tree.
struct Line {
    /// The text that the plugin gave it.
    start: String,
    /// What the user made of it.
    line: TextLine,
}

/// The input lines of a tree by their action numbers.
#[derive(Default)]
struct Lines(BTreeMap<u16, Line>);

impl Lines {
    /// A line keeps the text of the user, unless the plugin gives it another one
    /// than before.
    fn follow(&mut self, nodes: &[Node]) {
        let mut before = std::mem::take(&mut self.0);
        for node in nodes {
            let NodeKind::Input(action) = node.kind else {
                continue;
            };
            let same = before.remove(&action);
            let line = same.filter(|line| line.start == node.text);
            let line = line.unwrap_or_else(|| Line {
                start: node.text.clone(),
                line: TextLine::new(&node.text, MOST_INPUT),
            });
            self.0.insert(action, line);
        }
    }

    fn texts(&self) -> BTreeMap<u16, String> {
        let lines = self.0.iter();
        lines
            .map(|(action, line)| (*action, line.line.text()))
            .collect()
    }
}

/// What the user does with the buttons and the input lines, in their order, and the
/// chosen one.
#[derive(Debug, Default)]
struct Choice {
    actions: Vec<Did>,
    chosen: Option<Did>,
    /// The keyboard came before there was one.
    is_waiting: bool,
}

impl Choice {
    fn follow(&mut self, actions: Vec<Did>) {
        self.actions = actions;
        self.chosen = self.chosen.filter(|chosen| self.actions.contains(chosen));
        if self.is_waiting {
            self.enter();
        }
    }

    fn enter(&mut self) {
        self.chosen = self.actions.first().copied();
        self.is_waiting = self.chosen.is_none();
    }

    fn step(&mut self, is_forward: bool) {
        self.is_waiting = false;
        let place = |chosen| self.actions.iter().position(|action| *action == chosen);
        let next = match (self.chosen.and_then(place), is_forward) {
            (Some(place), true) => (place + 1).min(self.actions.len() - 1),
            (Some(place), false) => place.saturating_sub(1),
            (None, true) => 0,
            (None, false) => self.actions.len().saturating_sub(1),
        };
        self.chosen = self.actions.get(next).copied();
    }
}

impl Controls {
    pub fn new(focus: FocusHandle) -> Self {
        Self {
            focus,
            choice: Choice::default(),
            lines: Lines::default(),
            tree: 0,
            drawn: Cell::new(0),
            follows: Rc::default(),
        }
    }

    /// Follows a new tree with these nodes, or with none that are drawn.
    pub fn follow(&mut self, nodes: &[Node]) {
        self.tree += 1;
        let actions = nodes.iter().filter_map(|node| match node.kind {
            NodeKind::Button(action) => Some(Did::Press(action)),
            NodeKind::Input(action) => Some(Did::Submit(action)),
            _ => None,
        });
        self.choice.follow(actions.collect());
        self.lines.follow(nodes);
        self.follows.set(true);
    }

    pub const fn has_any(&self) -> bool {
        !self.choice.actions.is_empty()
    }

    pub fn enter(&mut self) {
        self.choice.enter();
        self.follows.set(true);
    }

    pub fn step(&mut self, is_forward: bool) {
        self.choice.step(is_forward);
        self.follows.set(true);
    }

    pub const fn choose(&mut self, did: Did) {
        self.choice.chosen = Some(did);
        self.choice.is_waiting = false;
    }

    pub fn is_on(&self, did: Did) -> bool {
        self.choice.chosen == Some(did)
    }

    /// The input line with this action number.
    pub fn line(&self, action: u16) -> Option<&TextLine> {
        self.lines.0.get(&action).map(|line| &line.line)
    }

    /// The input line that the keyboard is on.
    pub fn chosen_line(&self) -> Option<&TextLine> {
        match self.choice.chosen? {
            Did::Submit(action) => self.line(action),
            Did::Press(_) => None,
        }
    }

    /// The same, to change it.
    pub fn chosen_line_mut(&mut self) -> Option<&mut TextLine> {
        match self.choice.chosen? {
            Did::Submit(action) => Some(&mut self.lines.0.get_mut(&action)?.line),
            Did::Press(_) => None,
        }
    }

    /// What the input lines have, by their action numbers.
    pub fn texts(&self) -> BTreeMap<u16, String> {
        self.lines.texts()
    }

    /// The number of the tree.
    pub const fn shown(&self) -> u64 {
        self.tree
    }

    /// A frame draws the tree.
    pub fn drawn(&self) {
        self.drawn.set(self.tree);
    }

    /// What Enter does where the keyboard is, if the last frame drew the tree.
    pub fn chosen(&self) -> Option<Did> {
        self.choice.chosen.filter(|_| self.drawn.get() == self.tree)
    }
}

/// How far down the view scrolls to show a button, or up if it is less than 0.
/// The top of one that is higher than the view comes first.
pub(super) fn distance(view: (Pixels, Pixels), button: (Pixels, Pixels)) -> Pixels {
    if button.0 < view.0 {
        button.0 - view.0
    } else {
        (button.1 - view.1).min(button.0 - view.0).max(px(0.))
    }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use pleat_plugins::{Did, Node, NodeKind};

    use super::{Choice, Lines, distance};

    fn after(choice: &mut Choice, steps: &[bool]) -> Option<u16> {
        for is_forward in steps {
            choice.step(*is_forward);
        }
        chosen(choice)
    }

    fn chosen(choice: &Choice) -> Option<u16> {
        choice.chosen.map(|did| match did {
            Did::Press(action) | Did::Submit(action) => action,
        })
    }

    fn buttons<const COUNT: usize>(actions: [u16; COUNT]) -> Vec<Did> {
        actions.map(Did::Press).into()
    }

    fn input(action: u16, text: &str) -> Node {
        Node {
            kind: NodeKind::Input(action),
            parent: None,
            style: 0,
            text: text.to_owned(),
        }
    }

    #[test]
    fn the_text_of_an_input_line_belongs_to_the_user() {
        let mut lines = Lines::default();
        lines.follow(&[input(1, "a"), input(2, "")]);
        let texts = |lines: &Lines| {
            let texts = lines.texts().into_iter();
            texts
                .map(|(action, text)| format!("{action}{text}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&lines), ["1a", "2"]);
        if let Some(line) = lines.0.get_mut(&1) {
            line.line.replace(None, "b");
        }
        // The same line, one that is gone, and another text for it.
        for (nodes, expected) in [
            (vec![input(1, "a"), input(2, "")], vec!["1ab", "2"]),
            (vec![input(1, "a")], vec!["1ab"]),
            (vec![input(1, "c"), input(2, "")], vec!["1c", "2"]),
            (vec![input(1, "a")], vec!["1a"]),
        ] {
            lines.follow(&nodes);
            assert_eq!(texts(&lines), expected);
        }
    }

    #[test]
    fn a_button_with_the_number_of_a_line_is_another_control() {
        let mut choice = Choice::default();
        choice.follow(vec![Did::Submit(1)]);
        choice.enter();
        choice.follow(vec![Did::Press(1)]);
        assert_eq!(choice.chosen, None);
    }

    #[test]
    fn the_keyboard_goes_from_button_to_button() {
        let mut choice = Choice::default();
        choice.follow(buttons([5, 3, 9]));
        assert_eq!(chosen(&choice), None);
        choice.enter();
        assert_eq!(chosen(&choice), Some(5));
        assert_eq!(after(&mut choice, &[true]), Some(3));
        assert_eq!(after(&mut choice, &[true, true]), Some(9));
        assert_eq!(after(&mut choice, &[false]), Some(3));
        assert_eq!(after(&mut choice, &[false, false]), Some(5));
    }

    #[test]
    fn a_new_tree_keeps_the_button_with_the_same_number() {
        let mut choice = Choice::default();
        choice.follow(buttons([5, 3, 9]));
        choice.enter();
        choice.step(true);
        choice.follow(buttons([1, 9, 3]));
        assert_eq!(chosen(&choice), Some(3));
        // Without it, the next arrow key goes to a button.
        for (is_forward, expected) in [(true, 1), (false, 9)] {
            choice.follow(buttons([1, 9]));
            assert_eq!(chosen(&choice), None);
            assert_eq!(after(&mut choice, &[is_forward]), Some(expected));
            choice.follow(buttons([3]));
        }
        choice.follow(Vec::new());
        assert_eq!(after(&mut choice, &[true, false]), None);
    }

    #[test]
    fn a_panel_without_a_button_yet_has_the_keyboard_on_the_first_one_that_comes() {
        let mut choice = Choice::default();
        choice.enter();
        choice.follow(Vec::new());
        choice.follow(buttons([4, 2]));
        assert_eq!(chosen(&choice), Some(4));
        choice.follow(buttons([2]));
        assert_eq!(chosen(&choice), None);
    }

    #[test]
    fn a_button_comes_into_view() {
        let view = (px(100.), px(200.));
        for (top, bottom, expected) in [
            (100., 200., 0.),
            (90., 110., -10.),
            (190., 215., 15.),
            // Higher than the view.
            (150., 400., 50.),
            (50., 400., -50.),
        ] {
            assert_eq!(distance(view, (px(top), px(bottom))), px(expected));
        }
    }
}
