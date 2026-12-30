//! Fails on a text for the user that stands outside the table (R-039a), and on
//! one of the table that nothing uses.
//!
//! It reads the tokens of each source file of the crates, so it also sees what
//! is inside of a macro. A literal is a text for the user when a word in it
//! begins with a capital letter or when it has a space between words, and each
//! word that an expression gives an element as its child. The rest names
//! something: an identifier, a key, a file, a variable like `PLEAT_LOGS`. So one
//! word in small letters that reaches the window another way is not found.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};

/// The crates whose texts are in the table: the folder of each, seen from the
/// folder `crates`, and its part of the table. A crate whose texts are all
/// names has no part.
const CRATES: &[(&str, Option<&str>)] = &[
    ("pleat", Some("shell")),
    ("pleat-config", Some("config")),
    ("pleat-files", Some("files")),
    ("pleat-images", Some("images")),
    ("pleat-instance", Some("instance")),
    ("pleat-kernel", Some("kernel")),
    ("pleat-native", Some("native")),
    ("pleat-os", Some("os")),
    ("pleat-plugin-api", Some("plugin_api")),
    ("pleat-plugin-sdk", Some("plugin_sdk")),
    ("pleat-plugins", Some("plugins")),
    ("pleat-workers", None),
    ("../plugins/file-explorer", Some("file_explorer")),
    ("../plugins/markdown", Some("markdown")),
    ("../plugins/search", Some("search")),
    ("../plugins/syntax-highlight", None),
    ("../plugins/workspace", Some("workspace")),
];

/// The other members of the workspace, which have no text for a user, each with
/// the reason.
const WITHOUT_TEXTS: &[(&str, &str)] = &[
    ("pleat-bench", "the benchmark, a tool of a developer"),
    (
        "pleat-fixtures",
        "writes the files that tests and benchmarks read",
    ),
    (
        "pleat-instrument",
        "the events of the benchmark: its messages are about variables that only the benchmark sets",
    ),
    (
        "pleat-kernel-bench",
        "the instruction benchmarks of the kernel",
    ),
    (
        "pleat-logs",
        "the log and the report of a crash, which a developer reads",
    ),
    (
        "pleat-package",
        "writes files of the archive when it is built, and does not run in Pleat",
    ),
    ("pleat-strings", "the table itself"),
];

/// Literals that stay where they are, each with its file. All of one file have
/// one reason.
const KEPT: &[(&str, &str)] = &[
    // The injection of keys, which only the benchmark uses (plan increment 4d).
    (
        "pleat-os/src/lib.rs",
        "OS-level key injection needs Linux or Windows",
    ),
    ("pleat-os/src/linux.rs", "/dev/uinput: {error}"),
    ("pleat-os/src/linux.rs", "/dev/uinput {name}: {}"),
    (
        "pleat-os/src/linux.rs",
        "the monotonic clock cannot be read",
    ),
    (
        "pleat-os/src/windows.rs",
        "the performance counter cannot be read",
    ),
    (
        "pleat-os/src/windows.rs",
        "SendInput took {sent} of {count} events: {}",
    ),
    // Paths and security descriptors, in the form that Windows takes.
    ("pleat-os/src/windows.rs", r"\\?\UNC\"),
    ("pleat-os/src/windows.rs", r"\\.\pipe\{name}"),
    ("pleat-os/src/windows.rs", "D:P(A;;FA;;;OW)(A;;FA;;;SY)"),
    ("pleat-os/src/windows.rs", "O:{user}D:P(A;;GA;;;{user})"),
    // The mark that begins a block of HTML in Markdown.
    ("../plugins/markdown/src/state.rs", "<![CDATA["),
    // The lines of the release manifest, a TOML file that Pleat also reads.
    ("pleat-plugins/src/release.rs", r"format = {FORMAT}\n"),
    ("pleat-plugins/src/release.rs", "version = {}"),
    ("pleat-plugins/src/release.rs", "commit = {}"),
    ("pleat-plugins/src/release.rs", "system = {}"),
    (
        "pleat-plugins/src/release.rs",
        r#"\n[[files]]\npath = {}\nsha256 = \"{digest}\"\n"#,
    ),
];

/// What has no text for the user: the smoke driver, the benchmark, the messages
/// of the log and what they call an error.
const LEFT_OUT: &[&str] = &[
    "pleat-plugins/src/log_name.rs",
    "pleat/src/bench.rs",
    "pleat/src/editor/probe.rs",
    "pleat/src/log.rs",
    "pleat/src/smoke.rs",
    "pleat/src/smoke/",
    "pleat/src/synthetic.rs",
];

/// What is the same in each language: encodings, fonts and programming
/// languages, a part of a file of Pleat and of one of Linux, and words that
/// code is compared with.
const NAMES: &[&str] = &[
    "UTF-8",
    "UTF-16LE",
    "UTF-16BE",
    "Windows-1252",
    "GB18030",
    "EUC-KR",
    "Arial",
    "IBM Plex Sans",
    "Lilex",
    "Helvetica",
    "Segoe UI",
    "Ubuntu",
    "Adwaita Sans",
    "Noto Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "Cantarell",
    "Times New Roman",
    "Noto Serif",
    "DejaVu Serif",
    "Liberation Serif",
    "Courier New",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Cascadia Mono",
    "Consolas",
    "Adwaita Mono",
    "Ubuntu Mono",
    "Hack",
    "Menlo",
    "{MAGIC}\\npath {path}\\nencoding {}\\nbom {}\\n",
    "VmRSS:",
    " kB",
    // The names of the languages that the bundled plugins read.
    "Rust",
    "Markdown",
    "TOML",
    "JSON",
    // A keyword of Rust, which the highlighter looks for.
    "Self",
    // How `regex-automata` begins the line with its message, which the search
    // cuts off.
    "error: ",
];

/// Fields of a struct that only a test reads: what the reference says about a
/// setting.
const FIELDS: &[&str] = &["meaning", "values"];

/// Macros that write for a developer: to standard error or to the end of a
/// broken program.
const MACROS: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "eprintln",
    "panic",
    "unreachable",
];

/// Functions that take a text for a developer or a name that only the code uses,
/// with the module or the type that has them.
const FUNCTIONS: &[(&str, &str)] = &[
    ("KeyBinding", "new"),
    ("log", "error"),
    ("log", "keep"),
    ("log", "warning"),
    ("log", "info"),
    ("smoke", "note"),
];

/// How a line on standard error begins when it does not go through a macro.
const PREFIXES: &[&str] = &["pleat: ", "smoke: "];

/// A literal, and the line that it begins on.
type Found = (usize, String);

/// The texts for the user in `source`.
fn texts(source: &str) -> Result<Vec<Found>, String> {
    let tokens: TokenStream = source.parse().map_err(|error| format!("{error}"))?;
    let mut found = Vec::new();
    look(tokens, false, &mut found);
    Ok(found)
}

/// Notes the texts of `tokens`, which are what an element takes as its child if
/// `is_child`.
fn look(tokens: TokenStream, is_child: bool, found: &mut Vec<Found>) {
    let tokens = shipped(tokens);
    for (at, token) in tokens.iter().enumerate() {
        let before = &tokens[..at];
        match token {
            TokenTree::Group(group) if !is_for_developers(before, group) => {
                look(group.stream(), is_in_child(before, is_child), found);
            }
            TokenTree::Literal(literal) if !is_for_a_test(before) => {
                let text = content(&literal.to_string());
                let is_text = |text: &String| {
                    is_text(text) || is_child && plain(text).contains(char::is_alphabetic)
                };
                if let Some(text) = text.filter(is_text) {
                    found.push((literal.span().start().line, text));
                }
            }
            _ => {}
        }
    }
}

/// The tokens without the attributes, so also without the comments for the
/// documentation, and without the items that are only for tests. The groups in
/// them are as they were.
fn shipped(tokens: TokenStream) -> Vec<TokenTree> {
    let tokens: Vec<_> = tokens.into_iter().collect();
    let mut kept = Vec::new();
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        if let Some(attribute) = attribute(&tokens, at) {
            at += 2;
            if is_for_tests(attribute) {
                at = after_item(&tokens, at);
            }
            continue;
        }
        kept.push(token.clone());
        at += 1;
    }
    kept
}

/// The brackets of the attribute that begins at `at`: `#[..]`, and a comment
/// for the documentation is one too.
fn attribute(tokens: &[TokenTree], at: usize) -> Option<&Group> {
    let is_brackets = |group: &&Group| group.delimiter() == Delimiter::Bracket;
    match (&tokens[at], tokens.get(at + 1)?) {
        (TokenTree::Punct(hash), TokenTree::Group(group)) if hash.as_char() == '#' => {
            Some(group).filter(is_brackets)
        }
        // `#![..]`: the brackets have no text for the user either way.
        (TokenTree::Punct(mark), TokenTree::Group(group))
            if mark.as_char() == '!' && at > 0 && is_punct(&tokens[at - 1], '#') =>
        {
            Some(group).filter(is_brackets)
        }
        _ => None,
    }
}

fn is_punct(token: &TokenTree, character: char) -> bool {
    matches!(token, TokenTree::Punct(punct) if punct.as_char() == character)
}

fn is_for_tests(attribute: &Group) -> bool {
    let text: String = attribute.stream().to_string();
    text.split_whitespace().collect::<String>() == "cfg(test)"
}

/// The place after the item at `at`: it ends with a semicolon or with braces.
fn after_item(tokens: &[TokenTree], at: usize) -> usize {
    let is_end = |token: &TokenTree| match token {
        TokenTree::Group(group) => group.delimiter() == Delimiter::Brace,
        token => is_punct(token, ';'),
    };
    let length = tokens[at..].iter().position(is_end);
    length.map_or(tokens.len(), |length| at + length + 1)
}

/// Whether `group` has the arguments of a call that writes for a developer;
/// `before` is what stands before it.
fn is_for_developers(before: &[TokenTree], group: &Group) -> bool {
    if group.delimiter() != Delimiter::Parenthesis {
        return false;
    }
    let name = |token: &TokenTree| match token {
        TokenTree::Ident(name) => Some(name.to_string()),
        _ => None,
    };
    match before {
        [.., called, mark] if is_punct(mark, '!') => {
            name(called).is_some_and(|name| MACROS.contains(&name.as_str()))
        }
        [.., module, first, second, called] if is_punct(first, ':') && is_punct(second, ':') => {
            let (Some(module), Some(called)) = (name(module), name(called)) else {
                return false;
            };
            FUNCTIONS.contains(&(module.as_str(), called.as_str()))
        }
        before => is_method(before, "key_context") || is_method(before, "debug_struct"),
    }
}

/// Whether the literal after `before` is the value of one of [`FIELDS`].
fn is_for_a_test(before: &[TokenTree]) -> bool {
    matches!(before, [.., TokenTree::Ident(field), colon]
        if is_punct(colon, ':') && FIELDS.iter().any(|name| field == name))
}

/// Whether the group after `before` gives a child its text: it is the argument of
/// `.child(..)`, or it stands in one and does not name the element.
fn is_in_child(before: &[TokenTree], is_child: bool) -> bool {
    is_method(before, "child") || is_child && !is_method(before, "id")
}

/// Whether `before` ends with `.method`.
fn is_method(before: &[TokenTree], method: &str) -> bool {
    matches!(before, [.., dot, TokenTree::Ident(name)] if is_punct(dot, '.') && name == method)
}

/// What stands between the quotes of a string literal; None for a number, a
/// character and bytes.
fn content(literal: &str) -> Option<String> {
    let start = literal.find('"')?;
    let marks = &literal[..start];
    let is_string = marks.is_empty() || marks.starts_with('r') && !marks.contains('b');
    let end = literal.rfind('"')?;
    (is_string && end > start).then(|| literal[start + 1..end].to_owned())
}

fn is_text(literal: &str) -> bool {
    let has_prefix = PREFIXES.iter().any(|prefix| literal.starts_with(prefix));
    if has_prefix || is_json(literal) || NAMES.contains(&literal) {
        return false;
    }
    let mut words = 0;
    for word in plain(literal).split_whitespace() {
        if word.starts_with('.') && word.len() > 1 {
            // The ending of a file: `{name}.toml`.
            continue;
        }
        let mut letters = word.chars().filter(|c| c.is_alphabetic());
        let is_capitalized = letters.next().is_some_and(char::is_uppercase);
        // `OK` is a text, `PLEAT_LOGS` a variable and `F` a key.
        let has_letters = word.chars().any(char::is_alphabetic);
        if is_capitalized && letters.next().is_some() && !word.contains('_') {
            return true;
        }
        words += usize::from(has_letters);
    }
    // `{name} is off` has one value and two words: the space tells.
    words > 1
        || words == 1 && literal.trim() != literal
        || words == 1 && literal.contains('{') && literal.contains(' ')
}

/// Whether `literal` is JSON for a plugin, which begins with a fixed key: a text
/// for the user does not.
fn is_json(literal: &str) -> bool {
    let key = literal.trim_start_matches('{').strip_prefix('"');
    key.and_then(|key| key.split_once('"'))
        .is_some_and(|(key, rest)| !key.contains([' ', '{']) && rest.starts_with(':'))
}

/// The literal without its values and its escapes: `{name:?} is\n off`.
fn plain(literal: &str) -> String {
    let mut plain = String::new();
    let mut characters = literal.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\\' => {
                let escape = characters.next();
                if escape == Some('u') || escape == Some('x') {
                    characters
                        .by_ref()
                        .find(|c| !c.is_ascii_hexdigit() && *c != '{');
                }
                plain.push(' ');
            }
            '{' if characters.next_if_eq(&'{').is_none() => {
                characters.by_ref().find(|c| *c == '}');
                plain.push(' ');
            }
            _ => plain.push(character),
        }
    }
    plain
}

/// Notes the sources in `folder` that are no tests.
fn sources(folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.file_stem().is_some_and(|name| name == "tests") {
            continue;
        }
        if path.is_dir() {
            sources(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// The sources of [`CRATES`], each with its name and its text.
fn all_sources() -> Result<Vec<(String, String)>, String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for (name, _) in CRATES {
        let folder = crates.join(name).join("src");
        sources(&folder, &mut files).map_err(|error| format!("{name}: {error}"))?;
    }
    files.sort();
    let read = files.into_iter().map(|file| {
        let name = file.strip_prefix(&crates).unwrap_or(&file);
        let name = name.to_string_lossy().replace('\\', "/");
        let text = fs::read_to_string(&file).map_err(|error| format!("{name}: {error}"))?;
        Ok((name, text))
    });
    read.collect()
}

#[test]
fn each_text_for_the_user_stands_in_the_table() -> Result<(), String> {
    let mut wrong = Vec::new();
    let mut kept = BTreeSet::new();
    for (name, source) in all_sources()? {
        if LEFT_OUT.iter().any(|left_out| {
            name == *left_out || left_out.ends_with('/') && name.starts_with(left_out)
        }) {
            continue;
        }
        for (line, text) in texts(&source).map_err(|error| format!("{name}: {error}"))? {
            match KEPT.iter().position(|&place| place == (&*name, &*text)) {
                Some(place) => {
                    kept.insert(place);
                }
                None => wrong.push(format!("{name}:{line}: {text:?}")),
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "move each text for the user to crates/pleat-strings:\n{}",
        wrong.join("\n")
    );
    let gone: Vec<_> = (0..KEPT.len())
        .filter(|place| !kept.contains(place))
        .map(|place| KEPT[place])
        .collect();
    assert!(gone.is_empty(), "take out of KEPT: {gone:?}");
    Ok(())
}

/// So the check is complete: a new crate or plugin has to be in one of the two
/// lists.
#[test]
fn each_member_of_the_workspace_is_in_a_list() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut members = Vec::new();
    for (folder, prefix) in [("crates", ""), ("plugins", "../plugins/")] {
        let entries = fs::read_dir(root.join(folder)).map_err(|error| error.to_string())?;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            if entry.path().join("Cargo.toml").is_file() {
                let name = entry.file_name();
                members.push(format!("{prefix}{}", name.to_string_lossy()));
            }
        }
    }
    let checked = CRATES.iter().map(|&(name, _)| name);
    let mut listed: Vec<_> = checked
        .chain(WITHOUT_TEXTS.iter().map(|&(name, _)| name))
        .collect();
    members.sort();
    listed.sort_unstable();
    assert_eq!(
        members, listed,
        "each member belongs in CRATES or WITHOUT_TEXTS"
    );
    Ok(())
}

/// A module and a name in it, as in `strings::SAVE`.
type Place = (String, String);

/// The texts of the tables in `tokens`, which stand in `module`: what is in a
/// `texts!` before `=`, with or without values.
fn entries(tokens: TokenStream, module: &str, is_table: bool, found: &mut Vec<Place>) {
    let tokens = shipped(tokens);
    for (at, token) in tokens.iter().enumerate() {
        match (&tokens[..at], token) {
            ([.., TokenTree::Ident(word), TokenTree::Ident(inner)], TokenTree::Group(group))
                if word == "mod" =>
            {
                entries(group.stream(), &inner.to_string(), false, found);
            }
            ([.., TokenTree::Ident(called), mark], TokenTree::Group(group))
                if called == "texts" && is_punct(mark, '!') =>
            {
                entries(group.stream(), module, true, found);
            }
            (_, TokenTree::Ident(name)) if is_table => {
                found.push((module.to_owned(), name.to_string()));
            }
            _ => {}
        }
    }
}

/// Each `module::name` in `tokens`, but not in the tests.
fn places(tokens: TokenStream, found: &mut BTreeSet<Place>) {
    let tokens = shipped(tokens);
    for window in tokens.windows(4) {
        if let [
            TokenTree::Ident(module),
            first,
            second,
            TokenTree::Ident(name),
        ] = window
            && is_punct(first, ':')
            && is_punct(second, ':')
        {
            found.insert((module.to_string(), name.to_string()));
        }
    }
    for token in tokens {
        if let TokenTree::Group(group) = token {
            places(group.stream(), found);
        }
    }
}

/// The texts of `part` of the table that the crate `name` does not use. `all`
/// has the sources of every crate: another one can have a text with the same
/// name. A crate calls its part `strings`.
fn unused(part: &str, name: &str, all: &[(String, String)]) -> Result<Vec<Place>, String> {
    let parse = |source: &str| {
        let tokens: Result<TokenStream, _> = source.parse();
        tokens.map_err(|error| format!("{error}"))
    };
    let (mut texts, mut used) = (Vec::new(), BTreeSet::new());
    entries(parse(part)?, "strings", false, &mut texts);
    let of_crate = format!("{name}/");
    for (_, source) in all.iter().filter(|(file, _)| file.starts_with(&of_crate)) {
        places(parse(source)?, &mut used);
    }
    if texts.is_empty() {
        return Err("this part of the table has no text".to_owned());
    }
    texts.retain(|place| !used.contains(place));
    Ok(texts)
}

/// The compiler does not tell, as the table is the interface of its crate.
#[test]
fn each_text_of_the_table_is_used() -> Result<(), String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let all = all_sources()?;
    for (name, part) in CRATES {
        let Some(part) = part else {
            continue;
        };
        let table = fs::read_to_string(folder.join(part).with_extension("rs"));
        let table = table.map_err(|error| format!("{part}: {error}"))?;
        let unused = unused(&table, name, &all).map_err(|error| format!("{part}: {error}"))?;
        assert!(unused.is_empty(), "{name} does not use {unused:?}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_text, texts, unused};

    fn found(source: &str) -> Vec<String> {
        let found = texts(source).unwrap_or_else(|error| panic!("{source}: {error}"));
        found.into_iter().map(|(_, text)| text).collect()
    }

    #[test]
    fn a_text_for_the_user_is_found_wherever_it_stands() {
        for (source, expected) in [
            (r#"fn a() { div().child("Save") }"#, "Save"),
            (r#"fn a() { div().child("untitled") }"#, "untitled"),
            (
                r#"fn a() { div().child(if b { "ready" } else { c }) }"#,
                "ready",
            ),
            (
                r#"fn a() { div().child(SharedString::from("untitled")) }"#,
                "untitled",
            ),
            (
                r#"fn a() { div().child(b.unwrap_or("untitled")) }"#,
                "untitled",
            ),
            (r#"fn a() { b("OK") }"#, "OK"),
            (
                "const A: &str = r#\"\"{name}\": cannot open\"#;",
                "\"{name}\": cannot open",
            ),
            (
                "const A: &str = r#\"\"a key\": cannot open\"#;",
                "\"a key\": cannot open",
            ),
            ("const A: &str = r#\"\"key\" is open\"#;", "\"key\" is open"),
            (
                r#"const A: &str = "no command matches";"#,
                "no command matches",
            ),
            (r#"fn a() { b(format!("{name} is off")) }"#, "{name} is off"),
            (
                r#"fn a() { vec![format!("{}", "Try again")] }"#,
                "Try again",
            ),
            ("const A: &str = r#\"Keep \"it\"\"#;", "Keep \"it\""),
            (r#"fn a() { other::error("Not saved") }"#, "Not saved"),
            (
                r#"#[derive(Debug)] struct A; const B: &str = "Close";"#,
                "Close",
            ),
            (
                r#"#[cfg(test)] use a::B; const B: &str = "Close";"#,
                "Close",
            ),
        ] {
            assert_eq!(found(source), [expected], "{source}");
        }
        assert_eq!(found("const A: &str = \"cannot \\\n  open\";").len(), 1);
    }

    #[test]
    fn a_text_for_a_developer_is_none() {
        for source in [
            r#"/// Opens it.
               fn a() { eprintln!("It is open"); }"#,
            r#"#[expect(dead_code, reason = "Only for tests")] fn a() {}"#,
            r#"#![doc = "Pleat opens it"]"#,
            r#"fn a() { log::error("cannot open a file", &[]); }"#,
            r#"fn a() { Err(smoke::note(format!("no {name} there"))) }"#,
            r#"fn a() { assert!(b, "It is open"); }"#,
            r#"#[cfg(test)] mod tests { const A: &str = "It is open"; }"#,
            r#"const A: &[u8] = b"It is open";"#,
            r#"fn a() { div().key_context("Editor") }"#,
            r#"fn a() { formatter.debug_struct("PluginHost") }"#,
            r#"fn a() { div().child(div().id("panel")) }"#,
            r#"const A: Key = Key { values: "a list", meaning: "It is on." };"#,
            "const A: &str = r#\"{{\"job\":\"{handle}\",\"output\":{output}}}\"#;",
            r#"const A: B = KeyBinding::new("tab", Right, Some("Dialog"));"#,
        ] {
            assert_eq!(found(source), [""; 0], "{source}");
        }
    }

    #[test]
    fn a_name_is_no_text() {
        for name in [
            "",
            ", ",
            "{a}: {b}",
            "pleat.save-as",
            "ctrl+shift+p",
            "PLEAT_LOGS",
            "{id}.toml",
            "{folder}/{id}.toml, {first}",
            "\\u{2026}",
            "pleat: {message}",
        ] {
            assert!(!is_text(name), "{name:?}");
        }
        for text in [
            "Esc",
            "{count} more",
            " (out)",
            "Save\\u{2026}",
            "\\nProfile",
        ] {
            assert!(is_text(text), "{text:?}");
        }
    }

    #[test]
    fn a_text_of_the_table_counts_as_used_only_in_its_place() {
        let table = r#"
            texts! { SAVE = "Save"; saved(name) = "Saved {name}"; }
            pub mod button { texts! { SAVE = "Save"; } }
        "#;
        let place = |module: &str, name: &str| (module.to_owned(), name.to_owned());
        let (save, saved) = (place("strings", "SAVE"), place("strings", "saved"));
        let button = place("button", "SAVE");
        let left = |sources: &[&str]| {
            let of_crate = |source: &&str| ("pleat/src/a.rs".to_owned(), (*source).to_owned());
            let all: Vec<_> = sources.iter().map(of_crate).collect();
            unused(table, "pleat", &all).unwrap_or_else(|error| panic!("{error}"))
        };
        assert_eq!(left(&[]), [save.clone(), saved.clone(), button.clone()]);
        let both = [
            "fn a() { b(strings::SAVE) }",
            "fn a() { c![strings::saved(&d)] }",
        ];
        assert_eq!(left(&both), [button]);
        let source = r#"
            // strings::SAVE
            /// `strings::SAVE`
            fn a() { button::SAVE; b("strings::SAVE") }
            #[cfg(test)] mod tests { fn a() { strings::SAVE; } }
        "#;
        assert_eq!(left(&[source]), [save, saved]);
        assert!(unused("texts! {}", "pleat", &[]).is_err());
    }

    #[test]
    fn a_text_with_the_same_name_of_another_crate_is_another_one() {
        let table = r#"texts! { NO_ANSWER = "no answer"; }"#;
        let source = |file: &str, text: &str| (file.to_owned(), text.to_owned());
        let all = [
            source(
                "pleat-images/src/lib.rs",
                "fn a() { b(strings::NO_ANSWER) }",
            ),
            source("pleat-instance/src/lib.rs", "fn a() {}"),
            source("pleat/src/main.rs", "fn a() {}"),
        ];
        let left = |name: &str| unused(table, name, &all).map(|left| left.len());
        assert_eq!(left("pleat-images"), Ok(0));
        assert_eq!(left("pleat-instance"), Ok(1));
        assert_eq!(left("pleat"), Ok(1));
    }
}
