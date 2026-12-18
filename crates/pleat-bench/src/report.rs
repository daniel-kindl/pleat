//! The benchmark report and its environment manifest, written as JSON.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Format name of the report, the value of [`Report::format`].
pub const REPORT_FORMAT: &str = "pleat-bench-report v1";

/// Value of a manifest field that could not be detected.
pub const UNAVAILABLE: &str = "unavailable";

/// The environment manifest (spec §5, benchmark protocol). Each field holds
/// the detected value, a value given with `--set`, or [`UNAVAILABLE`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// OS name and build.
    pub os_build: String,
    /// Kernel version.
    pub kernel: String,
    /// CPU model.
    pub cpu: String,
    /// Installed memory.
    pub memory: String,
    /// GPU model.
    pub gpu: String,
    /// GPU driver and version.
    pub gpu_driver: String,
    /// Compositor or window manager and session type.
    pub compositor: String,
    /// Power profile or plan.
    pub power_profile: String,
    /// Display resolution and refresh rate.
    pub display_mode: String,
    /// Rust toolchain.
    pub toolchain: String,
    /// Session state from before the first run until after the last, on
    /// Windows: an unlocked session with the display on. `not applicable` elsewhere, `not checked`
    /// with `--no-session-check`. Absent in reports from before the check.
    #[serde(default)]
    pub session_state: String,
    /// Commit of the measured candidate.
    pub candidate_commit: String,
    /// Commit of the accepted baseline.
    pub baseline_commit: String,
    /// How the file cache was evicted before cold runs.
    pub cache_eviction: String,
    /// Fixture version, such as `fixtures-v1`.
    pub fixtures_version: String,
    /// SHA-256 of each fixture, by file name.
    pub fixture_hashes: BTreeMap<String, String>,
}

impl Manifest {
    /// Sets a field by its JSON name. Returns `false` for an unknown or map field.
    pub fn set(&mut self, name: &str, value: String) -> bool {
        let field = match name {
            "os_build" => &mut self.os_build,
            "kernel" => &mut self.kernel,
            "cpu" => &mut self.cpu,
            "memory" => &mut self.memory,
            "gpu" => &mut self.gpu,
            "gpu_driver" => &mut self.gpu_driver,
            "compositor" => &mut self.compositor,
            "power_profile" => &mut self.power_profile,
            "display_mode" => &mut self.display_mode,
            "toolchain" => &mut self.toolchain,
            "candidate_commit" => &mut self.candidate_commit,
            "baseline_commit" => &mut self.baseline_commit,
            _ => return false,
        };
        *field = value;
        true
    }
}

/// Protocol parameters used for the run. The protocol values are in
/// [`Protocol::spec`]; any other values make the report non-gating.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Protocol {
    /// Cold and warm startup runs.
    pub startup_runs: u32,
    /// Seconds after `ready` before memory sampling starts.
    pub memory_settle_s: u64,
    /// Seconds of memory sampling.
    pub memory_window_s: u64,
    /// Seconds after `ready` before the CPU window starts.
    pub cpu_settle_s: u64,
    /// Seconds of the CPU window.
    pub cpu_window_s: u64,
    /// Keystrokes into the 10,000-line fixture.
    pub keystrokes: u32,
    /// Seconds of scrolling through the 100,000-line fixture.
    pub scroll_s: u64,
    /// Cold opens of the 100 MB fixture.
    pub open_runs: u32,
    /// How percentiles are computed.
    pub percentile_method: String,
}

impl Protocol {
    /// The values of the spec's benchmark protocol.
    #[must_use]
    pub fn spec() -> Self {
        Self {
            startup_runs: 20,
            memory_settle_s: 10,
            memory_window_s: 30,
            cpu_settle_s: 30,
            cpu_window_s: 60,
            keystrokes: 1000,
            scroll_s: 30,
            open_runs: 20,
            percentile_method: "nearest-rank".to_owned(),
        }
    }

    /// Short values for testing the harness. Not gate evidence.
    #[must_use]
    pub fn quick() -> Self {
        Self {
            startup_runs: 3,
            memory_settle_s: 1,
            memory_window_s: 2,
            cpu_settle_s: 1,
            cpu_window_s: 2,
            keystrokes: 50,
            scroll_s: 1,
            open_runs: 3,
            percentile_method: "nearest-rank".to_owned(),
        }
    }
}

/// Outcome of one metric.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// Measured and within its limit.
    Pass,
    /// Measured and above its limit.
    Fail,
    /// Measured; the protocol reports it without a gate.
    Reported,
    /// A run failed, so the metric has no value.
    Failed,
    /// Not requested in this run.
    Skipped,
}

/// One metric of the budget table, or a reported value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    /// Metric name, such as `cold_startup_p95`.
    pub name: String,
    /// Outcome.
    pub status: Status,
    /// Measured value in `unit`, absent when the metric failed or was skipped.
    pub value: Option<f64>,
    /// Unit of `value` and `limit`.
    pub unit: String,
    /// Gate: the maximum, if gated.
    pub limit: Option<f64>,
    /// Number of samples or runs behind the value.
    pub samples: usize,
    /// Why the metric failed, or other notes.
    pub note: Option<String>,
}

/// The whole report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Always [`REPORT_FORMAT`].
    pub format: String,
    /// Path of the measured program.
    pub app: String,
    /// Wall clock time of the run start, seconds since the Unix epoch.
    pub started_unix_s: u64,
    /// Environment manifest.
    pub manifest: Manifest,
    /// Protocol parameters used.
    pub protocol: Protocol,
    /// The report can gate a release: protocol values, real cache eviction,
    /// the `pleat` binary and no failed metric.
    pub gate_evidence: bool,
    /// Why `gate_evidence` is false.
    pub not_gate_evidence_reasons: Vec<String>,
    /// Every metric.
    pub metrics: Vec<Metric>,
}

impl Report {
    /// The run failed: a metric has a failed run or is outside its limit.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.metrics
            .iter()
            .any(|metric| matches!(metric.status, Status::Fail | Status::Failed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Report {
        let mut manifest = Manifest {
            os_build: "Bazzite 45".to_owned(),
            gpu: UNAVAILABLE.to_owned(),
            ..Manifest::default()
        };
        manifest
            .fixture_hashes
            .insert("fixtures-v1-100mb.txt".to_owned(), "680d1bdd".to_owned());
        Report {
            format: REPORT_FORMAT.to_owned(),
            app: "target/release/pleat".to_owned(),
            started_unix_s: 1_765_800_000,
            manifest,
            protocol: Protocol::spec(),
            gate_evidence: false,
            not_gate_evidence_reasons: vec!["quick protocol".to_owned()],
            metrics: vec![
                Metric {
                    name: "cold_startup_p95".to_owned(),
                    status: Status::Pass,
                    value: Some(123.456),
                    unit: "ms".to_owned(),
                    limit: Some(300.0),
                    samples: 20,
                    note: None,
                },
                Metric {
                    name: "scroll_frame_time_p95".to_owned(),
                    status: Status::Failed,
                    value: None,
                    unit: "ms".to_owned(),
                    limit: Some(16.7),
                    samples: 0,
                    note: Some("timeout".to_owned()),
                },
            ],
        }
    }

    #[test]
    fn report_round_trips_through_json() {
        let report = sample();
        let json = serde_json::to_string_pretty(&report).unwrap_or_else(|error| panic!("{error}"));
        let back: Report = serde_json::from_str(&json).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(back, report);
        assert!(json.contains("\"status\": \"failed\""));
    }

    #[test]
    fn failed_or_failing_metric_fails_the_report() {
        let mut report = sample();
        assert!(report.failed());
        report.metrics.truncate(1);
        assert!(!report.failed());
        report.metrics[0].status = Status::Fail;
        assert!(report.failed());
    }

    #[test]
    fn report_without_session_state_still_parses() {
        let report = sample();
        let mut json = serde_json::to_value(&report).unwrap_or_else(|error| panic!("{error}"));
        json["manifest"]
            .as_object_mut()
            .and_then(|manifest| manifest.remove("session_state"))
            .unwrap_or_else(|| panic!("no session_state"));
        let back: Report = serde_json::from_value(json).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(back, report);
    }

    #[test]
    fn manifest_set_accepts_only_known_fields() {
        let mut manifest = Manifest::default();
        assert!(manifest.set("display_mode", "1920x1080@144".to_owned()));
        assert_eq!(manifest.display_mode, "1920x1080@144");
        assert!(!manifest.set("fixture_hashes", String::new()));
        assert!(!manifest.set("other", String::new()));
    }
}
