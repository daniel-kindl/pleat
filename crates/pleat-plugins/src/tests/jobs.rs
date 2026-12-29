//! Background jobs of plugins (R-036; section 11.7 of the ABI document).

use std::thread;

use pleat_kernel::Buffer;

use super::abc;
use super::events::{Code, ECHO, grants_but, host_with};
use crate::call::StagedJob;
use crate::{
    Diagnostic, JobCall, JobState, Limit, Limits, PluginError, PluginHost, Problem, Quarantine,
    RenderReason, Settings, Status,
};

const UPPER: &str = "example.upper";
const RUN: &str = "example.upper.run";
const SPAWN: u32 = 0x0207;
const CANCEL: u32 = 0x0208;
const REGISTER: u32 = 0x0201;
const FIND: u32 = 0x0203;
/// Puts `x` for the first byte of the document that the command gave.
const EDIT: &str = "(global.set $status (call $request (local.get $call) (i32.const 0x0102)
      (i32.const 128) (i32.const 65) (i32.const 1000)))
    (if (global.get $status) (then (return (global.get $status))))";
/// Keeps the document of a command for a later edit at its first revision.
const KEEP_DOCUMENT: &str = "(drop (call $input_read (local.get $call) (i32.const 16)
      (i32.const 144) (i32.const 8) (i32.const 1000)))
    (i64.store (i32.const 152) (i64.const 1))";
/// Returns when it is cancelled, with that status.
const UNTIL_CANCELLED: &str = "(loop $again
      (br_if $again (i32.eqz (call $is_cancelled (local.get $call)))))
    (return (i32.const -12))";
/// Never asks.
const FOREVER: &str = "(loop $again (br $again))";

/// A plugin whose command spawns this many jobs, which run `job`. It returns
/// each event as its error, so the diagnostics have it.
fn plugin(jobs: usize, job: &str) -> Code {
    let mut code = Code {
        command: KEEP_DOCUMENT.to_owned(),
        event: ECHO.to_owned(),
        job: job.to_owned(),
        ..Code::default()
    };
    for number in 0..jobs {
        let input = format!(r#"{{"name":"example.upper.work","params":{{"n":{number}}}}}"#);
        let request = code.request(SPAWN, &input);
        code.command += &request;
    }
    code
}

/// Writes `output` as the output of the job.
fn write(code: &mut Code, output: &str) {
    // The place of a request's input, without the request.
    let request = code.request(SPAWN, output);
    let place = request.split("(i32.const ").nth(2);
    let place = place.and_then(|rest| rest.split(')').next());
    let place = place.unwrap_or_default();
    let call = format!(
        "(drop (call $output_write (local.get $call) (i32.const {place}) (i32.const {})))",
        output.len()
    );
    code.job += &call;
}

fn started(code: &Code, background_fuel: u64) -> PluginHost {
    let limits = |_: &str| Limits {
        background_fuel,
        ..Limits::default()
    };
    let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
    host.start(&mut abc());
    assert_eq!(host.diagnostics(), []);
    host
}

/// With fuel for a job that runs until the test cancels it, also if a slow
/// computer does that late.
fn host(code: &Code) -> PluginHost {
    started(code, 10_000_000_000)
}

fn run(host: &mut PluginHost, buffer: &mut Buffer) {
    assert_eq!(host.run_command(RUN, buffer), Ok(()));
}

fn next(host: &mut PluginHost, buffer: &Buffer) -> JobCall {
    host.start_job(buffer)
        .unwrap_or_else(|| panic!("no job waits"))
}

fn on_a_thread(call: JobCall) {
    let ended = thread::spawn(move || call.run()).join();
    assert!(ended.is_ok());
}

/// The events that the plugin got, as (status, output), and the other problems.
fn heard(host: &PluginHost) -> (Vec<(i32, String)>, Vec<&Problem>) {
    let mut events = Vec::new();
    let mut others = Vec::new();
    for diagnostic in host.diagnostics() {
        match &diagnostic.problem {
            Problem::Event(name, PluginError::Failed { message, .. }) => {
                assert_eq!(name, "pleat.job.finished");
                assert!(message.starts_with(
                    r#"{"event":"pleat.job.finished","payload":{"job":"00000000000000"#
                ));
                assert!(message.ends_with(r#"},"source":"pleat"}"#), "{message}");
                let status = message.split(r#""status":"#).nth(1).unwrap_or_default();
                let (status, output) = status.split_once(",\"output\":").unwrap_or_default();
                let output = output.trim_end_matches(r#","source":"pleat"}"#);
                let output = output.strip_suffix('}').unwrap_or_default();
                events.push((status.parse().unwrap_or(i32::MAX), output.to_owned()));
            }
            problem => others.push(problem),
        }
    }
    (events, others)
}

fn cancelled() -> (i32, String) {
    (Status::Cancelled.code(), "{}".to_owned())
}

#[test]
fn a_call_for_a_job_can_move_to_another_thread() {
    const fn is_send<T: Send>() {}
    is_send::<JobCall>();
}

#[test]
fn a_job_runs_beside_the_host_and_its_plugin_hears_its_output() {
    let mut code = plugin(1, EDIT);
    write(&mut code, r#"{"found":3}"#);
    let mut host = host(&code);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    assert!(host.start_job(&buffer).is_none());
    host.finish_jobs(&mut buffer);
    assert_eq!(buffer.text(), "abc");
    let calls = |host: &PluginHost| {
        let metrics: Vec<_> = host.metrics().collect();
        (metrics[0].1.calls, metrics[0].1.fuel)
    };
    let (before, fuel) = calls(&host);
    on_a_thread(call);
    assert_eq!(buffer.text(), "abc");
    host.finish_jobs(&mut buffer);
    // The job, and the event that tells of it.
    let (after, more) = calls(&host);
    assert_eq!(after, before + 2);
    assert!(more > fuel);
    assert_eq!(buffer.text(), "xbc");
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "abc");
    let found = (0, r#"{"found":3}"#.to_owned());
    assert_eq!(heard(&host), (vec![found], vec![]));
    assert!(host.start_job(&buffer).is_none());
}

#[test]
fn jobs_of_one_plugin_run_in_their_order() {
    // The input of the job, as its message.
    let mut host = host(&plugin(3, ECHO));
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    for _ in 0..3 {
        on_a_thread(next(&mut host, &buffer));
        assert!(host.start_job(&buffer).is_none());
        host.finish_jobs(&mut buffer);
    }
    let (events, problems) = heard(&host);
    let failed = (Status::PluginFailed.code(), "{}".to_owned());
    assert_eq!(events, vec![failed; 3]);
    for (number, problem) in problems.into_iter().enumerate() {
        let Problem::Job(name, PluginError::Failed { status: 1, message }) = problem else {
            panic!("{problem:?}");
        };
        assert_eq!(name, "example.upper.work");
        let input = format!(r#","name":"example.upper.work","params":{{"n":{number}}}}}"#);
        assert!(message.ends_with(&input), "{message}");
    }
}

#[test]
fn a_job_does_not_change_a_text_that_the_user_changed() {
    for edits in [true, false] {
        let mut code = plugin(1, if edits { EDIT } else { "" });
        write(&mut code, "{}");
        let mut host = host(&code);
        let mut buffer = abc();
        run(&mut host, &mut buffer);
        let call = next(&mut host, &buffer);
        buffer.insert("new");
        on_a_thread(call);
        host.finish_jobs(&mut buffer);
        assert_eq!(buffer.text(), "new");
        // One that only reads has a result all the same.
        let status = if edits {
            Status::StaleRevision.code()
        } else {
            0
        };
        assert_eq!(heard(&host).0, [(status, "{}".to_owned())]);
    }
}

#[test]
fn a_job_does_not_change_another_document_with_the_same_revision() {
    let mut code = plugin(1, EDIT);
    write(&mut code, "{}");
    let mut host = host(&code);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    on_a_thread(call);
    host.close_document();
    let mut other = Buffer::from_text("other");
    assert_eq!(other.revision(), buffer.revision());
    host.finish_jobs(&mut other);
    assert_eq!(other.text(), "other");
    let stale = (Status::StaleRevision.code(), "{}".to_owned());
    assert_eq!(heard(&host).0, [stale]);
}

#[test]
fn a_plugin_hears_why_its_job_failed() {
    let wrote = |output: &str| {
        let mut code = plugin(1, "");
        write(&mut code, output);
        code
    };
    let deep = format!("{}1{}", r#"{"a":"#.repeat(63), "}".repeat(63));
    for (code, expected) in [
        (plugin(1, "(return (i32.const 3))"), Status::PluginFailed),
        (plugin(1, "(return (i32.const -9))"), Status::NotFound),
        (plugin(1, "unreachable"), Status::PluginFailed),
        (plugin(1, FOREVER), Status::LimitExceeded),
        (plugin(1, ""), Status::BadJson),
        (wrote("[1]"), Status::BadJson),
        (wrote(&deep), Status::LimitExceeded),
    ] {
        let mut host = started(&code, 1_000_000);
        let mut buffer = abc();
        run(&mut host, &mut buffer);
        on_a_thread(next(&mut host, &buffer));
        host.finish_jobs(&mut buffer);
        let (events, problems) = heard(&host);
        assert_eq!(events, [(expected.code(), "{}".to_owned())]);
        assert!(matches!(problems[..], [Problem::Job(..)]), "{problems:?}");
    }
}

#[test]
fn a_job_has_the_background_fuel() {
    let count = "(global.set $status (i32.const 5000000))
        (loop $again
          (global.set $status (i32.sub (global.get $status) (i32.const 1)))
          (br_if $again (global.get $status)))";
    let mut code = plugin(1, count);
    write(&mut code, "{}");
    for (background, expected) in [(100_000_000, 0), (10_000_000, Status::LimitExceeded.code())] {
        let mut host = started(&code, background);
        let mut buffer = abc();
        run(&mut host, &mut buffer);
        on_a_thread(next(&mut host, &buffer));
        host.finish_jobs(&mut buffer);
        let (events, problems) = heard(&host);
        assert_eq!(events, [(expected, "{}".to_owned())]);
        let limit = PluginError::Limit(Limit::Fuel(background));
        let failed = Problem::Job("example.upper.work".to_owned(), limit);
        let failed = (expected != 0).then_some(&failed);
        assert_eq!(problems, failed.into_iter().collect::<Vec<_>>());
    }
}

/// Runs the call on a thread and waits until it has begun. The host would take
/// it back unused before that.
fn begin(call: JobCall) -> thread::JoinHandle<()> {
    let has_begun = call.has_begun();
    let worker = thread::spawn(move || call.run());
    while !has_begun() {
        thread::yield_now();
    }
    worker
}

#[test]
fn a_command_cancels_the_job_of_its_plugin() {
    let mut host = host(&plugin(1, UNTIL_CANCELLED));
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    let worker = begin(call);
    // It spawns another one.
    run(&mut host, &mut buffer);
    assert!(worker.join().is_ok());
    assert_eq!(heard(&host), (vec![cancelled()], vec![]));
    assert_eq!(host.stores_created(), 1);
    assert!(host.start_job(&buffer).is_some());
    assert!(host.start_job(&buffer).is_none());
}

#[test]
fn a_cancelled_job_can_request_and_write_nothing() {
    let mut code = plugin(
        1,
        "(loop $again (br_if $again (i32.eqz (call $is_cancelled (local.get $call)))))",
    );
    let request = code.request(SPAWN, r#"{"name":"example.upper.more","params":{}}"#);
    // Traps if either works, which would be a problem.
    code.job += &request.replace(
        "(then (return (global.get $status)))",
        "(then (if (i32.eq (global.get $status) (i32.const -12)) (then
           (if (i32.eq (call $output_write (local.get $call) (i32.const 0) (i32.const 1))
                 (i32.const -12)) (then (return (i32.const 0)))))))",
    );
    code.job += "unreachable";
    let mut host = host(&code);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    let worker = begin(call);
    run(&mut host, &mut buffer);
    assert!(worker.join().is_ok());
    assert_eq!(heard(&host), (vec![cancelled()], vec![]));
}

#[test]
fn a_command_does_not_wait_for_a_job_that_never_asks() {
    // Fuel for longer than the host waits.
    let mut host = started(&plugin(1, FOREVER), 1_000_000_000);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    drop(begin(call));
    run(&mut host, &mut buffer);
    let lost = Problem::JobLost("example.upper.work".to_owned());
    assert_eq!(heard(&host), (vec![cancelled()], vec![&lost]));
    // The command ran in a new instance.
    assert_eq!(host.stores_created(), 2);
    host.finish_jobs(&mut buffer);
    assert_eq!(host.diagnostics().len(), 2);
}

#[test]
fn a_command_does_not_cancel_a_job_that_no_thread_has_begun() {
    let mut code = plugin(1, "");
    write(&mut code, "{}");
    let mut host = host(&code);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    run(&mut host, &mut buffer);
    // Too late: the host has the program.
    on_a_thread(call);
    host.finish_jobs(&mut buffer);
    assert_eq!(heard(&host), (vec![], vec![]));
    for _ in 0..2 {
        on_a_thread(next(&mut host, &buffer));
        host.finish_jobs(&mut buffer);
    }
    assert_eq!(heard(&host).0, vec![(0, "{}".to_owned()); 2]);
}

#[test]
fn events_wait_for_the_job_of_their_plugin() {
    let mut code = plugin(1, "");
    write(&mut code, "{}");
    code.activate = code.subscribe("example.other.said");
    let mut other = Code::default();
    other.command = other.publish("example.other.said", "{}");
    let files = [code.build(UPPER), other.build("example.other")];
    let mut host = host_with(&files, &Quarantine::default(), |_| Limits::default());
    let mut buffer = abc();
    host.start(&mut buffer);
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    assert_eq!(host.run_command("example.other.run", &mut buffer), Ok(()));
    host.finish_jobs(&mut buffer);
    assert_eq!(host.diagnostics(), []);
    on_a_thread(call);
    host.finish_jobs(&mut buffer);
    let names = host.diagnostics().iter().map(|d| match &d.problem {
        Problem::Event(name, _) => name.as_str(),
        problem => panic!("{problem:?}"),
    });
    let names: Vec<_> = names.collect();
    assert_eq!(names, ["example.other.said", "pleat.job.finished"]);
}

#[test]
fn a_plugin_hears_of_its_job_after_as_many_events_as_can_wait() {
    let mut code = plugin(1, "");
    write(&mut code, "{}");
    code.activate = code.subscribe("example.other.said");
    let mut other = Code::default();
    other.command = other.publish("example.other.said", "{}");
    let files = [code.build(UPPER), other.build("example.other")];
    let mut host = host_with(&files, &Quarantine::default(), |_| Limits::default());
    let mut buffer = abc();
    host.start(&mut buffer);
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    for _ in 0..100 {
        assert_eq!(host.run_command("example.other.run", &mut buffer), Ok(()));
    }
    assert_eq!(host.diagnostics(), []);
    // One more has no place.
    assert_eq!(host.run_command("example.other.run", &mut buffer), Ok(()));
    let too_many = Problem::TooManyEvents("example.other.said".to_owned());
    assert_eq!(host.diagnostics()[0].problem, too_many);
    on_a_thread(call);
    host.finish_jobs(&mut buffer);
    let finished = |diagnostic: &Diagnostic| matches!(&diagnostic.problem, Problem::Event(name, _) if name == "pleat.job.finished");
    assert_eq!(host.diagnostics().len(), 102);
    assert!(host.diagnostics().last().is_some_and(finished));
}

#[test]
fn a_plugin_hears_of_jobs_later_that_it_cancels_without_an_end() {
    // Each event cancels the job that waits and spawns one, so another event
    // follows.
    let mut code = plugin(2, "");
    write(&mut code, "{}");
    code.command += &keep_it();
    let spawn = code.request(SPAWN, r#"{"name":"example.upper.work","params":{}}"#);
    code.event = cancel_kept() + &spawn + &keep_it();
    let mut host = host(&code);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    on_a_thread(next(&mut host, &buffer));
    host.finish_jobs(&mut buffer);
    let too_many = Problem::TooManyEvents("pleat.job.finished".to_owned());
    let stops = |host: &PluginHost| {
        let all = host.diagnostics().iter();
        all.filter(|d| d.problem == too_many).count()
    };
    assert_eq!(stops(&host), 1);
    // The one that was put off comes now, and as many after it.
    host.finish_jobs(&mut buffer);
    assert_eq!(stops(&host), 2);
}

#[test]
fn a_job_that_no_thread_takes_ends() {
    let mut host = host(&plugin(1, ""));
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    drop(next(&mut host, &buffer));
    host.finish_jobs(&mut buffer);
    let lost = Problem::JobLost("example.upper.work".to_owned());
    assert_eq!(heard(&host), (vec![cancelled()], vec![&lost]));
    // The plugin is free, in the same instance.
    run(&mut host, &mut buffer);
    assert_eq!(host.stores_created(), 1);
}

#[test]
fn a_lost_job_has_cancelled_what_it_said() {
    let mut code = plugin(2, "");
    code.command += &keep_it();
    code.job = cancel_kept() + FOREVER;
    let mut host = started(&code, 1_000_000_000);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    drop(begin(call));
    // Until it has asked.
    thread::sleep(std::time::Duration::from_millis(100));
    let same = without("workspace.read");
    host.configure(|_| Some(&same), &mut buffer);
    let lost = Problem::JobLost("example.upper.work".to_owned());
    assert_eq!(heard(&host), (vec![cancelled(); 2], vec![&lost]));
    assert!(host.start_job(&buffer).is_none());
}

/// A plugin with a panel whose command spawns two jobs that run `job`.
fn with_panel(job: &str) -> Code {
    let mut code = plugin(2, job);
    let input = r#"{"point":"panel","id":"example.upper.panel","title":"P","styles":[]}"#;
    code.activate = code.request(REGISTER, input);
    code
}

/// Whether the plugin heard of each job that the user stopped it.
fn hears_of_the_user(host: &PluginHost) -> Vec<bool> {
    let all = host.diagnostics().iter();
    all.filter_map(|diagnostic| match &diagnostic.problem {
        Problem::Event(_, error) => Some(error.to_string().contains(r#""stopped":true"#)),
        _ => None,
    })
    .collect()
}

#[test]
fn the_user_stops_the_jobs_of_a_panel() {
    const PANEL: &str = "example.upper.panel";
    let mut host = host(&with_panel(UNTIL_CANCELLED));
    let mut buffer = abc();
    assert_eq!(host.job_state(PANEL), JobState::None);
    run(&mut host, &mut buffer);
    assert_eq!(host.job_state(PANEL), JobState::Working);
    assert_eq!(host.job_state("example.other.panel"), JobState::None);
    let worker = begin(next(&mut host, &buffer));
    // To run a command is not to stop the job.
    run(&mut host, &mut buffer);
    assert!(worker.join().is_ok());
    assert_eq!(hears_of_the_user(&host), [false]);
    let worker = begin(next(&mut host, &buffer));
    host.stop_jobs("example.other.panel", &mut buffer);
    assert_eq!(host.job_state(PANEL), JobState::Working);
    host.stop_jobs(PANEL, &mut buffer);
    assert!(worker.join().is_ok());
    assert_eq!(host.job_state(PANEL), JobState::None);
    assert_eq!(heard(&host), (vec![cancelled(); 4], vec![]));
    assert_eq!(hears_of_the_user(&host), [false, true, true, true]);
    assert!(host.start_job(&buffer).is_none());
    assert_eq!(host.stores_created(), 1);
}

#[test]
fn a_job_that_never_asks_ends_when_the_user_stops_it() {
    let mut host = started(&with_panel(FOREVER), 1_000_000_000);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    drop(begin(next(&mut host, &buffer)));
    let begin = std::time::Instant::now();
    host.stop_jobs("example.upper.panel", &mut buffer);
    // The limit of AC-032a.
    assert!(begin.elapsed() < std::time::Duration::from_millis(250));
    let lost = Problem::JobLost("example.upper.work".to_owned());
    assert_eq!(heard(&host).1, [&lost]);
    assert!(host.start_job(&buffer).is_none());
}

#[test]
fn a_render_that_nobody_asked_for_waits_for_the_job() {
    let mut code = plugin(1, UNTIL_CANCELLED);
    let input = r#"{"point":"panel","id":"example.upper.panel","title":"P","styles":[]}"#;
    code.activate = code.request(REGISTER, input);
    code.render = "(return (i32.const 7))".to_owned();
    let mut host = host(&code);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    let worker = begin(call);
    let mut render = |reason| {
        let id = "example.upper.panel";
        host.render_surface(id, reason, (10, 10), &mut buffer)
    };
    assert_eq!(render(RenderReason::Document), Err(PluginError::Busy));
    let ran = render(RenderReason::Open);
    assert!(matches!(ran, Err(PluginError::Failed { status: 7, .. })));
    assert!(worker.join().is_ok());
    assert_eq!(heard(&host), (vec![cancelled()], vec![]));
}

/// Code that cancels the job that the last request spawned.
fn cancel_it() -> String {
    keep_it() + &cancel_kept() + "(if (global.get $status) (then (return (global.get $status))))"
}

/// Keeps the answer to the last request, which names the job that it spawned.
fn keep_it() -> String {
    "(drop (call $result_read (local.get $call) (i32.const 0) (i32.const 30000)
       (i32.const 40) (i32.const 1000)))"
        .to_owned()
}

/// Cancels the job of the kept answer, if it waits.
fn cancel_kept() -> String {
    format!(
        "(global.set $status (call $request (local.get $call) (i32.const {CANCEL})
           (i32.const 30000) (i32.const 26) (i32.const 1000)))"
    )
}

#[test]
fn a_plugin_cancels_a_job_that_waits() {
    // In the call that spawned it, it never was.
    let mut code = plugin(2, "");
    code.command += &cancel_it();
    let mut upper = host(&code);
    let mut buffer = abc();
    run(&mut upper, &mut buffer);
    assert!(upper.start_job(&buffer).is_some());
    assert!(upper.start_job(&buffer).is_none());
    assert_eq!(heard(&upper), (vec![], vec![]));

    // Twice: the second time there is none.
    code.command += &cancel_it()
        .split_once('\n')
        .map_or_else(String::new, |(_, rest)| {
            rest[rest.find("(global.set").unwrap_or(0)..].to_owned()
        });
    let stale = host(&code).run_command(RUN, &mut buffer);
    let status = Status::StaleHandle.code();
    assert!(
        matches!(stale, Err(PluginError::Failed { status: got, .. }) if got == status),
        "{stale:?}"
    );

    // In a later call, also if that one fails.
    let mut code = plugin(0, "");
    let spawn = code.request(SPAWN, r#"{"name":"example.upper.work","params":{}}"#);
    let (read, cancel) = cancel_it()
        .split_once("(global.set")
        .map_or_default(|(read, cancel)| (read.to_owned(), format!("(global.set{cancel}")));
    code.command = format!(
        "(if (i64.eqz (global.get $kept)) (then {spawn} {read}
           (global.set $kept (i64.const 1)) (return (i32.const 0))))
         {cancel} (return (i32.const 9))"
    );
    let mut host = host(&code);
    run(&mut host, &mut buffer);
    let failed = host.run_command(RUN, &mut buffer);
    assert!(matches!(failed, Err(PluginError::Failed { status: 9, .. })));
    assert!(host.start_job(&buffer).is_none());
    assert_eq!(heard(&host), (vec![cancelled()], vec![]));
}

#[test]
fn a_job_cannot_use_services() {
    let mut code = plugin(1, "");
    code.job = code.request(FIND, r#"{"service":"a.b","version":"1.0.0"}"#);
    let mut host = host(&code);
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    on_a_thread(next(&mut host, &buffer));
    host.finish_jobs(&mut buffer);
    let status = Status::Unsupported.code();
    assert_eq!(heard(&host).0, [(status, "{}".to_owned())]);
}

#[test]
fn a_job_needs_its_capability() {
    let file = plugin(1, "").build(UPPER);
    let settings = super::trusted(std::slice::from_ref(&file), |_| crate::Mode::Eager);
    let settings = |id: &str| crate::Settings {
        grants: grants_but("jobs.spawn"),
        ..settings(id)
    };
    let files = super::named_files(std::slice::from_ref(&file));
    let quarantine = Quarantine::default();
    let mut host = PluginHost::new(files, &crate::Policy::Digest, &quarantine, settings);
    let denied = host.run_command(RUN, &mut abc());
    let status = Status::Denied.code();
    assert!(matches!(denied, Err(PluginError::Failed { status: got, .. }) if got == status));
    assert!(host.start_job(&abc()).is_none());
}

#[test]
fn a_plugin_that_stops_has_no_jobs() {
    let mut host = host(&plugin(2, UNTIL_CANCELLED));
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    let worker = begin(call);
    host.stop();
    assert!(worker.join().is_ok());
    host.finish_jobs(&mut buffer);
    assert!(host.start_job(&buffer).is_none());
    assert_eq!(heard(&host), (vec![], vec![]));
}

#[test]
fn the_jobs_of_a_plugin_that_wait_are_limited() {
    let mut code = plugin(1, "");
    let input = r#"{"name":"example.upper.work","params":{}}"#;
    let request = code.request(SPAWN, input);
    // As many as fit, then the status.
    code.command = format!("(loop $again {request} (br $again))");
    let mut host = host(&code);
    let refused = host.run_command(RUN, &mut abc());
    let status = Status::LimitExceeded.code();
    assert!(matches!(refused, Err(PluginError::Failed { status: got, .. }) if got == status));
    // The call failed, so none of them is there.
    assert!(host.start_job(&abc()).is_none());
}

#[test]
fn a_job_without_a_result_is_lost() {
    let mut host = host(&plugin(1, ""));
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    next(&mut host, &buffer).lose();
    host.finish_jobs(&mut buffer);
    let lost = Problem::JobLost("example.upper.work".to_owned());
    assert_eq!(heard(&host), (vec![cancelled()], vec![&lost]));
    // The plugin stays usable.
    run(&mut host, &mut buffer);
}

fn without(missing: &str) -> Settings {
    Settings {
        grants: grants_but(missing),
        ..Settings::default()
    }
}

#[test]
fn a_changed_grant_cancels_the_job_that_runs() {
    let mut host = host(&plugin(2, UNTIL_CANCELLED));
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    let worker = begin(call);
    // The same grants change nothing.
    let same = without("");
    host.configure(|_| Some(&same), &mut buffer);
    assert_eq!(heard(&host), (vec![], vec![]));
    let revoked = without("document.edit");
    host.configure(|_| Some(&revoked), &mut buffer);
    assert!(worker.join().is_ok());
    assert_eq!(heard(&host), (vec![cancelled()], vec![]));
    // The other one runs with the new grants.
    assert!(host.start_job(&buffer).is_some());
}

#[test]
fn a_job_that_no_thread_has_begun_gets_the_new_grants() {
    let mut host = host(&plugin(1, EDIT));
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    let revoked = without("document.edit");
    host.configure(|_| Some(&revoked), &mut buffer);
    on_a_thread(call);
    host.finish_jobs(&mut buffer);
    assert_eq!(heard(&host), (vec![], vec![]));
    on_a_thread(next(&mut host, &buffer));
    host.finish_jobs(&mut buffer);
    assert_eq!(buffer.text(), "abc");
    assert_eq!(heard(&host).0, [(Status::Denied.code(), "{}".to_owned())]);
}

#[test]
fn without_its_capability_no_job_waits() {
    let mut host = host(&plugin(3, UNTIL_CANCELLED));
    let mut buffer = abc();
    run(&mut host, &mut buffer);
    let call = next(&mut host, &buffer);
    let worker = begin(call);
    let revoked = without("jobs.spawn");
    host.configure(|_| Some(&revoked), &mut buffer);
    assert!(worker.join().is_ok());
    assert_eq!(heard(&host), (vec![cancelled(); 3], vec![]));
    assert!(host.start_job(&buffer).is_none());
}

#[test]
fn a_service_handle_ends_with_the_instance_that_a_job_loses() {
    let mut code = plugin(0, FOREVER);
    let input = r#"{"name":"example.other.work","params":{}}"#;
    code.command = code.request(SPAWN, input);
    code.activate = code.provide("example.other.echo", "1.0.0");
    let mut caller = Code::default();
    caller.command = caller.use_service("example.other.echo");
    let files = [caller.build(UPPER), code.build("example.other")];
    let limits = |_: &str| Limits {
        background_fuel: 1_000_000_000,
        ..Limits::default()
    };
    let mut host = host_with(&files, &Quarantine::default(), limits);
    let mut buffer = abc();
    host.start(&mut buffer);
    assert_eq!(host.diagnostics(), []);
    assert_eq!(host.run_command("example.other.run", &mut buffer), Ok(()));
    let call = next(&mut host, &buffer);
    drop(begin(call));
    let refused = host.run_command(RUN, &mut buffer);
    let status = Status::StaleHandle.code();
    assert!(
        matches!(refused, Err(PluginError::Failed { status: got, .. }) if got == status),
        "{refused:?}"
    );
}

fn two_plugins() -> PluginHost {
    super::host(&[
        super::sample(),
        super::named(&super::sample(), "example.other"),
    ])
}

/// The plugins and names of the event calls that wait.
fn due(host: &mut PluginHost) -> Vec<(usize, String)> {
    let mut due = Vec::new();
    while let Some((plugin, name, _)) = host.jobs.next_due() {
        due.push((plugin, name));
    }
    due
}

fn waiting_job(handle: u64) -> StagedJob {
    StagedJob {
        handle,
        name: "n".to_owned(),
        params: "{}".to_owned(),
        is_stopped: false,
    }
}

#[test]
fn a_new_event_of_pleat_replaces_only_the_same_one_of_the_same_plugin() {
    let mut host = two_plugins();
    assert_eq!(host.jobs.due(), 0);
    for (plugin, event) in [(0, "a"), (1, "a"), (0, "b"), (0, "a")] {
        host.jobs.notify(plugin, event, "{}");
    }
    assert_eq!(host.jobs.due(), 3);
    let expected = [(1, "a"), (0, "b"), (0, "a")];
    let expected = expected.map(|(plugin, name)| (plugin, name.to_owned()));
    assert_eq!(due(&mut host), expected);
}

#[test]
fn a_plugin_that_stops_takes_only_its_own_events() {
    let mut host = two_plugins();
    host.jobs.notify(0, "a", "{}");
    host.jobs.notify(1, "a", "{}");
    host.jobs
        .spawn(vec![(0, waiting_job(1)), (1, waiting_job(2))]);
    host.cancel_jobs(0);
    assert_eq!(due(&mut host), [(1, "a".to_owned())]);
    let left = [0, 1].map(|plugin| host.jobs.queued_of(plugin).len());
    assert_eq!(left, [0, 1]);
}

#[test]
fn a_plugin_cancels_only_the_job_that_it_names() {
    let mut host = two_plugins();
    let jobs = [(0, 1), (0, 2), (1, 3)];
    let jobs = jobs.map(|(plugin, handle)| (plugin, waiting_job(handle)));
    host.jobs.spawn(jobs.into());
    host.cancel_queued(0, &[2, 3]);
    let waiting = |plugin| {
        let jobs = host.jobs.queued_of(plugin).into_iter();
        jobs.map(|(handle, _)| handle).collect::<Vec<_>>()
    };
    assert_eq!((waiting(0), waiting(1)), (vec![1], vec![3]));
}

#[test]
fn the_state_of_a_panel_is_that_of_the_jobs_of_its_plugin() {
    // One job, so none waits while it runs.
    let mut code = plugin(1, UNTIL_CANCELLED);
    let input = r#"{"point":"panel","id":"example.upper.panel","title":"P","styles":[]}"#;
    code.activate = code.request(REGISTER, input);
    let mut other = with_panel("");
    other.data = other.data.replace(UPPER, "example.other");
    let files = [code.build(UPPER), other.build("example.other")];
    let limits = |_: &str| Limits {
        background_fuel: 10_000_000_000,
        ..Limits::default()
    };
    let mut host = host_with(&files, &Quarantine::default(), limits);
    let mut buffer = abc();
    host.start(&mut buffer);
    run(&mut host, &mut buffer);
    let worker = begin(next(&mut host, &buffer));
    let state = |id| host.job_state(id);
    assert_eq!(state("example.upper.panel"), JobState::Working);
    assert_ne!(state("example.other.panel"), JobState::Working);
    host.cancel_jobs(0);
    assert!(worker.join().is_ok());
}

/// An event of Pleat that comes while the events of an action are delivered
/// is one of them.
#[test]
fn an_event_of_a_job_that_an_event_cancels_arrives_in_the_same_action() {
    let mut code = plugin(1, "");
    let keep = keep_it();
    code.command += &keep;
    code.activate = code.subscribe("example.other.said");
    code.event = format!(
        "(if (i64.eqz (i64.load (i32.const 7000)))
           (then (i64.store (i32.const 7000) (i64.const 1)) {} (return (i32.const 0))))",
        cancel_kept()
    ) + ECHO;
    let mut other = Code::default();
    other.command = other.publish("example.other.said", "{}");
    let files = [code.build(UPPER), other.build("example.other")];
    let mut host = host_with(&files, &Quarantine::default(), |_| Limits::default());
    let mut buffer = abc();
    host.start(&mut buffer);
    run(&mut host, &mut buffer);
    assert_eq!(host.run_command("example.other.run", &mut buffer), Ok(()));
    assert_eq!(heard(&host), (vec![cancelled()], vec![]));
}
