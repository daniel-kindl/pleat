//! The settings of this process (plan increments 12a and 12c, spec R-026 and
//! R-027): the defaults, `pleat.toml` over them, and the flags of the launch
//! over both; and the settings of each plugin's own from `config/plugins`. A
//! saved file applies while Pleat runs.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Global};
use pleat_config::{Reading, Settings, read, read_values};
use pleat_plugins::{Values, is_identifier};

use crate::log::{self, Field};
use crate::strings;

/// Names another file than the one of the installation: see
/// [`crate::data::installed`].
const FILE_ENV: &str = "PLEAT_CONFIG_FILE";
const NAME: &str = "pleat.toml";
/// The folder with the files of the plugins, next to that file.
const PLUGINS: &str = "config/plugins";

/// The same in all windows, which observe it.
#[derive(Debug, Default)]
pub struct Config {
    /// None if the installation folder is unknown.
    file: Option<PathBuf>,
    /// The flags of the launch.
    flags: Vec<String>,
    /// What the file held when it was last read.
    held: Held,
    settings: Settings,
    /// The keys whose new values wait for a restart.
    waiting: Vec<String>,
    notice: Option<String>,
    /// Those of the plugins that had a table at the start: another one does
    /// not run before the next start.
    plugins: Vec<PluginConfig>,
}

/// The file with the settings of a plugin's own.
#[derive(Clone, Debug, Default)]
struct PluginConfig {
    id: String,
    path: PathBuf,
    /// What it held when it was last read.
    held: Held,
    values: Arc<Values>,
    notice: Option<String>,
}

impl Global for Config {}

/// What a file held: the same again is no news.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Held {
    #[default]
    Missing,
    /// Why it cannot be read.
    Unreadable(String),
    Bytes(Vec<u8>),
}

impl From<io::Result<Vec<u8>>> for Held {
    fn from(bytes: io::Result<Vec<u8>>) -> Self {
        match bytes {
            Ok(bytes) => Self::Bytes(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::Missing,
            Err(error) => Self::Unreadable(error.to_string()),
        }
    }
}

/// What a file with the flags over it says.
struct Read {
    held: Held,
    /// The defaults and the flags if the file is broken.
    settings: Settings,
    broken: bool,
    /// What is wrong with the file, and then with the flags.
    file: Vec<String>,
    flags: Vec<String>,
}

fn read_with_flags(bytes: io::Result<Vec<u8>>, flags: &[String]) -> Read {
    let mut settings = Settings::default();
    let mut broken = false;
    let mut file = Vec::new();
    match bytes.as_deref().map(read) {
        Ok(Ok(Reading {
            settings: read,
            warnings,
        })) => {
            settings = read;
            file = warnings.iter().map(ToString::to_string).collect();
        }
        Ok(Err(errors)) => {
            broken = true;
            file = errors.iter().map(ToString::to_string).collect();
        }
        Err(error) => {
            broken = true;
            file.push(strings::cannot_read_it(&error));
        }
    }
    let warnings = flags.iter().filter_map(|flag| {
        // `main` refuses a wrong value before.
        let (Ok(Some(warning)) | Err(warning)) = settings.set(flag) else {
            return None;
        };
        Some(strings::wrong_setting(&warning))
    });
    let flags = warnings.collect();
    Read {
        held: bytes.into(),
        settings,
        broken,
        file,
        flags,
    }
}

/// The settings that the file of a plugin holds.
struct PluginRead {
    held: Held,
    values: Result<Values, Vec<String>>,
}

fn read_plugin(bytes: io::Result<Vec<u8>>) -> PluginRead {
    let values = match &bytes {
        Ok(bytes) => read_values(bytes)
            .map_err(|problems| problems.iter().map(ToString::to_string).collect()),
        Err(error) => Err(vec![strings::cannot_read_it(&error)]),
    };
    PluginRead {
        held: bytes.into(),
        values,
    }
}

impl PluginConfig {
    /// The files of `ids` in `folder`, without what they hold.
    fn of(ids: impl Iterator<Item = String>, folder: &Path) -> Vec<Self> {
        // Another text names no plugin, and could name a file elsewhere.
        let ids = ids.filter(|id| is_identifier(id));
        let files = ids.map(|id| Self {
            path: folder.join(format!("{id}.toml")),
            id,
            ..Self::default()
        });
        files.collect()
    }

    /// Follows what the file holds, and says whether it is news. `consequence`
    /// is the one of a broken or missing file.
    fn follow(&mut self, read: PluginRead, consequence: &str) -> bool {
        if read.held == self.held {
            return false;
        }
        self.held = read.held;
        self.notice = match read.values {
            Ok(values) => {
                self.values = Arc::new(values);
                None
            }
            Err(problems) => {
                for problem in &problems {
                    eprintln!("pleat: {}, {problem}", self.path.display());
                }
                log_problems(&self.path, problems.len());
                problems.first().map(|first| {
                    let more = more(problems.len());
                    let id = &self.id;
                    strings::warning(&format!(
                        "{PLUGINS}/{id}.toml, {first}{more}; {consequence}"
                    ))
                })
            }
        };
        true
    }
}

impl Config {
    /// Reads the file, and puts `flags` over it. What is wrong is written to
    /// standard error; the windows show the start of it.
    pub fn at_start(flags: Vec<String>) -> Self {
        match crate::data::installed(FILE_ENV, Path::new(NAME)) {
            Ok(path) => {
                let bytes = read_file(&path);
                let folder = path.with_file_name(PLUGINS);
                let mut config = Self::of(Some(path), bytes, flags);
                let ids = config.settings.plugins.keys().cloned();
                config.plugins = PluginConfig::of(ids, &folder);
                for plugin in &mut config.plugins {
                    let read = read_plugin(read_file(&plugin.path));
                    plugin.follow(read, strings::NO_SETTING_HOLDS);
                }
                config
            }
            Err(error) => Self::of(None, Err(error), flags),
        }
    }

    /// The configuration of a file with the content `bytes`.
    fn of(file: Option<PathBuf>, bytes: io::Result<Vec<u8>>, flags: Vec<String>) -> Self {
        // A missing file is no problem at the start.
        let missing = matches!(&bytes, Err(error) if error.kind() == io::ErrorKind::NotFound);
        let shown = if missing { Ok(Vec::new()) } else { bytes };
        let read = read_with_flags(shown, &flags);
        let mut config = Self {
            file,
            held: if missing {
                Held::Missing
            } else {
                read.held.clone()
            },
            flags,
            settings: read.settings.clone(),
            ..Self::default()
        };
        config.say(&read, strings::NO_SETTING_HOLDS);
        config
    }

    /// Whether the file held something else when it was last read.
    fn is_news(&self, read: &Read) -> bool {
        read.held != self.held
    }

    /// Follows what the file holds now.
    fn reload(&mut self, mut read: Read) {
        self.held = std::mem::take(&mut read.held);
        if !read.broken {
            (self.settings, self.waiting) = self.settings.reloaded(&read.settings);
        }
        self.say(&read, strings::SETTINGS_BEFORE_HOLD);
    }

    /// Keeps for the windows what is wrong, and writes all of it to standard
    /// error. `consequence` is the one of a broken file.
    fn say(&mut self, read: &Read, consequence: &str) {
        let path = self.file.as_deref().unwrap_or(Path::new(NAME));
        let name = path.file_name().unwrap_or(path.as_os_str()).display();
        let mut notices = Vec::new();
        if let Some(first) = read.file.first() {
            let more = more(read.file.len());
            let consequence = if read.broken {
                format!("; {consequence}")
            } else {
                String::new()
            };
            let problem = format!("{name}, {first}{more}{consequence}");
            notices.push(strings::warning(&problem));
        }
        notices.extend(read.flags.iter().map(|flag| strings::warning(flag)));
        if !self.waiting.is_empty() {
            let waiting = self.waiting.join(", ");
            notices.push(strings::restart_to_apply(&waiting));
        }
        for problem in &read.file {
            eprintln!("pleat: {}, {problem}", path.display());
        }
        if !read.file.is_empty() {
            log_problems(path, read.file.len());
        }
        for problem in &read.flags {
            eprintln!("pleat: {problem}");
        }
        self.notice = (!notices.is_empty()).then(|| notices.join("  ·  "));
    }

    /// The folder of the file, if it is known.
    pub fn folder(cx: &App) -> Option<PathBuf> {
        let file = cx.try_global::<Self>()?.file.as_deref()?;
        Some(file.parent().unwrap_or(Path::new("")).to_owned())
    }

    /// The settings that this holds, before the windows have it.
    pub const fn current(&self) -> &Settings {
        &self.settings
    }

    /// The settings that hold now.
    pub fn settings(cx: &App) -> Settings {
        cx.try_global::<Self>()
            .map_or_default(|config| config.settings.clone())
    }

    /// What every window shows about the configuration.
    pub fn notice(cx: &App) -> Option<String> {
        let config = cx.try_global::<Self>()?;
        let plugins = config.plugins.iter().map(|plugin| &plugin.notice);
        let notices = [&config.notice].into_iter().chain(plugins).flatten();
        let notices: Vec<_> = notices.map(String::as_str).collect();
        (!notices.is_empty()).then(|| notices.join("  ·  "))
    }

    /// The settings of its own that the plugin `id` has now.
    pub fn plugin_values(id: &str, cx: &App) -> Arc<Values> {
        let config = cx.try_global::<Self>();
        let plugin = config.and_then(|config| config.plugins.iter().find(|plugin| plugin.id == id));
        plugin.map_or_else(Arc::default, |plugin| Arc::clone(&plugin.values))
    }
}

/// The most bytes of a file with settings or of a theme. Pleat keeps them, to
/// see whether the file changed.
const MOST_BYTES: u64 = 1024 * 1024;

/// Not of a pipe, which could block.
pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    pleat_files::external::read_at_most(path, MOST_BYTES).map(|(bytes, _)| bytes)
}

/// Makes `config` the one of the windows, and follows its files as long as
/// the app runs.
pub fn follow(config: Config, cx: &mut App) {
    let file = config.file.clone();
    let flags = config.flags.clone();
    let paths = config.plugins.iter().map(|plugin| plugin.path.clone());
    let paths: Vec<_> = paths.collect();
    cx.set_global(config);
    let Some(file) = file else {
        return;
    };
    let root = file.parent().unwrap_or(Path::new("")).to_owned();
    let watched = vec![file.clone()];
    let look = move || read_with_flags(read_file(&file), &flags);
    let tell = |read, cx: &mut App| {
        if cx.global::<Config>().is_news(&read) {
            // This tells the windows.
            cx.global_mut::<Config>().reload(read);
            log::keep(cx.global::<Config>().current());
        }
    };
    crate::follow::follow(watched, root.clone(), look, tell, cx).detach();
    if !paths.is_empty() {
        let watched = paths.clone();
        let look = move || {
            paths
                .iter()
                .map(|path| read_plugin(read_file(path)))
                .collect::<Vec<_>>()
        };
        crate::follow::follow(watched, root, look, follow_plugins, cx).detach();
    }
}

/// Follows what the files of the plugins hold, in the order of
/// [`Config::plugins`].
fn follow_plugins(reads: Vec<PluginRead>, cx: &mut App) {
    let mut plugins = cx.global::<Config>().plugins.clone();
    let mut news = false;
    for (plugin, read) in plugins.iter_mut().zip(reads) {
        news |= plugin.follow(read, strings::SETTINGS_BEFORE_HOLD);
    }
    if news {
        // This tells the windows.
        cx.global_mut::<Config>().plugins = plugins;
    }
}

/// Only how many: a problem can quote a setting, which may be a password that
/// a plugin needs.
pub fn log_problems(file: &Path, count: usize) {
    let count = i64::try_from(count).unwrap_or(i64::MAX);
    let fields = [
        ("file", Field::Path(file)),
        ("problems", Field::Number(count)),
    ];
    log::warning("a file with settings has problems", &fields);
}

/// Counts the problems after the first one of `count`.
pub fn more(count: usize) -> String {
    if count > 1 {
        strings::more(&(count - 1))
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;

    use pleat_config::{Reload, Settings};
    use pleat_plugins::Values;

    use super::{Config, PluginConfig, read_plugin, read_with_flags};

    fn config(bytes: io::Result<Vec<u8>>, flags: &[&str]) -> Config {
        let flags = flags.iter().map(|&flag| flag.to_owned()).collect();
        Config::of(Some("/pleat/pleat.toml".into()), bytes, flags)
    }

    fn text(text: &str) -> Vec<u8> {
        text.as_bytes().to_vec()
    }

    #[test]
    fn the_defaults_are_those_of_the_parts() {
        let settings = Settings::default();
        assert_eq!(settings.undo_budget, pleat_kernel::DEFAULT_UNDO_BUDGET);
        assert_eq!(settings.recovery_cap, pleat_files::recovery::DEFAULT_CAP);
        let delay = pleat_files::autosave::DEFAULT_DELAY;
        assert_eq!(settings.autosave_delay, delay);
    }

    #[test]
    fn a_missing_file_is_no_problem_and_an_unreadable_one_is() {
        let flags = ["files.autosave=true"];
        let missing = config(Err(io::ErrorKind::NotFound.into()), &flags);
        assert!(missing.settings.autosave && missing.notice.is_none());
        let denied = config(Err(io::Error::other("denied")), &flags);
        assert!(denied.settings.autosave);
        let notice = "Warning: pleat.toml, cannot read it: denied; no setting of the file holds";
        assert_eq!(denied.notice.as_deref(), Some(notice));
    }

    #[test]
    fn a_broken_file_gives_the_defaults_and_the_flags_hold() {
        let broken = "[files]\nautosave = true\nautosave_delay = 0\nreload = 1\n";
        let config = config(Ok(text(broken)), &["editor.undo_budget=1"]);
        let expected = Settings {
            undo_budget: 1_000_000,
            ..Settings::default()
        };
        assert_eq!(config.settings, expected);
        let notice = config.notice.unwrap_or_default();
        assert_eq!(
            notice,
            "Warning: pleat.toml, line 3: `files.autosave_delay` is not a whole number of \
             seconds from 1 to 3600 (and 1 more); no setting of the file holds"
        );
    }

    #[test]
    fn unknown_keys_are_named_and_the_others_hold() {
        let config = config(Ok(text("a = 1\n[files]\nautosave = true\n")), &["b.c=1"]);
        assert!(config.settings.autosave);
        assert_eq!(
            config.notice.as_deref(),
            Some(
                "Warning: pleat.toml, line 1: unknown key `a`  ·  \
                 Warning: --set: unknown key `b`"
            )
        );
    }

    #[test]
    fn a_plugin_keeps_its_settings_when_its_file_breaks_or_goes() {
        let gone = || Err(io::ErrorKind::NotFound.into());
        let read = |text: &str| read_plugin(Ok(text.as_bytes().to_vec()));
        let ids = ["../pleat", "example.upper", "a/b", ""].map(str::to_owned);
        let mut plugins = PluginConfig::of(ids.into_iter(), Path::new("/pleat/config/plugins"));
        assert_eq!(plugins.len(), 1);
        let mut plugin = plugins.remove(0);
        let path = Path::new("/pleat/config/plugins/example.upper.toml");
        assert_eq!(plugin.path, path);
        // Without a file there is nothing to say, but one that cannot be read
        // is a problem from the start on.
        assert!(!plugin.follow(read_plugin(gone()), "x") && plugin.notice.is_none());
        let denied = || read_plugin(Err(io::Error::other("denied")));
        assert!(plugin.follow(denied(), "x"));
        let notice =
            "Warning: config/plugins/example.upper.toml, cannot read it: denied; x".to_owned();
        assert_eq!(plugin.notice, Some(notice));
        assert!(!plugin.follow(denied(), "x"));
        assert!(plugin.follow(read("a = 1"), "x") && plugin.notice.is_none());
        let values = Values::from([("a".to_owned(), "1".to_owned())]);
        assert_eq!(*plugin.values, values);
        assert!(!plugin.follow(read("a = 1"), "x"));
        for (broken, reason) in [
            (
                read("\na = inf\nb = nan"),
                "line 2: `a` is not a finite number (and 1 more)",
            ),
            (denied(), "cannot read it: denied"),
            (read_plugin(gone()), "cannot read it: entity not found"),
        ] {
            assert!(plugin.follow(broken, "the settings before it hold"));
            assert_eq!(*plugin.values, values);
            let notice = format!(
                "Warning: config/plugins/example.upper.toml, {reason}; the settings before it hold"
            );
            assert_eq!(plugin.notice, Some(notice));
        }
        assert!(plugin.follow(read(""), "x") && plugin.notice.is_none());
        assert!(plugin.values.is_empty());
    }

    #[test]
    fn a_saved_file_applies_under_the_flags_and_a_broken_one_does_not() {
        let mut config = config(
            Err(io::ErrorKind::NotFound.into()),
            &["files.reload=prompt"],
        );
        let reload = |config: &mut Config, bytes| {
            let read = read_with_flags(bytes, &config.flags);
            let news = config.is_news(&read);
            if news {
                config.reload(read);
            }
            news
        };
        // Still missing: nothing is new.
        assert!(!reload(&mut config, Err(io::ErrorKind::NotFound.into())));
        assert!(reload(&mut config, Err(io::Error::other("denied"))));
        assert!(config.notice.is_some());
        let good = "files = { autosave = true, reload = 'auto' }\nrecovery.cap = 1";
        assert!(reload(&mut config, Ok(text(good))));
        assert!(!reload(&mut config, Ok(text(good))));
        assert!(config.settings.autosave);
        assert_eq!(config.settings.reload, Reload::Prompt);
        let waiting = "Restart Pleat to apply: recovery.cap";
        assert_eq!(config.notice.as_deref(), Some(waiting));
        for (bytes, reason) in [
            (
                Ok(text("files.autosave = 1")),
                "line 1: `files.autosave` is not `true` or `false`",
            ),
            (
                Ok(text("files.autosave =")),
                "line 1: string values must be quoted, expected literal string",
            ),
            (Err(io::Error::other("gone")), "cannot read it: gone"),
        ] {
            let before = config.settings.clone();
            assert!(reload(&mut config, bytes));
            assert_eq!(config.settings, before);
            let notice = config.notice.clone().unwrap_or_default();
            let expected =
                format!("Warning: pleat.toml, {reason}; the settings before it hold  ·  {waiting}");
            assert_eq!(notice, expected);
        }
        assert!(reload(&mut config, Ok(text(""))));
        assert!(!config.settings.autosave && config.notice.is_none());
    }
}
