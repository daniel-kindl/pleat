//! The session (plan increment 12i, spec R-029): the windows with their panes
//! and tabs, which `data/session.toml` keeps from one start to the next.
//!
//! The windows say when something changed, and the file is written a moment
//! later and when Pleat ends. It never has the text of a document.

mod files;
mod format;
mod kept;
mod known_folders;

use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Bounds, Global, Pixels, WindowBounds, point, px, size};

pub use files::one_tab_each;
use format::{FARTHEST, LEAST};
pub use format::{
    FolderState, Mode, PaneState, Place, Session, TabState, WindowState, WorkspaceState, can_name,
};
use kept::Kept;
pub use known_folders::{Folders, Trust, opened, real_path, set_real_path, shown, trust};

use crate::editor;

/// What names the file in the environment, for the smoke suite, and in `data/`.
const FILE: (&str, &str) = ("PLEAT_SESSION_FILE", "session.toml");

/// From a change to the write, which has the changes after it too.
const DELAY: Duration = Duration::from_secs(2);

/// How much of a window has to be on a display, in logical pixels.
const VISIBLE: f32 = 50.;

/// The file of the session of this process.
pub struct Store {
    /// The session of the last start.
    pub session: Session,
    file: Arc<Kept>,
}

/// What the process keeps while it runs. Without it, nothing is written.
struct Keeper {
    file: Arc<Kept>,
    /// Whether a write is due.
    is_due: bool,
    /// Counts the texts to write.
    number: u64,
    /// The window that closed last: when it was the only one, the session ends
    /// with it.
    closed: Option<WindowState>,
}

impl Global for Keeper {}

impl Store {
    /// Reads the session of the last start. A smoke run has one only if the
    /// suite names its file. None in safe mode and while Pleat offers it, which
    /// neither read nor write the file.
    pub fn at_start(is_driven: bool) -> Option<Self> {
        let (session, file) = Kept::at_start(is_driven, FILE, Session::parse)?;
        Some(Self::new(session, file))
    }

    fn new(session: Session, file: Kept) -> Self {
        let file = Arc::new(file);
        Self { session, file }
    }

    /// The session of the last start, and what keeps the one of this process.
    pub fn split(self) -> (Session, Keeping) {
        (self.session, Keeping { file: self.file })
    }
}

/// Keeps the session of this process, once it has the windows of the last one.
pub struct Keeping {
    file: Arc<Kept>,
}

impl Keeping {
    /// Keeps the session in the file from now on.
    pub fn start(self, cx: &mut App) {
        cx.set_global(Keeper {
            file: self.file,
            is_due: false,
            number: 0,
            closed: None,
        });
        // In the hook itself: GPUI drops what it returns after 200 ms.
        cx.on_app_quit(|cx| {
            if let Some((file, number, text)) = next(cx) {
                file.write(number, text);
            }
            std::future::ready(())
        })
        .detach();
        // The windows may have changed before.
        changed(cx);
    }
}

/// Something that the session has changed: the file gets it a moment later.
pub fn changed(cx: &mut App) {
    if !cx.has_global::<Keeper>() {
        return;
    }
    let keeper = cx.global_mut::<Keeper>();
    if std::mem::replace(&mut keeper.is_due, true) {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(DELAY).await;
        let write = cx.update(|cx| {
            cx.global_mut::<Keeper>().is_due = false;
            next(cx)
        });
        if let Some((file, number, text)) = write {
            let write = cx.background_executor();
            write
                .spawn(async move { file.write(number, text) })
                .detach();
        }
    })
    .detach();
}

/// A window closes now. After it, nobody can ask it for its state: the app can
/// end before the view of the window does.
pub fn window_closes(window: WindowState, cx: &mut App) {
    if cx.has_global::<Keeper>() {
        cx.global_mut::<Keeper>().closed = Some(window);
        changed(cx);
    }
}

/// What to write now, with its number.
fn next(cx: &mut App) -> Option<(Arc<Kept>, u64, String)> {
    let windows = editor::window_states(cx);
    if !cx.has_global::<Keeper>() {
        return None;
    }
    let keeper = cx.global_mut::<Keeper>();
    let text = session_of(windows, keeper.closed.as_ref())?.to_text();
    keeper.number += 1;
    Some((Arc::clone(&keeper.file), keeper.number, text))
}

/// The session with these open windows. A window without a file or a folder
/// comes back only if there is no other one, and the one that `closed` last if none
/// is open. None if nobody told of any: the file keeps what it has.
fn session_of(mut windows: Vec<WindowState>, closed: Option<&WindowState>) -> Option<Session> {
    if windows.is_empty() {
        windows.extend(closed.cloned());
    }
    let last = windows.last()?.clone();
    windows.retain(|window| !(window.panes.is_empty() && window.folders.is_empty()));
    if windows.is_empty() {
        windows.push(last);
    }
    Some(Session { windows })
}

impl WindowState {
    /// The place of the window as the file has it.
    pub fn place_of(bounds: WindowBounds) -> ([i64; 4], Mode) {
        let (bounds, mode) = match bounds {
            WindowBounds::Windowed(bounds) => (bounds, Mode::Normal),
            WindowBounds::Maximized(bounds) => (bounds, Mode::Maximized),
            WindowBounds::Fullscreen(bounds) => (bounds, Mode::Fullscreen),
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a cast of a float ends at the limits of the number"
        )]
        let whole = |length: Pixels| f32::from(length).round() as i64;
        let place = |edge| whole(edge).clamp(-FARTHEST, FARTHEST);
        let length = |length| whole(length).clamp(LEAST, FARTHEST);
        let Bounds { origin, size } = bounds;
        let bounds = [
            place(origin.x),
            place(origin.y),
            length(size.width),
            length(size.height),
        ];
        (bounds, mode)
    }

    /// Where the window opens again: in the middle if no display has its old
    /// place now.
    pub fn window_bounds(&self, cx: &App) -> WindowBounds {
        #[expect(
            clippy::cast_precision_loss,
            reason = "the file has no length above 100,000"
        )]
        let [left, top, width, height] = self.bounds.map(|length| px(length as f32));
        let bounds = Bounds::new(point(left, top), size(width, height));
        let displays: Vec<_> = cx.displays().iter().map(|one| one.bounds()).collect();
        let bounds = if is_on_one(bounds, &displays) {
            bounds
        } else {
            Bounds::centered(None, bounds.size, cx)
        };
        match self.mode {
            Mode::Normal => WindowBounds::Windowed(bounds),
            Mode::Maximized => WindowBounds::Maximized(bounds),
            Mode::Fullscreen => WindowBounds::Fullscreen(bounds),
        }
    }
}

/// Whether enough of a window to move it, with its top edge, is on a display.
fn is_on_one(window: Bounds<Pixels>, displays: &[Bounds<Pixels>]) -> bool {
    displays.iter().any(|display| {
        let shared = window.intersect(display);
        shared.size.width >= px(VISIBLE)
            && shared.size.height >= px(VISIBLE)
            && window.top() >= display.top()
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::slice::from_ref;

    use gpui::{Bounds, Pixels, point, px, size};

    use super::{FolderState, Kept, Mode, PaneState, Place, Session, Store, TabState, WindowState};
    use super::{is_on_one, session_of};

    /// A file in a new folder that does not exist yet.
    fn file(name: &str) -> PathBuf {
        let folder = format!("pleat-session-{name}-{}", std::process::id());
        std::env::temp_dir().join(folder).join("session.toml")
    }

    fn read(path: &Path) -> Store {
        let read = Kept::read(path.to_path_buf(), Session::parse);
        let (session, file) = read.unwrap_or_else(|| panic!("{}", path.display()));
        Store::new(session, file)
    }

    fn window(left: i64, tabs: usize) -> WindowState {
        let tab = TabState {
            path: std::env::temp_dir().join("a.txt"),
            place: Place::default(),
        };
        let pane = PaneState {
            shown: 0,
            tabs: vec![tab; tabs],
        };
        WindowState {
            bounds: [left, 0, 900, 650],
            mode: Mode::Normal,
            list: false,
            focus: 0,
            panes: if tabs == 0 { Vec::new() } else { vec![pane] },
            folders: Vec::new(),
            workspace: None,
        }
    }

    #[test]
    fn a_window_without_a_file_comes_back_only_alone() {
        let windows = |windows, closed: Option<&WindowState>| {
            session_of(windows, closed).map_or_default(|session| session.windows)
        };
        let (empty, full) = (window(1, 0), window(2, 1));
        assert_eq!(
            windows(vec![empty.clone(), full.clone(), empty.clone()], None),
            from_ref(&full)
        );
        assert_eq!(
            windows(vec![window(3, 0), empty.clone()], None),
            from_ref(&empty)
        );
        let mut folder = window(5, 0);
        folder.folders.push(FolderState {
            path: std::env::temp_dir(),
            opened: true,
            real: None,
        });
        assert_eq!(
            windows(vec![folder.clone(), empty.clone()], None),
            from_ref(&folder)
        );
        // The last one that closed, only if none is open.
        let closed = window(4, 1);
        assert_eq!(windows(Vec::new(), Some(&closed)), from_ref(&closed));
        assert_eq!(windows(vec![full.clone()], Some(&closed)), from_ref(&full));
        assert_eq!(session_of(Vec::new(), None), None);
    }

    #[test]
    fn a_later_text_is_never_replaced_by_an_earlier_one() {
        let path = file("order");
        let store = read(&path);
        assert_eq!(store.session, Session::default());
        store.file.write(2, "second".to_owned());
        store.file.write(1, "first".to_owned());
        assert_eq!(fs::read_to_string(&path).ok().as_deref(), Some("second"));
        // The same text is no write.
        assert!(fs::remove_file(&path).is_ok());
        store.file.write(3, "second".to_owned());
        assert!(!path.exists());
        assert!(path.parent().is_some_and(|dir| fs::remove_dir(dir).is_ok()));
    }

    #[test]
    fn a_file_that_cannot_be_used_is_kept_under_another_name() {
        let path = file("old");
        let old = path.with_added_extension("old");
        assert!(path.parent().is_some_and(|dir| fs::create_dir(dir).is_ok()));
        for text in ["version = 2\n", "version = ", "no session"] {
            assert!(fs::write(&path, text).is_ok());
            assert_eq!(read(&path).session, Session::default());
            assert!(!path.exists());
            assert_eq!(fs::read_to_string(&old).ok().as_deref(), Some(text));
        }
        assert!(fs::remove_file(&old).is_ok());
        assert!(path.parent().is_some_and(|dir| fs::remove_dir(dir).is_ok()));
    }

    #[test]
    fn a_window_needs_its_top_edge_on_a_display() {
        let bounds = |left: f32, top: f32, width: f32, height: f32| -> Bounds<Pixels> {
            Bounds::new(point(px(left), px(top)), size(px(width), px(height)))
        };
        let displays = [bounds(0., 0., 1280., 800.), bounds(1280., 0., 1280., 800.)];
        let is_there = |left, top| is_on_one(bounds(left, top, 900., 650.), &displays);
        assert!(is_there(0., 0.) && is_there(1000., 700.) && is_there(-800., 10.));
        assert!(!is_there(-880., 10.) && !is_there(2600., 0.));
        assert!(!is_there(0., -20.) && !is_there(0., 790.));
    }
}
