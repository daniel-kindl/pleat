//! The commands of Pleat and their shortcuts, and the keys that are no command
//! (R-030, plan increment 12d).

use gpui::{Action, App, KeyBinding};

use super::{
    Backspace, Close, CloseBanner, CompareWithDisk, Copy, Cut, Delete, DiscardRecovery, Dismiss,
    Down, End, Home, KeepPluginsOff, Left, Newline, NextPane, NextTab, Open, Overwrite, PageDown,
    PageUp, Paste, PreviousPane, PreviousTab, Recover, Redo, ReloadFromDisk,
    ReopenWithNextEncoding, Right, Save, SaveAs, SaveAsUtf8, SelectAll, SelectDown, SelectEnd,
    SelectHome, SelectLeft, SelectPageDown, SelectPageUp, SelectRight, SelectUp, SelectWordLeft,
    SelectWordRight, ShowDocumentList, ShowPalette, ShowPanel, ShowPluginMetrics, ShowPreview,
    ShowSplitView, SplitPane, ToggleProfile, TurnPluginsOn, Undo, Up, WordLeft, WordRight,
};

/// A command that the palette lists.
pub struct Command {
    /// What names it in a configuration file.
    pub id: &'static str,
    pub title: &'static str,
    /// Its shortcuts without a configuration; the palette shows the first one.
    pub keys: &'static [&'static str],
    pub action: fn() -> Box<dyn Action>,
}

/// The identifier of the palette's own command, which also works in the palette.
pub const PALETTE: &str = "pleat.palette";

/// Those of the commands that the document list has a meaning of its own for.
pub const CLOSE: &str = "pleat.close";
pub const DOCUMENT_LIST: &str = "pleat.show-document-list";

pub const COMMANDS: &[Command] = &[
    Command {
        id: PALETTE,
        title: "Show all commands",
        keys: &["ctrl+shift+p"],
        action: || Box::new(ShowPalette),
    },
    Command {
        id: "pleat.undo",
        title: "Undo",
        keys: &["ctrl+z"],
        action: || Box::new(Undo),
    },
    Command {
        id: "pleat.redo",
        title: "Redo",
        keys: &["ctrl+shift+z", "ctrl+y"],
        action: || Box::new(Redo),
    },
    Command {
        id: "pleat.select-all",
        title: "Select all",
        keys: &["ctrl+a"],
        action: || Box::new(SelectAll),
    },
    Command {
        id: "pleat.copy",
        title: "Copy",
        keys: &["ctrl+c"],
        action: || Box::new(Copy),
    },
    Command {
        id: "pleat.cut",
        title: "Cut",
        keys: &["ctrl+x"],
        action: || Box::new(Cut),
    },
    Command {
        id: "pleat.paste",
        title: "Paste",
        keys: &["ctrl+v"],
        action: || Box::new(Paste),
    },
    Command {
        id: "pleat.open",
        title: "Open file…",
        keys: &["ctrl+o"],
        action: || Box::new(Open),
    },
    Command {
        id: "pleat.save",
        title: "Save",
        keys: &["ctrl+s"],
        action: || Box::new(Save),
    },
    Command {
        id: "pleat.save-as",
        title: "Save as…",
        keys: &["ctrl+shift+s"],
        action: || Box::new(SaveAs),
    },
    Command {
        id: "pleat.save-as-utf-8",
        title: "Save as UTF-8",
        keys: &["f8"],
        action: || Box::new(SaveAsUtf8),
    },
    Command {
        id: "pleat.reopen-with-next-encoding",
        title: "Reopen with the next encoding",
        keys: &["f6"],
        action: || Box::new(ReopenWithNextEncoding),
    },
    Command {
        id: "pleat.reload-from-disk",
        title: "Reload from disk",
        keys: &["alt+r"],
        action: || Box::new(ReloadFromDisk),
    },
    Command {
        id: "pleat.overwrite",
        title: "Overwrite the file on disk",
        keys: &["alt+o"],
        action: || Box::new(Overwrite),
    },
    Command {
        id: "pleat.compare-with-disk",
        title: "Compare with the file on disk",
        keys: &["alt+c"],
        action: || Box::new(CompareWithDisk),
    },
    Command {
        id: "pleat.recover",
        title: "Recover edits",
        keys: &["f9"],
        action: || Box::new(Recover),
    },
    Command {
        id: "pleat.discard-recovery",
        title: "Discard recovered edits",
        keys: &["shift+f9"],
        action: || Box::new(DiscardRecovery),
    },
    Command {
        id: "pleat.show-panel",
        title: "Show or hide the panels",
        keys: &["f4"],
        action: || Box::new(ShowPanel),
    },
    Command {
        id: "pleat.show-preview",
        title: "Show or hide the preview",
        keys: &["ctrl+shift+v"],
        action: || Box::new(ShowPreview),
    },
    Command {
        id: "pleat.show-split-view",
        title: "Show or hide the split view",
        keys: &["alt+v"],
        action: || Box::new(ShowSplitView),
    },
    Command {
        id: "pleat.keep-plugins-off",
        title: "Keep plugins off",
        keys: &["f7"],
        action: || Box::new(KeepPluginsOff),
    },
    Command {
        id: "pleat.turn-plugins-on",
        title: "Turn plugins on",
        keys: &["shift+f7"],
        action: || Box::new(TurnPluginsOn),
    },
    Command {
        id: "pleat.close-banner",
        title: "Close the first banner of a plugin",
        keys: &[],
        action: || Box::new(CloseBanner),
    },
    Command {
        id: CLOSE,
        title: "Close tab",
        keys: &["ctrl+w"],
        action: || Box::new(Close),
    },
    Command {
        id: "pleat.next-tab",
        title: "Next tab",
        keys: &["ctrl+tab"],
        action: || Box::new(NextTab),
    },
    Command {
        id: "pleat.previous-tab",
        title: "Previous tab",
        keys: &["ctrl+shift+tab"],
        action: || Box::new(PreviousTab),
    },
    Command {
        id: DOCUMENT_LIST,
        title: "Show or hide the document list",
        keys: &["ctrl+b"],
        action: || Box::new(ShowDocumentList),
    },
    Command {
        id: "pleat.split-pane",
        title: "Move the tab to a new pane",
        keys: &["ctrl+\\"],
        action: || Box::new(SplitPane),
    },
    Command {
        id: "pleat.next-pane",
        title: "Next pane",
        keys: &["alt+right"],
        action: || Box::new(NextPane),
    },
    Command {
        id: "pleat.previous-pane",
        title: "Previous pane",
        keys: &["alt+left"],
        action: || Box::new(PreviousPane),
    },
    Command {
        id: "pleat.show-plugin-metrics",
        title: "Show the metrics of the plugins",
        keys: &[],
        action: || Box::new(ShowPluginMetrics),
    },
    Command {
        id: "pleat.toggle-profile",
        title: "Start or stop a profile",
        keys: &[],
        action: || Box::new(ToggleProfile),
    },
];

/// Binds the keys that are no shortcut of a command: see [`super::shortcuts`].
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, None),
        KeyBinding::new("delete", Delete, None),
        KeyBinding::new("left", Left, None),
        KeyBinding::new("right", Right, None),
        KeyBinding::new("shift-left", SelectLeft, None),
        KeyBinding::new("shift-right", SelectRight, None),
        KeyBinding::new("home", Home, None),
        KeyBinding::new("end", End, None),
        KeyBinding::new("shift-home", SelectHome, None),
        KeyBinding::new("shift-end", SelectEnd, None),
        KeyBinding::new("ctrl-left", WordLeft, None),
        KeyBinding::new("ctrl-right", WordRight, None),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, None),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, None),
        KeyBinding::new("up", Up, None),
        KeyBinding::new("down", Down, None),
        KeyBinding::new("shift-up", SelectUp, None),
        KeyBinding::new("shift-down", SelectDown, None),
        KeyBinding::new("pageup", PageUp, None),
        KeyBinding::new("pagedown", PageDown, None),
        KeyBinding::new("shift-pageup", SelectPageUp, None),
        KeyBinding::new("shift-pagedown", SelectPageDown, None),
        KeyBinding::new("enter", Newline, None),
        KeyBinding::new("escape", Dismiss, None),
        // The query of the palette is no document.
        KeyBinding::new("ctrl-v", Paste, Some("Palette")),
        KeyBinding::new("tab", Right, Some("Dialog")),
        KeyBinding::new("shift-tab", Left, Some("Dialog")),
        KeyBinding::new("space", Newline, Some("Dialog")),
    ]);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use gpui::{Keystroke, OperatingSystem};
    use pleat_config::Shortcut;

    use super::COMMANDS;

    fn shortcut(keys: &str) -> Shortcut {
        keys.parse().unwrap_or_else(|e| panic!("{keys}: {e}"))
    }

    #[test]
    fn each_command_has_its_own_name_title_and_keys() {
        let ids: BTreeSet<_> = COMMANDS.iter().map(|command| command.id).collect();
        let titles: BTreeSet<_> = COMMANDS.iter().map(|command| command.title).collect();
        assert_eq!((ids.len(), titles.len()), (COMMANDS.len(), COMMANDS.len()));
        let all = || COMMANDS.iter().flat_map(|command| command.keys);
        let keys: BTreeSet<_> = all().map(|keys| shortcut(keys)).collect();
        assert_eq!(keys.len(), all().count());
        for keys in keys {
            assert!(
                Keystroke::parse_with_os(&keys.keystroke(), OperatingSystem::Linux).is_ok(),
                "{keys}"
            );
        }
    }

    /// The reference lists what the code has, and nothing else.
    #[test]
    fn the_reference_has_each_command() {
        let reference = include_str!("../../../../docs/configuration.md");
        let row = |command: &super::Command| {
            let keys = command.keys.iter().map(|keys| format!("`{keys}`"));
            let keys: Vec<_> = keys.collect();
            format!(
                "| {} | `{}` | {} |",
                command.title,
                command.id,
                keys.join(", ")
            )
        };
        let expected: Vec<_> = COMMANDS.iter().map(row).collect();
        let found = reference.lines().filter(|line| line.contains(" | `pleat."));
        assert_eq!(found.collect::<Vec<_>>(), expected);
    }
}
