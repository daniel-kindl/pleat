//! The keys that run a command (R-030, plan increment 12d2).

use pleat_strings::config as strings;
use pleat_strings::config::key;
use std::fmt;
use std::str::FromStr;

/// The keys with a name instead of a character: as in the file, and as a window
/// shows them.
const NAMED: &[(&str, &str)] = &[
    ("backspace", key::BACKSPACE),
    ("delete", key::DELETE),
    ("down", key::DOWN),
    ("end", key::END),
    ("enter", key::ENTER),
    ("escape", key::ESCAPE),
    ("home", key::HOME),
    ("insert", key::INSERT),
    ("left", key::LEFT),
    ("pagedown", key::PAGE_DOWN),
    ("pageup", key::PAGE_UP),
    ("right", key::RIGHT),
    ("space", key::SPACE),
    ("tab", key::TAB),
    ("up", key::UP),
];

/// A key with the modifiers that are held, such as `ctrl+shift+u`. It has Ctrl
/// or Alt, or is a function key: the others write text or move the caret.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Shortcut {
    ctrl: bool,
    alt: bool,
    shift: bool,
    /// In lower case.
    key: String,
}

/// What a text has to be to be a [`Shortcut`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoShortcut {
    /// It is none.
    Form,
    /// It has Shift and a digit or a sign. A keyboard gives another character
    /// then, and which one depends on its layout.
    Shift,
}

impl fmt::Display for NoShortcut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Form => strings::SHORTCUT,
            Self::Shift => strings::SHORTCUT_WITH_SHIFT,
        })
    }
}

impl std::error::Error for NoShortcut {}

impl FromStr for Shortcut {
    type Err = NoShortcut;

    /// Reads the modifiers `ctrl`, `alt` and `shift` in any order and then the
    /// key, with `+` between them, in any case.
    fn from_str(text: &str) -> Result<Self, NoShortcut> {
        let text = text.to_lowercase();
        let mut shortcut = Self {
            ctrl: false,
            alt: false,
            shift: false,
            key: String::new(),
        };
        let mut rest = text.as_str();
        // The key can be `+` too.
        while let Some((modifier, after)) = rest.split_once('+')
            && !after.is_empty()
        {
            let held = match modifier {
                "ctrl" => &mut shortcut.ctrl,
                "alt" => &mut shortcut.alt,
                "shift" => &mut shortcut.shift,
                _ => return Err(NoShortcut::Form),
            };
            if std::mem::replace(held, true) {
                return Err(NoShortcut::Form);
            }
            rest = after;
        }
        let mut characters = rest.chars();
        let character = characters.next().filter(|_| characters.next().is_none());
        // Of others, the UI toolkit gives a name that depends on the system.
        let written = character.is_some_and(|c| c.is_ascii_graphic());
        let function = (1..=24).any(|number| rest == format!("f{number}"));
        let named = NAMED.iter().any(|(name, _)| *name == rest);
        if !function && !((written || named) && (shortcut.ctrl || shortcut.alt)) {
            return Err(NoShortcut::Form);
        }
        if shortcut.shift && character.is_some_and(|c| !c.is_ascii_alphabetic()) {
            return Err(NoShortcut::Shift);
        }
        rest.clone_into(&mut shortcut.key);
        Ok(shortcut)
    }
}

impl Shortcut {
    /// The names of the modifiers that are held, each with `separator`, and
    /// then `key`.
    fn joined(&self, names: [&str; 3], separator: char, key: &str) -> String {
        let mut text = String::new();
        for (held, name) in [self.ctrl, self.alt, self.shift].into_iter().zip(names) {
            if held {
                text.push_str(name);
                text.push(separator);
            }
        }
        text + key
    }

    /// As the UI toolkit writes it, such as `ctrl-shift-u`.
    #[must_use]
    pub fn keystroke(&self) -> String {
        self.joined(["ctrl", "alt", "shift"], '-', &self.key)
    }

    /// As a window shows it, such as `Ctrl+Shift+U`.
    #[must_use]
    pub fn label(&self) -> String {
        let named = NAMED.iter().find(|(name, _)| *name == self.key);
        let key = named.map_or_else(|| self.key.to_uppercase(), |(_, label)| (*label).to_owned());
        self.joined([key::CTRL, key::ALT, key::SHIFT], '+', &key)
    }
}

impl fmt::Display for Shortcut {
    /// As the file has it.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.joined(["ctrl", "alt", "shift"], '+', &self.key))
    }
}

#[cfg(test)]
mod tests {
    use super::{NoShortcut, Shortcut};

    #[test]
    fn a_shortcut_is_read_and_shown() {
        for (text, file, toolkit, label) in [
            ("ctrl+s", "ctrl+s", "ctrl-s", "Ctrl+S"),
            (
                "Shift+CTRL+U",
                "ctrl+shift+u",
                "ctrl-shift-u",
                "Ctrl+Shift+U",
            ),
            ("ctrl++", "ctrl++", "ctrl-+", "Ctrl++"),
            ("ctrl+-", "ctrl+-", "ctrl--", "Ctrl+-"),
            ("alt+PageUp", "alt+pageup", "alt-pageup", "Alt+Page Up"),
            ("shift+f12", "shift+f12", "shift-f12", "Shift+F12"),
            ("alt+!", "alt+!", "alt-!", "Alt+!"),
            (
                "ctrl+shift+Tab",
                "ctrl+shift+tab",
                "ctrl-shift-tab",
                "Ctrl+Shift+Tab",
            ),
        ] {
            let shortcut: Shortcut = text.parse().unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(shortcut.to_string(), file);
            assert_eq!(shortcut.keystroke(), toolkit);
            assert_eq!(shortcut.label(), label);
        }
    }

    #[test]
    fn a_text_that_is_none_or_that_writes_is_refused() {
        for text in [
            "",
            "+",
            "ctrl",
            "ctrl+",
            "ctrl+shift",
            "s",
            "shift+s",
            "enter",
            "shift+tab",
            "f0",
            "f25",
            "ctrl+ab",
            "ctrl+a+b",
            "ctrl+ctrl+a",
            "super+a",
            "ctrl-a",
            "ctrl + a",
            "ctrl+a ",
            "alt+\u{e9}",
        ] {
            assert_eq!(text.parse::<Shortcut>(), Err(NoShortcut::Form), "{text:?}");
        }
        for text in ["ctrl+shift+!", "ctrl+shift+1", "alt+shift++"] {
            assert_eq!(text.parse::<Shortcut>(), Err(NoShortcut::Shift), "{text:?}");
        }
    }
}
