//! AC-035: a renderer that draws a document in parts says where they are and
//! draws one at a time (`docs/abi/v1.md`, section 11.15).

use pleat_kernel::Buffer;

use super::events::{Code, host_with, patient, problems, started};
use super::renderers::{BOTH, FIRST, REGISTER, SIZE, failed, input, keep, of_view, open};
use super::surfaces::{TREE, shown, store, update, word, write};
use super::{RUN, abc};
use crate::{
    Answered, JobCall, Limit, Limits, Outline, Part, PartAnswer, PartPlace, PartRender,
    PluginError, PluginHost, Problem, Quarantine, RenderReason, Status, ViewId, ViewMode,
};

const UPPER: &str = "example.upper";
/// Reads the input to 8000 and returns it as the message of an error.
const ECHO: &str = "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
      (i32.const 4000) (i32.const 1000)))
    (drop (call $error_set (local.get $call) (i32.const 8000) (local.get $length)))
    (return (i32.const 1))";
/// Where an answer stands that can be longer than a page.
const LARGE: usize = 65_536;
/// One part of three bytes, which saw the end of the text.
const ABC: &str = r#"{"parts":[{"length":3,"seen":4,"state":null,"defines":{},"uses":[]}]}"#;

/// A plugin whose renderer draws in parts.
fn in_parts(outline: &str, render: &str) -> Code {
    let mut code = Code {
        outline: outline.to_owned(),
        render: keep() + render,
        ..Code::default()
    };
    let input = input("view", BOTH).replace('}', r#","parts":true}"#);
    code.activate = code.request(REGISTER, &input);
    code
}

/// The same, which answers an `outline` with `answer`.
fn answers(answer: &str) -> Code {
    let mut code = in_parts(&write(LARGE, answer.len()), "");
    code.bytes(LARGE, answer.as_bytes());
    code.is_large = true;
    code
}

fn place(offset: usize, state: Option<&str>) -> PartPlace {
    PartPlace {
        offset,
        state: state.map(str::to_owned),
    }
}

/// The question for the parts from the beginning on.
fn whole() -> Outline {
    Outline {
        start: place(0, None),
        bytes: 1_024,
        lines: 16,
        ends: Vec::new(),
    }
}

fn all_of_abc() -> PartRender {
    PartRender {
        start: place(0, None),
        length: 3,
        names: Vec::new(),
    }
}

/// Runs a call to its end and takes the answer.
fn finish(
    host: &mut PluginHost,
    call: Result<JobCall, PluginError>,
    buffer: &mut Buffer,
) -> Answered {
    call.unwrap_or_else(|error| panic!("{error}")).run();
    host.finish_jobs(buffer);
    let mut answers = host.take_answered();
    assert_eq!(answers.len(), 1);
    assert_eq!(host.take_rendered(), []);
    answers.remove(0)
}

fn outline(
    host: &mut PluginHost,
    id: ViewId,
    outline: &Outline,
    buffer: &mut Buffer,
) -> Option<Result<PartAnswer, PluginError>> {
    let call = host.start_outline(id, outline, buffer);
    finish(host, call, buffer).result
}

fn render(
    host: &mut PluginHost,
    id: ViewId,
    part: &PartRender,
    buffer: &mut Buffer,
) -> Option<Result<PartAnswer, PluginError>> {
    let call = host.start_part(id, RenderReason::Update, SIZE, part, buffer);
    finish(host, call, buffer).result
}

/// What the plugin received, from a call that echoes it.
fn received(result: Option<Result<PartAnswer, PluginError>>) -> String {
    match result {
        Some(Err(PluginError::Failed { status: 1, message })) => message,
        other => panic!("{other:?}"),
    }
}

/// The digits of the handle that `key` has in `input`.
fn handle<'a>(input: &'a str, key: &str) -> &'a str {
    let (_, after) = input
        .split_once(&format!("\"{key}\":\""))
        .unwrap_or_default();
    &after[..16]
}

#[test]
fn the_plugin_receives_the_question_as_it_was_asked() {
    let mut host = started(&[in_parts(ECHO, ECHO).build(UPPER)]);
    let mut buffer = Buffer::from_text("abcdef");
    let id = open(&mut host, ViewMode::Split, &mut buffer);
    let asked = Outline {
        start: place(2, Some("a \"b\"")),
        bytes: 9,
        lines: 3,
        ends: vec![place(4, None), place(5, Some("x"))],
    };
    let first = received(outline(&mut host, id, &asked, &mut buffer));
    let (surface, document) = (handle(&first, "surface"), handle(&first, "document"));
    assert_eq!(
        first,
        format!(
            r#"{{"surface":"{surface}","document":"{document}","revision":1,"renderer":"example.upper.view","language":"markdown","start":2,"state":"a \"b\"","bytes":9,"lines":3,"ends":[{{"offset":4,"state":null}},{{"offset":5,"state":"x"}}]}}"#
        )
    );
    let part = PartRender {
        start: place(2, Some("x")),
        length: 3,
        names: vec![("a".to_owned(), "\"b\"".to_owned())],
    };
    // The plugin knows the handle, but was never asked for a tree.
    for reason in ["open", "update"] {
        assert_eq!(
            received(render(&mut host, id, &part, &mut buffer)),
            format!(
                r#"{{"surface":"{surface}","reason":"{reason}","width":320,"height":200,"document":"{document}","revision":1,"renderer":"example.upper.view","mode":"split","language":"markdown","part":{{"start":2,"length":3,"state":"x","names":{{"a":"\"b\""}}}}}}"#
            )
        );
    }
}

#[test]
fn what_a_question_has_too_much_of_is_left_out() {
    let mut code = in_parts("", "");
    // The last bytes of the input.
    let end = "(drop (call $input_read (local.get $call)
          (i32.sub (local.get $length) (i32.const 100)) (i32.const 8000)
          (i32.const 100) (i32.const 1000)))
        (drop (call $error_set (local.get $call) (i32.const 8000) (i32.const 100)))
        (return (i32.const 1))";
    code.outline = end.to_owned();
    code.render = end.to_owned();
    let mut host = started(&[code.build(UPPER)]);
    let mut buffer = Buffer::from_text(&"a".repeat(3_000));
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let asked = Outline {
        ends: (1..=2_000).map(|offset| place(offset, None)).collect(),
        ..whole()
    };
    let text = received(outline(&mut host, id, &asked, &mut buffer));
    assert!(
        text.ends_with(r#"{"offset":1024,"state":null}]}"#),
        "{text}"
    );
    // A state can be six times as long in JSON.
    let state = "\u{1}".repeat(256);
    let asked = Outline {
        ends: (1..=1_024)
            .map(|offset| place(offset, Some(&state)))
            .collect(),
        ..whole()
    };
    let text = received(outline(&mut host, id, &asked, &mut buffer));
    assert!(text.ends_with(r#"\u0001"}]}"#), "{text}");

    // Each name takes 4,000 bytes, so 65 of them fit.
    let value = "v".repeat(4_000 - 9);
    let part = PartRender {
        names: (100..200)
            .map(|name| (format!("{name}"), value.clone()))
            .collect(),
        ..all_of_abc()
    };
    let mut code = in_parts("", "");
    code.render = "(drop (call $input_read (local.get $call)
          (i32.sub (local.get $length) (i32.const 4002)) (i32.const 8000)
          (i32.const 100) (i32.const 1000)))
        (drop (call $error_set (local.get $call) (i32.const 8000) (i32.const 100)))
        (return (i32.const 1))"
        .to_owned();
    let mut host = started(&[code.build(UPPER)]);
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let text = received(render(&mut host, id, &part, &mut buffer));
    assert!(text.contains(r#""164":"v"#), "{text}");
}

#[test]
fn an_outline_has_what_the_plugin_wrote() {
    let answer = r#"{"parts":[{"length":2,"seen":2,"state":"s","defines":{"b":"1","a":"2"},"uses":["c","c"]},{"length":1,"seen":9,"state":null,"defines":{},"uses":[]}]}"#;
    let mut host = started(&[answers(answer).build(UPPER)]);
    let mut buffer = abc();
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let text = |text: &str| text.to_owned();
    let parts = vec![
        Part {
            length: 2,
            seen: 2,
            state: Some(text("s")),
            defines: vec![(text("b"), text("1")), (text("a"), text("2"))],
            uses: vec![text("c"), text("c")],
        },
        Part {
            length: 1,
            seen: 9,
            state: None,
            defines: Vec::new(),
            uses: Vec::new(),
        },
    ];
    let result = outline(&mut host, id, &whole(), &mut buffer);
    assert_eq!(result, Some(Ok(PartAnswer::Outline(parts))));
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn the_golden_answer_is_taken() {
    let golden = include_str!("../../../../docs/abi/golden/outline.json");
    let mut host = started(&[answers(golden).build(UPPER)]);
    let mut buffer = Buffer::from_text(&"a".repeat(50));
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    // The question of `outline-input.json`: the answer stops where it can.
    let asked = Outline {
        start: place(8, None),
        ends: vec![place(13, Some("block")), place(40, None)],
        ..whole()
    };
    match outline(&mut host, id, &asked, &mut buffer) {
        Some(Ok(PartAnswer::Outline(parts))) => {
            assert_eq!(parts.len(), 2);
            assert_eq!(parts[1].uses, ["home", "h\u{e9}llo"]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_wrong_outline_is_refused() {
    let part = |length: &str, seen: &str, state: &str, defines: &str, uses: &str| {
        format!(
            r#"{{"length":{length},"seen":{seen},"state":{state},"defines":{{{defines}}},"uses":[{uses}]}}"#
        )
    };
    let parts = |parts: &[String]| format!(r#"{{"parts":[{}]}}"#, parts.join(","));
    let one = |length, seen| parts(&[part(length, seen, "null", "", "")]);
    let long = |count: usize| format!("\"{}\"", "x".repeat(count));
    let names = |count: usize| {
        let names: Vec<_> = (0..count).map(|name| format!("\"{name}\"")).collect();
        names.join(",")
    };
    let values = |count: usize| {
        let names: Vec<_> = (0..count).map(|name| format!("\"{name}\":\"\"")).collect();
        names.join(",")
    };
    let state = |state: &str| parts(&[part("2", "2", state, "", "")]);
    let defines = |defines: &str| parts(&[part("2", "2", "null", defines, "")]);
    let uses = |uses: &str| parts(&[part("2", "2", "null", "", uses)]);
    let good = one("2", "2");
    let after = |first: &str| {
        let next = part("1", "1", "null", "", "");
        parts(&[part("2", "2", first, "", ""), next])
    };
    let short = part("1", "1", "null", "", "");
    let (json, invalid) = (Some(Status::BadJson), Some(Status::InvalidArgument));
    let limit = Some(Status::LimitExceeded);
    // `ab`, `é` and 1,100 times `c`; a part begins at 2 with the state "k".
    for (answer, status) in [
        (good.clone(), None),
        (one("4", "4"), None),
        (one("1104", "1105"), None),
        (after("null"), invalid),
        (state("\"k\""), None),
        (after("\"k\""), invalid),
        ("{}".to_owned(), json),
        ("[]".to_owned(), json),
        (r#"{"parts":{}}"#.to_owned(), json),
        (r#"{"parts":[1]}"#.to_owned(), json),
        (r#"{"parts":[]}"#.to_owned(), invalid),
        (good.replace("]}", r#"],"more":1}"#), json),
        (good.replace("\"seen\"", "\"saw\""), json),
        (good.replace("\"length\"", "\"size\""), json),
        (good.replace("\"state\"", "\"other\""), json),
        (good.replace("\"uses\"", "\"use\""), json),
        (good.replace("\"defines\"", "\"define\""), json),
        (one("0", "1"), invalid),
        (one("-1", "2"), invalid),
        (one("1.5", "2"), json),
        (one("3", "3"), invalid),
        (one("1105", "1106"), invalid),
        (one("65537", "65537"), limit),
        (one("2", "1"), invalid),
        (one("1104", "1104"), invalid),
        (state("1"), json),
        (state(&long(256)), None),
        (state(&long(257)), limit),
        (defines(&values(256)), None),
        (defines(&values(257)), limit),
        (defines(r#""a":1"#), json),
        (defines(r#""a":"","a":"""#), json),
        (defines(&format!(r#""a":{}"#, long(4_096))), None),
        (defines(&format!(r#""a":{}"#, long(4_097))), limit),
        (defines(&format!("{}:\"\"", long(4_097))), limit),
        (uses(&names(256)), None),
        (uses(&names(257)), limit),
        (uses("1"), json),
        (uses(&long(4_096)), None),
        (uses(&long(4_097)), limit),
        (parts(&vec![short.clone(); 1_025]), limit),
    ] {
        let mut host = started(&[answers(&answer).build(UPPER)]);
        let mut buffer = Buffer::from_text(&format!("ab\u{e9}{}", "c".repeat(1_100)));
        let id = open(&mut host, ViewMode::Preview, &mut buffer);
        let asked = Outline {
            ends: vec![place(2, Some("k"))],
            ..whole()
        };
        let cut = &answer[..answer.len().min(200)];
        match (outline(&mut host, id, &asked, &mut buffer), status) {
            (Some(Ok(PartAnswer::Outline(_))), None) => assert_eq!(host.diagnostics(), []),
            (Some(Err(PluginError::Output(refusal))), Some(status)) => {
                assert_eq!(refusal.status(), status, "{cut}");
                let problem = &problems(&host)[0];
                assert!(matches!(problem, (UPPER, Problem::Render(..))), "{cut}");
            }
            (other, _) => panic!("{cut}: {other:?}"),
        }
    }
    // Two parts do not stop at a place that has another state.
    let mut host = started(&[answers(&after("null")).build(UPPER)]);
    let mut buffer = Buffer::from_text("abcd");
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let asked = Outline {
        ends: vec![place(1, None), place(2, Some("k"))],
        ..whole()
    };
    let result = outline(&mut host, id, &asked, &mut buffer);
    assert!(matches!(result, Some(Ok(_))), "{result:?}");
}

#[test]
fn only_an_empty_document_has_an_empty_part() {
    let empty = ABC
        .replace("\"length\":3", "\"length\":0")
        .replace("\"seen\":4", "\"seen\":1");
    let twice = empty.replace(
        "]}]}",
        r#"]},{"length":0,"seen":1,"state":null,"defines":{},"uses":[]}]}"#,
    );
    for (answer, is_right) in [(empty, true), (twice, false)] {
        let mut host = started(&[answers(&answer).build(UPPER)]);
        let mut buffer = Buffer::from_text("");
        let id = open(&mut host, ViewMode::Preview, &mut buffer);
        let result = outline(&mut host, id, &whole(), &mut buffer);
        let is_taken = matches!(result, Some(Ok(PartAnswer::Outline(_))));
        assert_eq!(is_taken, is_right, "{answer}: {result:?}");
    }
}

/// A plugin that draws "hello" for a part.
fn hello(change: &str) -> Code {
    let length = word("hello").len();
    let render = of_view(TREE, FIRST, 1) + change + &write(TREE, length);
    let mut code = in_parts("", &render);
    code.bytes(TREE, &word("hello"));
    code
}

#[test]
fn a_part_has_a_tree_of_its_own() {
    let mut host = started(&[hello("").build(UPPER)]);
    let mut buffer = abc();
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let result = render(&mut host, id, &all_of_abc(), &mut buffer);
    let tree = shown(Some(0), "hello");
    assert_eq!(result, Some(Ok(PartAnswer::Tree(tree))));
    // The view shows several, so it has none itself.
    assert_eq!(host.views()[0].tree, None);
    assert!(host.views()[0].in_parts);

    for (change, status) in [
        (store(TREE + 24, 99), Status::InvalidArgument),
        (store(TREE + 32, 7), Status::StaleRevision),
        (store(TREE + 16, 99), Status::InvalidArgument),
    ] {
        let mut host = started(&[hello(&change).build(UPPER)]);
        let id = open(&mut host, ViewMode::Preview, &mut buffer);
        match render(&mut host, id, &all_of_abc(), &mut buffer) {
            Some(Err(PluginError::Output(refusal))) => {
                assert_eq!(refusal.status(), status, "{change}");
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_view_in_parts_takes_no_tree_of_the_whole() {
    let length = word("hello").len();
    let mut code = hello("");
    code.command = of_view(TREE, FIRST, 1) + &update(TREE, length);
    let mut host = started(&[code.build(UPPER)]);
    let mut buffer = abc();
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let drawn = render(&mut host, id, &all_of_abc(), &mut buffer);
    assert!(matches!(drawn, Some(Ok(_))), "{drawn:?}");
    let refused = host.run_command(RUN, &mut buffer);
    assert_eq!(refused, Err(failed(Status::Unsupported)));

    // Not in the render of a part either.
    let mut host = started(&[hello(&update(TREE, length)).build(UPPER)]);
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let result = render(&mut host, id, &all_of_abc(), &mut buffer);
    assert_eq!(result, Some(Err(failed(Status::Unsupported))));
}

/// 3,000,000 rounds of some instructions: more than an interactive call may use.
const LONG: &str = "(global.set $status (i32.const 3000000))
    (block $done (loop $again
      (br_if $done (i32.eqz (global.get $status)))
      (global.set $status (i32.sub (global.get $status) (i32.const 1)))
      (br $again)))";

/// Section 8.6: also on another thread, where the application renders.
#[test]
fn a_render_and_an_outline_have_the_fuel_of_the_background() {
    let mut buffer = abc();
    let mut code = answers(ABC);
    code.outline = LONG.to_owned() + &code.outline;
    let mut host = started(&[code.build(UPPER)]);
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let result = outline(&mut host, id, &whole(), &mut buffer);
    assert!(matches!(result, Some(Ok(_))), "{result:?}");

    let mut host = started(&[hello(LONG).build(UPPER)]);
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let result = render(&mut host, id, &all_of_abc(), &mut buffer);
    assert!(matches!(result, Some(Ok(_))), "{result:?}");

    // A renderer that draws the whole document.
    let mut code = hello(LONG);
    code.activate = code.request(REGISTER, &input("view", BOTH));
    let mut host = started(&[code.build(UPPER)]);
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let call = host.start_view(id, RenderReason::Open, SIZE, &buffer);
    call.unwrap_or_else(|error| panic!("{error}")).run();
    host.finish_jobs(&mut buffer);
    assert_eq!(host.take_rendered()[0].result, Some(Ok(())));

    // That fuel ends too.
    let mut code = answers(ABC);
    code.outline = LONG.to_owned() + &code.outline;
    let limits = |_: &str| Limits {
        background_fuel: 1_000_000,
        ..Limits::default()
    };
    let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
    host.start(&mut buffer);
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let result = outline(&mut host, id, &whole(), &mut buffer);
    let limit = Limit::Fuel(1_000_000);
    assert_eq!(result, Some(Err(PluginError::Limit(limit))));
}

#[test]
fn an_answer_for_an_older_text_is_dropped() {
    let mut host = started(&[answers(ABC).build(UPPER)]);
    let mut buffer = abc();
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let call = host.start_outline(id, &whole(), &buffer);
    assert_eq!(buffer.replace(0..0, "x"), Ok(()));
    let answer = finish(&mut host, call, &mut buffer);
    assert_eq!((answer.revision, answer.result), (0, None));
    assert_eq!(host.diagnostics(), []);

    // One that is cancelled, and one that edits the document.
    let call = host.start_outline(id, &whole(), &buffer);
    host.cancel_render(id);
    assert_eq!(finish(&mut host, call, &mut buffer).result, None);
}

#[test]
fn a_question_that_never_ran_was_not_seen() {
    let mut host = patient(&[in_parts(ECHO, ECHO).build(UPPER)]);
    let mut buffer = abc();
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let lose = |host: &mut PluginHost, call: Result<JobCall, PluginError>, buffer: &mut Buffer| {
        drop(call.unwrap_or_else(|error| panic!("{error}")));
        host.finish_jobs(buffer);
        let answers = host.take_answered();
        assert_eq!(answers[0].result, Some(Err(PluginError::Busy)));
    };
    let call = host.start_outline(id, &whole(), &buffer);
    let busy = host.start_outline(id, &whole(), &buffer).err();
    assert_eq!(busy, Some(PluginError::Busy));
    lose(&mut host, call, &mut buffer);
    assert!(!host.views()[0].is_known());
    received(outline(&mut host, id, &whole(), &mut buffer));
    assert!(host.views()[0].is_known());

    // The handle stays, and the next render is the first one still.
    let call = host.start_part(id, RenderReason::Update, SIZE, &all_of_abc(), &buffer);
    lose(&mut host, call, &mut buffer);
    assert!(host.views()[0].is_known());
    let text = received(render(&mut host, id, &all_of_abc(), &mut buffer));
    assert!(text.contains(r#""reason":"open""#), "{text}");
}
