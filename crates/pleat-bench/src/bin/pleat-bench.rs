//! Benchmark launcher: runs the spec §5 benchmark protocol against a program
//! and writes a JSON report. See `docs/benchmark.md`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use pleat_bench::compare::{Regression, regressions};
use pleat_bench::report::{Protocol, REPORT_FORMAT, Report, Status};
use pleat_bench::runner::{self, Eviction, Group, Options, SessionCheck};
use pleat_instrument::Input;

const USAGE: &str = "\
usage: pleat-bench --app <program> [options]
       pleat-bench --compare <baseline> <first run> <second run>

  --compare                compares two reports of a candidate, one after the
                           other, with the report of the accepted baseline

  --out <file>             report path (default target/bench/report.json)
  --fixtures <dir>         fixtures and manifest (default target/fixtures)
  --only <groups>          comma-separated: size,startup,idle,keystrokes,render,
                           scroll,open
  --evict <method>         vmtouch | none | command (default: vmtouch on Linux)
  --evict-command <line>   shell command run before each cold run (implies --evict command)
  --distribution <dir>     extracted distribution, for the distribution size; the
                           program in it runs with its settings and plugins
  --archive <file>         distribution archive, for the reported archive size
  --set <field>=<value>    manifest field, such as candidate_commit or display_mode
  --quick                  short protocol values for testing the harness (not gate evidence)
  --input <who>            who types the keystrokes: program (default; not gate
                           evidence) or os (uinput on Linux, SendInput on
                           Windows: the keys go to the focused window, so do
                           not touch the machine during the run)
  --ready-timeout-ms <ms>  time to the ready event before a run fails (default 30000)
  --mode-timeout-ms <ms>   extra time for a mode before a run fails (default 120000)
  --no-session-check       on Windows, do not require an unlocked session with
                           the display on from before the runs until after them
                           (not gate evidence)

Exit status: 0 all metrics measured and within limits, 1 a metric failed or is
above its limit, 2 usage or setup error. With --compare: 0 no regression, 1 a
metric is more than 5 % worse in both runs, 2 the reports cannot be compared.";

fn main() -> ExitCode {
    let mut stderr = io::stderr();
    let words: Vec<String> = std::env::args().skip(1).collect();
    if words.first().is_some_and(|word| word == "--compare") {
        return compare(&words[1..]);
    }
    let options = match parse(words.into_iter()) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            let _ = writeln!(io::stdout(), "{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            let _ = writeln!(stderr, "pleat-bench: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (options, out) = options;
    let report = match runner::run(&options) {
        Ok(report) => report,
        Err(message) => {
            let _ = writeln!(stderr, "pleat-bench: {message}");
            return ExitCode::from(2);
        }
    };
    if let Err(message) = write_report(&report, &out) {
        let _ = writeln!(stderr, "pleat-bench: {message}");
        return ExitCode::from(2);
    }
    let _ = write!(io::stdout(), "{}", summary(&report, &out));
    if report.failed() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Prints each regression of a candidate, or that there is none.
fn compare(paths: &[String]) -> ExitCode {
    let found = match paths {
        [baseline, first, second] => regressions_of([baseline, first, second]),
        _ => Err("--compare needs three reports".to_owned()),
    };
    let found = match found {
        Ok(found) => found,
        Err(message) => {
            let _ = writeln!(io::stderr(), "pleat-bench: {message}");
            return ExitCode::from(2);
        }
    };
    for one in &found {
        let [first, second] = one.runs;
        let _ = writeln!(
            io::stdout(),
            "WORSE      {:<28} {:.3} {unit}, then {first:.3} and {second:.3} {unit}",
            one.name,
            one.baseline,
            unit = one.unit,
        );
    }
    if found.is_empty() {
        let _ = writeln!(
            io::stdout(),
            "no metric is more than 5 % worse in both runs"
        );
        return ExitCode::SUCCESS;
    }
    ExitCode::from(1)
}

fn regressions_of(paths: [&String; 3]) -> Result<Vec<Regression>, String> {
    let read = |path: &String| -> Result<Report, String> {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
        let report: Report =
            serde_json::from_str(&text).map_err(|error| format!("{path}: {error}"))?;
        if report.format != REPORT_FORMAT {
            return Err(format!("{path}: the format is not {REPORT_FORMAT}"));
        }
        Ok(report)
    };
    let [baseline, first, second] = paths;
    regressions(&read(baseline)?, [&read(first)?, &read(second)?])
}

fn write_report(report: &Report, out: &PathBuf) -> Result<(), String> {
    if let Some(parent) = out.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(report).map_err(|error| error.to_string())?;
    std::fs::write(out, json + "\n").map_err(|error| format!("{}: {error}", out.display()))
}

fn summary(report: &Report, out: &Path) -> String {
    let mut text = String::new();
    for metric in &report.metrics {
        let status = match metric.status {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Reported => "info",
            Status::Failed => "FAILED RUN",
            Status::Skipped => "skipped",
        };
        let value = metric.value.map_or_else(
            || "-".to_owned(),
            |value| format!("{value:.3} {}", metric.unit),
        );
        let limit = metric.limit.map_or_else(String::new, |limit| {
            format!(" (max {limit} {})", metric.unit)
        });
        let note = metric
            .note
            .as_ref()
            .map_or_else(String::new, |note| format!(": {note}"));
        let _ = writeln!(
            text,
            "{status:<10} {:<28} {value}{limit}{note}",
            metric.name
        );
    }
    if report.gate_evidence {
        text.push_str("gate evidence: yes\n");
    } else {
        let _ = writeln!(
            text,
            "gate evidence: no ({})",
            report.not_gate_evidence_reasons.join("; ")
        );
    }
    let _ = writeln!(text, "report: {}", out.display());
    text
}

type Parsed = (Options, PathBuf);

fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Parsed>, String> {
    let mut app = None;
    let mut out = PathBuf::from("target/bench/report.json");
    let mut options = Options {
        app: PathBuf::new(),
        protocol: Protocol::spec(),
        groups: Group::ALL.into_iter().collect(),
        fixtures: PathBuf::from("target/fixtures"),
        eviction: if cfg!(target_os = "linux") {
            Eviction::Vmtouch
        } else {
            Eviction::None
        },
        distribution: None,
        package_settings: None,
        archive: None,
        work_dir: PathBuf::from("target/bench"),
        ready_timeout: Duration::from_secs(30),
        mode_timeout: Duration::from_secs(120),
        manifest_fields: Vec::new(),
        child_env: Vec::new(),
        session_check: SessionCheck::Detect,
        input: Input::Program,
    };
    let mut eviction_given = false;
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--app" => app = Some(PathBuf::from(value("--app")?)),
            "--out" => out = PathBuf::from(value("--out")?),
            "--fixtures" => options.fixtures = PathBuf::from(value("--fixtures")?),
            "--only" => {
                options.groups = value("--only")?
                    .split(',')
                    .map(|name| {
                        Group::parse(name.trim()).ok_or_else(|| format!("unknown group {name:?}"))
                    })
                    .collect::<Result<BTreeSet<_>, _>>()?;
            }
            "--evict" => {
                eviction_given = true;
                options.eviction = match value("--evict")?.as_str() {
                    "vmtouch" => Eviction::Vmtouch,
                    "none" => Eviction::None,
                    // Keeps a command given earlier with --evict-command.
                    "command" => match options.eviction {
                        Eviction::Command(ref line) => Eviction::Command(line.clone()),
                        _ => Eviction::Command(String::new()),
                    },
                    other => return Err(format!("unknown eviction {other:?}")),
                };
            }
            "--evict-command" => {
                eviction_given = true;
                options.eviction = Eviction::Command(value("--evict-command")?);
            }
            "--distribution" => {
                options.distribution = Some(PathBuf::from(value("--distribution")?));
            }
            "--archive" => options.archive = Some(PathBuf::from(value("--archive")?)),
            "--set" => {
                let pair = value("--set")?;
                let (name, field) = pair
                    .split_once('=')
                    .ok_or_else(|| format!("--set {pair:?} is not field=value"))?;
                options
                    .manifest_fields
                    .push((name.to_owned(), field.to_owned()));
            }
            "--quick" => options.protocol = Protocol::quick(),
            "--input" => {
                let name = value("--input")?;
                options.input =
                    Input::parse(&name).ok_or_else(|| format!("unknown input {name:?}"))?;
            }
            "--no-session-check" => options.session_check = SessionCheck::Skip,
            "--ready-timeout-ms" => {
                options.ready_timeout =
                    Duration::from_millis(number(&value("--ready-timeout-ms")?)?);
            }
            "--mode-timeout-ms" => {
                options.mode_timeout = Duration::from_millis(number(&value("--mode-timeout-ms")?)?);
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    // Not searched in PATH: the program is the file that is checked and measured.
    let app = app.ok_or("--app is required")?;
    // A folder without such plugins has none, and the report then says why.
    let plugins = options.distribution.as_ref().map(|one| one.join("plugins"));
    options.package_settings = plugins.and_then(|one| pleat_package::settings::of(&one).ok());
    options.app = std::path::absolute(app).map_err(|error| format!("--app: {error}"))?;
    if options.eviction == Eviction::Command(String::new()) {
        return Err("--evict command needs --evict-command <line>".to_owned());
    }
    let cold = options.groups.contains(&Group::Startup) || options.groups.contains(&Group::Open);
    if cold && !eviction_given && options.eviction == Eviction::None {
        return Err("cold runs need a cache eviction: give --evict-command (Windows: RAMMap64.exe -accepteula -Es as administrator) or --evict none".to_owned());
    }
    Ok(Some((options, out)))
}

fn number(text: &str) -> Result<u64, String> {
    text.parse()
        .map_err(|_| format!("{text:?} is not a number"))
}
