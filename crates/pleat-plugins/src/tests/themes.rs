//! R-016: a plugin brings a theme.

use pleat_kernel::Buffer;

use super::events::{Code, grants_but, host_with, problems, started};
use super::{RUN, abc, named_files, trusted};
use crate::{
    Appearance, Color, Limits, Mode, PluginError, PluginHost, Policy, Problem, Quarantine,
    Settings, Status, Theme,
};

const UPPER: &str = "example.upper";
const REGISTER: u32 = 0x0201;

/// The input that registers the theme `example.upper.<id>`.
fn input(id: &str, tokens: &str) -> String {
    format!(
        r#"{{"point":"theme","id":"example.upper.{id}","title":"T","appearance":"dark","tokens":{{{tokens}}}}}"#
    )
}

/// A plugin that registers `example.upper.dusk` when it starts.
fn themed(tokens: &str) -> Code {
    let mut code = Code::default();
    code.activate = code.request(REGISTER, &input("dusk", tokens));
    code
}

const fn color(red: u8, green: u8, blue: u8, alpha: u8) -> Color {
    Color {
        red,
        green,
        blue,
        alpha,
    }
}

fn failed(status: Status) -> PluginError {
    PluginError::Failed {
        status: status.code(),
        message: String::new(),
    }
}

#[test]
fn a_theme_is_registered_as_it_was_written() {
    let tokens = r##""text":"#e8E6e3","selection":"#3a4a5E80","example.other.token":"#000000""##;
    let mut host = started(&[themed(tokens).build(UPPER)]);
    let expected = Theme {
        id: "example.upper.dusk".to_owned(),
        title: "T".to_owned(),
        appearance: Appearance::Dark,
        tokens: vec![
            ("text".to_owned(), color(0xe8, 0xe6, 0xe3, 0xff)),
            ("selection".to_owned(), color(0x3a, 0x4a, 0x5e, 0x80)),
            // Nobody knows it, but its plugin may come.
            ("example.other.token".to_owned(), color(0, 0, 0, 0xff)),
        ],
    };
    assert_eq!(host.themes(), [&expected]);
    let themes = host.themes();
    assert_eq!(
        themes[0].color("selection"),
        Some(color(0x3a, 0x4a, 0x5e, 0x80))
    );
    // Pleat's own theme has it.
    assert_eq!(themes[0].color("background"), None);
    assert_eq!(host.diagnostics(), []);
    host.disable(UPPER, &mut abc());
    assert_eq!(host.themes(), [] as [&Theme; 0]);
}

#[test]
fn a_theme_needs_ui_render() {
    for (missing, count) in [("document.read", 1), ("ui.render", 0)] {
        let files = [themed("").build(UPPER)];
        let settings = trusted(&files, |_| Mode::Eager);
        let quarantine = Quarantine::default();
        let files = named_files(&files);
        let mut host = PluginHost::new(files, &Policy::Digest, &quarantine, |id| Settings {
            grants: grants_but(missing),
            ..settings(id)
        });
        host.start(&mut Buffer::default());
        assert_eq!(host.themes().len(), count);
        let denied = [(UPPER, &Problem::Start(failed(Status::Denied)))];
        assert_eq!(problems(&host), denied[count..]);
    }
}

#[test]
fn a_registration_of_a_theme_follows_the_document() {
    let good = input("new", r##""text":"#000000""##);
    let value = |value: &str| input("new", &format!(r#""text":{value}"#));
    let name = |name: &str| input("new", &format!(r##""{name}":"#000000""##));
    let many = |count: usize| {
        let tokens: Vec<_> = (0..count)
            .map(|index| format!(r##""t{index}":"#000000""##))
            .collect();
        input("new", &tokens.join(","))
    };
    let limit = Some(Status::LimitExceeded);
    let invalid = Some(Status::InvalidArgument);
    let json = Some(Status::BadJson);
    let mut cases = vec![
        (good.clone(), None),
        (good.replace("dark", "light"), None),
        (good.replace("dark", "Dark"), invalid),
        (good.replace("dark", ""), invalid),
        (good.replace("\"dark\"", "1"), json),
        (input("new", ""), None),
        (value("1"), json),
        (value("null"), json),
        (input("new", r##""a":"#000000","a":"#000000""##), json),
        (good.replace("\"title\"", "\"name\""), json),
        (good.replace("\"appearance\"", "\"look\""), json),
        (good.replace("\"tokens\"", "\"colors\""), json),
        (good.replace(r##"{"text":"#000000"}"##, "[]"), json),
        (name("a.b-c_d"), None),
        (name("Text"), invalid),
        (name(""), invalid),
        (name("a..b"), invalid),
        (name(&"a".repeat(128)), None),
        (name(&"a".repeat(129)), limit),
        (many(1_024), None),
        (many(1_025), limit),
        (good.replace("upper.new", "other.new"), json),
        (good.replace("upper.new", "upper.dusk"), invalid),
        (good.replace("upper.new", "upper.run"), invalid),
    ];
    for bad in [
        "",
        "#",
        "000000",
        "#000",
        "#00000",
        "#0000000",
        "#000000000",
        "#00000g",
        "#+00000",
        "# 00000",
        "0000000",
        "#0000é",
        "#000000 ",
        "black",
    ] {
        cases.push((value(&format!("{bad:?}")), invalid));
    }
    for (input, status) in cases {
        let mut code = themed("");
        code.command = code.request(REGISTER, &input);
        let mut host = started(&[code.build(UPPER)]);
        let expected = status.map_or(Ok(()), |status| Err(failed(status)));
        let count = 1 + usize::from(expected.is_ok());
        assert_eq!(host.run_command(RUN, &mut abc()), expected, "{input}");
        assert_eq!(host.themes().len(), count, "{input}");
    }
    // Nothing else can take its name.
    let mut code = themed("");
    let command = r#"{"point":"command","id":"example.upper.dusk","title":"T"}"#;
    code.command = code.request(REGISTER, command);
    let mut host = started(&[code.build(UPPER)]);
    let taken = Err(failed(Status::InvalidArgument));
    assert_eq!(host.run_command(RUN, &mut abc()), taken);
}

/// All that a plugin registers takes no more room than one message.
#[test]
fn themes_count_towards_what_a_plugin_keeps() {
    let limits = |_: &str| Limits {
        message: 4_000,
        ..Limits::default()
    };
    let tokens: Vec<_> = (0..80)
        .map(|index| format!(r##""t{index}":"#000000""##))
        .collect();
    let tokens = tokens.join(",");
    let mut code = themed(&tokens);
    code.command = code.request(REGISTER, &input("new", &tokens));
    let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
    host.start(&mut Buffer::default());
    let full = Err(failed(Status::LimitExceeded));
    assert_eq!(host.run_command(RUN, &mut abc()), full);
    assert_eq!(host.themes().len(), 1);
}

#[test]
fn what_a_theme_counts_is_its_texts_and_its_tokens() {
    let color = crate::Color::parse("#000000").unwrap_or_else(|| panic!("no color"));
    let theme = crate::Theme {
        id: "i".repeat(5),
        title: "t".repeat(7),
        appearance: crate::Appearance::Dark,
        tokens: vec![("n".repeat(11), color), ("n".repeat(13), color)],
    };
    let tokens = 2 * size_of::<(String, crate::Color)>() + 11 + 13;
    assert_eq!(theme.size(), 5 + 7 + tokens);
}
