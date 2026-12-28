//! The buttons of a panel, and the one that the keyboard is on (plan increment
//! 13d, `docs/abi/v1.md`, section 11.13).

use std::cell::Cell;
use std::rc::Rc;

use gpui::{FocusHandle, Pixels, px};
use pleat_plugins::{Node, NodeKind};

/// See the module.
pub(super) struct Controls {
    pub focus: FocusHandle,
    choice: Choice,
    /// Counts the trees.
    tree: u64,
    /// The one that the last frame drew.
    drawn: Cell<u64>,
    /// Whether the next frame brings the chosen button into view.
    pub follows: Rc<Cell<bool>>,
}

/// The action numbers of the buttons in their order, and the chosen one.
#[derive(Debug, Default)]
struct Choice {
    actions: Vec<u16>,
    chosen: Option<u16>,
    /// The keyboard came before there was a button.
    is_waiting: bool,
}

impl Choice {
    fn follow(&mut self, actions: Vec<u16>) {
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
            tree: 0,
            drawn: Cell::new(0),
            follows: Rc::default(),
        }
    }

    /// Follows a new tree with these nodes, or with none that are drawn.
    pub fn follow(&mut self, nodes: &[Node]) {
        self.tree += 1;
        let actions = nodes.iter().filter_map(|node| match node.kind {
            NodeKind::Button(action) => Some(action),
            _ => None,
        });
        self.choice.follow(actions.collect());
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

    pub const fn choose(&mut self, action: u16) {
        self.choice.chosen = Some(action);
        self.choice.is_waiting = false;
    }

    pub fn is_on(&self, action: u16) -> bool {
        self.choice.chosen == Some(action)
    }

    /// The number of the tree.
    pub const fn shown(&self) -> u64 {
        self.tree
    }

    /// A frame draws the tree.
    pub fn drawn(&self) {
        self.drawn.set(self.tree);
    }

    /// The button that the keyboard is on, if the last frame drew its tree.
    pub fn chosen(&self) -> Option<u16> {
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

    use super::{Choice, distance};

    fn after(choice: &mut Choice, steps: &[bool]) -> Option<u16> {
        for is_forward in steps {
            choice.step(*is_forward);
        }
        choice.chosen
    }

    #[test]
    fn the_keyboard_goes_from_button_to_button() {
        let mut choice = Choice::default();
        choice.follow(vec![5, 3, 9]);
        assert_eq!(choice.chosen, None);
        choice.enter();
        assert_eq!(choice.chosen, Some(5));
        assert_eq!(after(&mut choice, &[true]), Some(3));
        assert_eq!(after(&mut choice, &[true, true]), Some(9));
        assert_eq!(after(&mut choice, &[false]), Some(3));
        assert_eq!(after(&mut choice, &[false, false]), Some(5));
    }

    #[test]
    fn a_new_tree_keeps_the_button_with_the_same_number() {
        let mut choice = Choice::default();
        choice.follow(vec![5, 3, 9]);
        choice.enter();
        choice.step(true);
        choice.follow(vec![1, 9, 3]);
        assert_eq!(choice.chosen, Some(3));
        // Without it, the next arrow key goes to a button.
        for (is_forward, chosen) in [(true, 1), (false, 9)] {
            choice.follow(vec![1, 9]);
            assert_eq!(choice.chosen, None);
            assert_eq!(after(&mut choice, &[is_forward]), Some(chosen));
            choice.follow(vec![3]);
        }
        choice.follow(Vec::new());
        assert_eq!(after(&mut choice, &[true, false]), None);
    }

    #[test]
    fn a_panel_without_a_button_yet_has_the_keyboard_on_the_first_one_that_comes() {
        let mut choice = Choice::default();
        choice.enter();
        choice.follow(Vec::new());
        choice.follow(vec![4, 2]);
        assert_eq!(choice.chosen, Some(4));
        choice.follow(vec![2]);
        assert_eq!(choice.chosen, None);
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
