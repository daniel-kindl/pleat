//! The questions for a file, of Open and of Save As: the dialogs of the platform,
//! or the answers of a smoke script, which cannot press the buttons of those.

use std::path::{Path, PathBuf};

use async_channel::Sender;
use gpui::{App, Global, PathPromptOptions, Task};

/// What the user chooses: a file, none after a cancel, or what went wrong.
type Chosen = Result<Option<PathBuf>, String>;

/// Takes the place of the dialogs, with the question that waits for an answer.
#[derive(Default)]
struct Scripted(Option<Sender<Option<PathBuf>>>);

impl Global for Scripted {}

/// From now on, [`answer`] answers the questions.
pub fn script(cx: &mut App) {
    cx.set_global(Scripted::default());
}

/// Answers the question that waits: with a file, or none for a cancel. Says
/// whether there was one.
pub fn answer(file: Option<PathBuf>, cx: &mut App) -> bool {
    let waiting = cx.default_global::<Scripted>().0.take();
    waiting.is_some_and(|waiting| waiting.try_send(file).is_ok())
}

/// The answer of a script, if one runs. `closed` says that there is none.
fn scripted(closed: &'static str, cx: &mut App) -> Option<Task<Chosen>> {
    if !cx.has_global::<Scripted>() {
        return None;
    }
    let (sender, chosen) = async_channel::bounded(1);
    cx.global_mut::<Scripted>().0 = Some(sender);
    Some(cx.spawn(async move |_| chosen.recv().await.map_err(|_| closed.to_owned())))
}

/// Asks for a file to open.
pub(super) fn ask_to_open(cx: &mut App) -> Task<Chosen> {
    let closed = "The open dialog closed without an answer";
    if let Some(answer) = scripted(closed, cx) {
        return answer;
    }
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    cx.spawn(async move |_| match chosen.await {
        Ok(Ok(files)) => Ok(files.and_then(|files| files.into_iter().next())),
        Ok(Err(error)) => Err(format!("Cannot show the open dialog: {error:#}")),
        Err(_) => Err(closed.to_owned()),
    })
}

/// Asks where to save.
pub(super) fn ask(directory: &Path, name: Option<&str>, cx: &mut App) -> Task<Chosen> {
    let closed = "The save dialog closed without an answer";
    if let Some(answer) = scripted(closed, cx) {
        return answer;
    }
    let chosen = cx.prompt_for_new_path(directory, name);
    cx.spawn(async move |_| match chosen.await {
        Ok(Ok(file)) => Ok(file),
        Ok(Err(error)) => Err(format!("Cannot show the save dialog: {error:#}")),
        Err(_) => Err(closed.to_owned()),
    })
}
