//! The private storage of the plugins (R-014; `docs/abi/v1.md`, section
//! 11.11): values that a plugin keeps for itself, one storage for all windows.
//!
//! Nothing here reads or writes a file. The one who makes the [`Storages`]
//! gives them what a plugin kept before, and writes what
//! [`take_changed`](Storages::take_changed) returns.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pleat_plugin_api::{MAX_STORAGE, MAX_STORAGE_KEY, Refusal, Status};
use pleat_strings::plugins as strings;

use crate::json::{self, Entry, Value};
use crate::manifest::bad;

/// The most levels of one value: a request wraps it in two objects, and the
/// host can add more around it later.
const MAX_STORED_DEPTH: usize = 60;

/// The bytes of a message that the answer needs beside the values.
const REST_OF_MESSAGE: usize = 4_096;

/// What the storage of a plugin was before Pleat started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored {
    /// There was none, or these values.
    Values(StoredValues),
    /// Nobody can read it. No request of the plugin changes it then.
    Unreadable,
}

/// The values of one plugin: each key with its JSON without spaces.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredValues(BTreeMap<String, Arc<str>>);

/// What a transaction changes: a key without a value goes.
#[derive(Clone, Debug, Default)]
pub struct Staged(BTreeMap<String, Option<Arc<str>>>);

/// The storages of all plugins. Each clone is the same ones.
#[derive(Clone)]
pub struct Storages(Arc<Shared>);

struct Shared {
    read: Box<Read>,
    /// Those that a plugin asked for, by its identifier.
    known: Mutex<BTreeMap<String, Known>>,
}

type Read = dyn Fn(&str) -> Stored + Send + Sync;

enum Known {
    Values {
        values: Arc<StoredValues>,
        is_changed: bool,
    },
    Unreadable,
}

/// The storages with what a transaction staged, before anyone sees it.
pub struct Merged<'a> {
    known: MutexGuard<'a, BTreeMap<String, Known>>,
    after: Vec<(String, StoredValues)>,
}

impl fmt::Debug for Storages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Storages").finish_non_exhaustive()
    }
}

/// Storages that begin empty.
impl Default for Storages {
    fn default() -> Self {
        Self::new(|_| Stored::Values(StoredValues::default()))
    }
}

impl StoredValues {
    /// Reads what [`Display`](fmt::Display) wrote.
    ///
    /// # Errors
    ///
    /// The text is not a JSON object that a plugin could have stored.
    pub fn parse(json: &str) -> Result<Self, Refusal> {
        let mut values = BTreeMap::new();
        for entry in json::entries(json)? {
            check(&entry)?;
            values.insert(entry.key, compact(&entry.text).into());
        }
        let values = Self(values);
        values.check_size(usize::MAX)?;
        Ok(values)
    }

    /// The bytes of [`Display`](fmt::Display).
    pub(crate) fn size(&self) -> usize {
        let entries = self.0.iter();
        let entries = entries.map(|(key, value)| json::string(key).len() + value.len() + 2);
        // Each has a colon and a comma, but for the last one, and the braces.
        entries.sum::<usize>() + 2 - usize::from(!self.0.is_empty())
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &str)> {
        self.0.iter().map(|(key, value)| (key, &**value))
    }

    /// The values after `staged`.
    pub(crate) fn with(&self, staged: &Staged) -> Self {
        let mut values = self.0.clone();
        for (key, value) in &staged.0 {
            match value {
                Some(value) => {
                    values.insert(key.clone(), Arc::clone(value));
                }
                None => {
                    values.remove(key);
                }
            }
        }
        Self(values)
    }

    /// Checks that a plugin with messages of `message_limit` bytes may have
    /// all this.
    pub(crate) fn check_size(&self, message_limit: usize) -> Result<(), Refusal> {
        check_size(self.size(), message_limit)
    }
}

/// The JSON object with all keys and values, without spaces.
impl fmt::Display for StoredValues {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, (key, value)) in self.0.iter().enumerate() {
            let before = if index == 0 { '{' } else { ',' };
            write!(formatter, "{before}{}:{value}", json::string(key))?;
        }
        formatter.write_str(if self.0.is_empty() { "{}" } else { "}" })
    }
}

impl Staged {
    /// Adds the object `json`, in which null stands for no value.
    pub(crate) fn add(&mut self, json: &str) -> Result<(), Refusal> {
        for entry in json::entries(json)? {
            check(&entry)?;
            let value = (entry.text != "null").then(|| compact(&entry.text).into());
            self.0.insert(entry.key, value);
        }
        Ok(())
    }

    /// Checks that the transaction does not hold more than a storage can, also
    /// not in keys that go.
    pub(crate) fn check_size(&self, message_limit: usize) -> Result<(), Refusal> {
        let sizes = self
            .0
            .iter()
            .map(|(key, value)| key.len() + value.as_ref().map_or(0, |value| value.len()));
        check_size(sizes.sum(), message_limit)
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
}

impl Storages {
    /// Storages of which `read` gives what the plugin with an identifier kept
    /// before. It is asked once for each plugin, when that needs it.
    pub fn new(read: impl Fn(&str) -> Stored + Send + Sync + 'static) -> Self {
        let known = Mutex::default();
        let read = Box::new(read);
        Self(Arc::new(Shared { read, known }))
    }

    /// The plugins whose values changed since the last time, each with all of
    /// its values.
    #[must_use]
    pub fn take_changed(&self) -> Vec<(String, StoredValues)> {
        let mut known = self.known();
        let changed = known.iter_mut().filter_map(|(id, known)| match known {
            Known::Values { values, is_changed } if *is_changed => {
                *is_changed = false;
                Some((id.clone(), StoredValues::clone(values)))
            }
            _ => None,
        });
        changed.collect()
    }

    /// Whether [`take_changed`](Self::take_changed) has something.
    #[must_use]
    pub fn is_changed(&self) -> bool {
        let known = self.known();
        let mut known = known.values();
        known.any(|known| {
            matches!(
                known,
                Known::Values {
                    is_changed: true,
                    ..
                }
            )
        })
    }

    fn known(&self) -> MutexGuard<'_, BTreeMap<String, Known>> {
        self.0.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The values of the plugin `id` as they are now.
    pub(crate) fn values(&self, id: &str) -> Result<Arc<StoredValues>, Refusal> {
        let mut known = self.known();
        self.of(&mut known, id)
    }

    fn of(
        &self,
        known: &mut BTreeMap<String, Known>,
        id: &str,
    ) -> Result<Arc<StoredValues>, Refusal> {
        let read = || match (self.0.read)(id) {
            Stored::Values(values) => Known::Values {
                values: Arc::new(values),
                is_changed: false,
            },
            Stored::Unreadable => Known::Unreadable,
        };
        match known.entry(id.to_owned()).or_insert_with(read) {
            Known::Values { values, .. } => Ok(Arc::clone(values)),
            Known::Unreadable => Err(Refusal::new(
                Status::Internal,
                strings::reason::STORAGE_UNREADABLE.to_owned(),
            )),
        }
    }

    /// Puts what a transaction staged into the storages as they are now: for
    /// each plugin its identifier and its message limit. Nobody else sees or
    /// changes a storage until the answer is dropped, and nothing stays of it
    /// without [`Merged::keep`].
    pub(crate) fn merge<'a>(
        &self,
        staged: impl Iterator<Item = (&'a str, usize, &'a Staged)>,
    ) -> Result<Merged<'_>, Refusal> {
        let mut known = self.known();
        let mut after = Vec::new();
        for (id, message_limit, staged) in staged {
            let before = self.of(&mut known, id)?;
            let values = before.with(staged);
            if values != *before {
                values.check_size(message_limit)?;
                after.push((id.to_owned(), values));
            }
        }
        Ok(Merged { known, after })
    }
}

impl Merged<'_> {
    /// Keeps it.
    pub(crate) fn keep(mut self) {
        for (id, values) in std::mem::take(&mut self.after) {
            let values = Arc::new(values);
            let is_changed = true;
            self.known.insert(id, Known::Values { values, is_changed });
        }
    }
}

fn check_size(size: usize, message_limit: usize) -> Result<(), Refusal> {
    let most = MAX_STORAGE.min(message_limit.saturating_sub(REST_OF_MESSAGE));
    if size <= most {
        return Ok(());
    }
    Err(Refusal::new(
        Status::LimitExceeded,
        strings::reason::storage_full(&most),
    ))
}

fn check(entry: &Entry) -> Result<(), Refusal> {
    if entry.key.is_empty() {
        return Err(Refusal::new(
            Status::InvalidArgument,
            strings::reason::EMPTY_STORAGE_KEY.to_owned(),
        ));
    }
    if entry.key.len() > MAX_STORAGE_KEY {
        return Err(Refusal::new(
            Status::LimitExceeded,
            strings::reason::storage_key_too_long(&MAX_STORAGE_KEY),
        ));
    }
    if entry.depth > MAX_STORED_DEPTH {
        return Err(Refusal::new(
            Status::LimitExceeded,
            strings::reason::stored_too_deep(&MAX_STORED_DEPTH),
        ));
    }
    Ok(())
}

/// `json` without the spaces between its parts.
fn compact(json: &str) -> String {
    let mut compact = String::with_capacity(json.len());
    let mut characters = json.chars();
    let mut is_text = false;
    while let Some(character) = characters.next() {
        if is_text || !character.is_ascii_whitespace() {
            compact.push(character);
        }
        match character {
            '"' => is_text = !is_text,
            '\\' if is_text => compact.extend(characters.next()),
            _ => {}
        }
    }
    compact
}

/// The object that `values` of a request has to be, as it was written.
pub fn object(input: &str, values: &Value) -> Result<String, Refusal> {
    let raw = matches!(values, Value::Object(_)).then(|| json::raw(input, "values"));
    raw.flatten()
        .ok_or_else(|| bad(strings::reason::STORED_NO_OBJECT.to_owned()))
}
