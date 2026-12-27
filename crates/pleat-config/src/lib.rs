//! Settings of Pleat (R-026; plan increment 12a): the defaults, over them the
//! text of `pleat.toml`, over that the flags of a launch. This crate reads no
//! file and knows no UI. `docs/configuration.md` lists the keys. It also reads
//! the settings of a plugin's own, which only the plugin knows (12c3).

mod shortcut;
mod theme;
mod values;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use pleat_plugins::{Grants, Mode, Policy, Publisher, is_identifier};
use toml::Spanned;
use toml::de::{DeString, DeTable, DeValue};

pub use shortcut::{NoShortcut, Shortcut};
pub use theme::{Theme, ThemeReading, Token, read_theme};
pub use values::read_values;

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
    /// How long a log is kept (R-040).
    pub log_age: Duration,
    /// The most bytes of all logs.
    pub log_size: u64,
    /// Whether a plugin needs a signature of a publisher (R-025).
    pub signed: bool,
    /// The publishers whose signature counts then.
    pub publishers: Vec<Publisher>,
    /// What the user says about each plugin, by its identifier. One that is
    /// not here must not run.
    pub plugins: BTreeMap<String, pleat_plugins::Settings>,
    /// The name of the theme: one of Pleat's own, or of a file.
    pub theme: String,
    /// The identifier of the command that a shortcut runs, or `None` for a
    /// shortcut that does nothing (R-030).
    pub keys: BTreeMap<Shortcut, Option<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            autosave: false,
            autosave_delay: Duration::from_secs(30),
            reload: Reload::Auto,
            undo_budget: 64_000_000,
            recovery_cap: 256_000_000,
            log_age: Duration::from_hours(7 * 24),
            log_size: 25_000_000,
            signed: false,
            publishers: Vec::new(),
            plugins: BTreeMap::new(),
            theme: theme::DARK.to_owned(),
            keys: BTreeMap::new(),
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

/// A key that changes a `T`, as the reference describes it.
struct Key<T> {
    /// Its table and name.
    name: &'static str,
    /// The values that it takes.
    #[cfg_attr(not(test), expect(dead_code, reason = "a test compares the reference"))]
    values: &'static str,
    #[cfg_attr(not(test), expect(dead_code, reason = "a test compares the reference"))]
    default: Option<&'static str>,
    #[cfg_attr(not(test), expect(dead_code, reason = "a test compares the reference"))]
    meaning: &'static str,
    /// Takes a value, or says what it has to be.
    set: fn(&mut T, &DeValue<'_>) -> Result<(), String>,
}

const KEYS: &[Key<Settings>] = &[
    Key {
        name: "files.autosave",
        values: "`true` or `false`",
        default: Some("false"),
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
        default: Some("30"),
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
        default: Some("\"auto\""),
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
        default: Some("64"),
        meaning: "The most memory for the undo history of one document. The oldest changes go first.",
        set: |settings, value| {
            settings.undo_budget = megabytes(value, 4_096)?;
            Ok(())
        },
    },
    Key {
        name: "ui.theme",
        values: "`\"pleat-dark\"`, `\"pleat-light\"` or the name of a theme file or of a plugin's theme",
        default: Some("\"pleat-dark\""),
        meaning: "The colors of the windows.",
        set: |settings, value| {
            let name = value.as_str().filter(|name| is_identifier(name));
            let expected =
                "the name of a theme: small letters and digits, with `.`, `_` or `-` between them";
            name.ok_or(expected)?.clone_into(&mut settings.theme);
            Ok(())
        },
    },
    Key {
        name: "recovery.cap",
        values: "whole number of MB, 1 to 65536",
        default: Some("256"),
        meaning: "The most disk space for the checkpoints of unsaved edits.",
        set: |settings, value| {
            let megabytes = whole(value, "MB", 65_536)?;
            settings.recovery_cap = u64::from(megabytes) * u64::from(MB);
            Ok(())
        },
    },
    Key {
        name: "logs.days",
        values: "whole number of days, 1 to 365",
        default: Some("7"),
        meaning: "How long Pleat keeps its logs and crash reports.",
        set: |settings, value| {
            let days = whole(value, "days", 365)?;
            settings.log_age = Duration::from_hours(u64::from(days) * 24);
            Ok(())
        },
    },
    Key {
        name: "logs.size",
        values: "whole number of MB, 1 to 1000",
        default: Some("25"),
        meaning: "The most disk space for the logs and the crash reports. The oldest go first.",
        set: |settings, value| {
            let megabytes = whole(value, "MB", 1_000)?;
            settings.log_size = u64::from(megabytes) * u64::from(MB);
            Ok(())
        },
    },
    Key {
        name: "trust.policy",
        values: "`\"digest\"` or `\"signed\"`",
        default: Some("\"digest\""),
        meaning: "What makes a plugin trusted: the SHA-256 in its table, or a signature of a publisher.",
        set: |settings, value| {
            settings.signed = match value {
                DeValue::String(text) if text == "digest" => false,
                DeValue::String(text) if text == "signed" => true,
                _ => return Err("`\"digest\"` or `\"signed\"`".to_owned()),
            };
            Ok(())
        },
    },
    Key {
        name: "trust.publishers",
        values: "list of public keys of minisign",
        default: Some("[]"),
        meaning: "The publishers whose signature counts with the policy `\"signed\"`.",
        set: |settings, value| {
            let keys = strings(value).into_iter().flatten();
            let keys: Option<Vec<_>> = keys.map(|key| key?.parse().ok()).collect();
            let keys = keys.filter(|_| value.is_array());
            settings.publishers = keys.ok_or("a list of public keys of minisign")?;
            Ok(())
        },
    },
];

/// The keys of the table `[plugins."<id>"]`.
const PLUGIN_KEYS: &[Key<pleat_plugins::Settings>] = &[
    Key {
        name: "mode",
        values: "`\"disabled\"`, `\"eager\"` or `\"lazy\"`",
        default: Some("\"lazy\""),
        meaning: "When it starts: never, with each window, or when something needs it.",
        set: |plugin, value| {
            plugin.mode = match value {
                DeValue::String(text) if text == "disabled" => Mode::Disabled,
                DeValue::String(text) if text == "eager" => Mode::Eager,
                DeValue::String(text) if text == "lazy" => Mode::Lazy,
                _ => return Err("`\"disabled\"`, `\"eager\"` or `\"lazy\"`".to_owned()),
            };
            Ok(())
        },
    },
    Key {
        name: "digest",
        values: "SHA-256, 64 hexadecimal digits",
        default: None,
        meaning: "The file that you installed. A file with another SHA-256 does not run. It proves that the file did not change, not who made it.",
        set: |plugin, value| {
            let digest = value.as_str().and_then(|text| text.parse().ok());
            plugin.digest = Some(digest.ok_or("a SHA-256 of 64 hexadecimal digits")?);
            Ok(())
        },
    },
    Key {
        name: "native_trusted",
        values: "`true` or `false`",
        default: Some("false"),
        meaning: "Let a native plugin with this `digest` run. Its code can do all that Pleat can. A WASM plugin does not need it.",
        set: |plugin, value| {
            plugin.native_trusted = value.as_bool().ok_or("`true` or `false`")?;
            Ok(())
        },
    },
    Key {
        name: "grants",
        values: "list of capabilities",
        default: Some("[]"),
        meaning: "What it may do, of the capabilities that it asks for.",
        set: |plugin, value| {
            let expected = "a list of capabilities";
            let names: Option<Vec<_>> =
                strings(value).and_then(|names| names.into_iter().collect());
            let names = names.ok_or(expected)?;
            for name in &names {
                Grants::new([*name]).map_err(|_| format!("{expected}: there is no {name:?}"))?;
            }
            plugin.grants = Grants::new(names).map_err(|_| expected)?;
            Ok(())
        },
    },
    Key {
        name: "limits.memory",
        values: "whole number of MB, 1 to 4096",
        default: Some("64"),
        meaning: "The memory of a WASM plugin.",
        set: |plugin, value| {
            plugin.limits.memory = megabytes(value, 4_096)?;
            Ok(())
        },
    },
    Key {
        name: "limits.table_elements",
        values: "whole number of elements, 1 to 1000000",
        default: Some("4096"),
        meaning: "The elements of all tables of a WASM plugin.",
        set: |plugin, value| {
            let elements = whole(value, "elements", 1_000_000)?;
            plugin.limits.table_elements = usize::try_from(elements).unwrap_or(usize::MAX);
            Ok(())
        },
    },
    Key {
        name: "limits.fuel",
        values: "whole number of units, 1 to 1000000000",
        default: Some("10000000"),
        meaning: "The work of one call of a WASM plugin: about one unit for each instruction.",
        set: |plugin, value| {
            plugin.limits.fuel = whole(value, "units", 1_000_000_000)?.into();
            Ok(())
        },
    },
    Key {
        name: "limits.background_fuel",
        values: "whole number of units, 1 to 4000000000",
        default: Some("1000000000"),
        meaning: "The same for one background job.",
        set: |plugin, value| {
            plugin.limits.background_fuel = whole(value, "units", 4_000_000_000)?.into();
            Ok(())
        },
    },
    Key {
        name: "limits.message",
        values: "whole number of MB, 1 to 64",
        default: Some("1"),
        meaning: "One message between Pleat and the plugin.",
        set: |plugin, value| {
            plugin.limits.message = megabytes(value, 64)?;
            Ok(())
        },
    },
];

/// The items of a list, each `None` if it is no string.
fn strings<'a>(value: &'a DeValue<'_>) -> Option<Vec<Option<&'a str>>> {
    let items = value.as_array()?.iter();
    Some(items.map(|item| item.get_ref().as_str()).collect())
}

/// The bytes of a whole number of MB from 1 to `last`.
fn megabytes(value: &DeValue<'_>, last: u32) -> Result<usize, String> {
    let bytes = u64::from(whole(value, "MB", last)?) * u64::from(MB);
    // Past the end only where nothing can be that long.
    Ok(usize::try_from(bytes).unwrap_or(usize::MAX))
}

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
    let table = parse(bytes).map_err(|problem| vec![problem])?;
    let mut settings = Settings::default();
    let mut reader = Reader {
        bytes,
        warnings: Vec::new(),
        errors: Vec::new(),
    };
    reader.settings(table.get_ref(), &mut settings);
    let Reader {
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

/// The TOML in `bytes`, or the first thing that makes it none.
fn parse(bytes: &[u8]) -> Result<Spanned<DeTable<'_>>, Problem> {
    let text = std::str::from_utf8(bytes).map_err(|error| Problem {
        line: line(bytes, error.valid_up_to()),
        reason: "not UTF-8".to_owned(),
    })?;
    DeTable::parse(text).map_err(|error| Problem {
        line: line(bytes, error.span().unwrap_or_default().start),
        reason: error.message().replace('\n', " "),
    })
}

/// The line of the byte at `offset`, counted from 1.
fn line(bytes: &[u8], offset: usize) -> usize {
    let before = bytes.iter().take(offset);
    1 + before.filter(|byte| **byte == b'\n').count()
}

struct Reader<'a> {
    bytes: &'a [u8],
    warnings: Vec<Problem>,
    errors: Vec<Problem>,
}

impl Reader<'_> {
    /// Reads the whole text.
    fn settings(&mut self, table: &DeTable<'_>, settings: &mut Settings) {
        for (key, value) in table {
            if key.get_ref() == "keys" {
                if let Some(keys) = self.inner("keys", value) {
                    self.shortcuts(keys, &mut settings.keys);
                }
                continue;
            }
            if key.get_ref() != "plugins" {
                self.entry("", "", (key, value), KEYS, settings);
                continue;
            }
            let Some(plugins) = self.inner("plugins", value) else {
                continue;
            };
            for (id, value) in plugins {
                let name = format!("plugins.{}", quoted(id.get_ref()));
                let Some(table) = self.inner(&name, value) else {
                    continue;
                };
                let id = id.get_ref().to_string();
                let plugin = settings.plugins.entry(id).or_default();
                for entry in table {
                    self.entry(&format!("{name}."), "", entry, PLUGIN_KEYS, plugin);
                }
            }
        }
    }

    /// Reads the table `[keys]`.
    fn shortcuts(&mut self, table: &DeTable<'_>, keys: &mut BTreeMap<Shortcut, Option<String>>) {
        let mut seen = BTreeSet::new();
        for (key, value) in table {
            let name = format!("keys.{}", quoted(key.get_ref()));
            let shortcut = match key.get_ref().parse::<Shortcut>() {
                Ok(shortcut) => shortcut,
                Err(expected) => {
                    let problem = self.problem(key, not(&name, &expected.to_string()));
                    self.errors.push(problem);
                    continue;
                }
            };
            let DeValue::String(command) = value.get_ref() else {
                let expected = "the identifier of a command, or `\"\"` for none";
                let problem = self.problem(value, not(&name, expected));
                self.errors.push(problem);
                continue;
            };
            // TOML compares the texts, and `CTRL+S` is `ctrl+s`.
            if !seen.insert(shortcut.clone()) {
                let problem = self.problem(key, format!("`{name}` is there twice"));
                self.errors.push(problem);
                continue;
            }
            let command = (!command.is_empty()).then(|| command.to_string());
            keys.insert(shortcut, command);
        }
    }

    /// Reads one entry of a table into `target`. The name of its key is
    /// `inside` and the key; `prefix` is what comes before a name of `keys`.
    fn entry<T>(
        &mut self,
        prefix: &str,
        inside: &str,
        (key, value): (&Spanned<DeString<'_>>, &Spanned<DeValue<'_>>),
        keys: &[Key<T>],
        target: &mut T,
    ) {
        let name = format!("{inside}{}", quoted(key.get_ref()));
        let shown = format!("{prefix}{name}");
        let inside = format!("{name}.");
        if let Some(known) = keys.iter().find(|known| known.name == name) {
            if let Err(expected) = (known.set)(target, value.get_ref()) {
                let problem = self.problem(value, not(&shown, &expected));
                self.errors.push(problem);
            }
        } else if !keys.iter().any(|known| known.name.starts_with(&inside)) {
            let problem = self.problem(key, unknown(&shown));
            self.warnings.push(problem);
        } else if let Some(table) = self.inner(&shown, value) {
            for entry in table {
                self.entry(prefix, &inside, entry, keys, target);
            }
        }
    }

    /// The table that `value`, of the key `name`, has to be.
    fn inner<'t, 'i>(
        &mut self,
        name: &str,
        value: &'t Spanned<DeValue<'i>>,
    ) -> Option<&'t DeTable<'i>> {
        if let DeValue::Table(table) = value.get_ref() {
            return Some(table);
        }
        let problem = self.problem(value, not(name, "a table"));
        self.errors.push(problem);
        None
    }

    fn problem<T>(&self, place: &Spanned<T>, reason: String) -> Problem {
        Problem {
            line: line(self.bytes, place.span().start),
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
        let wrong = || format!("`{flag}` is not `<key>=<value>`");
        // One line of the file; the value may lack its quotes.
        let (name, value) = flag.split_once('=').ok_or_else(wrong)?;
        let quoted = format!("{name}={:?}", value.trim());
        let table = DeTable::parse(flag).or_else(|_| DeTable::parse(&quoted));
        let table = table.map_err(|_| wrong())?;
        let mut settings = self.clone();
        let mut reader = Reader {
            bytes: b"",
            warnings: Vec::new(),
            errors: Vec::new(),
        };
        reader.settings(table.get_ref(), &mut settings);
        if let Some(error) = reader.errors.pop() {
            return Err(error.reason);
        }
        if flag.contains('\n') {
            return Err(wrong());
        }
        *self = settings;
        Ok(reader.warnings.pop().map(|warning| warning.reason))
    }

    /// What holds in a process with these settings once the user wants the
    /// `new` ones, and the keys that wait for a restart (R-027).
    #[must_use]
    pub fn reloaded(&self, new: &Self) -> (Self, Vec<String>) {
        let mut waiting: Vec<String> = [
            ("recovery.cap", self.recovery_cap != new.recovery_cap),
            ("trust.policy", self.signed != new.signed),
            ("trust.publishers", self.publishers != new.publishers),
        ]
        .into_iter()
        .filter(|(_, waits)| *waits)
        .map(|(key, _)| key.to_owned())
        .collect();
        let mut plugins = self.plugins.clone();
        for (id, plugin) in &mut plugins {
            let new = new.plugins.get(id);
            plugin.grants = new.map_or_default(|new| new.grants.clone());
            if new.is_none_or(|new| new.mode == Mode::Disabled) {
                // It stops, and this process does not start it again.
                plugin.mode = Mode::Disabled;
            }
        }
        for (id, new) in &new.plugins {
            let plugin = plugins.entry(id.clone()).or_insert_with(|| {
                // A new one.
                let mode = Mode::Disabled;
                pleat_plugins::Settings {
                    mode,
                    ..new.clone()
                }
            });
            if new.mode != Mode::Disabled && plugin != new {
                waiting.push(format!("plugins.{}", quoted(id)));
            }
        }
        let now = Self {
            recovery_cap: self.recovery_cap,
            signed: self.signed,
            publishers: self.publishers.clone(),
            plugins,
            ..new.clone()
        };
        (now, waiting)
    }

    /// What makes the file of a plugin trusted.
    #[must_use]
    pub fn policy(&self) -> Policy {
        if self.signed {
            Policy::Signed(self.publishers.clone())
        } else {
            Policy::Digest
        }
    }
}

#[cfg(test)]
mod tests;
