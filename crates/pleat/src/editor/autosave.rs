//! Autosave in the editor (plan increment 8e, spec R-009): off by default;
//! when on, the text is saved 30 s after the last edit.
//!
//! An autosave is never the user's choice: it writes only the document's
//! own file, and only while that file is as the document knows it. A
//! conflict, a deleted file, a file that another window has open, recovered
//! edits and an untitled document wait for the user.

use std::fmt::Display;
use std::path::Path;
use std::time::Instant;

use gpui::{Context, Window};
use pleat_files::autosave::{Autosave, DEFAULT_DELAY};

use super::Editor;
use super::document::format_name;
use crate::save_target::SaveError;

/// Turns autosave on with `on`. The configuration file comes with R-026.
const AUTOSAVE_ENV: &str = "PLEAT_AUTOSAVE";

/// The autosave state of the editor's document.
#[derive(Default)]
pub struct AutosaveState {
    schedule: Autosave,
    /// Whether a timer task waits for the schedule's deadline.
    timer_running: bool,
}

impl AutosaveState {
    pub fn new() -> Self {
        let on = std::env::var_os(AUTOSAVE_ENV).is_some_and(|value| value == "on");
        Self {
            schedule: if on {
                Autosave::after(DEFAULT_DELAY)
            } else {
                Autosave::default()
            },
            timer_running: false,
        }
    }
}

impl Editor {
    /// The text changed: an autosave is due after the delay, if the text
    /// differs from the file. Another document's text, just opened, does not.
    pub(super) fn schedule_autosave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_modified() {
            self.cancel_autosave();
            return;
        }
        self.autosave.schedule.edited(Instant::now());
        self.run_autosave_timer(window, cx);
    }

    /// No edit waits for an autosave: the text is what its file holds.
    pub(super) fn cancel_autosave(&mut self) {
        self.autosave.schedule.clear();
    }

    /// Starts the one task that waits for the schedule's deadlines, unless
    /// it runs. It ends when no edit waits, so an idle editor runs no timer.
    fn run_autosave_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut deadline) = self.autosave.schedule.deadline() else {
            return;
        };
        if self.autosave.timer_running {
            return;
        }
        self.autosave.timer_running = true;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let wait = deadline.saturating_duration_since(Instant::now());
                cx.background_executor().timer(wait).await;
                match this.update_in(cx, Self::autosave_if_due) {
                    Ok(Some(next)) => deadline = next,
                    Ok(None) | Err(_) => break,
                }
            }
        })
        .detach();
    }

    /// Saves if an autosave is due; returns the next deadline, or None when
    /// no edit waits.
    fn autosave_if_due(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Instant> {
        let now = Instant::now();
        if self.autosave.schedule.is_due(now) {
            if self.marked_range.is_some() {
                // Text an input method still composes is not the user's yet.
                self.autosave.schedule.edited(now);
            } else {
                self.cancel_autosave();
                self.autosave_now(window, cx);
            }
        }
        let next = self.autosave.schedule.deadline();
        if next.is_none() {
            self.autosave.timer_running = false;
        }
        next
    }

    /// Saves the text to its file, unless the user has something to decide
    /// first. A failure is shown once and leaves the text unsaved; the next
    /// edit schedules another try.
    fn autosave_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offer_pending = self.target.utf8_destination().is_some();
        if self.read_only.is_some() || !self.is_in_step() || offer_pending {
            return;
        }
        let path = self.path().map(Path::to_path_buf);
        if path.is_some_and(|path| self.refuse_open_elsewhere(&path, window, cx)) {
            return;
        }
        let Some(result) = self.target.autosave(&self.buffer.text()) else {
            return;
        };
        let name = self.document_name();
        match result {
            Ok(()) => {
                let format = format_name(self.target.format());
                self.saved(format!("Autosaved {name} as {format}"), window, cx);
            }
            Err(SaveError::Conflict) => {
                // Shows the conflict or the deleted file, with its choices.
                self.check_file(window, cx);
                if self.is_in_step() {
                    // The file is back as it was: try again later.
                    self.schedule_autosave(window, cx);
                }
            }
            Err(SaveError::Unrepresentable(error)) => {
                self.report(failure(&name, &error, "Ctrl+S: save another way"), cx);
            }
            Err(SaveError::Write(error)) => {
                self.report(failure(&name, &error, "Ctrl+Shift+S: save as"), cx);
            }
        }
    }
}

/// Says that the file `name` was not autosaved, why, and what the user can
/// do (AC-009: the path and the reason).
fn failure(name: &str, reason: &dyn Display, choice: &str) -> String {
    format!("Cannot autosave {name}: {reason}. {choice}")
}

#[cfg(test)]
mod tests {
    use pleat_files::{FileFormat, TextEncoding, encode};

    use super::failure;

    #[test]
    fn a_failed_autosave_names_the_path_and_the_reason() {
        let format = FileFormat {
            encoding: TextEncoding::ShiftJis,
            bom: false,
        };
        let Err(error) = encode("é\n", format) else {
            panic!("Shift_JIS has no é");
        };
        let message = failure("/a.txt", &error, "Ctrl+S: save another way");
        assert_eq!(
            message,
            format!("Cannot autosave /a.txt: {error}. Ctrl+S: save another way")
        );
        assert!(message.contains('é'), "{message}");
    }
}
