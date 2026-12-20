//! Benchmark hooks (plan increment 4d, spec §5 benchmark protocol).
//!
//! When the benchmark harness `pleat-bench` sets `PLEAT_BENCH_EVENTS`, pleat
//! writes the `pleat-bench-events v1` file through `pleat-instrument`: `ready`
//! at the first presented frame, then the events of the requested mode.
//! Every time is a presentation time that the platform reports through
//! Pleat's GPUI fork (Wayland `wp_presentation`, DXGI frame statistics), so
//! the hooks refuse platforms without presentation feedback, such as X11.
//! Without `PLEAT_BENCH_EVENTS` nothing here runs.
//!
//! Keystrokes are dispatched in the process through GPUI's input path, the
//! smoke driver's path; their input time is taken just before the dispatch.
//! OS-level injection (uinput, `SendInput`) for the reference machine is not
//! part of this yet.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AsyncApp, Entity, Focusable, FramePresented, Keystroke, Modifiers, Window,
};
use pleat_instrument::{EventWriter, Input, Mode, Request};

use crate::editor::{self, Editor};

/// How long one keystroke or the open may wait for its frame to be
/// presented before the run fails.
const PRESENT_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the driver looks for presentation feedback while it waits.
const POLL: Duration = Duration::from_millis(1);
/// The lines scrolled per frame in `scroll` mode.
const SCROLL_LINES_PER_FRAME: f32 = 3.;
/// What `keystrokes` mode types.
const KEYSTROKE: &str = "x";

/// A benchmark run: the request and its event file.
pub struct Bench {
    request: Request,
    events: EventWriter,
}

impl Bench {
    /// Reads the request from the environment and creates the event file.
    /// `None` when pleat is not being measured.
    ///
    /// # Errors
    ///
    /// A message when a variable is invalid or the file cannot be created.
    pub fn from_env(process_start: Instant) -> Result<Option<Self>, String> {
        let Some(request) = Request::from_env()? else {
            return Ok(None);
        };
        if request.mode != Mode::Idle && request.fixture.is_none() {
            return Err(format!("mode {} needs a fixture", request.mode.as_str()));
        }
        let events = EventWriter::create(&request.events, process_start)
            .map_err(|error| format!("{}: {error}", request.events.display()))?;
        Ok(Some(Self { request, events }))
    }

    /// The file pleat opens at startup: the fixture in `keystrokes` and
    /// `scroll` mode; `open` mode opens it later and `idle` mode opens none.
    pub fn startup_file(&self) -> Option<PathBuf> {
        match self.request.mode {
            Mode::Keystrokes | Mode::Scroll => self.request.fixture.clone(),
            Mode::Idle | Mode::Open => None,
        }
    }

    /// Starts the run on the window of `editor`. Call it while the window is
    /// built, after focusing the editor, so its first frame is `ready`: that
    /// frame accepts input. A failure ends the process with status 2, which
    /// the harness counts as a failed run.
    pub fn start(self, editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
        let compositor = cx.compositor_name();
        let has_feedback = compositor == "Wayland" || cfg!(target_os = "windows");
        if !has_feedback {
            fail(&format!(
                "the benchmark needs presentation feedback, which {compositor} does not give; \
                 run it on Wayland or Windows"
            ));
        }
        if !editor.read(cx).focus_handle(cx).is_focused(window) {
            fail("the editor has no focus when the benchmark starts");
        }
        let mode = self.request.mode;
        let request = self.request;
        let state = Rc::new(RefCell::new(State {
            events: self.events,
            presented: VecDeque::new(),
            ready: false,
            ready_from: window.frames_drawn() + 1,
            scroll: None,
            last_presented: 0,
        }));
        let feedback = Rc::clone(&state);
        window.on_frame_presented(move |presented| feedback.borrow_mut().presented(presented));
        let handle = window.window_handle();
        cx.spawn(async move |cx| {
            if let Err(message) = run(mode, &request, &state, &editor, handle, cx).await {
                fail(&message);
            }
        })
        .detach();
    }
}

/// What the platform reported, shared between its callback and the driver.
struct State {
    events: EventWriter,
    /// Presented frames not yet matched, oldest first.
    presented: VecDeque<FramePresented>,
    ready: bool,
    /// The first frame that can be `ready`: drawn after the run started,
    /// with the editor focused.
    ready_from: u64,
    /// In `scroll` mode: the first and the last scrolled frame. Each of them
    /// that is presented is a `frame` event; the last is `u64::MAX` while
    /// the scrolling goes on.
    scroll: Option<(u64, u64)>,
    /// The latest frame the platform reported presented.
    last_presented: u64,
}

impl State {
    fn presented(&mut self, presented: FramePresented) {
        self.last_presented = self.last_presented.max(presented.frame);
        let written = if self.ready {
            match self.scroll {
                Some((first, last)) if (first..=last).contains(&presented.frame) => {
                    self.events.frame(presented.presented_at)
                }
                _ => Ok(()),
            }
        } else if presented.frame >= self.ready_from {
            self.ready = true;
            self.events.ready_at(presented.presented_at)
        } else {
            Ok(())
        };
        if let Err(error) = written {
            fail(&format!("cannot write an event: {error}"));
        }
        self.presented.push_back(presented);
    }

    /// The presentation time of the first presented frame at or after
    /// `frame`; a frame that was never presented is shown by a later one.
    fn take_presented(&mut self, frame: u64) -> Option<Instant> {
        while let Some(first) = self.presented.pop_front() {
            if first.frame >= frame {
                return Some(first.presented_at);
            }
        }
        None
    }
}

async fn run(
    mode: Mode,
    request: &Request,
    state: &Rc<RefCell<State>>,
    editor: &Entity<Editor>,
    window: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    poll(cx, "the first frame", |_| {
        state.borrow().ready.then_some(())
    })
    .await?;
    match mode {
        Mode::Idle => return Ok(()),
        Mode::Keystrokes => {
            let count = request.count()?.unwrap_or(1000);
            match request.input {
                Input::Program => {
                    for _ in 0..count {
                        keystroke(state, editor, window, cx).await?;
                    }
                }
                Input::Os => os_keystrokes(state, editor, window, count, cx).await?,
            }
        }
        Mode::Scroll => {
            let duration = request.duration()?.unwrap_or(Duration::from_secs(30));
            scroll(state, editor, window, duration, cx).await?;
        }
        Mode::Open => {
            let fixture = request.fixture.clone().ok_or("open mode needs a fixture")?;
            open(state, editor, window, fixture, cx).await?;
        }
    }
    state
        .borrow_mut()
        .events
        .done()
        .map_err(|error| format!("cannot write an event: {error}"))
}

/// Writes a `keystroke` event for each of `count` keys that the launcher
/// types through the OS. It types the next key only after the event of the
/// previous one, so a window that loses the keyboard focus gets at most one
/// key less; pleat then fails the run, so the launcher stops typing.
async fn os_keystrokes(
    state: &Rc<RefCell<State>>,
    editor: &Entity<Editor>,
    window: AnyWindowHandle,
    count: u64,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let active = |cx: &mut AsyncApp| {
        window
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    };
    poll(cx, "the keyboard focus", |cx| active(cx).then_some(()))
        .await
        .map_err(|_| "the window did not get the keyboard focus".to_owned())?;
    // From here on, any loss of the focus ends the run, also a loss that the
    // window regains before the next check.
    let guard = FocusGuard::default();
    let observer = guard.clone();
    let _subscription = window
        .update(cx, |_, window, cx| {
            editor.update(cx, |_, cx| {
                cx.observe_window_activation(window, move |_, window, _| {
                    observer.observe(window.is_window_active());
                })
            })
        })
        .map_err(|error| format!("the window is gone: {error}"))?;
    let focused = |cx: &mut AsyncApp| guard.holds(active(cx));
    let mut key = cx.update(|cx| editor.read(cx).content_key());
    state.borrow_mut().presented.clear();
    state
        .borrow_mut()
        .events
        .armed()
        .map_err(|error| format!("cannot write an event: {error}"))?;
    for _ in 0..count {
        let typed = poll(cx, "a typed key", |cx| {
            if !focused(cx) {
                fail("the window lost the keyboard focus");
            }
            let now = cx.update(|cx| editor.read(cx).content_key());
            (now != key).then_some(now)
        })
        .await?;
        let presented = presented_after(state, editor, typed, cx).await?;
        // The launcher types the next key on this event: never acknowledge a
        // key once another window has the focus.
        if !focused(cx) {
            fail("the window lost the keyboard focus");
        }
        key = typed;
        let mut state = state.borrow_mut();
        state.presented.clear();
        state
            .events
            .keystroke_presented(presented)
            .map_err(|error| format!("cannot write an event: {error}"))?;
    }
    Ok(())
}

/// Whether the window kept the keyboard focus since it was armed. Once lost,
/// the focus counts as lost for the rest of the run.
#[derive(Clone, Default)]
struct FocusGuard {
    lost: Rc<std::cell::Cell<bool>>,
}

impl FocusGuard {
    fn observe(&self, active: bool) {
        if !active {
            self.lost.set(true);
        }
    }

    fn holds(&self, active_now: bool) -> bool {
        active_now && !self.lost.get()
    }
}

/// Types one character and writes its `keystroke` event.
async fn keystroke(
    state: &Rc<RefCell<State>>,
    editor: &Entity<Editor>,
    window: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    state.borrow_mut().presented.clear();
    let (input, key) = window
        .update(cx, |_, window, cx| {
            let before = editor.read(cx).content_key();
            let input = Instant::now();
            let typed = window.dispatch_keystroke(
                Keystroke {
                    modifiers: Modifiers::default(),
                    key: KEYSTROKE.to_owned(),
                    key_char: Some(KEYSTROKE.to_owned()),
                },
                cx,
            );
            let after = editor.read(cx).content_key();
            (typed && after != before).then_some((input, after))
        })
        .map_err(|error| format!("the window is gone: {error}"))?
        .ok_or("the keystroke did not change the text")?;
    let presented = presented_after(state, editor, key, cx).await?;
    let painted = cx
        .update(|cx| editor.read(cx).painted_at)
        .unwrap_or(presented);
    let nanos = |duration: Duration| u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
    state
        .borrow_mut()
        .events
        .write_event(
            "split",
            &[
                ("paint_ns", nanos(painted.saturating_duration_since(input))),
                (
                    "show_ns",
                    nanos(presented.saturating_duration_since(painted)),
                ),
            ],
        )
        .map_err(|error| format!("cannot write an event: {error}"))?;
    state
        .borrow_mut()
        .events
        .keystroke(input, presented)
        .map_err(|error| format!("cannot write an event: {error}"))
}

/// Scrolls one step each frame for `duration`; the presented frames are the
/// `frame` events.
async fn scroll(
    state: &Rc<RefCell<State>>,
    editor: &Entity<Editor>,
    window: AnyWindowHandle,
    duration: Duration,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let first = window
        .update(cx, |_, window, _| window.frames_drawn() + 1)
        .map_err(|error| format!("the window is gone: {error}"))?;
    state.borrow_mut().scroll = Some((first, u64::MAX));
    let start = Instant::now();
    while start.elapsed() < duration {
        let drawn = window
            .update(cx, |_, window, cx| {
                editor.update(cx, |editor, cx| {
                    editor.scroll_round(SCROLL_LINES_PER_FRAME, cx);
                });
                window.frames_drawn()
            })
            .map_err(|error| format!("the window is gone: {error}"))?;
        // The next step waits until that frame was drawn.
        poll(cx, "a scrolled frame", |cx| {
            window
                .update(cx, |_, window, _| window.frames_drawn() > drawn)
                .unwrap_or(false)
                .then_some(())
        })
        .await?;
    }
    // The presentation lags the drawing by a few frames: wait for the last
    // scrolled frame, or the frames would not span the scrolling time.
    let last = window
        .update(cx, |_, window, _| window.frames_drawn())
        .map_err(|error| format!("the window is gone: {error}"))?;
    state.borrow_mut().scroll = Some((first, last));
    poll(cx, "the last scrolled frame", |_| {
        (state.borrow().last_presented >= last).then_some(())
    })
    .await?;
    state.borrow_mut().scroll = None;
    Ok(())
}

/// Opens the fixture and writes the `open` event.
async fn open(
    state: &Rc<RefCell<State>>,
    editor: &Entity<Editor>,
    window: AnyWindowHandle,
    fixture: PathBuf,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    state.borrow_mut().presented.clear();
    let start = Instant::now();
    let buffer = editor::read_file(&fixture)
        .map_err(|error| format!("cannot open {}: {error}", fixture.display()))?;
    let full = Instant::now();
    let key = window
        .update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                editor.show_document(buffer, fixture, window, cx);
                editor.content_key()
            })
        })
        .map_err(|error| format!("the window is gone: {error}"))?;
    let viewport = presented_after(state, editor, key, cx).await?;
    state
        .borrow_mut()
        .events
        .open(start, viewport, full)
        .map_err(|error| format!("cannot write an event: {error}"))
}

/// Waits until a frame that shows the content `key` is presented and returns
/// its presentation time.
async fn presented_after(
    state: &Rc<RefCell<State>>,
    editor: &Entity<Editor>,
    key: (u64, u64),
    cx: &mut AsyncApp,
) -> Result<Instant, String> {
    let mut frame = None;
    poll(cx, "the frame that shows the change", |cx| {
        if frame.is_none() {
            frame = cx.update(|cx| editor.read(cx).frame_showing(key));
        }
        frame.and_then(|frame| state.borrow_mut().take_presented(frame))
    })
    .await
}

/// Calls `check` every [`POLL`] until it gives a value, at most
/// [`PRESENT_TIMEOUT`].
async fn poll<T>(
    cx: &mut AsyncApp,
    what: &str,
    mut check: impl FnMut(&mut AsyncApp) -> Option<T>,
) -> Result<T, String> {
    let start = Instant::now();
    loop {
        if let Some(value) = check(cx) {
            return Ok(value);
        }
        if start.elapsed() > PRESENT_TIMEOUT {
            return Err(format!(
                "{what} was not presented within {} s",
                PRESENT_TIMEOUT.as_secs()
            ));
        }
        cx.background_executor().timer(POLL).await;
    }
}

fn fail(message: &str) -> ! {
    eprintln!("pleat: benchmark: {message}");
    std::process::exit(2);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::path::Path;

    fn present(state: &mut State, frame: u64) {
        state.presented(FramePresented {
            frame,
            presented_at: Instant::now(),
        });
    }

    fn frame_events(path: &Path) -> io::Result<usize> {
        Ok(std::fs::read_to_string(path)?
            .lines()
            .filter(|line| line.starts_with("frame "))
            .count())
    }

    #[test]
    fn a_focus_loss_counts_even_when_the_focus_returns() {
        let guard = FocusGuard::default();
        assert!(guard.holds(true));
        assert!(!guard.holds(false));
        guard.observe(true);
        assert!(guard.holds(true));
        guard.observe(false);
        guard.observe(true);
        assert!(!guard.holds(true));
    }

    #[test]
    fn ready_is_the_first_frame_drawn_after_the_start() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("pleat-bench-ready-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("events");
        let mut state = State {
            events: EventWriter::create(&path, Instant::now())?,
            presented: VecDeque::new(),
            ready: false,
            ready_from: 3,
            scroll: None,
            last_presented: 0,
        };
        present(&mut state, 2); // drawn before the editor had focus
        assert!(!state.ready);
        present(&mut state, 3);
        assert!(state.ready);
        drop(state);
        let text = std::fs::read_to_string(&path)?;
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("ready "))
                .count(),
            1
        );
        Ok(())
    }

    #[test]
    fn scroll_writes_only_scrolled_frames_also_presented_after_it_ends() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("pleat-bench-scroll-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("events");
        let mut state = State {
            events: EventWriter::create(&path, Instant::now())?,
            presented: VecDeque::new(),
            ready: true,
            ready_from: 1,
            scroll: Some((5, u64::MAX)),
            last_presented: 0,
        };
        present(&mut state, 4); // drawn before the scrolling
        present(&mut state, 5);
        present(&mut state, 6);
        state.scroll = Some((5, 8));
        present(&mut state, 7); // drawn while scrolling, presented after
        present(&mut state, 8);
        present(&mut state, 9); // drawn after the scrolling
        assert_eq!(state.last_presented, 9);
        drop(state);
        let frames = frame_events(&path)?;
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(frames, 4);
        Ok(())
    }
}
