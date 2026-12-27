//! A file in `data/` that Pleat reads when it starts and writes as a whole.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::format::Unusable;
use crate::log::{self, Field};

pub struct Kept {
    path: PathBuf,
    written: Mutex<Written>,
}

#[derive(Default)]
struct Written {
    /// What the file holds, as far as anyone knows.
    text: String,
    /// The number of the last text that was to be written.
    number: u64,
}

impl Kept {
    /// Reads `name` in `data/`, or the file that the environment `variable`
    /// names. A smoke run has one only if the suite names it.
    pub fn at_start<T: Default>(
        is_driven: bool,
        (variable, name): (&str, &str),
        parse: fn(&str) -> Result<T, Unusable>,
    ) -> Option<(T, Self)> {
        if is_driven && std::env::var_os(variable).is_none() {
            return None;
        }
        match crate::data::path(variable, name) {
            Ok(path) => Self::read(path, parse),
            Err(error) => {
                eprintln!("pleat: cannot find {name}: {error}");
                log::warning(
                    "cannot find a file with data",
                    &[("error", Field::Io(&error))],
                );
                None
            }
        }
    }

    /// None if the file cannot be used and cannot get another name either: this
    /// start then leaves it alone.
    pub fn read<T: Default>(
        path: PathBuf,
        parse: fn(&str) -> Result<T, Unusable>,
    ) -> Option<(T, Self)> {
        let (value, text) = match std::fs::read_to_string(&path) {
            Ok(text) => match parse(&text) {
                Ok(value) => (value, text),
                Err(problem) => {
                    let file = [("file", Field::Path(&path))];
                    match problem {
                        Unusable::Version => {
                            log::warning("another version of Pleat wrote a file with data", &file);
                        }
                        Unusable::Broken => log::warning("a file with data is broken", &file),
                    }
                    eprintln!(
                        "pleat: cannot use this file, so it gets another name: {}",
                        path.display()
                    );
                    put_aside(&path)?;
                    Default::default()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Default::default(),
            Err(error) => {
                log::warning("cannot read a file with data", &failure(&path, &error));
                put_aside(&path)?;
                Default::default()
            }
        };
        let written = Mutex::new(Written { text, number: 0 });
        Some((value, Self { path, written }))
    }

    /// Writes the text with this number, unless a later one came before it or
    /// the file holds it already.
    pub fn write(&self, number: u64, text: String) {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if number < written.number {
            return;
        }
        written.number = number;
        if written.text == text {
            return;
        }
        match self.replace(&text) {
            Ok(()) => written.text = text,
            Err(error) => {
                log::warning(
                    "cannot write a file with data",
                    &failure(&self.path, &error),
                );
            }
        }
    }

    fn replace(&self, text: &str) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        pleat_files::save(&self.path, text.as_bytes()).map(|_| ())
    }
}

/// Another start may read a file that this one cannot use.
fn put_aside(path: &Path) -> Option<()> {
    let old = path.with_added_extension("old");
    let kept = std::fs::rename(path, old);
    kept.map_err(|error| {
        log::warning("cannot keep an old file with data", &failure(path, &error));
    })
    .ok()
}

/// Tells on standard error that the file failed; what it gives is for the log.
fn failure<'a>(path: &'a Path, error: &'a io::Error) -> [(&'static str, Field<'a>); 2] {
    eprintln!("pleat: {}: {error}", path.display());
    [("file", Field::Path(path)), ("error", Field::Io(error))]
}
