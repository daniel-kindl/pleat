//! Whether a candidate is slower than the accepted baseline (spec R-042): a
//! metric that is more than 5 % worse in each of two runs, one after the other.

use crate::report::{Metric, Report, UNAVAILABLE};

/// How much worse a metric may be, as a factor.
const TOLERANCE: f64 = 1.05;

/// Idle CPU must also be this much above the baseline, in percentage points:
/// near 0 the noise is more than 5 %.
const IDLE_CPU_POINTS: f64 = 0.1;

/// Far below what any metric can tell apart.
const ROUNDING: f64 = 1e-9;

/// A metric that is worse than the baseline in both runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Regression {
    /// Metric name, such as `cold_startup_p95`.
    pub name: String,
    /// Unit of the values.
    pub unit: String,
    /// The value of the baseline.
    pub baseline: f64,
    /// The values of the two runs of the candidate.
    pub runs: [f64; 2],
}

/// The regressions of a candidate, measured in two `runs`, against `baseline`.
///
/// # Errors
///
/// Says why the reports cannot be compared: one is not gate evidence or has no
/// value for a gated metric, the runs are not two runs of one candidate, or
/// something that asks for a new baseline has changed.
pub fn regressions(baseline: &Report, runs: [&Report; 2]) -> Result<Vec<Regression>, String> {
    let [first, second] = runs;
    for (name, report) in [("baseline", baseline), ("first", first), ("second", second)] {
        if !report.gate_evidence {
            let reasons = report.not_gate_evidence_reasons.join("; ");
            return Err(format!(
                "the {name} report is not gate evidence ({reasons})"
            ));
        }
    }
    if first.manifest.candidate_commit != second.manifest.candidate_commit {
        return Err("the two runs are of different commits".to_owned());
    }
    if first.started_unix_s >= second.started_unix_s {
        return Err("the second run did not start after the first one".to_owned());
    }
    for run in runs {
        if run.manifest.baseline_commit != baseline.manifest.candidate_commit {
            return Err("a run names another baseline commit".to_owned());
        }
        if let Some(name) = unknown_condition(run) {
            return Err(format!("{name} is not known: give it with --set"));
        }
        if let Some(name) = changed_condition(baseline, run) {
            return Err(format!(
                "{name} is not that of the baseline: measure the baseline again"
            ));
        }
    }
    let mut found = Vec::new();
    for metric in baseline.metrics.iter().filter(|one| one.limit.is_some()) {
        let base = value(baseline, metric)?;
        let values = [value(first, metric)?, value(second, metric)?];
        if values
            .iter()
            .all(|&value| is_worse(&metric.name, base, value))
        {
            found.push(Regression {
                name: metric.name.clone(),
                unit: metric.unit.clone(),
                baseline: base,
                runs: values,
            });
        }
    }
    Ok(found)
}

fn is_worse(name: &str, baseline: f64, value: f64) -> bool {
    // 0.4 - 0.3 is a little more than 0.1 as a number of a computer.
    let is_above = |value: f64, limit: f64| value - limit > ROUNDING;
    is_above(value, baseline * TOLERANCE)
        && (name != "idle_cpu" || is_above(value, baseline + IDLE_CPU_POINTS))
}

fn value(report: &Report, metric: &Metric) -> Result<f64, String> {
    let found = report.metrics.iter().find(|one| one.name == metric.name);
    found
        .and_then(|one| one.value)
        .ok_or_else(|| format!("a report has no value for {}", metric.name))
}

/// A condition that `run` could not detect. Two unknown ones look the same, so
/// a change would not be seen; the one of a baseline differs from a known one.
fn unknown_condition(run: &Report) -> Option<&'static str> {
    let manifest = &run.manifest;
    let conditions = [
        ("os_build", &manifest.os_build),
        ("cpu", &manifest.cpu),
        ("memory", &manifest.memory),
        ("gpu", &manifest.gpu),
        ("gpu_driver", &manifest.gpu_driver),
        ("display_mode", &manifest.display_mode),
        ("toolchain", &manifest.toolchain),
    ];
    let unknown = conditions
        .into_iter()
        .find(|(_, value)| *value == UNAVAILABLE);
    unknown.map(|(name, _)| name)
}

/// What the benchmark protocol of the spec names as a reason to measure the
/// baseline again, if it is not the same.
fn changed_condition(baseline: &Report, run: &Report) -> Option<&'static str> {
    let (old, new) = (&baseline.manifest, &run.manifest);
    let conditions = [
        ("os_build", old.os_build == new.os_build),
        ("cpu", old.cpu == new.cpu),
        ("memory", old.memory == new.memory),
        ("gpu", old.gpu == new.gpu),
        ("gpu_driver", old.gpu_driver == new.gpu_driver),
        ("display_mode", old.display_mode == new.display_mode),
        ("toolchain", old.toolchain == new.toolchain),
        ("fixture_hashes", old.fixture_hashes == new.fixture_hashes),
        ("cache_eviction", old.cache_eviction == new.cache_eviction),
        ("protocol", baseline.protocol == run.protocol),
    ];
    let changed = conditions.into_iter().find(|(_, is_same)| !is_same);
    changed.map(|(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Manifest, Protocol, REPORT_FORMAT, Status};

    /// A report of `commit` with these values of the cold startup and idle CPU.
    fn report(commit: &str, started_unix_s: u64, startup: f64, cpu: f64) -> Report {
        let metric = |name: &str, unit: &str, value, limit| Metric {
            name: name.to_owned(),
            status: Status::Pass,
            value: Some(value),
            unit: unit.to_owned(),
            limit,
            samples: 20,
            note: None,
        };
        Report {
            format: REPORT_FORMAT.to_owned(),
            app: "pleat".to_owned(),
            started_unix_s,
            manifest: Manifest {
                candidate_commit: commit.to_owned(),
                baseline_commit: "old".to_owned(),
                ..Manifest::default()
            },
            protocol: Protocol::spec(),
            gate_evidence: true,
            not_gate_evidence_reasons: Vec::new(),
            metrics: vec![
                metric("cold_startup_p95", "ms", startup, Some(300.0)),
                metric("idle_cpu", "%", cpu, Some(0.5)),
                // Not gated, so it is not compared.
                metric("warm_startup_p95", "ms", startup, None),
            ],
        }
    }

    /// The names of the regressions from 100 ms and 0.1 % to these values.
    fn names(first: (f64, f64), second: (f64, f64)) -> Vec<String> {
        let baseline = report("old", 1, 100.0, 0.1);
        let first = report("new", 2, first.0, first.1);
        let second = report("new", 3, second.0, second.1);
        let found = regressions(&baseline, [&first, &second]);
        let found = found.unwrap_or_else(|error| panic!("{error}"));
        found.into_iter().map(|one| one.name).collect()
    }

    #[test]
    fn a_metric_that_is_worse_in_both_runs_is_a_regression() {
        let startup = ["cold_startup_p95"];
        assert_eq!(names((106.0, 0.1), (106.0, 0.1)), startup);
        assert_eq!(names((105.1, 0.1), (200.0, 0.1)), startup);
        // In one run only, or not by more than 5 %.
        let none: [&str; 0] = [];
        assert_eq!(names((106.0, 0.1), (100.0, 0.1)), none);
        assert_eq!(names((100.0, 0.1), (106.0, 0.1)), none);
        assert_eq!(names((105.0, 0.1), (105.0, 0.1)), none);
        assert_eq!(names((50.0, 0.0), (50.0, 0.0)), none);
    }

    #[test]
    fn idle_cpu_must_also_be_a_tenth_of_a_point_above() {
        let none: [&str; 0] = [];
        assert_eq!(names((100.0, 0.19), (100.0, 0.19)), none);
        assert_eq!(names((100.0, 0.21), (100.0, 0.21)), ["idle_cpu"]);
        assert_eq!(names((100.0, 0.21), (100.0, 0.19)), none);
        // 0.1 points above, not more.
        for baseline in [0.1, 0.2, 0.3, 0.4] {
            assert!(!is_worse("idle_cpu", baseline, baseline + 0.1));
        }
        assert!(!is_worse("idle_cpu", 0.3, 0.4));
        assert!(is_worse("idle_cpu", 0.3, 0.401));
    }

    #[test]
    fn a_regression_has_its_values() {
        let baseline = report("old", 1, 100.0, 0.0);
        let runs = [report("new", 2, 110.0, 0.0), report("new", 3, 120.0, 0.0)];
        let expected = Regression {
            name: "cold_startup_p95".to_owned(),
            unit: "ms".to_owned(),
            baseline: 100.0,
            runs: [110.0, 120.0],
        };
        assert_eq!(
            regressions(&baseline, [&runs[0], &runs[1]]),
            Ok(vec![expected])
        );
    }

    #[test]
    fn reports_that_do_not_belong_together_are_refused() {
        type Change = fn(&mut [Report; 3]);
        let changes: [(Change, &str); 8] = [
            (|all| all[0].gate_evidence = false, "the baseline report is"),
            (|all| all[2].gate_evidence = false, "the second report is"),
            (
                |all| all[2].manifest.candidate_commit = "other".to_owned(),
                "different commits",
            ),
            (|all| all[2].started_unix_s = 2, "did not start after"),
            (
                |all| all[1].manifest.baseline_commit = "other".to_owned(),
                "another baseline",
            ),
            (|all| all[2].protocol = Protocol::quick(), "protocol is not"),
            (|all| all[2].metrics[0].value = None, "no value for cold"),
            (|all| all[1].metrics.truncate(1), "no value for idle_cpu"),
        ];
        for (change, reason) in changes {
            let mut all = [
                report("old", 1, 100.0, 0.1),
                report("new", 2, 100.0, 0.1),
                report("new", 3, 100.0, 0.1),
            ];
            assert_eq!(regressions(&all[0], [&all[1], &all[2]]), Ok(Vec::new()));
            change(&mut all);
            let error = regressions(&all[0], [&all[1], &all[2]]).err();
            assert!(
                error.as_ref().is_some_and(|error| error.contains(reason)),
                "{reason}: {error:?}"
            );
        }
    }

    #[test]
    fn each_condition_of_the_baseline_must_be_known_and_the_same() {
        let set = |manifest: &mut Manifest, name: &str, value: &str| match name {
            "cache_eviction" => value.clone_into(&mut manifest.cache_eviction),
            "fixture_hashes" => {
                let entry = ("a".to_owned(), value.to_owned());
                manifest.fixture_hashes = [entry].into();
            }
            name => assert!(manifest.set(name, value.to_owned()), "{name}"),
        };
        let detected = [
            "os_build",
            "cpu",
            "memory",
            "gpu",
            "gpu_driver",
            "display_mode",
            "toolchain",
        ];
        for name in detected
            .into_iter()
            .chain(["cache_eviction", "fixture_hashes"])
        {
            let mut all = [
                report("old", 1, 100.0, 0.1),
                report("new", 2, 100.0, 0.1),
                report("new", 3, 100.0, 0.1),
            ];
            set(&mut all[2].manifest, name, "other");
            let error = regressions(&all[0], [&all[1], &all[2]]).err();
            let expected =
                format!("{name} is not that of the baseline: measure the baseline again");
            assert_eq!(error, Some(expected));
            if detected.contains(&name) {
                for one in &mut all {
                    set(&mut one.manifest, name, UNAVAILABLE);
                }
                let error = regressions(&all[0], [&all[1], &all[2]]).err();
                let expected = format!("{name} is not known: give it with --set");
                assert_eq!(error, Some(expected));
            }
        }
    }
}
