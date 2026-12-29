//! One launch of the measured program.

use std::fs;
use std::path::PathBuf;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use super::POLL;
use crate::events::{self, Event};
use crate::sampler;

/// A running program. Killed and reaped on drop.
pub(super) struct Launch {
    pub(super) child: Child,
    pub(super) events: PathBuf,
    /// The launch's own recovery store, which it created: it goes with the
    /// launch, so no later run finds it in the way.
    pub(super) recovery: PathBuf,
    pub(super) start_wall_ns: u64,
    pub(super) start: Instant,
}

impl Drop for Launch {
    fn drop(&mut self) {
        // The whole tree, also when the program itself has exited early.
        // Children must be younger than the launch; 2 s allows for clock granularity.
        let launched_ms = (self.start_wall_ns / 1_000_000).saturating_sub(2_000);
        sampler::kill_tree(self.child.id(), launched_ms);
        // The program may have exited already; then both calls are harmless.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.events);
        let _ = fs::remove_dir_all(&self.recovery);
    }
}

impl Launch {
    fn read_events(&self) -> Result<Vec<Event>, String> {
        match fs::read_to_string(&self.events) {
            Ok(text) => events::parse(&text).map_err(|error| error.to_string()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(format!("{}: {error}", self.events.display())),
        }
    }

    /// Waits until `done` holds for the events, the program exits, or the deadline passes.
    pub(super) fn wait_until(
        &mut self,
        what: &str,
        timeout: Duration,
        done: impl Fn(&[Event]) -> bool,
    ) -> Result<Vec<Event>, String> {
        let deadline = Instant::now() + timeout;
        loop {
            // A program that exited or missed the deadline fails the run,
            // even if its events are complete: it must run until killed.
            let exited = self.child.try_wait().map_err(|error| error.to_string())?;
            if let Some(status) = exited {
                return Err(format!("the program exited ({status}) before {what}"));
            }
            let events = self.read_events()?;
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout after {} ms waiting for {what}",
                    timeout.as_millis()
                ));
            }
            if done(&events) {
                return Ok(events);
            }
            thread::sleep(POLL);
        }
    }

    pub(super) fn wait_ready(&mut self, timeout: Duration) -> Result<Event, String> {
        let events = self.wait_until("ready", timeout, |events| {
            events.iter().any(|event| event.kind == "ready")
        })?;
        events
            .into_iter()
            .find(|event| event.kind == "ready")
            .ok_or_else(|| "no ready event".to_owned())
    }

    /// Fails if Pleat logged a warning or an error, such as a plugin that does
    /// not load: the run then measured something else.
    pub(super) fn no_problem_in_log(&self) -> Result<(), String> {
        let Ok(files) = fs::read_dir(self.recovery.join("logs")) else {
            return Ok(());
        };
        for file in files.flatten() {
            let text = fs::read_to_string(file.path()).unwrap_or_default();
            let problem = text.lines().find(|line| {
                line.contains(r#""level":"warning""#) || line.contains(r#""level":"error""#)
            });
            if let Some(problem) = problem {
                return Err(format!("the program logged a problem: {problem}"));
            }
        }
        Ok(())
    }

    pub(super) fn alive(&mut self) -> Result<(), String> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(format!(
                "the program exited ({status}) during the measurement"
            )),
            Err(error) => Err(error.to_string()),
        }
    }
}
