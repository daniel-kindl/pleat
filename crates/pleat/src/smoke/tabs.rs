//! The steps of a smoke script about the tabs of the window and its document
//! list. The module [`super::script`] says what each of them does.

use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{App, Entity, Pixels, Point, Window, point, px};

use super::click_at;
use crate::editor::{NAME_LEAST, Shell, file_picker, files_read};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabStep {
    ExpectTabs(String),
    ExpectHiddenTabs(usize),
    /// In place of the text, for a file that is not there.
    ExpectPlaceholder(String),
    /// How many files Pleat has read as documents.
    ExpectFilesRead(usize),
    /// The content of the window has this size, with a pixel more or less.
    ExpectSize(usize, usize),
    ExpectList(String),
    ExpectNoList,
    /// Pleat looks for a folder in the background.
    WaitForFolders(String),
    ExpectDialog(String),
    ExpectNoDialog,
    /// As the close button of the window does.
    CloseWindow,
    Click(Target),
    /// Twice, without a frame between the two clicks.
    ClickCloseTwice(usize),
    ClickAnswerTwice(usize),
    /// The choice with this title in a banner of a pane, this many times.
    ClickBanner(usize, String, usize),
    ExpectWindowBanner(String),
    ExpectNoWindowBanner,
    ClickWindowBanner(String),
    /// Answers an Open or a Save As with this file, or cancels it.
    ChooseFile(PathBuf),
    /// Answers an Open folder with the one of this name beside the document.
    ChooseFolder(String),
    CancelFile,
}

/// What a step clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Tab(usize),
    /// The button of a tab.
    Close(usize),
    /// A line of the document list.
    Line(usize),
    ListButton,
    MoreTabs,
    /// The text of a pane.
    Text(usize),
    /// A button of the dialog.
    Answer(usize),
}

impl fmt::Display for TabStep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExpectTabs(tabs) => write!(formatter, "expect-tabs {tabs}"),
            Self::ExpectHiddenTabs(count) => write!(formatter, "expect-hidden-tabs {count}"),
            Self::ExpectPlaceholder(text) => write!(formatter, "expect-placeholder {text}"),
            Self::ExpectFilesRead(count) => write!(formatter, "expect-files-read {count}"),
            Self::ExpectSize(width, height) => write!(formatter, "expect-size {width} {height}"),
            Self::ExpectList(documents) => write!(formatter, "expect-list {documents}"),
            Self::ExpectNoList => write!(formatter, "expect-no-list"),
            Self::ExpectDialog(dialog) => write!(formatter, "expect-dialog {dialog}"),
            Self::ExpectWindowBanner(text) => write!(formatter, "expect-window-banner {text}"),
            Self::ExpectNoWindowBanner => write!(formatter, "expect-no-window-banner"),
            Self::ClickWindowBanner(choice) => write!(formatter, "click-window-banner {choice}"),
            Self::ExpectNoDialog => write!(formatter, "expect-no-dialog"),
            Self::CloseWindow => write!(formatter, "close-window"),
            Self::Click(Target::Answer(index)) => write!(formatter, "click-answer {index}"),
            Self::Click(Target::Tab(index)) => write!(formatter, "click-tab {index}"),
            Self::Click(Target::Close(index)) => write!(formatter, "click-close {index}"),
            Self::Click(Target::Line(index)) => write!(formatter, "click-line {index}"),
            Self::Click(Target::ListButton) => write!(formatter, "click-list-button"),
            Self::Click(Target::MoreTabs) => write!(formatter, "click-more-tabs"),
            Self::Click(Target::Text(pane)) => write!(formatter, "click-pane {pane}"),
            Self::ClickBanner(pane, choice, 1) => write!(formatter, "click-banner {pane} {choice}"),
            Self::ClickBanner(pane, choice, _) => {
                write!(formatter, "click-banner-twice {pane} {choice}")
            }
            Self::ClickAnswerTwice(index) => write!(formatter, "click-answer-twice {index}"),
            Self::ChooseFile(path) => write!(formatter, "choose-file {}", path.display()),
            Self::ChooseFolder(name) => write!(formatter, "choose-folder {name}"),
            Self::WaitForFolders(folders) => write!(formatter, "wait-for-folders {folders}"),
            Self::CancelFile => write!(formatter, "cancel-file"),
            Self::ClickCloseTwice(index) => write!(formatter, "click-close-twice {index}"),
        }
    }
}

impl TabStep {
    /// The step, if `command` names one of these.
    pub fn parse(command: &str, argument: &str) -> Option<Result<Self, String>> {
        let bare = match command {
            "expect-no-list" => Some(Self::ExpectNoList),
            "expect-no-window-banner" => Some(Self::ExpectNoWindowBanner),
            "expect-no-dialog" => Some(Self::ExpectNoDialog),
            "close-window" => Some(Self::CloseWindow),
            "cancel-file" => Some(Self::CancelFile),
            "click-list-button" => Some(Self::Click(Target::ListButton)),
            "click-more-tabs" => Some(Self::Click(Target::MoreTabs)),
            _ => None,
        };
        if let Some(bare) = bare {
            let wrong = || format!("{command} takes no argument, got {argument:?}");
            return Some(argument.is_empty().then_some(bare).ok_or_else(wrong));
        }
        if let Some(clicks) = match command {
            "click-banner" => Some(1),
            "click-banner-twice" => Some(2),
            _ => None,
        } {
            let choice = argument.split_once(' ').and_then(|(pane, choice)| {
                Some(Self::ClickBanner(
                    pane.parse().ok()?,
                    choice.to_owned(),
                    clicks,
                ))
            });
            return Some(choice.ok_or_else(|| format!("{command} needs a pane and a choice")));
        }
        let text: Option<fn(String) -> Self> = match command {
            "expect-tabs" => Some(Self::ExpectTabs),
            "expect-list" => Some(Self::ExpectList),
            "expect-placeholder" => Some(Self::ExpectPlaceholder),
            "wait-for-folders" => Some(Self::WaitForFolders),
            "choose-folder" => Some(Self::ChooseFolder),
            "expect-window-banner" => Some(Self::ExpectWindowBanner),
            "click-window-banner" => Some(Self::ClickWindowBanner),
            "expect-dialog" => Some(Self::ExpectDialog),
            "choose-file" => Some(|path| Self::ChooseFile(path.into())),
            _ => None,
        };
        if let Some(make) = text {
            let missing = || format!("{command} needs an argument");
            let text = (!argument.is_empty()).then(|| make(argument.to_owned()));
            return Some(text.ok_or_else(missing));
        }
        if command == "expect-size" {
            let size = argument.split_once(' ');
            let size =
                size.and_then(|(w, h)| Some(Self::ExpectSize(w.parse().ok()?, h.parse().ok()?)));
            return Some(size.ok_or_else(|| {
                format!("expect-size needs a width and a height, got {argument:?}")
            }));
        }
        let make: fn(usize) -> Self = match command {
            "expect-files-read" => Self::ExpectFilesRead,
            "expect-hidden-tabs" => Self::ExpectHiddenTabs,
            "click-tab" => |index| Self::Click(Target::Tab(index)),
            "click-close" => |index| Self::Click(Target::Close(index)),
            "click-line" => |index| Self::Click(Target::Line(index)),
            "click-pane" => |pane| Self::Click(Target::Text(pane)),
            "click-answer" => |index| Self::Click(Target::Answer(index)),
            "click-close-twice" => Self::ClickCloseTwice,
            "click-answer-twice" => Self::ClickAnswerTwice,
            _ => return None,
        };
        let number = argument.parse().map(make);
        Some(number.map_err(|_| format!("{command} needs a number, got {argument:?}")))
    }

    pub fn perform(
        &self,
        shell: &Entity<Shell>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        let shown = shell.read(cx);
        let (target, clicks) = match self {
            Self::ExpectWindowBanner(expected) => {
                let banners = shown.drawn_banner_text(cx)?;
                let found = banners.contains(expected.as_str());
                let wrong = || format!("the banners of the window are {banners:?}");
                return found.then_some(()).ok_or_else(wrong);
            }
            Self::ExpectNoWindowBanner => {
                return same(
                    "the banners of the window are",
                    &shown.drawn_banner_text(cx)?,
                    "",
                );
            }
            Self::ClickWindowBanner(choice) => {
                let bounds = shown.drawn_choice(choice, cx);
                let position = bounds.ok_or("no banner has this choice")?.center();
                click_at(position, window, cx);
                return Ok(());
            }
            Self::ClickBanner(pane, choice, clicks) => {
                let editor = shown.editor_of(*pane).ok_or("there is no such pane")?;
                let bounds = editor.read(cx).drawn_choice(choice);
                let position = bounds.ok_or("no banner has this choice")?.center();
                for _ in 0..*clicks {
                    click_at(position, window, cx);
                }
                return Ok(());
            }
            Self::ExpectTabs(expected) => {
                is_drawn(shown, false)?;
                return same("the tabs are", &panes(shown), expected);
            }
            Self::ExpectHiddenTabs(expected) => {
                let hidden = shown.hidden_tabs();
                return same("hidden tabs:", &hidden.to_string(), &expected.to_string());
            }
            Self::ExpectPlaceholder(_) | Self::ExpectFilesRead(_) | Self::ExpectSize(..) => {
                return self.expect_restored(shown, window, cx);
            }
            Self::ExpectList(_) if !shown.has_list(cx) => {
                return Err("the window shows no document list".to_owned());
            }
            Self::ExpectList(expected) => {
                is_drawn(shown, true)?;
                let focused = shown.focused_line(window);
                if focused.is_some_and(|line| !shown.is_in_view(line)) {
                    return Err("the line that the keyboard is on is out of view".to_owned());
                }
                let (labels, layout) = shown.labels();
                let active = Some((layout.active(), ['[', ']']));
                let lines = written(shown, 0..labels.len(), focused, active);
                return same("the document list has", &lines, expected);
            }
            Self::ExpectNoList if shown.has_list(cx) => {
                return Err("the window shows the document list".to_owned());
            }
            Self::ExpectDialog(expected) => {
                let dialog = shown.dialog().ok_or("the window shows no dialog")?;
                return same("the dialog has", &dialog, expected);
            }
            Self::ExpectNoDialog if shown.dialog().is_some() => {
                return Err("the window shows a dialog".to_owned());
            }
            Self::ExpectNoList | Self::ExpectNoDialog => return Ok(()),
            Self::CloseWindow => {
                if shell.update(cx, |shell, cx| shell.may_close_window(window, cx)) {
                    window.remove_window();
                }
                return Ok(());
            }
            Self::Click(target) => (*target, 1),
            Self::ClickCloseTwice(index) => (Target::Close(*index), 2),
            Self::ClickAnswerTwice(index) => (Target::Answer(*index), 2),
            Self::ChooseFile(path) => return choose_file(Some(path.clone()), cx),
            Self::CancelFile => return choose_file(None, cx),
            Self::ChooseFolder(name) => {
                let editor = shown.editor().read(cx);
                let around = editor.path().and_then(Path::parent);
                let folder = around.ok_or("the document has no file")?.join(name);
                return choose_file(Some(folder), cx);
            }
            Self::WaitForFolders(expected) => {
                return same("the folders are", &folders(shown, window)?, expected);
            }
        };
        let position = target
            .drawn(shown, cx)
            .ok_or("the last frame did not draw it")?;
        if position.x >= window.viewport_size().width {
            return Err("it is outside the window".to_owned());
        }
        for _ in 0..clicks {
            click_at(position, window, cx);
        }
        Ok(())
    }

    /// The steps of what a session brought back.
    fn expect_restored(&self, shown: &Shell, window: &Window, cx: &App) -> Result<(), String> {
        match self {
            Self::ExpectPlaceholder(expected) => {
                let shown = shown.editor().read(cx).missing();
                let shown = shown.ok_or("the document has a text")?;
                let found = shown.contains(expected.as_str());
                found
                    .then_some(())
                    .ok_or_else(|| format!("it is {shown:?}"))
            }
            Self::ExpectFilesRead(expected) => {
                let read = files_read();
                same("files read:", &read.to_string(), &expected.to_string())
            }
            Self::ExpectSize(width, height) => {
                let actual = window.viewport_size();
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a window has a few thousand pixels"
                )]
                let differs =
                    |actual: Pixels, expected: usize| (actual - px(expected as f32)).abs() > px(1.);
                let wrong = differs(actual.width, *width) || differs(actual.height, *height);
                (!wrong)
                    .then_some(())
                    .ok_or_else(|| format!("it is {actual:?}"))
            }
            _ => unreachable!("not a step of a session: {self}"),
        }
    }
}

fn choose_file(file: Option<PathBuf>, cx: &mut App) -> Result<(), String> {
    let missing = || "nothing asks for a file".to_owned();
    file_picker::answer(file, cx)
        .then_some(())
        .ok_or_else(missing)
}

impl Target {
    /// Where the last frame drew it.
    fn drawn(self, shell: &Shell, cx: &App) -> Option<Point<Pixels>> {
        let bounds = match self {
            Self::Tab(index) | Self::Close(index) => shell.drawn_tab(index),
            Self::Line(index) => shell.drawn_line(index),
            Self::ListButton => shell.drawn_list_button(),
            Self::MoreTabs => shell.drawn_more_button(),
            Self::Text(pane) => shell.drawn_text(pane, cx),
            Self::Answer(index) => shell.drawn_answer(index),
        }?;
        Some(if matches!(self, Self::Close(_)) {
            // In the middle of its button.
            point(bounds.right() - px(20.), bounds.center().y)
        } else {
            bounds.center()
        })
    }
}

/// Checks that the last frame drew what the tabs, or the lines of the document
/// list, should have: the name, the folder and the dot.
fn is_drawn(shell: &Shell, in_list: bool) -> Result<(), String> {
    for (index, (label, folder)) in shell.labels().0.iter().enumerate() {
        let mut parts = if in_list {
            shell.drawn_line_parts(index)
        } else {
            shell.drawn_tab_parts(index)
        };
        // The button of a tab.
        if !in_list && parts.pop().is_none() {
            // The bar has no place for this one.
            continue;
        }
        let wanted = 1 + usize::from(folder.is_some()) + usize::from(label.edited);
        if parts.len() != wanted {
            return Err(format!(
                "{} of {wanted} parts of {index} are drawn",
                parts.len()
            ));
        }
        if parts[0].size.width < px(NAME_LEAST) {
            return Err(format!("the name of {index} has no room"));
        }
    }
    Ok(())
}

/// The folders in the list as `wait-for-folders` writes them.
fn folders(shell: &Shell, window: &Window) -> Result<String, String> {
    let (documents, _) = shell.labels();
    let focused = shell.focused_line(window);
    let folders = shell.folder_labels().into_iter().enumerate();
    let folders = folders.map(|(index, folder)| {
        let line = documents.len() + index;
        if shell.drawn_line(line).is_none() {
            return Err(format!("the list does not show {}", folder.name));
        }
        let mark = if focused == Some(line) { ">" } else { "" };
        let around = folder.around.map(|around| format!(" in {around}"));
        let around = around.unwrap_or_default();
        let problem = folder.problem.map(|problem| format!(" ({problem})"));
        let problem = problem.unwrap_or_default();
        Ok(format!("{mark}{}{around}{problem}", folder.name))
    });
    let folders = folders.collect::<Result<Vec<_>, _>>()?;
    Ok(if folders.is_empty() {
        "none".to_owned()
    } else {
        folders.join(" | ")
    })
}

fn same(what: &str, actual: &str, expected: &str) -> Result<(), String> {
    let wrong = || format!("{what} {actual}");
    (actual == expected).then_some(()).ok_or_else(wrong)
}

/// The documents of `tabs` as `expect-tabs` writes them, with a mark at the one
/// at `selected`, and the ones in `shown` with the brackets there.
fn written(
    shell: &Shell,
    tabs: Range<usize>,
    selected: Option<usize>,
    shown: Option<(usize, [char; 2])>,
) -> String {
    let (labels, _) = shell.labels();
    let tabs = labels.iter().enumerate().skip(tabs.start).take(tabs.len());
    let tabs = tabs.map(|(index, (label, folder))| {
        let folder = folder.as_ref().map(|folder| format!(" in {folder}"));
        let folder = folder.unwrap_or_default();
        let dot = if label.edited { " *" } else { "" };
        let mark = if selected == Some(index) { ">" } else { "" };
        let tab = format!("{}{folder}{dot}", label.name);
        match shown {
            Some((shown, [open, close])) if shown == index => format!("{mark}{open}{tab}{close}"),
            _ => format!("{mark}{tab}"),
        }
    });
    tabs.collect::<Vec<_>>().join(" | ")
}

/// The panes with their tabs.
pub(super) fn panes(shell: &Shell) -> String {
    let (_, layout) = shell.labels();
    let panes = (0..layout.panes()).map(|pane| {
        let brackets = if pane == layout.focused() {
            ['[', ']']
        } else {
            ['(', ')']
        };
        let shown = Some((layout.shown(pane), brackets));
        written(shell, layout.tabs(pane), None, shown)
    });
    panes.collect::<Vec<_>>().join(" || ")
}

#[cfg(test)]
mod tests {
    use super::TabStep;

    #[test]
    fn each_step_is_written_as_it_is_read() {
        for text in [
            "expect-tabs [a] | b *",
            "expect-hidden-tabs 2",
            "expect-list >[a] | b",
            "expect-placeholder a.txt",
            "expect-files-read 2",
            "expect-size 700 500",
            "expect-no-list",
            "click-tab 1",
            "click-close 0",
            "click-line 1",
            "click-list-button",
            "click-more-tabs",
            "click-close-twice 1",
            "click-pane 1",
            "expect-dialog Save? | [Save]",
            "expect-no-dialog",
            "close-window",
            "click-answer 2",
            "click-answer-twice 1",
            "click-banner 1 Save as",
            "expect-window-banner Upper case is off",
            "expect-no-window-banner",
            "click-window-banner Turn plugins on",
            "click-banner-twice 0 Reload",
            "choose-file a b.txt",
            "cancel-file",
            "choose-folder a b",
            "wait-for-folders >a | b in c (missing)",
        ] {
            let (command, argument) = text.split_once(' ').unwrap_or((text, ""));
            let step = TabStep::parse(command, argument).map(|step| step.map(|s| s.to_string()));
            assert_eq!(step, Some(Ok(text.to_owned())));
        }
    }

    #[test]
    fn a_wrong_argument_is_an_error() {
        for (command, argument) in [
            ("click-tab", "x"),
            ("click-more-tabs", "1"),
            ("expect-tabs", ""),
        ] {
            let step = TabStep::parse(command, argument);
            assert!(matches!(step, Some(Err(_))), "{command}");
        }
        assert_eq!(TabStep::parse("type", "x"), None);
    }
}
