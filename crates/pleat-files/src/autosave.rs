//! When an optional autosave is due (spec R-009, plan increment 8e): a set
//! time after the last edit. Off by default. The save itself is
//! [`crate::save_unattended`].

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Autosave, DEFAULT_DELAY};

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
