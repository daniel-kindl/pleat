//! Plugins that failed too often are disabled until the user enables them
//! again (R-022). The hosts of all windows share one record, and the
//! application keeps it in a file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use toml::{Table, Value};

/// This many failures within [`WINDOW`] disable a plugin.
const FAILURES: usize = 3;
const WINDOW: Duration = Duration::from_mins(10);

/// The only key of the file.
const KEY: &str = "plugins";

/// Which plugins are disabled because they failed too often, and the latest
/// failures of the others. A clone is the same record.
#[derive(Clone)]
pub struct Quarantine(Arc<Mutex<Record>>);

struct Record {
    plugins: BTreeSet<String>,
    /// Up to [`FAILURES`] times for each plugin, the oldest first.
    failures: BTreeMap<String, Vec<Instant>>,
    unsaved: bool,
    now: Box<dyn Fn() -> Instant + Send>,
}

impl fmt::Debug for Quarantine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let record = self.lock();
        formatter
            .debug_struct("Quarantine")
            .field("plugins", &record.plugins)
            .field("failures", &record.failures)
            .field("unsaved", &record.unsaved)
            .finish_non_exhaustive()
    }
}

impl Default for Quarantine {
    /// No plugin is in quarantine.
    fn default() -> Self {
        Self::new(BTreeSet::new(), Box::new(Instant::now))
    }
}

impl Quarantine {
    pub(crate) fn new(plugins: BTreeSet<String>, now: Box<dyn Fn() -> Instant + Send>) -> Self {
        Self(Arc::new(Mutex::new(Record {
            plugins,
            failures: BTreeMap::new(),
            unsaved: false,
            now,
        })))
    }

    /// No code of a plugin runs under the lock.
    fn lock(&self) -> MutexGuard<'_, Record> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the text of the file.
    ///
    /// # Errors
    ///
    /// What is wrong with the text. Pleat would lose what it does not know
    /// when it writes the file again, so an unknown key is an error too.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut table: Table = text.parse().map_err(|error: toml::de::Error| {
            let before = error.span().and_then(|span| text.get(..span.start));
            let line = before.map_or(1, |before| before.matches('\n').count() + 1);
            format!("line {line}: {}", error.message())
        })?;
        let plugins = match table.remove(KEY) {
            None => Vec::new(),
            Some(Value::Array(plugins)) => plugins,
            Some(_) => return Err(format!("`{KEY}` is not a list")),
        };
        if let Some(key) = table.keys().next() {
            return Err(format!("unknown key `{key}`"));
        }
        let plugins = plugins.into_iter().map(|plugin| match plugin {
            Value::String(id) => Ok(id),
            other => Err(format!("{other} in `{KEY}` is not the name of a plugin")),
        });
        Ok(Self::new(
            plugins.collect::<Result<_, _>>()?,
            Box::new(Instant::now),
        ))
    }

    /// The text of the file, if it differs from the one that was read or
    /// [`saved`](Self::saved) last.
    #[must_use]
    pub fn unsaved(&self) -> Option<String> {
        let record = self.lock();
        record.unsaved.then(|| {
            let plugins = record.plugins.iter().cloned().map(Value::String).collect();
            let table = Table::from_iter([(KEY.to_owned(), Value::Array(plugins))]);
            format!("# Plugins that Pleat disabled because they failed repeatedly.\n{table}")
        })
    }

    /// Notes that the file has the text of [`unsaved`](Self::unsaved).
    pub fn saved(&self) {
        self.lock().unsaved = false;
    }

    /// Lets the plugin `id` run again, with no failures counted. A host that has
    /// stopped it does not start it: that takes a new one.
    pub fn enable(&self, id: &str) {
        let mut record = self.lock();
        record.failures.remove(id);
        if record.plugins.remove(id) {
            record.unsaved = true;
        }
    }

    /// Whether the plugin `id` is disabled.
    pub(crate) fn contains(&self, id: &str) -> bool {
        self.lock().plugins.contains(id)
    }

    /// Counts a failure of the plugin `id`. Returns whether that one
    /// disables it.
    pub(crate) fn failed(&self, id: &str) -> bool {
        let mut record = self.lock();
        if record.plugins.contains(id) {
            return false;
        }
        let now = (record.now)();
        let failures = record.failures.entry(id.to_owned()).or_default();
        failures.retain(|&earlier| now.duration_since(earlier) <= WINDOW);
        failures.push(now);
        if failures.len() < FAILURES {
            return false;
        }
        record.failures.remove(id);
        record.plugins.insert(id.to_owned());
        record.unsaved = true;
        true
    }
}
