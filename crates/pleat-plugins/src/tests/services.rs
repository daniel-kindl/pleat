//! R-018: plugins that do not know each other call each other's services.

use pleat_kernel::Buffer;

use super::events::{Code, TEXTS, grants, grants_but, host_with, problems, started};
use super::{RUN, abc, named_files, trusted};
use crate::{
    DependencyProblem, Limit, Limits, Mode, PluginError, PluginHost, Policy, Problem, Quarantine,
    Settings, Status, Trigger, Unavailable,
};

/// The caller, unless a test says otherwise.
pub const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const B: &str = "example.bbbbb";
pub const ECHO: &str = "example.aaaaa.echo";
const PROVIDE: u32 = 0x0201;
const FIND: u32 = 0x0203;
const CALL: u32 = 0x0204;

/// Answers with its input.
pub const REFLECT: &str = "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
      (i32.const 4000) (i32.const 1000)))
    (drop (call $output_write (local.get $call) (i32.const 8000) (local.get $length)))";
/// Returns the result of the last request as the error message.
pub const SAY: &str = "(drop (call $result_read (local.get $call) (i32.const 0) (i32.const 8000)
      (i32.const 4000) (i32.const 1000)))
    (drop (call $error_set (local.get $call) (i32.const 8000) (i32.load (i32.const 1000))))
    (return (i32.const 1))";
/// Answers `{}`, of which the last two bytes of any text are.
pub const OK: &str = "(i32.store16 (i32.const 7100) (i32.const 0x7d7b))
    (drop (call $output_write (local.get $call) (i32.const 7100) (i32.const 2)))";
/// Keeps the handle of the document in the edit at 128.
pub const KNOW: &str = "(drop (call $input_read (local.get $call) (i32.const 16)
      (i32.const 144) (i32.const 8) (i32.const 1000)))";

/// Puts `with` for the first byte of the document, in its `revision`.
pub fn edit(revision: u64, with: char) -> String {
    format!(
        "(i64.store (i32.const 152) (i64.const {revision}))
         (i32.store8 (i32.const 192) (i32.const {}))
         (global.set $status (call $request (local.get $call) (i32.const 0x0102)
           (i32.const 128) (i32.const 65) (i32.const 1000)))
         (if (global.get $status) (then (return (global.get $status))))",
        u32::from(with)
    )
}

/// The same requests, whatever their status.
pub fn ignore(code: &str) -> String {
    let end = "(if (global.get $status) (then (return (global.get $status))))";
    assert!(code.contains(end));
    code.replace(end, "")
}

impl Code {
    /// Registers a service.
    pub fn provide(&mut self, service: &str, version: &str) -> String {
        let input = format!(r#"{{"point":"service","id":"{service}","version":"{version}"}}"#);
        self.request(PROVIDE, &input)
    }

    /// Finds a service and keeps its handle at 7000.
    pub fn find(&mut self, service: &str, version: &str) -> String {
        let input = format!(r#"{{"service":"{service}","version":"{version}"}}"#);
        self.request(FIND, &input)
            + "(drop (call $result_read (local.get $call) (i32.const 0) (i32.const 8000)
                 (i32.const 4000) (i32.const 1000)))
               (i64.store (i32.const 7000) (i64.load (i32.const 8011)))
               (i64.store (i32.const 7008) (i64.load (i32.const 8019)))"
    }

    /// Calls the service whose handle is at 7000.
    pub fn call(&mut self, method: &str, params: &str) -> String {
        let at = TEXTS + self.used + r#"{"handle":""#.len();
        let input =
            format!(r#"{{"handle":"0000000000000000","method":"{method}","params":{params}}}"#);
        format!(
            "(i64.store (i32.const {at}) (i64.load (i32.const 7000)))
             (i64.store (i32.const {}) (i64.load (i32.const 7008)))
             {}",
            at + 8,
            self.request(CALL, &input)
        )
    }

    /// Finds and calls `service`.
    pub fn use_service(&mut self, service: &str) -> String {
        self.find(service, "*") + &self.call("run", "{}")
    }
}

/// A plugin that registers `<id>.echo` 1.2.0 when it starts and answers with
/// `service`.
pub fn provider(id: &str, service: &str) -> Vec<u8> {
    let mut code = providing(id);
    code.service = service.to_owned();
    code.build(id)
}

/// A provider that answers with what `service` answers.
pub fn relay(id: &str, service: &str) -> Vec<u8> {
    let mut code = providing(id);
    code.service = code.use_service(service)
        + "(drop (call $result_read (local.get $call) (i32.const 0) (i32.const 8000)
             (i32.const 4000) (i32.const 1000)))
           (drop (call $output_write (local.get $call) (i32.const 8000)
             (i32.load (i32.const 1000))))";
    code.build(id)
}

pub fn providing(id: &str) -> Code {
    let mut code = Code::default();
    code.activate = code.provide(&format!("{id}.echo"), "1.2.0");
    code
}

/// The same with its service in the manifest, so it is found while the plugin
/// has yet to start anew.
pub fn listed(id: &str) -> Code {
    let mut code = providing(id);
    code.contributes = format!(r#", "services": [{{"id": "{id}.echo", "version": "1.2.0"}}]"#);
    code
}

/// A listed one that never answers.
fn trapping(id: &str) -> Vec<u8> {
    let mut code = listed(id);
    code.service = "unreachable".to_owned();
    code.build(id)
}

/// `example.upper`, whose command finds and calls `example.aaaaa.echo` and
/// then runs `then`.
fn caller(then: &str) -> Vec<u8> {
    let mut code = Code::default();
    code.command = code.use_service(ECHO) + then;
    code.build(UPPER)
}

pub fn failed(status: Status, message: &str) -> PluginError {
    PluginError::Failed {
        status: status.code(),
        message: message.to_owned(),
    }
}

/// What the command of `example.upper` said with [`SAY`].
fn said(result: Result<(), PluginError>) -> String {
    match result {
        Err(PluginError::Failed { status: 1, message }) => message,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_service_call_carries_the_params_and_the_output_as_written() {
    let params = r#"{ "n": [1.50, -0, 12345678901234567890], "s": "\u00e9\"" }"#;
    let mut code = Code::default();
    code.command = code.find(ECHO, "^1.1") + &code.call("to-upper", params) + SAY;
    let mut host = started(&[code.build(UPPER), provider(A, REFLECT)]);
    assert_eq!(
        said(host.run_command(RUN, &mut abc())),
        format!(
            r#"{{"service":"{ECHO}","method":"to-upper","params":{params},"caller":"{UPPER}"}}"#
        )
    );
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn service_find_tells_the_provider_and_its_version() {
    let mut code = Code::default();
    // The same handle each time, so a plugin cannot collect them.
    code.command = code.find(ECHO, "*") + &code.find(ECHO, "=1.2.0") + SAY;
    let mut host = started(&[code.build(UPPER), provider(A, REFLECT)]);
    let first = said(host.run_command(RUN, &mut abc()));
    let end = format!(r#"","provider":"{A}","version":"1.2.0"}}"#);
    assert!(first.starts_with(r#"{"handle":""#) && first.ends_with(&end));
    assert_eq!(first.len(), 11 + 16 + end.len(), "{first}");
    assert_eq!(said(host.run_command(RUN, &mut abc())), first);
}

#[test]
fn a_service_that_is_not_there_is_a_typed_error() {
    for (service, version, status) in [
        ("example.aaaaa.other", "*", Status::NotFound),
        (ECHO, "^2", Status::Incompatible),
        (ECHO, "^1.3", Status::Incompatible),
        (ECHO, "one", Status::BadJson),
    ] {
        let mut code = Code::default();
        code.command = code.find(service, version);
        code.service = OK.to_owned();
        code.activate = code.provide("example.upper.back", "1.0.0");
        // The provider calls the caller, to show that both stay usable.
        let mut other = providing(A);
        other.service = OK.to_owned();
        other.command = other.use_service("example.upper.back");
        let mut host = started(&[code.build(UPPER), other.build(A)]);
        let result = host.run_command(RUN, &mut abc());
        assert_eq!(result, Err(failed(status, "")), "{service} {version}");
        assert_eq!(host.run_command("example.aaaaa.run", &mut abc()), Ok(()));
        assert_eq!(host.diagnostics(), []);
    }
}

#[test]
fn a_service_needs_grants_on_both_sides() {
    let files = [caller(""), provider(A, OK)];
    let run = |id: &'static str, missing: &'static str| {
        let settings = trusted(&files, |_| Mode::Eager);
        let mut host = PluginHost::new(
            named_files(&files),
            &Policy::Digest,
            &Quarantine::default(),
            |plugin| Settings {
                grants: grants_but(if plugin == id { missing } else { "" }),
                ..settings(plugin)
            },
        );
        host.start(&mut abc());
        host.run_command(RUN, &mut abc())
    };
    assert_eq!(run("", ""), Ok(()));
    let denied = Err(failed(Status::Denied, ""));
    assert_eq!(run(UPPER, "services.call"), denied);
    // The provider does not start, and its manifest promises no service.
    let missing = Err(failed(Status::NotFound, ""));
    assert_eq!(run(A, "services.provide"), missing);
}

#[test]
fn a_stale_handle_is_refused_and_both_plugins_stay_usable() {
    let stale = Err(failed(Status::StaleHandle, ""));
    // Finds only the first time, and calls each time.
    let mut code = Code::default();
    let find = code.find(ECHO, "*");
    code.command = format!("(if (i64.eqz (i64.load (i32.const 7000))) (then {find}))");
    let call = code.call("run", "{}");
    code.command += &call;
    let mut host = started(&[code.build(UPPER), provider(A, OK)]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    host.disable(A, &mut abc());
    assert_eq!(host.run_command(RUN, &mut abc()), stale);
    assert_eq!(host.run_command(RUN, &mut abc()), stale);
    assert_eq!(host.diagnostics(), []);

    // One that was never valid, and one of another plugin: 1 to 20 are all
    // that this host has given out.
    let mut other = Code::default();
    other.command = other.use_service(ECHO);
    for handle in 0..20 {
        let mut code = Code::default();
        code.command = code.request(
            CALL,
            &format!(r#"{{"handle":"{handle:016x}","method":"run","params":{{}}}}"#),
        );
        let files = [code.build(UPPER), other.build(B), provider(A, OK)];
        let mut host = started(&files);
        assert_eq!(host.run_command("example.bbbbb.run", &mut abc()), Ok(()));
        assert_eq!(host.run_command(RUN, &mut abc()), stale, "{handle}");
        assert_eq!(host.run_command("example.bbbbb.run", &mut abc()), Ok(()));
    }
}

#[test]
fn bad_calls_are_refused() {
    let status = |input: &str| {
        let mut code = Code::default();
        code.command = code.request(CALL, input);
        match started(&[code.build(UPPER)]).run_command(RUN, &mut abc()) {
            Err(PluginError::Failed { status, .. }) => status,
            other => panic!("{other:?}"),
        }
    };
    let json = Status::BadJson.code();
    for input in [
        "{}",
        r#"{"handle":1,"method":"a","params":{}}"#,
        r#"{"handle":"1","method":"a","params":{}}"#,
        r#"{"handle":"000000000000000A","method":"a","params":{}}"#,
        r#"{"handle":"+000000000000001","method":"a","params":{}}"#,
        r#"{"handle":"0000000000000001","method":"A b","params":{}}"#,
        r#"{"handle":"0000000000000001","method":"a","params":[]}"#,
        r#"{"handle":"0000000000000001","method":"a"}"#,
        r#"{"handle":"0000000000000001","method":"a","params":{},"x":1}"#,
    ] {
        assert_eq!(status(input), json, "{input}");
    }
    let nested = |levels: usize| {
        let params = r#"{"a":"#.repeat(levels - 1) + "{}" + &"}".repeat(levels - 1);
        status(&format!(
            r#"{{"handle":"0000000000000001","method":"a","params":{params}}}"#
        ))
    };
    assert_eq!(nested(62), Status::StaleHandle.code());
    assert_eq!(nested(63), Status::LimitExceeded.code());
}

#[test]
fn a_plugin_that_runs_is_not_called_again() {
    let reentrant = Status::Reentrant;
    // Its own service.
    let mut own = providing(A);
    own.command = own.use_service(ECHO);
    let mut host = started(&[own.build(A)]);
    let result = host.run_command("example.aaaaa.run", &mut abc());
    assert_eq!(result, Err(failed(reentrant, "")));

    // A calls B, which calls A. B gives the status back as its own.
    let mut first = providing(A);
    first.service = OK.to_owned();
    first.command = first.use_service("example.bbbbb.echo");
    let mut second = providing(B);
    second.service = second.use_service(ECHO);
    let mut host = started(&[first.build(A), second.build(B)]);
    let result = host.run_command("example.aaaaa.run", &mut abc());
    assert_eq!(result, Err(failed(Status::PluginFailed, "")));
    let inner = Problem::Service("example.bbbbb.echo".to_owned(), failed(reentrant, ""));
    assert_eq!(problems(&host), [(B, &inner)]);
}

#[test]
fn eight_calls_may_nest() {
    let id = |index: usize| format!("example.nnnn{index}");
    for (length, result) in [(8, Ok(())), (9, Err(Status::PluginFailed))] {
        // 0 calls 1, and so on; the last one only answers.
        let files: Vec<_> = (0..=length)
            .map(|index| {
                let mut code = providing(&id(index));
                let mut run = OK.to_owned();
                if index < length {
                    run = code.use_service(&format!("{}.echo", id(index + 1))) + OK;
                }
                code.service.clone_from(&run);
                if index == 0 {
                    code.command = code.use_service(&format!("{}.echo", id(1)));
                }
                code.build(&id(index))
            })
            .collect();
        let mut host = started(&files);
        let got = host.run_command("example.nnnn0.run", &mut abc());
        assert_eq!(got, result.map_err(|status| failed(status, "")));
        if length == 9 {
            // The innermost caller got the limit, and each one failed.
            let first = &host.diagnostics()[0].problem;
            let limit = failed(Status::LimitExceeded, "");
            let service = "example.nnnn8.echo".to_owned();
            assert_eq!(first, &Problem::Service(service, limit));
            assert_eq!(host.diagnostics().len(), 8);
        }
    }
}

/// The caller puts `x` and the provider `y`, on the caller's staged text.
#[test]
fn the_effects_of_a_provider_join_those_of_its_caller() {
    for (end, text, undo) in [("", "ybc", true), ("(return (i32.const 1))", "abc", false)] {
        let mut second = providing(A);
        second.command = KNOW.to_owned();
        second.service = edit(2, 'y') + &second.publish("example.aaaaa.said", "{}") + OK;
        let mut first = Code::default();
        first.activate = first.subscribe("example.aaaaa.said");
        first.command = KNOW.to_owned() + &edit(1, 'x') + &first.use_service(ECHO) + end;
        first.event = "unreachable".to_owned();
        let mut host = started(&[first.build(UPPER), second.build(A)]);
        let mut buffer = abc();
        assert_eq!(host.run_command("example.aaaaa.run", &mut buffer), Ok(()));
        assert_eq!(host.run_command(RUN, &mut buffer).is_ok(), end.is_empty());
        assert_eq!(buffer.text(), text);
        // The event of the provider, which is not its caller's own.
        assert_eq!(host.diagnostics().len(), usize::from(undo));
        assert_eq!(buffer.undo(), undo);
        assert_eq!(buffer.text(), "abc");
        assert!(!buffer.can_undo());
    }
}

/// A provider that the caller calls before it edits: the caller's next edit
/// is on the provider's text.
#[test]
fn a_caller_sees_the_edit_of_its_provider() {
    let mut second = providing(A);
    second.command = KNOW.to_owned();
    second.service = edit(1, 'y') + OK;
    let mut first = Code::default();
    first.command = KNOW.to_owned() + &first.use_service(ECHO) + &edit(2, 'x');
    let mut host = started(&[first.build(UPPER), second.build(A)]);
    let mut buffer = abc();
    assert_eq!(host.run_command("example.aaaaa.run", &mut buffer), Ok(()));
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("xbc", 1));
}

/// `example.upper`, whose command says why the service did not answer.
fn telling() -> Vec<u8> {
    let mut asks = Code::default();
    asks.command = asks.use_service(ECHO);
    let tell = "(then (drop (call $error_get (local.get $call) (i32.const 8000)
          (i32.const 4000) (i32.const 1000)))
        (drop (call $error_set (local.get $call) (i32.const 8000)
          (i32.load (i32.const 1000)))) (return (i32.const 1)))";
    asks.command = asks
        .command
        .replace("(then (return (global.get $status)))", tell);
    asks.build(UPPER)
}

#[test]
fn a_provider_that_fails_leaves_the_effects_of_its_caller() {
    let say = "(drop (call $error_set (local.get $call) (i32.const 2) (i32.const 5)))";
    let failure = failed(Status::Internal, "point");
    for (end, message, error) in [
        (
            format!("{say} (return (i32.const -19))"),
            Some("point"),
            Some(failure),
        ),
        (
            "(return (i32.const -19))".to_owned(),
            Some("the plugin returned error -19"),
            Some(failed(Status::Internal, "")),
        ),
        ("unreachable".to_owned(), None, None),
        // No output, and one that is no object.
        (String::new(), None, None),
        (format!("{OK} {OK}"), None, None),
    ] {
        let mut second = providing(A);
        second.command = KNOW.to_owned();
        // It inserts, so the caller's next edit does not hide its text.
        second.service = "(i64.store (i32.const 176) (i64.const 0))".to_owned()
            + &edit(2, 'z')
            + &second.publish("example.aaaaa.said", "{}")
            + &second.subscribe("example.upper.said")
            + &second.request(
                PROVIDE,
                r#"{"point":"transform","id":"example.aaaaa.mark","title":"Mark"}"#,
            )
            + &second.request(
                PROVIDE,
                r#"{"point":"highlighter","id":"example.aaaaa.syntax","languages":[],"styles":[]}"#,
            )
            + &second.request(
                PROVIDE,
                r#"{"point":"panel","id":"example.aaaaa.panel","title":"T","styles":[]}"#,
            )
            + &end;
        second.event = "unreachable".to_owned();
        // It calls without a check, keeps the status and shows the message.
        let mut first = Code::default();
        first.activate = first.subscribe("example.aaaaa.said");
        first.event = "unreachable".to_owned();
        let call = first.use_service(ECHO);
        let end_of_call = "(if (global.get $status) (then (return (global.get $status))))\n";
        let call = call.strip_suffix(end_of_call);
        let call = call.unwrap_or_else(|| panic!("the call has another end"));
        first.command = format!(
            "{KNOW} {} {call}
             (if (i32.ne (global.get $status) (i32.const {})) (then unreachable))",
            edit(1, 'x'),
            Status::PluginFailed.code()
        );
        // Its next edit is on its own text, not on the provider's, which begins
        // with "z" already: there it would stage nothing.
        first.command += &edit(2, 'z');
        let publish = first.publish("example.upper.said", "{}");
        first.command += &publish;
        let mut host = started(&[first.build(UPPER), second.build(A)]);
        let mut buffer = abc();
        assert_eq!(host.run_command("example.aaaaa.run", &mut buffer), Ok(()));
        assert_eq!(host.run_command(RUN, &mut buffer), Ok(()), "{end}");
        assert_eq!(buffer.text(), "zbc", "{end}");
        assert_eq!(host.transforms().len(), 0);
        assert_eq!(host.highlighters().len(), 0);
        assert_eq!(host.surfaces().len(), 0);
        // One diagnostic: no event reached anybody.
        let problems = problems(&host);
        let [(A, Problem::Service(service, got))] = problems[..] else {
            panic!("{end}: {problems:?}");
        };
        assert_eq!(service, ECHO);
        assert!(error.is_none_or(|error| *got == error), "{got:?}");

        let mut host = started(&[telling(), {
            let mut code = providing(A);
            code.service.clone_from(&end);
            code.build(A)
        }]);
        let got = said(host.run_command(RUN, &mut abc()));
        assert_ne!(got, "");
        assert!(message.is_none_or(|message| got == message), "{got}");
    }
}

#[test]
fn only_the_provider_that_traps_goes_into_quarantine() {
    let quarantine = Quarantine::default();
    let files = [caller(""), provider(A, "unreachable")];
    let mut host = host_with(&files, &quarantine, |_| Limits::default());
    host.start(&mut abc());
    for _ in 0..3 {
        let result = host.run_command(RUN, &mut abc());
        assert_eq!(result, Err(failed(Status::PluginFailed, "")));
    }
    assert!(quarantine.contains(A) && !quarantine.contains(UPPER));
    // It is gone, and its caller is not.
    let missing = Err(failed(Status::NotFound, ""));
    assert_eq!(host.run_command(RUN, &mut abc()), missing);
    assert_eq!(problems(&host).last(), Some(&(A, &Problem::Quarantined)));
}

/// The caller requires the provider, so it stops with it, but not while it
/// runs: its own effects are committed.
#[test]
fn a_caller_that_requires_a_provider_in_quarantine_stops_after_its_call() {
    let quarantine = Quarantine::default();
    let mut code = Code {
        manifest: format!(
            r#", "dependencies": [{{"id": "{A}", "version": "^0.1", "optional": false}}]"#
        ),
        deactivate: "(return (i32.const -19))".to_owned(),
        ..Code::default()
    };
    let call = code.use_service(ECHO);
    let find = code.find(ECHO, "*");
    // In the same command, the service is gone from the third trap on.
    code.command = format!(
        "{KNOW} {} {} {} {}
         (if (i32.ne (global.get $status) (i32.const {})) (then unreachable))
         {}
         (if (i32.ne (global.get $status) (i32.const {})) (then unreachable))
         (global.set $status (i32.const 0))",
        edit(1, 'x'),
        ignore(&call),
        ignore(&call),
        ignore(&call),
        Status::PluginFailed.code(),
        ignore(&find),
        Status::NotFound.code()
    );
    // Another provider starts, which stops nothing yet.
    let other = code.use_service("example.bbbbb.echo");
    code.command += &other;
    let files = [code.build(UPPER), trapping(A), waiting(B, "", "1.2.0")];
    let mut host = host_with(&files, &quarantine, |_| Limits::default());
    host.plugins[2].mode = Mode::Lazy;
    host.start(&mut abc());
    let mut buffer = abc();
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "xbc");
    let required = Problem::Dependency(DependencyProblem::Required {
        id: A.to_owned(),
        reason: Unavailable::Quarantined,
    });
    let problems = problems(&host);
    assert_eq!(problems.len(), 6, "{problems:?}");
    assert_eq!(
        problems[3..],
        [
            (A, &Problem::Quarantined),
            (UPPER, &required),
            (UPPER, &Problem::Stop(failed(Status::Internal, "")))
        ]
    );
}

/// With a message limit of 5,000 bytes there is room for 904 in `params`.
#[test]
fn params_and_results_must_fit() {
    let run = |length: usize, limited: &'static str, service: &str| {
        let params = format!(r#"{{"a":"{}"}}"#, "x".repeat(length - 8));
        let mut code = Code::default();
        code.command = code.find(ECHO, "*") + &code.call("run", &params);
        let files = [code.build(UPPER), provider(A, service)];
        let mut host = host_with(&files, &Quarantine::default(), |id| Limits {
            message: if id == limited { 5_000 } else { 1_000_000 },
            ..Limits::default()
        });
        host.start(&mut abc());
        let result = host.run_command(RUN, &mut abc());
        // The provider did not fail.
        assert_eq!(host.diagnostics(), []);
        result
    };
    let limit = Err(failed(Status::LimitExceeded, ""));
    for limited in [A, UPPER] {
        assert_eq!(run(904, limited, OK), Ok(()));
        assert_eq!(run(905, limited, OK), limit);
    }
    // An object of `size` bytes: `{`, spaces and `}`.
    let answer = |size: usize| {
        format!(
            "(memory.fill (i32.const 40000) (i32.const 32) (i32.const {size}))
             (i32.store8 (i32.const 40000) (i32.const 123))
             (i32.store8 (i32.const {}) (i32.const 125))
             (drop (call $output_write (local.get $call) (i32.const 40000) (i32.const {size})))",
            40_000 + size - 1
        )
    };
    assert_eq!(run(100, UPPER, &answer(5_000)), Ok(()));
    assert_eq!(run(100, UPPER, &answer(5_001)), limit);
}

#[test]
fn the_output_is_written_in_parts_and_has_a_limit() {
    // `{` and `}` apart.
    let parts = "(i32.store16 (i32.const 7100) (i32.const 0x7d7b))
        (drop (call $output_write (local.get $call) (i32.const 7100) (i32.const 1)))
        (drop (call $output_write (local.get $call) (i32.const 7101) (i32.const 1)))";
    let mut host = started(&[caller(SAY), provider(A, parts)]);
    assert_eq!(said(host.run_command(RUN, &mut abc())), "{}");

    let write = "(drop (call $output_write (local.get $call) (i32.const 30000)
        (i32.const 30000)))";
    let much = format!("(loop $l {write} (br $l))");
    let files = [caller(""), provider(A, &much)];
    let mut host = started(&files);
    let result = host.run_command(RUN, &mut abc());
    assert_eq!(result, Err(failed(Status::PluginFailed, "")));
    let limit = PluginError::Limit(Limit::Message(1_000_000));
    let problem = Problem::Service(ECHO.to_owned(), limit);
    assert_eq!(problems(&host), [(A, &problem)]);
}

/// A plugin that waits for its service, which its manifest lists as 1.2.0.
fn waiting(id: &str, activate: &str, version: &str) -> Vec<u8> {
    let service = format!("{id}.echo");
    let mut code = Code {
        contributes: format!(r#", "services": [{{"id": "{service}", "version": "1.2.0"}}]"#),
        triggers: format!(r#", "on_service:{service}""#),
        service: OK.to_owned(),
        ..Code::default()
    };
    code.activate = code.provide(&service, version) + activate;
    code.build(id)
}

fn lazy(files: &[Vec<u8>]) -> PluginHost {
    let settings = trusted(files, |_| Mode::Lazy);
    PluginHost::new(
        named_files(files),
        &Policy::Digest,
        &Quarantine::default(),
        |id| Settings {
            grants: grants(),
            ..settings(id)
        },
    )
}

#[test]
fn a_provider_that_waits_for_its_service_starts_at_the_first_call() {
    let mut finds = Code::default();
    finds.command = finds.find(ECHO, "^1");
    let mut host = lazy(&[finds.build(UPPER), waiting(A, "", "1.2.0")]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert_eq!(host.stores_created(), 1);

    let mut host = lazy(&[caller("(return (i32.const 1))"), waiting(A, "", "1.2.0")]);
    // It stays started, although its caller fails.
    assert!(host.run_command(RUN, &mut abc()).is_err());
    assert_eq!(host.stores_created(), 2);
    assert!(host.run_command(RUN, &mut abc()).is_err());
    assert_eq!(host.stores_created(), 2);
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn a_provider_that_does_not_start_fails_the_call() {
    let error = Err(failed(Status::PluginFailed, ""));
    let mut host = lazy(&[caller(""), waiting(A, "(return (i32.const -19))", "1.2.0")]);
    assert_eq!(host.run_command(RUN, &mut abc()), error);
    let start = Problem::Start(failed(Status::Internal, ""));
    assert_eq!(problems(&host), [(A, &start)]);
    let mut host = lazy(&[telling(), waiting(A, "(return (i32.const -19))", "1.2.0")]);
    let got = said(host.run_command(RUN, &mut abc()));
    assert_eq!(got, "the plugin returned error -19");
    // It starts, but with another version than its manifest says.
    let mut host = lazy(&[caller(""), waiting(A, "", "3.0.0")]);
    assert_eq!(host.run_command(RUN, &mut abc()), error);
    assert_eq!(host.diagnostics(), []);
}

/// A plugin that waits for `<id>.echo` and requires `other`.
fn waiting_with(id: &str, other: &str) -> Vec<u8> {
    let service = format!("{id}.echo");
    let mut code = Code {
        contributes: format!(r#", "services": [{{"id": "{service}", "version": "1.2.0"}}]"#),
        triggers: format!(r#", "on_service:{service}""#),
        manifest: format!(
            r#", "dependencies": [{{"id": "{other}", "version": "^0.1", "optional": false}}]"#
        ),
        service: OK.to_owned(),
        ..Code::default()
    };
    code.activate = code.provide(&service, "1.2.0");
    code.build(id)
}

#[test]
fn the_handle_of_a_provider_that_never_started_becomes_stale() {
    // Finds in its first run and calls in the next ones.
    let mut code = Code::default();
    let find = code.find(ECHO, "*");
    let call = code.call("run", "{}");
    code.command = format!(
        "(if (i64.eqz (i64.load (i32.const 7000))) (then {find} (return (i32.const 0)))) {call}"
    );
    let mut host = lazy(&[code.build(UPPER), waiting(A, "", "1.2.0")]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    host.disable(A, &mut abc());
    let stale = Err(failed(Status::StaleHandle, ""));
    assert_eq!(host.run_command(RUN, &mut abc()), stale);
    assert_eq!(host.stores_created(), 1);
}

/// One configuration disables both: the one that stops first starts no other
/// one, and none stops because of the other (R-015, R-027).
#[test]
fn plugins_that_are_disabled_together_do_not_start_each_other() {
    let mut code = Code::default();
    code.deactivate = ignore(&code.use_service(ECHO));
    let disabled = Settings {
        mode: Mode::Disabled,
        grants: grants(),
        ..Settings::default()
    };
    let stops = code.build(B);
    // Plugins without a dependency stop in the reverse order of their files.
    for files in [
        [stops.clone(), waiting(A, "", "1.2.0")],
        [waiting(A, "", "1.2.0"), stops.clone()],
        [stops, waiting_with(A, B)],
    ] {
        let mut host = lazy(&files);
        assert_eq!(host.run_command("example.bbbbb.run", &mut abc()), Ok(()));
        assert_eq!(host.stores_created(), 1);
        host.configure(|_| Some(&disabled), &mut abc());
        assert_eq!(host.stores_created(), 1);
        assert_eq!(problems(&host), []);
        assert_eq!(host.commands().len(), 0);
    }
}

/// The provider that the host stops in a call gets no new instance: it is to
/// stop too.
#[test]
fn a_provider_that_fails_as_both_are_disabled_does_not_start_anew() {
    let mut code = Code::default();
    for _ in 0..2 {
        let call = code.use_service(ECHO);
        code.deactivate += &ignore(&call);
    }
    let mut host = started(&[trapping(A), code.build(B)]);
    assert_eq!(host.stores_created(), 2);
    let disabled = Settings {
        mode: Mode::Disabled,
        grants: grants(),
        ..Settings::default()
    };
    host.configure(|_| Some(&disabled), &mut abc());
    assert_eq!(host.stores_created(), 2);
    let [(A, Problem::Service(..))] = problems(&host)[..] else {
        panic!("{:?}", problems(&host));
    };
}

#[test]
fn the_handle_of_a_provider_that_is_disabled_too_is_stale() {
    let mut code = Code::default();
    code.command = code.find(ECHO, "*");
    code.deactivate = code.call("run", "{}");
    let mut host = lazy(&[waiting(A, "", "1.2.0"), code.build(B)]);
    let mut buffer = abc();
    assert_eq!(host.run_command("example.bbbbb.run", &mut buffer), Ok(()));
    let disabled = Settings {
        mode: Mode::Disabled,
        grants: grants(),
        ..Settings::default()
    };
    host.configure(|_| Some(&disabled), &mut buffer);
    let stop = Problem::Stop(failed(Status::StaleHandle, ""));
    assert_eq!(problems(&host), [(B, &stop)]);
}

/// A plugin that stops calls another one, which calls it back.
#[test]
fn a_plugin_that_stops_is_not_called_again() {
    let mut first = providing(B);
    first.deactivate = first.use_service(ECHO);
    let mut second = providing(A);
    let find = second.find("example.bbbbb.echo", "*");
    second.activate += &find;
    second.service = second.call("run", "{}");
    let mut host = started(&[first.build(B), second.build(A)]);
    host.disable(B, &mut abc());
    let inner = Problem::Service(ECHO.to_owned(), failed(Status::Reentrant, ""));
    let stop = Problem::Stop(failed(Status::PluginFailed, ""));
    assert_eq!(problems(&host), [(A, &inner), (B, &stop)]);
}

/// The plugins that a diagnostic says did not start.
fn failed_starts(host: &PluginHost) -> Vec<&str> {
    let problems = problems(host).into_iter();
    problems
        .filter(|(_, problem)| matches!(problem, Problem::Start(_)))
        .map(|(plugin, _)| plugin)
        .collect()
}

/// The caller tries four times in one call, so nothing stops in between.
#[test]
fn a_plugin_in_quarantine_does_not_start_inside_a_call() {
    let mut code = Code::default();
    code.command = code.find("example.bbbbb.echo", "*");
    for _ in 0..4 {
        let call = code.call("run", "{}");
        code.command += &ignore(&call);
    }
    let trap = Code {
        activate: "unreachable".to_owned(),
        ..Code::default()
    };
    let mut host = lazy(&[code.build(UPPER), waiting_with(B, A), trap.build(A)]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    // The caller, and three times the one that traps.
    assert_eq!(host.stores_created(), 4);
    // The fourth time, only the one that requires it failed to start.
    assert_eq!(failed_starts(&host), [A, B, A, B, A, B, B]);

    // It runs already, traps in its service, and then something needs it.
    let mut code = Code::default();
    for _ in 0..3 {
        let call = code.use_service(ECHO);
        code.command += &ignore(&call);
    }
    // Asked again, it still does not start: what it requires is off.
    let first = code.use_service("example.ccccc.echo");
    code.command += &ignore(&first);
    let last = code.use_service("example.ccccc.echo");
    code.command += &last;
    let mut host = lazy(&[
        code.build(UPPER),
        waiting_with("example.ccccc", B),
        waiting_with(B, A),
        trapping(A),
    ]);
    // The first two run, so only the last one would start.
    host.trigger(Trigger::Service("example.bbbbb.echo"), &mut abc());
    assert_eq!(host.stores_created(), 2);
    let error = Err(failed(Status::PluginFailed, ""));
    assert_eq!(host.run_command(RUN, &mut abc()), error);
    // The caller, and anew the one that traps, but not after the third time.
    assert_eq!(host.stores_created(), 5);
    // The ones that ran did not fail to start.
    assert_eq!(failed_starts(&host), ["example.ccccc", "example.ccccc"]);
}

#[test]
fn a_provider_that_fails_as_its_caller_stops_goes_into_quarantine_at_once() {
    let mut code = Code::default();
    for _ in 0..3 {
        let call = code.use_service(ECHO);
        code.deactivate += &ignore(&call);
    }
    let mut host = started(&[code.build(UPPER), trapping(A)]);
    host.disable(UPPER, &mut abc());
    assert_eq!(problems(&host).last(), Some(&(A, &Problem::Quarantined)));
    assert_eq!(host.commands().len(), 0);
}

/// The one that stops requires the one in quarantine, and makes a third one
/// fail.
#[test]
fn a_plugin_that_fails_as_one_in_quarantine_stops_goes_there_too() {
    let mut stops = Code {
        manifest: format!(
            r#", "dependencies": [{{"id": "{B}", "version": "^0.1", "optional": false}}]"#
        ),
        ..Code::default()
    };
    let mut code = Code::default();
    for _ in 0..3 {
        let call = stops.use_service(ECHO);
        stops.deactivate += &ignore(&call);
        let call = code.use_service("example.bbbbb.echo");
        code.command += &ignore(&call);
    }
    let mut host = started(&[
        code.build(UPPER),
        trapping(B),
        stops.build("example.ccccc"),
        trapping(A),
    ]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    let problems = problems(&host).into_iter();
    let quarantined = problems.filter(|(_, problem)| **problem == Problem::Quarantined);
    let quarantined: Vec<_> = quarantined.map(|(plugin, _)| plugin).collect();
    assert_eq!(quarantined, [B, A]);
}

/// The provider requires the plugin whose `activate` calls it.
#[test]
fn a_plugin_that_starts_is_not_required_by_what_it_calls() {
    let mut first = Code::default();
    first.activate = first.use_service(ECHO);
    let mut host = lazy(&[first.build(B), waiting_with(A, B)]);
    host.trigger(Trigger::Command("example.bbbbb.run"), &mut abc());
    let start = Problem::Start(failed(Status::Reentrant, ""));
    assert_eq!(problems(&host), [(B, &start)]);
    assert_eq!(host.stores_created(), 1);
}

#[test]
fn a_plugin_calls_a_service_as_it_starts_and_stops() {
    let mut code = Code::default();
    code.activate = code.use_service(ECHO);
    code.deactivate = code.use_service(ECHO);
    let mut host = started(&[provider(A, OK), code.build(UPPER)]);
    host.disable(UPPER, &mut abc());
    assert_eq!(host.diagnostics(), []);
}

/// Each provider call has its own fuel, so together they have a limit: ten
/// budgets after one action of the user.
#[test]
fn the_providers_of_one_action_share_ten_budgets() {
    // More than half of the 100,000 units of a budget.
    let work = format!(
        "(global.set $kept (i64.const 0))
         (loop $l
           (global.set $kept (i64.add (global.get $kept) (i64.const 1)))
           (br_if $l (i64.lt_u (global.get $kept) (i64.const 10000))))
         {OK}"
    );
    let run = |count: usize| {
        let mut code = Code::default();
        code.command = code.find(ECHO, "*");
        for _ in 0..count {
            let call = code.call("run", "{}");
            code.command += &call;
        }
        let files = [code.build(UPPER), provider(A, &work)];
        let mut host = host_with(&files, &Quarantine::default(), |_| Limits {
            fuel: 100_000,
            ..Limits::default()
        });
        host.start(&mut abc());
        // The next action starts anew.
        let first = host.run_command(RUN, &mut abc());
        assert_eq!(host.run_command(RUN, &mut abc()), first);
        assert_eq!(host.diagnostics(), []);
        first
    };
    assert_eq!(run(10), Ok(()));
    assert_eq!(run(13), Err(failed(Status::LimitExceeded, "")));
}

#[test]
fn a_service_is_registered_once_and_is_the_plugins_own() {
    let register = |service: &str, version: &str, again: bool| {
        let mut code = Code::default();
        code.command = code.provide(service, version);
        let mut host = started(&[code.build(UPPER)]);
        let mut result = host.run_command(RUN, &mut abc());
        if again {
            assert_eq!(result, Ok(()));
            result = host.run_command(RUN, &mut abc());
        }
        result
    };
    let invalid = Err(failed(Status::InvalidArgument, ""));
    let json = Err(failed(Status::BadJson, ""));
    assert_eq!(register("example.upper.one", "1.0.0", false), Ok(()));
    assert_eq!(register("example.upper.one", "1.0.0", true), invalid);
    // Also the identifier of its command.
    assert_eq!(register(RUN, "1.0.0", false), invalid);
    assert_eq!(register("example.aaaaa.one", "1.0.0", false), json);
    assert_eq!(register("example.upper.one", "1", false), json);
}

/// A provider that registers a command as it is called keeps it, and its
/// caller does not get it.
#[test]
fn what_a_provider_registers_is_its_own() {
    let mut second = providing(A);
    second.service = second.request(
        PROVIDE,
        r#"{"point":"command","id":"example.aaaaa.new","title":"New"}"#,
    ) + OK;
    let mut host = started(&[caller(""), second.build(A)]);
    assert_eq!(host.run_command(RUN, &mut Buffer::default()), Ok(()));
    let has_new = |host: &PluginHost| host.commands().iter().any(|c| c.id == "example.aaaaa.new");
    assert!(has_new(&host));
    host.disable(UPPER, &mut abc());
    assert!(has_new(&host));
    host.disable(A, &mut abc());
    assert!(!has_new(&host));
}

/// Its starts fail inside one call of the caller, which keeps the handle.
#[test]
fn the_handle_of_a_provider_in_quarantine_is_stale() {
    let mut code = Code::default();
    let find = code.find(ECHO, "*");
    let call = ignore(&code.call("run", "{}"));
    let expect = |status: Status| {
        format!(
            "(if (i32.ne (global.get $status) (i32.const {})) (then unreachable))",
            status.code()
        )
    };
    let failed = format!("{call} {}", expect(Status::PluginFailed)).repeat(3);
    let stale = format!("{call} {}", expect(Status::StaleHandle));
    code.command = format!("{find} {failed} {stale} (global.set $status (i32.const 0))");
    let quarantine = Quarantine::default();
    let files = [code.build(UPPER), waiting(A, "unreachable", "1.2.0")];
    let mut host = host_with(&files, &quarantine, |_| Limits::default());
    host.plugins[1].mode = Mode::Lazy;
    host.start(&mut abc());
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert!(quarantine.contains(A));
}

#[test]
fn a_service_search_counts_the_services_of_plugins_that_have_not_started() {
    assert_eq!(lazy(&[super::sample()]).service_count(), 0);
    let files = [waiting(A, "", "1.2.0"), waiting(B, "", "1.2.0")];
    assert_eq!(lazy(&files).service_count(), 2);
}

/// Its manifest names the service, but no trigger that would start it.
#[test]
fn a_service_of_a_plugin_that_cannot_start_for_it_is_not_found() {
    let mut finds = Code::default();
    finds.command = finds.find(ECHO, "^1");
    let silent = Code {
        contributes: format!(r#", "services": [{{"id": "{ECHO}", "version": "1.2.0"}}]"#),
        ..Code::default()
    };
    let mut host = lazy(&[finds.build(UPPER), silent.build(A)]);
    let found = host.run_command(RUN, &mut abc());
    assert_eq!(found, Err(failed(Status::NotFound, "")));
}

#[test]
fn a_plugin_that_stops_leaves_the_handles_of_other_services() {
    let mut code = Code::default();
    let find = code.find(ECHO, "*");
    let call = code.call("run", "{}");
    code.command = format!(
        "(if (i64.eqz (i64.load (i32.const 7000))) (then {find} (return (i32.const 0)))) {call}"
    );
    let other = waiting(B, "", "1.2.0");
    let mut host = lazy(&[code.build(UPPER), waiting(A, "", "1.2.0"), other]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    host.disable(B, &mut abc());
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
}

/// The budget is for providers; what the user asked for does not count.
#[test]
fn a_start_for_the_user_costs_the_providers_nothing() {
    let mut host = lazy(&[super::sample()]);
    let failed = host.start_for_any(&[Trigger::Command(RUN)]);
    assert_eq!(failed, []);
    assert_eq!(host.stores_created(), 1);
    assert_eq!(host.provider_fuel, 0);
}
