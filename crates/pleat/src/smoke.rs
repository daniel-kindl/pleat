//! The in-process smoke driver (plan increment 4a; R-003, AC-003, R-048).
//!
//! When `PLEAT_SMOKE_SCRIPT` names a script, pleat runs its steps on the real
//! platform window, one step per rendered frame, and reports the result on
//! standard error. Key presses and scroll events go through GPUI's own
//! dispatch, the same path as the platform's input events: key bindings,
//! actions and the window's text input handler. `scripts/smoke.sh` runs the
//! suite and checks the saved file.

mod script;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Entity, Keystroke, Modifiers, MouseMoveEvent, PlatformInput, ScrollDelta, ScrollEvent,
    Window, point,
};

use crate::editor::Editor;
pub use script::Step;

/// How long a smoke run may take before the watchdog ends the process.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The result of a smoke run: the checked compositor on success.
pub type Outcome = Rc<RefCell<Option<Result<String, String>>>>;

/// Reads and parses a smoke script.
pub fn load(path: &Path) -> Result<Vec<Step>, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    script::parse(&source).map_err(|error| format!("{}: {error}", path.display()))
}

/// Ends the process with status 3 if the run takes longer than [`TIMEOUT`],
/// so a hung window fails the suite instead of blocking it.
pub fn start_watchdog() {
    std::thread::spawn(|| {
        std::thread::sleep(TIMEOUT);
        eprintln!("smoke: FAIL: timed out after {} s", TIMEOUT.as_secs());
        std::process::exit(3);
    });
}

/// Runs `steps` on `window`, one per frame, starting after the next frame.
pub fn start(steps: Vec<Step>, editor: Entity<Editor>, outcome: Outcome, window: &Window) {
    let run = Rc::new(Run {
        steps,
        editor,
        outcome,
        compositor: RefCell::new(None),
    });
    schedule(run, 0, window);
}

struct Run {
    steps: Vec<Step>,
    editor: Entity<Editor>,
    outcome: Outcome,
    compositor: RefCell<Option<String>>,
}

fn schedule(run: Rc<Run>, index: usize, window: &Window) {
    window.on_next_frame(move |window, cx| {
        let Some(step) = run.steps.get(index) else {
            return;
        };
        match perform(&run, step, window, cx) {
            Ok(()) if *step == Step::Close => {
                let compositor = run
                    .compositor
                    .borrow()
                    .clone()
                    .unwrap_or_else(|| "compositor not checked".to_owned());
                *run.outcome.borrow_mut() = Some(Ok(compositor));
            }
            Ok(()) => schedule(Rc::clone(&run), index + 1, window),
            Err(message) => {
                *run.outcome.borrow_mut() =
                    Some(Err(format!("step {} ({step}): {message}", index + 1)));
                cx.quit();
            }
        }
    });
}

fn perform(run: &Run, step: &Step, window: &mut Window, cx: &mut App) -> Result<(), String> {
    match step {
        Step::Compositor(expected) => {
            let actual = compositor_name(cx);
            if actual != expected {
                return Err(format!("GPUI runs on {actual:?}"));
            }
            *run.compositor.borrow_mut() = Some(actual.to_owned());
        }
        Step::Type(text) => {
            for character in text.chars() {
                let typed = character.to_string();
                let keystroke = Keystroke {
                    modifiers: Modifiers::default(),
                    key: typed.clone(),
                    key_char: Some(typed),
                };
                if !window.dispatch_keystroke(keystroke, cx) {
                    return Err(format!("{character:?} reached no input handler"));
                }
            }
        }
        Step::Key(source) => {
            let keystroke = Keystroke::parse_with_os(source, cx.platform_info().os)
                .map_err(|error| format!("bad keystroke: {error}"))?;
            if !window.dispatch_keystroke(keystroke, cx) {
                return Err("no key binding handled it".to_owned());
            }
        }
        Step::Scroll(lines) => {
            let bounds = run
                .editor
                .read(cx)
                .text_bounds()
                .ok_or("the text is not laid out yet")?;
            let position = bounds.center();
            // Scroll targets the element under the mouse, so move it there.
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
            #[expect(
                clippy::cast_precision_loss,
                reason = "a script scrolls by a few hundred lines at most"
            )]
            let delta = -(*lines as f32);
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Lines(point(0., delta)),
                    ..ScrollEvent::default()
                }),
                cx,
            );
        }
        Step::ExpectTopLine(expected) => {
            let actual = run
                .editor
                .read(cx)
                .painted_top_line()
                .ok_or("no line was drawn")?;
            if actual != *expected {
                return Err(format!("the top line drawn is {actual}"));
            }
        }
        Step::ExpectCaretVisible => {
            if !run.editor.read(cx).caret_drawn_inside() {
                return Err("the caret was not drawn inside the text".to_owned());
            }
        }
        Step::Close => window.remove_window(),
    }
    Ok(())
}

/// The name of the window system backend. GPUI names none on Windows.
fn compositor_name(cx: &App) -> &'static str {
    match cx.compositor_name() {
        "" if cfg!(target_os = "windows") => "Windows",
        name => name,
    }
}
