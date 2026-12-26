//! The settings of this process (plan increment 12a, spec R-026): the defaults,
//! `pleat.toml` over them, and the flags of the launch over both.

use std::io;
use std::path::Path;

use gpui::{App, Global};
use pleat_config::{Reading, Settings, read};

/// Names another file than the one of the installation: see
/// [`crate::data::installed`].
const FILE_ENV: &str = "PLEAT_CONFIG_FILE";
const NAME: &str = "pleat.toml";

/// The same in all windows.
#[derive(Debug, Default)]
pub struct Config {
    settings: Settings,
    notice: Option<String>,
}

impl Global for Config {}

impl Config {
    /// Reads the file, and puts `flags` over it. What is wrong is written to
    /// standard error; the windows show the start of it.
    pub fn at_start(flags: &[String]) -> Self {
        let name = Path::new(NAME);
        let (config, problems) = match crate::data::installed(FILE_ENV, name) {
            Ok(path) => Self::from_file(&path, std::fs::read(&path), flags),
            Err(error) => Self::from_file(name, Err(error), flags),
        };
        for problem in problems {
            eprintln!("pleat: {problem}");
        }
        config
    }

    /// The configuration of the file at `path` with the content `bytes`, and
    /// everything that is wrong.
    fn from_file(path: &Path, bytes: io::Result<Vec<u8>>, flags: &[String]) -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let mut settings = Settings::default();
        let mut consequence = "";
        match bytes.map(|bytes| read(&bytes)) {
            Ok(Ok(Reading {
                settings: read,
                warnings,
            })) => {
                settings = read;
                problems = warnings.iter().map(ToString::to_string).collect();
            }
            Ok(Err(errors)) => {
                problems = errors.iter().map(ToString::to_string).collect();
                consequence = "; no setting of the file holds";
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                problems.push(format!("cannot read it: {error}"));
                consequence = "; no setting of the file holds";
            }
        }
        let name = path.file_name().unwrap_or(path.as_os_str()).display();
        let first = problems.first();
        let mut notices: Vec<String> = first
            .map(|first| {
                let more = more(problems.len());
                format!("Warning: {name}, {first}{more}{consequence}")
            })
            .into_iter()
            .collect();
        for problem in &mut problems {
            *problem = format!("{}, {problem}", path.display());
        }
        for flag in flags {
            // `main` refuses a wrong value before.
            if let Ok(Some(warning)) | Err(warning) = settings.set(flag) {
                let warning = format!("--set: {warning}");
                notices.push(format!("Warning: {warning}"));
                problems.push(warning);
            }
        }
        let notice = (!notices.is_empty()).then(|| notices.join("  ·  "));
        (Self { settings, notice }, problems)
    }

    /// The settings that hold now.
    pub fn settings(cx: &App) -> Settings {
        cx.try_global::<Self>()
            .map(|config| config.settings.clone())
            .unwrap_or_default()
    }

    /// What every window shows about the configuration.
    pub fn notice(cx: &App) -> Option<String> {
        cx.try_global::<Self>()?.notice.clone()
    }
}

/// Counts the problems after the first one of `count`.
fn more(count: usize) -> String {
    if count > 1 {
        format!(" (and {} more)", count - 1)
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;

    use pleat_config::Settings;

    use super::Config;

    fn config(text: &str, flags: &[&str]) -> (Config, Vec<String>) {
        let flags: Vec<String> = flags.iter().map(|&flag| flag.to_owned()).collect();
        let bytes = Ok(text.as_bytes().to_vec());
        Config::from_file(Path::new("/pleat/pleat.toml"), bytes, &flags)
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
        let path = Path::new("/pleat/pleat.toml");
        let flags = ["files.autosave=true".to_owned()];
        let missing = Err(io::ErrorKind::NotFound.into());
        let (config, problems) = Config::from_file(path, missing, &flags);
        assert!(config.settings.autosave && config.notice.is_none() && problems.is_empty());
        let denied = Err(io::Error::other("denied"));
        let (config, problems) = Config::from_file(path, denied, &flags);
        assert!(config.settings.autosave);
        assert_eq!(problems, ["/pleat/pleat.toml, cannot read it: denied"]);
        let notice = "Warning: pleat.toml, cannot read it: denied; no setting of the file holds";
        assert_eq!(config.notice.as_deref(), Some(notice));
    }

    #[test]
    fn a_broken_file_gives_the_defaults_and_the_flags_hold() {
        let text = "[files]\nautosave = true\nautosave_delay = 0\nreload = 1\n";
        let (config, problems) = config(text, &["editor.undo_budget=1"]);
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
        // Standard error has them all.
        assert_eq!(problems.len(), 2);
        assert!(problems[1].starts_with("/pleat/pleat.toml, line 4: "));
    }

    #[test]
    fn unknown_keys_are_named_and_the_others_hold() {
        let (config, problems) = config("a = 1\n[files]\nautosave = true\n", &["b.c=1"]);
        assert!(config.settings.autosave);
        assert_eq!(
            config.notice.as_deref(),
            Some(
                "Warning: pleat.toml, line 1: unknown key `a`  ·  \
                 Warning: --set: unknown key `b.c`"
            )
        );
        assert_eq!(problems.len(), 2);
    }
}
