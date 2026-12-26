//! Follows files that change while Pleat runs (plan increment 12c, spec R-027).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use gpui::App;
use pleat_files::external::FileWatch;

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

/// `path`, or the first folder on its way that is not there: that one can be
/// watched, and has to come before the file.
fn nearest(path: &Path) -> PathBuf {
    let missing = path.ancestors().skip(1);
    let missing = missing.take_while(|folder| !folder.as_os_str().is_empty() && !folder.exists());
    missing.last().unwrap_or(path).to_path_buf()
}

/// The watch of files, some of which may be links.
struct Followed {
    paths: Vec<PathBuf>,
    /// Whether one of them is a link.
    linked: bool,
    watch: Option<FileWatch>,
    /// Whether the watch misses changes, so that Pleat has to look by itself.
    misses: bool,
    /// What it watches for each path: see [`nearest`].
    watched: Vec<PathBuf>,
    hint: Sender<()>,
}

impl Followed {
    /// With what a hint comes through. The first one is there: a file may have
    /// changed since Pleat read it at the start.
    fn new(paths: Vec<PathBuf>) -> (Self, Receiver<()>) {
        let (hint, hints) = async_channel::bounded(1);
        hint.try_send(()).ok();
        let mut followed = Self {
            linked: false,
            paths,
            watch: None,
            misses: false,
            watched: Vec::new(),
            hint,
        };
        followed.begin();
        (followed, hints)
    }

    /// Whether one of the paths is a link. No watch sees all that can change
    /// where a link leads: other links on the way, folders that are renamed.
    fn has_link(&self) -> bool {
        self.paths.iter().any(|path| path.is_symlink())
    }

    fn nearest(&self) -> Vec<PathBuf> {
        self.paths.iter().map(|path| nearest(path)).collect()
    }

    fn begin(&mut self) {
        // Again if a folder came before its watch began: nothing would say so.
        // Not without end: the next look tries again.
        for _ in 0..3 {
            self.watched = self.nearest();
            self.watch();
            if self.watched == self.nearest() {
                break;
            }
        }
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
        }
    }

    /// Begins a new watch if a folder came or went, or a file became a link or is none
    /// any more. For before each look, which then sees what no watch saw.
    fn renew(&mut self) {
        if self.watched != self.nearest() || self.linked != self.has_link() {
            self.begin();
        }
    }
}

/// Calls `look` on a background thread now and after each change of a file in
/// `paths`, and `tell` with what it found, as long as the app runs.
pub fn follow<T: Send + 'static>(
    paths: Vec<PathBuf>,
    look: impl Fn() -> T + Send + Sync + 'static,
    tell: impl Fn(T, &mut App) + 'static,
    cx: &App,
) {
    let (mut followed, hints) = Followed::new(paths);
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
    .detach();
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
        let (mut followed, hints) = Followed::new(vec![root.join("b.toml"), file.clone()]);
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
        assert_eq!(followed.watched[1], file);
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
        let (mut followed, hints) = Followed::new(vec![file.clone()]);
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
