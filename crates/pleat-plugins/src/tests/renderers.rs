//! R-016: a plugin renders a preview of the document, in views.

use pleat_kernel::Buffer;

use super::events::{Code, grants, grants_but, host_with, problems, started};
use super::services::providing;
use super::surfaces::{
    TREE, aim, batch, bind, hex, overlapping, shown, store, update, word, write,
};
use super::{RUN, abc, named_files, trusted};
use crate::{
    Limits, Mode, PluginError, PluginHost, Policy, Problem, Quarantine, RenderReason, Renderer,
    Settings, Status, View, ViewId, ViewMode,
};

const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const B: &str = "example.bbbbb";
const REGISTER: u32 = 0x0201;
const BOTH: &str = r#""preview","split""#;
/// Where the plugin keeps the handles of the views, in the order that they
/// open, and of the document.
const FIRST: usize = 7_400;
const SECOND: usize = 7_408;
const DOCUMENT: usize = 7_416;
const SIZE: (u32, u32) = (320, 200);
/// Returns the input as the message of an error.
const ECHO: &str = "(drop (call $error_set (local.get $call) (i32.const 8000) (local.get $length)))
    (return (i32.const 1))";

/// The input that registers the renderer `example.upper.<id>` for Markdown.
fn input(id: &str, modes: &str) -> String {
    format!(
        r#"{{"point":"renderer","id":"example.upper.{id}","title":"T","languages":["markdown"],"modes":[{modes}],"styles":["text","code"]}}"#
    )
}

/// Reads the input of a render to 8000, and keeps the handles that it has at
/// the first render of each view.
fn keep() -> String {
    let before =
        r#"{"surface":"0000000000000000","reason":"open","width":320,"height":200,"document":""#;
    format!(
        "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
           (i32.const 4000) (i32.const 1000)))
         (if (i64.eqz (i64.load (i32.const {SECOND})))
           (then
             (if (i64.eqz (i64.load (i32.const {FIRST})))
               (then {} {})
               (else {}))))",
        hex(8_012, FIRST),
        hex(8_000 + before.len(), DOCUMENT),
        hex(8_012, SECOND)
    )
}

/// A plugin with one renderer, which runs `render`.
fn renders(modes: &str, render: &str) -> Code {
    let mut code = Code {
        render: keep() + render,
        ..Code::default()
    };
    code.activate = code.request(REGISTER, &input("view", modes));
    code
}

/// The plugin with the identifier `id` in its texts too.
fn build(mut code: Code, id: &str) -> Vec<u8> {
    code.data = code.data.replace(UPPER, id);
    code.build(id)
}

/// Makes the tree at `at` one of the document, in `revision`, for the view
/// whose handle is at `view`.
fn of_view(at: usize, view: usize, revision: u64) -> String {
    format!(
        "{} (i64.store (i32.const {}) (i64.load (i32.const {DOCUMENT}))) {}",
        aim(at, view),
        at + 24,
        store(at + 32, revision)
    )
}

/// A plugin that answers with the text "hello" for its first view.
fn hello() -> Code {
    let length = word("hello").len();
    let mut code = renders(BOTH, &(of_view(TREE, FIRST, 1) + &write(TREE, length)));
    code.bytes(TREE, &word("hello"));
    code
}

fn open(host: &mut PluginHost, mode: ViewMode, buffer: &mut Buffer) -> ViewId {
    let view = host.open_view("markdown", mode, buffer);
    view.unwrap_or_else(|error| panic!("{error}"))
}

fn view(host: &PluginHost, id: ViewId) -> &View {
    let mut views = host.views().iter();
    let view = views.find(|view| view.id == id);
    view.unwrap_or_else(|| panic!("there is no view {id:?}"))
}

/// What the plugin received, from a render that echoes it.
fn received(
    host: &mut PluginHost,
    id: ViewId,
    reason: RenderReason,
    buffer: &mut Buffer,
) -> String {
    match host.render_view(id, reason, SIZE, buffer) {
        Err(PluginError::Failed { status: 1, message }) => message,
        other => panic!("{other:?}"),
    }
}

/// The digits of the surface's handle in the input of a render.
fn handle(input: &str) -> &str {
    &input[12..28]
}

fn failed(status: Status) -> PluginError {
    PluginError::Failed {
        status: status.code(),
        message: String::new(),
    }
}

fn none(mode: ViewMode) -> PluginError {
    PluginError::NoRenderer {
        language: "markdown".to_owned(),
        mode,
    }
}

#[test]
fn a_renderer_is_registered_as_it_was_written() {
    let mut host = started(&[renders(BOTH, "").build(UPPER)]);
    let expected = Renderer {
        id: "example.upper.view".to_owned(),
        title: "T".to_owned(),
        languages: vec!["markdown".to_owned()],
        modes: vec![ViewMode::Preview, ViewMode::Split],
        styles: vec!["text".to_owned(), "code".to_owned()],
    };
    assert_eq!(host.renderers(), [&expected]);
    assert_eq!((host.surfaces().len(), host.views().len()), (0, 0));
    host.disable(UPPER, &mut abc());
    assert_eq!(host.renderers(), [] as [&Renderer; 0]);
    let result = host.open_view("markdown", ViewMode::Split, &mut abc());
    assert_eq!(result, Err(none(ViewMode::Split)));
}

#[test]
fn a_view_receives_its_renderer_mode_and_language() {
    let mut host = started(&[renders(BOTH, ECHO).build(UPPER)]);
    let mut buffer = abc();
    let first = open(&mut host, ViewMode::Split, &mut buffer);
    // Whatever the reason, the first one is `open`.
    let text = received(&mut host, first, RenderReason::Document, &mut buffer);
    let surface = handle(&text).to_owned();
    let (_, document) = text.split_once(r#""document":""#).unwrap_or_default();
    let document = &document[..16];
    let expected = |surface: &str, reason: &str, mode: &str| {
        format!(
            r#"{{"surface":"{surface}","reason":"{reason}","width":320,"height":200,"document":"{document}","revision":1,"renderer":"example.upper.view","mode":"{mode}","language":"markdown"}}"#
        )
    };
    assert_eq!(text, expected(&surface, "open", "split"));
    let again = received(&mut host, first, RenderReason::Document, &mut buffer);
    assert_eq!(again, expected(&surface, "document", "split"));

    // Another view of the same document has another handle.
    let second = open(&mut host, ViewMode::Preview, &mut buffer);
    let other = received(&mut host, second, RenderReason::Open, &mut buffer);
    assert_ne!(handle(&other), surface);
    assert_eq!(other, expected(handle(&other), "open", "preview"));
    // Its failure left both views, and the text.
    assert_eq!(host.views().len(), 2);
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("abc", 0));
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn a_view_shows_the_tree_of_its_renderer() {
    let mut host = started(&[hello().build(UPPER)]);
    let mut buffer = abc();
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    assert_eq!(view(&host, id).tree, None);
    let result = host.render_view(id, RenderReason::Open, SIZE, &mut buffer);
    assert_eq!(result, Ok(()));
    let View {
        renderer,
        mode,
        language,
        tree,
        ..
    } = view(&host, id);
    assert_eq!(tree.as_ref(), Some(&shown(Some(0), "hello")));
    assert_eq!(
        (renderer.as_str(), *mode),
        ("example.upper.view", ViewMode::Preview)
    );
    assert_eq!(language, "markdown");
    // A new revision, for which this plugin has only the old answer.
    assert_eq!(buffer.replace(0..0, "x"), Ok(()));
    match host.render_view(id, RenderReason::Document, SIZE, &mut buffer) {
        Err(PluginError::Output(refusal)) => assert_eq!(refusal.status(), Status::StaleRevision),
        other => panic!("{other:?}"),
    }
    assert_eq!(view(&host, id).tree, Some(shown(Some(0), "hello")));
}

#[test]
fn a_tree_for_a_view_names_its_document() {
    let length = word("hello").len();
    let answer = of_view(TREE, FIRST, 1);
    for (change, status) in [
        (
            store(TREE + 24, 0) + &store(TREE + 32, 0),
            Status::InvalidArgument,
        ),
        (store(TREE + 24, 99), Status::InvalidArgument),
        (store(TREE + 32, 7), Status::StaleRevision),
    ] {
        // As the answer of a render.
        let mut code = renders(BOTH, &format!("{answer} {change} {}", write(TREE, length)));
        code.bytes(TREE, &word("hello"));
        let mut host = started(&[code.build(UPPER)]);
        let mut buffer = abc();
        let id = open(&mut host, ViewMode::Preview, &mut buffer);
        match host.render_view(id, RenderReason::Open, SIZE, &mut buffer) {
            Err(PluginError::Output(refusal)) => assert_eq!(refusal.status(), status, "{change}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(view(&host, id).tree, None);

        // With `surface_update`.
        let mut code = renders(BOTH, "");
        code.bytes(TREE, &word("hello"));
        code.command = format!("{answer} {change} {}", update(TREE, length));
        let mut host = started(&[code.build(UPPER)]);
        let id = open(&mut host, ViewMode::Preview, &mut buffer);
        let empty = host.render_view(id, RenderReason::Open, SIZE, &mut buffer);
        assert!(matches!(empty, Err(PluginError::Output(_))), "{empty:?}");
        let result = host.run_command(RUN, &mut buffer);
        assert_eq!(result, Err(failed(status)), "{change}");
        assert_eq!(view(&host, id).tree, None);
    }
}

/// Two views in one batch: both or none.
#[test]
fn a_batch_shows_a_tree_in_each_view_or_in_none() {
    let both = batch(&[word("ab"), word("cd")]);
    let (first, second) = (TREE + 24, TREE + 104);
    let good = of_view(first, FIRST, 1) + &of_view(second, SECOND, 1);
    let without = store(second + 24, 0) + &store(second + 32, 0);
    for (change, status) in [
        (String::new(), None),
        (without, Some(Status::InvalidArgument)),
        (store(second + 32, 7), Some(Status::StaleRevision)),
    ] {
        let mut code = renders(BOTH, "");
        code.bytes(TREE, &both);
        code.command = format!("{good} {change} {}", update(TREE, both.len()));
        let mut host = started(&[code.build(UPPER)]);
        let mut buffer = abc();
        let views = [ViewMode::Preview, ViewMode::Split].map(|mode| {
            let id = open(&mut host, mode, &mut buffer);
            let empty = host.render_view(id, RenderReason::Open, SIZE, &mut buffer);
            assert!(matches!(empty, Err(PluginError::Output(_))), "{empty:?}");
            id
        });
        let expected = status.map_or(Ok(()), |status| Err(failed(status)));
        assert_eq!(host.run_command(RUN, &mut buffer), expected, "{change}");
        let trees = views.map(|id| view(&host, id).tree.clone());
        let texts = ["ab", "cd"].map(|text| status.is_none().then(|| shown(Some(0), text)));
        assert_eq!(trees, texts, "{change}");
    }
}

/// The plugin sends a tree for a view that it knew.
#[test]
fn the_handle_of_a_view_ends_with_it() {
    let length = word("hello").len();
    let command = aim(TREE, FIRST) + &bind(TREE) + &update(TREE, length);
    let start = || {
        let mut code = hello();
        code.command.clone_from(&command);
        let mut host = started(&[code.build(UPPER)]);
        let mut buffer = abc();
        let id = open(&mut host, ViewMode::Preview, &mut buffer);
        let result = host.render_view(id, RenderReason::Open, SIZE, &mut buffer);
        assert_eq!(result, Ok(()));
        assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
        (host, buffer, id)
    };
    let stale = Err(failed(Status::StaleHandle));

    let (mut host, mut buffer, id) = start();
    host.close_view(id);
    assert_eq!(host.views(), []);
    assert_eq!(host.run_command(RUN, &mut buffer), stale);
    let closed = host.render_view(id, RenderReason::Open, SIZE, &mut buffer);
    assert_eq!(closed, Err(PluginError::ViewClosed));
    let closed = host.change_view(id, ViewMode::Split, &mut buffer);
    assert_eq!(closed, Err(PluginError::ViewClosed));

    let (mut host, _, id) = start();
    host.close_document();
    assert_eq!(host.views(), []);
    assert_eq!(host.run_command(RUN, &mut abc()), stale);
    let closed = host.render_view(id, RenderReason::Open, SIZE, &mut abc());
    assert_eq!(closed, Err(PluginError::ViewClosed));

    // The view stays when its plugin stops, but shows nothing.
    let (mut host, mut buffer, id) = start();
    host.disable(UPPER, &mut buffer);
    assert_eq!(view(&host, id).tree, None);
    let gone = host.render_view(id, RenderReason::Update, SIZE, &mut buffer);
    assert_eq!(gone, Err(none(ViewMode::Preview)));
}

#[test]
fn a_new_instance_gets_a_new_handle() {
    let trap = Code {
        command: "unreachable".to_owned(),
        ..renders(BOTH, ECHO)
    };
    let mut host = started(&[trap.build(UPPER)]);
    let mut buffer = abc();
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let first = received(&mut host, id, RenderReason::Open, &mut buffer);
    let result = host.run_command(RUN, &mut buffer);
    assert!(matches!(result, Err(PluginError::Trap(_))), "{result:?}");
    let second = received(&mut host, id, RenderReason::Update, &mut buffer);
    assert_ne!(handle(&first), handle(&second));
    assert!(second.contains(r#""reason":"open""#), "{second}");
    let third = received(&mut host, id, RenderReason::Update, &mut buffer);
    assert_eq!(handle(&second), handle(&third));
    assert!(third.contains(r#""reason":"update""#), "{third}");
}

/// `example.aaaaa`, whose service says how often it was called.
fn counter() -> Vec<u8> {
    let mut code = providing(A);
    code.bytes(9_500, br#"{"n":0}"#);
    code.service = format!(
        "(i32.store8 (i32.const 9505)
           (i32.add (i32.load8_u (i32.const 9505)) (i32.const 1)))
         {}",
        write(9_500, 7)
    );
    code.build(A)
}

/// The next instance may register something else under the same name: it asks
/// another plugin whether it is the first one.
#[test]
fn a_view_follows_what_a_new_instance_registers() {
    for (old, new, styles) in [
        (r#""text","code""#, r#""text"       "#, Some(1)),
        (r#"["markdown"]"#, r#"["markdowm"]"#, None),
        (BOTH, r#""split"          "#, None),
    ] {
        assert_eq!(old.len(), new.len());
        let first = input("view", BOTH);
        let mut code = renders(BOTH, ECHO);
        code.activate = String::new();
        let one = code.request(REGISTER, &first);
        let two = code.request(REGISTER, &first.replace(old, new));
        let find = code.find("example.aaaaa.echo", "^1");
        let call = code.call("next", "{}");
        code.activate = format!(
            "{find} {call}
             (drop (call $result_read (local.get $call) (i32.const 0) (i32.const 9000)
               (i32.const 100) (i32.const 1000)))
             (if (i32.eq (i32.load8_u (i32.const 9005)) (i32.const 49))
               (then {one}) (else {two}))"
        );
        code.command = "unreachable".to_owned();
        let mut host = started(&[counter(), code.build(UPPER)]);
        let mut buffer = abc();
        let id = open(&mut host, ViewMode::Preview, &mut buffer);
        let _ = received(&mut host, id, RenderReason::Open, &mut buffer);
        assert_eq!(view(&host, id).styles.len(), 2);
        assert!(host.run_command(RUN, &mut buffer).is_err());
        if let Some(styles) = styles {
            let _ = received(&mut host, id, RenderReason::Update, &mut buffer);
            assert_eq!(view(&host, id).styles.len(), styles);
        } else {
            let result = host.render_view(id, RenderReason::Update, SIZE, &mut buffer);
            assert_eq!(result, Err(none(ViewMode::Preview)), "{new}");
        }
    }
}

#[test]
fn a_change_of_the_mode_keeps_the_view_of_the_same_renderer() {
    let mut host = started(&[renders(BOTH, ECHO).build(UPPER)]);
    let mut buffer = abc();
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let first = received(&mut host, id, RenderReason::Open, &mut buffer);
    let changed = host.change_view(id, ViewMode::Split, &mut buffer);
    assert_eq!(changed, Ok(id));
    let second = received(&mut host, id, RenderReason::Resize, &mut buffer);
    let expected = first
        .replace(r#""reason":"open""#, r#""reason":"resize""#)
        .replace(r#""mode":"preview""#, r#""mode":"split""#);
    assert_eq!(second, expected);
}

#[test]
fn a_change_of_the_mode_moves_the_view_to_the_renderer_that_has_it() {
    let files = [
        build(renders(r#""preview""#, ECHO), A),
        build(renders(r#""split""#, ECHO), B),
    ];
    let mut host = started(&files);
    let mut buffer = abc();
    let old = open(&mut host, ViewMode::Preview, &mut buffer);
    let first = received(&mut host, old, RenderReason::Open, &mut buffer);
    assert!(first.contains("example.aaaaa.view"), "{first}");
    let changed = host.change_view(old, ViewMode::Split, &mut buffer);
    let new = changed.unwrap_or_else(|error| panic!("{error}"));
    assert_ne!(old, new);
    assert_eq!(host.views().len(), 1);
    let second = received(&mut host, new, RenderReason::Resize, &mut buffer);
    assert!(second.contains(r#""reason":"open""#), "{second}");
    assert!(second.contains("example.bbbbb.view"), "{second}");

    // Without a renderer for the mode, the view stays as it is.
    let mut host = started(&files[..1]);
    let id = open(&mut host, ViewMode::Preview, &mut buffer);
    let result = host.change_view(id, ViewMode::Split, &mut buffer);
    assert_eq!(result, Err(none(ViewMode::Split)));
    assert_eq!(view(&host, id).mode, ViewMode::Preview);
}

#[test]
fn two_plugins_for_one_language_give_one_answer_and_a_diagnostic() {
    let a = || build(renders(BOTH, ""), A);
    let b = || build(renders(r#""split""#, ""), B);
    for files in [[a(), b()], [b(), a()]] {
        let mut host = started(&files);
        // Only one has this mode.
        let id = open(&mut host, ViewMode::Preview, &mut abc());
        assert_eq!(view(&host, id).renderer, "example.aaaaa.view");
        assert_eq!(host.diagnostics(), []);
        for _ in 0..2 {
            let id = open(&mut host, ViewMode::Split, &mut abc());
            assert_eq!(view(&host, id).renderer, "example.aaaaa.view");
        }
        let problem = Problem::Renderer {
            id: "example.bbbbb.view".to_owned(),
            language: "markdown".to_owned(),
            mode: ViewMode::Split,
            used: "example.aaaaa.view".to_owned(),
        };
        assert_eq!(problems(&host), [(B, &problem)]);
        assert_eq!(
            problem.to_string(),
            "Pleat does not use its renderer \"example.bbbbb.view\" for \"markdown\" as split: \
             \"example.aaaaa.view\" of another plugin is for the same documents"
        );
    }
}

#[test]
fn a_lazy_plugin_gives_the_same_renderer_as_an_eager_one() {
    let with = |id, trigger: &str| {
        let mut code = renders(BOTH, "");
        code.triggers = format!(r#", "{trigger}""#);
        build(code, id)
    };
    let files = [with(A, "on_view:split"), with(B, "on_language:markdown")];
    for (mode, lazy) in [(ViewMode::Split, A), (ViewMode::Preview, B)] {
        let settings = trusted(&files, |_| Mode::Lazy);
        let quarantine = Quarantine::default();
        let files = named_files(&files);
        let mut host = PluginHost::new(files, &Policy::Digest, &quarantine, |id| Settings {
            grants: grants(),
            ..settings(id)
        });
        host.start(&mut abc());
        let id = open(&mut host, mode, &mut abc());
        assert_eq!(view(&host, id).renderer, format!("{lazy}.view"));
    }
    let mut host = started(&files[..1]);
    let other = host.open_view("rust", ViewMode::Split, &mut abc());
    assert!(
        matches!(other, Err(PluginError::NoRenderer { .. })),
        "{other:?}"
    );
}

#[test]
fn a_renderer_needs_both_capabilities() {
    for (missing, count) in [("document.edit", 1), ("document.read", 0), ("ui.render", 0)] {
        let files = [renders(BOTH, "").build(UPPER)];
        let settings = trusted(&files, |_| Mode::Eager);
        let quarantine = Quarantine::default();
        let files = named_files(&files);
        let mut host = PluginHost::new(files, &Policy::Digest, &quarantine, |id| Settings {
            grants: grants_but(missing),
            ..settings(id)
        });
        host.start(&mut abc());
        assert_eq!(host.renderers().len(), count, "{missing}");
        let denied = [(UPPER, &Problem::Start(failed(Status::Denied)))];
        assert_eq!(problems(&host), denied[count..], "{missing}");
    }
}

#[test]
fn a_registration_of_a_renderer_follows_the_document() {
    let good = input("new", BOTH);
    let languages = |list: &str| good.replace(r#"["markdown"]"#, &format!("[{list}]"));
    let many = |count: usize| {
        let names: Vec<_> = (0..count).map(|index| format!("\"l{index}\"")).collect();
        names.join(",")
    };
    let styles = |count| good.replace(r#""text","code""#, &vec![r#""a""#; count].join(","));
    let limit = Some(Status::LimitExceeded);
    let invalid = Some(Status::InvalidArgument);
    let json = Some(Status::BadJson);
    for (input, status) in [
        (good.clone(), None),
        (input("new", r#""split""#), None),
        (input("new", ""), invalid),
        (input("new", r#""split","split""#), invalid),
        (input("new", r#""source""#), invalid),
        (input("new", "1"), json),
        (languages(""), invalid),
        (languages(r#""a","b","a""#), invalid),
        (languages(r#""A""#), json),
        (languages(&many(256)), None),
        (languages(&many(257)), limit),
        (styles(256), None),
        (styles(257), limit),
        (good.replace("\"title\"", "\"name\""), json),
        (good.replace("\"modes\"", "\"mode\""), json),
        (good.replace("upper.new", "other.new"), json),
        (good.replace("upper.new", "upper.view"), invalid),
        (good.replace("upper.new", "upper.run"), invalid),
    ] {
        let mut code = renders(BOTH, "");
        code.command = code.request(REGISTER, &input);
        let mut host = started(&[code.build(UPPER)]);
        let expected = status.map_or(Ok(()), |status| Err(failed(status)));
        let count = 1 + usize::from(expected.is_ok());
        assert_eq!(host.run_command(RUN, &mut abc()), expected, "{input}");
        assert_eq!(host.renderers().len(), count, "{input}");
    }
    // Nothing else can take its name.
    let mut code = renders(BOTH, "");
    let command = r#"{"point":"command","id":"example.upper.view","title":"T"}"#;
    code.command = code.request(REGISTER, command);
    let mut host = started(&[code.build(UPPER)]);
    let taken = Err(failed(Status::InvalidArgument));
    assert_eq!(host.run_command(RUN, &mut abc()), taken);
}

/// The trees of its views count towards what a plugin keeps, and so do its
/// renderers.
#[test]
fn views_and_renderers_take_limited_memory() {
    let limits = |message| {
        move |_: &str| Limits {
            message,
            ..Limits::default()
        }
    };
    let mut code = renders(BOTH, "");
    let many: Vec<_> = (0..80).map(|index| format!("\"l{index}\"")).collect();
    let long = |id| input(id, BOTH).replace("\"markdown\"", &many.join(","));
    code.command = code.request(REGISTER, &long("one")) + &code.request(REGISTER, &long("two"));
    let files = [code.build(UPPER)];
    let mut host = host_with(&files, &Quarantine::default(), limits(4_000));
    host.start(&mut abc());
    let full = Err(failed(Status::LimitExceeded));
    assert_eq!(host.run_command(RUN, &mut abc()), full);

    // 16 times the limit of a message holds the tree of one view, not of two.
    let second = format!(
        "(if (i64.eqz (i64.load (i32.const {SECOND})))
           (then {}) (else {}))",
        of_view(TREE, FIRST, 1),
        of_view(TREE, SECOND, 1)
    );
    // About 100,000 bytes in memory, but a short record.
    let tree = overlapping(100, 1_000);
    let mut code = renders(BOTH, &(second + &write(TREE, tree.len())));
    code.bytes(TREE, &tree);
    let files = [code.build(UPPER)];
    let mut host = host_with(&files, &Quarantine::default(), limits(10_000));
    host.start(&mut abc());
    let mut buffer = abc();
    let results = [ViewMode::Preview, ViewMode::Split].map(|mode| {
        let id = open(&mut host, mode, &mut buffer);
        let result = host.render_view(id, RenderReason::Open, SIZE, &mut buffer);
        result.map_err(|error| match error {
            PluginError::Output(refusal) => Some(refusal.status()),
            _ => None,
        })
    });
    assert_eq!(results, [Ok(()), Err(Some(Status::LimitExceeded))]);
}
