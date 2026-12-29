//! The smoke script format: one step per line.
//!
//! - `compositor <name>`: GPUI runs on this backend: `Wayland`, `X11` or
//!   `Windows`.
//! - `type <text>`: types each character of the rest of the line as a key
//!   press with that character, through the window's text input path.
//! - `key <keystroke>`: presses one key binding, such as `ctrl-s` or
//!   `shift-left`.
//! - `expect-unbound <key>`: this key press does nothing.
//! - `run <command>`: runs this command of a plugin, as the palette does.
//! - `expect-palette <title>`: the palette is open, and this title is selected;
//!   or all titles that match, with ` | ` between them.
//! - `expect-palette-not <text>`: no title in the open palette contains `text`.
//! - `expect-palette-keys <keys>`: the selected line of the palette shows this
//!   shortcut, or none for `none`.
//! - `expect-color <token> <color>`: this token of the theme has this color.
//! - `expect-panels <title> | <title> ...`: exactly these panels are open.
//! - `expect-button <texts>`, `wait-for-button <texts>`: the keyboard is on the button
//!   of a panel with these texts. `expect-no-button`: it is on none.
//! - `click-panel <text>`: clicks this text of a panel.
//! - `expect-panel-color <color> <text>`: the last frame painted this text of a
//!   panel in this color.
//! - `expect-view <mode> <texts>`, `wait-for-view <mode> <texts>`: the document
//!   has the view of a renderer, in the mode `split` or `preview`, and the last
//!   frame painted these texts of it one after the other, with ` | ` between
//!   them. In `split` it is beside the text.
//! - `expect-view-work <trees>`: since the last such step, the renderer of the view
//!   drew at most this many parts of the document, and no frame laid out more than
//!   three screens of them.
//! - `expect-no-view`: it has no view.
//! - `render <ms>`: from now on a renderer that takes this long renders the
//!   document, and begins again with each edit (AC-036).
//! - `render-all <ms>`: the same, but an edit cancels none of its jobs.
//! - `wait-for-render`: waits until it shows the text as it is now. A result
//!   for an older text, at any time, fails the run.
//! - `expect-tabs <tabs>`: the names of the tabs, with ` | ` between them: the
//!   shown one in brackets, ` in ` and the folder after a name that needs it,
//!   and ` *` after one with unsaved edits. ` || ` is between two panes, and the
//!   shown one of a pane without the focus is in parentheses.
//! - `expect-list <documents>`: the document list shows them, written as the
//!   tabs, with `>` before the line that the keyboard is on. That one is in
//!   view. Both steps check that the last frame drew each part.
//! - `wait-for-folders <folders>`: waits until the document list shows these folders
//!   of the window, written as the documents, with ` (missing)` after one that is
//!   not there; `none` is no folder.
//! - `expect-no-list`: the window shows no document list.
//! - `expect-banner <text>`, `expect-banner-not <text>`, `wait-for-banner <text>`:
//!   the banners of the document contain this or not: the text of each one and its
//!   choices with their shortcuts, with ` | ` between them, and ` || ` between two
//!   banners. All three also check where the last frame drew them.
//! - `click-banner <pane> <choice>`, `click-banner-twice <pane> <choice>`: clicks a
//!   choice in a banner of this pane, or clicks it twice before the window draws a
//!   frame again.
//! - `expect-window-banner <text>`, `expect-no-window-banner`: the banners over all
//!   panes contain this, in the same form, or there are none.
//! - `click-window-banner <choice>`: clicks a choice in one of them.
//! - `expect-dialog <question> | [<answer>] | <answer>`: the window asks this, with
//!   brackets around the answer that the keyboard is on.
//! - `expect-no-dialog`: the window asks nothing.
//! - `click-answer <index>`: clicks an answer of the dialog.
//! - `click-answer-twice <index>`: clicks it twice before the window draws a
//!   frame again.
//! - `choose-file <path>`, `cancel-file`: answers the Open or Save As that waits.
//!   The dialog of the platform does not open in a script.
//! - `choose-folder <name>`: answers Open folder with the one beside the document.
//! - `close-window`: does what the close button of the window does.
//! - `expect-hidden-tabs <count>`: the last frame had no place for this many.
//! - `click-line <index>`: clicks a line of the document list.
//! - `click-pane <index>`: clicks the middle of the text of a pane.
//! - `click-list-button`, `click-more-tabs`: clicks the button that shows and
//!   hides the list, or the one for the tabs that do not fit.
//! - `click-tab <index>`, `click-close <index>`: clicks a tab or its button to
//!   close it, counted from 0.
//! - `click-close-twice <index>`: clicks that button twice before the window
//!   draws a frame again.
//! - `expect-no-palette`: the palette is closed.
//! - `scroll <lines>`: scrolls the mouse wheel over the text by this many
//!   lines; positive scrolls down.
//! - `expect-top-line <line>`: the first line drawn at the top of the text
//!   in the last frame, counted from 0.
//! - `expect-caret-visible`: the last frame drew the whole caret inside the
//!   text bounds.
//! - `caret <name>`: records where the last frame drew the caret.
//! - `expect-left <a> <b>`: caret `a` was drawn left of caret `b`.
//! - `expect-same <a> <b>`: carets `a` and `b` were drawn at the same x.
//! - `expect-caret-at-right-edge`: the last frame drew the caret at the
//!   right edge of the text bounds.
//! - `click <name>`: clicks where caret `name` was drawn.
//! - `expect-selection <anchor> <head>`: the selection, as byte offsets.
//! - `expect-selection-pieces <count>`: the last frame drew the selection as
//!   this many pieces.
//! - `resize <width> <height>`: resizes the window's content, in logical
//!   pixels, and waits until a frame was drawn at that size.
//! - `compose <text>`: an input method composes `text` at the selection,
//!   through the window's text input handler, as marked text.
//! - `commit`: the input method commits the composed text as it is.
//! - `cancel`: the user cancels the composition, and the composed text goes.
//! - `wait-for-click`: prints `smoke: waiting for a click` and waits until
//!   the text receives a mouse press from outside the driver: real input,
//!   which Wayland requires before a client may take the clipboard.
//! - `expect-marked-pieces <count>`: the last frame underlined the composed
//!   text in this many pieces.
//! - `open <path>`: opens the file at `path`, relative to the open file's
//!   folder, as if the Open dialog had picked it.
//! - `expect-status <text>`: the status line contains `text`, apart from the
//!   path in it.
//! - `expect-status-not <text>`: the status line does not contain `text`.
//! - `expect-path <text>`: the path in the status line ends with `text`.
//! - `expect-unmodified`: the text has not changed since it was opened or
//!   last saved (its revision is the same).
//! - `expect-modified`: the text has changed since then, as after a failed
//!   save.
//! - `expect-start <text>`: the text starts with `text`.
//! - `expect-text <text>`, `expect-text-not <text>`: a line of the text is
//!   `text`, but for the spaces around it and a number in place of each `#`; or
//!   none contains it.
//! - `wait <milliseconds>`: waits this long, drawing frames.
//! - `wait-for-checkpoint`: waits until a recovery checkpoint is written
//!   after this step starts.
//! - `expect-checkpoints <count>`: this many recovery checkpoints were
//!   written so far.
//! - `blur`: the text loses the keyboard focus.
//! - `write-file <text>`: another program writes `text` and a line break to
//!   the open file, with a modification time 2 s ahead, so the change is
//!   seen even where two writes share a time stamp. `\xNN` writes the
//!   byte NN.
//! - `delete-file`: another program deletes the open file.
//! - `wait-for-status <text>`: waits until the status line contains `text`.
//! - `wait-for-status-not <text>`: waits until it does not contain `text`.
//! - `expect-windows <count>`: this many windows are open.
//! - `wait-for-windows <count>`: waits until this many windows are open.
//! - `expect-window <title>`: a window with this title is open.
//! - `wait-for-other-frame`: waits until the one other window drew its first
//!   line.
//! - `expect-other-start <text>`: the text of the one other window starts
//!   with `text`.
//! - `expect-other-tabs <tabs>`: the tabs of the one other window, as
//!   `expect-tabs` writes them.
//! - `wait-for-other-status <text>`: waits until the status line of the one
//!   other window contains `text`.
//! - `type-other <text>`: types `text` in the one other window, as `type`.
//! - `key-other <keys>`: presses a key in the one other window, as `key`.
//! - `save-as <path>`: saves to `path`, relative to the open file's folder,
//!   as if the Save As dialog had picked it.
//! - `signal <text>`: prints `smoke: <text>`, for the suite to go on, such
//!   as with a second launch.
//! - `close`: closes the window, and any other window the run opened. It
//!   must be the last step.
//! - `expect-closed`: the steps before it have closed the window. It may be the
//!   last step in place of `close`.
//! - `quit`: quits the app with its windows open, as the system does when
//!   the user signs out. It may be the last step in place of `close`.
//! - `crash`: ends the process at once, as a crash or a kill does, and before
//!   the window opens if it is the first step: no cleanup runs. It may be
//!   the last step in place of `close`.
//! - `panic`: ends the process with a panic whose message has the text. It may
//!   be the last step in place of `close`.
//!
//! Empty lines and lines that start with `#` are ignored.

use std::fmt;

use super::tabs::TabStep;

/// One step of a smoke script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Compositor(String),
    Type(String),
    Key(String),
    ExpectUnbound(String),
    Run(String),
    ExpectPalette(String),
    ExpectPaletteNot(String),
    ExpectPaletteKeys(String),
    ExpectColor(String),
    ExpectPanelColor(String),
    Tab(TabStep),
    ExpectNoPalette,
    Scroll(i32),
    ExpectTopLine(usize),
    ExpectCaretVisible,
    Caret(String),
    ExpectLeft(String, String),
    ExpectSame(String, String),
    ExpectCaretAtRightEdge,
    Click(String),
    ExpectSelection(usize, usize),
    ExpectSelectionPieces(usize),
    Resize(u32, u32),
    Compose(String),
    Commit,
    Cancel,
    WaitForClick,
    ExpectMarkedPieces(usize),
    Open(String),
    ExpectStatus(String),
    ExpectStatusNot(String),
    ExpectBanner(String),
    ExpectBannerNot(String),
    WaitForBanner(String),
    ExpectPath(String),
    ExpectUnmodified,
    ExpectModified,
    ExpectStart(String),
    ExpectText(String),
    ExpectTextNot(String),
    Wait(u64),
    Render(u64),
    RenderAll(u64),
    WaitForRender,
    WaitForCheckpoint,
    ExpectCheckpoints(u64),
    Blur,
    SlowClose(u64),
    WriteFile(String),
    DeleteFile,
    WaitForStatus(String),
    WaitForStatusNot(String),
    WaitForStart(String),
    WaitForColor(String),
    ExpectAskedInView,
    ExpectWindows(u64),
    WaitForWindows(u64),
    ExpectWindow(String),
    ExpectPanel(String),
    ExpectPanels(String),
    WaitForPanel(String),
    ExpectButton(String),
    WaitForButton(String),
    ExpectNoButton,
    ClickPanel(String),
    ExpectView(String),
    ExpectViewWork(u64),
    WaitForView(String),
    ExpectNoView,
    ExpectNoPanel,
    WaitForOtherFrame,
    ExpectOtherStart(String),
    ExpectOtherTabs(String),
    WaitForOtherStatus(String),
    TypeOther(String),
    KeyOther(String),
    SaveAs(String),
    Signal(String),
    Close,
    /// The steps before have closed the window.
    ExpectClosed,
    Quit,
    Crash,
    /// See the module.
    Panic,
}

impl fmt::Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compositor(name) => write!(formatter, "compositor {name}"),
            Self::Type(text) => write!(formatter, "type {text}"),
            Self::Key(keystroke) => write!(formatter, "key {keystroke}"),
            Self::ExpectUnbound(key) => write!(formatter, "expect-unbound {key}"),
            Self::Run(command) => write!(formatter, "run {command}"),
            Self::ExpectPalette(titles) => write!(formatter, "expect-palette {titles}"),
            Self::ExpectPaletteNot(text) => write!(formatter, "expect-palette-not {text}"),
            Self::ExpectPaletteKeys(keys) => write!(formatter, "expect-palette-keys {keys}"),
            Self::ExpectColor(color) => write!(formatter, "expect-color {color}"),
            Self::Tab(step) => write!(formatter, "{step}"),
            Self::ExpectPanelColor(color) => write!(formatter, "expect-panel-color {color}"),
            Self::ExpectNoPalette => write!(formatter, "expect-no-palette"),
            Self::Scroll(lines) => write!(formatter, "scroll {lines}"),
            Self::ExpectTopLine(line) => write!(formatter, "expect-top-line {line}"),
            Self::ExpectCaretVisible => write!(formatter, "expect-caret-visible"),
            Self::Caret(name) => write!(formatter, "caret {name}"),
            Self::ExpectLeft(a, b) => write!(formatter, "expect-left {a} {b}"),
            Self::ExpectSame(a, b) => write!(formatter, "expect-same {a} {b}"),
            Self::ExpectCaretAtRightEdge => write!(formatter, "expect-caret-at-right-edge"),
            Self::Click(name) => write!(formatter, "click {name}"),
            Self::ExpectSelection(anchor, head) => {
                write!(formatter, "expect-selection {anchor} {head}")
            }
            Self::ExpectSelectionPieces(count) => {
                write!(formatter, "expect-selection-pieces {count}")
            }
            Self::Resize(width, height) => write!(formatter, "resize {width} {height}"),
            Self::Compose(text) => write!(formatter, "compose {text}"),
            Self::Commit => write!(formatter, "commit"),
            Self::Cancel => write!(formatter, "cancel"),
            Self::WaitForClick => write!(formatter, "wait-for-click"),
            Self::Open(path) => write!(formatter, "open {path}"),
            Self::ExpectMarkedPieces(count) => write!(formatter, "expect-marked-pieces {count}"),
            Self::ExpectStatus(text) => write!(formatter, "expect-status {text}"),
            Self::ExpectStatusNot(text) => write!(formatter, "expect-status-not {text}"),
            Self::ExpectBanner(text) => write!(formatter, "expect-banner {text}"),
            Self::ExpectBannerNot(text) => write!(formatter, "expect-banner-not {text}"),
            Self::WaitForBanner(text) => write!(formatter, "wait-for-banner {text}"),
            Self::ExpectPath(name) => write!(formatter, "expect-path {name}"),
            Self::ExpectUnmodified => write!(formatter, "expect-unmodified"),
            Self::ExpectModified => write!(formatter, "expect-modified"),
            Self::ExpectStart(text) => write!(formatter, "expect-start {text}"),
            Self::ExpectText(text) => write!(formatter, "expect-text {text}"),
            Self::ExpectTextNot(text) => write!(formatter, "expect-text-not {text}"),
            Self::Wait(milliseconds) => write!(formatter, "wait {milliseconds}"),
            Self::Render(milliseconds) => write!(formatter, "render {milliseconds}"),
            Self::RenderAll(milliseconds) => write!(formatter, "render-all {milliseconds}"),
            Self::WaitForRender => write!(formatter, "wait-for-render"),
            Self::WaitForCheckpoint => write!(formatter, "wait-for-checkpoint"),
            Self::ExpectCheckpoints(count) => write!(formatter, "expect-checkpoints {count}"),
            Self::Blur => write!(formatter, "blur"),
            Self::SlowClose(milliseconds) => write!(formatter, "slow-close {milliseconds}"),
            Self::WriteFile(text) => write!(formatter, "write-file {text}"),
            Self::DeleteFile => write!(formatter, "delete-file"),
            Self::WaitForStatus(text) => write!(formatter, "wait-for-status {text}"),
            Self::WaitForStatusNot(text) => write!(formatter, "wait-for-status-not {text}"),
            Self::WaitForStart(text) => write!(formatter, "wait-for-start {text}"),
            Self::WaitForColor(text) => write!(formatter, "wait-for-color {text}"),
            Self::ExpectAskedInView => write!(formatter, "expect-asked-in-view"),
            Self::ExpectWindows(count) => write!(formatter, "expect-windows {count}"),
            Self::WaitForWindows(count) => write!(formatter, "wait-for-windows {count}"),
            Self::ExpectWindow(title) => write!(formatter, "expect-window {title}"),
            Self::ExpectPanel(text) => write!(formatter, "expect-panel {text}"),
            Self::ExpectPanels(titles) => write!(formatter, "expect-panels {titles}"),
            Self::WaitForPanel(text) => write!(formatter, "wait-for-panel {text}"),
            Self::ExpectButton(text) => write!(formatter, "expect-button {text}"),
            Self::WaitForButton(text) => write!(formatter, "wait-for-button {text}"),
            Self::ExpectNoButton => write!(formatter, "expect-no-button"),
            Self::ClickPanel(text) => write!(formatter, "click-panel {text}"),
            Self::ExpectViewWork(trees) => write!(formatter, "expect-view-work {trees}"),
            Self::ExpectView(text) => write!(formatter, "expect-view {text}"),
            Self::WaitForView(text) => write!(formatter, "wait-for-view {text}"),
            Self::ExpectNoView => write!(formatter, "expect-no-view"),
            Self::ExpectNoPanel => write!(formatter, "expect-no-panel"),
            Self::WaitForOtherFrame => write!(formatter, "wait-for-other-frame"),
            Self::ExpectOtherStart(text) => write!(formatter, "expect-other-start {text}"),
            Self::ExpectOtherTabs(tabs) => write!(formatter, "expect-other-tabs {tabs}"),
            Self::WaitForOtherStatus(text) => write!(formatter, "wait-for-other-status {text}"),
            Self::TypeOther(text) => write!(formatter, "type-other {text}"),
            Self::KeyOther(source) => write!(formatter, "key-other {source}"),
            Self::SaveAs(path) => write!(formatter, "save-as {path}"),
            Self::Signal(text) => write!(formatter, "signal {text}"),
            Self::Close => write!(formatter, "close"),
            Self::ExpectClosed => write!(formatter, "expect-closed"),
            Self::Quit => write!(formatter, "quit"),
            Self::Crash => write!(formatter, "crash"),
            Self::Panic => write!(formatter, "panic"),
        }
    }
}

/// A script line that is not a valid step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// The line number, counted from 1.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "line {}: {}", self.line, self.message)
    }
}

/// Parses a smoke script. The script must end with `close`, `expect-closed`, `quit` or `crash`,
/// and none of them may appear before the end.
pub fn parse(source: &str) -> Result<Vec<Step>, ParseError> {
    let mut steps = Vec::new();
    let mut last_line = 0;
    for (index, raw) in source.lines().enumerate() {
        let line = index + 1;
        last_line = line;
        let text = raw.trim_end_matches('\r');
        if text.trim().is_empty() || text.trim_start().starts_with('#') {
            continue;
        }
        let error = |message: String| ParseError { line, message };
        if let Some(last) = steps.last().filter(|step| is_end(step)) {
            return Err(error(format!("a step after {last}")));
        }
        let (command, argument) = text.split_once(' ').unwrap_or((text, ""));
        let bare = text_step(command, argument).or_else(|| bare_step(text));
        let step = bare.map(Ok).or_else(|| number_step(command, argument));
        let step = step.or_else(|| Some(TabStep::parse(command, argument)?.map(Step::Tab)));
        if let Some(step) = step {
            steps.push(step.map_err(error)?);
            continue;
        }
        let step = match command {
            "expect-marked-pieces" => Step::ExpectMarkedPieces(argument.parse().map_err(|_| {
                error(format!(
                    "expect-marked-pieces needs a count, got {argument:?}"
                ))
            })?),
            "scroll" => Step::Scroll(
                argument
                    .parse()
                    .map_err(|_| error(format!("scroll needs a line count, got {argument:?}")))?,
            ),
            "expect-top-line" => {
                Step::ExpectTopLine(argument.parse().map_err(|_| {
                    error(format!("expect-top-line needs a line, got {argument:?}"))
                })?)
            }
            "expect-caret-visible" if argument.is_empty() => Step::ExpectCaretVisible,
            "expect-asked-in-view" if argument.is_empty() => Step::ExpectAskedInView,
            "caret" if is_name(argument) => Step::Caret(argument.to_owned()),
            "click" if is_name(argument) => Step::Click(argument.to_owned()),
            "expect-left" | "expect-same" => {
                let (a, b) = two(argument)
                    .filter(|(a, b)| is_name(a) && is_name(b))
                    .ok_or_else(|| error(format!("{command} needs two caret names")))?;
                let (a, b) = (a.to_owned(), b.to_owned());
                if command == "expect-left" {
                    Step::ExpectLeft(a, b)
                } else {
                    Step::ExpectSame(a, b)
                }
            }
            "expect-caret-at-right-edge" if argument.is_empty() => Step::ExpectCaretAtRightEdge,
            "expect-selection" => {
                let (anchor, head) = two(argument)
                    .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                    .ok_or_else(|| {
                        error(format!(
                            "expect-selection needs two offsets, got {argument:?}"
                        ))
                    })?;
                Step::ExpectSelection(anchor, head)
            }
            "expect-selection-pieces" => {
                Step::ExpectSelectionPieces(argument.parse().map_err(|_| {
                    error(format!(
                        "expect-selection-pieces needs a count, got {argument:?}"
                    ))
                })?)
            }
            "resize" => {
                let (width, height) = two(argument)
                    .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                    .filter(|&(width, height)| width > 0 && height > 0)
                    .ok_or_else(|| {
                        error(format!(
                            "resize needs a width and a height, got {argument:?}"
                        ))
                    })?;
                Step::Resize(width, height)
            }
            "caret" | "click" => {
                return Err(error(format!("{command} needs one caret name")));
            }
            "compositor" | "type" | "key" | "compose" | "open" | "expect-status"
            | "expect-status-not" | "expect-start" | "expect-text" | "expect-text-not" => {
                return Err(error(format!("{command} needs an argument")));
            }
            _ => return Err(error(format!("unknown step {text:?}"))),
        };
        steps.push(step);
    }
    if !steps.last().is_some_and(is_end) {
        return Err(ParseError {
            line: last_line,
            message: "the script must end with close, expect-closed, quit, crash or panic"
                .to_owned(),
        });
    }
    Ok(steps)
}

/// Whether a script ends with this step.
const fn is_end(step: &Step) -> bool {
    matches!(
        step,
        Step::Close | Step::ExpectClosed | Step::Quit | Step::Crash | Step::Panic
    )
}

/// A step whose argument is any text, if `command` names one and the text is
/// not empty.
fn text_step(command: &str, argument: &str) -> Option<Step> {
    let make = match command {
        "compositor" => Step::Compositor,
        "type" => Step::Type,
        "key" => Step::Key,
        "expect-unbound" => Step::ExpectUnbound,
        "run" => Step::Run,
        "expect-palette" => Step::ExpectPalette,
        "expect-color" => Step::ExpectColor,
        "expect-panel-color" => Step::ExpectPanelColor,
        "expect-palette-keys" => Step::ExpectPaletteKeys,
        "expect-palette-not" => Step::ExpectPaletteNot,
        "compose" => Step::Compose,
        "open" => Step::Open,
        "expect-status" => Step::ExpectStatus,
        "expect-status-not" => Step::ExpectStatusNot,
        "expect-banner" => Step::ExpectBanner,
        "expect-banner-not" => Step::ExpectBannerNot,
        "wait-for-banner" => Step::WaitForBanner,
        "expect-path" => Step::ExpectPath,
        "expect-start" => Step::ExpectStart,
        "expect-text" => Step::ExpectText,
        "expect-text-not" => Step::ExpectTextNot,
        "write-file" => Step::WriteFile,
        "wait-for-status" => Step::WaitForStatus,
        "wait-for-status-not" => Step::WaitForStatusNot,
        "wait-for-start" => Step::WaitForStart,
        "wait-for-color" => Step::WaitForColor,
        "expect-window" => Step::ExpectWindow,
        "expect-panel" => Step::ExpectPanel,
        "expect-panels" => Step::ExpectPanels,
        "wait-for-panel" => Step::WaitForPanel,
        "expect-button" => Step::ExpectButton,
        "wait-for-button" => Step::WaitForButton,
        "click-panel" => Step::ClickPanel,
        "expect-view" => Step::ExpectView,
        "wait-for-view" => Step::WaitForView,
        "expect-other-start" => Step::ExpectOtherStart,
        "expect-other-tabs" => Step::ExpectOtherTabs,
        "wait-for-other-status" => Step::WaitForOtherStatus,
        "type-other" => Step::TypeOther,
        "key-other" => Step::KeyOther,
        "save-as" => Step::SaveAs,
        "signal" => Step::Signal,
        _ => return None,
    };
    (!argument.is_empty()).then(|| make(argument.to_owned()))
}

/// A step whose argument is a number, if `command` names one: the step, or
/// what is wrong with the number.
fn number_step(command: &str, argument: &str) -> Option<Result<Step, String>> {
    let (make, what): (fn(u64) -> Step, &str) = match command {
        "wait" => (Step::Wait, "milliseconds"),
        "render" => (Step::Render, "milliseconds"),
        "render-all" => (Step::RenderAll, "milliseconds"),
        "slow-close" => (Step::SlowClose, "milliseconds"),
        "expect-checkpoints" => (Step::ExpectCheckpoints, "a count"),
        "expect-windows" => (Step::ExpectWindows, "a count"),
        "expect-view-work" => (Step::ExpectViewWork, "a count"),
        "wait-for-windows" => (Step::WaitForWindows, "a count"),
        _ => return None,
    };
    Some(
        argument
            .parse()
            .map(make)
            .map_err(|_| format!("{command} needs {what}, got {argument:?}")),
    )
}

/// A step without an argument, if `text` is one.
fn bare_step(text: &str) -> Option<Step> {
    Some(match text {
        "commit" => Step::Commit,
        "cancel" => Step::Cancel,
        "wait-for-click" => Step::WaitForClick,
        "wait-for-render" => Step::WaitForRender,
        "expect-unmodified" => Step::ExpectUnmodified,
        "expect-modified" => Step::ExpectModified,
        "wait-for-checkpoint" => Step::WaitForCheckpoint,
        "expect-no-panel" => Step::ExpectNoPanel,
        "expect-no-button" => Step::ExpectNoButton,
        "expect-no-view" => Step::ExpectNoView,
        "expect-no-palette" => Step::ExpectNoPalette,
        "wait-for-other-frame" => Step::WaitForOtherFrame,
        "blur" => Step::Blur,
        "delete-file" => Step::DeleteFile,
        "close" => Step::Close,
        "expect-closed" => Step::ExpectClosed,
        "quit" => Step::Quit,
        "crash" => Step::Crash,
        "panic" => Step::Panic,
        _ => return None,
    })
}

/// A caret name: letters, digits, `-` and `_`.
fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

/// Two arguments separated by one space.
fn two(argument: &str) -> Option<(&str, &str)> {
    let (a, b) = argument.split_once(' ')?;
    (!a.is_empty() && !b.is_empty() && !b.contains(' ')).then_some((a, b))
}

#[cfg(test)]
mod tests {
    use super::{ParseError, Step, parse};
    use crate::smoke::tabs::TabStep;

    #[test]
    fn parses_every_step_and_skips_comments() {
        let source = "# comment\n\ncompositor Wayland\ntype Hello, é👩‍💻 \nkey ctrl-s\r\nexpect-unbound f1\nrun a.b\nexpect-palette A | B\nexpect-palette-not C\nexpect-palette-keys F2\nexpect-color text #000000\nexpect-panel-color #000000 a b\nexpect-tabs [a] | b *\nexpect-no-palette\nscroll -3\nexpect-top-line 50\nexpect-caret-visible\ncaret o4\nexpect-left o0 o4\nexpect-same o4 o12\nexpect-caret-at-right-edge\nclick o_8\nexpect-selection 2 8\nexpect-selection-pieces 2\nresize 320 200\ncompose Xק\nexpect-marked-pieces 2\ncommit\ncancel\nwait-for-click\nopen missing/file.txt\nexpect-status Read-only: x\nexpect-status-not F8\nexpect-path b.txt\nexpect-unmodified\nexpect-modified\nexpect-start Xline\nexpect-text calls: #\nexpect-text-not b\nwait 6000\nrender 500\nrender-all 100\nwait-for-render\nwait-for-checkpoint\nexpect-checkpoints 2\nblur\nslow-close 1500\nwrite-file theirs\ndelete-file\nwait-for-status changed on disk\nwait-for-status-not not protected\nwait-for-start 2 lines\nwait-for-color #000000 a b\nexpect-asked-in-view\nexpect-windows 2\nwait-for-windows 3\nexpect-window a.txt - pleat\nexpect-panel Line breaks\nexpect-panels Lines | b\nwait-for-panel a.png 2x1\nexpect-no-panel\nexpect-button Key 1\nwait-for-button Key 2\nexpect-no-button\nclick-panel a b\nexpect-view split a | b\nwait-for-view preview a\nexpect-view-work 3\nexpect-no-view\nwait-for-other-frame\nexpect-other-start on disk\nexpect-other-tabs [a] | b\nwait-for-other-status Read-only\ntype-other X y\nkey-other ctrl-w\nsave-as b c.txt\nsignal ready now\nclose\n";
        assert_eq!(
            parse(source),
            Ok(vec![
                Step::Compositor("Wayland".to_owned()),
                Step::Type("Hello, é👩‍💻 ".to_owned()),
                Step::Key("ctrl-s".to_owned()),
                Step::ExpectUnbound("f1".to_owned()),
                Step::Run("a.b".to_owned()),
                Step::ExpectPalette("A | B".to_owned()),
                Step::ExpectPaletteNot("C".to_owned()),
                Step::ExpectPaletteKeys("F2".to_owned()),
                Step::ExpectColor("text #000000".to_owned()),
                Step::ExpectPanelColor("#000000 a b".to_owned()),
                Step::Tab(TabStep::ExpectTabs("[a] | b *".to_owned())),
                Step::ExpectNoPalette,
                Step::Scroll(-3),
                Step::ExpectTopLine(50),
                Step::ExpectCaretVisible,
                Step::Caret("o4".to_owned()),
                Step::ExpectLeft("o0".to_owned(), "o4".to_owned()),
                Step::ExpectSame("o4".to_owned(), "o12".to_owned()),
                Step::ExpectCaretAtRightEdge,
                Step::Click("o_8".to_owned()),
                Step::ExpectSelection(2, 8),
                Step::ExpectSelectionPieces(2),
                Step::Resize(320, 200),
                Step::Compose("Xק".to_owned()),
                Step::ExpectMarkedPieces(2),
                Step::Commit,
                Step::Cancel,
                Step::WaitForClick,
                Step::Open("missing/file.txt".to_owned()),
                Step::ExpectStatus("Read-only: x".to_owned()),
                Step::ExpectStatusNot("F8".to_owned()),
                Step::ExpectPath("b.txt".to_owned()),
                Step::ExpectUnmodified,
                Step::ExpectModified,
                Step::ExpectStart("Xline".to_owned()),
                Step::ExpectText("calls: #".to_owned()),
                Step::ExpectTextNot("b".to_owned()),
                Step::Wait(6000),
                Step::Render(500),
                Step::RenderAll(100),
                Step::WaitForRender,
                Step::WaitForCheckpoint,
                Step::ExpectCheckpoints(2),
                Step::Blur,
                Step::SlowClose(1500),
                Step::WriteFile("theirs".to_owned()),
                Step::DeleteFile,
                Step::WaitForStatus("changed on disk".to_owned()),
                Step::WaitForStatusNot("not protected".to_owned()),
                Step::WaitForStart("2 lines".to_owned()),
                Step::WaitForColor("#000000 a b".to_owned()),
                Step::ExpectAskedInView,
                Step::ExpectWindows(2),
                Step::WaitForWindows(3),
                Step::ExpectWindow("a.txt - pleat".to_owned()),
                Step::ExpectPanel("Line breaks".to_owned()),
                Step::ExpectPanels("Lines | b".to_owned()),
                Step::WaitForPanel("a.png 2x1".to_owned()),
                Step::ExpectNoPanel,
                Step::ExpectButton("Key 1".to_owned()),
                Step::WaitForButton("Key 2".to_owned()),
                Step::ExpectNoButton,
                Step::ClickPanel("a b".to_owned()),
                Step::ExpectView("split a | b".to_owned()),
                Step::WaitForView("preview a".to_owned()),
                Step::ExpectViewWork(3),
                Step::ExpectNoView,
                Step::WaitForOtherFrame,
                Step::ExpectOtherStart("on disk".to_owned()),
                Step::ExpectOtherTabs("[a] | b".to_owned()),
                Step::WaitForOtherStatus("Read-only".to_owned()),
                Step::TypeOther("X y".to_owned()),
                Step::KeyOther("ctrl-w".to_owned()),
                Step::SaveAs("b c.txt".to_owned()),
                Step::Signal("ready now".to_owned()),
                Step::Close,
            ])
        );
    }

    #[test]
    fn rejects_bad_steps_with_their_line() {
        let cases = [
            ("jump 3\nclose", 1, "unknown step \"jump 3\""),
            ("scroll x\nclose", 1, "scroll needs a line count, got \"x\""),
            (
                "expect-top-line -1\nclose",
                1,
                "expect-top-line needs a line, got \"-1\"",
            ),
            ("type\nclose", 1, "type needs an argument"),
            ("expect-status\nclose", 1, "expect-status needs an argument"),
            (
                "expect-caret-visible 1\nclose",
                1,
                "unknown step \"expect-caret-visible 1\"",
            ),
            ("caret a b\nclose", 1, "caret needs one caret name"),
            (
                "expect-left a\nclose",
                1,
                "expect-left needs two caret names",
            ),
            (
                "expect-selection 1 x\nclose",
                1,
                "expect-selection needs two offsets, got \"1 x\"",
            ),
            (
                "resize 0 10\nclose",
                1,
                "resize needs a width and a height, got \"0 10\"",
            ),
            ("close\nkey a", 2, "a step after close"),
            (
                "key a\n",
                1,
                "the script must end with close, expect-closed, quit, crash or panic",
            ),
            (
                "",
                0,
                "the script must end with close, expect-closed, quit, crash or panic",
            ),
            ("crash\nclose", 2, "a step after crash"),
            ("quit\nclose", 2, "a step after quit"),
            (
                "wait soon\nclose",
                1,
                "wait needs milliseconds, got \"soon\"",
            ),
        ];
        for (source, line, message) in cases {
            assert_eq!(
                parse(source),
                Err(ParseError {
                    line,
                    message: message.to_owned()
                }),
                "{source:?}"
            );
        }
    }

    #[test]
    fn a_script_may_end_with_quit() {
        let steps = vec![Step::Type("a".to_owned()), Step::Quit];
        assert_eq!(parse("type a\nquit\n"), Ok(steps));
    }

    #[test]
    fn the_checked_in_smoke_scripts_parse() {
        let sources = [
            include_str!("../../../../tests/smoke/basic.script"),
            include_str!("../../../../tests/smoke/long-line.script"),
            include_str!("../../../../tests/smoke/bidi-hebrew.script"),
            include_str!("../../../../tests/smoke/bidi-arabic.script"),
            include_str!("../../../../tests/smoke/clipboard.script"),
            include_str!("../../../../tests/smoke/clipboard-external.script"),
            include_str!("../../../../tests/smoke/resize.script"),
            include_str!("../../../../tests/smoke/ime.script"),
            include_str!("../../../../tests/smoke/open-missing.script"),
            include_str!("../../../../tests/smoke/plugin.script"),
        ];
        for source in sources {
            let steps = parse(source).unwrap_or_else(|error| panic!("{error}"));
            assert!(steps.contains(&Step::Key("ctrl-s".to_owned())));
        }
    }
}
