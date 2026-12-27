//! The commands of Pleat and their shortcuts, and the keys that are no command
//! (R-030, plan increment 12d).

use gpui::{Action, App, KeyBinding};

use super::{
    Backspace, Close, CloseBanner, CloseFolder, CompareWithDisk, Copy, Cut, Delete,
    DiscardRecovery, Dismiss, Down, End, Home, KeepPluginsOff, Left, NewWindow, Newline, NextPane,
    NextTab, Open, OpenFolder, OpenWorkspace, Overwrite, PageDown, PageUp, Paste, PreviousPane,
    PreviousTab, Recover, Redo, ReloadFromDisk, ReopenWithNextEncoding, Right, Save, SaveAs,
    SaveAsUtf8, SaveWorkspace, SelectAll, SelectDown, SelectEnd, SelectHome, SelectLeft,
    SelectPageDown, SelectPageUp, SelectRight, SelectUp, SelectWordLeft, SelectWordRight,
    ShowDocumentList, ShowPalette, ShowPanel, ShowPluginMetrics, ShowPreview, ShowSplitView,
    SplitPane, ToggleProfile, TurnPluginsOn, Undo, Up, WordLeft, WordRight,
};
use crate::strings::command;

/// A command that the palette lists.
pub struct Command {
    /// What names it in a configuration file.
    pub id: &'static str,
    pub title: &'static str,
    /// Its shortcuts without a configuration; the palette shows the first one.
    pub keys: &'static [&'static str],
    pub action: fn() -> Box<dyn Action>,
}

/// The identifiers of the commands on the selection of the document.
pub const UNDO: &str = "pleat.undo";
pub const REDO: &str = "pleat.redo";
pub const SELECT_ALL: &str = "pleat.select-all";
pub const COPY: &str = "pleat.copy";
pub const CUT: &str = "pleat.cut";
pub const PASTE: &str = "pleat.paste";
/// The identifier of the palette's own command, which also works in the palette.
pub const PALETTE: &str = "pleat.palette";

/// The one that a panel has a meaning of its own for.
pub const SHOW_PANEL: &str = "pleat.show-panel";

/// Those of the commands that the document list has a meaning of its own for.
pub const CLOSE: &str = "pleat.close";
pub const DOCUMENT_LIST: &str = "pleat.show-document-list";

/// Those that need a plugin with a provider of workspaces.
pub const OPEN_WORKSPACE: &str = "pleat.open-workspace";
pub const SAVE_WORKSPACE: &str = "pleat.save-workspace";

pub const COMMANDS: &[Command] = &[
    Command {
        id: PALETTE,
        title: command::PALETTE,
        keys: &["ctrl+shift+p"],
        action: || Box::new(ShowPalette),
    },
    Command {
        id: UNDO,
        title: command::UNDO,
        keys: &["ctrl+z"],
        action: || Box::new(Undo),
    },
    Command {
        id: REDO,
        title: command::REDO,
        keys: &["ctrl+shift+z", "ctrl+y"],
        action: || Box::new(Redo),
    },
    Command {
        id: SELECT_ALL,
        title: command::SELECT_ALL,
        keys: &["ctrl+a"],
        action: || Box::new(SelectAll),
    },
    Command {
        id: COPY,
        title: command::COPY,
        keys: &["ctrl+c"],
        action: || Box::new(Copy),
    },
    Command {
        id: CUT,
        title: command::CUT,
        keys: &["ctrl+x"],
        action: || Box::new(Cut),
    },
    Command {
        id: PASTE,
        title: command::PASTE,
        keys: &["ctrl+v"],
        action: || Box::new(Paste),
    },
    Command {
        id: "pleat.open",
        title: command::OPEN,
        keys: &["ctrl+o"],
        action: || Box::new(Open),
    },
    Command {
        id: "pleat.open-folder",
        title: command::OPEN_FOLDER,
        keys: &["ctrl+shift+o"],
        action: || Box::new(OpenFolder),
    },
    Command {
        id: "pleat.close-folder",
        title: command::CLOSE_FOLDER,
        keys: &[],
        action: || Box::new(CloseFolder),
    },
    Command {
        id: OPEN_WORKSPACE,
        title: command::OPEN_WORKSPACE,
        keys: &[],
        action: || Box::new(OpenWorkspace),
    },
    Command {
        id: SAVE_WORKSPACE,
        title: command::SAVE_WORKSPACE,
        keys: &[],
        action: || Box::new(SaveWorkspace),
    },
    Command {
        id: "pleat.new-window",
        title: command::NEW_WINDOW,
        keys: &["ctrl+shift+n"],
        action: || Box::new(NewWindow),
    },
    Command {
        id: "pleat.save",
        title: command::SAVE,
        keys: &["ctrl+s"],
        action: || Box::new(Save),
    },
    Command {
        id: "pleat.save-as",
        title: command::SAVE_AS,
        keys: &["ctrl+shift+s"],
        action: || Box::new(SaveAs),
    },
    Command {
        id: "pleat.save-as-utf-8",
        title: command::SAVE_AS_UTF_8,
        keys: &["f8"],
        action: || Box::new(SaveAsUtf8),
    },
    Command {
        id: "pleat.reopen-with-next-encoding",
        title: command::REOPEN_WITH_NEXT_ENCODING,
        keys: &["f6"],
        action: || Box::new(ReopenWithNextEncoding),
    },
    Command {
        id: "pleat.reload-from-disk",
        title: command::RELOAD_FROM_DISK,
        keys: &["alt+r"],
        action: || Box::new(ReloadFromDisk),
    },
    Command {
        id: "pleat.overwrite",
        title: command::OVERWRITE,
        keys: &["alt+o"],
        action: || Box::new(Overwrite),
    },
    Command {
        id: "pleat.compare-with-disk",
        title: command::COMPARE_WITH_DISK,
        keys: &["alt+c"],
        action: || Box::new(CompareWithDisk),
    },
    Command {
        id: "pleat.recover",
        title: command::RECOVER,
        keys: &["f9"],
        action: || Box::new(Recover),
    },
    Command {
        id: "pleat.discard-recovery",
        title: command::DISCARD_RECOVERY,
        keys: &["shift+f9"],
        action: || Box::new(DiscardRecovery),
    },
    Command {
        id: SHOW_PANEL,
        title: command::SHOW_PANEL,
        keys: &["f4"],
        action: || Box::new(ShowPanel),
    },
    Command {
        id: "pleat.show-preview",
        title: command::SHOW_PREVIEW,
        keys: &["ctrl+shift+v"],
        action: || Box::new(ShowPreview),
    },
    Command {
        id: "pleat.show-split-view",
        title: command::SHOW_SPLIT_VIEW,
        keys: &["alt+v"],
        action: || Box::new(ShowSplitView),
    },
    Command {
        id: "pleat.keep-plugins-off",
        title: command::KEEP_PLUGINS_OFF,
        keys: &["f7"],
        action: || Box::new(KeepPluginsOff),
    },
    Command {
        id: "pleat.turn-plugins-on",
        title: command::TURN_PLUGINS_ON,
        keys: &["shift+f7"],
        action: || Box::new(TurnPluginsOn),
    },
    Command {
        id: "pleat.close-banner",
        title: command::CLOSE_BANNER,
        keys: &[],
        action: || Box::new(CloseBanner),
    },
    Command {
        id: CLOSE,
        title: command::CLOSE,
        keys: &["ctrl+w"],
        action: || Box::new(Close),
    },
    Command {
        id: "pleat.next-tab",
        title: command::NEXT_TAB,
        keys: &["ctrl+tab"],
        action: || Box::new(NextTab),
    },
    Command {
        id: "pleat.previous-tab",
        title: command::PREVIOUS_TAB,
        keys: &["ctrl+shift+tab"],
        action: || Box::new(PreviousTab),
    },
    Command {
        id: DOCUMENT_LIST,
        title: command::SHOW_DOCUMENT_LIST,
        keys: &["ctrl+b"],
        action: || Box::new(ShowDocumentList),
    },
    Command {
        id: "pleat.split-pane",
        title: command::SPLIT_PANE,
        keys: &["ctrl+\\"],
        action: || Box::new(SplitPane),
    },
    Command {
        id: "pleat.next-pane",
        title: command::NEXT_PANE,
        keys: &["alt+right"],
        action: || Box::new(NextPane),
    },
    Command {
        id: "pleat.previous-pane",
        title: command::PREVIOUS_PANE,
        keys: &["alt+left"],
        action: || Box::new(PreviousPane),
    },
    Command {
        id: "pleat.show-plugin-metrics",
        title: command::SHOW_PLUGIN_METRICS,
        keys: &[],
        action: || Box::new(ShowPluginMetrics),
    },
    Command {
        id: "pleat.toggle-profile",
        title: command::TOGGLE_PROFILE,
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
        KeyBinding::new("ctrl-v", Paste, Some("InputLine")),
        KeyBinding::new("tab", Down, Some("Panel")),
        KeyBinding::new("shift-tab", Up, Some("Panel")),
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
