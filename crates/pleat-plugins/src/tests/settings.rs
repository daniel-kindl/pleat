//! R-026: a plugin reads the settings of its own file, and no others.

use std::sync::Arc;

use super::abc;
use super::events::{Code, host_with, started};
use super::services::SAY;
use crate::{Limits, PluginError, PluginHost, Quarantine, Status, Values};

const A: &str = "example.aaaaa";
const B: &str = "example.bbbbb";
const GET: u32 = 0x0202;

/// The plugin `id`, whose command says what `settings_get` answers to `input`.
fn asking(id: &str, input: &str) -> Vec<u8> {
    let mut code = Code::default();
    code.command = code.request(GET, input) + SAY;
    code.build(id)
}

fn values(entries: &[(&str, &str)]) -> Arc<Values> {
    let entries = entries.iter();
    Arc::new(
        entries
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect(),
    )
}

/// The message that the command of `id` fails with.
fn said(host: &mut PluginHost, id: &str) -> (i32, String) {
    match host.run_command(&format!("{id}.run"), &mut abc()) {
        Err(PluginError::Failed { status, message }) => (status, message),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_plugin_gets_its_own_settings_from_the_next_call() {
    let mut host = started(&[asking(A, "{}"), asking(B, "{}")]);
    let nothing = r#"{"values":{}}"#;
    assert_eq!(said(&mut host, A).1, nothing);
    let own = values(&[("a \"b\"", "1.50"), ("list", r#"[{"c":null}]"#)]);
    let give = |host: &mut PluginHost, own: &Arc<Values>| {
        host.set_values(|id| {
            if id == A {
                Arc::clone(own)
            } else {
                Arc::default()
            }
        });
    };
    give(&mut host, &own);
    assert_eq!(
        said(&mut host, A).1,
        r#"{"values":{"a \"b\"":1.50,"list":[{"c":null}]}}"#
    );
    assert_eq!(said(&mut host, B).1, nothing);
    give(&mut host, &values(&[("list", "true")]));
    assert_eq!(said(&mut host, A).1, r#"{"values":{"list":true}}"#);
}

#[test]
fn a_plugin_can_name_the_keys() {
    let all = values(&[("a", "1"), ("b", "2"), ("c", "3")]);
    for (input, expected) in [
        (
            r#"{"keys":["c","none","a","c"]}"#,
            r#"{"values":{"a":1,"c":3}}"#,
        ),
        (r#"{"keys":[]}"#, r#"{"values":{}}"#),
    ] {
        let mut host = started(&[asking(A, input)]);
        host.set_values(|_| Arc::clone(&all));
        assert_eq!(said(&mut host, A).1, expected, "{input}");
    }
    for input in [r#"{"keys":"a"}"#, r#"{"keys":[1]}"#, r#"{"key":["a"]}"#] {
        let mut host = started(&[asking(A, input)]);
        host.set_values(|_| Arc::clone(&all));
        assert_eq!(said(&mut host, A).0, Status::BadJson.code(), "{input}");
    }
}

#[test]
fn an_answer_that_is_too_long_is_refused_and_the_plugin_goes_on() {
    let long = format!("\"{}\"", "x".repeat(3_000));
    let values = values(&[("long", &long), ("short", "1")]);
    for (input, status) in [
        ("{}", Status::LimitExceeded.code()),
        (r#"{"keys":["short"]}"#, 1),
    ] {
        let files = [asking(A, input)];
        let limits = Limits {
            message: 2_000,
            ..Limits::default()
        };
        let mut host = host_with(&files, &Quarantine::default(), |_| limits);
        host.start(&mut abc());
        host.set_values(|_| Arc::clone(&values));
        for _ in 0..2 {
            assert_eq!(said(&mut host, A).0, status, "{input}");
        }
    }
}
