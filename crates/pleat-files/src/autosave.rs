//! When an optional autosave is due (spec R-009, plan increment 8e): a set
//! time after the last edit. Off by default. The save itself is
//! [`crate::save_unattended`].

use std::time::{Duration, Instant};

/// How long after the last edit an autosave is due (spec R-009).
pub const DEFAULT_DELAY: Duration = Duration::from_secs(30);

/// When the next autosave of a document is due. It holds only instants
/// given to it, so tests drive it with their own clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Autosave {
    /// None: autosave is off.
    delay: Option<Duration>,
    /// The last edit since the last save.
    last: Option<Instant>,
}

impl Autosave {
    /// Autosave that is on: `delay` after the last edit.
    #[must_use]
    pub const fn after(delay: Duration) -> Self {
        Self {
            delay: Some(delay),
            last: None,
        }
    }

    /// Turns autosave on with `delay`, or off without one. An edit that waits
    /// goes on waiting, from its own time.
    pub const fn set_delay(&mut self, delay: Option<Duration>) {
        self.delay = delay;
    }

    /// The text changed at `now`.
    pub const fn edited(&mut self, now: Instant) {
        self.last = Some(now);
    }

    /// When the next autosave is due. None when autosave is off or no edit
    /// waits for one.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        Some(self.last? + self.delay?)
    }

    /// Whether an autosave is due at `now`.
    #[must_use]
    pub fn is_due(&self, now: Instant) -> bool {
        self.deadline().is_some_and(|deadline| now >= deadline)
    }

    /// No edit waits: the text was saved, or it is another document's.
    pub const fn clear(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Autosave, DEFAULT_DELAY};

    #[test]
    fn a_new_delay_holds_for_the_edit_that_waits() {
        let start = Instant::now();
        let mut autosave = Autosave::default();
        autosave.edited(start);
        assert_eq!(autosave.deadline(), None);
        let delay = Duration::from_secs(2);
        autosave.set_delay(Some(delay));
        assert_eq!(autosave.deadline(), Some(start + delay));
        autosave.set_delay(None);
        assert_eq!(autosave.deadline(), None);
    }

    #[test]
    fn autosave_is_off_by_default() {
        let mut autosave = Autosave::default();
        autosave.edited(Instant::now());
        assert_eq!(autosave.deadline(), None);
    }

    #[test]
    fn a_save_is_due_30_s_after_the_last_edit() {
        let start = Instant::now();
        let mut autosave = Autosave::after(DEFAULT_DELAY);
        assert_eq!(autosave.deadline(), None);
        autosave.edited(start);
        assert_eq!(autosave.deadline(), Some(start + Duration::from_secs(30)));
        // Each edit moves it, however long the typing goes on.
        for second in 1..=120 {
            let now = start + Duration::from_secs(second);
            assert!(!autosave.is_due(now));
            autosave.edited(now);
        }
        assert!(!autosave.is_due(start + Duration::from_millis(149_999)));
        assert!(autosave.is_due(start + Duration::from_secs(150)));
        // Saved: nothing is due until the next edit.
        autosave.clear();
        assert_eq!(autosave.deadline(), None);
        autosave.edited(start);
        assert_eq!(autosave.deadline(), Some(start + Duration::from_secs(30)));
    }

    #[test]
    fn the_delay_is_a_parameter() {
        let start = Instant::now();
        let mut autosave = Autosave::after(Duration::from_secs(5));
        autosave.edited(start);
        assert!(!autosave.is_due(start + Duration::from_millis(4999)));
        assert!(autosave.is_due(start + Duration::from_secs(5)));
    }
}
