//! Fails on a text for the user that stands outside the table (R-039a).
//!
//! It reads the tokens of each source file of this crate, so it also sees what
//! is inside of a macro. A literal is a text for the user when a word in it
//! begins with a capital letter or when it has a space between words, and each
//! word that an expression gives an element as its child. The rest names
//! something: an identifier, a key, a file, a variable like `PLEAT_LOGS`. So one
//! word in small letters that reaches the window another way is not found.

use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};

/// What has no text for the user, or only the table's: the smoke driver, the
/// benchmark, the messages of the log and the table itself.
const LEFT_OUT: &[&str] = &[
    "bench.rs",
    "editor/probe.rs",
    "log.rs",
    "smoke.rs",
    "smoke/",
    "strings.rs",
    "strings/",
    "synthetic.rs",
];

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
    let tokens: Vec<_> = tokens.into_iter().collect();
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        if let Some(attribute) = attribute(&tokens, at) {
            at += 2;
            if is_for_tests(attribute) {
                at = after_item(&tokens, at);
            }
            continue;
        }
        match token {
            TokenTree::Group(group) if !is_for_developers(&tokens[..at], group) => {
                look(group.stream(), is_in_child(&tokens[..at], is_child), found);
            }
            TokenTree::Literal(literal) => {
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
        at += 1;
    }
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
        before => is_method(before, "key_context"),
    }
}

/// Whether the group after `before` gives a child its text: it is the argument of
/// `.child(..)`, or stands in one that is no call of another method. Such a call
/// builds an element: `.child(div().id("panel"))`.
fn is_in_child(before: &[TokenTree], is_child: bool) -> bool {
    let is_call = matches!(before, [.., dot, TokenTree::Ident(_)] if is_punct(dot, '.'));
    is_method(before, "child") || is_child && !is_call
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
    if PREFIXES.iter().any(|prefix| literal.starts_with(prefix)) {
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

fn sources(folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            sources(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

#[test]
fn each_text_for_the_user_stands_in_the_table() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files).map_err(|error| error.to_string())?;
    files.sort();
    let (mut read, mut wrong) = (0, Vec::new());
    for file in files {
        let name = file
            .strip_prefix(&root)
            .map_err(|error| error.to_string())?;
        let name = name.to_string_lossy().replace('\\', "/");
        if LEFT_OUT.iter().any(|left_out| {
            name == *left_out || left_out.ends_with('/') && name.starts_with(left_out)
        }) {
            continue;
        }
        let source = fs::read_to_string(&file).map_err(|error| format!("{name}: {error}"))?;
        read += 1;
        for (line, text) in texts(&source).map_err(|error| format!("{name}: {error}"))? {
            wrong.push(format!("{name}:{line}: {text:?}"));
        }
    }
    assert!(read > 20, "only {read} files were read");
    assert!(
        wrong.is_empty(),
        "move each text for the user to crates/pleat/src/strings.rs:\n{}",
        wrong.join("\n")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_text, texts};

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
            (r#"fn a() { b("OK") }"#, "OK"),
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
            r#"fn a() { div().child(div().id("panel")) }"#,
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
}
