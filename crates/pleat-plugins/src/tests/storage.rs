//! R-014: a plugin keeps values in a storage of its own (section 11.11).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pleat_kernel::Buffer;

use super::events::{Code, host_with};
use super::services::{KNOW, SAY, edit, ignore, provider, providing};
use super::{RUN, abc};
use crate::{Limits, PluginError, PluginHost, Problem, Quarantine, Status, StoredValues};
use crate::{Storages, Stored};

const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const GET: u32 = 0x0209;
const SET: u32 = 0x020A;
/// The storage of a plugin with this message limit has at most 6,000 bytes.
const MESSAGE: usize = 6_000 + 4_096;

/// A window with these plugins, which keep their values in `storages`.
fn window(files: &[Vec<u8>], storages: &Storages) -> PluginHost {
    let limits = |_: &str| Limits {
        message: MESSAGE,
        ..Limits::default()
    };
    let mut host = host_with(files, &Quarantine::default(), limits);
    host.set_storages(storages.clone());
    host.start(&mut abc());
    assert_eq!(host.diagnostics(), []);
    host
}

/// A plugin whose command makes these requests.
fn asking(requests: &[(u32, &str)]) -> Vec<u8> {
    let mut code = Code::default();
    for (kind, input) in requests {
        code.command = std::mem::take(&mut code.command) + &code.request(*kind, input);
    }
    code.build(UPPER)
}

fn run(files: &[Vec<u8>], storages: &Storages) -> Result<(), PluginError> {
    window(files, storages).run_command(RUN, &mut abc())
}

fn kept(storages: &Storages, id: &str) -> String {
    let values = storages.values(id);
    values.map_or_else(|refusal| refusal.to_string(), |values| values.to_string())
}

fn with(values: &str) -> Storages {
    let values = StoredValues::parse(values).unwrap_or_else(|error| panic!("{error}"));
    Storages::new(move |_| Stored::Values(values.clone()))
}

/// `{"values":{"<key>":"xx"}}`, whose value has `length` bytes with its quotes.
fn long(key: &str, length: usize) -> String {
    let text = "x".repeat(length - 2);
    format!(r#"{{"values":{{"{key}":"{text}"}}}}"#)
}

#[test]
fn a_plugin_finds_its_values_again() {
    let storages = Storages::default();
    let set = r#"{"values": {"b": [1, {"c d": " \" x"}], "a": 1.50, "gone": 1}}"#;
    assert_eq!(run(&[asking(&[(SET, set)])], &storages), Ok(()));
    let change = r#"{"values":{"gone":null,"none":null,"a":-0}}"#;
    assert_eq!(run(&[asking(&[(SET, change)])], &storages), Ok(()));
    let expected = r#"{"a":-0,"b":[1,{"c d":" \" x"}]}"#;
    assert_eq!(kept(&storages, UPPER), expected);
    assert_eq!(kept(&storages, A), "{}");
    let changed = storages.take_changed();
    let changed: Vec<_> = changed
        .iter()
        .map(|(id, v)| (&**id, v.to_string()))
        .collect();
    assert_eq!(changed, [(UPPER, expected.to_owned())]);
    // What is there already is no change.
    let same = r#"{"values":{"b":[1,{"c d":" \" x"}],"none":null}}"#;
    assert_eq!(run(&[asking(&[(SET, same)])], &storages), Ok(()));
    assert!(!storages.is_changed() && storages.take_changed().is_empty());
}

#[test]
fn a_call_sees_what_it_staged_and_a_failed_one_leaves_nothing() {
    let storages = with(r#"{"a":1,"b":2}"#);
    let mut code = Code::default();
    code.command = code.request(SET, r#"{"values":{"a":3,"b":null,"c":"new"}}"#)
        + &code.request(GET, r#"{"keys":["b","c","a","none"]}"#)
        + SAY;
    let failed = run(&[code.build(UPPER)], &storages);
    let Err(PluginError::Failed { message, .. }) = failed else {
        panic!("{failed:?}");
    };
    assert_eq!(message, r#"{"values":{"a":3,"c":"new"}}"#);
    assert_eq!(kept(&storages, UPPER), r#"{"a":1,"b":2}"#);
    assert!(!storages.is_changed());
}

#[test]
fn a_storage_has_a_limit() {
    // `{"a":` and `}` take 6 bytes.
    for (length, enough) in [(5_994, true), (5_995, false)] {
        let storages = Storages::default();
        let result = run(&[asking(&[(SET, &long("a", length))])], &storages);
        assert_eq!(result.is_ok(), enough, "{result:?}");
        let size = kept(&storages, UPPER).len();
        assert_eq!(size, if enough { 6_000 } else { 2 });
    }
    let full = format!(r#"{{"a":"{}"}}"#, "x".repeat(5_992));
    for (requests, status) in [
        // What the call staged counts, and what goes makes room.
        (vec![(SET, long("b", 10))], Some(Status::LimitExceeded)),
        (
            vec![
                (SET, r#"{"values":{"a":null}}"#.to_owned()),
                (SET, long("b", 5_900)),
            ],
            None,
        ),
        // The answer has room for all of it.
        (vec![(GET, "{}".to_owned())], None),
    ] {
        let requests: Vec<_> = requests
            .iter()
            .map(|(kind, text)| (*kind, &**text))
            .collect();
        let result = run(&[asking(&requests)], &with(&full));
        let found = match result {
            Err(PluginError::Failed { status, .. }) => Some(status),
            _ => None,
        };
        assert_eq!(found, status.map(Status::code), "{result:?}");
    }
}

/// Of two windows that fill a storage together, the later one fails, with
/// everything that it did.
#[test]
fn two_windows_cannot_fill_a_storage_together() {
    let mut code = Code::default();
    let spawn = r#"{"name":"example.upper.fill","params":{}}"#;
    code.command = KNOW.to_owned() + &code.request(0x0207, spawn);
    code.job = edit(1, 'x')
        + &code.request(SET, &long("a", 3_500))
        + "(i32.store16 (i32.const 7100) (i32.const 0x7d7b))
           (drop (call $output_write (local.get $call) (i32.const 7100) (i32.const 2)))";
    let file = code.build(UPPER);
    for (length, enough) in [(1_000, true), (3_500, false)] {
        let storages = Storages::default();
        let mut first = window(std::slice::from_ref(&file), &storages);
        let mut buffer = abc();
        assert_eq!(first.run_command(RUN, &mut buffer), Ok(()));
        let before = buffer.text();
        let job = first.start_job(&buffer);
        job.unwrap_or_else(|| panic!("no job")).run();
        let second = [asking(&[(SET, &long("b", length))])];
        assert_eq!(run(&second, &storages), Ok(()));
        first.finish_jobs(&mut buffer);
        let kept = kept(&storages, UPPER);
        assert!(kept.contains(r#""b":"#));
        assert_eq!(kept.contains(r#""a":"#), enough);
        assert_eq!(buffer.text() == before, !enough);
        let mut problems = first.diagnostics().iter();
        let is_full = |problem: &Problem| {
            matches!(problem, Problem::Job(_, PluginError::Commit(refusal))
                if refusal.status() == Status::LimitExceeded)
        };
        assert_eq!(problems.any(|found| is_full(&found.problem)), !enough);
    }
}

#[test]
fn a_service_that_fails_keeps_nothing_and_its_caller_does() {
    for fails in [false, true] {
        let mut code = providing(A);
        code.service = code.request(SET, r#"{"values":{"by":"service"}}"#)
            + "(i32.store16 (i32.const 7100) (i32.const 0x7d7b))
               (drop (call $output_write (local.get $call) (i32.const 7100) (i32.const 2)))"
            + if fails { "(return (i32.const 1))" } else { "" };
        let service = code.build(A);
        let mut code = Code::default();
        code.command = code.request(SET, r#"{"values":{"by":"caller"}}"#)
            + &ignore(&code.use_service(&format!("{A}.echo")));
        let storages = Storages::default();
        assert_eq!(run(&[service, code.build(UPPER)], &storages), Ok(()));
        assert_eq!(kept(&storages, UPPER), r#"{"by":"caller"}"#);
        let expected = if fails { "{}" } else { r#"{"by":"service"}"# };
        assert_eq!(kept(&storages, A), expected);
    }
}

#[test]
fn a_plugin_can_keep_values_when_it_starts_and_when_it_stops() {
    let mut code = Code::default();
    code.activate = code.request(SET, r#"{"values":{"start":1}}"#);
    code.deactivate = code.request(SET, r#"{"values":{"stop":2}}"#);
    let storages = Storages::default();
    let mut host = window(&[code.build(UPPER)], &storages);
    assert_eq!(kept(&storages, UPPER), r#"{"start":1}"#);
    host.disable(UPPER, &mut Buffer::new());
    assert_eq!(kept(&storages, UPPER), r#"{"start":1,"stop":2}"#);
}

#[test]
fn a_storage_that_cannot_be_read_stays_as_it_is() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let storages = Storages::new(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        Stored::Unreadable
    });
    for request in [(GET, "{}"), (SET, r#"{"values":{"a":1}}"#)] {
        let result = run(&[asking(&[request])], &storages);
        assert!(
            matches!(&result, Err(PluginError::Failed { status, .. })
                if *status == Status::Internal.code()),
            "{result:?}"
        );
    }
    // A plugin that keeps nothing never asks.
    assert_eq!(run(&[provider(A, ""), asking(&[])], &storages), Ok(()));
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    assert!(!storages.is_changed());
}

#[test]
fn wrong_requests_stage_nothing() {
    let deep = |levels: usize| {
        let (open, close) = ("[".repeat(levels), "]".repeat(levels));
        format!(r#"{{"values":{{"good":1,"deep":{open}{close}}}}}"#)
    };
    let key = |length: usize| format!(r#"{{"values":{{"good":1,"{}":1}}}}"#, "k".repeat(length));
    for (kind, input, expected) in [
        (SET, "{}", Status::BadJson),
        (SET, r#"{"values":[]}"#, Status::BadJson),
        (SET, r#"{"values":{},"more":1}"#, Status::BadJson),
        (SET, r#"{"values":{"a":1,"a":2}}"#, Status::BadJson),
        (
            SET,
            r#"{"values":{"good":1,"":1}}"#,
            Status::InvalidArgument,
        ),
        (SET, &key(129), Status::LimitExceeded),
        (SET, &deep(61), Status::LimitExceeded),
        (GET, r#"{"keys":"a"}"#, Status::BadJson),
        (GET, r#"{"key":["a"]}"#, Status::BadJson),
    ] {
        let storages = Storages::default();
        let result = run(&[asking(&[(kind, input)])], &storages);
        assert!(
            matches!(&result, Err(PluginError::Failed { status, .. })
                if *status == expected.code()),
            "{input}: {result:?}"
        );
        assert!(!storages.is_changed());
    }
    for input in [&deep(60), &key(128)] {
        assert_eq!(
            run(&[asking(&[(SET, input)])], &Storages::default()),
            Ok(())
        );
    }
}

#[test]
fn a_text_with_values_reads_as_it_was_written() {
    for text in ["{}", r#"{"\n\"é":"\\","a":{"b":[]},"c":1.50e4}"#] {
        let values = StoredValues::parse(text).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(values.to_string(), text);
        assert_eq!(values.size(), text.len());
    }
    let spaced = StoredValues::parse(" { \"a\" : [ 1 , \"b \\\" c\" ] }\n");
    let spaced = spaced.map(|values| values.to_string());
    assert_eq!(spaced.as_deref(), Ok(r#"{"a":[1,"b \" c"]}"#));
    for text in ["", "[]", r#"{"a":}"#, r#"{"":1}"#, r#"{"a":1,"a":1}"#] {
        assert!(StoredValues::parse(text).is_err(), "{text}");
    }
}

#[test]
fn a_transaction_may_stage_as_many_bytes_as_a_storage_holds() {
    let mut staged = crate::storage::Staged::default();
    assert!(staged.add(r#"{"ab":"hello"}"#).is_ok());
    let size = "ab".len() + r#""hello""#.len();
    let fits = |most: usize| staged.check_size(4_096 + most).is_ok();
    assert_eq!((fits(size), fits(size - 1)), (true, false));
}

#[test]
fn a_storage_is_changed_until_its_values_are_taken() {
    let storages = Storages::default();
    let mut staged = crate::storage::Staged::default();
    assert!(staged.add(r#"{"a":1}"#).is_ok());
    let merged = storages.merge(std::iter::once((UPPER, MESSAGE, &staged)));
    merged.unwrap_or_else(|error| panic!("{error}")).keep();
    assert!(storages.is_changed());
    assert_eq!(storages.take_changed().len(), 1);
    assert!(!storages.is_changed());
}
