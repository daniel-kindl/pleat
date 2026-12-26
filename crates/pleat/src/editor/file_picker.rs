//! The question for the file of a Save As: the dialog of the platform, or the
//! answers of a smoke script, which cannot press the buttons of that dialog.

use std::path::{Path, PathBuf};

use async_channel::Sender;
use gpui::{App, Global, Task};

/// Takes the place of the dialog, with the question that waits for an answer.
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

/// The file that the user chooses, none after a cancel, or what went wrong.
pub(super) fn ask(
    directory: &Path,
    name: Option<&str>,
    cx: &mut App,
) -> Task<Result<Option<PathBuf>, String>> {
    let closed = || "The save dialog closed without an answer".to_owned();
    if cx.has_global::<Scripted>() {
        let (sender, chosen) = async_channel::bounded(1);
        cx.global_mut::<Scripted>().0 = Some(sender);
        return cx.spawn(async move |_| chosen.recv().await.map_err(|_| closed()));
    }
    let chosen = cx.prompt_for_new_path(directory, name);
    cx.spawn(async move |_| match chosen.await {
        Ok(Ok(file)) => Ok(file),
        Ok(Err(error)) => Err(format!("Cannot show the save dialog: {error:#}")),
        Err(_) => Err(closed()),
    })
}
