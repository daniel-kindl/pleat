//! A file in `data/` that Pleat reads when it starts and writes as a whole.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::format::Unusable;
use crate::log::{self, Field};

/// The most bytes of a file. What Pleat writes is far smaller, and a larger one
/// could take all memory at the start.
const MOST: u64 = 64_000_000;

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
        let (value, text) = match read_at_most(&path, MOST) {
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

/// The text of the file, unless it has more bytes than `most`.
fn read_at_most(path: &Path, most: u64) -> io::Result<String> {
    let mut text = String::new();
    let mut file = File::open(path)?.take(most + 1);
    if file.read_to_string(&mut text)? as u64 > most {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(text)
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

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::{MOST, read_at_most};
    use crate::session::format::Unusable;
    use crate::session::kept::Kept;

    #[test]
    fn a_file_that_is_too_large_gets_another_name() {
        let folder = std::env::temp_dir().join(format!("pleat-kept-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
        let path = folder.join("a.toml");
        let write = |text: &str| {
            std::fs::write(&path, text).unwrap_or_else(|error| panic!("{error}"));
        };
        write("1234");
        assert_eq!(read_at_most(&path, 4).ok().as_deref(), Some("1234"));
        let error = read_at_most(&path, 3).map_err(|error| error.kind());
        assert_eq!(error, Err(ErrorKind::FileTooLarge));
        // A file with a hole takes no room on the disk.
        let file = std::fs::File::create(&path);
        let sized = file.and_then(|file| file.set_len(MOST + 1));
        sized.unwrap_or_else(|error| panic!("{error}"));
        let parse = |_: &str| -> Result<u8, Unusable> { panic!("nobody reads it") };
        let read = Kept::read(path.clone(), parse);
        assert_eq!(read.map(|(value, _)| value), Some(0));
        assert!(!path.exists() && folder.join("a.toml.old").exists());
        std::fs::remove_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    }
}
