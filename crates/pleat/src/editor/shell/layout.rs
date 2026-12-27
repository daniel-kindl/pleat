//! Which tab is in which pane (plan increment 12g2). It is plain data, without
//! a window.
//!
//! The window has its tabs in one row, pane by pane, and names each by its place
//! in that row.

use std::ops::Range;

/// The panes of a window, from left to right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Never empty.
    panes: Vec<Pane>,
    /// The pane with the focus.
    focused: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pane {
    /// How many tabs it has; none only before the first one of the window.
    tabs: usize,
    /// The one that it shows, counted in the pane.
    shown: usize,
    /// The first one that its bar has a place for, counted in the pane.
    first: usize,
}

/// The tab that shows after the one at `closed`, of `count`, has closed: the
/// next one, or the last one. `shown` showed before.
const fn after_close(closed: usize, shown: usize, count: usize) -> usize {
    if closed < shown || shown + 1 == count {
        shown.saturating_sub(1)
    } else {
        shown
    }
}

impl Layout {
    /// The panes with these numbers of tabs, none of them 0, and the shown one
    /// of each.
    pub fn of(panes: impl IntoIterator<Item = (usize, usize)>, focused: usize) -> Self {
        let panes = panes.into_iter().map(|(tabs, shown)| Pane {
            tabs,
            shown: shown.min(tabs - 1),
            first: 0,
        });
        let panes: Vec<_> = panes.collect();
        if panes.is_empty() {
            return Self::default();
        }
        Self {
            focused: focused.min(panes.len() - 1),
            panes,
        }
    }

    pub const fn panes(&self) -> usize {
        self.panes.len()
    }

    pub const fn focused(&self) -> usize {
        self.focused
    }

    /// The tabs of `pane`.
    pub fn tabs(&self, pane: usize) -> Range<usize> {
        let start = self.panes[..pane].iter().map(|pane| pane.tabs).sum();
        start..start + self.panes[pane].tabs
    }

    /// The tab that `pane` shows.
    pub fn shown(&self, pane: usize) -> usize {
        self.tabs(pane).start + self.panes[pane].shown
    }

    /// The tab that the pane with the focus shows.
    pub fn active(&self) -> usize {
        self.shown(self.focused)
    }

    fn pane_of(&self, tab: usize) -> usize {
        let mut panes = 0..self.panes.len();
        let pane = panes.find(|pane| self.tabs(*pane).contains(&tab));
        pane.unwrap_or(self.focused)
    }

    /// Makes room for a new tab after the active one, and gives its place.
    pub fn insert(&mut self) -> usize {
        let pane = &mut self.panes[self.focused];
        let place = (pane.shown + 1).min(pane.tabs);
        pane.tabs += 1;
        self.tabs(self.focused).start + place
    }

    /// Shows `tab`, with the focus.
    pub fn show(&mut self, tab: usize) {
        self.focused = self.pane_of(tab);
        self.panes[self.focused].shown = tab - self.tabs(self.focused).start;
    }

    /// Takes `tab` away, and its pane with the last one. The focus then goes to
    /// the next pane, or to the last one.
    pub fn close(&mut self, tab: usize) {
        let index = self.pane_of(tab);
        let place = tab - self.tabs(index).start;
        let pane = &mut self.panes[index];
        pane.shown = after_close(place, pane.shown, pane.tabs);
        pane.tabs -= 1;
        if pane.tabs == 0 && self.panes.len() > 1 {
            self.panes.remove(index);
            if self.focused > index || self.focused == self.panes.len() {
                self.focused -= 1;
            }
        }
    }

    /// Moves the active tab into a new pane on the right, which gets the focus.
    /// Gives the places that the tab leaves and gets, or none if the pane has no
    /// other tab.
    pub fn split(&mut self) -> Option<(usize, usize)> {
        let (from, tabs) = (self.active(), self.tabs(self.focused));
        let pane = &mut self.panes[self.focused];
        if pane.tabs < 2 {
            return None;
        }
        pane.shown = after_close(pane.shown, pane.shown, pane.tabs);
        pane.tabs -= 1;
        self.focused += 1;
        self.panes.insert(self.focused, Pane::of_one());
        Some((from, tabs.end - 1))
    }

    /// The tab after the active one in its pane, or before it if `step` is
    /// negative, and around the end.
    pub fn tab_after(&self, step: isize) -> usize {
        let pane = &self.panes[self.focused];
        self.tabs(self.focused).start + around(pane.shown, step, pane.tabs)
    }

    /// The tab that the next pane shows, or the previous one if `step` is
    /// negative.
    pub fn pane_after(&self, step: isize) -> usize {
        self.shown(around(self.focused, step, self.panes.len()))
    }

    /// The tabs that the bar of `pane` shows, for the ones that `fitting` gives
    /// for the first one, the shown one and their number, counted in the pane.
    pub fn fit(
        &mut self,
        pane: usize,
        fitting: impl FnOnce(usize, usize, usize) -> Range<usize>,
    ) -> Range<usize> {
        let start = self.tabs(pane).start;
        let pane = &mut self.panes[pane];
        let shown = fitting(pane.first, pane.shown, pane.tabs);
        pane.first = shown.start;
        start + shown.start..start + shown.end
    }
}

impl Default for Layout {
    fn default() -> Self {
        let pane = Pane {
            tabs: 0,
            ..Pane::of_one()
        };
        Self {
            panes: vec![pane],
            focused: 0,
        }
    }
}

impl Pane {
    const fn of_one() -> Self {
        Self {
            tabs: 1,
            shown: 0,
            first: 0,
        }
    }
}

/// The place after `place`, of `count`, or before it if `step` is negative, and
/// around the end.
const fn around(place: usize, step: isize, count: usize) -> usize {
    let step = if step < 0 { count - 1 } else { 1 };
    (place + step) % count
}

#[cfg(test)]
mod tests {
    use super::{Layout, after_close};

    /// One pane with this many tabs, which shows the last one.
    fn one_pane(tabs: usize) -> Layout {
        let mut layout = Layout::default();
        for _ in 0..tabs {
            let tab = layout.insert();
            layout.show(tab);
        }
        layout
    }

    /// The tabs of each pane, and the shown one.
    fn panes(layout: &Layout) -> Vec<(std::ops::Range<usize>, usize)> {
        let panes = 0..layout.panes();
        panes
            .map(|pane| (layout.tabs(pane), layout.shown(pane)))
            .collect()
    }

    #[test]
    fn a_closed_tab_gives_its_place_to_the_next_one() {
        // The shown one: the next one takes its place, or the last one.
        assert_eq!(after_close(0, 0, 3), 0);
        assert_eq!(after_close(1, 1, 3), 1);
        assert_eq!(after_close(2, 2, 3), 1);
        // Another one: the shown one stays.
        assert_eq!(after_close(0, 2, 3), 1);
        assert_eq!(after_close(0, 1, 3), 0);
        assert_eq!(after_close(2, 1, 3), 1);
        assert_eq!(after_close(2, 0, 3), 0);
    }

    #[test]
    fn a_new_tab_comes_after_the_active_one() {
        let mut layout = one_pane(3);
        assert_eq!(layout.active(), 2);
        layout.show(0);
        assert_eq!(layout.insert(), 1);
        assert_eq!(panes(&layout), [(0..4, 0)]);
    }

    #[test]
    fn a_split_moves_the_active_tab_to_the_right() {
        let mut layout = one_pane(1);
        assert_eq!(layout.split(), None);
        let mut layout = one_pane(3);
        layout.show(0);
        // It goes behind the two that stay.
        assert_eq!(layout.split(), Some((0, 2)));
        assert_eq!(panes(&layout), [(0..2, 0), (2..3, 2)]);
        assert_eq!((layout.focused(), layout.active()), (1, 2));
        // Between the two panes.
        layout.show(1);
        assert_eq!(layout.split(), Some((1, 1)));
        assert_eq!(panes(&layout), [(0..1, 0), (1..2, 1), (2..3, 2)]);
        assert_eq!(layout.focused(), 1);
    }

    #[test]
    fn a_new_tab_goes_to_the_pane_with_the_focus() {
        let mut layout = one_pane(2);
        layout.split();
        layout.show(0);
        assert_eq!(layout.insert(), 1);
        layout.show(1);
        assert_eq!(panes(&layout), [(0..2, 1), (2..3, 2)]);
    }

    #[test]
    fn the_last_tab_closes_its_pane() {
        let mut layout = one_pane(3);
        layout.split();
        layout.show(1);
        layout.split();
        // The middle one: the next one gets the focus.
        layout.close(1);
        assert_eq!(panes(&layout), [(0..1, 0), (1..2, 1)]);
        assert_eq!(layout.focused(), 1);
        // One before the focus: the focus stays on its document.
        let mut other = layout.clone();
        other.close(0);
        assert_eq!((other.focused(), other.active()), (0, 0));
        // The last one: the one before gets it.
        layout.close(1);
        assert_eq!((layout.focused(), layout.active()), (0, 0));
    }

    #[test]
    fn the_next_tab_and_pane_go_around_the_end() {
        let mut layout = one_pane(4);
        layout.split();
        layout.show(1);
        layout.split();
        // [0, 2] [1] [3], whose places are now 0, 1 | 2 | 3.
        assert_eq!(panes(&layout), [(0..2, 1), (2..3, 2), (3..4, 3)]);
        assert_eq!([1, -1].map(|step| layout.pane_after(step)), [3, 1]);
        assert_eq!([1, -1].map(|step| layout.tab_after(step)), [2, 2]);
        layout.show(1);
        assert_eq!([1, -1].map(|step| layout.tab_after(step)), [0, 0]);
        assert_eq!([1, -1].map(|step| layout.pane_after(step)), [2, 3]);
        layout.show(0);
        assert_eq!([1, -1].map(|step| layout.tab_after(step)), [1, 1]);
    }

    #[test]
    fn each_bar_shows_its_own_tabs() {
        let mut layout = one_pane(3);
        layout.split();
        assert_eq!(layout.fit(1, |_, _, count| 0..count), 2..3);
        assert_eq!(layout.fit(0, |_, shown, _| shown..shown + 1), 1..2);
        // The bar keeps its first tab.
        assert_eq!(layout.fit(0, |first, _, _| first..first + 1), 1..2);
    }
}
