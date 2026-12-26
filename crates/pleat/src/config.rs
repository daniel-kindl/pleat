//! The settings of this process (plan increments 12a and 12c, spec R-026 and
//! R-027): the defaults, `pleat.toml` over them, and the flags of the launch
//! over both. A saved file applies while Pleat runs.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{App, Global};
use pleat_config::{Reading, Settings, read};
use pleat_files::external::FileWatch;

/// Names another file than the one of the installation: see
/// [`crate::data::installed`].
const FILE_ENV: &str = "PLEAT_CONFIG_FILE";
const NAME: &str = "pleat.toml";

/// The file is read once nothing has happened to it for this long: a save is
/// often several writes, and half a file could disable a plugin.
const SETTLE: Duration = Duration::from_millis(100);
/// But not later than this many times [`SETTLE`] after the first change.
const LONGEST_SETTLE: usize = 5;

/// The same in all windows, which observe it.
#[derive(Debug, Default)]
pub struct Config {
    /// None if the installation folder is unknown.
    file: Option<PathBuf>,
    /// The flags of the launch.
    flags: Vec<String>,
    /// What the file held when it was last read; None without a file.
    bytes: Option<Vec<u8>>,
    settings: Settings,
    /// The keys whose new values wait for a restart.
    waiting: Vec<String>,
    notice: Option<String>,
}

impl Global for Config {}

/// What a file with the flags over it says.
struct Read {
    /// What the file holds; None if it cannot be read.
    bytes: Option<Vec<u8>>,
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
            file.push(format!("cannot read it: {error}"));
        }
    }
    let warnings = flags.iter().filter_map(|flag| {
        // `main` refuses a wrong value before.
        let (Ok(Some(warning)) | Err(warning)) = settings.set(flag) else {
            return None;
        };
        Some(format!("--set: {warning}"))
    });
    let flags = warnings.collect();
    Read {
        bytes: bytes.ok(),
        settings,
        broken,
        file,
        flags,
    }
}

impl Config {
    /// Reads the file, and puts `flags` over it. What is wrong is written to
    /// standard error; the windows show the start of it.
    pub fn at_start(flags: Vec<String>) -> Self {
        match crate::data::installed(FILE_ENV, Path::new(NAME)) {
            Ok(path) => {
                let bytes = read_file(&path);
                Self::of(Some(path), bytes, flags)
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
            bytes: read.bytes.clone().filter(|_| !missing),
            flags,
            settings: read.settings.clone(),
            ..Self::default()
        };
        config.say(&read, "; no setting of the file holds");
        config
    }

    /// Whether the file held something else when it was last read.
    fn is_news(&self, read: &Read) -> bool {
        read.bytes != self.bytes
    }

    /// Follows what the file holds now.
    fn reload(&mut self, mut read: Read) {
        self.bytes = read.bytes.take();
        if !read.broken {
            (self.settings, self.waiting) = self.settings.reloaded(&read.settings);
        }
        self.say(&read, "; the settings before it hold");
    }

    /// Keeps for the windows what is wrong, and writes all of it to standard
    /// error. `consequence` is the one of a broken file.
    fn say(&mut self, read: &Read, consequence: &str) {
        let path = self.file.as_deref().unwrap_or(Path::new(NAME));
        let name = path.file_name().unwrap_or(path.as_os_str()).display();
        let mut notices = Vec::new();
        if let Some(first) = read.file.first() {
            let more = more(read.file.len());
            let consequence = if read.broken { consequence } else { "" };
            notices.push(format!("Warning: {name}, {first}{more}{consequence}"));
        }
        notices.extend(read.flags.iter().map(|flag| format!("Warning: {flag}")));
        if !self.waiting.is_empty() {
            let waiting = self.waiting.join(", ");
            notices.push(format!("Restart Pleat to apply: {waiting}"));
        }
        for problem in &read.file {
            eprintln!("pleat: {}, {problem}", path.display());
        }
        for problem in &read.flags {
            eprintln!("pleat: {problem}");
        }
        self.notice = (!notices.is_empty()).then(|| notices.join("  ·  "));
    }

    /// The settings that hold now.
    pub fn settings(cx: &App) -> Settings {
        cx.try_global::<Self>()
            .map_or_default(|config| config.settings.clone())
    }

    /// What every window shows about the configuration.
    pub fn notice(cx: &App) -> Option<String> {
        cx.try_global::<Self>()?.notice.clone()
    }
}

/// Not of a pipe, which could block.
fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    pleat_files::external::read(path).map(|(bytes, _)| bytes)
}

/// Makes `config` the one of the windows, and follows its file as long as the
/// app runs.
pub fn follow(config: Config, cx: &mut App) {
    let file = config.file.clone();
    let flags = config.flags.clone();
    cx.set_global(config);
    let Some(file) = file else {
        return;
    };
    let (sender, hints) = async_channel::bounded::<()>(1);
    // The file may have changed since the start of the process read it.
    sender.try_send(()).ok();
    let watch = FileWatch::new(&file, move || {
        // Full: a look is due already.
        sender.try_send(()).ok();
    });
    let watch = match watch {
        Ok(watch) => watch,
        Err(error) => {
            eprintln!("pleat: cannot watch {}: {error}", file.display());
            return;
        }
    };
    cx.spawn(async move |cx| {
        let _watch = watch;
        while hints.recv().await.is_ok() {
            for _ in 0..LONGEST_SETTLE {
                cx.background_executor().timer(SETTLE).await;
                if hints.try_recv().is_err() {
                    break;
                }
            }
            let (file, flags) = (file.clone(), flags.clone());
            let read = cx
                .background_executor()
                .spawn(async move { read_with_flags(read_file(&file), &flags) });
            let read = read.await;
            cx.update(|cx| {
                if cx.global::<Config>().is_news(&read) {
                    // This tells the windows.
                    cx.global_mut::<Config>().reload(read);
                }
            });
        }
    })
    .detach();
}

/// Counts the problems after the first one of `count`.
pub fn more(count: usize) -> String {
    if count > 1 {
        format!(" (and {} more)", count - 1)
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use pleat_config::{Reload, Settings};

    use super::{Config, read_with_flags};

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
