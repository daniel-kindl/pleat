//! Follows files that change while Pleat runs (plan increment 12c, spec R-027).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use gpui::App;
use pleat_files::external::{FileWatch, watched_file};

/// The files are read once nothing has happened to them for this long: a save
/// is often several writes, and half a file could disable a plugin.
const SETTLE: Duration = Duration::from_millis(100);
/// But not later than this many times [`SETTLE`] after the first change.
const LONGEST_SETTLE: u32 = 5;
/// How often Pleat looks at files of which it cannot watch every one.
const UNWATCHED: Duration = Duration::from_millis(400);

// A change applies within a second (R-027), also without a watch.
const _: () =
    assert!(UNWATCHED.as_millis() + SETTLE.as_millis() * (LONGEST_SETTLE as u128) < 1_000);

/// The watch of files, some of which may be links.
struct Followed {
    paths: Vec<PathBuf>,
    /// Where each path led when the watch began.
    targets: Vec<Option<PathBuf>>,
    watch: Option<FileWatch>,
    /// Whether the watch misses changes.
    misses: bool,
    /// The folders that it misses because they were not there.
    absent: Vec<PathBuf>,
    hint: Sender<()>,
}

impl Followed {
    /// With what a hint comes through. The first one is there: a file may have
    /// changed since Pleat read it at the start.
    fn new(paths: Vec<PathBuf>) -> (Self, Receiver<()>) {
        let (hint, hints) = async_channel::bounded(1);
        hint.try_send(()).ok();
        let mut followed = Self {
            targets: Vec::new(),
            paths,
            watch: None,
            misses: false,
            absent: Vec::new(),
            hint,
        };
        followed.begin();
        (followed, hints)
    }

    fn targets(&self) -> Vec<Option<PathBuf>> {
        self.paths.iter().map(|path| watched_file(path)).collect()
    }

    fn begin(&mut self) {
        self.targets = self.targets();
        let hint = self.hint.clone();
        let watch = FileWatch::of_all(&self.paths, move || {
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
        self.misses = !failed.is_empty();
        for (path, error) in &failed {
            eprintln!("pleat: cannot watch {}: {error}", path.display());
        }
        let absent = failed.into_iter().map(|(path, _)| path);
        self.absent = absent.filter(|path| !path.is_dir()).collect();
    }

    /// Watches where the paths lead now, if a link leads elsewhere, or a file
    /// or a folder came or went. For before each look, which then sees what no watch saw.
    fn renew(&mut self) {
        let came = self.absent.iter().any(|folder| folder.is_dir());
        if came || self.targets != self.targets() {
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
    fn a_folder_that_cannot_be_watched_is_watched_once_it_is_there() -> io::Result<()> {
        let root = folder("later")?;
        let file = root.join("later").join("a.toml");
        let (mut followed, hints) = Followed::new(vec![root.join("b.toml"), file.clone()]);
        // One look is due at the start.
        assert!(hints.try_recv().is_ok() && hints.try_recv().is_err());
        assert!(followed.misses);
        fs::create_dir(root.join("later"))?;
        followed.renew();
        assert!(!followed.misses);
        fs::write(&file, "a")?;
        assert!(hints.recv_blocking().is_ok());
        fs::remove_dir_all(root)
    }

    /// The watch of the first target sees nothing of the second one.
    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_elsewhere_is_followed_there() -> io::Result<()> {
        use std::os::unix::fs::symlink;
        use std::time::Duration;

        let root = folder("link")?;
        let targets = [root.join("one"), root.join("two")];
        for target in &targets {
            fs::create_dir(target)?;
            fs::write(target.join("a.wasm"), "a")?;
        }
        let link = root.join("a.wasm");
        symlink(targets[0].join("a.wasm"), &link)?;
        let (mut followed, hints) = Followed::new(vec![link.clone()]);
        assert!(hints.try_recv().is_ok());
        fs::remove_file(&link)?;
        symlink(targets[1].join("a.wasm"), &link)?;
        assert!(hints.recv_blocking().is_ok());
        followed.renew();
        std::thread::sleep(Duration::from_millis(200));
        while hints.try_recv().is_ok() {}
        fs::write(targets[1].join("a.wasm"), "b")?;
        assert!(hints.recv_blocking().is_ok());
        fs::remove_dir_all(root)
    }
}
