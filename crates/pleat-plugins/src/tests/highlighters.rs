//! R-016: a plugin highlights the text of the document.

use std::fmt::Write as _;

use pleat_kernel::{Buffer, TextStorage as _};
use pleat_plugin_api::request;

use super::events::{Code, TEXTS, grants_but, host_with, patient, problems, started};
use super::{RUN, abc, named_files, trusted};
use crate::call::Mark;
use crate::{
    Highlighter, Highlights, JobCall, Limit, Limits, Mode, PluginError, PluginHost, Policy,
    Problem, Quarantine, Settings, Status, StyledRange,
};

const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const SYNTAX: &str = "example.upper.syntax";
const REGISTER: u32 = 0x0201;
const TEXT: &str = "héllo wörld";

/// Makes the highlight at 14000 one of the document and revision that the
/// highlighter received.
const AIM: &str = "(drop (call $input_read (local.get $call) (i32.const 16)
      (i32.const 14016) (i32.const 16) (i32.const 1000)))";
/// Edits the text with the edit at 128.
const EDIT: &str = "(drop (call $edit (local.get $call)))";

/// Writes `length` bytes of the highlight as output.
fn write(length: usize) -> String {
    format!("(drop (call $output_write (local.get $call) (i32.const 14000) (i32.const {length})))")
}

/// Fills in the highlight at 14000 with these spans.
fn fill(spans: &[(u64, u64, u32)]) -> String {
    let mut code = format!(
        "(i32.store (i32.const 14000) (i32.const 0x544C4850))
         (i32.store (i32.const 14004) (i32.const 1))
         (i32.store (i32.const 14008) (i32.const {}))
         (i32.store (i32.const 14032) (i32.const {}))",
        size(spans.len()),
        spans.len()
    );
    for (index, (start, end, style)) in spans.iter().enumerate() {
        let at = 14_000 + size(index);
        let _ = write!(
            code,
            "(i64.store (i32.const {at}) (i64.const {start}))
             (i64.store (i32.const {}) (i64.const {end}))
             (i32.store (i32.const {}) (i32.const {style}))",
            at + 8,
            at + 16
        );
    }
    code + AIM
}

/// The bytes of a highlight with `count` spans.
const fn size(count: usize) -> usize {
    40 + count * 24
}

fn answer(spans: &[(u64, u64, u32)]) -> String {
    fill(spans) + &write(size(spans.len()))
}

/// A plugin that registers `<id>.syntax` for Rust and TOML with two styles,
/// which runs `highlight`.
fn highlights(highlight: &str) -> Code {
    let mut code = Code {
        highlight: highlight.to_owned(),
        ..Code::default()
    };
    code.activate = register(&mut code, SYNTAX);
    code
}

fn input(id: &str) -> String {
    format!(
        r#"{{"point":"highlighter","id":"{id}","languages":["rust","toml"],"styles":["keyword","string"]}}"#
    )
}

fn register(code: &mut Code, id: &str) -> String {
    code.request(REGISTER, &input(id))
}

/// Asks for the highlights of the whole text as Rust.
fn all(host: &mut PluginHost, buffer: &mut Buffer) -> Result<Highlights, PluginError> {
    let range = 0..buffer.len();
    host.highlight(SYNTAX, "rust", range, buffer)
}

fn refused(result: Result<Highlights, PluginError>) -> Status {
    match result {
        Err(PluginError::Output(refusal)) => refusal.status(),
        other => panic!("{other:?}"),
    }
}

fn styled(range: std::ops::Range<usize>, style: usize) -> StyledRange {
    StyledRange { range, style }
}

fn failed(status: Status) -> PluginError {
    PluginError::Failed {
        status: status.code(),
        message: String::new(),
    }
}

#[test]
fn a_highlighter_answers_with_the_spans_of_a_revision() {
    let syntax = Highlighter {
        id: SYNTAX.to_owned(),
        languages: vec!["rust".to_owned(), "toml".to_owned()],
        styles: vec!["keyword".to_owned(), "string".to_owned()],
    };
    let spans = [(0, 3, 1), (3, 6, 0), (7, 13, 1)];
    let mut host = started(&[highlights(&answer(&spans)).build(UPPER)]);
    assert_eq!(host.highlighters(), [&syntax]);
    // It is no command and no transform.
    assert_eq!((host.commands().len(), host.transforms().len()), (1, 0));
    let mut buffer = Buffer::from_text(TEXT);
    let expected = vec![styled(0..3, 1), styled(3..6, 0), styled(7..13, 1)];
    for revision in 0..2 {
        let highlights = Highlights {
            revision,
            range: 0..buffer.len(),
            spans: expected.clone(),
            ..Highlights::default()
        };
        assert_eq!(all(&mut host, &mut buffer), Ok(highlights));
        assert_eq!(buffer.revision(), revision);
        let first = if revision == 0 { "H" } else { "h" };
        assert_eq!(buffer.replace(0..1, first), Ok(()));
    }
    // They may reach outside the range, as a long comment does.
    let part = host.highlight(SYNTAX, "rust", 4..5, &mut buffer);
    assert_eq!(part.map(|h| h.spans), Ok(expected));
    // No spans is an answer too.
    let mut host = started(&[highlights(&answer(&[])).build(UPPER)]);
    let none = Highlights {
        revision: 2,
        range: 0..buffer.len(),
        ..Highlights::default()
    };
    assert_eq!(all(&mut host, &mut buffer), Ok(none));
    assert_eq!(host.diagnostics(), []);
}

/// It checks its name and the language, reads the text of the range, and
/// answers with the range, in style 1 if its text begins with "w".
#[test]
fn a_highlighter_receives_the_place_and_reads_the_text() {
    let name = u64::from_le_bytes(*b"r.syntax");
    let language = u32::from_le_bytes(*b"rust");
    let code = format!(
        "{}
         (drop (call $input_read (local.get $call) (i32.const 0)
           (i32.const 15000) (i32.const 1000) (i32.const 1000)))
         (if (i64.ne (i64.load (i32.const 15076)) (i64.const {name}))
           (then (return (i32.const 1))))
         (if (i32.ne (i32.load (i32.const 15084)) (i32.const {language}))
           (then (return (i32.const 2))))
         ;; The request begins as a range does.
         (i32.store (i32.const 15000) (i32.const 0x474E5250))
         (i32.store (i32.const 15008) (i32.const 48))
         (if (call $request (local.get $call) (i32.const 0x0101)
               (i32.const 15000) (i32.const 48) (i32.const 1000))
           (then (return (i32.const 3))))
         (drop (call $result_read (local.get $call) (i32.const 64)
           (i32.const 16000) (i32.const 1) (i32.const 1000)))
         (i32.store (i32.const 14056)
           (i32.eq (i32.load8_u (i32.const 16000)) (i32.const 119)))
         (i64.store (i32.const 14040) (i64.load (i32.const 15032)))
         (i64.store (i32.const 14048) (i64.load (i32.const 15040)))
         {}",
        fill(&[(0, 0, 0)]),
        write(size(1))
    );
    let mut host = started(&[highlights(&code).build(UPPER)]);
    let mut buffer = Buffer::from_text(TEXT);
    // The host puts a place that is not in the text at the character before.
    for (range, expected) in [
        (0..6, styled(0..6, 0)),
        (7..13, styled(7..13, 1)),
        (2..3, styled(1..3, 0)),
        (7..99, styled(7..13, 1)),
    ] {
        let result = host.highlight(SYNTAX, "rust", range, &mut buffer);
        assert_eq!(result.map(|h| h.spans), Ok(vec![expected]));
    }
    let toml = host.highlight(SYNTAX, "toml", 0..6, &mut buffer);
    let failed = PluginError::Failed {
        status: 2,
        message: String::new(),
    };
    assert_eq!(toml, Err(failed));
}

/// A line can be longer than what a highlighter is asked about at once: the parts
/// that follow each other have all of it, and none cuts a character.
#[test]
fn a_long_line_comes_in_parts() {
    let code = fill(&[(0, 0, 0)])
        + "(drop (call $input_read (local.get $call) (i32.const 32)
             (i32.const 14040) (i32.const 16) (i32.const 1000)))"
        + &write(size(1));
    let mut host = started(&[highlights(&code).build(UPPER)]);
    // Two bytes for each character after the first one, so a cut falls into one.
    let mut buffer = Buffer::from_text(&format!("a{}", "\u{e9}".repeat(100_000)));
    let mut parts = Vec::new();
    let mut start = 0;
    while start < buffer.len() {
        let result = host.highlight(SYNTAX, "rust", start..buffer.len(), &mut buffer);
        let found = result.unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(found.spans, [styled(found.range.clone(), 0)]);
        assert_eq!(found.range.start, start);
        assert!(buffer.storage().is_char_boundary(found.range.end));
        start = found.range.end;
        parts.push(found.range.len());
    }
    let mut expected = vec![16_384; 13];
    expected[0] = 16_383;
    expected[12] = 3_394;
    assert_eq!(parts, expected);
}

#[test]
fn a_range_outside_the_text_is_empty() {
    // It fails unless the range that it receives is empty.
    let code = "(drop (call $input_read (local.get $call) (i32.const 32)
          (i32.const 15000) (i32.const 16) (i32.const 1000)))
        (if (i64.ne (i64.load (i32.const 15000)) (i64.load (i32.const 15008)))
          (then (return (i32.const 1))))"
        .to_owned();
    let mut host = started(&[highlights(&(code + &answer(&[]))).build(UPPER)]);
    let mut buffer = abc();
    #[expect(clippy::reversed_empty_ranges, reason = "a caller may be wrong")]
    for range in [99..100, 2..1] {
        let result = host.highlight(SYNTAX, "rust", range, &mut buffer);
        assert_eq!(result.map(|h| h.spans), Ok(Vec::new()));
    }
}

#[test]
fn an_output_that_does_not_fit_the_text_gives_no_spans() {
    let store = |at: u32, value: u64| format!("(i64.store (i32.const {at}) (i64.const {value}))");
    let one = |start, end, style| (fill(&[(start, end, style)]), write(size(1)));
    let with = |change: String| (fill(&[(0, 3, 0)]) + &change, write(size(1)));
    for ((code, write), status) in [
        // Nothing, half of it, and twice.
        ((String::new(), String::new()), Status::BadSize),
        ((fill(&[(0, 3, 0)]), write(30)), Status::BadSize),
        (
            (fill(&[(0, 3, 0)]), write(size(1)) + &write(size(1))),
            Status::BadSize,
        ),
        // Another record, as a batch would be.
        (with(store(14_000, 0x0001_5441_4250)), Status::BadMagic),
        (
            with("(i32.store (i32.const 14032) (i32.const 2))".to_owned()),
            Status::BadLength,
        ),
        // A style that it did not register comes before another document,
        // and that one before another revision.
        (one(0, 3, 2), Status::InvalidArgument),
        (
            (
                fill(&[(0, 3, 2)]) + &store(14_016, 99),
                self::write(size(1)),
            ),
            Status::InvalidArgument,
        ),
        (
            with(store(14_016, 99) + &store(14_024, 7)),
            Status::StaleHandle,
        ),
        (with(store(14_024, 7)), Status::StaleRevision),
        // Past the end, and inside "é" on both sides.
        (one(7, 14, 0), Status::InvalidArgument),
        (one(0, 2, 0), Status::InvalidArgument),
        (one(2, 3, 0), Status::InvalidArgument),
        // Its own edit makes its answer stale, whichever revision it names.
        (with(EDIT.to_owned()), Status::StaleRevision),
        (
            with(EDIT.to_owned() + &store(14_024, 2)),
            Status::StaleRevision,
        ),
    ] {
        let mut plugin = highlights("");
        let publish = plugin.publish("example.upper.said", "{}");
        plugin.highlight = format!("{publish} {code} {write}");
        let mut other = Code::default();
        other.activate = other.subscribe("example.upper.said");
        other.event = "unreachable".to_owned();
        let mut host = started(&[plugin.build(UPPER), other.build(A)]);
        let mut buffer = Buffer::from_text(TEXT);
        // It answered, so this is no reason for quarantine.
        for _ in 0..4 {
            assert_eq!(refused(all(&mut host, &mut buffer)), status, "{code}");
        }
        assert_eq!((buffer.text().as_str(), buffer.revision()), (TEXT, 0));
        // The event is dropped too.
        assert_eq!(host.diagnostics(), []);
    }
}

#[test]
fn a_highlighter_that_fails_gives_no_spans() {
    let returns = answer(&[(0, 1, 0)]) + "(return (i32.const -19))";
    let mut host = started(&[highlights(&returns).build(UPPER)]);
    let mut buffer = abc();
    let error = PluginError::Failed {
        status: -19,
        message: String::new(),
    };
    assert_eq!(all(&mut host, &mut buffer), Err(error));

    let traps = answer(&[(0, 1, 0)]) + "unreachable";
    let mut host = started(&[highlights(&traps).build(UPPER)]);
    for _ in 0..3 {
        let result = all(&mut host, &mut buffer);
        assert!(matches!(result, Err(PluginError::Trap(_))), "{result:?}");
    }
    assert_eq!(problems(&host), [(UPPER, &Problem::Quarantined)]);
    assert_eq!(host.highlighters().len(), 0);
    let result = all(&mut host, &mut buffer);
    assert!(
        matches!(result, Err(PluginError::UnknownHighlighter { .. })),
        "{result:?}"
    );
}

/// The spans are in the module, so nearly all the fuel is for the 24,040
/// bytes that the host copies (3,005) and the 1,000 spans it checks (20,000).
#[test]
fn the_spans_cost_fuel() {
    let mut code = highlights("");
    let at = TEXTS + code.used;
    let mut data = String::new();
    let mut byte = |bytes: &[u8]| {
        for byte in bytes {
            let _ = write!(data, "\\{byte:02x}");
        }
    };
    byte(b"PHLT\x01\0\0\0");
    byte(&24_040_u64.to_le_bytes());
    byte(&[0; 16]);
    byte(&1_000_u64.to_le_bytes());
    for index in 0..1_000_u64 {
        byte(&index.to_le_bytes());
        byte(&(index + 1).to_le_bytes());
        byte(&[0; 8]);
    }
    code.used += 24_040;
    let _ = writeln!(code.data, "(data (i32.const {at}) \"{data}\")");
    code.highlight = format!(
        "(drop (call $input_read (local.get $call) (i32.const 16)
           (i32.const {}) (i32.const 16) (i32.const 1000)))
         (drop (call $output_write (local.get $call) (i32.const {at}) (i32.const 24040)))",
        at + 16
    );
    let file = code.build(UPPER);
    let mut buffer = Buffer::from_text(&"a".repeat(1_000));
    // What the plugin used is not there for the host.
    for (fuel, enough) in [(24_000, true), (22_000, false)] {
        let limits = |_: &str| Limits {
            fuel,
            ..Limits::default()
        };
        let files = std::slice::from_ref(&file);
        let mut host = host_with(files, &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        for _ in 0..3 {
            let result = all(&mut host, &mut buffer);
            if enough {
                assert_eq!(result.map(|h| h.spans.len()), Ok(1_000));
            } else {
                assert_eq!(result, Err(PluginError::Limit(Limit::Fuel(fuel))));
            }
        }
        let metrics: Vec<_> = host.metrics().collect();
        let metrics = metrics[0].1;
        assert_eq!(metrics.failed, if enough { 0 } else { 3 });
        let used = metrics.fuel.unwrap_or_default() / 3;
        assert!(if enough {
            (23_005..fuel).contains(&used)
        } else {
            used == fuel
        });
        // It starts anew after each but the last.
        assert_eq!(host.stores_created(), if enough { 1 } else { 3 });
        // It counts, as in a request.
        let quarantined = [(UPPER, &Problem::Quarantined)];
        assert_eq!(problems(&host), quarantined[usize::from(enough)..]);
    }
}

#[test]
fn a_highlighter_needs_to_read_the_document() {
    for (missing, count) in [("document.edit", 1), ("document.read", 0)] {
        let files = [highlights("").build(UPPER)];
        let settings = trusted(&files, |_| Mode::Eager);
        let files = named_files(&files);
        let mut host = PluginHost::new(files, &Policy::Digest, &Quarantine::default(), |id| {
            Settings {
                grants: grants_but(missing),
                ..settings(id)
            }
        });
        host.start(&mut Buffer::default());
        assert_eq!(host.highlighters().len(), count);
        let denied = [(UPPER, &Problem::Start(failed(Status::Denied)))];
        assert_eq!(problems(&host), denied[count..]);
    }
}

#[test]
fn a_highlighter_is_registered_once_and_goes_with_its_plugin() {
    // The name of its command, of its highlighter, and of another plugin.
    for (id, status) in [
        (RUN, Status::InvalidArgument),
        (SYNTAX, Status::InvalidArgument),
        ("example.aaaaa.syntax", Status::BadJson),
    ] {
        let mut code = highlights("");
        code.command = register(&mut code, id);
        let mut host = started(&[code.build(UPPER)]);
        assert_eq!(host.run_command(RUN, &mut abc()), Err(failed(status)));
        assert_eq!(host.highlighters().len(), 1);
    }
    // The name of its transform, and of its service.
    for rest in [
        r#""point":"transform","title":"T""#,
        r#""point":"service","version":"1.0.0""#,
    ] {
        let mut code = highlights("");
        let first = format!(r#"{{"id":"example.upper.new",{rest}}}"#);
        let first = code.request(REGISTER, &first);
        code.activate += &first;
        code.command = register(&mut code, "example.upper.new");
        let mut host = started(&[code.build(UPPER)]);
        let taken = Err(failed(Status::InvalidArgument));
        assert_eq!(host.run_command(RUN, &mut abc()), taken, "{rest}");
        assert_eq!(host.highlighters().len(), 1);
    }
    // Twice in one call: neither stays.
    let mut code = highlights("");
    let new = register(&mut code, "example.upper.new");
    code.command = format!("{new} {new}");
    let mut host = started(&[code.build(UPPER)]);
    assert!(host.run_command(RUN, &mut abc()).is_err());
    assert_eq!(host.highlighters().len(), 1);
    // Nothing else can take its name.
    for rest in [
        r#""point":"command","title":"T""#,
        r#""point":"transform","title":"T""#,
        r#""point":"service","version":"1.0.0""#,
    ] {
        let mut code = highlights("");
        code.command = code.request(REGISTER, &format!(r#"{{"id":"{SYNTAX}",{rest}}}"#));
        let mut host = started(&[code.build(UPPER)]);
        let taken = Err(failed(Status::InvalidArgument));
        assert_eq!(host.run_command(RUN, &mut abc()), taken, "{rest}");
    }
    let mut other = highlights("");
    other.data = other.data.replace(UPPER, A);
    let mut host = started(&[highlights("").build(UPPER), other.build(A)]);
    assert_eq!(host.highlighters().len(), 2);
    host.disable(UPPER, &mut abc());
    let left: Vec<_> = host.highlighters().iter().map(|h| h.id.as_str()).collect();
    assert_eq!(left, ["example.aaaaa.syntax"]);
}

#[test]
fn a_registration_follows_the_document() {
    let new = input("example.upper.new");
    let styles = |count: usize| {
        let styles = vec![r#""a""#; count].join(",");
        new.replace(r#""keyword","string""#, &styles)
    };
    for (input, status) in [
        (new.clone(), None),
        (styles(0), None),
        (styles(256), None),
        (styles(257), Some(Status::LimitExceeded)),
        (new.replace("toml", "To ml"), Some(Status::BadJson)),
        (new.replace(r#""toml""#, "1"), Some(Status::BadJson)),
        (new.replace(r#""string""#, "1"), Some(Status::BadJson)),
        (
            new.replace("\"styles\"", "\"style\""),
            Some(Status::BadJson),
        ),
        (
            new.replace("\"languages\"", "\"langs\""),
            Some(Status::BadJson),
        ),
        (new.replace('{', r#"{"title":"T","#), Some(Status::BadJson)),
    ] {
        let mut code = highlights("");
        code.command = code.request(REGISTER, &input);
        let mut host = started(&[code.build(UPPER)]);
        let expected = status.map_or(Ok(()), |status| Err(failed(status)));
        let count = 1 + usize::from(expected.is_ok());
        assert_eq!(host.run_command(RUN, &mut abc()), expected, "{input}");
        assert_eq!(host.highlighters().len(), count);
    }
}

/// All that a plugin registers takes no more room than one message, also
/// many short names.
#[test]
fn highlighters_count_towards_what_a_plugin_keeps() {
    let limits = |_: &str| Limits {
        message: 4_000,
        ..Limits::default()
    };
    let new = input("example.upper.new");
    let many = |name: &str| vec![name; 80].join(",");
    let long = format!("\"{}\"", "a".repeat(120));
    for (one, more) in [
        (r#""keyword","string""#, many(r#""a""#)),
        (r#""rust","toml""#, many(r#""a""#)),
        (r#""keyword","string""#, vec![long.as_str(); 16].join(",")),
        (r#""rust","toml""#, vec![long.as_str(); 16].join(",")),
    ] {
        let mut code = highlights("");
        let first = new.replace(one, &more);
        let second = code.request(REGISTER, &first.replace("upper.new", "upper.old"));
        let first = code.request(REGISTER, &first);
        let full = Err(failed(Status::LimitExceeded));
        // Both in one call, then one each call.
        let both = format!("{first} {second}");
        let each = format!(
            "(if (i64.eqz (i64.load (i32.const 7000)))
               (then (i64.store (i32.const 7000) (i64.const 1)) {first} (return (i32.const 0))))
             {second}"
        );
        code.command = both;
        let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        assert_eq!(host.run_command(RUN, &mut abc()), full);
        assert_eq!(host.highlighters().len(), 1);
        code.command = each;
        let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
        assert_eq!(host.run_command(RUN, &mut abc()), full);
        assert_eq!(host.highlighters().len(), 2);
    }
}

#[test]
fn an_unknown_highlighter_or_language_starts_nothing() {
    let file = highlights(&answer(&[])).build(UPPER);
    let unknown = |id: &str, language: &str| {
        Err(PluginError::UnknownHighlighter {
            id: id.to_owned(),
            language: language.to_owned(),
        })
    };
    let mut host = super::host(std::slice::from_ref(&file));
    assert_eq!(all(&mut host, &mut abc()), unknown(SYNTAX, "rust"));
    assert_eq!(host.stores_created(), 0);
    let mut host = started(&[file]);
    for (id, language) in [(SYNTAX, "json"), (SYNTAX, ""), (RUN, "rust")] {
        let result = host.highlight(id, language, 0..3, &mut abc());
        assert_eq!(result, unknown(id, language));
    }
}

/// The spans are for the text before the event, and say so.
#[test]
fn an_edit_that_follows_a_highlight_makes_it_old() {
    let mut code = highlights("");
    let publish = code.publish("example.upper.said", "{}");
    code.highlight = answer(&[(0, 3, 0)]) + &publish;
    let mut other = Code::default();
    other.activate = other.subscribe("example.upper.said");
    // Its command keeps the handle of the document for the edit.
    other.command = "(drop (call $input_read (local.get $call) (i32.const 16)
      (i32.const 144) (i32.const 8) (i32.const 1000)))"
        .to_owned();
    other.event = "(return (call $request (local.get $call) (i32.const 0x0102)
      (i32.const 128) (i32.const 65) (i32.const 1000)))"
        .to_owned();
    let mut host = started(&[code.build(UPPER), other.build(A)]);
    let mut buffer = abc();
    assert_eq!(host.run_command("example.aaaaa.run", &mut buffer), Ok(()));
    let old = Highlights {
        revision: 0,
        range: 0..3,
        spans: vec![styled(0..3, 0)],
        ..Highlights::default()
    };
    assert_eq!(all(&mut host, &mut buffer), Ok(old));
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("xbc", 1));
}

#[test]
fn the_message_says_what_is_missing() {
    let error = PluginError::UnknownHighlighter {
        id: SYNTAX.to_owned(),
        language: "json".to_owned(),
    };
    assert_eq!(
        error.to_string(),
        "no plugin has registered the highlighter \"example.upper.syntax\" for \"json\""
    );
}

/// Asks for the highlights of the whole text beside the user, as `tag`.
fn beside(
    host: &mut PluginHost,
    tag: u64,
    is_open: bool,
    buffer: &Buffer,
) -> Result<JobCall, PluginError> {
    host.start_highlight(
        (SYNTAX, "rust"),
        0..buffer.len(),
        tag,
        is_open,
        None,
        buffer,
    )
}

fn begin(
    host: &mut PluginHost,
    tag: u64,
    is_open: bool,
    buffer: &Buffer,
) -> std::thread::JoinHandle<()> {
    let call = beside(host, tag, is_open, buffer);
    let call = call.unwrap_or_else(|error| panic!("{error}"));
    let has_begun = call.has_begun();
    let worker = std::thread::spawn(move || call.run());
    while !has_begun() {
        std::thread::yield_now();
    }
    worker
}

/// The tag and the result of each answer.
type Answers = Vec<(u64, Option<Result<Highlights, PluginError>>)>;

fn answers(host: &mut PluginHost, buffer: &mut Buffer) -> Answers {
    host.finish_jobs(buffer);
    let answers = host.take_highlighted().into_iter();
    answers.map(|answer| (answer.tag, answer.result)).collect()
}

fn alone(code: &Code) -> PluginHost {
    started(&[code.build(UPPER)])
}

#[test]
fn a_highlighter_beside_the_user_gives_the_same_answer() {
    let mut host = alone(&highlights(&answer(&[(0, 1, 0), (1, 3, 1)])));
    let mut buffer = abc();
    let expected = all(&mut host, &mut buffer);
    assert!(expected.is_ok());
    for (tag, is_open) in [(7, true), (8, false)] {
        assert!(begin(&mut host, tag, is_open, &buffer).join().is_ok());
        let expected = vec![(tag, Some(expected.clone()))];
        assert_eq!(answers(&mut host, &mut buffer), expected);
        assert_eq!(answers(&mut host, &mut buffer), []);
    }
    // The text may have changed meanwhile: the revision says so.
    let worker = begin(&mut host, 9, true, &buffer);
    buffer.insert("x");
    assert!(worker.join().is_ok());
    assert_eq!(answers(&mut host, &mut buffer), [(9, Some(expected))]);
    assert_eq!(host.diagnostics(), []);
}

/// Returns when it is cancelled, with that status.
const UNTIL_CANCELLED: &str = "(loop $again
      (br_if $again (i32.eqz (call $is_cancelled (local.get $call)))))
    (return (i32.const -12))";

#[test]
fn a_highlighter_of_no_use_ends_without_an_answer() {
    let mut host = patient(&[highlights(UNTIL_CANCELLED).build(UPPER)]);
    let mut buffer = abc();
    let worker = begin(&mut host, 1, true, &buffer);
    let busy = beside(&mut host, 2, true, &buffer).map(drop);
    assert_eq!(busy, Err(PluginError::Busy));
    // Another one's.
    host.cancel_highlight(2);
    assert_eq!(answers(&mut host, &mut buffer), []);
    host.cancel_highlight(1);
    assert!(worker.join().is_ok());
    assert_eq!(answers(&mut host, &mut buffer), [(1, None)]);

    // A command of the plugin does not wait for it either.
    let worker = begin(&mut host, 3, true, &buffer);
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert!(worker.join().is_ok());
    assert_eq!(answers(&mut host, &mut buffer), [(3, None)]);
    // Nor for one that has not begun.
    let call = beside(&mut host, 4, true, &buffer);
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(answers(&mut host, &mut buffer), [(4, None)]);
    call.unwrap_or_else(|error| panic!("{error}")).run();
    assert_eq!(answers(&mut host, &mut buffer), []);
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn a_highlighter_that_fails_beside_the_user_is_named_once() {
    let mut host = alone(&highlights("(return (i32.const 5))"));
    let mut buffer = abc();
    let error = PluginError::Failed {
        status: 5,
        message: String::new(),
    };
    for tag in 0..3 {
        assert!(begin(&mut host, tag, true, &buffer).join().is_ok());
        let failed = vec![(tag, Some(Err(error.clone())))];
        assert_eq!(answers(&mut host, &mut buffer), failed);
    }
    let problem = Problem::Highlight(SYNTAX.to_owned(), error);
    assert_eq!(problems(&host), [(UPPER, &problem)]);

    // An edit makes its own answer stale, and changes nothing.
    let mut host = alone(&highlights(&format!("{EDIT}{}", answer(&[(0, 1, 0)]))));
    let worker = begin(&mut host, 1, true, &buffer);
    assert!(worker.join().is_ok());
    let failed = answers(&mut host, &mut buffer);
    assert!(matches!(failed[..], [(1, Some(Err(_)))]), "{failed:?}");
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("abc", 0));
}

/// A highlight is asked for at most the bytes whose spans an answer can hold.
#[test]
fn a_highlighter_is_asked_about_as_much_as_its_answer_can_hold() {
    let file = highlights(&answer(&[])).build(UPPER);
    let limits = |_: &str| Limits {
        message: 4_000,
        ..Limits::default()
    };
    let mut host = host_with(&[file], &Quarantine::default(), limits);
    host.start(&mut Buffer::default());
    let mut buffer = Buffer::from_text(&"x".repeat(1_000));
    let found = all(&mut host, &mut buffer).map(|highlights| highlights.range);
    assert_eq!(found, Ok(0..(4_000 - 40) / 24));
}

#[test]
fn a_highlighter_beside_the_user_goes_on_from_a_mark_before_its_part() {
    let mut code = highlights("");
    let resume = code.request(request::HIGHLIGHT_RESUME, "{}");
    code.highlight = resume
        + "(drop (call $result_read (local.get $call) (i32.const 0) (i32.const 8000)
             (i32.const 4000) (i32.const 1000)))
           (drop (call $error_set (local.get $call) (i32.const 8000)
             (i32.load (i32.const 1000))))
           (return (i32.const 1))";
    let mut host = alone(&code);
    let mut buffer = abc();
    let mark = Mark {
        offset: 2,
        seen: 3,
        state: "s".to_owned(),
    };
    for (start, resumed) in [
        (2, r#"{"offset":2,"state":"s"}"#),
        (1, r#"{"offset":0,"state":null}"#),
    ] {
        let mark = Some(mark.clone());
        let asked = host.start_highlight((SYNTAX, "rust"), start..3, 1, true, mark, &buffer);
        asked.unwrap_or_else(|error| panic!("{error}")).run();
        let said = PluginError::Failed {
            status: 1,
            message: resumed.to_owned(),
        };
        assert_eq!(answers(&mut host, &mut buffer), [(1, Some(Err(said)))]);
    }
}

/// Its fuel ends it, so a command waits for it and keeps the instance.
#[test]
fn a_command_waits_for_a_highlighter_that_takes_longer_than_a_job_may() {
    let slow = "(loop $on
          (i64.store (i32.const 7200) (i64.add (i64.load (i32.const 7200)) (i64.const 1)))
          (br_if $on (i64.lt_u (i64.load (i32.const 7200)) (i64.const 30000000))))";
    let mut host = patient(&[highlights(slow).build(UPPER)]);
    let mut buffer = abc();
    let worker = begin(&mut host, 1, true, &buffer);
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert!(worker.join().is_ok());
    assert_eq!(host.stores_created(), 1);
}

#[test]
fn a_highlighter_that_runs_beside_the_user_is_busy() {
    let mut host = alone(&highlights(&answer(&[])));
    let mut buffer = abc();
    let call = host.start_highlight((SYNTAX, "rust"), 0..3, 1, true, None, &buffer);
    let call = call.unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(all(&mut host, &mut buffer), Err(PluginError::Busy));
    call.run();
    assert_eq!(answers(&mut host, &mut buffer).len(), 1);
}
