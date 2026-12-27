//! What the plugins of the window used, and a profile of a part of a session
//! (R-040, plan increment 14c). Both are shown as a new document, so that the
//! user can search, copy and save them. Neither has text of a document.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use crate::strings;
use pleat_plugins::Metrics;

/// A profile that runs.
pub(super) struct Profile {
    begin: Instant,
    texts: Texts,
}

/// How long the texts of the window took in its frames.
#[derive(Clone, Copy, Default)]
struct Texts {
    count: u32,
    time: Duration,
    longest: Duration,
}

impl Profile {
    pub(super) fn new() -> Self {
        Self {
            begin: Instant::now(),
            texts: Texts::default(),
        }
    }

    /// A frame has laid out and painted a text in this time.
    pub(super) fn painted(&mut self, took: Duration) {
        self.texts.add(took);
    }

    /// The document of a profile that ends now.
    pub(super) fn report<'a>(&self, plugins: impl Iterator<Item = (&'a str, Metrics)>) -> String {
        profile(self.begin.elapsed(), self.texts, plugins)
    }
}

impl Texts {
    fn add(&mut self, took: Duration) {
        self.count = self.count.saturating_add(1);
        self.time += took;
        self.longest = self.longest.max(took);
    }
}

fn profile<'a>(
    took: Duration,
    texts: Texts,
    plugins: impl Iterator<Item = (&'a str, Metrics)>,
) -> String {
    let mut report = strings::profile_of(&took.as_secs_f64()) + "\n\n";
    let average = texts.time.checked_div(texts.count).unwrap_or_default();
    // Writing to a string does not fail.
    let _ = writeln!(report, "{}", strings::texts_drawn(&texts.count));
    if texts.count > 0 {
        let _ = writeln!(
            report,
            "{}",
            strings::time_of_a_text(&milliseconds(average), &milliseconds(texts.longest))
        );
    }
    let mut used = plugins
        .filter(|(_, metrics)| metrics.starts + metrics.calls > 0)
        .peekable();
    if used.peek().is_none() {
        let _ = writeln!(report, "\n{}", strings::NO_PLUGIN_RAN);
    }
    for (id, metrics) in used {
        describe(&mut report, id, &metrics);
    }
    report
}

/// The document with the metrics of the plugins since the window has them.
pub(super) fn metrics<'a>(plugins: impl Iterator<Item = (&'a str, Metrics)>) -> String {
    let mut report = strings::METRICS.to_owned() + "\n";
    let mut plugins = plugins.peekable();
    if plugins.peek().is_none() {
        let _ = writeln!(report, "\n{}", strings::NO_PLUGIN);
    }
    for (id, metrics) in plugins {
        describe(&mut report, id, &metrics);
    }
    report
}

fn describe(report: &mut String, id: &str, metrics: &Metrics) {
    let _ = writeln!(report, "\n{id}");
    if metrics.starts + metrics.calls == 0 {
        let _ = writeln!(report, "  {}", strings::NOT_STARTED);
        return;
    }
    if metrics.starts > 0 {
        let activation = milliseconds(metrics.activation);
        let _ = writeln!(
            report,
            "  {}",
            strings::starts(&metrics.starts, &activation)
        );
    }
    let _ = writeln!(
        report,
        "  {}",
        strings::calls(&metrics.calls, &metrics.failed)
    );
    if metrics.calls > 0 {
        let (all, longest) = (milliseconds(metrics.time), milliseconds(metrics.longest));
        let _ = writeln!(report, "  {}", strings::time_of_calls(&all, &longest));
    }
    if let Some(fuel) = metrics.fuel {
        let _ = writeln!(report, "  {}", strings::fuel(&fuel));
    }
    if let Some(memory) = metrics.memory {
        // As the settings count.
        let _ = writeln!(
            report,
            "  {}",
            strings::memory(&(memory / 1_000_000), &(memory / 100_000 % 10))
        );
    }
}

fn milliseconds(time: Duration) -> String {
    strings::milliseconds(&(time.as_secs_f64() * 1_000.))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pleat_plugins::Metrics;

    use super::{Texts, metrics, profile};

    const USED: Metrics = Metrics {
        starts: 2,
        activation: Duration::from_micros(3_240),
        calls: 5,
        failed: 1,
        time: Duration::from_millis(12),
        longest: Duration::from_micros(6_100),
        fuel: Some(123_456),
        memory: Some(1_310_720),
    };
    const UNUSED: Metrics = Metrics {
        starts: 0,
        activation: Duration::ZERO,
        calls: 0,
        failed: 0,
        time: Duration::ZERO,
        longest: Duration::ZERO,
        fuel: None,
        memory: None,
    };

    #[test]
    fn the_metrics_name_each_plugin() {
        let plugins = [("example.a", USED), ("example.b", UNUSED)];
        assert_eq!(
            metrics(plugins.into_iter()),
            "Metrics of the plugins of this window

example.a
  starts: 2, the last took 3.2 ms
  calls: 5, 1 failed
  time: 12.0 ms, the longest call 6.1 ms
  fuel: 123456
  memory: 1.3 MB

example.b
  not started
"
        );
        let none = metrics(std::iter::empty());
        assert!(none.ends_with("\n\nNo plugin is installed or on\n"));
    }

    #[test]
    fn a_profile_names_only_the_plugins_that_ran() {
        let mut texts = Texts::default();
        texts.add(Duration::from_millis(1));
        texts.add(Duration::from_millis(4));
        // It started before, and has not got to a call that failed or is
        // metered.
        let native = Metrics {
            calls: 1,
            time: Duration::from_millis(1),
            longest: Duration::from_millis(1),
            ..UNUSED
        };
        let plugins = [("example.a", UNUSED), ("example.b", native)];
        let took = Duration::from_millis(12_340);
        assert_eq!(
            profile(took, texts, plugins.into_iter()),
            "Profile of 12.3 s

texts drawn: 2
time of a text: 2.5 ms on average, the longest 4.0 ms

example.b
  calls: 1, 0 failed
  time: 1.0 ms, the longest call 1.0 ms
"
        );
        let none = profile(took, Texts::default(), [("example.a", UNUSED)].into_iter());
        assert_eq!(
            none,
            "Profile of 12.3 s\n\ntexts drawn: 0\n\nNo plugin ran\n"
        );
    }
}
