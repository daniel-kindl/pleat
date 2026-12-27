//! Reads a file of a folder and nothing outside it.

use pleat_strings::images as strings;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path};

/// The most bytes that the file of a picture has.
pub const MOST_BYTES: u64 = 16 * 1024 * 1024;

/// Reads the file at `path`, relative to `folder`.
///
/// A link counts as the file it leads to, which has to be in the folder too.
/// Someone who can change the folder while Pleat reads could still exchange
/// a checked part for a link, but can read the user's files already.
pub fn read(folder: &Path, path: &str) -> Result<Vec<u8>, String> {
    if !path.split('/').all(is_name) {
        return Err(strings::NOT_A_PATH.to_owned());
    }
    let folder = std::fs::canonicalize(folder).map_err(|error| reason(&error))?;
    let file = std::fs::canonicalize(folder.join(path)).map_err(|error| reason(&error))?;
    if !file.starts_with(&folder) {
        return Err(strings::OUTSIDE_THE_FOLDER.to_owned());
    }
    // Before it is opened, which has an effect on some devices.
    let about = std::fs::metadata(&file).map_err(|error| reason(&error))?;
    if !about.is_file() {
        return Err(strings::NOT_A_FILE.to_owned());
    }
    let mut bytes = Vec::new();
    let read = open(&file)?.take(MOST_BYTES + 1).read_to_end(&mut bytes);
    read.map_err(|error| reason(&error))?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(strings::TOO_LARGE.to_owned());
    }
    Ok(bytes)
}

/// Opens a regular file. It may have become a pipe since it was checked, and
/// to open that would wait for a writer.
fn open(path: &Path) -> Result<File, String> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(pleat_os::OPEN_WITHOUT_WAITING);
    }
    let file = options.open(path).map_err(|error| reason(&error))?;
    let about = file.metadata().map_err(|error| reason(&error))?;
    if !about.is_file() {
        return Err(strings::NOT_A_FILE.to_owned());
    }
    Ok(file)
}

/// Whether a part of a path is the name of an entry of its folder. On Windows
/// `\` separates too, and `:` begins a drive or another stream of a file.
fn is_name(part: &str) -> bool {
    let mut components = Path::new(part).components();
    let name = components.next();
    let alone = components.next().is_none();
    let is_same = matches!(name, Some(Component::Normal(name)) if name == part);
    is_same && alone && !(cfg!(windows) && part.contains(':'))
}

fn reason(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => strings::NOT_FOUND.to_owned(),
        io::ErrorKind::PermissionDenied => strings::NO_PERMISSION.to_owned(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    #[cfg(unix)]
    use super::open;
    use super::{MOST_BYTES, read};

    /// A folder with a file `a.png` in `inside/deeper`, and one beside
    /// `inside`. It goes when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("pleat-images-{name}-{}", std::process::id());
            let folder = Self(std::env::temp_dir().join(name));
            let deeper = folder.inside().join("deeper");
            fs::create_dir_all(&deeper).unwrap_or_else(|error| panic!("{error}"));
            fs::write(deeper.join("a.png"), "in").unwrap_or_else(|error| panic!("{error}"));
            fs::write(folder.0.join("b.png"), "out").unwrap_or_else(|error| panic!("{error}"));
            folder
        }

        fn inside(&self) -> PathBuf {
            self.0.join("inside")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn error(reason: &str) -> Result<Vec<u8>, String> {
        Err(reason.to_owned())
    }

    #[test]
    fn a_file_is_read_from_its_folder_alone() {
        let folder = Folder::new("paths");
        let inside = folder.inside();
        assert_eq!(read(&inside, "deeper/a.png"), Ok(b"in".to_vec()));
        assert_eq!(read(&inside, "deeper/b.png"), error("not found"));
        assert_eq!(read(&inside, "deeper"), error("not a file"));
        let outside = folder.0.join("b.png");
        let absolute = outside.to_string_lossy();
        let bad = "not a path in the folder";
        for path in [
            "",
            "../b.png",
            "deeper/../../b.png",
            "/b.png",
            "a//b",
            "./deeper/a.png",
            &absolute,
        ] {
            assert_eq!(read(&inside, path), error(bad), "{path}");
        }
        for path in [
            "deeper\\a.png",
            "C:b.png",
            "C:/b.png",
            "deeper/a.png:stream",
            "deeper/a.png::$DATA",
        ] {
            let missing = if cfg!(windows) { bad } else { "not found" };
            assert_eq!(read(&inside, path), error(missing), "{path}");
        }
        // A device of Windows in every folder.
        assert!(read(&inside, "NUL").is_err());
        assert_eq!(read(&folder.0.join("none"), "a.png"), error("not found"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_leads_nowhere_outside_the_folder() {
        use std::os::unix::fs::symlink;

        let folder = Folder::new("links");
        let inside = folder.inside();
        let link = |to: &str, name: &str| {
            symlink(to, inside.join(name)).unwrap_or_else(|error| panic!("{error}"));
        };
        link("deeper/a.png", "good.png");
        link("../b.png", "bad.png");
        link("..", "up");
        link("round.png", "round.png");
        assert_eq!(read(&inside, "good.png"), Ok(b"in".to_vec()));
        assert_eq!(read(&inside, "bad.png"), error("outside the folder"));
        assert_eq!(read(&inside, "up/b.png"), error("outside the folder"));
        assert!(read(&inside, "round.png").is_err());
        assert_eq!(read(&inside, "up/inside/deeper/a.png"), Ok(b"in".to_vec()));
        // The folder itself may be a link.
        symlink(&inside, folder.0.join("linked")).unwrap_or_else(|error| panic!("{error}"));
        let linked = folder.0.join("linked");
        assert_eq!(read(&linked, "deeper/a.png"), Ok(b"in".to_vec()));
        // The name of the folder begins the name of this one.
        fs::create_dir(folder.0.join("inside2")).unwrap_or_else(|error| panic!("{error}"));
        fs::write(folder.0.join("inside2/c.png"), "out").unwrap_or_else(|error| panic!("{error}"));
        link("../inside2/c.png", "near.png");
        assert_eq!(read(&inside, "near.png"), error("outside the folder"));
    }

    /// Opening one would wait for a writer.
    #[cfg(unix)]
    #[test]
    fn a_pipe_is_not_a_file() {
        let folder = Folder::new("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(folder.inside().join("p.png"))
            .status();
        assert!(made.is_ok_and(|status| status.success()));
        assert_eq!(read(&folder.inside(), "p.png"), error("not a file"));
        // Also one that takes the place of a file after the check.
        let opened = open(&folder.inside().join("p.png")).map(drop);
        assert_eq!(opened, Err("not a file".to_owned()));
    }

    #[test]
    fn a_file_has_at_most_16_mib() {
        let folder = Folder::new("size");
        let path = folder.inside().join("large.png");
        let file = fs::File::create(path).unwrap_or_else(|error| panic!("{error}"));
        let length = |size| file.set_len(size).unwrap_or_else(|error| panic!("{error}"));
        length(MOST_BYTES);
        let read_length = read(&folder.inside(), "large.png").map(|bytes| bytes.len() as u64);
        assert_eq!(read_length, Ok(MOST_BYTES));
        length(MOST_BYTES + 1);
        assert_eq!(read(&folder.inside(), "large.png"), error("too large"));
    }
}
