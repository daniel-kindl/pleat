//! R-018: plugins that do not know each other publish and receive events.

use pleat_kernel::Buffer;

use super::{ACTIVATE, MANIFEST, RUN, abc, module_text, named_files, trusted};
use crate::manifest_section::{blob, with_section};
use crate::{
    Grants, Limit, Limits, Mode, PluginError, PluginHost, Policy, Problem, Quarantine, Settings,
    Status,
};

/// The publisher, unless a test says otherwise; it comes last, so nothing
/// works only because it is before its receivers.
const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const B: &str = "example.bbbbb";
/// Where the texts of [`Code`] begin.
pub const TEXTS: usize = 20_000;
const SUBSCRIBE: u32 = 0x0205;
const PUBLISH: u32 = 0x0206;
const EDIT: &str = "(drop (call $edit (local.get $call)))";
/// Returns its input as its error message.
pub const ECHO: &str = "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
      (i32.const 4000) (i32.const 1000)))
    (drop (call $error_set (local.get $call) (i32.const 8000) (local.get $length)))
    (return (i32.const 1))";

/// The code of a plugin's functions, which may name the texts in `data`.
#[derive(Default)]
pub struct Code {
    /// The data segments.
    pub data: String,
    /// The bytes of the texts.
    pub used: usize,
    pub activate: String,
    pub deactivate: String,
    pub command: String,
    pub event: String,
    pub service: String,
    pub transform: String,
    pub highlight: String,
    pub render: String,
    pub outline: String,
    pub workspace: String,
    pub job: String,
    pub action: String,
    /// More keys of the manifest, each with a comma before it.
    pub manifest: String,
    /// More that `contributes` has, and more triggers, in the same way.
    pub contributes: String,
    pub triggers: String,
    /// It has three pages of memory in place of one.
    pub is_large: bool,
}

impl Code {
    /// Code that makes a request, and returns its status if it fails.
    pub fn request(&mut self, kind: u32, input: &str) -> String {
        let at = TEXTS + self.used;
        self.used += input.len();
        assert!(self.used < 40_000);
        let text = input.replace('\\', "\\\\").replace('"', "\\\"");
        let data = format!("(data (i32.const {at}) \"{text}\")\n");
        self.data += &data;
        format!(
            "(global.set $status (call $request (local.get $call) (i32.const {kind})
               (i32.const {at}) (i32.const {}) (i32.const 1000)))
             (if (global.get $status) (then (return (global.get $status))))\n",
            input.len()
        )
    }

    pub fn subscribe(&mut self, event: &str) -> String {
        self.request(SUBSCRIBE, &format!(r#"{{"event":"{event}"}}"#))
    }

    pub fn publish(&mut self, event: &str, payload: &str) -> String {
        let input = format!(r#"{{"event":"{event}","payload":{payload}}}"#);
        self.request(PUBLISH, &input)
    }

    /// The plugin `id`, which registers `<id>.run` when it starts.
    pub fn build(&self, id: &str) -> Vec<u8> {
        let activate = format!("(drop {ACTIVATE}) {} (i32.const 0)", self.activate);
        let deactivate = format!("{} (i32.const 0)", self.deactivate);
        let invoke = format!(
            "(if (i32.eq (local.get $kind) (i32.const 2)) (then {} (return (i32.const 0))))
             (if (i32.eq (local.get $kind) (i32.const 3)) (then {} (return (i32.const 0))))
             (if (i32.eq (local.get $kind) (i32.const 5)) (then {} (return (i32.const 0))))
             (if (i32.eq (local.get $kind) (i32.const 4)) (then {} (return (i32.const 0))))
             (if (i32.eq (local.get $kind) (i32.const 6)) (then {} (return (i32.const 0))))
             (if (i32.eq (local.get $kind) (i32.const 8)) (then {} (return (i32.const 0))))
             (if (i32.eq (local.get $kind) (i32.const 7)) (then {} (return (i32.const 0))))
             (if (i32.eq (local.get $kind) (i32.const 9)) (then {} (return (i32.const 0))))
             (if (i32.eq (local.get $kind) (i32.const 10)) (then {} (return (i32.const 0))))
             {} (i32.const 0)",
            self.event,
            self.service,
            self.transform,
            self.highlight,
            self.render,
            self.workspace,
            self.job,
            self.action,
            self.outline,
            self.command
        );
        let data = format!(
            "{} (global $status (mut i32) (i32.const 0)) (global $kept",
            self.data
        );
        let text = module_text(&activate, &deactivate, &invoke)
            .replace(UPPER, id)
            .replace("(global $kept", &data);
        let text = if self.is_large {
            text.replace("\"memory\") 1 20", "\"memory\") 3 20")
        } else {
            text
        };
        let wasm = wat::parse_str(text).unwrap_or_else(|error| panic!("{error}"));
        with_section(wasm, &blob(&self.manifest().replace(UPPER, id)))
    }

    /// The golden manifest with the capabilities of events and services,
    /// started by a language too.
    fn manifest(&self) -> String {
        let mut manifest = MANIFEST.to_owned();
        for (old, new) in [
            (
                r#""commands.register"]"#,
                r#""commands.register", "events.subscribe", "events.publish",
                   "services.provide", "services.call", "ui.render",
                   "workspace.read", "workspace.write", "jobs.spawn",
                   "storage.private"]"#
                    .to_owned(),
            ),
            (
                r#"["on_command:example.upper.run"]"#,
                format!(
                    r#"["on_command:example.upper.run", "on_language:rust"{}]{}"#,
                    self.triggers, self.manifest
                ),
            ),
            (
                r#""Upper case selection" }]"#,
                format!(r#""Upper case selection" }}]{}"#, self.contributes),
            ),
        ] {
            assert_eq!(manifest.matches(old).count(), 1);
            manifest = manifest.replace(old, &new);
        }
        manifest
    }
}

/// A plugin that subscribes to `events` when it starts, and runs `event` for
/// each.
fn receiver(id: &str, events: &[&str], event: &str) -> Vec<u8> {
    let mut code = Code {
        event: event.to_owned(),
        ..Code::default()
    };
    for name in events {
        let request = code.subscribe(name);
        code.activate += &request;
    }
    code.build(id)
}

/// A plugin that publishes `then` for each event `on`.
pub fn relay(id: &str, on: &str, then: &str) -> Vec<u8> {
    let mut code = Code::default();
    code.activate = code.subscribe(on);
    code.event = code.publish(then, "{}");
    code.build(id)
}

/// A plugin that edits the document, which its command gives it, at each event
/// `on`.
fn editor(id: &str, on: &str) -> Vec<u8> {
    let mut code = Code::default();
    code.activate = code.subscribe(on);
    code.command = "(drop (call $input_read (local.get $call) (i32.const 16)
        (i32.const 144) (i32.const 8) (i32.const 1000)))
        (i64.store (i32.const 152) (i64.const 1))"
        .to_owned();
    code.event = "(return (call $request (local.get $call) (i32.const 0x0102)
          (i32.const 128) (i32.const 65) (i32.const 1000)))"
        .to_owned();
    code.build(id)
}

/// `example.upper`, whose command publishes these events.
fn publisher(events: &[(&str, &str)]) -> Vec<u8> {
    let mut code = Code::default();
    for (name, payload) in events {
        let request = code.publish(name, payload);
        code.command += &request;
    }
    code.build(UPPER)
}

/// What the plugins here need.
pub fn grants() -> Grants {
    grants_but("")
}

/// The same without the capability `missing`.
pub fn grants_but(missing: &str) -> Grants {
    let names = [
        "document.read",
        "document.edit",
        "commands.register",
        "events.subscribe",
        "events.publish",
        "services.provide",
        "services.call",
        "ui.render",
        "workspace.read",
        "workspace.write",
        "jobs.spawn",
        "storage.private",
    ];
    let names = names.into_iter().filter(|name| *name != missing);
    Grants::new(names).unwrap_or_else(|error| panic!("{error}"))
}

pub fn host_with(
    files: &[Vec<u8>],
    quarantine: &Quarantine,
    limits: impl Fn(&str) -> Limits,
) -> PluginHost {
    let settings = trusted(files, |_| Mode::Eager);
    PluginHost::new(named_files(files), &Policy::Digest, quarantine, |id| {
        Settings {
            grants: grants(),
            limits: limits(id),
            ..settings(id)
        }
    })
}

/// A host whose plugins have started without a problem.
pub fn started(files: &[Vec<u8>]) -> PluginHost {
    started_with(files, Limits::default().fuel)
}

/// The same with fuel for a call that runs until the test cancels it, also if
/// a slow computer does that late.
pub fn patient(files: &[Vec<u8>]) -> PluginHost {
    started_with(files, 10_000_000_000)
}

fn started_with(files: &[Vec<u8>], fuel: u64) -> PluginHost {
    let limits = |_: &str| Limits {
        fuel,
        ..Limits::default()
    };
    let mut host = host_with(files, &Quarantine::default(), limits);
    host.start(&mut Buffer::default());
    assert_eq!(host.diagnostics(), []);
    host
}

pub fn problems(host: &PluginHost) -> Vec<(&str, &Problem)> {
    let diagnostics = host.diagnostics().iter();
    diagnostics
        .map(|d| (d.plugin.as_str(), &d.problem))
        .collect()
}

/// What the receivers with [`ECHO`] got, in order.
fn received(host: &PluginHost) -> Vec<(&str, &str)> {
    let got = |(plugin, problem)| match problem {
        &Problem::Event(
            _,
            PluginError::Failed {
                status: 1,
                ref message,
            },
        ) => (plugin, message.as_str()),
        other => panic!("{other:?}"),
    };
    problems(host).into_iter().map(got).collect()
}

/// The status of the only request of `example.upper`'s command.
fn status(kind: u32, input: &str) -> i32 {
    let mut code = Code::default();
    code.command = code.request(kind, input);
    match started(&[code.build(UPPER)]).run_command(RUN, &mut abc()) {
        Ok(()) => 0,
        Err(PluginError::Failed { status, .. }) => status,
        Err(other) => panic!("{other}"),
    }
}

fn nested(levels: usize) -> String {
    format!(
        "{}{}",
        r#"{"a":"#.repeat(levels - 1) + "{}",
        "}".repeat(levels - 1)
    )
}

#[test]
fn an_event_reaches_its_subscribers_as_it_was_written() {
    // Numbers that a parsed value would change, and spaces.
    let payload = r#"{ "n": [1.50, -0, 1e3, 12345678901234567890], "s": "\u00e9\"" }"#;
    let one = "example.upper.one";
    let mut host = started(&[
        receiver(A, &[one], ECHO),
        receiver(B, &["example.upper.two"], ECHO),
        publisher(&[(one, payload)]),
    ]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    let input = format!(r#"{{"event":"{one}","payload":{payload},"source":"{UPPER}"}}"#);
    assert_eq!(received(&host), [(A, input.as_str())]);
}

#[test]
fn events_arrive_in_publishing_order_and_not_at_their_publisher() {
    let (one, two) = ("example.upper.one", "example.upper.two");
    let mut code = Code::default();
    // It subscribes twice, which is one subscription, also to its own.
    code.activate = code.subscribe(one) + &code.subscribe(one);
    code.command = code.publish(one, "{}") + &code.publish(two, "{}") + &code.publish(two, "{}");
    code.event = ECHO.to_owned();
    let mut host = started(&[
        receiver(A, &[one, two, one], ECHO),
        receiver(B, &[one], ECHO),
        code.build(UPPER),
    ]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    let input = |name| format!(r#"{{"event":"{name}","payload":{{}},"source":"{UPPER}"}}"#);
    let (one, two) = (input(one), input(two));
    assert_eq!(
        received(&host),
        [
            (A, one.as_str()),
            (B, one.as_str()),
            (A, two.as_str()),
            (A, two.as_str())
        ]
    );
}

/// The receiver sees the publisher's edit, so its call came after the commit.
#[test]
fn an_event_call_edits_a_document_that_the_plugin_knows() {
    let mut knows = Code::default();
    knows.activate = knows.subscribe("example.upper.one");
    // Its edit, made on the revision it reads first, puts `x` for the first
    // byte. It got the handle with its command.
    knows.command = "(drop (call $input_read (local.get $call) (i32.const 16)
        (i32.const 9000) (i32.const 8) (i32.const 1000)))"
        .to_owned();
    knows.event = "(i64.store (i32.const 144) (i64.load (i32.const 9000)))
        (i64.store (i32.const 152) (i64.const 2))
        (return (call $request (local.get $call) (i32.const 0x0102)
          (i32.const 128) (i32.const 65) (i32.const 1000)))"
        .to_owned();
    let mut code = Code::default();
    code.command = EDIT.to_owned() + &code.publish("example.upper.one", "{}");
    let mut host = started(&[knows.build(A), code.build(UPPER)]);
    let mut buffer = abc();
    // It has no handle yet.
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    let stale = PluginError::Failed {
        status: Status::StaleHandle.code(),
        message: String::new(),
    };
    let failed = Problem::Event("example.upper.one".to_owned(), stale);
    assert_eq!(problems(&host), [(A, &failed)]);
    assert_eq!(buffer.text(), "xbc");

    let mut buffer = Buffer::from_text("abc");
    host.close_document();
    assert_eq!(host.run_command("example.aaaaa.run", &mut buffer), Ok(()));
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(host.diagnostics().len(), 1);
    // Both put an `x`, so the second one changed nothing: revision 1.
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("xbc", 1));
}

/// Its own undo step, and the publisher's command changed nothing itself.
#[test]
fn an_edit_of_an_event_call_is_one_undo_step() {
    let mut host = started(&[
        editor(A, "example.upper.one"),
        publisher(&[("example.upper.one", "{}")]),
    ]);
    let mut buffer = abc();
    assert_eq!(host.run_command("example.aaaaa.run", &mut buffer), Ok(()));
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(host.diagnostics(), []);
    assert_eq!(buffer.text(), "xbc");
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "abc");
    assert!(!buffer.can_undo());
}

#[test]
fn a_call_that_fails_publishes_and_subscribes_to_nothing() {
    for end in ["(return (i32.const -19))", "unreachable"] {
        let mut code = Code::default();
        code.command =
            code.publish("example.upper.one", "{}") + &code.subscribe("example.aaaaa.one") + end;
        code.event = ECHO.to_owned();
        let mut other = Code::default();
        other.activate = other.subscribe("example.upper.one");
        other.command = other.publish("example.aaaaa.one", "{}");
        other.event = ECHO.to_owned();
        let mut host = started(&[other.build(A), code.build(UPPER)]);
        assert!(host.run_command(RUN, &mut abc()).is_err());
        assert_eq!(host.run_command("example.aaaaa.run", &mut abc()), Ok(()));
        assert_eq!(host.diagnostics(), [], "{end}");
    }
}

#[test]
fn a_command_can_subscribe() {
    let mut code = Code::default();
    code.command = code.subscribe("example.upper.one");
    code.event = ECHO.to_owned();
    let mut host = started(&[code.build(A), publisher(&[("example.upper.one", "{}")])]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert_eq!(host.run_command("example.aaaaa.run", &mut abc()), Ok(()));
    // The event before the subscription is gone.
    assert_eq!(host.diagnostics(), []);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert_eq!(received(&host).len(), 1);
}

#[test]
fn every_function_of_a_plugin_can_publish() {
    let mut code = Code::default();
    code.activate = code.publish("example.upper.start", "{}");
    code.deactivate = code.publish("example.upper.stop", "{}");
    let all = ["example.upper.start", "example.upper.stop"];
    let mut relay = Code::default();
    for event in all {
        let request = relay.subscribe(event);
        relay.activate += &request;
    }
    relay.event = relay.publish("example.bbbbb.seen", "{}");
    let files = [
        receiver(A, &[all[0], all[1], "example.bbbbb.seen"], ECHO),
        relay.build(B),
        code.build(UPPER),
    ];
    let mut host = host_with(&files, &Quarantine::default(), |_| Limits::default());
    let input =
        |name, source| format!(r#"{{"event":"{name}","payload":{{}},"source":"{source}"}}"#);
    let seen = input("example.bbbbb.seen", B);
    let (start, stop) = (input(all[0], UPPER), input(all[1], UPPER));
    host.start(&mut abc());
    assert_eq!(received(&host), [(A, start.as_str()), (A, &seen)]);
    host.disable(UPPER, &mut abc());
    assert_eq!(received(&host)[2..], [(A, stop.as_str()), (A, &seen)]);

    // When Pleat ends, nobody receives an event any more.
    let mut host = host_with(&files, &Quarantine::default(), |_| Limits::default());
    host.start(&mut abc());
    host.stop();
    assert_eq!(received(&host).len(), 2);
}

/// A plugin that stops may publish: who receives that has its new grants, or is
/// stopped too, wherever it is in the order (R-027).
#[test]
fn a_configuration_holds_before_the_events_of_a_plugin_that_it_stops() {
    let mut code = Code::default();
    code.deactivate = code.publish("example.aaaaa.stop", "{}");
    let files = [code.build(A), editor(UPPER, "example.aaaaa.stop")];
    let disabled = Settings {
        mode: Mode::Disabled,
        ..Settings::default()
    };
    let with = |grants| Settings {
        grants,
        ..Settings::default()
    };
    for (receiver, edits) in [
        (with(grants()), true),
        (with(grants_but("document.edit")), false),
        (disabled.clone(), false),
    ] {
        let publisher = Settings {
            mode: Mode::Disabled,
            ..with(grants())
        };
        let mut host = started(&files);
        let mut buffer = abc();
        assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
        let settings = |id: &str| Some(if id == A { &publisher } else { &receiver });
        host.configure(settings, &mut buffer);
        assert_eq!(buffer.text() != "abc", edits, "{receiver:?}");
    }
}

#[test]
fn a_plugin_that_a_trigger_starts_can_publish() {
    let mut code = Code::default();
    code.activate = code.publish("example.upper.start", "{}");
    let files = [
        receiver(A, &["example.upper.start"], ECHO),
        code.build(UPPER),
    ];
    let mut host = host_with(&files, &Quarantine::default(), |_| Limits::default());
    // Not eager here, so the language starts them.
    for plugin in &mut host.plugins {
        plugin.mode = Mode::Lazy;
    }
    host.start(&mut abc());
    assert_eq!(host.stores_created(), 0);
    host.trigger(crate::Trigger::Language("rust"), &mut abc());
    assert_eq!(received(&host).len(), 1);
}

#[test]
fn bad_requests_are_refused() {
    let invalid = Status::InvalidArgument.code();
    let json = Status::BadJson.code();
    let missing = Status::NotFound.code();
    let limit = Status::LimitExceeded.code();
    let publish = |name: &str, payload: &str| {
        status(
            PUBLISH,
            &format!(r#"{{"event":"{name}","payload":{payload}}}"#),
        )
    };
    let own = "example.upper.one";
    assert_eq!(publish(own, "{}"), 0);
    let other = publish("example.aaaaa.one", "{}");
    assert!(other != 0, "{other}");
    for name in ["example.upper", "example.upperx.one", "pleat.job.finished"] {
        assert_eq!(publish(name, "{}"), other, "{name}");
    }
    for payload in ["[]", "1", "null", r#"{"a":1,"a":2}"#, "{\"a\":1e999}"] {
        assert_eq!(publish(own, payload), json, "{payload}");
    }
    assert_eq!(publish(own, &nested(62)), 0);
    assert_eq!(publish(own, &nested(63)), limit);
    for input in [
        r#"{"event":"example.upper.one"}"#,
        r#"{"payload":{}}"#,
        r#"{"event":"example.upper.one","payload":{},"to":"x"}"#,
    ] {
        assert_eq!(status(PUBLISH, input), json, "{input}");
    }
    let subscribe = |name: &str| status(SUBSCRIBE, &format!(r#"{{"event":"{name}"}}"#));
    assert_eq!(subscribe("nobody.publishes.this"), 0);
    assert_eq!(subscribe("pleat.job.finished"), missing);
    assert_eq!(subscribe("pleat.other"), missing);
    assert_eq!(subscribe("Not An Identifier"), json);
    assert_eq!(status(SUBSCRIBE, "{}"), json);
    assert_eq!(status(SUBSCRIBE, r#"{"event":"a.b","payload":{}}"#), json);
    let mut code = Code::default();
    code.deactivate = code.subscribe("example.aaaaa.one");
    let mut host = started(&[code.build(UPPER)]);
    host.stop();
    let error = PluginError::Failed {
        status: invalid,
        message: String::new(),
    };
    assert_eq!(problems(&host), [(UPPER, &Problem::Stop(error))]);
}

/// Its own identifier does not let a plugin publish an event of the host.
#[test]
fn a_plugin_named_like_pleat_publishes_no_host_event() {
    let id = "pleat.aaaaaaa";
    let mut code = Code::default();
    code.command = code.publish("pleat.aaaaaaa.one", "{}");
    let mut host = started(&[code.build(id)]);
    let error = PluginError::Failed {
        status: Status::InvalidArgument.code(),
        message: String::new(),
    };
    assert_eq!(
        host.run_command("pleat.aaaaaaa.run", &mut abc()),
        Err(error)
    );
}

/// With a message limit of 5,000 bytes there is room for 904 in a payload.
#[test]
fn a_payload_must_fit_its_publisher_and_each_receiver() {
    let small = |small: &'static str| {
        move |id: &str| Limits {
            message: if id == small { 5_000 } else { 1_000_000 },
            ..Limits::default()
        }
    };
    let payload = |length: usize| format!(r#"{{"a":"{}"}}"#, "x".repeat(length - 8));
    let one = "example.upper.one";
    let run = |length: usize, limited: &'static str| {
        let quiet = "";
        let files = [
            receiver(A, &[one], quiet),
            receiver(B, &[one], ECHO),
            publisher(&[(one, &payload(length))]),
        ];
        let mut host = host_with(&files, &Quarantine::default(), small(limited));
        host.start(&mut abc());
        let result = host.run_command(RUN, &mut abc());
        let problems = problems(&host);
        let long = Problem::EventTooLong(one.to_owned());
        let skipped = problems.contains(&(A, &long));
        // The other receiver is served all the same.
        let served = problems.iter().filter(|(id, _)| *id == B).count();
        (result, skipped, served)
    };
    assert_eq!(run(904, A), (Ok(()), false, 1));
    assert_eq!(run(905, A), (Ok(()), true, 1));
    assert_eq!(run(904, UPPER), (Ok(()), false, 1));
    let refused = PluginError::Failed {
        status: Status::LimitExceeded.code(),
        message: String::new(),
    };
    assert_eq!(run(905, UPPER), (Err(refused), false, 0));
}

#[test]
fn what_one_plugin_stages_and_keeps_has_a_limit() {
    let limits = |_: &str| Limits {
        message: 5_000,
        ..Limits::default()
    };
    let refused = Err(PluginError::Failed {
        status: Status::LimitExceeded.code(),
        message: String::new(),
    });
    let payload = format!(r#"{{"a":"{}"}}"#, "x".repeat(775));
    let run = |file: Vec<u8>, times: usize| {
        let mut host = host_with(&[file], &Quarantine::default(), limits);
        host.start(&mut abc());
        assert_eq!(host.diagnostics(), []);
        let mut result = Ok(());
        for _ in 0..times {
            result = result.and_then(|()| host.run_command(RUN, &mut abc()));
        }
        result
    };
    let events = |count| publisher(&vec![("example.upper.one", payload.as_str()); count]);
    // Each takes 800 bytes with its name: six fit in 5,000 and seven do not.
    assert_eq!(run(events(6), 2), Ok(()));
    assert_eq!(run(events(7), 1), refused);
    let subscriptions = |count: usize| {
        let mut code = Code::default();
        // Most of them in an earlier call.
        for index in 0..30 {
            let request = code.subscribe(&format!("a{}{index:02}", "x".repeat(117)));
            code.activate += &request;
        }
        for index in 30..count {
            let request = code.subscribe(&format!("a{}{index:02}", "x".repeat(117)));
            code.command += &request;
        }
        code.build(UPPER)
    };
    // 120 bytes each, next to the command's 22: 41 fit, again and again.
    assert_eq!(run(subscriptions(41), 3), Ok(()));
    assert_eq!(run(subscriptions(42), 1), refused);
}

#[test]
fn a_receiver_that_traps_fails_alone_and_goes_into_quarantine() {
    let one = "example.upper.one";
    let quarantine = Quarantine::default();
    let trap = format!("{EDIT} unreachable");
    let files = [
        receiver(A, &[one], &trap),
        receiver(B, &[one], ""),
        publisher(&[(one, "{}")]),
    ];
    let mut host = host_with(&files, &quarantine, |_| Limits::default());
    host.start(&mut abc());
    let mut buffer = abc();
    for _ in 0..4 {
        assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    }
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("abc", 0));
    let problems = problems(&host);
    assert_eq!(problems.len(), 4, "{problems:?}");
    for (plugin, problem) in &problems[..3] {
        assert_eq!(*plugin, A);
        let trapped = matches!(problem, Problem::Event(name, PluginError::Trap(_)) if name == one);
        assert!(trapped, "{problem:?}");
    }
    assert_eq!(problems[3], (A, &Problem::Quarantined));
    assert!(quarantine.contains(A) && !quarantine.contains(UPPER));

    let endless = receiver(A, &[one], "(loop $l (br $l))");
    let mut host = started(&[endless, publisher(&[(one, "{}")])]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    let fuel = PluginError::Limit(Limit::Fuel(10_000_000));
    let failed = Problem::Event(one.to_owned(), fuel);
    assert_eq!(self::problems(&host), [(A, &failed)]);
}

#[test]
fn plugins_that_answer_each_other_for_ever_are_stopped() {
    let (call, answer) = ("example.upper.ping", "example.aaaaa.pong");
    let mut upper = Code::default();
    upper.activate = upper.subscribe(answer);
    upper.command = upper.publish(call, "{}");
    upper.event = upper.publish(call, "{}");
    let mut other = Code::default();
    other.activate = other.subscribe(call);
    other.event = other.publish(answer, "{}");
    let mut host = started(&[other.build(A), upper.build(UPPER)]);
    // Each action has its own hundred calls, and nothing is left of the last
    // one. The first call goes to `A`, so the 101st does too.
    for count in 1..3 {
        assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
        let dropped = Problem::TooManyEvents(call.to_owned());
        assert_eq!(problems(&host), vec![(UPPER, &dropped); count]);
    }
}

#[test]
fn a_hundred_event_calls_are_allowed() {
    let one = "example.upper.one";
    for (count, dropped) in [(50, 0), (51, 1), (60, 1)] {
        let files = [
            receiver(A, &[one], ""),
            receiver(B, &[one], ""),
            publisher(&vec![(one, "{}"); count]),
        ];
        let mut host = started(&files);
        assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
        assert_eq!(host.diagnostics().len(), dropped, "{count}");
        // Dropped ones do not come back with the next action.
        assert!(host.events.is_empty(), "{count}");
    }
}
