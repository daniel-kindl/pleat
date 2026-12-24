//! The check that the session stays unlocked and visible over the runs.

use crate::environment::{self, SessionReading, SessionState, SessionWatch};

/// How the launcher checks the session state from before the first run until
/// after the last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionCheck {
    /// Watch it with [`environment::watch_session`].
    Detect,
    /// Do not check. The report is not gate evidence.
    Skip,
    /// Use these states instead of detecting them (tests use it). The
    /// report is not gate evidence.
    Given {
        /// State before the runs.
        before: SessionState,
        /// State over the runs.
        after: SessionState,
    },
}

/// An error unless `state` is active. `during` is false before the runs.
fn require_active(reading: &SessionReading, during: bool) -> Result<(), String> {
    if reading.state == SessionState::Active {
        return Ok(());
    }
    Err(format!(
        "session {} {} the runs: measurements need an unlocked session with the display on; open the lid, unlock and keep the display on, then run again, or give --no-session-check (not gate evidence){}{}",
        reading.state.describe(),
        if during { "during" } else { "before" },
        if during {
            " (the measurements of this run are discarded)"
        } else {
            ""
        },
        if reading.counts.is_empty() {
            String::new()
        } else {
            format!("; watcher counts: {}", reading.counts)
        }
    ))
}

/// Checks the session before the runs and, when detected, keeps watching it.
pub(super) fn start_session_watch(check: &SessionCheck) -> Result<Option<SessionWatch>, String> {
    match check {
        SessionCheck::Skip => Ok(None),
        SessionCheck::Given { before, .. } => {
            require_active(&SessionReading::without_counts(before.clone()), false).map(|()| None)
        }
        SessionCheck::Detect => match environment::watch_session() {
            // Dropping the watch on the error stops the watcher.
            Some((watch, reading)) => require_active(&reading, false).map(|()| Some(watch)),
            None => Ok(None),
        },
    }
}

/// Checks the session over the runs and returns the manifest's
/// `session_state`, adding a reason when the report is not gate evidence.
pub(super) fn finish_session_watch(
    check: &SessionCheck,
    watch: Option<SessionWatch>,
    reasons: &mut Vec<String>,
) -> Result<String, String> {
    Ok(match (check, watch) {
        (SessionCheck::Skip, _) => {
            reasons.push("the session state was not checked".to_owned());
            "not checked".to_owned()
        }
        (SessionCheck::Given { after, .. }, _) => {
            require_active(&SessionReading::without_counts(after.clone()), true)?;
            reasons.push("the session state was given, not detected".to_owned());
            "given".to_owned()
        }
        (SessionCheck::Detect, Some(watch)) => {
            require_active(&watch.finish(), true)?;
            "active from before the first run until after the last".to_owned()
        }
        (SessionCheck::Detect, None) => "not applicable".to_owned(),
    })
}
