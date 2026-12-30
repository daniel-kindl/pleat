//! The in-process smoke driver (plan increment 4a; R-003, AC-003, R-048).
//!
//! When `PLEAT_SMOKE_SCRIPT` names a script, pleat runs its steps on the real
//! platform window, one step per rendered frame, and reports the result on
//! standard error. Key presses and scroll events go through GPUI's own
//! dispatch, the same path as the platform's input events: key bindings,
//! actions and the window's text input handler. `scripts/smoke.sh` runs the
//! suite and checks the saved file.

mod script;
mod tabs;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Entity, EntityInputHandler, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Rgba, ScrollDelta, ScrollEvent,
    Size, Window, WindowHandle, point, px, size,
};

use pleat_plugins::Color;

use crate::editor::{Editor, PaintedText, Shell};
use crate::synthetic::{Older, Rendering};
pub use script::Step;
use tabs::TabStep;

/// How long a smoke run may take before the watchdog ends the process.
const TIMEOUT: Duration = Duration::from_secs(120);

/// How long a `wait-for-panel` or `wait-for-view` step waits: longer than the decoder of an
/// image may take.
const PANEL_TIMEOUT: Duration = Duration::from_secs(30);

/// What the run does now, for the watchdog.
static STEP: Mutex<String> = Mutex::new(String::new());

/// The result of a smoke run: the checked compositor on success.
pub type Outcome = Rc<RefCell<Option<Result<String, String>>>>;

/// Begins a smoke run, if the environment names a script: its steps.
pub fn begin() -> Result<Option<Vec<Step>>, String> {
    let Some(script) = std::env::var_os("PLEAT_SMOKE_SCRIPT") else {
        return Ok(None);
    };
    let steps = load(script.as_ref())?;
    if steps.first() == Some(&Step::Crash) {
        crash();
    }
    start_watchdog();
    Ok(Some(steps))
}

/// Reads and parses a smoke script.
fn load(path: &Path) -> Result<Vec<Step>, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    script::parse(&source).map_err(|error| format!("{}: {error}", path.display()))
}

/// Ends the process with status 3 if the run takes longer than [`TIMEOUT`],
/// so a hung window fails the suite instead of blocking it.
fn start_watchdog() {
    std::thread::spawn(|| {
        std::thread::sleep(TIMEOUT);
        let step = STEP.lock().unwrap_or_else(PoisonError::into_inner);
        let seconds = TIMEOUT.as_secs();
        eprintln!("smoke: FAIL: timed out after {seconds} s at {step}");
        std::process::exit(3);
    });
}

/// Runs `steps` on `window`, one per frame, starting after the next frame.
pub fn start(steps: Vec<Step>, shell: Entity<Shell>, outcome: Outcome, window: &Window) {
    let run = Rc::new(Run {
        steps,
        shell,
        outcome,
        compositor: Rc::default(),
        carets: RefCell::new(HashMap::new()),
        resizing: RefCell::new(None),
        clicks_before: RefCell::new(None),
        waiting: RefCell::new(None),
        rendering: RefCell::new(None),
    });
    schedule(run, 0, window);
}

struct Run {
    steps: Vec<Step>,
    shell: Entity<Shell>,
    outcome: Outcome,
    compositor: Rc<RefCell<Option<String>>>,
    /// Where the `caret` steps saw the caret drawn, by name.
    carets: RefCell<HashMap<String, Bounds<Pixels>>>,
    /// The size a `resize` step waits for, and the editor's paint count
    /// when it asked for it.
    resizing: RefCell<Option<(Size<Pixels>, u64)>>,
    /// The editor's mouse press and release counts when a `wait-for-click`
    /// step started.
    clicks_before: RefCell<Option<(u64, u64)>>,
    /// When a `wait`, `wait-for-panel` or `wait-for-view` step ends, or the checkpoint count when a
    /// `wait-for-checkpoint` step started.
    waiting: RefCell<Option<Waiting>>,
    /// The slow renderer, since a `render` or `render-all` step.
    rendering: RefCell<Option<Rendering>>,
}

impl Run {
    /// The document that the window shows now.
    fn editor(&self, cx: &App) -> Entity<Editor> {
        self.shell.read(cx).editor().clone()
    }
}

#[derive(Clone, Copy)]
enum Waiting {
    Until(Instant),
    CheckpointsAbove(u64),
}

/// What the driver does after a step.
enum Flow {
    /// Go on with the next step on the next frame.
    Next,
    /// Run the same step again on the next frame.
    Again,
}

fn schedule(run: Rc<Run>, index: usize, window: &Window) {
    window.on_next_frame(move |window, cx| {
        // A failure in another window ended the run.
        if run.outcome.borrow().is_some() {
            return;
        }
        let Some(step) = run.steps.get(index) else {
            return;
        };
        *STEP.lock().unwrap_or_else(PoisonError::into_inner) =
            format!("step {} ({step})", index + 1);
        if run.steps.get(index + 1) == Some(&Step::ExpectClosed) {
            pass_at_the_end(&run, cx);
        }
        match perform(&run, step, window, cx) {
            Ok(Flow::Next) if matches!(step, Step::Close | Step::Quit) => {
                pass(&run.outcome, &run.compositor);
            }
            Ok(Flow::Next) => schedule(Rc::clone(&run), index + 1, window),
            Ok(Flow::Again) => {
                window.refresh();
                schedule(Rc::clone(&run), index, window);
            }
            Err(message) => fail(
                &run.outcome,
                format!("step {} ({step}): {message}", index + 1),
                cx,
            ),
        }
    });
}

fn pass(outcome: &Outcome, compositor: &RefCell<Option<String>>) {
    let compositor = compositor.borrow().clone();
    let compositor = compositor.unwrap_or_else(|| "compositor not checked".to_owned());
    *outcome.borrow_mut() = Some(Ok(compositor));
}

/// The run passes when the last window closes, which then has no frame for a step.
fn pass_at_the_end(run: &Run, cx: &App) {
    // Not the run itself: it would keep the window's view alive, whose end the
    // session follows.
    let (outcome, compositor) = (Rc::clone(&run.outcome), Rc::clone(&run.compositor));
    cx.on_window_closed(move |cx, _| {
        if cx.windows().is_empty() && outcome.borrow().is_none() {
            pass(&outcome, &compositor);
        }
    })
    .detach();
}

/// A text that only the smoke driver reads. The lint of the texts for the user
/// (`crates/pleat-strings/src/lint.rs`) leaves it out.
pub fn note(text: impl Into<String>) -> String {
    text.into()
}

/// Ends the process as a crash does. A script whose first step is `crash`
/// does it before the window opens.
fn crash() -> ! {
    eprintln!("smoke: crashing on purpose");
    std::process::abort();
}

/// Ends the run with `message`.
fn fail(outcome: &Outcome, message: String, cx: &App) {
    *outcome.borrow_mut() = Some(Err(message));
    cx.quit();
}

/// Opens `path` inside the open file's folder, so the step never touches a
/// file elsewhere.
fn open_beside(run: &Run, path: &str, window: &mut Window, cx: &mut App) {
    run.shell.update(cx, |shell, cx| {
        let path = beside(shell.editor().read(cx), path);
        shell.open_path(path, window, cx);
    });
}

/// `path` in the open file's folder.
fn beside(editor: &Editor, path: &str) -> PathBuf {
    let folder = editor.path().and_then(Path::parent);
    folder.map_or_else(|| PathBuf::from(path), |folder| folder.join(path))
}

/// Checks the first line drawn at the top of the text.
fn expect_top_line(run: &Run, expected: usize, cx: &App) -> Result<(), String> {
    let actual = run
        .editor(cx)
        .read(cx)
        .painted_top_line()
        .ok_or("no line was drawn")?;
    if actual == expected {
        Ok(())
    } else {
        Err(format!("the top line drawn is {actual}"))
    }
}

/// Checks the status line or whether the text changed.
fn expect_document_state(run: &Run, step: &Step, cx: &App) -> Result<(), String> {
    let editor = run.editor(cx).read(cx);
    let status = editor.status(cx);
    let passed = match step {
        Step::ExpectStatus(text) => status.contains(text.as_str()),
        Step::ExpectStatusNot(text) => !status.contains(text.as_str()),
        Step::ExpectBanner(text) => {
            let banners = editor.drawn_banner_text(cx)?;
            if !banners.contains(text.as_str()) {
                return Err(format!("the banners are {banners:?}"));
            }
            true
        }
        Step::ExpectBannerNot(text) => {
            let banners = editor.drawn_banner_text(cx)?;
            if banners.contains(text.as_str()) {
                return Err(format!("the banners are {banners:?}"));
            }
            true
        }
        Step::ExpectPath(name) => editor.status_path().ends_with(name.as_str()),
        Step::ExpectUnmodified => !editor.is_modified(),
        Step::ExpectModified => editor.is_modified(),
        Step::ExpectStart(text) => editor.text_starts_with(text),
        Step::ExpectText(line) => editor.has_line(line),
        Step::ExpectTextNot(text) => !editor.has_text(text),
        _ => true,
    };
    if passed {
        Ok(())
    } else if *step == Step::ExpectUnmodified {
        Err("the text changed".to_owned())
    } else if *step == Step::ExpectModified {
        Err("the text is unchanged".to_owned())
    } else if let Step::ExpectStart(_) = step {
        Err("the text starts otherwise".to_owned())
    } else if let Step::ExpectText(_) | Step::ExpectTextNot(_) = step {
        Err("the text is another one".to_owned())
    } else if let Step::ExpectPath(_) = step {
        Err(format!("the path is {}", editor.status_path()))
    } else {
        Err(format!("the status line is {status:?}"))
    }
}

fn expect_selection(run: &Run, step: &Step, cx: &App) -> Result<(), String> {
    match step {
        Step::ExpectSelection(anchor, head) => {
            let actual = run.editor(cx).read(cx).selection();
            if actual != (*anchor, *head) {
                return Err(format!(
                    "the selection is anchor {}, head {}",
                    actual.0, actual.1
                ));
            }
        }
        Step::ExpectSelectionPieces(expected) => {
            let actual = run.editor(cx).read(cx).painted_selection_pieces();
            if actual != *expected {
                return Err(format!("the selection was drawn as {actual} pieces"));
            }
        }
        _ => unreachable!("{step} is not about the selection"),
    }
    Ok(())
}

/// The steps about what plugins show.
fn perform_plugin_step(
    run: &Run,
    step: &Step,
    window: &mut Window,
    cx: &mut App,
) -> Result<Flow, String> {
    match step {
        Step::ExpectButton(_) | Step::ExpectNoButton => expect_button(run, step, window, cx)?,
        Step::WaitForButton(_) => return wait_for(run, expect_button(run, step, window, cx)),
        Step::ClickPanel(text) => {
            let panels = run.editor(cx).read(cx).painted_panels(cx);
            let mut painted = panels.iter().flat_map(|panel| &panel.1);
            let shown = painted.find(|shown| shown.text == text.as_str());
            let place = shown.ok_or("the panel does not show it")?.bounds.center();
            click_at(place, window, cx);
        }
        Step::WaitForPanel(_) => return wait_for(run, expect_panel(run, step, window, cx)),
        Step::ExpectView(_) | Step::ExpectNoView => expect_view(run, step, cx)?,
        Step::WaitForView(_) => return wait_for(run, expect_view(run, step, cx)),
        Step::ExpectViewWork(most) => {
            let work = run
                .editor(cx)
                .update(cx, |editor, cx| editor.take_view_work(cx));
            let (trees, screens) = work.ok_or("no view with parts")?;
            if u64::try_from(trees).is_ok_and(|trees| trees > *most) || screens > 3. {
                return Err(format!(
                    "it drew {trees} parts and laid out {screens} screens"
                ));
            }
        }
        _ => expect_panel(run, step, window, cx)?,
    }
    Ok(Flow::Next)
}

fn perform(run: &Run, step: &Step, window: &mut Window, cx: &mut App) -> Result<Flow, String> {
    match step {
        Step::Compositor(expected) => {
            let actual = compositor_name(cx);
            if actual != expected {
                return Err(format!("GPUI runs on {actual:?}"));
            }
            *run.compositor.borrow_mut() = Some(actual.to_owned());
        }
        Step::Type(text) => type_text(text, window, cx)?,
        Step::Key(source) => press(source, window, cx)?
            .then_some(())
            .ok_or("no key binding handled it")?,
        Step::Scroll(lines) => scroll(run, *lines, window, cx)?,
        Step::ExpectTopLine(expected) => expect_top_line(run, *expected, cx)?,
        Step::Caret(_)
        | Step::ExpectCaretVisible
        | Step::ExpectLeft(..)
        | Step::ExpectSame(..)
        | Step::ExpectCaretAtRightEdge
        | Step::Click(_) => perform_caret_step(run, step, window, cx)?,
        Step::ExpectSelection(..) | Step::ExpectSelectionPieces(_) => {
            expect_selection(run, step, cx)?;
        }
        Step::Resize(width, height) => return Ok(resize(run, *width, *height, window, cx)),
        Step::Compose(text) => compose(run, text, window, cx),
        Step::WaitForClick => return Ok(wait_for_click(run, cx)),
        Step::Commit | Step::Cancel => end_composition(run, step, window, cx),
        Step::Tab(step) => return perform_tab_step(run, step, window, cx),
        Step::Open(path) => open_beside(run, path, window, cx),
        Step::ExpectStatus(_)
        | Step::ExpectStatusNot(_)
        | Step::ExpectBanner(_)
        | Step::ExpectBannerNot(_)
        | Step::ExpectPath(_)
        | Step::ExpectUnmodified
        | Step::ExpectModified
        | Step::ExpectStart(_)
        | Step::ExpectText(_)
        | Step::ExpectTextNot(_) => {
            expect_document_state(run, step, cx)?;
        }
        Step::Wait(_)
        | Step::WaitForCheckpoint
        | Step::ExpectCheckpoints(_)
        | Step::Blur
        | Step::SlowClose(_)
        | Step::Crash
        | Step::Panic => return perform_recovery_step(run, step, window, cx),
        Step::WriteFile(_)
        | Step::DeleteFile
        | Step::WaitForStatus(_)
        | Step::WaitForBanner(_)
        | Step::WaitForStart(_)
        | Step::WaitForStatusNot(_)
        | Step::ExpectWindows(_) => {
            return perform_file_step(run, step, cx);
        }
        Step::WaitForWindows(_)
        | Step::ExpectWindow(_)
        | Step::WaitForOtherFrame
        | Step::ExpectOtherStart(_)
        | Step::ExpectOtherTabs(_)
        | Step::WaitForOtherStatus(_)
        | Step::TypeOther(_)
        | Step::KeyOther(_)
        | Step::SaveAs(_)
        | Step::Run(_)
        | Step::ExpectUnbound(_)
        | Step::ExpectPalette(_)
        | Step::ExpectPaletteNot(_)
        | Step::ExpectPaletteKeys(_)
        | Step::ExpectColor(_)
        | Step::ExpectPanelColor(_)
        | Step::WaitForColor(_)
        | Step::ExpectAskedInView
        | Step::ExpectMarkedPieces(_)
        | Step::ExpectNoPalette
        | Step::Signal(_) => {
            return perform_window_step(run, step, window, cx);
        }
        Step::ExpectPanel(_)
        | Step::ExpectPanels(_)
        | Step::ExpectNoPanel
        | Step::WaitForPanel(_)
        | Step::ExpectButton(_)
        | Step::WaitForButton(_)
        | Step::ExpectNoButton
        | Step::ClickPanel(_)
        | Step::ExpectView(_)
        | Step::ExpectViewWork(_)
        | Step::ExpectNoView
        | Step::WaitForView(_) => return perform_plugin_step(run, step, window, cx),
        Step::Render(_) | Step::RenderAll(_) | Step::WaitForRender => {
            return render(run, step, cx);
        }
        Step::Close => close_all(window, cx)?,
        Step::ExpectClosed => return expect_closed(run),
        // With the windows open, as when a Windows session ends.
        Step::Quit => cx.quit(),
    }
    Ok(Flow::Next)
}

/// What an input method does: it composes `text`.
fn compose(run: &Run, text: &str, window: &mut Window, cx: &mut App) {
    run.editor(cx).update(cx, |editor, cx| {
        editor.replace_and_mark_text_in_range(None, text, None, window, cx);
    });
}

/// The input method is done. Where it cancels, GPUI replaces the composed text
/// with none.
fn end_composition(run: &Run, step: &Step, window: &mut Window, cx: &mut App) {
    run.editor(cx).update(cx, |editor, cx| match step {
        Step::Cancel => editor.replace_text_in_range(None, "", window, cx),
        _ => editor.unmark_text(window, cx),
    });
}

fn perform_tab_step(
    run: &Run,
    step: &TabStep,
    window: &mut Window,
    cx: &mut App,
) -> Result<Flow, String> {
    let result = step.perform(&run.shell, window, cx);
    match step {
        TabStep::WaitForFolders(_) => wait_for(run, result),
        _ => result.map(|()| Flow::Next),
    }
}

/// Starts the slow renderer on the shown document, or waits for it.
fn render(run: &Run, step: &Step, cx: &mut App) -> Result<Flow, String> {
    let editor = run.editor(cx);
    let (time, older) = match step {
        Step::Render(time) => (*time, Older::Cancelled),
        Step::RenderAll(time) => (*time, Older::Kept),
        _ => {
            let rendering = run.rendering.borrow();
            let rendering = rendering.as_ref().ok_or("nothing renders")?;
            let done = rendering.is_done(editor.read(cx))?;
            return Ok(if done { Flow::Next } else { Flow::Again });
        }
    };
    let rendering = Rendering::start(&editor, Duration::from_millis(time), older, cx);
    *run.rendering.borrow_mut() = Some(rendering);
    Ok(Flow::Next)
}

/// Presses and releases the left mouse button.
fn click_at(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..MouseDownEvent::default()
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..MouseUpEvent::default()
        }),
        cx,
    );
}

/// Presses a key, and says whether something handled it.
fn press(source: &str, window: &mut Window, cx: &mut App) -> Result<bool, String> {
    let keystroke = Keystroke::parse_with_os(source, cx.platform_info().os)
        .map_err(|error| format!("bad keystroke: {error}"))?;
    Ok(window.dispatch_keystroke(keystroke, cx))
}

/// Checks what the palette lists, or that it is closed.
fn expect_palette(run: &Run, step: &Step, cx: &App) -> Result<(), String> {
    let palette = run.editor(cx).read(cx).palette();
    let Some((titles, selected)) = palette.map(|palette| palette.read(cx).listed()) else {
        return match step {
            Step::ExpectNoPalette => Ok(()),
            _ => Err("the palette is closed".to_owned()),
        };
    };
    let passed = match step {
        Step::ExpectPalette(expected) if expected.contains(" | ") => {
            titles.join(" | ") == *expected
        }
        Step::ExpectPalette(expected) => titles.get(selected) == Some(expected),
        Step::ExpectPaletteNot(text) => !titles.iter().any(|title| title.contains(text.as_str())),
        _ => false,
    };
    if passed {
        Ok(())
    } else {
        Err(format!(
            "the palette lists {titles:?} and line {selected} is selected"
        ))
    }
}

/// Checks which button of a panel the keyboard is on.
fn expect_button(run: &Run, step: &Step, window: &Window, cx: &App) -> Result<(), String> {
    let expected = match step {
        Step::ExpectButton(text) | Step::WaitForButton(text) => Some(text),
        _ => None,
    };
    let chosen = run.editor(cx).read(cx).chosen_button(window, cx);
    if chosen.as_ref() == expected {
        Ok(())
    } else {
        Err(format!("the keyboard is on the button {chosen:?}"))
    }
}

/// Checks what the last frame painted of a plugin's panel: one text of it, or
/// several that follow each other, with ` | ` between them; or that it is gone. The
/// panels are in the right half of the window, with equal heights and each below the one
/// before it, and the text of the last pane beside them; or on the left of the first
/// pane.
fn expect_panel(run: &Run, step: &Step, window: &Window, cx: &App) -> Result<(), String> {
    let editor = run.editor(cx).read(cx);
    let shell = run.shell.read(cx);
    let last = shell.labels().1.panes() - 1;
    let text = shell
        .drawn_text(last, cx)
        .ok_or("the text is not laid out yet")?;
    let first = shell.drawn_text(0, cx).unwrap_or(text);
    let width = window.viewport_size().width;
    let panels = editor.painted_panels(cx);
    match step {
        Step::ExpectPanels(titles) => expect_titles(&panels, titles),
        Step::ExpectPanel(_) | Step::WaitForPanel(_) if panels.is_empty() => {
            Err("there is no panel".to_owned())
        }
        Step::ExpectPanel(expected) | Step::WaitForPanel(expected) => {
            for pair in panels.windows(2) {
                let (above, below) = (pair[0].0, pair[1].0);
                if above.left() != below.left() {
                    // One on each side.
                    continue;
                }
                let differ = (above.size.height - below.size.height).abs() > px(2.);
                if differ || (below.top() - above.bottom()).abs() > px(2.) {
                    return Err(format!("the panels are at {above:?} and {below:?}"));
                }
            }
            for (place, painted) in &panels {
                let is_inside = |shown: &PaintedText| {
                    shown.bounds.top() < place.bottom() && shown.bounds.bottom() > place.top()
                };
                if let Some(shown) = painted.iter().find(|shown| !is_inside(shown)) {
                    return Err(format!("{shown:?} is not in its panel at {place:?}"));
                }
            }
            let painted: Vec<_> = panels.into_iter().flat_map(|panel| panel.1).collect();
            let part = find_texts(expected, &painted)?;
            for PaintedText {
                text: shown,
                bounds,
                ..
            } in part
            {
                if bounds.right() <= first.left() {
                    continue;
                }
                if bounds.left() < text.right() || bounds.right() > width {
                    return Err(format!("{shown:?} is at {bounds:?}, the text at {text:?}"));
                }
                if bounds.left() < width * 0.5 {
                    return Err(format!("{shown:?} is at {bounds:?} of {width:?}"));
                }
            }
            Ok(())
        }
        _ if !panels.is_empty() => Err("there is a panel".to_owned()),
        // The text has the whole width but its margins.
        _ if text.right() + px(8.) >= width => Ok(()),
        _ => Err(format!("the text ends at {:?} of {width:?}", text.right())),
    }
}

/// Checks which panels are open, by their titles from the top.
fn expect_titles(
    panels: &[(Bounds<Pixels>, Vec<PaintedText>)],
    titles: &str,
) -> Result<(), String> {
    let first = panels.iter().filter_map(|(_, painted)| painted.first());
    let open: Vec<_> = first.map(|title| title.text.as_ref()).collect();
    if open.join(" | ") == titles {
        Ok(())
    } else {
        Err(format!("the panels are {open:?}"))
    }
}

/// The texts that follow each other in `expected`, with ` | ` between them.
fn find_texts<'a>(expected: &str, painted: &'a [PaintedText]) -> Result<&'a [PaintedText], String> {
    let expected: Vec<_> = expected.split(" | ").collect();
    let mut parts = painted.windows(expected.len());
    let part = parts.find(|part| {
        let mut both = part.iter().zip(&expected);
        both.all(|(shown, expected)| is_shown(expected, &shown.text))
    });
    part.ok_or_else(|| {
        let texts: Vec<_> = painted.iter().map(|shown| &shown.text).collect();
        format!("it shows {texts:?}")
    })
}

/// Checks what the last frame painted of the view of a renderer, or that the
/// document has none.
fn expect_view(run: &Run, step: &Step, cx: &App) -> Result<(), String> {
    let editor = run.editor(cx).read(cx);
    let text = editor.text_bounds().ok_or("the text is not laid out yet")?;
    let expected = match step {
        Step::ExpectView(expected) | Step::WaitForView(expected) => expected,
        _ if editor.painted_view(cx).is_none() => return Ok(()),
        _ => return Err("there is a view".to_owned()),
    };
    let (mode, expected) = expected.split_once(' ').ok_or("no text")?;
    let (place, painted) = editor.painted_view(cx).ok_or("there is no view")?;
    let part = find_texts(expected, &painted)?;
    let is_in_place = match mode {
        "split" => {
            let widths = text.size.width + px(16.) - place.size.width;
            place.left() >= text.right() && widths.abs() <= px(2.)
        }
        "preview" => place.left() <= text.left() && place.right() >= text.right(),
        _ => return Err(format!("no mode {mode:?}")),
    };
    if !is_in_place {
        return Err(format!("the view is at {place:?}, the text at {text:?}"));
    }
    let is_inside = |bounds: Bounds<Pixels>| {
        bounds.left() >= place.left() && bounds.right() <= place.right() + px(1.)
    };
    match part.iter().find(|shown| !is_inside(shown.bounds)) {
        Some(shown) => Err(format!("{shown:?} is not in the view at {place:?}")),
        None => Ok(()),
    }
}

/// Checks a color against one such as `#e0a458`. Each part may differ by one:
/// GPUI turns the color of a text into another color space and back.
fn is_color(color: Rgba, expected: &str) -> Result<(), String> {
    let expected = Color::parse(expected).ok_or("no color")?;
    let Color {
        red,
        green,
        blue,
        alpha,
    } = expected;
    let shown = u32::from(color).to_be_bytes();
    let mut parts = shown.iter().zip([red, green, blue, alpha]);
    if parts.all(|(shown, expected)| shown.abs_diff(expected) <= 1) {
        Ok(())
    } else {
        Err(format!("it has #{:08x}", u32::from(color)))
    }
}

/// Whether a panel's text is the expected one. The size of an image, as in
/// `a.png 40x20`, may differ by one each way: the window moves the edges to
/// whole pixels of the display, which are less than one here.
fn is_shown(expected: &str, shown: &str) -> bool {
    fn image(text: &str) -> Option<(&str, u32, u32)> {
        let (path, size) = text.rsplit_once(' ')?;
        let (width, height) = size.split_once('x')?;
        Some((path, width.parse().ok()?, height.parse().ok()?))
    }
    if expected == shown {
        return true;
    }
    let (Some(expected), Some(shown)) = (image(expected), image(shown)) else {
        return false;
    };
    expected.0 == shown.0 && expected.1.abs_diff(shown.1) <= 1 && expected.2.abs_diff(shown.2) <= 1
}

/// Runs the step again until its `result` is good. The images of a panel come
/// later than the panel (plan increment 11c3), and the tree of a view later
/// than the view.
fn wait_for(run: &Run, result: Result<(), String>) -> Result<Flow, String> {
    let mut waiting = run.waiting.borrow_mut();
    let end = Waiting::Until(Instant::now() + PANEL_TIMEOUT);
    match (result, *waiting.get_or_insert(end)) {
        (Ok(()), _) => {
            *waiting = None;
            Ok(Flow::Next)
        }
        // It says what is there, which the watchdog cannot.
        (Err(message), Waiting::Until(end)) if Instant::now() >= end => Err(message),
        (Err(_), _) => Ok(Flow::Again),
    }
}

/// The steps of the recovery checkpoints (plan increment 8d).
fn perform_recovery_step(
    run: &Run,
    step: &Step,
    window: &mut Window,
    cx: &mut App,
) -> Result<Flow, String> {
    match step {
        Step::ExpectCheckpoints(expected) => {
            let actual = run.editor(cx).read(cx).checkpoints_written();
            if actual != *expected {
                return Err(format!("{actual} checkpoints were written"));
            }
        }
        Step::Blur => window.blur(cx),
        Step::SlowClose(milliseconds) => run
            .editor(cx)
            .read(cx)
            .hold_recovery(Duration::from_millis(*milliseconds)),
        Step::Crash => crash(),
        Step::Panic => {
            let text = run.editor(cx).read(cx).text();
            eprintln!("smoke: crashing on purpose");
            panic!("the document has {text}");
        }
        _ => return Ok(wait(run, step, cx)),
    }
    Ok(Flow::Next)
}

/// Presses a key for each character of `text`.
fn type_text(text: &str, window: &mut Window, cx: &mut App) -> Result<(), String> {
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
    Ok(())
}

/// The one window besides `window`, such as the Compare window.
fn other_window(window: &Window, cx: &App) -> Result<WindowHandle<Shell>, String> {
    let others: Vec<_> = cx
        .windows()
        .into_iter()
        .filter(|&handle| handle != window.window_handle())
        .filter_map(|handle| handle.downcast::<Shell>())
        .collect();
    match others.as_slice() {
        [other] => Ok(*other),
        _ => Err(format!("{} other windows are open", others.len())),
    }
}

/// The editor of the one window besides `window`.
fn other_editor<'a>(window: &Window, cx: &'a App) -> Result<&'a Editor, String> {
    let shell = other_window(window, cx)?
        .read(cx)
        .map_err(|error| format!("cannot read the other window: {error:#}"))?;
    Ok(shell.editor().read(cx))
}

/// Types or presses a key in the one window besides `window`.
fn act_in_other(run: &Run, step: &Step, window: &Window, cx: &mut App) -> Result<(), String> {
    let step = step.clone();
    let outcome = Rc::clone(&run.outcome);
    let deferred = other_window(window, cx)?.update(cx, |_, window, cx| {
        // The window draws the editor, so it cannot be held here.
        window.defer(cx, move |window, cx| {
            let done = match &step {
                Step::TypeOther(text) => type_text(text, window, cx),
                Step::KeyOther(source) => press(source, window, cx).and_then(|handled| {
                    let missing = || "no key binding handled it".to_owned();
                    handled.then_some(()).ok_or_else(missing)
                }),
                _ => unreachable!("not a step of the other window: {step}"),
            };
            if let Err(error) = done {
                fail(&outcome, format!("step {step}: {error}"), cx);
            }
        });
    });
    deferred.map_err(|error| format!("cannot reach the other window: {error:#}"))
}

/// Waits for one real click on the text: a press and its release.
fn wait_for_click(run: &Run, cx: &App) -> Flow {
    let (downs, ups) = run.editor(cx).read(cx).mouse_clicks();
    let mut before = run.clicks_before.borrow_mut();
    match *before {
        None => {
            // scripts/smoke.sh clicks once when it reads this line.
            eprintln!("smoke: waiting for a click");
            *before = Some((downs, ups));
            Flow::Again
        }
        // A press and its release, so no drag goes on later.
        Some((down, up)) if downs == down || ups == up => Flow::Again,
        Some(_) => {
            *before = None;
            Flow::Next
        }
    }
}

/// Closes `window` and every other window, such as a Compare window: the
/// app ends with its last window. The others go first.
fn close_all(window: &mut Window, cx: &mut App) -> Result<(), String> {
    let main = window.window_handle();
    for other in cx.windows() {
        if other != main {
            other
                .update(cx, |_, window, _| window.remove_window())
                .map_err(|error| format!("cannot close a window: {error:#}"))?;
        }
    }
    window.remove_window();
    Ok(())
}

/// Waits a moment for the window to close: [`pass_at_the_end`] ends the run then.
fn expect_closed(run: &Run) -> Result<Flow, String> {
    let mut waiting = run.waiting.borrow_mut();
    let end = Waiting::Until(Instant::now() + PANEL_TIMEOUT);
    match *waiting.get_or_insert(end) {
        Waiting::Until(end) if Instant::now() >= end => Err("the window is open".to_owned()),
        _ => Ok(Flow::Again),
    }
}

/// The steps of external changes (plan increment 8e): another program
/// writes or deletes the open file, and what the window then shows.
fn perform_file_step(run: &Run, step: &Step, cx: &App) -> Result<Flow, String> {
    let file = || {
        run.editor(cx)
            .read(cx)
            .path()
            .map(Path::to_path_buf)
            .ok_or_else(|| "the document has no file".to_owned())
    };
    match step {
        Step::WriteFile(text) => {
            let file = file()?;
            std::fs::write(&file, file_bytes(text))
                .and_then(|()| {
                    std::fs::File::options()
                        .write(true)
                        .open(&file)?
                        .set_modified(std::time::SystemTime::now() + Duration::from_secs(2))
                })
                .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
        }
        Step::DeleteFile => {
            let file = file()?;
            std::fs::remove_file(&file)
                .map_err(|error| format!("cannot delete {}: {error}", file.display()))?;
        }
        Step::WaitForStatus(text) => {
            if !run.editor(cx).read(cx).status(cx).contains(text.as_str()) {
                return Ok(Flow::Again);
            }
        }
        Step::WaitForBanner(text) => {
            let banners = run.editor(cx).read(cx).drawn_banner_text(cx);
            if !banners.is_ok_and(|banners| banners.contains(text.as_str())) {
                return Ok(Flow::Again);
            }
        }
        Step::WaitForStart(text) => {
            if !run.editor(cx).read(cx).text_starts_with(text) {
                return Ok(Flow::Again);
            }
        }
        Step::WaitForStatusNot(text) => {
            if run.editor(cx).read(cx).status(cx).contains(text.as_str()) {
                return Ok(Flow::Again);
            }
        }
        Step::ExpectWindows(expected) => {
            let open = cx.windows().len();
            if u64::try_from(open).ok() != Some(*expected) {
                return Err(format!("{open} windows are open"));
            }
        }
        _ => unreachable!("not a file step: {step}"),
    }
    Ok(Flow::Next)
}

/// Checks the one window besides `window`.
fn expect_other(step: &Step, window: &Window, cx: &App) -> Result<(), String> {
    match step {
        Step::ExpectOtherStart(text) => {
            if !other_editor(window, cx)?.text_starts_with(text) {
                return Err("the other window's text starts otherwise".to_owned());
            }
        }
        Step::ExpectOtherTabs(expected) => {
            let other = other_window(window, cx)?;
            let shell = other.read(cx).map_err(|error| format!("{error:#}"))?;
            let tabs = tabs::panes(shell);
            if tabs != *expected {
                return Err(format!("the tabs of the other window are {tabs:?}"));
            }
        }
        _ => unreachable!("not a check of another window: {step}"),
    }
    Ok(())
}

/// The steps of later launches and more windows (plan increment 8f).
fn perform_window_step(
    run: &Run,
    step: &Step,
    window: &mut Window,
    cx: &mut App,
) -> Result<Flow, String> {
    match step {
        Step::WaitForWindows(expected) => {
            if u64::try_from(cx.windows().len()).ok() != Some(*expected) {
                return Ok(Flow::Again);
            }
        }
        Step::ExpectWindow(expected) => {
            let mut titles = vec![run.editor(cx).read(cx).title()];
            // This window is being updated, so it cannot be read here.
            titles.extend(cx.windows().into_iter().filter_map(|handle| {
                let shell = handle.downcast::<Shell>()?.read(cx).ok()?;
                Some(shell.editor().read(cx).title())
            }));
            if !titles.contains(expected) {
                return Err(format!("the windows are {titles:?}"));
            }
        }
        Step::WaitForOtherFrame => {
            if other_editor(window, cx)?.painted_top_line() != Some(0) {
                return Ok(Flow::Again);
            }
        }
        Step::ExpectOtherStart(_) | Step::ExpectOtherTabs(_) => expect_other(step, window, cx)?,
        Step::WaitForOtherStatus(text) => {
            if !other_editor(window, cx)?.status(cx).contains(text.as_str()) {
                return Ok(Flow::Again);
            }
        }
        Step::TypeOther(_) | Step::KeyOther(_) => act_in_other(run, step, window, cx)?,
        Step::ExpectUnbound(source) => {
            if press(source, window, cx)? {
                return Err("a key binding handled it".to_owned());
            }
        }
        Step::Run(command) => run
            .editor(cx)
            .update(cx, |editor, cx| editor.run_command(command, window, cx)),
        Step::ExpectMarkedPieces(expected) => {
            let actual = run.editor(cx).read(cx).painted_marked_pieces();
            if actual != *expected {
                return Err(format!(
                    "the composed text's underline was drawn as {actual} pieces"
                ));
            }
        }
        Step::ExpectColor(expected) => {
            let (token, expected) = expected.split_once(' ').ok_or("no color")?;
            let color = crate::theme::named(token, cx).ok_or("the theme has none")?;
            is_color(color, expected)?;
        }
        Step::ExpectPanelColor(expected) => {
            let (expected, text) = expected.split_once(' ').ok_or("no text")?;
            let panels = run.editor(cx).read(cx).painted_panels(cx);
            let mut painted = panels.iter().flat_map(|panel| &panel.1);
            let shown = painted.find(|shown| shown.text == text);
            is_color(shown.ok_or("the panel does not show it")?.color, expected)?;
        }
        Step::WaitForColor(expected) => {
            let (expected, text) = expected.split_once(' ').ok_or("no text")?;
            let painted = run.editor(cx).read(cx).painted_color(text, cx);
            if painted.is_none_or(|color| is_color(color, expected).is_err()) {
                return Ok(Flow::Again);
            }
        }
        Step::ExpectAskedInView => {
            let lines = run.editor(cx).read(cx).colored_lines();
            let (asked, shown, rows) = lines.ok_or("no text was painted")?;
            // A frame lays out one line more at both ends.
            if asked != shown || shown > rows + 2 {
                return Err(format!(
                    "{asked} lines were asked for, {shown} of them are shown, and {rows} fit"
                ));
            }
        }
        Step::ExpectPaletteKeys(keys) => {
            let palette = run.editor(cx).read(cx).palette();
            let shown = palette.map(|palette| palette.read(cx).selected_keys());
            let shown = shown.ok_or("the palette is closed")?;
            if shown != keys.strip_prefix("none").unwrap_or(keys) {
                return Err(format!("the palette shows {shown:?}"));
            }
        }
        Step::ExpectPalette(_) | Step::ExpectPaletteNot(_) | Step::ExpectNoPalette => {
            expect_palette(run, step, cx)?;
        }
        Step::SaveAs(path) => run.editor(cx).update(cx, |editor, cx| {
            let path = beside(editor, path);
            editor.save_as_path(path, window, cx);
        }),
        Step::Signal(text) => eprintln!("smoke: {text}"),
        _ => unreachable!("not a window step: {step}"),
    }
    Ok(Flow::Next)
}

/// Waits for the time a `wait` step names, or for the next recovery
/// checkpoint; the watchdog ends a wait that never ends.
fn wait(run: &Run, step: &Step, cx: &App) -> Flow {
    let checkpoints = run.editor(cx).read(cx).checkpoints_written();
    let mut waiting = run.waiting.borrow_mut();
    let state = *waiting.get_or_insert(match step {
        Step::Wait(milliseconds) => {
            Waiting::Until(Instant::now() + Duration::from_millis(*milliseconds))
        }
        _ => Waiting::CheckpointsAbove(checkpoints),
    });
    let done = match state {
        Waiting::Until(end) => Instant::now() >= end,
        Waiting::CheckpointsAbove(before) => checkpoints > before,
    };
    if done {
        *waiting = None;
        Flow::Next
    } else {
        Flow::Again
    }
}

/// Scrolls the mouse wheel over the text by `lines`.
fn scroll(run: &Run, lines: i32, window: &mut Window, cx: &mut App) -> Result<(), String> {
    let bounds = run
        .editor(cx)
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
    let delta = -(lines as f32);
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., delta)),
            ..ScrollEvent::default()
        }),
        cx,
    );
    Ok(())
}

/// The steps that record, compare and click caret positions.
fn perform_caret_step(
    run: &Run,
    step: &Step,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    match step {
        Step::ExpectCaretVisible => {
            if !run.editor(cx).read(cx).caret_drawn_inside() {
                return Err("the caret was not drawn inside the text".to_owned());
            }
        }
        Step::Caret(name) => {
            let caret = painted_caret(run, cx)?;
            run.carets.borrow_mut().insert(name.clone(), caret);
        }
        Step::ExpectLeft(a, b) => {
            let (a_x, b_x) = (recorded_x(run, a)?, recorded_x(run, b)?);
            if a_x >= b_x - px(0.5) {
                return Err(format!(
                    "caret {a} was drawn at x {a_x:?}, not left of caret {b} at {b_x:?}"
                ));
            }
        }
        Step::ExpectSame(a, b) => {
            let (a_x, b_x) = (recorded_x(run, a)?, recorded_x(run, b)?);
            if (a_x - b_x).abs() > px(0.5) {
                return Err(format!(
                    "caret {a} was drawn at x {a_x:?}, caret {b} at {b_x:?}"
                ));
            }
        }
        Step::ExpectCaretAtRightEdge => {
            let caret = painted_caret(run, cx)?;
            let bounds = run
                .editor(cx)
                .read(cx)
                .text_bounds()
                .ok_or("the text is not laid out yet")?;
            if caret.right() < bounds.right() - px(1.) {
                return Err(format!(
                    "the caret ends at x {:?}, the text at {:?}",
                    caret.right(),
                    bounds.right()
                ));
            }
        }
        Step::Click(name) => {
            let caret = *run
                .carets
                .borrow()
                .get(name)
                .ok_or_else(|| format!("no caret named {name}"))?;
            click_at(point(caret.left(), caret.center().y), window, cx);
        }
        _ => unreachable!("not a caret step: {step}"),
    }
    Ok(())
}

/// Asks for the new size once, then waits until the editor painted a frame,
/// after the request, with the window at that size.
fn resize(run: &Run, width: u32, height: u32, window: &mut Window, cx: &App) -> Flow {
    let editor = run.editor(cx).read(cx);
    let painted = editor.paint_count();
    let mut resizing = run.resizing.borrow_mut();
    let Some((target, asked_at)) = *resizing else {
        #[expect(
            clippy::cast_precision_loss,
            reason = "window sizes in a script are a few thousand pixels at most"
        )]
        let target = size(px(width as f32), px(height as f32));
        window.resize(target);
        *resizing = Some((target, painted));
        return Flow::Again;
    };
    let viewport = editor.painted_viewport();
    let reached = (viewport.width - target.width).abs() <= px(1.)
        && (viewport.height - target.height).abs() <= px(1.);
    if reached && painted > asked_at {
        *resizing = None;
        Flow::Next
    } else {
        Flow::Again
    }
}

/// Where the last frame drew the caret.
fn painted_caret(run: &Run, cx: &App) -> Result<Bounds<Pixels>, String> {
    run.editor(cx)
        .read(cx)
        .painted_caret()
        .ok_or_else(|| "the last frame drew no caret".to_owned())
}

fn recorded_x(run: &Run, name: &str) -> Result<Pixels, String> {
    run.carets
        .borrow()
        .get(name)
        .map(Bounds::left)
        .ok_or_else(|| format!("no caret named {name}"))
}

/// The name of the window system backend. GPUI names none on Windows.
fn compositor_name(cx: &App) -> &'static str {
    match cx.compositor_name() {
        "" if cfg!(target_os = "windows") => "Windows",
        name => name,
    }
}

/// The bytes `write-file` writes: `text` and a line break, with each `\xNN`
/// as the byte NN, so a script can write bytes that are not valid text.
fn file_bytes(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 1);
    let mut rest = text;
    while let Some(start) = rest.find("\\x") {
        let byte = rest
            .get(start + 2..start + 4)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        let Some(byte) = byte else {
            bytes.extend_from_slice(&rest.as_bytes()[..start + 2]);
            rest = &rest[start + 2..];
            continue;
        };
        bytes.extend_from_slice(&rest.as_bytes()[..start]);
        bytes.push(byte);
        rest = &rest[start + 4..];
    }
    bytes.extend_from_slice(rest.as_bytes());
    bytes.push(b'\n');
    bytes
}

#[cfg(test)]
mod tests {
    use super::{file_bytes, is_shown};

    #[test]
    fn the_size_of_an_image_may_differ_by_a_pixel() {
        for (shown, is) in [
            ("a b.png 40x20", true),
            ("a b.png 41x19", true),
            ("a b.png 42x20", false),
            ("a b.png 40x18", false),
            ("b.png 40x20", false),
            ("a b.png: not found", false),
        ] {
            assert_eq!(is_shown("a b.png 40x20", shown), is, "{shown}");
        }
        assert!(is_shown("the end", "the end"));
        assert!(!is_shown("the end", "the endless"));
    }

    #[test]
    fn a_written_file_takes_escaped_bytes() {
        assert_eq!(file_bytes("bad \\xff byte"), b"bad \xff byte\n");
        assert_eq!(file_bytes("plain"), b"plain\n");
        // Not an escape: written as it is.
        assert_eq!(file_bytes("a\\xzz"), b"a\\xzz\n");
    }
}
