//! OS calls of the Pleat benchmark that have no safe API (plan increment 4d):
//! the monotonic clock that the harness and the editor share, and OS-level
//! key injection (uinput on Linux, `SendInput` on Windows).
//!
//! This is the only crate of the workspace that may use `unsafe` (project
//! exception in `AGENTS.md`). Each unsafe block does one FFI call and states
//! why it is sound.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use windows as platform;

/// The monotonic clock that separate processes share, in nanoseconds from an
/// unspecified start: `CLOCK_MONOTONIC` on Linux, which `std::time::Instant`
/// also reads, and `QueryPerformanceCounter` on Windows, which `Instant`
/// also reads. `None` where the clock cannot be read or on other systems.
#[must_use]
pub fn mono_now_ns() -> Option<u64> {
    #[cfg(any(target_os = "linux", windows))]
    {
        platform::mono_now_ns()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// Types the X key through the OS, as a keyboard would. The keys go to the
/// window with keyboard focus, whatever it is.
pub struct Injector {
    #[cfg(any(target_os = "linux", windows))]
    inner: platform::Injector,
}

impl Injector {
    /// Creates the injector. On Linux this creates a virtual keyboard through
    /// `/dev/uinput` and waits until the compositor can have picked it up.
    ///
    /// # Errors
    ///
    /// A message when the device cannot be created, for example without
    /// write access to `/dev/uinput`, or on other systems.
    pub fn new() -> Result<Self, String> {
        #[cfg(any(target_os = "linux", windows))]
        {
            Ok(Self {
                inner: platform::Injector::new()?,
            })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            Err("OS-level key injection needs Linux or Windows".to_owned())
        }
    }

    /// Presses and releases X once. Returns the input time on the clock of
    /// [`mono_now_ns`], taken right before the press is handed to the OS.
    ///
    /// # Errors
    ///
    /// A message when the OS does not take the key or the clock cannot be
    /// read.
    pub fn type_key(&mut self) -> Result<u64, String> {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.inner.type_key()
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            Err("OS-level key injection needs Linux or Windows".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mono_now_ns;

    #[test]
    fn the_shared_clock_is_monotonic_and_matches_instant() {
        let Some(first) = mono_now_ns() else {
            return;
        };
        let start = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let elapsed = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let second = mono_now_ns().unwrap_or(0);
        assert!(second >= first);
        // The same clock as Instant: the two spans agree within 5 ms.
        assert!((second - first).abs_diff(elapsed) < 5_000_000);
    }
}
