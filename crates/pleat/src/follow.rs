//! Follows files that change while Pleat runs (plan increment 12c, spec R-027).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use gpui::{App, Task};
use pleat_files::external::FileWatch;

use crate::log::{self, Field};

/// The files are read once nothing has happened to them for this long: a save
/// is often several writes, and half a file could disable a plugin.
const SETTLE: Duration = Duration::from_millis(100);
/// But not later than this many times [`SETTLE`] after the first change.
const LONGEST_SETTLE: u32 = 5;
/// How often Pleat looks at files if one is a link, or has a folder that it
/// cannot watch.
const UNWATCHED: Duration = Duration::from_millis(400);

// A change applies within a second (R-027), also without a watch.
const _: () =
    assert!(UNWATCHED.as_millis() + SETTLE.as_millis() * (LONGEST_SETTLE as u128) < 1_000);

/// The watch of files, some of which may be links.
struct Followed {
    paths: Vec<PathBuf>,
    /// The folder that they are in, at any depth.
    root: PathBuf,
    /// Whether one of them is a link, or a folder on the way to one.
    linked: bool,
    watch: Option<FileWatch>,
    /// Whether the watch misses changes, so that Pleat has to look by itself.
    misses: bool,
    /// What it watches: see [`Self::reachable`].
    watched: Vec<PathBuf>,
    hint: Sender<()>,
}

impl Followed {
    /// With what a hint comes through. The first one is there: a file may have
    /// changed since Pleat read it at the start.
    fn new(paths: Vec<PathBuf>, root: PathBuf) -> (Self, Receiver<()>) {
        let (hint, hints) = async_channel::bounded(1);
        hint.try_send(()).ok();
        let mut followed = Self {
            linked: false,
            paths,
            root,
            watch: None,
            misses: false,
            watched: Vec::new(),
            hint,
        };
        followed.begin();
        (followed, hints)
    }

    /// The paths, and the folders below the root on the way to them: the
    /// outermost first.
    fn way(&self) -> Vec<&Path> {
        let mut way: Vec<&Path> = Vec::new();
        for path in &self.paths {
            let folders = path.ancestors().skip(1);
            let folders =
                folders.take_while(|folder| *folder != self.root && folder.starts_with(&self.root));
            way.extend(folders);
            way.push(path);
        }
        way.sort_by_key(|path| (path.components().count(), *path));
        way.dedup();
        way
    }

    /// Whether one of them is a link. No watch sees all that can change where a
    /// link leads: other links on the way, folders that are renamed.
    fn has_link(&self) -> bool {
        self.way().iter().any(|path| path.is_symlink())
    }

    /// Those that a watch can see come, go and change: their folder is there.
    /// The one of the next folder says when that comes.
    fn reachable(&self) -> Vec<PathBuf> {
        let there = |path: &&Path| {
            path.parent()
                .is_some_and(|folder| folder == self.root || folder.is_dir())
        };
        let way = self.way().into_iter().filter(there);
        way.map(Path::to_path_buf).collect()
    }

    fn begin(&mut self) {
        self.begin_with(|| {});
    }

    /// Calls `registered` after each watch began, for the tests.
    fn begin_with(&mut self, mut registered: impl FnMut()) {
        // Again if a folder or a link came before the watch began: nothing
        // would say so. Not without end: then Pleat looks by itself, and the
        // next look tries again.
        for _ in 0..3 {
            self.watched = self.reachable();
            self.watch();
            registered();
            if self.is_current() {
                return;
            }
        }
        self.misses = true;
    }

    /// Whether the way to the files is as it was when the watch began.
    fn is_current(&self) -> bool {
        self.watched == self.reachable() && self.linked == self.has_link()
    }

    fn watch(&mut self) {
        self.linked = self.has_link();
        let hint = self.hint.clone();
        let watch = FileWatch::of_all(&self.watched, move || {
            // Full: a look is due already.
            hint.try_send(()).ok();
        });
        let failed = match watch {
            Ok((watch, failed)) => {
                self.watch = Some(watch);
                failed
            }
            Err(error) => {
                self.watch = None;
                let first = self.paths.first().cloned().unwrap_or_default();
                vec![(first, error)]
            }
        };
        self.misses = self.linked || !failed.is_empty();
        for (path, error) in &failed {
            eprintln!("pleat: cannot watch {}: {error}", path.display());
            log::warning(
                "cannot watch a file",
                &[("file", Field::Path(path)), ("error", Field::Io(error))],
            );
        }
    }

    /// Begins a new watch before a look, which then sees what no watch saw.
    ///
    /// Each time: the watch of a folder stays with it when another one takes its
    /// name. But if Pleat looks by itself, only if that may end, since an error
    /// would be written each time.
    fn renew(&mut self) {
        if !self.misses || !self.is_current() {
            self.begin();
        }
    }
}

/// Calls `look` on a background thread now and after each change of a file in
/// `paths`, and `tell` with what it found, as long as the task lives. All of them
/// are in the folder `root`, at any depth; a change of `root` itself is not seen.
pub fn follow<T: Send + 'static>(
    paths: Vec<PathBuf>,
    root: PathBuf,
    look: impl Fn() -> T + Send + Sync + 'static,
    tell: impl Fn(T, &mut App) + 'static,
    cx: &App,
) -> Task<()> {
    let (mut followed, hints) = Followed::new(paths, root);
    let look = Arc::new(look);
    cx.spawn(async move |cx| {
        loop {
            if followed.misses {
                cx.background_executor().timer(UNWATCHED).await;
            } else if hints.recv().await.is_err() {
                break;
            }
            for _ in 0..LONGEST_SETTLE {
                cx.background_executor().timer(SETTLE).await;
                if hints.try_recv().is_err() {
                    break;
                }
            }
            let look = Arc::clone(&look);
            let found = cx.background_executor().spawn(async move {
                followed.renew();
                (look(), followed)
            });
            let (found, still_followed) = found.await;
            followed = still_followed;
            cx.update(|cx| tell(found, cx));
        }
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use super::Followed;

    /// An empty folder of the test `name`.
    fn folder(name: &str) -> io::Result<std::path::PathBuf> {
        let name = format!("pleat-follow-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    #[test]
    fn folders_that_come_later_are_followed_to_the_file() -> io::Result<()> {
        let root = folder("later")?;
        let folders = [root.join("one"), root.join("one").join("two")];
        let file = folders[1].join("a.toml");
        let (mut followed, hints) =
            Followed::new(vec![root.join("b.toml"), file.clone()], root.clone());
        // One look is due at the start.
        assert!(hints.try_recv().is_ok() && hints.try_recv().is_err());
        assert!(!followed.misses);
        for folder in &folders {
            fs::create_dir(folder)?;
            assert!(hints.recv_blocking().is_ok());
            followed.renew();
            assert!(!followed.misses);
        }
        // The hints about the folders may be late.
        std::thread::sleep(std::time::Duration::from_millis(200));
        while hints.try_recv().is_ok() {}
        fs::write(&file, "a")?;
        assert!(hints.recv_blocking().is_ok());
        // Gone and back, both at once.
        fs::remove_dir_all(&folders[0])?;
        followed.renew();
        fs::create_dir_all(&folders[1])?;
        assert!(hints.recv_blocking().is_ok());
        followed.renew();
        assert!(followed.watched.contains(&file));
        fs::remove_dir_all(root)
    }

    /// As [`super::follow`] does it, with nothing but the hints.
    #[test]
    fn another_folder_of_the_same_name_is_followed() -> io::Result<()> {
        let root = folder("swapped")?;
        let folder = root.join("config").join("plugins");
        let file = folder.join("a.toml");
        fs::create_dir_all(&folder)?;
        fs::write(&file, "a")?;
        let (mut followed, hints) = Followed::new(vec![file.clone()], root.clone());
        let mut hinted = || {
            let hinted = hints.recv_blocking().is_ok();
            followed.renew();
            // The other hints of the same change.
            std::thread::sleep(std::time::Duration::from_millis(200));
            while hints.try_recv().is_ok() {}
            hinted && !followed.misses
        };
        assert!(hinted());
        let mut swaps = vec![folder.clone()];
        // Windows refuses to rename a folder while one in it is watched.
        if cfg!(not(windows)) {
            swaps.push(root.join("config"));
        }
        for (number, swapped) in swaps.iter().enumerate() {
            let new = root.join(format!("new-{number}"));
            let below = folder.strip_prefix(swapped).unwrap_or(&folder);
            fs::create_dir_all(new.join(below))?;
            fs::write(new.join(below).join("a.toml"), "b")?;
            fs::rename(swapped, root.join(format!("old-{number}")))?;
            fs::rename(new, swapped)?;
            assert!(hinted());
            fs::write(&file, "c")?;
            assert!(hinted());
        }
        fs::remove_dir_all(root)
    }

    /// The watch that begins does not see it.
    #[cfg(unix)]
    #[test]
    fn a_link_that_comes_while_the_watch_begins_is_looked_at() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let root = folder("begins")?;
        let file = root.join("plugins").join("a.toml");
        fs::create_dir(root.join("plugins"))?;
        let (mut followed, _hints) = Followed::new(vec![file.clone()], root.clone());
        assert!(!followed.misses);
        followed.begin_with(|| {
            symlink("../elsewhere/a.toml", &file).ok();
        });
        assert!(followed.misses);
        // One that comes and goes until the last try, and then is there.
        fs::remove_file(&file)?;
        let mut tries = 0;
        followed.begin_with(|| {
            tries += 1;
            if file.is_symlink() {
                fs::remove_file(&file).ok();
            } else {
                symlink("../elsewhere/a.toml", &file).ok();
            }
        });
        assert_eq!(tries, 3);
        assert!(followed.misses);
        fs::remove_dir_all(root)
    }

    /// Whatever changes on the way of a link, the next look sees it.
    #[cfg(unix)]
    #[test]
    fn a_link_is_looked_at_as_long_as_it_is_one() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let root = folder("link")?;
        let file = root.join("a.wasm");
        fs::write(&file, "a")?;
        let (mut followed, hints) = Followed::new(vec![file.clone()], root.clone());
        assert!(hints.try_recv().is_ok());
        assert!(!followed.misses);
        fs::remove_file(&file)?;
        symlink("later/a.wasm", &file)?;
        // The watch sees that the file became a link.
        assert!(hints.recv_blocking().is_ok());
        followed.renew();
        assert!(followed.misses);
        fs::create_dir(root.join("later"))?;
        fs::write(root.join("later").join("a.wasm"), "a")?;
        followed.renew();
        assert!(followed.misses);
        fs::remove_file(&file)?;
        fs::write(&file, "a")?;
        followed.renew();
        assert!(!followed.misses);
        fs::remove_dir_all(root)
    }
}
