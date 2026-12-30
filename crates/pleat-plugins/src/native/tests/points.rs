//! AC-016: a plugin of the SDK registers a contribution at each extension
//! point of plugin API 0.4, and what the host sends and receives there is
//! what the plugin and the host meant. Its peers are plugins in WAT.

use std::collections::BTreeMap;
use std::sync::Arc;

use pleat_kernel::{Buffer, Selection};

use super::{WASM_TARGET, cargo_plugin, library_path, written};
use crate::tests::events::{self, Code, grants, problems};
use crate::tests::folders::Place;
use crate::tests::services::{REFLECT, SAY, UPPER, failed, providing};
use crate::tests::{RUN, abc, named_files, trusted};
use crate::{
    Appearance, Color, Did, FileType, Highlighter, Highlights, ImageFolder, JobCall, JobState,
    Mark, Mode, NodeKind, Outline, Part, PartAnswer, PartPlace, PartRender, PluginError,
    PluginFile, PluginHost, Policy, Problem, Quarantine, RenderReason, Renderer, Settings, Showing,
    Side, Status, Storages, Stored, StoredValues, SurfaceKind, TextPlace, TextStyle, Theme,
    Transform, Trigger, Values, ViewMode, Workspace, WorkspaceContent, WorkspaceProvider,
};

const A: &str = "example.aaaaa";
const POINTS: &str = "example.points";
const COMMAND: &str = "example.points.run";
const SERVICE: &str = "example.points.echo";
const PANEL: &str = "example.points.panel";
const SPACES: &str = "example.points.spaces";
const KEYS: &str = "example.points.keys";
const LOG: &str = "example.points.log";

/// The plugin, as a WASM module and as a native library.
fn both_kinds() -> [(&'static str, PluginFile); 2] {
    [("native", None), ("wasm", Some(WASM_TARGET))].map(|(kind, target)| {
        let name = format!("sdk-points-{kind}");
        let path = library_path(&name);
        let plugin = ("../pleat-plugin-sdk/tests/points", "points");
        cargo_plugin(plugin, target, &path).unwrap_or_else(|error| panic!("{error}"));
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"));
        (kind, written(&name, bytes))
    })
}

/// A host with the plugin and its `peers`, all of which have started.
fn host(file: PluginFile, peers: &[Vec<u8>]) -> PluginHost {
    let mut files = named_files(peers);
    files.push(file);
    let bytes: Vec<_> = files.iter().map(|file| file.bytes.clone()).collect();
    let settings = trusted(&bytes, |_| Mode::Eager);
    let quarantine = Quarantine::default();
    let mut host = PluginHost::new(files, &Policy::Digest, &quarantine, |id| Settings {
        native_trusted: true,
        grants: grants(),
        ..settings(id)
    });
    host.start(&mut abc());
    assert_eq!(host.diagnostics(), []);
    host
}

#[test]
fn a_plugin_of_the_sdk_uses_each_extension_point() {
    for (kind, file) in both_kinds() {
        registers(&mut host(file.clone(), &[]), kind);
        registers_surfaces(&host(file.clone(), &[]), kind);
        highlights(&mut host(file.clone(), &[]), kind);
        goes_on_from_marks(&mut host(file.clone(), &[]), kind);
        transforms(&mut host(file.clone(), &[]), kind);
        renders(&mut host(file.clone(), &[]), kind);
        shows_a_view(&mut host(file.clone(), &[]), kind);
        shows_a_part(&mut host(file.clone(), &[]), kind);
        hears_of_a_button(&mut host(file.clone(), &[]), kind);
        keeps_a_workspace(&mut host(file.clone(), &[]), kind);
        provides_a_service(file.clone(), kind);
        reads_its_settings(file.clone(), kind);
        keeps_values(&file, kind);
        reads_a_folder(file.clone(), kind);
        opens_a_file(&mut host(file.clone(), &[]), kind);
        calls_a_service_and_publishes(file.clone(), kind);
        receives_an_event(file.clone(), kind);
        runs_a_job(&mut host(file.clone(), &[]), kind);
        stops_a_job(&mut host(file.clone(), &[]), kind);
        loses_a_job(&mut host(file, &[]), kind);
    }
}

fn registers(host: &mut PluginHost, kind: &str) {
    let commands: Vec<_> = host.commands().iter().map(|c| c.id.clone()).collect();
    assert_eq!(commands, [COMMAND, "example.points.short"], "{kind}");
    let highlighter = Highlighter {
        id: "example.points.syntax".to_owned(),
        languages: vec!["rust".to_owned(), "c".to_owned()],
        styles: vec!["name".to_owned(), "text".to_owned()],
    };
    assert_eq!(host.highlighters(), [&highlighter], "{kind}");
    let transform = Transform {
        id: "example.points.reverse".to_owned(),
        title: "Reverse \"it\"".to_owned(),
    };
    assert_eq!(host.transforms(), [&transform], "{kind}");
    let file_type = FileType {
        id: "example.points.file".to_owned(),
        title: "Points \"file\"".to_owned(),
        language: "points".to_owned(),
        extensions: vec!["points".to_owned(), "p.ts".to_owned()],
        names: vec!["Points\u{e9}".to_owned()],
    };
    assert_eq!(host.file_types(), [&file_type], "{kind}");
    for name in ["Points\u{e9}", "a.P.TS"] {
        let language = host.language_of(name, &mut abc());
        assert_eq!(language.as_deref(), Some("points"), "{kind}");
    }
    let renderer = Renderer {
        id: "example.points.view".to_owned(),
        title: "Preview".to_owned(),
        languages: vec!["points".to_owned(), "rust".to_owned()],
        modes: vec![ViewMode::Preview, ViewMode::Split],
        styles: vec!["text".to_owned(), "code".to_owned()],
        parts: false,
    };
    let in_parts = Renderer {
        id: "example.points.pieces".to_owned(),
        languages: vec!["pieces".to_owned()],
        parts: true,
        ..renderer.clone()
    };
    assert_eq!(host.renderers(), [&renderer, &in_parts], "{kind}");
    let color = |[red, green, blue, alpha]: [u8; 4]| Color {
        red,
        green,
        blue,
        alpha,
    };
    let theme = Theme {
        id: "example.points.dusk".to_owned(),
        title: "Dusk".to_owned(),
        appearance: Appearance::Dark,
        tokens: vec![
            ("text".to_owned(), color([0xe8, 0xe6, 0xe3, 0xff])),
            (
                "example.points.own".to_owned(),
                color([0x3a, 0x4a, 0x5e, 0x80]),
            ),
        ],
    };
    assert_eq!(host.themes(), [&theme], "{kind}");
    let provider = WorkspaceProvider {
        id: SPACES.to_owned(),
        title: "Spaces".to_owned(),
    };
    assert_eq!(host.workspace_providers(), [&provider], "{kind}");
}

fn registers_surfaces(host: &PluginHost, kind: &str) {
    let surfaces = host.surfaces();
    let surfaces: Vec<_> = surfaces
        .iter()
        .map(|s| {
            let styles = s.styles.join(" ");
            (
                s.id.as_str(),
                s.title.as_str(),
                s.kind,
                styles,
                s.document_bound,
                (s.side, s.shortcut.as_deref()),
            )
        })
        .collect();
    assert_eq!(
        surfaces,
        [
            (
                PANEL,
                "Panel",
                SurfaceKind::Panel,
                "text code".to_owned(),
                true,
                (Side::Right, None)
            ),
            (
                KEYS,
                "Keys",
                SurfaceKind::Panel,
                "text".to_owned(),
                false,
                (Side::Left, Some("f6"))
            ),
            (
                LOG,
                "Log",
                SurfaceKind::Surface,
                "text".to_owned(),
                false,
                (Side::Right, None)
            ),
        ],
        "{kind}"
    );
}

fn highlights(host: &mut PluginHost, kind: &str) {
    let mut buffer = Buffer::from_text("x \u{e9}x xx");
    let mut spans = |language: &str, range| {
        let found = host.highlight("example.points.syntax", language, range, &mut buffer);
        found.map(|found| {
            let spans = found.spans.into_iter();
            spans
                .map(|span| (span.range, span.style))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        spans("rust", 1..7),
        Ok(vec![(4..5, 1), (6..7, 1)]),
        "{kind}"
    );
    assert_eq!(spans("rust", 1..3), Ok(Vec::new()), "{kind}");
    // The error of the plugin, with the language that it received.
    let error = failed(Status::NotFound, "c");
    assert_eq!(spans("c", 0..8), Err(error), "{kind}");
}

fn goes_on_from_marks(host: &mut PluginHost, kind: &str) {
    let mut buffer = Buffer::from_text("0123456 0123456 0123456 x");
    let mut kept: Vec<Mark> = Vec::new();
    for state in ["\"", "\"\"", "\"\"\""] {
        let found = beside(host, 24..25, kept.last(), &mut buffer, kind);
        assert!(found.again && found.spans.is_empty(), "{kind}");
        let offset = state.len() * 8;
        let mark = Mark {
            offset,
            seen: offset + 1,
            state: state.to_owned(),
        };
        assert_eq!(found.marks, [mark], "{kind}");
        kept.extend(found.marks);
    }
    let found = beside(host, 24..25, kept.last(), &mut buffer, kind);
    assert!(!found.again && found.marks.is_empty(), "{kind}");
    assert_eq!((found.range, found.spans.len()), (24..25, 1), "{kind}");
}

/// Asks the highlighter beside the user, to go on from `mark`.
fn beside(
    host: &mut PluginHost,
    range: std::ops::Range<usize>,
    mark: Option<&Mark>,
    buffer: &mut Buffer,
    kind: &str,
) -> Highlights {
    let id = ("example.points.syntax", "rust");
    let call = host.start_highlight(id, range, 1, true, mark.cloned(), buffer);
    call.unwrap_or_else(|error| panic!("{kind}: {error}")).run();
    host.finish_jobs(buffer);
    let answer = host.take_highlighted().pop();
    let result = answer.and_then(|answer| answer.result);
    let result = result.unwrap_or_else(|| panic!("{kind}: no answer"));
    result.unwrap_or_else(|error| panic!("{kind}: {error}"))
}

fn transforms(host: &mut PluginHost, kind: &str) {
    let mut buffer = Buffer::from_text("a h\u{e9}y bab");
    let mut run = |anchor, head| {
        let selected = buffer.set_selection(Selection::new(anchor, head));
        selected.unwrap_or_else(|error| panic!("{error}"));
        let result = host.run_transform("example.points.reverse", &mut buffer);
        (result, buffer.text(), buffer.revision())
    };
    assert_eq!(
        run(2, 6),
        (Ok(()), "a y\u{e9}h bab".to_owned(), 1),
        "{kind}"
    );
    // No changes: also no new revision.
    assert_eq!(
        run(7, 10),
        (Ok(()), "a y\u{e9}h bab".to_owned(), 1),
        "{kind}"
    );
}

fn renders(host: &mut PluginHost, kind: &str) {
    let mut show = |id: &str, reason| {
        let result = host.render_surface(id, reason, (320, 200), &mut abc());
        assert_eq!(result, Ok(()), "{kind}");
        let surfaces = host.surfaces();
        let surface = surfaces.into_iter().find(|surface| surface.id == id);
        let tree = surface.and_then(|surface| surface.tree.clone());
        let tree = tree.unwrap_or_else(|| panic!("{kind}: no tree"));
        let nodes = tree.nodes.into_iter();
        let nodes = nodes.map(|n| (n.kind, n.parent, n.style, n.text));
        (tree.revision, nodes.collect::<Vec<_>>())
    };
    let node = |kind, parent, style, text: &str| (kind, parent, style, text.to_owned());
    let image = NodeKind::Image;
    let title = TextStyle::BOLD.and(TextStyle::heading(2));
    let mut nodes = vec![
        node(NodeKind::Column, None, 0, ""),
        node(NodeKind::Text(TextStyle::PLAIN), Some(0), 1, "Open 320x200"),
        node(NodeKind::Table(1), Some(0), 0, ""),
        node(NodeKind::TableRow, Some(2), 0, ""),
        node(NodeKind::TableCell, Some(3), 0, ""),
        node(NodeKind::Text(TextStyle::PLAIN), Some(4), 0, "cell"),
        node(NodeKind::Border(1), Some(0), 0, ""),
        node(NodeKind::Row, Some(6), 0, ""),
        node(NodeKind::LeftBorder(3), Some(0), 0, ""),
        node(NodeKind::Paragraph, Some(8), 0, ""),
        node(NodeKind::Text(TextStyle::PLAIN), Some(9), 0, "a "),
        node(NodeKind::Text(title), Some(9), 0, "b"),
        node(image(ImageFolder::Plugin), Some(0), 0, "a/b.png"),
        node(image(ImageFolder::Document), Some(0), 0, "c.svg"),
    ];
    assert_eq!(
        show(PANEL, RenderReason::Open),
        (Some(0), nodes.clone()),
        "{kind}"
    );
    "Document 320x200".clone_into(&mut nodes[1].3);
    assert_eq!(
        show(PANEL, RenderReason::Document),
        (Some(0), nodes),
        "{kind}"
    );
}

fn opens_a_file(host: &mut PluginHost, kind: &str) {
    let place = Place::new(&format!("opens-{kind}"));
    let name = "b \u{e9}";
    place.add(name, "four");
    host.set_roots(vec![place.root()], &mut abc());
    let buffer = &mut abc();
    let result = host.render_surface(KEYS, RenderReason::Open, (320, 200), buffer);
    assert_eq!(result, Ok(()), "{kind}");
    let surfaces = host.surfaces();
    let keys = surfaces.into_iter().find(|surface| surface.id == KEYS);
    let tree = keys.and_then(|surface| surface.tree.clone());
    let tree = tree.unwrap_or_else(|| panic!("{kind}: no tree"));
    let result = host.act_in_panel(KEYS, &tree, (Did::Press(7), &BTreeMap::new()), true, buffer);
    assert_eq!(result, Ok(()), "{kind}");
    let Some(Showing::File(opening)) = host.take_showing() else {
        panic!("{kind}: no file");
    };
    assert_eq!(opening.path, place.path().join(name), "{kind}");
    let expected = TextPlace {
        line: 1,
        column: 3,
        length: 4,
    };
    assert_eq!(opening.place, Some(expected), "{kind}");
}

/// With the document of the window, and without one.
fn hears_of_a_button(host: &mut PluginHost, kind: &str) {
    for (has_document, shown, text) in [
        (true, "7 true Some(1)", "pressed abc"),
        (false, "7 true None", "abc"),
    ] {
        let mut buffer = abc();
        let result = host.render_surface(KEYS, RenderReason::Open, (320, 200), &mut buffer);
        assert_eq!(result, Ok(()), "{kind}");
        let tree = |host: &PluginHost| {
            let surfaces = host.surfaces();
            let keys = surfaces.into_iter().find(|surface| surface.id == KEYS);
            let tree = keys.and_then(|surface| surface.tree.clone());
            tree.unwrap_or_else(|| panic!("{kind}: no tree"))
        };
        let before = tree(host);
        assert_eq!(before.nodes[1].kind, NodeKind::Button(7), "{kind}");
        let line = &before.nodes[3];
        assert_eq!((line.kind, &*line.text), (NodeKind::Input(8), "a \u{e9}"));
        let result = host.act_in_panel(
            KEYS,
            &before,
            (Did::Press(7), &BTreeMap::new()),
            has_document,
            &mut buffer,
        );
        assert_eq!(result, Ok(()), "{kind}");
        assert_eq!(tree(host).nodes[0].text, shown, "{kind}");
        assert_eq!(buffer.text(), text, "{kind}");
        let selected = match host.take_showing() {
            Some(Showing::Range(range)) => Some(range),
            _ => None,
        };
        // The word that the plugin wrote, in the text after its edit.
        assert_eq!(selected, has_document.then_some(0..7), "{kind}");
        let result = host.render_surface(KEYS, RenderReason::Open, (320, 200), &mut buffer);
        assert_eq!(result, Ok(()), "{kind}");
        let before = tree(host);
        let texts = BTreeMap::from([(8, "\"b\" \u{e9}".to_owned())]);
        let did = (Did::Submit(8), &texts);
        let result = host.act_in_panel(KEYS, &before, did, has_document, &mut buffer);
        assert_eq!(result, Ok(()), "{kind}");
        let expected = format!("8 {texts:?}");
        assert_eq!(tree(host).nodes[0].text, expected, "{kind}");
    }
}

/// It names its renderer, mode and language, and the document.
fn shows_a_view(host: &mut PluginHost, kind: &str) {
    let mut buffer = abc();
    let id = host.open_view("rust", ViewMode::Split, &mut buffer);
    let id = id.unwrap_or_else(|error| panic!("{kind}: {error}"));
    let result = host.render_view(id, RenderReason::Open, (320, 200), &mut buffer);
    assert_eq!(result, Ok(()), "{kind}");
    let tree = host.views()[0].tree.as_ref();
    let shown = tree.map(|tree| (tree.revision, tree.nodes[1].text.as_str()));
    let text = "Open 320x200 RenderView { renderer: \"example.points.view\", mode: Split, \
                language: \"rust\", part: None }";
    assert_eq!(shown, Some((Some(0), text)), "{kind}");
}

/// The plugin sees each value of both questions, and the host each one of an answer.
fn shows_a_part(host: &mut PluginHost, kind: &str) {
    let mut buffer = Buffer::from_text("abcdef");
    let id = host.open_view("pieces", ViewMode::Split, &mut buffer);
    let id = id.unwrap_or_else(|error| panic!("{kind}: {error}"));
    let place = |offset, state: Option<&str>| PartPlace {
        offset,
        state: state.map(str::to_owned),
    };
    let outline = Outline {
        start: place(1, Some("a \"b\"")),
        bytes: 9,
        lines: 3,
        ends: vec![place(3, None), place(4, Some("\u{e9}"))],
    };
    let call = host.start_outline(id, &outline, &buffer);
    let parts = match answered(host, call, &mut buffer, kind) {
        PartAnswer::Outline(parts) => parts,
        other @ PartAnswer::Tree(_) => panic!("{kind}: {other:?}"),
    };
    let known = |length| Part {
        length,
        seen: length,
        state: Some("\"other\"".to_owned()),
        defines: vec![("a \"b\"".to_owned(), "\u{e9}".to_owned())],
        uses: vec!["c".to_owned(), "d".to_owned()],
    };
    assert_eq!(parts[..2], [known(2), known(1)], "{kind}");
    let last = (parts[2].length, parts[2].seen, &parts[2].state);
    assert_eq!((parts.len(), last), (3, (1, 9, &None)), "{kind}");
    let question = &parts[2].uses[0];
    for said in [
        "revision: 1, renderer: \"example.points.pieces\", language: \"pieces\"",
        "start: PartPlace { offset: 1, state: Some(\"a \\\"b\\\"\") }, bytes: 9, lines: 3",
        "ends: [PartPlace { offset: 3, state: None }, PartPlace { offset: 4, state: Some(\"\u{e9}\") }]",
    ] {
        assert!(question.contains(said), "{kind}: {question}");
    }

    let part = PartRender {
        start: place(1, None),
        length: 2,
        names: vec![("a".to_owned(), "\"b\"".to_owned())],
    };
    let call = host.start_part(id, RenderReason::Update, (320, 200), &part, &buffer);
    let tree = match answered(host, call, &mut buffer, kind) {
        PartAnswer::Tree(tree) => tree,
        other @ PartAnswer::Outline(_) => panic!("{kind}: {other:?}"),
    };
    let text = "Open 320x200 RenderView { renderer: \"example.points.pieces\", mode: Split, \
                language: \"pieces\", part: Some(RenderPart { start: 1, length: 2, state: None, \
                names: [(\"a\", \"\\\"b\\\"\")] }) }";
    assert_eq!(
        (tree.revision, &*tree.nodes[1].text),
        (Some(0), text),
        "{kind}"
    );
}

/// The answer to a question about parts.
fn answered(
    host: &mut PluginHost,
    call: Result<JobCall, PluginError>,
    buffer: &mut Buffer,
    kind: &str,
) -> PartAnswer {
    call.unwrap_or_else(|error| panic!("{kind}: {error}")).run();
    host.finish_jobs(buffer);
    let result = host.take_answered().pop().and_then(|answer| answer.result);
    match result {
        Some(Ok(answer)) => answer,
        other => panic!("{kind}: {other:?}"),
    }
}

/// It gets back what it was given, and the plugin sees each part of a call.
fn keeps_a_workspace(host: &mut PluginHost, kind: &str) {
    let buffer = &mut abc();
    assert_eq!(
        host.list_workspaces(SPACES, buffer),
        Ok(Vec::new()),
        "{kind}"
    );
    let roots = if cfg!(windows) {
        ["C:\\a \u{e9}", "\\\\server\\share"]
    } else {
        ["/a \u{e9}", "/\"b\"\\,]"]
    };
    let title = "My \"work\"\n";
    let paths = roots.map(std::path::PathBuf::from);
    let saved = host.save_workspace(SPACES, None, title, &paths, buffer);
    assert_eq!(saved, Ok("kept".to_owned()), "{kind}");
    let kept = Workspace {
        id: "kept".to_owned(),
        title: title.to_owned(),
    };
    let listed = host.list_workspaces(SPACES, buffer);
    assert_eq!(listed, Ok(vec![kept]), "{kind}");
    let content = WorkspaceContent {
        title: title.to_owned(),
        roots: roots.map(str::to_owned).to_vec(),
    };
    let opened = host.open_workspace(SPACES, "kept", buffer);
    assert_eq!(opened, Ok(content), "{kind}");
    let result = host.save_workspace(SPACES, Some("other"), "t", &[], buffer);
    let call = "WorkspaceCall { provider: \"example.points.spaces\", action: Save { \
                workspace: Some(\"other\"), title: \"t\", roots: [] } }";
    assert_eq!(result, Err(failed(Status::NotFound, call)), "{kind}");
}

/// A caller in WAT: the answer, and an error with its message.
fn provides_a_service(file: PluginFile, kind: &str) {
    let mut good = Code::default();
    good.command = good.find(SERVICE, "^1.1") + &good.call("say", r#"{"n":[1.50,"}"]}"#) + SAY;
    let mut bad = Code::default();
    bad.command = bad.find(SERVICE, "^1.1") + &bad.call("fail", "{}");
    let mut host = host(file, &[good.build(UPPER), bad.build(A)]);
    let answer = format!(
        r#"{{"service":"{SERVICE}","method":"say","params":{{"n":[1.50,"}}"]}},"caller":"{UPPER}"}}"#
    );
    let said = Err(PluginError::Failed {
        status: 1,
        message: answer,
    });
    assert_eq!(host.run_command(RUN, &mut abc()), said, "{kind}");
    assert_eq!(host.diagnostics(), [], "{kind}");
    let result = host.run_command("example.aaaaa.run", &mut abc());
    assert_eq!(result, Err(failed(Status::PluginFailed, "")), "{kind}");
    let error = failed(Status::NotFound, "no such \u{e9}");
    let problem = Problem::Service(SERVICE.to_owned(), error);
    assert_eq!(problems(&host), [(POINTS, &problem)], "{kind}");
}

/// Each kind of value, and none for a key that is not there.
fn reads_its_settings(file: PluginFile, kind: &str) {
    let mut caller = Code::default();
    caller.command = caller.find(SERVICE, "^1.1") + &caller.call("settings", "{}");
    let mut host = host(file, &[caller.build(UPPER)]);
    let values = Arc::new(Values::from(
        [
            ("on", "true"),
            ("whole", "-7"),
            ("part", "1.5"),
            ("text \"\u{e9}\"", r#""a \"b\"\n""#),
            ("list", r#"[1,{"a":null}]"#),
        ]
        .map(|(key, value)| (key.to_owned(), value.to_owned())),
    ));
    host.set_values(|id| {
        if id == POINTS {
            Arc::clone(&values)
        } else {
            Arc::default()
        }
    });
    let result = host.run_command(RUN, &mut abc());
    assert_eq!(result, Err(failed(Status::PluginFailed, "")), "{kind}");
    let settings = r#"[Some(Bool(true)), Some(Integer(-7)), Some(Number(1.5)), Some(Text("a \"b\"\n")), Some(Json("[1,{\"a\":null}]")), None]"#;
    let problem = Problem::Service(SERVICE.to_owned(), failed(Status::NotFound, settings));
    assert_eq!(problems(&host), [(POINTS, &problem)], "{kind}");
}

/// The first caller fails with the answer, so nothing of its call is kept.
fn keeps_values(file: &PluginFile, kind: &str) {
    let before = StoredValues::parse(r#"{"old":1,"other":[]}"#);
    let before = before.unwrap_or_else(|error| panic!("{error}"));
    let storages = Storages::new(move |_| Stored::Values(before.clone()));
    let answer = r#"{"same":true,"keys":["list", "n", "other"]}"#;
    for (then, expected) in [
        (
            SAY,
            Err(PluginError::Failed {
                status: 1,
                message: answer.to_owned(),
            }),
        ),
        ("", Ok(())),
    ] {
        assert!(!storages.is_changed(), "{kind}");
        let mut caller = Code::default();
        caller.command = caller.find(SERVICE, "^1.1") + &caller.call("store", "{}") + then;
        let mut host = host(file.clone(), &[caller.build(UPPER)]);
        host.set_storages(storages.clone());
        assert_eq!(host.run_command(RUN, &mut abc()), expected, "{kind}");
    }
    let kept = storages.take_changed();
    let kept: Vec<_> = kept.iter().map(|(id, v)| (&**id, v.to_string())).collect();
    let expected = "{\"list\":[\"a \\\"b\\\"\",\"\u{e9}\"],\"n\":1.50,\"other\":[]}";
    assert_eq!(kept, [(POINTS, expected.to_owned())], "{kind}");
}

fn reads_a_folder(file: PluginFile, kind: &str) {
    let place = Place::new(&format!("points-{kind}"));
    place.add("a", "");
    // A name on Windows has no quotes.
    let name = if cfg!(windows) {
        "b \u{e9}"
    } else {
        "b \"\u{e9}\""
    };
    place.add(name, "four");
    let mut caller = Code::default();
    caller.command = caller.find(SERVICE, "^1.1") + &caller.call("folders", "{}") + SAY;
    let mut host = host(file, &[caller.build(UPPER)]);
    host.set_roots(vec![place.root()], &mut abc());
    let result = host.run_command(RUN, &mut abc());
    let Err(PluginError::Failed { message, .. }) = result else {
        panic!("{kind}: {result:?}");
    };
    let entry = format!("Entry {{ name: {name:?}, kind: File, size: 4 }}");
    let found = [
        format!(
            "{} false Listing {{ entries: [{entry}], skipped: 0, more: false }}",
            place.name()
        ),
        "Err(Some(NotFound))".to_owned(),
    ];
    let expected = serde_json::json!({ "found": found }).to_string();
    assert_eq!(message, expected, "{kind}");
}

/// A provider in WAT, which answers with what it received and reports the
/// event that follows.
fn calls_a_service_and_publishes(file: PluginFile, kind: &str) {
    let mut other = providing(A);
    other.service = REFLECT.to_owned();
    other.event = events::ECHO.to_owned();
    let subscribe = other.subscribe("example.points.ran");
    other.activate += &subscribe;
    let mut host = host(file, &[other.build(A)]);
    let mut buffer = abc();
    assert_eq!(host.run_command(COMMAND, &mut buffer), Ok(()), "{kind}");
    let call = format!(
        r#"{{"service":"{A}.echo","method":"say","params":{{"n":1.50}},"caller":"{POINTS}"}}"#
    );
    let text = format!("{A} 1.2.0 Some(Incompatible) {call}\nabc");
    assert_eq!(buffer.text(), text, "{kind}");
    let event =
        format!(r#"{{"event":"example.points.ran","payload":{{"n":1.50}},"source":"{POINTS}"}}"#);
    let echo = PluginError::Failed {
        status: 1,
        message: event,
    };
    let problem = Problem::Event("example.points.ran".to_owned(), echo);
    assert_eq!(problems(&host), [(A, &problem)], "{kind}");
}

/// It shows the event in its surface.
fn receives_an_event(file: PluginFile, kind: &str) {
    let mut other = Code::default();
    other.command = other.publish("example.upper.said", r#"{"n":1.50}"#);
    let mut host = host(file, &[other.build(UPPER)]);
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(shown(&host), None, "{kind}");
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()), "{kind}");
    let text = r#"example.upper.said example.upper {"n":1.50}"#;
    assert_eq!(shown(&host), Some((None, text.to_owned())), "{kind}");
    assert_eq!(host.diagnostics(), [], "{kind}");
}

fn runs_a_job(host: &mut PluginHost, kind: &str) {
    let mut buffer = abc();
    let ran = host.run_command("example.points.short", &mut buffer);
    assert_eq!(ran, Ok(()), "{kind}");
    let call = host.start_job(&buffer);
    let call = call.unwrap_or_else(|| panic!("{kind}: no job"));
    std::thread::spawn(|| call.run())
        .join()
        .unwrap_or_else(|_| panic!("{kind}: the job panicked"));
    host.finish_jobs(&mut buffer);
    // The other one was cancelled.
    assert!(host.start_job(&buffer).is_none(), "{kind}");
    assert_eq!(host.diagnostics(), [], "{kind}");
    let (_, text) = shown(host).unwrap_or_default();
    let start = r#"Ok("{\"name\":\"example.points.job\",\"params\":{\"document\":\""#;
    assert!(text.starts_with(start), "{kind}: {text}");
}

/// Pleat does not wait for native code, and says that it goes on.
fn stops_a_job(host: &mut PluginHost, kind: &str) {
    let mut buffer = abc();
    let ran = host.run_command("example.points.short", &mut buffer);
    assert_eq!(ran, Ok(()), "{kind}");
    let call = host.start_job(&buffer);
    let call = call.unwrap_or_else(|| panic!("{kind}: no job"));
    let panel = host.surfaces().first().map(|surface| surface.id.clone());
    let panel = panel.unwrap_or_default();
    assert_eq!(host.job_state(&panel), JobState::Working, "{kind}");
    host.stop_jobs(&panel, &mut buffer);
    let state = if kind == "native" {
        JobState::Stopping
    } else {
        JobState::None
    };
    assert_eq!(host.job_state(&panel), state, "{kind}");
    std::thread::spawn(|| call.run())
        .join()
        .unwrap_or_else(|_| panic!("{kind}: the job panicked"));
    host.finish_jobs(&mut buffer);
    assert_eq!(host.job_state(&panel), JobState::None, "{kind}");
    let (_, text) = shown(host).unwrap_or_default();
    assert_eq!(text, "Err(Cancelled) true", "{kind}");
}

/// The host panicked in the call of a job. That ends a native plugin.
fn loses_a_job(host: &mut PluginHost, kind: &str) {
    let mut buffer = abc();
    let ran = host.run_command("example.points.short", &mut buffer);
    assert_eq!(ran, Ok(()), "{kind}");
    let call = host.start_job(&buffer);
    call.unwrap_or_else(|| panic!("{kind}: no job")).lose();
    host.finish_jobs(&mut buffer);
    let problems = host.diagnostics().iter().map(|d| &d.problem);
    let lost = Problem::JobLost("example.points.job".to_owned());
    assert_eq!(problems.collect::<Vec<_>>(), [&lost], "{kind}");
    let ran = host.run_command("example.points.short", &mut buffer);
    if kind == "native" {
        let gone = matches!(ran, Err(PluginError::UnknownCommand(_)));
        assert!(gone, "{kind}: {ran:?}");
    } else {
        assert_eq!(ran, Ok(()), "{kind}");
    }
}

/// The text of the first surface that shows one, with its revision.
fn shown(host: &PluginHost) -> Option<(Option<u64>, String)> {
    let surfaces = host.surfaces().into_iter();
    let mut trees = surfaces.filter_map(|surface| surface.tree.as_ref());
    trees
        .next()
        .map(|tree| (tree.revision, tree.nodes[0].text.clone()))
}
