//! A WASM plugin that did not return from a call starts anew: its memory may
//! be half changed (R-022).

use std::rc::Rc;

use super::events::{Code, host_with, problems, started};
use super::services::{ECHO, OK, UPPER, failed, ignore, listed, provider, providing};
use super::{RUN, abc};
use crate::{Limits, PluginError, PluginHost, Problem, Quarantine, RenderReason, Status};

const A: &str = "example.aaaaa";
const B: &str = "example.bbbbb";
const RUN_A: &str = "example.aaaaa.run";
const REGISTER: u32 = 0x0201;
const EVENT: &str = "example.upper.said";

/// Fails if an earlier call left its mark in the memory.
const CHECK: &str = "(if (i32.load (i32.const 7200)) (then (return (i32.const -19))))";
/// Leaves the mark.
const MARK: &str = "(i32.store (i32.const 7200) (i32.const 1))";
/// The ways not to return: a trap, no fuel left, and a message over the limit.
const STOPS: [&str; 3] = [
    "unreachable",
    "(loop $l (br $l))",
    "(drop (memory.grow (i32.const 16))) (drop (call $request (local.get $call) (i32.const 0x0101)
       (i32.const 0) (i32.const 1000001) (i32.const 1000)))",
];

/// `example.aaaaa`, which has one of everything. Its command succeeds only in
/// an instance without the mark, and everything else leaves it and `stop`s.
fn stopping(stop: &str) -> Code {
    let stop = format!("{MARK} {stop}");
    let mut code = Code {
        command: CHECK.to_owned(),
        event: stop.clone(),
        service: stop.clone(),
        transform: stop.clone(),
        highlight: stop.clone(),
        render: stop,
        ..Code::default()
    };
    code.activate = code.provide(ECHO, "1.2.0") + &code.subscribe(EVENT);
    for input in [
        r#"{"point":"transform","id":"example.aaaaa.mark","title":"Mark"}"#,
        r#"{"point":"highlighter","id":"example.aaaaa.syntax","languages":["rust"],"styles":[]}"#,
        r#"{"point":"panel","id":"example.aaaaa.panel","title":"T","styles":[]}"#,
    ] {
        let register = code.request(REGISTER, input);
        code.activate += &register;
    }
    code
}

/// How many of each thing the plugins have registered.
fn counts(host: &PluginHost) -> [usize; 4] {
    [
        host.commands().len(),
        host.transforms().len(),
        host.highlighters().len(),
        host.surfaces().len(),
    ]
}

fn stopped(error: &PluginError) -> bool {
    matches!(error, PluginError::Trap(_) | PluginError::Limit(_))
}

#[test]
fn a_plugin_that_stops_in_any_call_starts_anew() {
    type Run = fn(&mut PluginHost) -> Result<(), PluginError>;
    let transform: Run = |host| host.run_transform("example.aaaaa.mark", &mut abc());
    let highlight: Run = |host| {
        let result = host.highlight("example.aaaaa.syntax", "rust", 0..3, &mut abc());
        result.map(drop)
    };
    let render: Run = |host| {
        let size = (320, 200);
        host.render_surface("example.aaaaa.panel", RenderReason::Open, size, &mut abc())
    };
    for stop in STOPS {
        for run in [transform, highlight, render] {
            let mut host = started(&[stopping(stop).build(A)]);
            let before = counts(&host);
            let error = run(&mut host).err();
            assert!(error.as_ref().is_some_and(stopped), "{stop}: {error:?}");
            assert_eq!(host.stores_created(), 2, "{stop}");
            assert_eq!(counts(&host), before, "{stop}");
            assert_eq!(host.run_command(RUN_A, &mut abc()), Ok(()), "{stop}");
            assert_eq!(host.stores_created(), 2, "{stop}");
            assert_eq!(host.diagnostics(), [], "{stop}");
        }

        // An event and a service: the error is a diagnostic.
        let mut event = Code::default();
        event.command = event.publish(EVENT, "{}");
        let mut service = Code::default();
        service.command = ignore(&service.use_service(ECHO));
        for other in [event, service] {
            let mut host = started(&[other.build(UPPER), stopping(stop).build(A)]);
            let before = counts(&host);
            assert_eq!(host.run_command(RUN, &mut abc()), Ok(()), "{stop}");
            assert_eq!(host.stores_created(), 3, "{stop}");
            assert_eq!(counts(&host), before, "{stop}");
            assert_eq!(host.run_command(RUN_A, &mut abc()), Ok(()), "{stop}");
            let problems = problems(&host);
            let [(A, Problem::Event(_, error) | Problem::Service(_, error))] = problems[..] else {
                panic!("{stop}: {problems:?}");
            };
            assert!(stopped(error), "{stop}: {error:?}");
        }
    }
}

#[test]
fn a_plugin_that_returns_an_error_keeps_its_instance() {
    let code = Code {
        command: format!("{CHECK} {MARK} (return (i32.const 7))"),
        ..Code::default()
    };
    let mut host = started(&[code.build(UPPER)]);
    let error = |status| {
        Err(PluginError::Failed {
            status,
            message: String::new(),
        })
    };
    assert_eq!(host.run_command(RUN, &mut abc()), error(7));
    assert_eq!(host.run_command(RUN, &mut abc()), error(-19));
    assert_eq!(host.stores_created(), 1);
}

/// It is not told to stop: `deactivate` would run in the broken memory.
#[test]
fn an_instance_that_stopped_is_not_deactivated() {
    let mut code = stopping("unreachable");
    code.deactivate = CHECK.to_owned();
    let quarantine = Quarantine::default();
    let mut host = host_with(&[code.build(A)], &quarantine, |_| Limits::default());
    host.start(&mut abc());
    for _ in 0..3 {
        assert!(
            host.run_transform("example.aaaaa.mark", &mut abc())
                .is_err()
        );
    }
    assert_eq!(problems(&host), [(A, &Problem::Quarantined)]);
    // The third failure starts none.
    assert_eq!(host.stores_created(), 3);
    assert_eq!(counts(&host), [0; 4]);
}

/// One that fails as it starts anew counts, says so and is not tried again
/// before the next trigger.
#[test]
fn a_plugin_that_does_not_start_anew_waits_for_its_next_trigger() {
    // The service answers only once.
    let mut other = providing(B);
    other.service = format!("{CHECK} {MARK} {OK}");
    let mut code = Code {
        transform: "unreachable".to_owned(),
        ..Code::default()
    };
    code.activate = code.use_service("example.bbbbb.echo")
        + &code.request(
            REGISTER,
            r#"{"point":"transform","id":"example.aaaaa.mark","title":"Mark"}"#,
        );
    let quarantine = Quarantine::default();
    // It requires the plugin and runs on without it, as R-019 is about what
    // loads.
    let needs = Code {
        manifest: format!(
            r#", "dependencies": [{{"id": "{A}", "version": "^0.1", "optional": false}}]"#
        ),
        ..Code::default()
    };
    let files = [other.build(B), code.build(A), needs.build(UPPER)];
    let mut host = host_with(&files, &quarantine, |_| Limits::default());
    host.start(&mut abc());
    assert_eq!(host.diagnostics(), []);
    let run = |host: &mut PluginHost| host.run_transform("example.aaaaa.mark", &mut abc());
    assert!(matches!(run(&mut host), Err(PluginError::Trap(_))));
    assert_eq!(host.stores_created(), 4);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    let service = Problem::Service(
        "example.bbbbb.echo".to_owned(),
        failed(Status::Internal, ""),
    );
    let start = Problem::Restart(failed(Status::PluginFailed, ""));
    assert_eq!(problems(&host), [(B, &service), (A, &start)]);
    // Nothing calls for it.
    let unknown = PluginError::UnknownTransform("example.aaaaa.mark".to_owned());
    assert_eq!(run(&mut host), Err(unknown));
    assert_eq!(host.stores_created(), 4);
    assert!(!quarantine.contains(A));
    // Its command does, and that is the third failure.
    assert!(host.run_command(RUN_A, &mut abc()).is_err());
    assert_eq!(host.stores_created(), 5);
    assert!(quarantine.contains(A));
}

/// A provider that stops as another plugin starts anew starts anew too.
#[test]
fn plugins_that_stop_each_other_end_in_quarantine() {
    let mut code = Code {
        transform: "unreachable".to_owned(),
        ..Code::default()
    };
    // Before the start is over, so that one succeeds.
    code.activate = ignore(&code.use_service("example.bbbbb.echo"))
        + &code.request(
            REGISTER,
            r#"{"point":"transform","id":"example.aaaaa.mark","title":"Mark"}"#,
        );
    let quarantine = Quarantine::default();
    let files = [provider(B, "unreachable"), code.build(A)];
    let mut host = host_with(&files, &quarantine, |_| Limits::default());
    host.start(&mut abc());
    assert_eq!(host.stores_created(), 3);
    for _ in 0..2 {
        let result = host.run_transform("example.aaaaa.mark", &mut abc());
        assert!(matches!(result, Err(PluginError::Trap(_))));
    }
    assert!(quarantine.contains(B) && !quarantine.contains(A));
    // A three times. B at the start, and anew after its first two failures.
    assert_eq!(host.stores_created(), 6);
    assert!(host.commands().iter().any(|command| command.id == RUN_A));
}

/// A new instance does not have what the old one kept, so a handle of its
/// service is stale, and the caller finds it again, also in the same call.
#[test]
fn the_service_of_a_plugin_that_starts_anew_is_found_again() {
    let mut other = listed(A);
    // Answers unless the method is `stop`, whose last letter is at 45.
    other.service = format!(
        "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
           (i32.const 60) (i32.const 1000)))
         (if (i32.eq (i32.load8_u (i32.const 8045)) (i32.const {})) (then unreachable)) {OK}",
        u32::from('p')
    );
    let mut code = Code::default();
    let find = code.find(ECHO, "*");
    let stop = ignore(&code.call("stop", "{}"));
    let call = ignore(&code.call("echo", "{}"));
    let expect = |status: i32| {
        format!("(if (i32.ne (global.get $status) (i32.const {status})) (then unreachable))")
    };
    let gone = expect(Status::PluginFailed.code());
    let stale = expect(Status::StaleHandle.code());
    let good = expect(0);
    code.command =
        format!("{find} {call} {good} {stop} {gone} {call} {stale} {find} {call} {good}");
    let mut host = started(&[code.build(UPPER), other.build(A)]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert_eq!(host.stores_created(), 3);
    assert_eq!(host.diagnostics().len(), 1);

    // Between two calls.
    let mut code = Code::default();
    let find = code.find(ECHO, "*");
    let call = code.call("echo", "{}");
    code.command = format!("(if (i64.eqz (i64.load (i32.const 7000))) (then {find})) {call}");
    let mut third = Code::default();
    third.command = ignore(&(third.find(ECHO, "*") + &third.call("stop", "{}")));
    let mut host = started(&[code.build(UPPER), other.build(A), third.build(B)]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert_eq!(host.run_command("example.bbbbb.run", &mut abc()), Ok(()));
    let stale = Err(failed(Status::StaleHandle, ""));
    assert_eq!(host.run_command(RUN, &mut abc()), stale);
}

/// What an old instance registered inside its caller's call goes with it, and
/// the new one may register the same.
#[test]
fn the_staged_effects_of_an_instance_that_stopped_are_gone() {
    let mut other = listed(A);
    let register = other.request(
        REGISTER,
        r#"{"point":"transform","id":"example.aaaaa.mark","title":"Mark"}"#,
    );
    // The first call registers, and the second one stops.
    other.service =
        format!("(if (i32.load (i32.const 7200)) (then unreachable)) {MARK} {register} {OK}");
    for again in [false, true] {
        let mut code = Code::default();
        let find = code.find(ECHO, "*");
        let call = code.call("run", "{}");
        code.command = format!("{find} {call} {}", ignore(&call));
        if again {
            code.command += &(find + &call);
        }
        let mut host = started(&[code.build(UPPER), other.build(A)]);
        assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
        assert_eq!(host.stores_created(), 3);
        assert_eq!(host.transforms().len(), usize::from(again));
    }
}

/// The one that requires it runs on.
#[test]
fn a_plugin_that_requires_one_that_starts_anew_stays() {
    let mut needs = Code {
        command: format!("{CHECK} {MARK}"),
        ..Code::default()
    };
    needs.manifest =
        format!(r#", "dependencies": [{{"id": "{A}", "version": "^0.1", "optional": false}}]"#);
    let mut host = started(&[stopping("unreachable").build(A), needs.build(UPPER)]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert!(
        host.run_transform("example.aaaaa.mark", &mut abc())
            .is_err()
    );
    // Still the instance with the mark.
    let error = Err(failed(Status::Internal, ""));
    assert_eq!(host.run_command(RUN, &mut abc()), error);
    assert_eq!(host.run_command(RUN_A, &mut abc()), Ok(()));
    assert_eq!(host.stores_created(), 3);
    assert_eq!(host.diagnostics(), []);
}

/// Compiled once: the runtime frees no code before Pleat ends.
#[test]
fn the_instances_of_a_plugin_share_its_code() {
    let mut host = started(&[stopping("unreachable").build(A)]);
    let code = |host: &PluginHost| host.plugins[0].active().and_then(|a| a.code.clone());
    let before = code(&host);
    let result = host.run_transform("example.aaaaa.mark", &mut abc());
    assert!(matches!(result, Err(PluginError::Trap(_))));
    assert_eq!(host.stores_created(), 2);
    let (Some(before), Some(after)) = (before, code(&host)) else {
        panic!("both have code");
    };
    assert!(Rc::ptr_eq(&before, &after));
}

/// It ran on without the one it requires, so it also starts anew without it.
#[test]
fn a_plugin_starts_anew_without_the_one_it_requires() {
    let c = "example.ccccc.echo";
    // Starts only once.
    let mut other = listed(B);
    other.service = "unreachable".to_owned();
    other.activate = other.use_service(c) + &other.activate;
    let mut third = listed("example.ccccc");
    third.service = format!("{CHECK} {MARK} {OK}");
    let mut needs = Code {
        transform: "unreachable".to_owned(),
        service: "unreachable".to_owned(),
        manifest: format!(
            r#", "dependencies": [{{"id": "{B}", "version": "^0.1", "optional": false}}]"#
        ),
        ..Code::default()
    };
    needs.activate = needs.provide(ECHO, "1.2.0")
        + &needs.request(
            REGISTER,
            r#"{"point":"transform","id":"example.aaaaa.mark","title":"Mark"}"#,
        );
    for together in [false, true] {
        let mut code = Code::default();
        if together {
            code.command = ignore(&code.use_service(ECHO));
        }
        let call = code.use_service("example.bbbbb.echo");
        code.command += &ignore(&call);
        let files = [
            third.build("example.ccccc"),
            other.build(B),
            needs.build(A),
            code.build(UPPER),
        ];
        let mut host = started(&files);
        // The one that is required stops and does not start again.
        assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
        let restart = Problem::Restart(failed(Status::PluginFailed, ""));
        assert_eq!(problems(&host).last(), Some(&(B, &restart)));
        assert_eq!(host.stores_created(), 5 + usize::from(together));

        // Its new try is not for this plugin to make.
        let known = host.diagnostics().len();
        let result = host.run_transform("example.aaaaa.mark", &mut abc());
        assert!(matches!(result, Err(PluginError::Trap(_))), "{result:?}");
        assert_eq!(host.stores_created(), 6 + usize::from(together));
        assert_eq!(host.diagnostics().len(), known);
        assert_eq!(host.run_command(RUN_A, &mut abc()), Ok(()));
    }
}

/// The services that the action before used have had their fuel. What a plugin
/// calls as it starts anew does not pay for it.
#[test]
fn a_plugin_that_starts_anew_gets_new_fuel_for_its_services() {
    let mut other = providing(B);
    // More than half of a budget.
    other.service = format!(
        "(global.set $kept (i64.const 0))
         (loop $l
           (global.set $kept (i64.add (global.get $kept) (i64.const 1)))
           (br_if $l (i64.lt_u (global.get $kept) (i64.const 10000))))
         {OK}"
    );
    let mut code = Code::default();
    let mark = code.request(
        REGISTER,
        r#"{"point":"transform","id":"example.aaaaa.mark","title":"Mark"}"#,
    );
    let find = code.find("example.bbbbb.echo", "*");
    let call = code.call("run", "{}");
    code.activate = format!("{mark} {find} {call}");
    code.transform = find + &ignore(&call).repeat(20) + "unreachable";
    let limits = |_: &str| Limits {
        fuel: 100_000,
        ..Limits::default()
    };
    let files = [other.build(B), code.build(A)];
    let mut host = host_with(&files, &Quarantine::default(), limits);
    host.start(&mut abc());
    let result = host.run_transform("example.aaaaa.mark", &mut abc());
    assert!(matches!(result, Err(PluginError::Trap(_))), "{result:?}");
    assert_eq!(host.diagnostics(), []);
    assert_eq!(host.run_command(RUN_A, &mut abc()), Ok(()));
}
