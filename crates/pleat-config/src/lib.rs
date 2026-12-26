//! Settings of Pleat (R-026; plan increment 12a): the defaults, over them the
//! text of `pleat.toml`, over that the flags of a launch. This crate reads no
//! file and knows no UI. `docs/configuration.md` lists the keys.

use std::borrow::Cow;
use std::fmt;
use std::time::Duration;

use toml::Spanned;
use toml::de::{DeTable, DeValue};

/// The bytes of 1 MB, as the spec counts.
const MB: u32 = 1_000_000;

/// What the user can set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Whether a document is saved without a key press.
    pub autosave: bool,
    /// How long after the last edit.
    pub autosave_delay: Duration,
    /// What happens when another program changes the file of a document
    /// without edits.
    pub reload: Reload,
    /// The most bytes of the undo history of one document.
    pub undo_budget: usize,
    /// The most bytes of all recovery checkpoints.
    pub recovery_cap: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            autosave: false,
            autosave_delay: Duration::from_secs(30),
            reload: Reload::Auto,
            undo_budget: 64_000_000,
            recovery_cap: 256_000_000,
        }
    }
}

/// What a document without edits does when its file changed (R-011).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reload {
    /// It shows the new text.
    Auto,
    /// It offers to.
    Prompt,
}

/// What [`read`] found in a text without errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The settings; a key that is not there has its default.
    pub settings: Settings,
    /// The keys that Pleat does not know, in the order of the text.
    pub warnings: Vec<Problem>,
}

/// Something wrong in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The line, counted from 1.
    pub line: usize,
    /// What is wrong, in one line.
    pub reason: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "line {}: {}", self.line, self.reason)
    }
}

/// A key of the configuration, as the reference describes it.
struct Key {
    /// Its table and name.
    name: &'static str,
    /// The values that it takes.
    #[cfg_attr(not(test), expect(dead_code, reason = "a test compares the reference"))]
    values: &'static str,
    #[cfg_attr(not(test), expect(dead_code, reason = "a test compares the reference"))]
    default: &'static str,
    #[cfg_attr(not(test), expect(dead_code, reason = "a test compares the reference"))]
    meaning: &'static str,
    /// Takes a value, or says what it has to be.
    set: fn(&mut Settings, &DeValue<'_>) -> Result<(), String>,
}

const KEYS: &[Key] = &[
    Key {
        name: "files.autosave",
        values: "`true` or `false`",
        default: "false",
        meaning: "Save a document that has a file without a key press.",
        set: |settings, value| {
            let DeValue::Boolean(on) = value else {
                return Err("`true` or `false`".to_owned());
            };
            settings.autosave = *on;
            Ok(())
        },
    },
    Key {
        name: "files.autosave_delay",
        values: "whole number of seconds, 1 to 3600",
        default: "30",
        meaning: "How long after the last edit autosave saves.",
        set: |settings, value| {
            let seconds = whole(value, "seconds", 3_600)?;
            settings.autosave_delay = Duration::from_secs(seconds.into());
            Ok(())
        },
    },
    Key {
        name: "files.reload",
        values: "`\"auto\"` or `\"prompt\"`",
        default: "\"auto\"",
        meaning: "When another program changes the file of a document without edits: show the new text at once, or offer to.",
        set: |settings, value| {
            settings.reload = match value {
                DeValue::String(text) if text == "auto" => Reload::Auto,
                DeValue::String(text) if text == "prompt" => Reload::Prompt,
                _ => return Err("`\"auto\"` or `\"prompt\"`".to_owned()),
            };
            Ok(())
        },
    },
    Key {
        name: "editor.undo_budget",
        values: "whole number of MB, 1 to 4096",
        default: "64",
        meaning: "The most memory for the undo history of one document. The oldest changes go first.",
        set: |settings, value| {
            let megabytes = whole(value, "MB", 4_096)?;
            // Past the end only where no history can be that long.
            let bytes = usize::try_from(u64::from(megabytes) * u64::from(MB));
            settings.undo_budget = bytes.unwrap_or(usize::MAX);
            Ok(())
        },
    },
    Key {
        name: "recovery.cap",
        values: "whole number of MB, 1 to 65536",
        default: "256",
        meaning: "The most disk space for the checkpoints of unsaved edits.",
        set: |settings, value| {
            let megabytes = whole(value, "MB", 65_536)?;
            settings.recovery_cap = u64::from(megabytes) * u64::from(MB);
            Ok(())
        },
    },
];

/// The whole number from 1 to `last` that `value` is.
fn whole(value: &DeValue<'_>, unit: &str, last: u32) -> Result<u32, String> {
    let number = match value {
        DeValue::Integer(number) => u32::from_str_radix(number.as_str(), number.radix()).ok(),
        _ => None,
    };
    let number = number.filter(|number| (1..=last).contains(number));
    number.ok_or_else(|| format!("a whole number of {unit} from 1 to {last}"))
}

fn not(name: &str, expected: &str) -> String {
    format!("`{name}` is not {expected}")
}

fn unknown(name: &str) -> String {
    format!("unknown key `{name}`")
}

/// Reads the bytes of `pleat.toml`.
///
/// # Errors
///
/// Everything that is wrong, in the order of the text; the first error only
/// if it is no TOML. No setting of it holds then.
pub fn read(bytes: &[u8]) -> Result<Reading, Vec<Problem>> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        vec![Problem {
            line: line(bytes, error.valid_up_to()),
            reason: "not UTF-8".to_owned(),
        }]
    })?;
    let table = DeTable::parse(text).map_err(|error| {
        let reason = error.message().replace('\n', " ");
        let line = line(bytes, error.span().unwrap_or_default().start);
        vec![Problem { line, reason }]
    })?;
    let mut reader = Reader {
        text,
        settings: Settings::default(),
        warnings: Vec::new(),
        errors: Vec::new(),
    };
    reader.table("", table.get_ref());
    let Reader {
        settings,
        mut warnings,
        mut errors,
        ..
    } = reader;
    if errors.is_empty() {
        warnings.sort_by_key(|warning| warning.line);
        return Ok(Reading { settings, warnings });
    }
    errors.sort_by_key(|error| error.line);
    Err(errors)
}

/// The line of the byte at `offset`, counted from 1.
fn line(bytes: &[u8], offset: usize) -> usize {
    let before = bytes.iter().take(offset);
    1 + before.filter(|byte| **byte == b'\n').count()
}

struct Reader<'a> {
    text: &'a str,
    settings: Settings,
    warnings: Vec<Problem>,
    errors: Vec<Problem>,
}

impl Reader<'_> {
    /// Reads `table`, whose keys have `prefix` before them.
    fn table(&mut self, prefix: &str, table: &DeTable<'_>) {
        for (key, value) in table {
            let name = format!("{prefix}{}", quoted(key.get_ref()));
            let inside = format!("{name}.");
            if let Some(known) = KEYS.iter().find(|known| known.name == name) {
                if let Err(expected) = (known.set)(&mut self.settings, value.get_ref()) {
                    let problem = self.problem(value, not(&name, &expected));
                    self.errors.push(problem);
                }
            } else if !KEYS.iter().any(|known| known.name.starts_with(&inside)) {
                let problem = self.problem(key, unknown(&name));
                self.warnings.push(problem);
            } else if let DeValue::Table(table) = value.get_ref() {
                self.table(&inside, table);
            } else {
                let problem = self.problem(value, not(&name, "a table"));
                self.errors.push(problem);
            }
        }
    }

    fn problem<T>(&self, place: &Spanned<T>, reason: String) -> Problem {
        Problem {
            line: line(self.text.as_bytes(), place.span().start),
            reason,
        }
    }
}

/// `key` as a part of a name with dots.
fn quoted(key: &str) -> Cow<'_, str> {
    let bare = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    if !key.is_empty() && key.bytes().all(bare) {
        Cow::Borrowed(key)
    } else {
        Cow::Owned(format!("{key:?}"))
    }
}

impl Settings {
    /// Takes the flag `<key>=<value>`. The value is written as in the file; a
    /// text needs no quotes. Returns a warning if Pleat does not know the key.
    ///
    /// # Errors
    ///
    /// What is wrong with it; the settings are as they were.
    pub fn set(&mut self, flag: &str) -> Result<Option<String>, String> {
        let parts = flag.split_once('=');
        let parts = parts.map(|(name, text)| (name.trim(), text.trim()));
        let Some((name, text)) = parts.filter(|(name, _)| !name.is_empty()) else {
            return Err(format!("`{flag}` is not `<key>=<value>`"));
        };
        let Some(key) = KEYS.iter().find(|key| key.name == name) else {
            return Ok(Some(unknown(name)));
        };
        let value = match DeValue::parse(text) {
            Ok(value) => value.into_inner(),
            Err(_) => DeValue::String(Cow::Borrowed(text)),
        };
        (key.set)(self, &value).map_err(|expected| not(name, &expected))?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
