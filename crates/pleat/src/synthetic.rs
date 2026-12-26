//! A renderer that is slow on purpose, for the smoke driver and the
//! benchmark (AC-036): it begins again with each edit, and what it renders
//! is the text itself. Pleat never runs it for a user.

use std::cell::RefCell;
use std::hint::spin_loop;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, Entity, Subscription, Task};
use pleat_kernel::TextStorage;

use crate::editor::Editor;

/// How long the job of AC-036 takes.
pub const SLOW: Duration = Duration::from_millis(500);

/// Whether an edit cancels the job for the text before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Older {
    Cancelled,
    /// They all end, so only their revision tells that they are stale.
    Kept,
}

/// The renderer of one document. It ends when this is dropped.
pub struct Rendering {
    state: Rc<RefCell<State>>,
    _edits: Subscription,
}

#[derive(Default)]
struct State {
    /// The content that the last job is for.
    key: Option<(u64, u64)>,
    jobs: Vec<Task<()>>,
    /// The last result that was shown.
    shown: Option<String>,
    /// Whether one was shown for another text than the document had.
    stale: bool,
}

impl Rendering {
    /// Begins to render `editor`, with jobs that take `time`.
    pub fn start(editor: &Entity<Editor>, time: Duration, older: Older, cx: &mut App) -> Self {
        let state = Rc::new(RefCell::new(State::default()));
        render(&state, editor, time, older, cx);
        let shared = Rc::clone(&state);
        let edits = cx.observe(editor, move |editor, cx| {
            render(&shared, &editor, time, older, cx);
        });
        Self {
            state,
            _edits: edits,
        }
    }

    /// Whether the text that `editor` has now was rendered.
    ///
    /// # Errors
    ///
    /// A stale result was shown at some time.
    pub fn is_done(&self, editor: &Editor) -> Result<bool, String> {
        let state = self.state.borrow();
        if state.stale {
            return Err("a result for an older text was shown".to_owned());
        }
        Ok(state.shown.as_deref() == Some(&editor.text()))
    }
}

/// Starts a job if the text is another one than the last job is for.
fn render(
    state: &Rc<RefCell<State>>,
    editor: &Entity<Editor>,
    time: Duration,
    older: Older,
    cx: &mut App,
) {
    let key = editor.read(cx).content_key();
    if state.borrow_mut().key.replace(key) == Some(key) {
        return;
    }
    let shared = Rc::clone(state);
    let job = editor.update(cx, |editor, cx| {
        editor.compute(
            move |text, cancel| {
                let begin = Instant::now();
                // As a renderer does, this keeps its processor busy.
                while begin.elapsed() < time && !cancel.is_cancelled() {
                    spin_loop();
                }
                let mut rendered = String::new();
                text.write_to(&mut rendered);
                rendered
            },
            move |editor, rendered, _| {
                let mut state = shared.borrow_mut();
                state.stale |= rendered != editor.text();
                state.shown = Some(rendered);
            },
            cx,
        )
    });
    let mut state = state.borrow_mut();
    if older == Older::Cancelled {
        state.jobs.clear();
    }
    state.jobs.push(job);
}
