//! Runs the benchmark protocol against a program and builds the report.
//!
//! Every launch is killed and reaped when it goes out of scope. A run that
//! times out, misses events or exits early is a failed run; one failed run
//! fails its metric, which then has no value.

mod launch;
mod session;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::environment;
use crate::events::{COUNT_ENV, DURATION_ENV, EVENTS_ENV, Event, FIXTURE_ENV, MODE_ENV, Mode};
use crate::report::{Metric, Protocol, REPORT_FORMAT, Report, Status, UNAVAILABLE};
use crate::sampler;
use crate::stats;
use launch::Launch;
use pleat_instrument::{INPUT_ENV, Input};
use session::{finish_session_watch, start_session_watch};

pub use session::SessionCheck;

/// Fixture for keystrokes (10,000 lines).
pub const KEYSTROKE_FIXTURE: &str = "fixtures-v1-10k-lines.txt";
/// Fixture for scrolling (100,000 lines).
pub const SCROLL_FIXTURE: &str = "fixtures-v1-100k-lines.txt";
/// Fixture for opening (100,000,000 bytes).
pub const OPEN_FIXTURE: &str = "fixtures-v1-100mb.txt";

const POLL: Duration = Duration::from_millis(2);
/// How long the launcher waits for the event of a key it typed through the
/// OS before it stops typing and fails the run.
const KEY_TIMEOUT: Duration = Duration::from_secs(5);
/// Time after `done` in which the program must not exit.
const EXIT_GRACE: Duration = Duration::from_millis(200);
const NS_PER_MS: f64 = 1_000_000.0;
const BYTES_PER_MB: f64 = 1_000_000.0;

/// A group of metrics that share launches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Cold and warm startup.
    Startup,
    /// Idle memory and idle CPU.
    Idle,
    /// Binary and distribution size.
    Size,
    /// Keystroke-to-display.
    Keystrokes,
    /// Keystroke-to-display while a slow renderer runs (AC-036).
    Render,
    /// Scrolling frame time.
    Scroll,
    /// Opening the 100 MB fixture.
    Open,
}

impl Group {
    /// Every group, in run order.
    pub const ALL: [Self; 7] = [
        Self::Size,
        Self::Startup,
        Self::Idle,
        Self::Keystrokes,
        Self::Render,
        Self::Scroll,
        Self::Open,
    ];

    /// Name on the command line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::Idle => "idle",
            Self::Size => "size",
            Self::Keystrokes => "keystrokes",
            Self::Render => "render",
            Self::Scroll => "scroll",
            Self::Open => "open",
        }
    }

    /// Parses a name on the command line.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|group| group.as_str() == text)
    }
}

/// How the file cache is evicted before a cold run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Eviction {
    /// `vmtouch -e` on the program's directory and the fixture (Linux).
    Vmtouch,
    /// A command line run through the shell before each cold run, such as
    /// `RAMMap64.exe -Es` on Windows.
    Command(String),
    /// No eviction: cold runs are warm, and the report is not gate evidence.
    None,
}

impl Eviction {
    /// Description for the manifest.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Vmtouch => "vmtouch -e".to_owned(),
            Self::Command(command) => format!("command: {command}"),
            Self::None => "none".to_owned(),
        }
    }

    fn run(&self, paths: &[&Path]) -> Result<(), String> {
        let mut command = match self {
            Self::None => return Ok(()),
            Self::Vmtouch => {
                let mut command = Command::new("vmtouch");
                command.arg("-q").arg("-e").args(paths);
                command
            }
            Self::Command(line) if cfg!(windows) => {
                let mut command = Command::new("cmd");
                command.args(["/C", line]);
                command
            }
            Self::Command(line) => {
                let mut command = Command::new("sh");
                command.args(["-c", line]);
                command
            }
        };
        let status = command
            .stdout(Stdio::null())
            .status()
            .map_err(|error| format!("cache eviction ({}): {error}", self.describe()))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "cache eviction ({}) failed: {status}",
                self.describe()
            ))
        }
    }
}

/// Options of one benchmark run.
#[derive(Clone, Debug)]
pub struct Options {
    /// The program to measure.
    pub app: PathBuf,
    /// Protocol parameters.
    pub protocol: Protocol,
    /// Metric groups to run.
    pub groups: BTreeSet<Group>,
    /// Directory with the fixtures and their manifest.
    pub fixtures: PathBuf,
    /// Cache eviction before cold runs.
    pub eviction: Eviction,
    /// Extracted distribution directory, for the distribution size.
    pub distribution: Option<PathBuf>,
    /// The `pleat.toml` that the package gives the plugins of `distribution`, so
    /// each is on and starts as it does for a user.
    pub package_settings: Option<String>,
    /// Compressed distribution archive, for the reported archive size.
    pub archive: Option<PathBuf>,
    /// Directory for event files.
    pub work_dir: PathBuf,
    /// Time from launch to `ready` before a run fails.
    pub ready_timeout: Duration,
    /// Extra time after the expected work before a mode run fails.
    pub mode_timeout: Duration,
    /// Manifest fields given on the command line.
    pub manifest_fields: Vec<(String, String)>,
    /// Extra environment for the measured program (tests use it).
    pub child_env: Vec<(String, String)>,
    /// How the session state is checked over the runs.
    pub session_check: SessionCheck,
    /// Who types the keystrokes: the program, or the launcher through the OS.
    pub input: Input,
}

/// Runs the requested metric groups and returns the report.
///
/// # Errors
///
/// A setup error that prevents any measurement: unusable fixtures, an unknown
/// manifest field or an unwritable work directory.
pub fn run(options: &Options) -> Result<Report, String> {
    fs::create_dir_all(&options.work_dir)
        .map_err(|error| format!("{}: {error}", options.work_dir.display()))?;
    let started = SystemTime::now();
    let watch = start_session_watch(&options.session_check)?;
    let mut manifest = environment::detect();
    for (name, value) in &options.manifest_fields {
        if !manifest.set(name, value.clone()) {
            return Err(format!("unknown manifest field {name:?}"));
        }
    }
    let mut reasons = Vec::new();
    for commit in [
        &mut manifest.candidate_commit,
        &mut manifest.baseline_commit,
    ] {
        if commit.is_empty() {
            UNAVAILABLE.clone_into(commit);
        }
    }
    if manifest.candidate_commit == UNAVAILABLE || manifest.baseline_commit == UNAVAILABLE {
        reasons.push("the candidate or baseline commit is not set".to_owned());
    }
    manifest.cache_eviction = options.eviction.describe();
    pleat_fixtures::VERSION.clone_into(&mut manifest.fixtures_version);
    let needs_fixtures = options.groups.iter().any(|group| match group {
        Group::Keystrokes | Group::Render | Group::Scroll | Group::Open => true,
        Group::Startup | Group::Idle | Group::Size => false,
    });
    if needs_fixtures {
        manifest.fixture_hashes =
            environment::verify_fixtures(&options.fixtures).map_err(|error| error.to_string())?;
        // A manifest that omits a fixture would leave it unverified.
        for name in [KEYSTROKE_FIXTURE, SCROLL_FIXTURE, OPEN_FIXTURE] {
            if !manifest.fixture_hashes.contains_key(name) {
                return Err(format!(
                    "{name} is not in {}",
                    options
                        .fixtures
                        .join(pleat_fixtures::MANIFEST_NAME)
                        .display()
                ));
            }
        }
    }

    let mut runner = Runner {
        options,
        launches: 0,
        keystroke_limit: keystroke_limit(&manifest.display_mode),
    };
    let mut metrics = Vec::new();
    for group in Group::ALL {
        if options.groups.contains(&group) {
            metrics.extend(runner.group(group));
        }
    }

    manifest.session_state = finish_session_watch(&options.session_check, watch, &mut reasons)?;
    reasons.extend(evidence_reasons(options, &metrics));
    Ok(Report {
        format: REPORT_FORMAT.to_owned(),
        app: options.app.display().to_string(),
        started_unix_s: started
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
        manifest,
        protocol: options.protocol.clone(),
        gate_evidence: reasons.is_empty(),
        not_gate_evidence_reasons: reasons,
        metrics,
    })
}

fn wall_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
        })
}

fn duration_ns(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "benchmark values are far below 2^52"
)]
fn as_f64(value: u64) -> f64 {
    value as f64
}

/// CPU time between two samples of the same process tree.
///
/// Linux counts the CPU time of reaped children in their parent, so the
/// total never loses an exited process. Windows does not, so there a process
/// that leaves the tree during the window fails the run, and a child that
/// starts and exits between the two samples is not counted. Pleat runs as one
/// process (spec R-047; native plugins are in-process, C-002), so this limit
/// affects only programs with child processes.
fn cpu_window_ns(first: &sampler::CpuSample, last: &sampler::CpuSample) -> Result<u64, String> {
    if cfg!(windows) && !first.pids.is_subset(&last.pids) {
        return Err(
            "a process of the tree exited during the CPU window: its CPU time is lost".to_owned(),
        );
    }
    last.total_ns
        .checked_sub(first.total_ns)
        .ok_or_else(|| "the CPU time of the process tree decreased".to_owned())
}

/// Samples of one idle launch.
struct IdleRun {
    private: Vec<u64>,
    resident: Vec<u64>,
    cpu_ns: u64,
    wall_ns: u64,
}

struct Runner<'a> {
    options: &'a Options,
    launches: u64,
    /// Milliseconds, for the p95 of a keystroke.
    keystroke_limit: f64,
}

/// The maximum of the keystroke p95 in milliseconds (spec D-019): one refresh and 6 ms, to
/// 0.1 ms, and at least 16 ms. A key waits for up to one refresh, whatever the program does.
/// The fastest display counts, and an unknown one gets the lowest limit, so that a doubt
/// never makes the gate easier.
fn keystroke_limit(display_mode: &str) -> f64 {
    environment::refresh_rate(display_mode)
        .map_or(16.0, |rate| ((1000.0 / rate + 6.0) * 10.0).round() / 10.0)
        .max(16.0)
}

/// A measured value and its sample count, or why the measurement failed.
type Measured = Result<(f64, usize), String>;

/// What a metric is gated on. Every gate is a maximum: the scrolling
/// minimum of 60 FPS is gated as frame-time p95 ≤ 16.7 ms (spec §5).
#[derive(Clone, Copy)]
enum Limit {
    Maximum(f64),
    None,
}

fn metric(name: &str, unit: &str, limit: Limit, result: Measured) -> Metric {
    let limit_value = match limit {
        Limit::Maximum(value) => Some(value),
        Limit::None => None,
    };
    match result {
        Ok((value, samples)) => {
            let status = match limit {
                Limit::Maximum(max) if value > max => Status::Fail,
                Limit::Maximum(_) => Status::Pass,
                Limit::None => Status::Reported,
            };
            Metric {
                name: name.to_owned(),
                status,
                value: Some(value),
                unit: unit.to_owned(),
                limit: limit_value,
                samples,
                note: None,
            }
        }
        Err(note) => Metric {
            name: name.to_owned(),
            status: Status::Failed,
            value: None,
            unit: unit.to_owned(),
            limit: limit_value,
            samples: 0,
            note: Some(note),
        },
    }
}

/// p95 and median in milliseconds of nanosecond samples.
fn percentiles_ms(samples: &Result<Vec<u64>, String>) -> (Measured, Measured) {
    let pick = |statistic: fn(&[u64]) -> Option<u64>| match samples {
        Ok(values) => statistic(values)
            .map(|value| (as_f64(value) / NS_PER_MS, values.len()))
            .ok_or_else(|| "no samples".to_owned()),
        Err(error) => Err(error.clone()),
    };
    (pick(stats::p95), pick(stats::median))
}

impl Runner<'_> {
    /// Counts the launch and creates its own recovery store (plan increment
    /// 8d): a launch the harness ended must not leave an offer in the next
    /// one.
    ///
    /// Always a new folder. One that exists may hold another run's or someone
    /// else's files: a killed run leaves its stores, and the system gives
    /// process ids out again. Its number is skipped.
    fn new_recovery_store(&mut self) -> Result<PathBuf, String> {
        loop {
            self.launches += 1;
            let recovery = self.options.work_dir.join(format!(
                "recovery-{}-{}",
                std::process::id(),
                self.launches
            ));
            match fs::create_dir(&recovery) {
                Ok(()) => return Ok(recovery),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(format!("{}: {error}", recovery.display())),
            }
        }
    }

    fn launch(&mut self, mode: Mode, fixture: Option<&Path>) -> Result<Launch, String> {
        let recovery = self.new_recovery_store()?;
        let events = self.options.work_dir.join(format!(
            "events-{}-{}.txt",
            std::process::id(),
            self.launches
        ));
        match fs::remove_file(&events) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                let _ = fs::remove_dir_all(&recovery);
                return Err(format!("{}: {error}", events.display()));
            }
        }
        let protocol = &self.options.protocol;
        let mut command = Command::new(&self.options.app);
        // What the user set for a Pleat of their own does not count here.
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_some_and(is_setting_of_pleat) {
                command.env_remove(name);
            }
        }
        command
            .env(EVENTS_ENV, &events)
            .env("PLEAT_RECOVERY_DIR", &recovery)
            .envs(own_files(self.options, &recovery))
            .env(MODE_ENV, mode.as_str())
            .env(COUNT_ENV, protocol.keystrokes.to_string())
            .env(INPUT_ENV, self.options.input.as_str())
            .env(DURATION_ENV, (protocol.scroll_s * 1000).to_string())
            .envs(
                self.options
                    .child_env
                    .iter()
                    .map(|(key, value)| (key, value)),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(fixture) = fixture {
            command.env(FIXTURE_ENV, fixture);
        }
        // Taken right before process creation: startup is measured from here.
        let start_wall_ns = wall_ns();
        let start = Instant::now();
        // Its own process group, so orphans of an early exit can be killed.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                let _ = fs::remove_dir_all(&recovery);
                return Err(format!("{}: {error}", self.options.app.display()));
            }
        };
        Ok(Launch {
            child,
            events,
            recovery,
            start_wall_ns,
            start,
        })
    }

    fn app_dir(&self) -> &Path {
        // `Path::new("pleat").parent()` is `Some("")`.
        self.options
            .app
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    }

    fn fixture(&self, name: &str) -> PathBuf {
        self.options.fixtures.join(name)
    }

    fn group(&mut self, group: Group) -> Vec<Metric> {
        match group {
            Group::Startup => self.startup(),
            Group::Idle => self.idle(),
            Group::Size => self.size(),
            Group::Keystrokes => {
                vec![self.keystrokes(Mode::Keystrokes, "keystroke_to_display_p95")]
            }
            Group::Render => {
                vec![self.keystrokes(Mode::Render, "keystroke_during_render_p95")]
            }
            Group::Scroll => vec![self.scroll()],
            Group::Open => self.open(),
        }
    }

    /// One startup: process creation to the `ready` event.
    fn startup_once(&mut self, cold: bool) -> Result<u64, String> {
        if cold {
            let app_dir = self.app_dir().to_path_buf();
            self.options.eviction.run(&[&app_dir])?;
        }
        let mut launch = self.launch(Mode::Idle, None)?;
        let ready = launch.wait_ready(self.options.ready_timeout)?;
        let observed = duration_ns(launch.start.elapsed());
        let ready_ns = ready.field("wall_ns").ok_or("ready has no wall_ns")?;
        let startup = ready_ns
            .checked_sub(launch.start_wall_ns)
            .ok_or("ready is earlier than the launch: the wall clock moved")?;
        // The launcher saw the event after it happened, so the startup cannot
        // exceed the observed time; allow for clock granularity.
        if startup > observed + 5_000_000 {
            return Err(format!(
                "startup {startup} ns exceeds the observed {observed} ns: the wall clock moved"
            ));
        }
        launch.no_problem_in_log()?;
        Ok(startup)
    }

    fn startup_runs(&mut self, cold: bool) -> Result<Vec<u64>, String> {
        (0..self.options.protocol.startup_runs)
            .map(|run| {
                self.startup_once(cold)
                    .map_err(|error| format!("run {}: {error}", run + 1))
            })
            .collect()
    }

    fn startup(&mut self) -> Vec<Metric> {
        let cold = self.startup_runs(true);
        let warm = self.startup_runs(false);
        let (cold_p95, cold_median) = percentiles_ms(&cold);
        let (warm_p95, warm_median) = percentiles_ms(&warm);
        vec![
            metric("cold_startup_p95", "ms", Limit::Maximum(300.0), cold_p95),
            metric("cold_startup_median", "ms", Limit::None, cold_median),
            metric("warm_startup_p95", "ms", Limit::None, warm_p95),
            metric("warm_startup_median", "ms", Limit::None, warm_median),
        ]
    }

    /// Memory samples and CPU window of one idle launch.
    fn idle_run(&mut self) -> Result<IdleRun, String> {
        let protocol = &self.options.protocol;
        let mut launch = self.launch(Mode::Idle, None)?;
        launch.wait_ready(self.options.ready_timeout)?;
        let ready = Instant::now();
        let pid = launch.child.id();
        let memory_start = Duration::from_secs(protocol.memory_settle_s);
        let memory_end = memory_start + Duration::from_secs(protocol.memory_window_s);
        let cpu_start = Duration::from_secs(protocol.cpu_settle_s);

        let mut private = Vec::new();
        let mut resident = Vec::new();
        let mut cpu_first: Option<(sampler::CpuSample, Instant)> = None;
        let mut cpu_result = None;
        let mut next_sample = memory_start;
        loop {
            let elapsed = ready.elapsed();
            if cpu_first.is_none() && elapsed >= cpu_start {
                launch.alive()?;
                cpu_first = Some((
                    sampler::cpu_sample(pid).map_err(|error| error.to_string())?,
                    Instant::now(),
                ));
            }
            if let Some((first_cpu, first_at)) = &cpu_first
                && cpu_result.is_none()
                && first_at.elapsed() >= Duration::from_secs(protocol.cpu_window_s)
            {
                launch.alive()?;
                let last_cpu = sampler::cpu_sample(pid).map_err(|error| error.to_string())?;
                let wall = duration_ns(first_at.elapsed());
                cpu_result = Some((cpu_window_ns(first_cpu, &last_cpu)?, wall));
            }
            if next_sample < memory_end && elapsed >= next_sample {
                launch.alive()?;
                let sample = sampler::sample_memory(pid).map_err(|error| error.to_string())?;
                private.push(sample.private_bytes);
                resident.push(sample.resident_bytes);
                // A slow sample (Windows PowerShell) skips missed slots, not samples.
                next_sample = Duration::from_secs(
                    (ready.elapsed().as_secs() + 1).max(next_sample.as_secs() + 1),
                );
            }
            if let Some((cpu_ns, wall)) = cpu_result
                && next_sample >= memory_end
            {
                launch.alive()?;
                launch.no_problem_in_log()?;
                return Ok(IdleRun {
                    private,
                    resident,
                    cpu_ns,
                    wall_ns: wall,
                });
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn idle(&mut self) -> Vec<Metric> {
        let result = self.idle_run();
        let memory = |values: fn(&IdleRun) -> &[u64]| match &result {
            Ok(run) => stats::maximum(values(run))
                .map(|max| (as_f64(max) / BYTES_PER_MB, values(run).len()))
                .ok_or_else(|| "no memory samples".to_owned()),
            Err(error) => Err(error.clone()),
        };
        let cpu = match &result {
            Ok(run) => stats::cpu_percent_of_one_core(run.cpu_ns, run.wall_ns)
                .map(|percent| (percent, 1))
                .ok_or_else(|| "empty CPU window".to_owned()),
            Err(error) => Err(error.clone()),
        };
        vec![
            metric(
                "idle_memory_max",
                "MB",
                Limit::Maximum(60.0),
                memory(|run| &run.private),
            ),
            metric(
                "idle_rss_max",
                "MB",
                Limit::None,
                memory(|run| &run.resident),
            ),
            metric(
                "idle_cpu",
                "% of one logical core",
                Limit::Maximum(0.5),
                cpu,
            ),
        ]
    }

    fn size(&self) -> Vec<Metric> {
        let mb = |path: &Path, directory: bool| -> Result<(f64, usize), String> {
            let bytes = if directory {
                directory_bytes(path)
            } else {
                fs::metadata(path).map(|meta| meta.len())
            };
            bytes
                .map(|bytes| (as_f64(bytes) / BYTES_PER_MB, 1))
                .map_err(|error| format!("{}: {error}", path.display()))
        };
        let mut metrics = vec![metric(
            "core_binary_size",
            "MB",
            Limit::Maximum(20.0),
            mb(&self.options.app, false),
        )];
        metrics.push(match &self.options.distribution {
            Some(dir) => metric(
                "distribution_size",
                "MB",
                Limit::Maximum(50.0),
                mb(dir, true),
            ),
            None => skipped(
                "distribution_size",
                "MB",
                Some(50.0),
                "no --distribution given",
            ),
        });
        metrics.push(match &self.options.archive {
            Some(file) => metric(
                "distribution_archive_size",
                "MB",
                Limit::None,
                mb(file, false),
            ),
            None => skipped(
                "distribution_archive_size",
                "MB",
                None,
                "no --archive given",
            ),
        });
        metrics
    }

    /// Runs a mode until `done` and returns its events.
    fn mode_run(
        &mut self,
        mode: Mode,
        fixture: &str,
        work: Duration,
    ) -> Result<Vec<Event>, String> {
        let fixture = self.fixture(fixture);
        let mut launch = self.launch(mode, Some(&fixture))?;
        launch.wait_ready(self.options.ready_timeout)?;
        let events = launch.wait_until("done", work + self.options.mode_timeout, |events| {
            events.iter().any(|event| event.kind == "done")
        })?;
        // An exit right after `done` can race the poll; a short grace period
        // catches it, so a program that crashes on completion fails the run.
        thread::sleep(EXIT_GRACE);
        launch.alive()?;
        launch.no_problem_in_log()?;
        Ok(events)
    }

    fn values(events: &[Event], kind: &str, field: &str) -> Result<Vec<u64>, String> {
        events
            .iter()
            .filter(|event| event.kind == kind)
            .map(|event| {
                event
                    .field(field)
                    .ok_or_else(|| format!("{kind} has no {field}"))
            })
            .collect()
    }

    fn keystrokes(&mut self, mode: Mode, name: &str) -> Metric {
        let expected = self.options.protocol.keystrokes;
        let latencies = match self.options.input {
            Input::Program => self
                .mode_run(mode, KEYSTROKE_FIXTURE, Duration::ZERO)
                .and_then(|events| Self::values(&events, "keystroke", "latency_ns")),
            Input::Os => self.os_keystrokes(mode, u64::from(expected)),
        };
        let result = latencies.and_then(|latencies| {
            if latencies.len() == usize::try_from(expected).unwrap_or(usize::MAX) {
                Ok(latencies)
            } else {
                Err(format!(
                    "{} keystroke events, expected {expected}",
                    latencies.len()
                ))
            }
        });
        metric(
            name,
            "ms",
            Limit::Maximum(self.keystroke_limit),
            percentiles_ms(&result).0,
        )
    }

    /// Types `expected` keys through the OS into the program, each after the
    /// previous one is presented, and gives their latencies.
    fn os_keystrokes(&mut self, mode: Mode, expected: u64) -> Result<Vec<u64>, String> {
        // Created before the launch, so the compositor has the keyboard by
        // the time the program is armed.
        let mut injector = pleat_os::Injector::new()?;
        let fixture = self.fixture(KEYSTROKE_FIXTURE);
        let mut launch = self.launch(mode, Some(&fixture))?;
        launch.wait_ready(self.options.ready_timeout)?;
        launch.wait_until("armed", self.options.ready_timeout, |events| {
            events.iter().any(|event| event.kind == "armed")
        })?;
        let mut inputs = Vec::new();
        for typed in 1..=expected {
            let input = injector.type_key()?;
            inputs.push(input);
            // A missing, surplus or early event stops the typing: the next
            // key could go to another window.
            let events =
                launch.wait_until("the presentation of a typed key", KEY_TIMEOUT, |events| {
                    keystroke_count(events) >= typed
                })?;
            check_acknowledgement(&events, typed, input)?;
        }
        let events = launch.wait_until("done", self.options.mode_timeout, |events| {
            events.iter().any(|event| event.kind == "done")
        })?;
        thread::sleep(EXIT_GRACE);
        launch.alive()?;
        launch.no_problem_in_log()?;
        os_latencies(
            &inputs,
            &Self::values(&events, "keystroke", "present_mono_ns")?,
        )
    }

    fn scroll(&mut self) -> Metric {
        let work = Duration::from_secs(self.options.protocol.scroll_s);
        let result = self
            .mode_run(Mode::Scroll, SCROLL_FIXTURE, work)
            .and_then(|events| Self::values(&events, "frame", "present_ns"))
            .and_then(|present| scroll_covers(&present, work).map(|()| present))
            .and_then(|present| {
                stats::frame_times(&present)
                    .ok_or_else(|| "fewer than 2 frames, or frames out of order".to_owned())
            });
        metric(
            "scroll_frame_time_p95",
            "ms",
            Limit::Maximum(16.7),
            percentiles_ms(&result).0,
        )
    }

    fn open_once(&mut self) -> Result<(u64, u64), String> {
        let fixture = self.fixture(OPEN_FIXTURE);
        let app_dir = self.app_dir().to_path_buf();
        self.options.eviction.run(&[&app_dir, &fixture])?;
        let events = self.mode_run(Mode::Open, OPEN_FIXTURE, Duration::ZERO)?;
        let open = events
            .iter()
            .find(|event| event.kind == "open")
            .ok_or("no open event")?;
        let viewport = open.field("viewport_ns").ok_or("open has no viewport_ns")?;
        let full = open.field("full_ns").ok_or("open has no full_ns")?;
        Ok((viewport, full))
    }

    fn open(&mut self) -> Vec<Metric> {
        let runs: Result<Vec<(u64, u64)>, String> = (0..self.options.protocol.open_runs)
            .map(|run| {
                self.open_once()
                    .map_err(|error| format!("run {}: {error}", run + 1))
            })
            .collect();
        let viewport = runs
            .as_ref()
            .map(|runs| runs.iter().map(|run| run.0).collect())
            .map_err(Clone::clone);
        let full = runs
            .as_ref()
            .map(|runs| runs.iter().map(|run| run.1).collect())
            .map_err(Clone::clone);
        vec![
            metric(
                "open_100mb_p95",
                "ms",
                Limit::Maximum(1000.0),
                percentiles_ms(&viewport).0,
            ),
            metric(
                "open_100mb_full_load_p95",
                "ms",
                Limit::None,
                percentiles_ms(&full).0,
            ),
        ]
    }
}

/// The frames span at least 95% of the requested scrolling time, so a
/// truncated scroll cannot pass as a fast one.
fn scroll_covers(present_ns: &[u64], requested: Duration) -> Result<(), String> {
    let span = match (present_ns.first(), present_ns.last()) {
        (Some(first), Some(last)) => last.saturating_sub(*first),
        _ => 0,
    };
    let required = duration_ns(requested) / 100 * 95;
    if span >= required {
        Ok(())
    } else {
        Err(format!(
            "frames span {} ms of the requested {} ms of scrolling",
            span / 1_000_000,
            requested.as_millis()
        ))
    }
}

fn skipped(name: &str, unit: &str, limit: Option<f64>, note: &str) -> Metric {
    Metric {
        name: name.to_owned(),
        status: Status::Skipped,
        value: None,
        unit: unit.to_owned(),
        limit,
        samples: 0,
        note: Some(note.to_owned()),
    }
}

fn directory_bytes(path: &Path) -> std::io::Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            total += directory_bytes(&entry.path())?;
        } else if kind.is_file() {
            total += entry.metadata()?.len();
        }
    }
    Ok(total)
}

fn keystroke_count(events: &[Event]) -> u64 {
    events
        .iter()
        .filter(|event| event.kind == "keystroke")
        .count()
        .try_into()
        .unwrap_or(u64::MAX)
}

/// Checks the events after the launcher typed key number `typed` at `input`:
/// exactly one `keystroke` event per typed key, the last one presented after
/// the key was typed.
fn check_acknowledgement(events: &[Event], typed: u64, input: u64) -> Result<(), String> {
    let count = keystroke_count(events);
    if count != typed {
        return Err(format!("{count} keystroke events after {typed} typed keys"));
    }
    let presented = events
        .iter()
        .rev()
        .find(|event| event.kind == "keystroke")
        .and_then(|event| event.field("present_mono_ns"))
        .ok_or("a keystroke event has no present_mono_ns")?;
    if presented < input {
        return Err("a key was presented before it was typed".to_owned());
    }
    Ok(())
}

/// Pairs each OS input time with the presentation of its key, both on the
/// shared monotonic clock.
fn os_latencies(inputs: &[u64], presented: &[u64]) -> Result<Vec<u64>, String> {
    if inputs.len() != presented.len() {
        return Err(format!(
            "{} keys typed, {} presented",
            inputs.len(),
            presented.len()
        ));
    }
    inputs
        .iter()
        .zip(presented)
        .map(|(&input, &shown)| {
            shown
                .checked_sub(input)
                .ok_or_else(|| "a key was presented before it was typed".to_owned())
        })
        .collect()
}

/// What the distribution has next to the program, which `scripts/package.sh`
/// puts there.
const BUNDLED: [&str; 6] = [
    "pleat.toml",
    "plugins/file-explorer.wasm",
    "plugins/markdown.wasm",
    "plugins/search.wasm",
    "plugins/syntax-highlight.wasm",
    "plugins/workspace.wasm",
];

/// Whether the measured program is the one in the distribution, so it has the
/// settings and the plugins of that folder. A link to another program is not.
fn is_in_distribution(options: &Options) -> bool {
    let real = |path: &Path| fs::canonicalize(path).ok();
    let distribution = options.distribution.as_deref().and_then(real);
    let app = real(&options.app);
    let folder = app.as_deref().and_then(Path::parent);
    folder.is_some() && folder == distribution.as_deref()
}

/// Whether a variable of this process changes what Pleat does. Those of the
/// test program are for it.
fn is_setting_of_pleat(name: &str) -> bool {
    // Windows does not tell capital letters from small ones.
    let name = name.to_ascii_uppercase();
    name.starts_with("PLEAT_") && !name.starts_with("PLEAT_BENCH_TARGET_")
}

/// Where a run keeps its files, by variable: in `recovery`, and not next to the
/// program, so each run starts the same.
fn own_files(options: &Options, recovery: &Path) -> Vec<(&'static str, PathBuf)> {
    let mut files = vec![
        ("PLEAT_STARTUP_FILE", recovery.join("startup")),
        ("PLEAT_LOG_DIR", recovery.join("logs")),
        ("PLEAT_PLUGIN_DATA", recovery.join("plugin-data")),
        ("PLEAT_QUARANTINE_FILE", recovery.join("quarantine.toml")),
    ];
    if !is_in_distribution(options) {
        // Not there: the settings are the defaults, without plugins.
        files.push(("PLEAT_CONFIG_FILE", recovery.join("pleat.toml")));
        files.push(("PLEAT_PLUGIN_FOLDER", recovery.join("plugins")));
    }
    files
}

/// Why the runs of `options` with these `metrics` are not gate evidence,
/// beyond the commits and the session state.
fn evidence_reasons(options: &Options, metrics: &[Metric]) -> Vec<String> {
    let mut reasons = Vec::new();
    if options.protocol != Protocol::spec() {
        reasons.push("protocol values differ from the spec".to_owned());
    }
    if options.eviction == Eviction::None {
        reasons.push("no cache eviction: cold runs are warm".to_owned());
    }
    if options.app.file_stem().and_then(|stem| stem.to_str()) != Some("pleat") {
        reasons.push("the measured program is not the pleat binary".to_owned());
    }
    if !is_in_distribution(options) {
        reasons.push("the program is not in --distribution, so it has no plugins".to_owned());
    } else if let Some(folder) = &options.distribution {
        let missing: Vec<_> = BUNDLED
            .iter()
            .filter(|file| !folder.join(file).is_file())
            .map(|file| format!("the distribution has no {file}"))
            .collect();
        let settings = fs::read_to_string(folder.join(BUNDLED[0])).ok();
        if missing.is_empty() && (settings.is_none() || settings != options.package_settings) {
            reasons.push("pleat.toml is not the one of the package".to_owned());
        }
        reasons.extend(missing);
    }
    if options.groups.len() != Group::ALL.len() {
        reasons.push("not every metric group ran".to_owned());
    }
    if metrics
        .iter()
        .any(|metric| metric.status == Status::Skipped && metric.limit.is_some())
    {
        reasons.push("a gated metric was not measured".to_owned());
    }
    if metrics.iter().any(|metric| metric.status == Status::Failed) {
        reasons.push("a metric has a failed run".to_owned());
    }
    // With program input, the program injects its keystrokes itself, so the
    // OS and compositor input path is not in the latency.
    let types = |group| matches!(group, &Group::Keystrokes | &Group::Render);
    if options.groups.iter().any(types) && options.input == Input::Program {
        reasons.push("keystrokes are injected in the program, not through the OS".to_owned());
    }
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new folder with the files of a distribution.
    fn distribution(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("pleat-{}-{name}", std::process::id()));
        fs::create_dir_all(folder.join("plugins")).unwrap_or_else(|error| panic!("{error}"));
        let write = |file: &str, bytes: &[u8]| {
            fs::write(folder.join(file), bytes).unwrap_or_else(|error| panic!("{error}"));
        };
        for file in &BUNDLED[1..] {
            write(file, b"");
        }
        write(BUNDLED[0], b"mode = \"lazy\"");
        write("pleat", b"");
        folder
    }

    fn gate_options(distribution: &Path) -> Options {
        Options {
            app: distribution.join("pleat"),
            protocol: Protocol::spec(),
            groups: Group::ALL.into_iter().collect(),
            fixtures: PathBuf::from("target/fixtures"),
            eviction: Eviction::Vmtouch,
            distribution: Some(distribution.to_owned()),
            package_settings: Some("mode = \"lazy\"".to_owned()),
            archive: None,
            work_dir: PathBuf::from("target/bench"),
            ready_timeout: Duration::from_secs(1),
            mode_timeout: Duration::from_secs(1),
            manifest_fields: Vec::new(),
            child_env: Vec::new(),
            session_check: SessionCheck::Detect,
            input: Input::Program,
        }
    }

    #[test]
    fn keystroke_limit_follows_the_refresh_rate() {
        for (display_mode, limit) in [
            ("1920x1080@60", 22.7),
            ("1920x1080@75", 19.3),
            ("1920x1080@100", 16.0),
            ("DP-1 1920x1080@144", 16.0),
            ("DP-1 1920x1080@144; HDMI-1 1920x1080@60", 16.0),
            ("unavailable", 16.0),
        ] {
            let found = keystroke_limit(display_mode);
            assert!((found - limit).abs() < 1e-9, "{display_mode}: {found}");
        }
    }

    #[test]
    fn only_the_program_of_the_distribution_has_its_plugins() {
        let settings = ["PLEAT_CONFIG_FILE", "PLEAT_PLUGIN_FOLDER"];
        let replaced = |options: &Options| {
            let files = own_files(options, Path::new("store"));
            assert!(files.iter().all(|(_, path)| path.starts_with("store")));
            settings.map(|name| files.iter().any(|(variable, _)| *variable == name))
        };
        let folder = distribution("own");
        let mut options = gate_options(&folder);
        options.input = Input::Os;
        assert_eq!(replaced(&options), [false; 2]);
        // A file of it is missing.
        fs::remove_file(folder.join(BUNDLED[3])).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            evidence_reasons(&options, &[]),
            ["the distribution has no plugins/search.wasm"]
        );
        for distribution in [None, Some(PathBuf::from("target/other"))] {
            options.distribution = distribution;
            assert_eq!(replaced(&options), [true; 2]);
            assert_eq!(
                evidence_reasons(&options, &[]),
                ["the program is not in --distribution, so it has no plugins"]
            );
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_another_program_is_not_the_distribution() {
        let folder = distribution("link");
        let other = distribution("other");
        fs::remove_file(folder.join("pleat")).unwrap_or_else(|error| panic!("{error}"));
        let link = std::os::unix::fs::symlink(other.join("pleat"), folder.join("pleat"));
        link.unwrap_or_else(|error| panic!("{error}"));
        assert!(!is_in_distribution(&gate_options(&folder)));
        assert!(is_in_distribution(&gate_options(&other)));
        let _ = fs::remove_dir_all(folder);
        let _ = fs::remove_dir_all(other);
    }

    #[test]
    fn other_settings_are_not_the_default_profile() {
        let folder = distribution("off");
        let mut options = gate_options(&folder);
        options.input = Input::Os;
        assert_eq!(evidence_reasons(&options, &[]), Vec::<String>::new());
        for settings in [Some("mode = \"eager\"".to_owned()), None] {
            options.package_settings = settings;
            assert_eq!(
                evidence_reasons(&options, &[]),
                ["pleat.toml is not the one of the package"]
            );
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_variable_for_pleat_is_found_in_any_case() {
        for (name, expected) in [
            ("PLEAT_CONFIG_FILE", true),
            ("Pleat_Config_File", true),
            ("PLEAT_BENCH_TARGET_FAULT", false),
            ("PATH", false),
        ] {
            assert_eq!(is_setting_of_pleat(name), expected, "{name}");
        }
    }

    /// The archive has the files that a run asks for.
    #[test]
    fn the_package_has_each_bundled_file() {
        let expected = include_str!("../../../scripts/smoke-archive.sh");
        for file in BUNDLED {
            assert!(expected.contains(&format!("./{file} ")), "{file}");
        }
    }

    #[test]
    fn in_program_keystrokes_are_not_gate_evidence() {
        let folder = distribution("input");
        let mut options = gate_options(&folder);
        assert_eq!(
            evidence_reasons(&options, &[]),
            ["keystrokes are injected in the program, not through the OS"]
        );
        options.input = Input::Os;
        assert_eq!(evidence_reasons(&options, &[]), Vec::<String>::new());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn each_typed_key_needs_one_later_acknowledgement() {
        let parse = |text: &str| {
            crate::events::parse(&format!("pleat-bench-events v1\n{text}"))
                .unwrap_or_else(|error| panic!("{error}"))
        };
        let one = parse("ready wall_ns=1\narmed\nkeystroke present_mono_ns=150\n");
        assert_eq!(check_acknowledgement(&one, 1, 100), Ok(()));
        // Presented before it was typed: an earlier change, not this key.
        assert!(check_acknowledgement(&one, 1, 200).is_err());
        // Two events for one key, as from a repeat: stop typing.
        let two = parse("keystroke present_mono_ns=150\nkeystroke present_mono_ns=160\n");
        assert!(check_acknowledgement(&two, 1, 100).is_err());
        let wrong = parse("keystroke latency_ns=5\n");
        assert!(check_acknowledgement(&wrong, 1, 100).is_err());
    }

    #[test]
    fn os_latencies_pair_inputs_with_presentations() {
        assert_eq!(os_latencies(&[100, 500], &[150, 520]), Ok(vec![50, 20]));
        assert!(os_latencies(&[100], &[]).is_err());
        assert!(os_latencies(&[100], &[90]).is_err());
    }

    #[test]
    fn limits_decide_the_status() {
        assert_eq!(
            metric("a", "ms", Limit::Maximum(300.0), Ok((300.0, 20))).status,
            Status::Pass
        );
        assert_eq!(
            metric("a", "ms", Limit::Maximum(300.0), Ok((300.1, 20))).status,
            Status::Fail
        );
        assert_eq!(
            metric("a", "ms", Limit::None, Ok((1.0, 1))).status,
            Status::Reported
        );
        let failed = metric("a", "ms", Limit::Maximum(1.0), Err("timeout".to_owned()));
        assert_eq!((failed.status, failed.value), (Status::Failed, None));
    }

    #[test]
    fn one_failed_run_fails_the_percentiles() {
        let (p95, median) = percentiles_ms(&Err("run 3: timeout".to_owned()));
        assert_eq!(p95, Err("run 3: timeout".to_owned()));
        assert_eq!(median, Err("run 3: timeout".to_owned()));
        let (p95, _) = percentiles_ms(&Ok(vec![1_000_000, 3_000_000, 2_000_000]));
        assert_eq!(p95, Ok((3.0, 3)));
    }

    #[test]
    fn scroll_must_cover_the_requested_time() {
        let thirty = Duration::from_secs(30);
        let frames: Vec<u64> = (0..=4320).map(|index| index * 6_944_444).collect();
        assert_eq!(scroll_covers(&frames, thirty), Ok(()));
        assert!(scroll_covers(&[0, 1_000_000], thirty).is_err());
        assert!(scroll_covers(&[], thirty).is_err());
    }

    #[test]
    fn cpu_window_fails_when_time_goes_backwards() {
        let sample = |total_ns, pids: &[u32]| sampler::CpuSample {
            total_ns,
            pids: pids.iter().copied().collect(),
        };
        assert_eq!(
            cpu_window_ns(&sample(100, &[1]), &sample(350, &[1, 2])),
            Ok(250)
        );
        assert!(cpu_window_ns(&sample(100, &[1, 2]), &sample(50, &[1])).is_err());
        if cfg!(windows) {
            assert!(cpu_window_ns(&sample(100, &[1, 2]), &sample(500, &[1])).is_err());
        }
    }

    #[test]
    fn groups_round_trip() {
        for group in Group::ALL {
            assert_eq!(Group::parse(group.as_str()), Some(group));
        }
    }
}
