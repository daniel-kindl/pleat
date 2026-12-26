//! The commands of Pleat and their keys (R-030, plan increment 12d).

use gpui::{Action, App, KeyBinding, Keystroke};

use super::{
    Backspace, Close, CompareWithDisk, Copy, Cut, Delete, DiscardRecovery, Dismiss, Down, End,
    Home, KeepPluginsOff, Left, Newline, Open, Overwrite, PageDown, PageUp, Paste, Recover, Redo,
    ReloadFromDisk, ReopenWithNextEncoding, Right, Save, SaveAs, SaveAsUtf8, SelectAll, SelectDown,
    SelectEnd, SelectHome, SelectLeft, SelectPageDown, SelectPageUp, SelectRight, SelectUp,
    SelectWordLeft, SelectWordRight, ShowPalette, ShowPanel, TurnPluginsOn, Undo, Up, WordLeft,
    WordRight,
};

/// A command that the palette lists.
pub struct Command {
    /// What names it in a configuration file.
    #[cfg_attr(not(test), expect(dead_code, reason = "the shortcuts of 12d2 use it"))]
    pub id: &'static str,
    pub title: &'static str,
    /// Its keys; the palette shows the first one.
    pub keys: &'static [&'static str],
    pub action: fn() -> Box<dyn Action>,
}

pub const COMMANDS: &[Command] = &[
    Command {
        id: "pleat.undo",
        title: "Undo",
        keys: &["ctrl-z"],
        action: || Box::new(Undo),
    },
    Command {
        id: "pleat.redo",
        title: "Redo",
        keys: &["ctrl-shift-z", "ctrl-y"],
        action: || Box::new(Redo),
    },
    Command {
        id: "pleat.select-all",
        title: "Select all",
        keys: &["ctrl-a"],
        action: || Box::new(SelectAll),
    },
    Command {
        id: "pleat.copy",
        title: "Copy",
        keys: &["ctrl-c"],
        action: || Box::new(Copy),
    },
    Command {
        id: "pleat.cut",
        title: "Cut",
        keys: &["ctrl-x"],
        action: || Box::new(Cut),
    },
    Command {
        id: "pleat.paste",
        title: "Paste",
        keys: &["ctrl-v"],
        action: || Box::new(Paste),
    },
    Command {
        id: "pleat.open",
        title: "Open file…",
        keys: &["ctrl-o"],
        action: || Box::new(Open),
    },
    Command {
        id: "pleat.save",
        title: "Save",
        keys: &["ctrl-s"],
        action: || Box::new(Save),
    },
    Command {
        id: "pleat.save-as",
        title: "Save as…",
        keys: &["ctrl-shift-s"],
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
        keys: &["alt-r"],
        action: || Box::new(ReloadFromDisk),
    },
    Command {
        id: "pleat.overwrite",
        title: "Overwrite the file on disk",
        keys: &["alt-o"],
        action: || Box::new(Overwrite),
    },
    Command {
        id: "pleat.compare-with-disk",
        title: "Compare with the file on disk",
        keys: &["alt-c"],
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
        keys: &["shift-f9"],
        action: || Box::new(DiscardRecovery),
    },
    Command {
        id: "pleat.show-panel",
        title: "Show or hide the panel",
        keys: &["f4"],
        action: || Box::new(ShowPanel),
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
        keys: &["shift-f7"],
        action: || Box::new(TurnPluginsOn),
    },
    Command {
        id: "pleat.close",
        title: "Close window",
        keys: &["ctrl-w"],
        action: || Box::new(Close),
    },
];

/// Binds the keys on Linux and Windows.
pub fn bind_keys(cx: &mut App) {
    // They move the caret or write text, or work in the palette too.
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-p", ShowPalette, None),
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
    ]);
    let bindings = COMMANDS.iter().flat_map(|command| {
        let keys = command.keys.iter();
        keys.filter_map(|keys| {
            KeyBinding::load(keys, (command.action)(), None, false, None, cx).ok()
        })
    });
    let bindings: Vec<_> = bindings.collect();
    cx.bind_keys(bindings);
}

/// `keys` as the window shows them, such as `Ctrl+Shift+S`.
pub fn shown(keys: &'static str) -> String {
    let Ok(keystroke) = Keystroke::parse(keys) else {
        return keys.to_owned();
    };
    let modifiers = [
        (keystroke.modifiers.control, "Ctrl+"),
        (keystroke.modifiers.alt, "Alt+"),
        (keystroke.modifiers.shift, "Shift+"),
    ];
    let modifiers = modifiers.into_iter().filter(|(held, _)| *held);
    let modifiers: String = modifiers.map(|(_, name)| name).collect();
    modifiers + &keystroke.key.to_uppercase()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use gpui::Keystroke;

    use super::{COMMANDS, shown};

    #[test]
    fn each_command_has_its_own_name_title_and_keys() {
        let ids: BTreeSet<_> = COMMANDS.iter().map(|command| command.id).collect();
        let titles: BTreeSet<_> = COMMANDS.iter().map(|command| command.title).collect();
        assert_eq!((ids.len(), titles.len()), (COMMANDS.len(), COMMANDS.len()));
        let all = || COMMANDS.iter().flat_map(|command| command.keys);
        let keys: BTreeSet<_> = all().collect();
        assert_eq!(keys.len(), all().count());
        for keys in keys {
            assert!(Keystroke::parse(keys).is_ok(), "{keys}");
        }
    }

    #[test]
    fn keys_are_shown_as_the_keyboard_has_them() {
        for (keys, expected) in [
            ("ctrl-shift-s", "Ctrl+Shift+S"),
            ("alt-r", "Alt+R"),
            ("shift-f9", "Shift+F9"),
        ] {
            assert_eq!(shown(keys), expected);
        }
    }
}
