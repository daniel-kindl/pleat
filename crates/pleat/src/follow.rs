//! Follows files that change while Pleat runs (plan increment 12c, spec R-027).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::App;
use pleat_files::external::FileWatch;

/// The files are read once nothing has happened to them for this long: a save
/// is often several writes, and half a file could disable a plugin.
const SETTLE: Duration = Duration::from_millis(100);
/// But not later than this many times [`SETTLE`] after the first change.
const LONGEST_SETTLE: usize = 5;
/// How often Pleat looks at files of which it cannot watch every one.
const UNWATCHED: Duration = Duration::from_secs(5);

/// Calls `look` on a background thread now and after each change of a file in
/// `paths`, and `tell` with what it found, as long as the app runs.
pub fn follow<T: Send + 'static>(
    paths: &[PathBuf],
    look: impl Fn() -> T + Send + Sync + 'static,
    tell: impl Fn(T, &mut App) + 'static,
    cx: &App,
) {
    let (sender, hints) = async_channel::bounded::<()>(1);
    // A file may have changed since Pleat read it at the start.
    sender.try_send(()).ok();
    let due = sender.clone();
    let watch = FileWatch::of_all(paths, move || {
        // Full: a look is due already.
        due.try_send(()).ok();
    });
    let (watch, failed) = match watch {
        Ok((watch, failed)) => (Some(watch), failed),
        Err(error) => {
            let first = paths.first().cloned().unwrap_or_default();
            (None, vec![(first, error)])
        }
    };
    for (path, error) in &failed {
        eprintln!("pleat: cannot watch {}: {error}", path.display());
    }
    if !failed.is_empty() {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(UNWATCHED).await;
                sender.try_send(()).ok();
            }
        })
        .detach();
    }
    let look = Arc::new(look);
    cx.spawn(async move |cx| {
        let _watch = watch;
        while hints.recv().await.is_ok() {
            for _ in 0..LONGEST_SETTLE {
                cx.background_executor().timer(SETTLE).await;
                if hints.try_recv().is_err() {
                    break;
                }
            }
            let look = Arc::clone(&look);
            let found = cx.background_executor().spawn(async move { look() }).await;
            cx.update(|cx| tell(found, cx));
        }
    })
    .detach();
}
