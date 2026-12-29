//! Runs the harness against `pleat-bench-target` with quick protocol values.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use pleat_bench::environment::SessionState;
use pleat_bench::report::{Protocol, Report, Status};
use pleat_bench::runner::{self, Eviction, Group, Options, SessionCheck};

const TARGET: &str = env!("CARGO_BIN_EXE_pleat-bench-target");
const LAUNCHER: &str = env!("CARGO_BIN_EXE_pleat-bench");

/// A fresh directory for one test, inside the target directory, so
/// `cargo clean` removes it and repeated runs reuse it.
fn test_dir(label: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pleat-bench-{label}"));
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("{}: {error}", dir.display()),
    }
    std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
    dir
}

/// The protocol fixtures, generated once per test binary into one fixed
/// directory, so repeated test runs do not pile up 110 MB copies.
fn fixtures() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pleat-bench-fixtures");
        pleat_fixtures::generate_all(
            &pleat_fixtures::PROTOCOL_FIXTURES,
            &dir,
            pleat_fixtures::DEFAULT_SEED,
        )
        .unwrap_or_else(|error| panic!("fixtures: {error}"));
        dir
    })
}

fn options(label: &str, groups: &[Group], fault: Option<&str>) -> Options {
    let mut child_env = Vec::new();
    if let Some(fault) = fault {
        child_env.push(("PLEAT_BENCH_TARGET_FAULT".to_owned(), fault.to_owned()));
    }
    Options {
        app: PathBuf::from(TARGET),
        protocol: Protocol::quick(),
        groups: groups.iter().copied().collect::<BTreeSet<_>>(),
        fixtures: fixtures().to_path_buf(),
        eviction: Eviction::None,
        distribution: None,
        package_settings: None,
        archive: None,
        work_dir: test_dir(label),
        ready_timeout: Duration::from_secs(20),
        mode_timeout: Duration::from_secs(20),
        manifest_fields: vec![("candidate_commit".to_owned(), "abc1234".to_owned())],
        child_env,
        session_check: SessionCheck::Given {
            before: SessionState::Active,
            after: SessionState::Active,
        },
        input: pleat_instrument::Input::Program,
    }
}

fn run(options: &Options) -> Report {
    runner::run(options).unwrap_or_else(|error| panic!("run: {error}"))
}

fn metric<'a>(report: &'a Report, name: &str) -> &'a pleat_bench::report::Metric {
    report
        .metrics
        .iter()
        .find(|metric| metric.name == name)
        .unwrap_or_else(|| panic!("no metric {name}"))
}

fn assert_close(actual: Option<f64>, expected: f64) {
    let actual = actual.unwrap_or_else(|| panic!("no value, expected {expected}"));
    assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
}

#[test]
fn full_quick_run_reports_every_metric() {
    let options = options("full", &Group::ALL, None);
    let report = run(&options);
    for metric in &report.metrics {
        assert!(
            matches!(
                metric.status,
                Status::Pass | Status::Reported | Status::Skipped
            ),
            "{metric:?}"
        );
    }
    // Deterministic target values: latencies 2.0..=2.9 ms, 144 Hz frames, fixed open times.
    assert_close(metric(&report, "keystroke_to_display_p95").value, 2.9);
    assert_close(metric(&report, "scroll_frame_time_p95").value, 6.944_444);
    assert_close(metric(&report, "open_100mb_p95").value, 150.0);
    assert_close(metric(&report, "open_100mb_full_load_p95").value, 400.0);
    assert_eq!(metric(&report, "cold_startup_p95").samples, 3);
    assert!(
        metric(&report, "idle_memory_max")
            .value
            .is_some_and(|mb| mb > 0.0)
    );
    assert!(metric(&report, "idle_cpu").value.is_some());
    assert_eq!(metric(&report, "distribution_size").status, Status::Skipped);
    // Quick values, no eviction, the test target, no baseline commit, no
    // distribution size, a program outside a distribution, a given session
    // state and in-program keystrokes.
    assert!(!report.gate_evidence);
    assert_eq!(
        report.not_gate_evidence_reasons.len(),
        8,
        "{:?}",
        report.not_gate_evidence_reasons
    );
    assert_eq!(report.manifest.candidate_commit, "abc1234");
    assert_eq!(report.manifest.baseline_commit, "unavailable");
    assert_eq!(report.manifest.cache_eviction, "none");
    assert_eq!(report.manifest.session_state, "given");
    assert_eq!(report.manifest.fixture_hashes.len(), 3);
    assert_eq!(
        report
            .manifest
            .fixture_hashes
            .get("fixtures-v1-100mb.txt")
            .map(String::as_str),
        Some("680d1bdd8c6d753bff20df09163ce6b6d3ba84f7602c4b50ba6c3623d11c930f")
    );
    assert!(!report.failed());
}

fn assert_failed(report: &Report, name: &str, reason: &str) {
    let metric = metric(report, name);
    assert_eq!(metric.status, Status::Failed, "{metric:?}");
    assert_eq!(metric.value, None);
    let note = metric.note.as_deref().unwrap_or_default();
    assert!(note.contains(reason), "{name}: {note:?} lacks {reason:?}");
    assert!(report.failed());
}

#[test]
fn missing_ready_event_times_out() {
    let mut options = options("no-ready", &[Group::Startup], Some("no-ready"));
    options.ready_timeout = Duration::from_millis(500);
    let report = run(&options);
    assert_failed(&report, "cold_startup_p95", "timeout");
    assert_failed(&report, "warm_startup_median", "timeout");
}

#[test]
fn no_ready_wins_over_a_bad_clock() {
    // `no-ready` suppresses every ready event, also the bad-clock one, so the
    // run times out instead of failing on the clock.
    let mut options = options(
        "no-ready-bad-clock",
        &[Group::Startup],
        Some("no-ready,bad-clock"),
    );
    options.ready_timeout = Duration::from_millis(500);
    assert_failed(&run(&options), "cold_startup_p95", "timeout");
}

#[test]
fn premature_exit_fails_the_idle_metrics() {
    let report = run(&options("exit-early", &[Group::Idle], Some("exit-early")));
    assert_failed(&report, "idle_memory_max", "exited");
    assert_failed(&report, "idle_cpu", "exited");
}

#[test]
fn a_problem_in_the_log_fails_the_metrics_of_its_run() {
    let groups = [Group::Startup, Group::Idle, Group::Keystrokes, Group::Open];
    let report = run(&options("log", &groups, Some("log-problem")));
    for name in [
        "cold_startup_p95",
        "idle_cpu",
        "keystroke_to_display_p95",
        "open_100mb_p95",
    ] {
        assert_failed(&report, name, "logged a problem");
    }
}

/// The program of a distribution takes the settings and the plugins of its own
/// folder, also where the user has set others.
#[test]
fn a_distribution_ignores_the_variables_of_the_user() {
    let folder = Path::new(TARGET).parent().unwrap_or(Path::new("."));
    let run = |distribution: &[&std::ffi::OsStr]| {
        let status = Command::new(LAUNCHER)
            .args(["--app", TARGET, "--quick", "--evict", "none"])
            .args(["--only", "startup", "--no-session-check"])
            .arg("--fixtures")
            .arg(fixtures())
            .arg("--out")
            .arg(test_dir("variables").join("report.json"))
            .args(distribution)
            .env("PLEAT_BENCH_TARGET_FAULT", "own-settings")
            .env("PLEAT_CONFIG_FILE", "elsewhere.toml")
            .env("PLEAT_PLUGIN_FOLDER", "elsewhere")
            .status();
        status.unwrap_or_else(|error| panic!("launcher: {error}"))
    };
    assert_eq!(
        run(&["--distribution".as_ref(), folder.as_os_str()]).code(),
        Some(0)
    );
    // Without one, the harness gives it other settings.
    assert_eq!(run(&[]).code(), Some(1));
}

#[test]
fn mode_that_never_finishes_times_out() {
    let mut options = options("hang", &[Group::Keystrokes], Some("hang"));
    options.mode_timeout = Duration::from_millis(500);
    assert_failed(&run(&options), "keystroke_to_display_p95", "timeout");
}

#[test]
fn missing_events_fail_the_metric() {
    let report = run(&options(
        "short",
        &[Group::Keystrokes, Group::Open],
        Some("short"),
    ));
    assert_failed(
        &report,
        "keystroke_to_display_p95",
        "49 keystroke events, expected 50",
    );
    assert_failed(&report, "open_100mb_p95", "no open event");
}

#[test]
fn truncated_scroll_fails_the_metric() {
    let mut options = options("truncated", &[Group::Scroll], Some("truncated"));
    options.protocol.scroll_s = 2;
    assert_failed(&run(&options), "scroll_frame_time_p95", "frames span");
}

#[test]
fn exit_right_after_done_is_a_failed_run() {
    assert_failed(
        &run(&options(
            "exit-after-done",
            &[Group::Keystrokes],
            Some("exit-after-done"),
        )),
        "keystroke_to_display_p95",
        "exited",
    );
}

fn child_pids(options: &mut Options) -> PathBuf {
    let list = options.work_dir.join("child-pids.txt");
    options.child_env.push((
        "PLEAT_BENCH_TARGET_CHILD_PIDS".to_owned(),
        list.to_string_lossy().into_owned(),
    ));
    list
}

fn assert_all_gone(list: &Path, expected: usize) {
    let text = std::fs::read_to_string(list).unwrap_or_else(|error| panic!("{error}"));
    let pids: Vec<u32> = text.lines().filter_map(|line| line.parse().ok()).collect();
    assert_eq!(pids.len(), expected, "{text:?}");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut alive = pids;
    while !alive.is_empty() && std::time::Instant::now() < deadline {
        alive.retain(|&pid| pleat_bench::sampler::cpu_sample(pid).is_ok_and(|_| !is_zombie(pid)));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(alive.is_empty(), "children still running: {alive:?}");
}

#[test]
fn launcher_kills_children_of_a_program_that_exited() {
    let mut options = options("orphan", &[Group::Idle], Some("exit-early,spawn-child"));
    let list = child_pids(&mut options);
    assert_failed(&run(&options), "idle_cpu", "exited");
    assert_all_gone(&list, 1);
}

#[test]
fn launcher_kills_the_whole_process_tree() {
    let mut options = options("spawn-child", &[Group::Startup], Some("spawn-child"));
    let list = child_pids(&mut options);
    let report = run(&options);
    assert!(!report.failed(), "{:?}", report.metrics);
    // 3 cold and 3 warm runs, one child each.
    assert_all_gone(&list, 6);
}

/// A killed Linux process stays a zombie until its new parent reaps it.
fn is_zombie(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            stat.rsplit(')')
                .next()
                .map(|rest| rest.trim_start().starts_with('Z'))
        })
        .unwrap_or(false)
}

#[test]
fn ready_before_launch_is_a_failed_run() {
    assert_failed(
        &run(&options("bad-clock", &[Group::Startup], Some("bad-clock"))),
        "cold_startup_p95",
        "wall clock",
    );
}

/// The names in the launcher's own work directory, which outlives a test run.
fn work_dir_names() -> BTreeSet<String> {
    match std::fs::read_dir("target/bench") {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
        Err(error) => panic!("target/bench: {error}"),
    }
}

#[test]
fn launcher_command_writes_a_report() {
    let before = work_dir_names();
    let out = test_dir("launcher").join("report.json");
    let fixtures = fixtures().to_string_lossy().into_owned();
    let mut child = Command::new(LAUNCHER)
        .args([
            "--app",
            TARGET,
            "--quick",
            "--evict",
            "none",
            "--only",
            "size,startup,keystrokes",
        ])
        .args(["--fixtures", &fixtures, "--set", "display_mode=test"])
        // GitHub's Windows runners have no unlocked desktop session.
        .arg("--no-session-check")
        .arg("--out")
        .arg(&out)
        .spawn()
        .unwrap_or_else(|error| panic!("launcher: {error}"));
    let launcher = child.id();
    let status = child
        .wait()
        .unwrap_or_else(|error| panic!("launcher: {error}"));
    assert!(status.success(), "{status}");
    // Each launch's recovery store goes with it. An earlier run that was
    // killed may have left some, even with this launcher's process id.
    let left: Vec<_> = work_dir_names()
        .difference(&before)
        .filter(|name| name.starts_with(&format!("recovery-{launcher}-")))
        .cloned()
        .collect();
    assert_eq!(left, Vec::<String>::new());
    let text = std::fs::read_to_string(&out).unwrap_or_else(|error| panic!("{error}"));
    let report: Report = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(report.manifest.display_mode, "test");
    assert_eq!(report.manifest.session_state, "not checked");
    assert_eq!(metric(&report, "cold_startup_p95").status, Status::Pass);
}

/// A killed run leaves its recovery stores, and the system gives process ids
/// out again: such a store must neither fail a later run nor be touched by it.
#[test]
fn a_recovery_store_left_by_an_earlier_run_is_not_in_the_way() {
    let options = options("left-store", &[Group::Startup], None);
    let left = [1, 2, 4].map(|launch| {
        options
            .work_dir
            .join(format!("recovery-{}-{launch}", std::process::id()))
    });
    for store in &left {
        std::fs::create_dir(store).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(store.join("kept"), "kept").unwrap_or_else(|error| panic!("{error}"));
    }
    let report = run(&options);
    for name in ["cold_startup_p95", "warm_startup_p95"] {
        let metric = metric(&report, name);
        assert_ne!(metric.status, Status::Failed, "{:?}", metric.note);
    }
    for store in &left {
        let kept = std::fs::read_to_string(store.join("kept"));
        assert_eq!(kept.ok().as_deref(), Some("kept"), "{}", store.display());
    }
    let stores = std::fs::read_dir(&options.work_dir)
        .unwrap_or_else(|error| panic!("{error}"))
        .count();
    assert_eq!(stores, left.len(), "the run left files of its own");
}

#[test]
fn manifest_must_list_every_fixture_used() {
    let dir = test_dir("partial-fixtures");
    let spec = pleat_fixtures::PROTOCOL_FIXTURES[1];
    pleat_fixtures::generate_all(&[spec], &dir, pleat_fixtures::DEFAULT_SEED)
        .unwrap_or_else(|error| panic!("{error}"));
    let mut options = options("partial", &[Group::Keystrokes], None);
    options.fixtures = dir;
    let error = runner::run(&options).err().unwrap_or_default();
    assert!(
        error.contains("fixtures-v1-100k-lines.txt is not in"),
        "{error:?}"
    );
}

#[test]
fn launcher_rejects_bad_usage() {
    let status = Command::new(LAUNCHER)
        .args(["--app", TARGET, "--only", "nonsense"])
        .status()
        .unwrap_or_else(|error| panic!("launcher: {error}"));
    assert_eq!(status.code(), Some(2));
}

/// AC-042: a wall-clock metric that is more than 5 % worse in both runs is
/// flagged.
#[test]
fn compare_flags_a_wall_clock_regression() {
    let folder = test_dir("compare");
    let report = |name: &str, commit: &str, started: u64, startup: f64| {
        let mut report = run(&options("compare-run", &[Group::Size], None));
        report.gate_evidence = true;
        report.started_unix_s = started;
        commit.clone_into(&mut report.manifest.candidate_commit);
        "old".clone_into(&mut report.manifest.baseline_commit);
        // Not every machine that runs the tests has the tools that detect these.
        for name in [
            "os_build",
            "cpu",
            "memory",
            "gpu",
            "gpu_driver",
            "display_mode",
            "toolchain",
        ] {
            assert!(report.manifest.set(name, "known".to_owned()), "{name}");
        }
        report
            .metrics
            .retain(|metric| metric.name == "core_binary_size");
        "cold_startup_p95".clone_into(&mut report.metrics[0].name);
        report.metrics[0].value = Some(startup);
        let path = folder.join(name);
        let text = serde_json::to_string(&report).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(&path, text).unwrap_or_else(|error| panic!("{error}"));
        path
    };
    let baseline = report("baseline.json", "old", 1, 100.0);
    let slow = report("slow.json", "new", 2, 106.0);
    let slow_again = report("slow-again.json", "new", 3, 107.0);
    let normal = report("normal.json", "new", 4, 101.0);
    let compare = |reports: &[&PathBuf]| {
        let output = Command::new(LAUNCHER)
            .arg("--compare")
            .args(reports)
            .output();
        let output = output.unwrap_or_else(|error| panic!("launcher: {error}"));
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.code(), text)
    };
    let (status, text) = compare(&[&baseline, &slow, &slow_again]);
    assert_eq!(status, Some(1), "{text}");
    assert!(text.contains("cold_startup_p95"), "{text}");
    assert_eq!(compare(&[&baseline, &slow_again, &normal]).0, Some(0));
    assert_eq!(compare(&[&baseline, &normal, &slow]).0, Some(2));
    assert_eq!(compare(&[&baseline, &slow]).0, Some(2));
}

fn session_error(before: SessionState, after: SessionState) -> String {
    let mut options = options("session", &[Group::Size], None);
    options.session_check = SessionCheck::Given { before, after };
    match runner::run(&options) {
        Ok(report) => panic!("run succeeded: {:?}", report.manifest.session_state),
        Err(message) => message,
    }
}

#[test]
fn locked_session_or_display_off_fails_the_run() {
    let locked = session_error(SessionState::Locked, SessionState::Active);
    assert!(
        locked.contains("session locked before the runs"),
        "{locked}"
    );
    let off = session_error(SessionState::Active, SessionState::DisplayOff);
    assert!(off.contains("session display off during the runs"), "{off}");
    assert!(off.contains("discarded"), "{off}");
    let unknown = session_error(
        SessionState::Unknown("no probe".to_owned()),
        SessionState::Active,
    );
    assert!(unknown.contains("--no-session-check"), "{unknown}");
}

#[test]
fn skipped_session_check_is_not_gate_evidence() {
    let mut options = options("session-skip", &[Group::Size], None);
    options.session_check = SessionCheck::Skip;
    let report = run(&options);
    assert_eq!(report.manifest.session_state, "not checked");
    assert!(
        report
            .not_gate_evidence_reasons
            .iter()
            .any(|reason| reason == "the session state was not checked"),
        "{:?}",
        report.not_gate_evidence_reasons
    );
}

#[cfg(not(windows))]
#[test]
fn session_check_does_not_apply_outside_windows() {
    let mut options = options("session-detect", &[Group::Size], None);
    options.session_check = SessionCheck::Detect;
    let report = run(&options);
    assert_eq!(report.manifest.session_state, "not applicable");
    assert!(
        !report
            .not_gate_evidence_reasons
            .iter()
            .any(|reason| reason.contains("session")),
        "{:?}",
        report.not_gate_evidence_reasons
    );
}
