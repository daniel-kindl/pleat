//! Which tab has a file, when the session names it more than once.

use std::collections::HashMap;
use std::path::Path;

use pleat_files::external::canonical;

use super::{PaneState, WindowState};

/// Leaves each file in the first tab that names it, whatever the spelling, and
/// shows the tab of `launched` in its window. Gives the number of that window.
///
/// The active document of a window stays the active one, also in another pane.
pub fn one_tab_each(windows: &mut [WindowState], launched: Option<&Path>) -> Option<usize> {
    // The window, the pane and the tab.
    let mut places = HashMap::new();
    for (index, window) in windows.iter_mut().enumerate() {
        let mut focus = 0;
        let mut panes: Vec<PaneState> = Vec::new();
        for (number, pane) in std::mem::take(&mut window.panes).into_iter().enumerate() {
            let here = panes.len();
            let mut active = None;
            let mut shown = 0;
            let mut tabs = Vec::new();
            for (tab_number, tab) in pane.tabs.into_iter().enumerate() {
                let place = (index, here, tabs.len());
                let kept = *places.entry(canonical(&tab.path)).or_insert(place);
                if kept == place {
                    tabs.push(tab);
                    // Else the one before it, if the shown one is elsewhere.
                    if tab_number <= pane.shown {
                        shown = place.2;
                    }
                }
                if tab_number == pane.shown {
                    active = Some(kept);
                }
            }
            // Where the document is that this pane showed, if it is in this window.
            let active = active.filter(|(at, ..)| *at == index);
            if let Some((_, other, tab)) = active {
                if other == here {
                    shown = tab;
                } else if number == window.focus {
                    panes[other].shown = tab;
                }
            }
            if number == window.focus {
                focus = active.map_or(here, |(_, other, _)| other);
            }
            if !tabs.is_empty() {
                panes.push(PaneState { shown, tabs });
            }
        }
        window.focus = focus.min(panes.len().saturating_sub(1));
        window.panes = panes;
    }
    let (index, pane, tab) = *places.get(&canonical(launched?))?;
    let window = &mut windows[index];
    window.focus = pane;
    window.panes[pane].shown = tab;
    Some(index)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::one_tab_each;
    use crate::session::{Mode, PaneState, Place, TabState, WindowState};

    /// A window with these panes, each a tab for each letter and the shown one.
    fn window(focus: usize, panes: &[(&str, usize)]) -> WindowState {
        let folder = std::env::temp_dir();
        let tab = |(caret, name): (usize, char)| {
            // A large letter is another spelling of the small one.
            let path = if name.is_uppercase() {
                let name = folder.file_name().unwrap_or_default();
                folder.join("..").join(name)
            } else {
                folder.clone()
            };
            TabState {
                path: path.join(format!("{}-is-no-file", name.to_lowercase())),
                place: Place {
                    caret,
                    ..Place::default()
                },
            }
        };
        let pane = |(names, shown): &(&str, usize)| PaneState {
            shown: *shown,
            tabs: names.chars().enumerate().map(tab).collect(),
        };
        WindowState {
            bounds: [0, 0, 900, 650],
            mode: Mode::Normal,
            list: false,
            focus,
            panes: panes.iter().map(pane).collect(),
            folders: Vec::new(),
            workspace: None,
        }
    }

    /// The panes as `a[b]c`, with a star at the one with the focus.
    fn shown(window: &WindowState) -> String {
        let panes = window.panes.iter().enumerate().map(|(index, pane)| {
            let mut text = String::new();
            for (number, tab) in pane.tabs.iter().enumerate() {
                let name = tab.path.file_name().unwrap_or_default().to_string_lossy();
                let name = &name[..1];
                if number == pane.shown {
                    text += "[";
                    text += name;
                    text += "]";
                } else {
                    text += name;
                }
            }
            if index == window.focus {
                text += "*";
            }
            text
        });
        panes.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_file_has_one_tab_and_the_active_one_stays_active() {
        for (focus, panes, expected) in [
            (0, &[("abc", 1)][..], "a[b]c*"),
            (0, &[("abB", 2)], "a[b]*"),
            (0, &[("aAb", 1)], "[a]b*"),
            (0, &[("aAb", 2)], "a[b]*"),
            // The focus follows the document to another pane.
            (1, &[("ab", 0), ("Bc", 0)], "a[b]* [c]"),
            (1, &[("ab", 0), ("B", 0)], "a[b]*"),
            (2, &[("ab", 0), ("Ac", 1), ("dB", 1)], "a[b]* [c] [d]"),
            // A pane without the focus shows what is left of it.
            (0, &[("ab", 0), ("cBd", 1)], "[a]b* [c]d"),
            (0, &[("ab", 0), ("Bd", 0)], "[a]b* [d]"),
            // A pane that is gone counts no more.
            (2, &[("a", 0), ("A", 0), ("b", 0)], "[a] [b]*"),
            (0, &[], ""),
        ] {
            let mut windows = [window(focus, panes)];
            assert_eq!(one_tab_each(&mut windows, None), None);
            assert_eq!(shown(&windows[0]), expected, "{focus} {panes:?}");
        }
    }

    #[test]
    fn a_file_has_one_tab_in_all_windows() {
        let mut windows = [window(0, &[("ab", 0)]), window(1, &[("cd", 0), ("eB", 1)])];
        assert_eq!(one_tab_each(&mut windows, None), None);
        assert_eq!(windows.each_ref().map(shown), ["[a]b*", "[c]d [e]*"]);
        // Another window that has nothing left opens with an untitled document.
        let mut windows = [window(0, &[("ab", 0)]), window(0, &[("B", 0)])];
        assert_eq!(one_tab_each(&mut windows, None), None);
        assert_eq!(windows.each_ref().map(shown), ["[a]b*", ""]);
    }

    #[test]
    fn the_launched_file_shows_in_the_tab_that_it_has() {
        let file = window(0, &[("D", 0)]).panes[0].tabs[0].path.clone();
        let mut windows = [
            window(0, &[("ab", 0)]),
            window(0, &[("c", 0), ("ed", 0)]),
            window(0, &[("d", 0)]),
        ];
        assert_eq!(one_tab_each(&mut windows, Some(&file)), Some(1));
        assert_eq!(windows.each_ref().map(shown), ["[a]b*", "[c] e[d]*", ""]);
        // The place of the tab stays.
        assert_eq!(windows[1].panes[1].tabs[1].place.caret, 1);
        assert_eq!(one_tab_each(&mut windows, Some(Path::new("other"))), None);
    }
}
