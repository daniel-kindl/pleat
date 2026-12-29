//! R-016: a plugin transforms the selected text.

use pleat_kernel::{Buffer, Selection};

use super::events::{Code, grants_but, host_with, patient, problems, started};
use super::{RUN, abc, named_files, trusted};
use crate::{
    Limit, Limits, Mode, PluginError, PluginHost, Policy, Problem, Quarantine, Settings, Status,
    Transform,
};

const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const MARK: &str = "example.upper.mark";
const REGISTER: u32 = 0x0201;

/// Makes the edit at 128 replace the text that the transform received.
const AIM: &str = "(drop (call $input_read (local.get $call) (i32.const 16)
      (i32.const 144) (i32.const 16) (i32.const 1000)))
    (drop (call $input_read (local.get $call) (i32.const 32)
      (i32.const 168) (i32.const 16) (i32.const 1000)))";
/// Answers with that edit.
const ANSWER: &str = "(drop (call $output_write (local.get $call) (i32.const 128) (i32.const 65)))";
/// A plugin that registers `<id>.mark`, which runs `transform`.
fn marks(transform: &str) -> Code {
    let mut code = Code {
        transform: transform.to_owned(),
        ..Code::default()
    };
    code.activate = register(&mut code, MARK);
    code
}

fn register(code: &mut Code, id: &str) -> String {
    let input = format!(r#"{{"point":"transform","id":"{id}","title":"Mark"}}"#);
    code.request(REGISTER, &input)
}

/// "héllo wörld" with a selection from `anchor` to `head`.
fn hello(anchor: usize, head: usize) -> Buffer {
    let mut buffer = Buffer::from_text("héllo wörld");
    buffer
        .set_selection(Selection::new(anchor, head))
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
}

fn refused(result: Result<(), PluginError>) -> Status {
    match result {
        Err(PluginError::Output(refusal)) => refusal.status(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_transform_replaces_the_selection_as_one_undo_step() {
    let mut host = started(&[marks(&format!("{AIM} {ANSWER}")).build(UPPER)]);
    let mark = Transform {
        id: MARK.to_owned(),
        title: "Mark".to_owned(),
    };
    assert_eq!(host.transforms(), [&mark]);
    // It is no command, and the command is no transform.
    assert_eq!(host.commands().len(), 1);
    // Backwards too: the text is what counts.
    for (anchor, head) in [(0, 6), (6, 0)] {
        let mut buffer = hello(anchor, head);
        assert_eq!(host.run_transform(MARK, &mut buffer), Ok(()));
        assert_eq!((buffer.text().as_str(), buffer.revision()), ("x wörld", 1));
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "héllo wörld");
    }
    // Without a selection, the text is empty and the edit inserts.
    let mut buffer = hello(3, 3);
    assert_eq!(host.run_transform(MARK, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "héxllo wörld");
    assert_eq!(host.diagnostics(), []);
}

/// It answers with the texts it received: its name and the selected text.
#[test]
fn a_transform_receives_its_name_and_the_text() {
    let transform = format!(
        "{AIM}
         (drop (call $input_read (local.get $call) (i32.const 64)
           (i32.const 192) (i32.const 1000) (i32.const 1000)))
         (i32.store (i32.const 136) (local.get $length))
         (i32.store (i32.const 188) (i32.sub (local.get $length) (i32.const 64)))
         (drop (call $output_write (local.get $call) (i32.const 128) (local.get $length)))"
    );
    let mut host = started(&[marks(&transform).build(UPPER)]);
    let mut buffer = hello(7, 13);
    assert_eq!(host.run_transform(MARK, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "héllo example.upper.markwörld");
}

#[test]
fn an_output_that_is_no_edit_of_the_text_changes_nothing() {
    let store = |at: u32, value: u64| format!("(i64.store (i32.const {at}) (i64.const {value}))");
    for (between, answer, status) in [
        // Nothing, half of it, and twice.
        (String::new(), "", Status::BadSize),
        (
            String::new(),
            "(drop (call $output_write (local.get $call) (i32.const 128) (i32.const 40)))",
            Status::BadSize,
        ),
        (String::new(), "TWICE", Status::BadSize),
        // Another record, as a batch would be.
        (store(128, 0x0001_5441_4250), ANSWER, Status::BadMagic),
        // Another document, and another revision.
        (store(144, 99), ANSWER, Status::StaleHandle),
        (store(152, 7), ANSWER, Status::StaleRevision),
        // Past the end, and inside "é".
        (store(176, 14), ANSWER, Status::InvalidArgument),
        (store(176, 2), ANSWER, Status::InvalidArgument),
        // After its own edit, the text has a newer revision.
        (
            "(drop (call $request (local.get $call) (i32.const 0x0102)
               (i32.const 128) (i32.const 65) (i32.const 1000)))"
                .to_owned(),
            ANSWER,
            Status::StaleRevision,
        ),
    ] {
        let answer = if answer == "TWICE" {
            format!("{ANSWER} {ANSWER}")
        } else {
            answer.to_owned()
        };
        let mut host = started(&[marks(&format!("{AIM} {between} {answer}")).build(UPPER)]);
        let mut buffer = hello(0, 6);
        let result = host.run_transform(MARK, &mut buffer);
        assert_eq!(refused(result), status, "{between} {answer}");
        assert_eq!(
            (buffer.text().as_str(), buffer.revision()),
            ("héllo wörld", 0)
        );
        // It answered, so this is no reason for quarantine.
        for _ in 0..3 {
            refused(host.run_transform(MARK, &mut buffer));
        }
        assert_eq!(host.diagnostics(), []);
    }
}

#[test]
fn a_transform_that_fails_changes_nothing() {
    let returns = format!("{AIM} {ANSWER} (return (i32.const -19))");
    let mut host = started(&[marks(&returns).build(UPPER)]);
    let mut buffer = abc();
    let failed = PluginError::Failed {
        status: -19,
        message: String::new(),
    };
    assert_eq!(host.run_transform(MARK, &mut buffer), Err(failed));

    let mut host = started(&[marks(&format!("{AIM} {ANSWER} unreachable")).build(UPPER)]);
    for _ in 0..3 {
        let result = host.run_transform(MARK, &mut buffer);
        assert!(matches!(result, Err(PluginError::Trap(_))), "{result:?}");
    }
    assert_eq!(problems(&host), [(UPPER, &Problem::Quarantined)]);
    assert_eq!(host.transforms().len(), 0);
    let unknown = PluginError::UnknownTransform(MARK.to_owned());
    assert_eq!(host.run_transform(MARK, &mut buffer), Err(unknown));
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("abc", 0));
}

/// Replacements that all insert the same 30,000 bytes: the output is short,
/// but the edit is not.
#[test]
fn the_edit_of_a_transform_costs_fuel() {
    // `idle` rounds of a loop use fuel first.
    let build = |count: u32, idle: u32| {
        let size = 40 + count * 24 + 30_000;
        format!(
            "{AIM}
             (i32.store (i32.const 136) (i32.const {size}))
             (i32.store (i32.const 160) (i32.const {count}))
             (global.set $status (i32.const 0))
             (loop $idle
               (global.set $status (i32.add (global.get $status) (i32.const 1)))
               (br_if $idle (i32.lt_u (global.get $status) (i32.const {idle}))))
             (global.set $status (i32.const 0))
             (loop $next
               (i64.store (i32.add (i32.const 168) (i32.mul (global.get $status) (i32.const 24)))
                 (i64.const 0))
               (i64.store (i32.add (i32.const 176) (i32.mul (global.get $status) (i32.const 24)))
                 (i64.const 0))
               (i32.store (i32.add (i32.const 184) (i32.mul (global.get $status) (i32.const 24)))
                 (i32.const {}))
               (i32.store (i32.add (i32.const 188) (i32.mul (global.get $status) (i32.const 24)))
                 (i32.const 30000))
               (global.set $status (i32.add (global.get $status) (i32.const 1)))
               (br_if $next (i32.lt_u (global.get $status) (i32.const {count}))))
             (memory.fill (i32.const {}) (i32.const 97) (i32.const 30000))
             (drop (call $output_write (local.get $call) (i32.const 128) (i32.const {size})))",
            40 + count * 24,
            128 + 40 + count * 24,
        )
    };
    let limits = |_: &str| Limits {
        fuel: 200_000,
        ..Limits::default()
    };
    // The edit gets only the fuel that the plugin left.
    for (count, idle, enough) in [
        (10, 1, true),
        (100, 1, false),
        (1, 19_000, true),
        (10, 19_000, false),
    ] {
        let files = [marks(&build(count, idle)).build(UPPER)];
        let mut host = host_with(&files, &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        let mut buffer = Buffer::default();
        let result = host.run_transform(MARK, &mut buffer);
        if enough {
            assert_eq!(result, Ok(()));
            assert_eq!(buffer.len(), count as usize * 30_000);
        } else {
            assert_eq!(result, Err(PluginError::Limit(Limit::Fuel(200_000))));
            assert_eq!(buffer.len(), 0);
            // It counts, as in a request.
            for _ in 0..2 {
                assert!(host.run_transform(MARK, &mut buffer).is_err());
            }
            assert_eq!(problems(&host), [(UPPER, &Problem::Quarantined)]);
        }
    }
}

#[test]
fn a_selection_that_the_plugin_cannot_receive_does_not_reach_it() {
    // The record has 64 bytes and the identifier.
    let room = 1_000;
    let limit = 64 + MARK.len() + room;
    let limits = |_: &str| Limits {
        message: limit,
        ..Limits::default()
    };
    let files = [marks(&format!("{AIM} {ANSWER}")).build(UPPER)];
    let mut host = host_with(&files, &Quarantine::default(), limits);
    host.start(&mut Buffer::default());
    for (length, expected) in [
        (room, Ok(())),
        (room + 1, Err(PluginError::SelectionTooLong(limit))),
    ] {
        let mut buffer = Buffer::from_text(&"a".repeat(length));
        buffer
            .set_selection(Selection::new(0, length))
            .unwrap_or_else(|error| panic!("{error}"));
        let changed = expected.is_ok();
        assert_eq!(host.run_transform(MARK, &mut buffer), expected);
        assert_eq!(buffer.revision() == 1, changed);
    }
    assert_eq!(host.diagnostics(), []);
}

/// A host whose plugin lacks the capability `missing`.
fn without(missing: &str) -> PluginHost {
    let files = [marks("").build(UPPER)];
    let settings = trusted(&files, |_| Mode::Eager);
    let files = named_files(&files);
    let mut host = PluginHost::new(files, &Policy::Digest, &Quarantine::default(), |id| {
        Settings {
            grants: grants_but(missing),
            ..settings(id)
        }
    });
    host.start(&mut Buffer::default());
    host
}

#[test]
fn a_transform_needs_both_document_capabilities() {
    assert_eq!(without("").transforms().len(), 1);
    for missing in ["document.read", "document.edit"] {
        let host = without(missing);
        assert_eq!(host.transforms().len(), 0);
        let denied = PluginError::Failed {
            status: Status::Denied.code(),
            message: String::new(),
        };
        assert_eq!(problems(&host), [(UPPER, &Problem::Start(denied))]);
    }
}

#[test]
fn a_transform_is_registered_once_and_goes_with_its_plugin() {
    // The name of its command, of its transform, and of another plugin.
    for (id, status) in [
        (RUN, Status::InvalidArgument),
        (MARK, Status::InvalidArgument),
        ("example.aaaaa.mark", Status::BadJson),
    ] {
        let mut code = marks("");
        code.command = register(&mut code, id);
        let mut host = started(&[code.build(UPPER)]);
        let taken = PluginError::Failed {
            status: status.code(),
            message: String::new(),
        };
        assert_eq!(host.run_command(RUN, &mut abc()), Err(taken), "{id}");
        assert_eq!(host.transforms().len(), 1);
    }
    // Twice in one call: neither stays.
    let mut code = marks("");
    let new = register(&mut code, "example.upper.new");
    code.command = format!("{new} {new}");
    let mut host = started(&[code.build(UPPER)]);
    assert!(host.run_command(RUN, &mut abc()).is_err());
    assert_eq!(host.transforms().len(), 1);
    // A command cannot take the name of a transform either.
    let mut code = marks("");
    let command = format!(r#"{{"point":"command","id":"{MARK}","title":"Mark"}}"#);
    code.command = code.request(REGISTER, &command);
    let mut other = marks("");
    other.data = other.data.replace(UPPER, A);
    let mut host = started(&[code.build(UPPER), other.build(A)]);
    assert!(host.run_command(RUN, &mut abc()).is_err());
    assert_eq!(host.transforms().len(), 2);
    host.disable(UPPER, &mut abc());
    let left: Vec<_> = host.transforms().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(left, ["example.aaaaa.mark"]);
}

/// All that a plugin registers takes no more room than one message.
#[test]
fn transforms_count_towards_what_a_plugin_keeps() {
    let limits = |_: &str| Limits {
        message: 1_000,
        ..Limits::default()
    };
    let mut code = marks("");
    let title = "t".repeat(480);
    let input = format!(r#"{{"point":"transform","id":"example.upper.long","title":"{title}"}}"#);
    code.command = code.request(REGISTER, &input);
    let second = input.replace("upper.long", "upper.more");
    let second = code.request(REGISTER, &second);
    let first = std::mem::take(&mut code.command);
    // One each call, then both in one call.
    code.command = format!(
        "(if (i64.eqz (i64.load (i32.const 7000)))
           (then (i64.store (i32.const 7000) (i64.const 1)) {first} (return (i32.const 0))))
         {second}"
    );
    let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
    host.start(&mut Buffer::default());
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    let full = Err(PluginError::Failed {
        status: Status::LimitExceeded.code(),
        message: String::new(),
    });
    assert_eq!(host.run_command(RUN, &mut abc()), full);
    code.command = format!("{first} {second}");
    let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
    host.start(&mut Buffer::default());
    assert_eq!(host.run_command(RUN, &mut abc()), full);
    assert_eq!(host.transforms().len(), 1);
}

#[test]
fn an_unknown_transform_starts_nothing() {
    let files = [marks("").build(UPPER)];
    let mut host = super::host(&files);
    let unknown = PluginError::UnknownTransform(MARK.to_owned());
    assert_eq!(host.run_transform(MARK, &mut abc()), Err(unknown));
    assert_eq!(host.stores_created(), 0);
}

#[test]
fn the_events_of_a_transform_follow_it() {
    let mut code = marks("");
    let publish = code.publish("example.upper.said", "{}");
    code.transform = format!("{AIM} {ANSWER} {publish}");
    let mut other = Code::default();
    other.activate = other.subscribe("example.upper.said");
    other.event = "unreachable".to_owned();
    let mut host = started(&[code.build(UPPER), other.build(A)]);
    assert_eq!(host.run_transform(MARK, &mut abc()), Ok(()));
    let problems = problems(&host);
    assert!(
        matches!(problems[..], [(A, Problem::Event(..))]),
        "{problems:?}"
    );
}

#[test]
fn the_messages_say_what_is_wrong() {
    let text = |error: PluginError| error.to_string();
    assert_eq!(
        text(PluginError::UnknownTransform(MARK.to_owned())),
        "no plugin has registered the transform \"example.upper.mark\""
    );
    assert_eq!(
        text(PluginError::SelectionTooLong(1_000)),
        "the selection does not fit in the plugin's message limit of 1000 bytes"
    );
}

/// The user waits for the transform, and nobody for the job.
#[test]
fn a_transform_takes_the_plugin_from_its_job() {
    let mut code = marks(&format!("{AIM} {ANSWER}"));
    code.job = "(loop $on (br_if $on (i32.eqz (call $is_cancelled (local.get $call)))))".to_owned();
    let spawn = code.request(0x0207, r#"{"name":"example.upper.long","params":{}}"#);
    code.activate += &spawn;
    let mut host = patient(&[code.build(UPPER)]);
    let mut buffer = abc();
    let call = host.start_job(&buffer);
    let call = call.unwrap_or_else(|| panic!("no job"));
    let has_begun = call.has_begun();
    let worker = std::thread::spawn(move || call.run());
    while !has_begun() {
        std::thread::yield_now();
    }
    assert_eq!(host.run_transform(MARK, &mut buffer), Ok(()));
    assert!(worker.join().is_ok());
}
