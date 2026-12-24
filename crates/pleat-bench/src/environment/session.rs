//! Whether the session was unlocked and visible over the runs.

use std::collections::BTreeMap;

/// Whether the session can give valid measurements. A locked session, a
/// display that is off, or a suspended machine changes startup and idle CPU
/// (plan, Risks), so such a run is not valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState {
    /// Unlocked, with the display on, and never suspended while watched.
    Active,
    /// The session is or was locked.
    Locked,
    /// The display is or was off.
    DisplayOff,
    /// The machine entered Modern Standby or stopped the watcher for longer
    /// than [`MAX_GAP_MS`].
    Standby,
    /// The state could not be detected, with the reason.
    Unknown(String),
}

impl SessionState {
    /// Short description for messages and the manifest.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Active => "active".to_owned(),
            Self::Locked => "locked".to_owned(),
            Self::DisplayOff => "display off".to_owned(),
            Self::Standby => "suspended or in Modern Standby".to_owned(),
            Self::Unknown(reason) => format!("unknown ({reason})"),
        }
    }
}

/// The longest gap, in milliseconds, from the start of one lock read of the
/// session watcher to the end of the next (it polls every 250 ms). A longer gap means the machine was
/// suspended or the watcher stalled; either way a lock in the gap could be
/// missed, so the run is rejected. Unlocking takes longer than this.
pub const MAX_GAP_MS: i64 = 1_000;

/// The session state from the `key=value` counts of the Windows session
/// watcher, from its start until it printed them:
///
/// - `display_first`: the first display status (0 off, 1 on, 2 dimmed;
///   negative when Windows did not report it);
/// - `display_off`: how often the display status was off;
/// - `locked` and `lock_unknown`: how many polls found the session of the
///   watcher locked, or could not read its lock state;
/// - `max_gap_ms`: the longest time between two polls;
/// - `standby_entries`: the Modern Standby entries (Kernel-Power event 506)
///   in the System log after the start;
/// - `log_continuous`: 1 when the System log kept every record since the
///   start.
#[must_use]
pub fn session_state(values: &BTreeMap<String, String>) -> SessionState {
    let number = |key: &str| values.get(key).and_then(|value| value.parse::<i64>().ok());
    let counts = [
        "display_first",
        "display_off",
        "locked",
        "lock_unknown",
        "max_gap_ms",
        "standby_entries",
        "log_continuous",
    ]
    .map(number);
    let [
        Some(display_first),
        Some(display_off),
        Some(locked),
        Some(lock_unknown),
        Some(max_gap_ms),
        Some(standby),
        Some(log_continuous),
    ] = counts
    else {
        return SessionState::Unknown("the session watcher gave no counts".to_owned());
    };
    if locked > 0 {
        SessionState::Locked
    } else if standby > 0 || max_gap_ms > MAX_GAP_MS {
        SessionState::Standby
    } else if display_first == 0 || display_off > 0 {
        SessionState::DisplayOff
    } else if !matches!(display_first, 1 | 2) {
        SessionState::Unknown(format!("display status {display_first}"))
    } else if lock_unknown > 0 {
        SessionState::Unknown("the lock state could not be read".to_owned())
    } else if log_continuous != 1 {
        SessionState::Unknown("the System log lost records".to_owned())
    } else {
        SessionState::Active
    }
}

/// A session state with the watcher counts it came from, which messages
/// show so that each detector can be checked on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionReading {
    /// The state.
    pub state: SessionState,
    /// The counts as `key=value` pairs separated by spaces; empty when the
    /// watcher gave none.
    pub counts: String,
}

impl SessionReading {
    /// A state without counts.
    #[must_use]
    pub fn without_counts(state: SessionState) -> Self {
        Self {
            state,
            counts: String::new(),
        }
    }
}

/// Watches the session from before the first run until after the last, so
/// a lock, a display that turns off or a suspend in between is seen.
#[derive(Debug)]
pub struct SessionWatch {
    #[cfg(windows)]
    watcher: Option<super::platform::Watcher>,
}

impl SessionWatch {
    /// Stops watching and returns the state over the whole watch.
    #[must_use]
    pub fn finish(self) -> SessionReading {
        #[cfg(windows)]
        {
            self.watcher.map_or_else(
                || {
                    SessionReading::without_counts(SessionState::Unknown(
                        "the session watcher did not start".to_owned(),
                    ))
                },
                super::platform::Watcher::finish,
            )
        }
        #[cfg(not(windows))]
        {
            SessionReading::without_counts(SessionState::Unknown(
                "the session is watched only on Windows".to_owned(),
            ))
        }
    }
}

/// Starts watching the session and returns the watch with the state at the
/// start. `None` where the check does not apply: only Windows runs are
/// checked (plan, Risks).
#[must_use]
pub fn watch_session() -> Option<(SessionWatch, SessionReading)> {
    #[cfg(windows)]
    {
        let (watcher, reading) = super::platform::Watcher::start();
        Some((SessionWatch { watcher }, reading))
    }
    #[cfg(not(windows))]
    {
        None
    }
}
