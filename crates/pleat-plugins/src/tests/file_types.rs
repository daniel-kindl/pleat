//! R-016: a plugin says which language a file has, by its name.

use pleat_kernel::Buffer;

use super::events::{Code, grants, grants_but, host_with, problems, started};
use super::{RUN, abc, named_files, trusted};
use crate::{
    FilePattern, FileType, Limits, Mode, PluginError, PluginHost, Policy, Problem, Quarantine,
    Settings, Status,
};

const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const B: &str = "example.bbbbb";
const REGISTER: u32 = 0x0201;

/// The input that registers the file type `example.upper.<id>`; `rest` has its
/// extensions and names.
fn input(id: &str, language: &str, rest: &str) -> String {
    format!(
        r#"{{"point":"file_type","id":"example.upper.{id}","title":"T","language":"{language}",{rest}}}"#
    )
}

/// A plugin that registers these file types when it starts, each with an
/// identifier, a language and the rest. `triggers` are more of them, each
/// with a comma before it.
fn plugin(id: &str, types: &[(&str, &str, &str)], triggers: &str) -> Vec<u8> {
    let mut code = Code {
        triggers: triggers.to_owned(),
        ..Code::default()
    };
    for (id, language, rest) in types {
        let request = code.request(REGISTER, &input(id, language, rest));
        code.activate += &request;
    }
    code.data = code.data.replace(UPPER, id);
    code.build(id)
}

/// A host with these plugins, all in this mode; the eager ones have started.
fn host(files: &[Vec<u8>], mode: Mode) -> PluginHost {
    let settings = trusted(files, |_| mode);
    let files = named_files(files);
    let quarantine = Quarantine::default();
    let mut host = PluginHost::new(files, &Policy::Digest, &quarantine, |id| Settings {
        grants: grants(),
        ..settings(id)
    });
    host.start(&mut abc());
    host
}

fn language(host: &mut PluginHost, name: &str) -> Option<String> {
    host.language_of(name, &mut abc())
}

fn failed(status: Status) -> PluginError {
    PluginError::Failed {
        status: status.code(),
        message: String::new(),
    }
}

#[test]
fn a_file_type_is_registered_as_it_was_written() {
    let rest = r#""extensions":["MD","d.ts"],"names":["README"]"#;
    let mut host = started(&[plugin(UPPER, &[("file", "markdown", rest)], "")]);
    let expected = FileType {
        id: "example.upper.file".to_owned(),
        title: "T".to_owned(),
        language: "markdown".to_owned(),
        extensions: vec!["MD".to_owned(), "d.ts".to_owned()],
        names: vec!["README".to_owned()],
    };
    assert_eq!(host.file_types(), [&expected]);
    // It is no command.
    assert_eq!(host.commands().len(), 1);
    host.disable(UPPER, &mut abc());
    assert_eq!(host.file_types(), [] as [&FileType; 0]);
    assert_eq!(language(&mut host, "README"), None);
}

#[test]
fn a_name_matches_exactly_and_an_extension_without_ascii_case() {
    let rest = r#""extensions":["md","D.ts","é"],"names":["README",".md.md"]"#;
    let mut host = started(&[plugin(UPPER, &[("file", "x", rest)], "")]);
    for (name, matches) in [
        ("a.md", true),
        ("a.MD", true),
        ("a.b.mD", true),
        // Nothing has to be before the dot.
        (".md", true),
        ("a.d.ts", true),
        ("A.D.TS", true),
        ("a.é", true),
        // Only ASCII letters have no case.
        ("a.É", false),
        ("a.ts", false),
        ("ad.ts", false),
        ("a.md.", false),
        ("a.md ", false),
        ("amd", false),
        ("md", false),
        ("", false),
        (".", false),
        ("README", true),
        ("readme", false),
        ("README.txt", false),
        ("x.README", false),
    ] {
        let expected = matches.then(|| "x".to_owned());
        assert_eq!(language(&mut host, name), expected, "{name:?}");
    }
    assert_eq!(host.diagnostics(), []);
}

/// The rules 2, 3 and 5 of section 11.3, in each order of registration.
#[test]
fn the_nearest_file_type_wins() {
    let name = ("z", "name", r#""names":["a.d.ts"]"#);
    let long = ("y", "long", r#""extensions":["D.TS"]"#);
    let short = ("b", "short", r#""extensions":["ts"]"#);
    let last = ("c", "last", r#""extensions":["ts"]"#);
    // Its long extension counts, not its short one.
    let two = ("a", "two", r#""extensions":["ts","x.d.ts"]"#);
    for mut types in [
        [name, long, short, last, two],
        [two, last, short, long, name],
    ] {
        for _ in 0..types.len() {
            types.rotate_left(1);
            let mut host = started(&[plugin(UPPER, &types, "")]);
            for (file, expected) in [
                ("a.d.ts", "name"),
                ("b.d.ts", "long"),
                ("a.x.d.ts", "two"),
                // The lowest identifier.
                ("a.ts", "two"),
            ] {
                let found = language(&mut host, file);
                assert_eq!(found.as_deref(), Some(expected), "{file} {types:?}");
            }
            // One plugin is no conflict.
            assert_eq!(host.diagnostics(), []);
        }
    }
}

#[test]
fn two_plugins_for_one_file_give_one_answer_and_a_diagnostic() {
    // The lower plugin has the higher contribution.
    let a = |rest| plugin(A, &[("z", "first", rest)], "");
    let b = |rest| plugin(B, &[("a", "second", rest)], "");
    let extension = FilePattern::Extension("d.ts".to_owned());
    let name = FilePattern::Name("Makefile".to_owned());
    for (one, other, files, pattern) in [
        (
            r#""extensions":["D.ts"]"#,
            r#""extensions":["d.TS"]"#,
            ["a.d.ts", "b.D.TS"],
            extension,
        ),
        (
            r#""names":["Makefile"]"#,
            r#""names":["Makefile"]"#,
            ["Makefile"; 2],
            name,
        ),
    ] {
        let problem = Problem::FileType {
            id: "example.bbbbb.a".to_owned(),
            pattern,
            used: "example.aaaaa.z".to_owned(),
        };
        for plugins in [[a(one), b(other)], [b(other), a(one)]] {
            let mut host = started(&plugins);
            // Said once, however many such files open.
            for file in files {
                let found = language(&mut host, file);
                assert_eq!(found.as_deref(), Some("first"), "{file}");
            }
            assert_eq!(problems(&host), [(B, &problem)]);
        }
    }
    // Rule 2 or 3 decides, so there is no conflict.
    for (one, other) in [
        (r#""extensions":["ts"]"#, r#""extensions":["d.ts"]"#),
        (r#""extensions":["d.ts"]"#, r#""names":["a.d.ts"]"#),
    ] {
        let mut host = started(&[a(one), b(other)]);
        let found = language(&mut host, "a.d.ts");
        assert_eq!(found.as_deref(), Some("second"));
        assert_eq!(host.diagnostics(), []);
    }
}

/// As `markdown` and `syntax-highlight`, which both know Markdown files.
#[test]
fn two_plugins_that_agree_on_the_language_of_a_file_are_no_conflict() {
    let markdown = |id| plugin(id, &[("file", "markdown", r#""extensions":["md"]"#)], "");
    let mut host = started(&[markdown(A), markdown(B)]);
    let found = language(&mut host, "a.md");
    assert_eq!(found.as_deref(), Some("markdown"));
    assert_eq!(host.diagnostics(), []);
    // Of two types of the other plugin, the first one counts: alone, it would
    // give the file its language.
    let problem = Problem::FileType {
        id: "example.bbbbb.a".to_owned(),
        pattern: FilePattern::Extension("md".to_owned()),
        used: "example.aaaaa.file".to_owned(),
    };
    for (first, second, expected) in [
        ("markdown", "text", vec![]),
        ("text", "markdown", vec![(B, &problem)]),
    ] {
        let types = [("a", first), ("b", second)]
            .map(|(id, language)| (id, language, r#""extensions":["md"]"#));
        let mut host = started(&[markdown(A), plugin(B, &types, "")]);
        let found = language(&mut host, "a.md");
        assert_eq!(found.as_deref(), Some("markdown"));
        assert_eq!(problems(&host), expected);
    }
}

#[test]
fn a_conflict_says_which_file_type_is_used() {
    for (pattern, files) in [
        (FilePattern::Extension("d.ts".to_owned()), "*.d.ts"),
        (FilePattern::Name("Makefile".to_owned()), "Makefile"),
    ] {
        let problem = Problem::FileType {
            id: "example.bbbbb.a".to_owned(),
            pattern,
            used: "example.aaaaa.z".to_owned(),
        };
        let text = format!(
            "Pleat does not use its file type \"example.bbbbb.a\" for {files:?}: \
             \"example.aaaaa.z\" of another plugin is for the same files"
        );
        assert_eq!(problem.to_string(), text);
    }
}

#[test]
fn a_lazy_plugin_gives_the_same_language_as_an_eager_one() {
    let long = (
        A,
        [("file", "long", r#""extensions":["d.ts"]"#)],
        r#", "on_extension:d.ts""#,
    );
    let short = (
        B,
        [("file", "short", r#""extensions":["ts"]"#)],
        r#", "on_extension:TS""#,
    );
    let plugins = [long, short].map(|(id, types, triggers)| plugin(id, &types, triggers));
    for (name, expected, starts) in [
        ("a.D.TS", Some("long"), 2),
        ("a.ts", Some("short"), 1),
        ("d.ts", Some("short"), 1),
        ("ts", None, 0),
        ("a.tsx", None, 0),
        ("a.ts.x", None, 0),
    ] {
        for mode in [Mode::Eager, Mode::Lazy] {
            let mut host = host(&plugins, mode);
            let found = language(&mut host, name);
            assert_eq!(found.as_deref(), expected, "{name} {mode:?}");
            let starts = if mode == Mode::Lazy { starts } else { 2 };
            assert_eq!(host.stores_created(), starts, "{name} {mode:?}");
            assert_eq!(host.diagnostics(), [], "{name} {mode:?}");
        }
    }
}

#[test]
fn a_lazy_plugin_that_does_not_start_stops_no_other() {
    let mut broken = Code {
        activate: "unreachable".to_owned(),
        ..Code::default()
    };
    broken.triggers = r#", "on_extension:ts""#.to_owned();
    let good = plugin(
        B,
        &[("file", "good", r#""extensions":["ts"]"#)],
        r#", "on_extension:ts""#,
    );
    let mut host = host(&[broken.build(A), good], Mode::Lazy);
    assert_eq!(language(&mut host, "a.ts").as_deref(), Some("good"));
    let found = problems(&host);
    assert!(
        matches!(found[..], [(A, Problem::Start(PluginError::Trap(_)))]),
        "{found:?}"
    );
}

#[test]
fn a_file_type_needs_to_read_the_document() {
    let files = [plugin(
        UPPER,
        &[("file", "x", r#""extensions":["ts"]"#)],
        "",
    )];
    for (missing, count) in [("document.edit", 1), ("document.read", 0)] {
        let settings = trusted(&files, |_| Mode::Eager);
        let files = named_files(&files);
        let mut host = PluginHost::new(files, &Policy::Digest, &Quarantine::default(), |id| {
            Settings {
                grants: grants_but(missing),
                ..settings(id)
            }
        });
        host.start(&mut Buffer::default());
        assert_eq!(host.file_types().len(), count);
        let denied = [(UPPER, &Problem::Start(failed(Status::Denied)))];
        assert_eq!(problems(&host), denied[count..]);
    }
}

#[test]
fn a_registration_of_a_file_type_follows_the_document() {
    let list = |count: usize| vec![r#""a""#; count].join(",");
    let extension = |text: &str| input("new", "x", &format!(r#""extensions":["ok","{text}"]"#));
    let name = |text: &str| input("new", "x", &format!(r#""names":["ok","{text}"]"#));
    let good = extension("ts");
    let long = "a".repeat(128);
    let limit = Some(Status::LimitExceeded);
    let invalid = Some(Status::InvalidArgument);
    let json = Some(Status::BadJson);
    let mut cases = vec![
        (good.clone(), None),
        (name(".ok."), None),
        (name(" "), None),
        (input("new", "x", r#""extensions":[],"names":["a"]"#), None),
        (input("new", "x", r#""extensions":[]"#), invalid),
        (input("new", "x", r#""extensions":[],"names":[]"#), invalid),
        (
            good.replace(r#""extensions":["ok","ts"]"#, r#""names":[]"#),
            invalid,
        ),
        (good.replace(r#","extensions":["ok","ts"]"#, ""), invalid),
        (extension(".ts"), invalid),
        (extension("ts."), invalid),
        (extension("."), invalid),
        (extension("d..ts"), None),
        (good.replace("\"ts\"", "1"), json),
        (good.replace("[\"ok\",\"ts\"]", "\"ts\""), json),
        (good.replace("\"title\"", "\"name\""), json),
        (good.replace("\"x\"", "\"X\""), json),
        (good.replace("\"language\"", "\"languages\""), json),
        (good.replace("\"extensions\"", "\"extension\""), json),
        (good.replace("upper.new", "other.new"), json),
        (good.replace("upper.new", "upper.file"), invalid),
        (good.replace("upper.new", "upper.run"), invalid),
    ];
    for key in ["extensions", "names"] {
        let many = |count| input("new", "x", &format!(r#""{key}":[{}]"#, list(count)));
        cases.extend([(many(256), None), (many(257), limit)]);
    }
    for of in [&extension as &dyn Fn(&str) -> String, &name] {
        cases.extend([
            (of(&long), None),
            (of(&format!("{long}a")), limit),
            // 128 characters, but 129 bytes.
            (of(&format!("{}é", &long[1..])), limit),
            (of(""), invalid),
            (of("a/b"), invalid),
            (of("a\\\\b"), invalid),
            // Refused by the general rules for strings (11.1).
            (of("a\\u0000"), json),
        ]);
    }
    for (input, status) in cases {
        let types = [("file", "x", r#""extensions":["old"]"#)];
        let mut code = Code::default();
        let (id, language, rest) = types[0];
        code.activate = code.request(REGISTER, &self::input(id, language, rest));
        code.command = code.request(REGISTER, &input);
        let mut host = started(&[code.build(UPPER)]);
        let expected = status.map_or(Ok(()), |status| Err(failed(status)));
        let count = 1 + usize::from(expected.is_ok());
        assert_eq!(host.run_command(RUN, &mut abc()), expected, "{input}");
        assert_eq!(host.file_types().len(), count, "{input}");
    }
}

/// Nothing else can take its name, in the same call or a later one.
#[test]
fn the_name_of_a_file_type_is_taken_once() {
    for rest in [
        r#""point":"command","title":"T""#,
        r#""point":"highlighter","languages":[],"styles":[]"#,
        r#""point":"service","version":"1.0.0""#,
    ] {
        let taken = format!(r#"{{"id":"example.upper.file",{rest}}}"#);
        for later in [false, true] {
            let mut code = Code::default();
            let first = code.request(REGISTER, &input("file", "x", r#""extensions":["ts"]"#));
            let second = code.request(REGISTER, &taken);
            if later {
                code.activate = first;
                code.command = second;
            } else {
                code.command = first + &second;
            }
            let mut host = started(&[code.build(UPPER)]);
            let result = host.run_command(RUN, &mut abc());
            assert_eq!(result, Err(failed(Status::InvalidArgument)), "{rest}");
            assert_eq!(host.file_types().len(), usize::from(later), "{rest}");
        }
    }
}

/// All that a plugin registers takes no more room than one message, also
/// many short extensions.
#[test]
fn file_types_count_towards_what_a_plugin_keeps() {
    let limits = |_: &str| Limits {
        message: 4_000,
        ..Limits::default()
    };
    let many = vec![r#""a""#; 80].join(",");
    for key in ["extensions", "names"] {
        let rest = format!(r#""{key}":[{many}]"#);
        let mut code = Code::default();
        code.activate = code.request(REGISTER, &input("one", "x", &rest));
        code.command = code.request(REGISTER, &input("two", "x", &rest));
        let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        let full = Err(failed(Status::LimitExceeded));
        assert_eq!(host.run_command(RUN, &mut abc()), full, "{key}");
        assert_eq!(host.file_types().len(), 1, "{key}");
    }
}
