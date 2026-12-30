//! R-016, R-017: a plugin describes panels and surfaces.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use pleat_kernel::Buffer;

use super::events::{Code, grants_but, host_with, patient, problems, started};
use super::services::{KNOW, OK, edit, ignore};
use super::{RUN, abc, named_files, trusted};
use crate::{
    Did, ImageFolder, Limit, Limits, Mode, Node, NodeKind, PluginError, PluginHost, Policy,
    Problem, Quarantine, RenderReason, RenderTarget, Settings, Side, Status, Surface, SurfaceKind,
    TextStyle, Tree,
};

const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const PANEL: &str = "example.upper.panel";
/// Bound to the document.
const VIEW: &str = "example.upper.aview";
const SERVICE: &str = "example.aaaaa.echo";
const REGISTER: u32 = 0x0201;
const ROOT: u32 = u32::MAX;
/// Where the trees are, and where the handles of the two surfaces are kept.
pub const TREE: usize = 14_000;
const OTHER: usize = 16_000;
const PANEL_HANDLE: usize = 7_400;
const VIEW_HANDLE: usize = 7_408;

/// The kind, the parent, the value, the style and the text of a node.
pub type Raw<'a> = (u32, u32, u32, u32, &'a str);

/// A tree without a surface and a document.
pub fn record(nodes: &[Raw<'_>]) -> Vec<u8> {
    let int = |value: usize| u32::try_from(value).unwrap_or(0).to_le_bytes();
    let mut text = 48 + nodes.len() * 24;
    let size = text + nodes.iter().map(|node| node.4.len()).sum::<usize>();
    let mut bytes = b"PRND\x01\0\0\0".to_vec();
    bytes.extend(int(size));
    bytes.extend([0; 28]);
    bytes.extend(int(nodes.len()));
    bytes.extend([0; 4]);
    for (kind, parent, value, style, words) in nodes {
        for int in [*kind, *parent, *style, *value] {
            bytes.extend(int.to_le_bytes());
        }
        bytes.extend(int(if words.is_empty() { 0 } else { text }));
        bytes.extend(int(words.len()));
        text += words.len();
    }
    for node in nodes {
        bytes.extend(node.4.as_bytes());
    }
    bytes
}

/// A tree of one text.
pub fn word(text: &str) -> Vec<u8> {
    record(&[(3, ROOT, 0, 0, text)])
}

/// The same as the host shows it.
pub fn shown(revision: Option<u64>, text: &str) -> Tree {
    Tree {
        revision,
        nodes: vec![Node {
            kind: NodeKind::Text(TextStyle::PLAIN),
            parent: None,
            style: 0,
            text: text.to_owned(),
        }],
    }
}

impl Code {
    pub fn bytes(&mut self, at: usize, bytes: &[u8]) {
        let mut data = String::new();
        for byte in bytes {
            let _ = write!(data, "\\{byte:02x}");
        }
        let _ = writeln!(self.data, "(data (i32.const {at}) \"{data}\")");
    }

    /// Registers a panel or a surface and keeps its handle at `keep`.
    fn surface(&mut self, keep: usize, input: &str) -> String {
        self.request(REGISTER, input)
            + "(drop (call $result_read (local.get $call) (i32.const 0) (i32.const 8000)
                 (i32.const 100) (i32.const 1000)))"
            + &hex(8_011, keep)
    }
}

/// Puts the handle whose digits are at `from` at `to`.
pub fn hex(from: usize, to: usize) -> String {
    let mut code = format!("(i64.store (i32.const {to}) (i64.const 0))");
    for at in from..from + 16 {
        let digit = format!("(i64.load8_u (i32.const {at}))");
        let _ = write!(
            code,
            "(i64.store (i32.const {to}) (i64.add
               (i64.shl (i64.load (i32.const {to})) (i64.const 4))
               (i64.sub {digit} (select (i64.const 87) (i64.const 48)
                 (i64.gt_u {digit} (i64.const 57))))))"
        );
    }
    code
}

fn input(point: &str, id: &str, more: &str) -> String {
    format!(r#"{{"point":"{point}","id":"{id}","title":"T","styles":["text","code"]{more}}}"#)
}

/// A plugin with a panel and a surface that is bound to the document.
fn plugin() -> Code {
    let mut code = Code::default();
    code.activate = code.surface(PANEL_HANDLE, &input("panel", PANEL, ""))
        + &code.surface(
            VIEW_HANDLE,
            &input("surface", VIEW, r#","document_bound":true"#),
        );
    code
}

/// Makes the tree at `tree` one of the surface whose handle is at `handle`.
pub fn aim(tree: usize, handle: usize) -> String {
    format!(
        "(i64.store (i32.const {}) (i64.load (i32.const {handle})))",
        tree + 16
    )
}

/// Makes the tree at `tree` one of the document of a command.
pub fn bind(tree: usize) -> String {
    format!(
        "(drop (call $input_read (local.get $call) (i32.const 16)
           (i32.const {}) (i32.const 16) (i32.const 1000)))",
        tree + 24
    )
}

pub fn store(at: usize, value: u64) -> String {
    format!("(i64.store (i32.const {at}) (i64.const {value}))")
}

/// Sends the `length` bytes at `at` with `surface_update`.
pub fn update(at: usize, length: usize) -> String {
    format!(
        "(global.set $status (call $request (local.get $call) (i32.const 0x0103)
           (i32.const {at}) (i32.const {length}) (i32.const 1000)))
         (if (global.get $status) (then (return (global.get $status))))\n"
    )
}

pub fn write(at: usize, length: usize) -> String {
    format!("(drop (call $output_write (local.get $call) (i32.const {at}) (i32.const {length})))")
}

fn tree<'a>(host: &'a PluginHost, id: &str) -> Option<&'a Tree> {
    let surfaces = host.surfaces();
    let surface = surfaces.into_iter().find(|surface| surface.id == id);
    let surface = surface.unwrap_or_else(|| panic!("there is no surface {id}"));
    surface.tree.as_ref()
}

fn failed(status: Status) -> PluginError {
    PluginError::Failed {
        status: status.code(),
        message: String::new(),
    }
}

fn open(host: &mut PluginHost, id: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
    host.render_surface(id, RenderReason::Open, (320, 200), buffer)
}

/// Makes the tree at [`TREE`] one of the view, whose `render` this is: the
/// handle in its input, and `revision`.
fn answer_view(length: usize, revision: u64) -> String {
    let before =
        r#"{"surface":"0000000000000000","reason":"open","width":320,"height":200,"document":""#;
    format!(
        "(drop (call $input_read (local.get $call) (i32.const {}) (i32.const 8000)
           (i32.const 16) (i32.const 1000)))
         {} {} {} {}",
        before.len(),
        hex(8_000, TREE + 24),
        store(TREE + 32, revision),
        aim(TREE, VIEW_HANDLE),
        write(TREE, length)
    )
}

#[test]
fn a_command_shows_a_tree_on_a_panel() {
    let mut code = plugin();
    let nodes = [
        (1, ROOT, 0, 0, ""),
        (3, 0, 0, 1, "h\u{e9}"),
        (4, 0, 2, 0, ""),
        (8, 2, 0, 0, "a.png"),
        (5, 0, 1, 0, ""),
        (6, 4, 0, 0, ""),
        (7, 5, 0, 1, ""),
        (2, 6, 0, 0, ""),
    ];
    let first = record(&nodes);
    code.bytes(TREE, &first);
    code.bytes(OTHER, &word("second"));
    code.command = format!(
        "(if (i64.eqz (i64.load (i32.const 7000)))
           (then (i64.store (i32.const 7000) (i64.const 1))
             {} {} (return (i32.const 0))))
         {} {}",
        aim(TREE, PANEL_HANDLE),
        update(TREE, first.len()),
        aim(OTHER, PANEL_HANDLE),
        update(OTHER, word("second").len())
    );
    let mut host = started(&[code.build(UPPER)]);
    let surfaces = host.surfaces();
    let [panel, view] = surfaces[..] else {
        panic!("{surfaces:?}");
    };
    assert_eq!((panel.id.as_str(), panel.kind), (PANEL, SurfaceKind::Panel));
    assert_eq!((view.id.as_str(), view.kind), (VIEW, SurfaceKind::Surface));
    assert_eq!((panel.document_bound, view.document_bound), (false, true));
    assert_eq!((panel.title.as_str(), &panel.tree), ("T", &None));
    assert_eq!(panel.styles, ["text", "code"]);

    let mut buffer = abc();
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    let node = |kind, parent, style, text: &str| Node {
        kind,
        parent,
        style,
        text: text.to_owned(),
    };
    let expected = Tree {
        revision: None,
        nodes: vec![
            node(NodeKind::Column, None, 0, ""),
            node(NodeKind::Text(TextStyle::PLAIN), Some(0), 1, "h\u{e9}"),
            node(NodeKind::Border(2), Some(0), 0, ""),
            node(NodeKind::Image(ImageFolder::Plugin), Some(2), 0, "a.png"),
            node(NodeKind::Table(1), Some(0), 0, ""),
            node(NodeKind::TableRow, Some(4), 0, ""),
            node(NodeKind::TableCell, Some(5), 1, ""),
            node(NodeKind::Row, Some(6), 0, ""),
        ],
    };
    assert_eq!(tree(&host, PANEL), Some(&expected));
    assert_eq!(tree(&host, VIEW), None);
    // The next one replaces it.
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(tree(&host, PANEL), Some(&shown(None, "second")));
    assert_eq!(buffer.revision(), 0);
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn a_plugin_shows_a_tree_as_it_starts() {
    let mut code = plugin();
    code.bytes(TREE, &word("hello"));
    code.activate += &(aim(TREE, PANEL_HANDLE) + &update(TREE, word("hello").len()));
    let host = started(&[code.build(UPPER)]);
    assert_eq!(tree(&host, PANEL), Some(&shown(None, "hello")));

    // There is no document yet, so no tree can be of one.
    let mut code = plugin();
    code.bytes(TREE, &word("hello"));
    code.activate += &(store(TREE + 24, 1) + &store(TREE + 32, 1) + &aim(TREE, VIEW_HANDLE));
    code.activate += &update(TREE, word("hello").len());
    let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), |_| {
        Limits::default()
    });
    host.start(&mut abc());
    let stale = Problem::Start(failed(Status::StaleHandle));
    assert_eq!(problems(&host), [(UPPER, &stale)]);
    assert_eq!(host.surfaces().len(), 0);
}

/// These trees in one batch.
pub fn batch(trees: &[Vec<u8>]) -> Vec<u8> {
    let mut batch = b"PBAT\x01\0\0\0\0\0\0\0\0\0\0\0PRND".to_vec();
    let int = |value: usize| u32::try_from(value).unwrap_or(0).to_le_bytes();
    batch.extend(int(trees.len()));
    for tree in trees {
        batch.extend(tree);
        batch.resize(batch.len().next_multiple_of(8), 0);
    }
    let size = int(batch.len());
    batch[8..12].copy_from_slice(&size);
    batch
}

#[test]
fn a_batch_shows_a_tree_on_each_surface_or_on_none() {
    let batch = batch(&[word("ab"), word("cd")]);
    assert_eq!(batch.len(), 184);
    let (first, second) = (TREE + 24, TREE + 104);
    let both = aim(first, PANEL_HANDLE) + &aim(second, VIEW_HANDLE);
    let twice = aim(first, PANEL_HANDLE) + &aim(second, PANEL_HANDLE);
    // A style that the second surface does not have.
    let style = both.clone() + &format!("(i32.store (i32.const {}) (i32.const 2))", second + 56);
    for (change, status) in [
        (both.clone(), None),
        (twice, Some(Status::InvalidArgument)),
        (style, Some(Status::InvalidArgument)),
        (both + &store(second + 16, 99), Some(Status::StaleHandle)),
    ] {
        let mut code = plugin();
        code.bytes(TREE, &batch);
        // It names the item in the message, and the result is empty.
        let says = "(then (drop (call $error_get (local.get $call) (i32.const 8000)
              (i32.const 4000) (i32.const 1000)))
            (drop (call $error_set (local.get $call) (i32.const 8000) (i32.const 7)))
            (return (global.get $status)))";
        let update = update(TREE, 184).replace("(then (return (global.get $status)))", says);
        code.command =
            change + &update + "(if (i32.load (i32.const 1000)) (then (return (i32.const 1))))";
        let mut host = started(&[code.build(UPPER)]);
        let result = host.run_command(RUN, &mut abc());
        if let Some(status) = status {
            let error = PluginError::Failed {
                status: status.code(),
                message: "item 1:".to_owned(),
            };
            assert_eq!(result, Err(error));
            assert_eq!((tree(&host, PANEL), tree(&host, VIEW)), (None, None));
        } else {
            assert_eq!(result, Ok(()));
            assert_eq!(tree(&host, PANEL), Some(&shown(None, "ab")));
            assert_eq!(tree(&host, VIEW), Some(&shown(None, "cd")));
        }
    }
}

#[test]
fn a_tree_that_names_something_else_changes_nothing() {
    let length = word("new").len();
    let style = format!("(i32.store (i32.const {}) (i32.const 2))", TREE + 56);
    let bound = bind(TREE);
    for (change, status) in [
        (store(TREE + 16, 99), Status::StaleHandle),
        (store(TREE + 16, 0), Status::StaleHandle),
        (style.clone(), Status::InvalidArgument),
        // The surface comes before its styles, and those before the document
        // and the revision.
        (store(TREE + 16, 99) + &style, Status::StaleHandle),
        (
            bound.clone() + &store(TREE + 24, 99) + &style,
            Status::InvalidArgument,
        ),
        (
            bound.clone() + &store(TREE + 24, 99) + &store(TREE + 32, 7),
            Status::StaleHandle,
        ),
        (bound + &store(TREE + 32, 7), Status::StaleRevision),
        // No tree at all.
        (store(TREE, 0), Status::BadMagic),
    ] {
        let mut code = plugin();
        code.bytes(OTHER, &word("old"));
        code.bytes(TREE, &word("new"));
        code.activate += &(aim(OTHER, PANEL_HANDLE) + &update(OTHER, length));
        code.command = aim(TREE, PANEL_HANDLE) + &change + &update(TREE, length);
        let mut host = started(&[code.build(UPPER)]);
        assert_eq!(host.run_command(RUN, &mut abc()), Err(failed(status)));
        assert_eq!(tree(&host, PANEL), Some(&shown(None, "old")), "{change}");
    }
}

#[test]
fn a_surface_belongs_to_its_plugin() {
    let mut first = plugin();
    first.bytes(TREE, &word("mine"));
    // The handles count from 1: this tries all of the other plugin.
    first.command = (1..20).fold(String::new(), |code, handle| {
        code + &store(TREE + 16, handle) + &ignore(&update(TREE, word("mine").len()))
    });
    let mut second = plugin();
    second.data = second.data.replace(UPPER, A);
    let mut host = started(&[first.build(UPPER), second.build(A)]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    assert_eq!(tree(&host, PANEL), Some(&shown(None, "mine")));
    assert_eq!(tree(&host, "example.aaaaa.panel"), None);
    // Its images are beside its file.
    for (index, folder) in ["one", "two"].iter().enumerate() {
        host.plugins[index].path = Path::new(folder).join("a.wasm");
    }
    assert_eq!(host.folder_of(PANEL), Some(Path::new("one")));
    assert_eq!(
        host.folder_of("example.aaaaa.aview"),
        Some(Path::new("two"))
    );
    assert_eq!(host.folder_of("example.aaaaa.none"), None);
    // And it goes with it.
    host.disable(UPPER, &mut abc());
    assert_eq!(host.folder_of(PANEL), None);
    let left: Vec<_> = host.surfaces().iter().map(|s| s.id.as_str()).collect();
    assert_eq!(left, ["example.aaaaa.panel", "example.aaaaa.aview"]);
}

/// Section 8.8: a tree is of the text as it is after the commit.
#[test]
fn a_tree_and_an_edit_fit_together() {
    let length = word("view").len();
    let old = bind(TREE) + &aim(TREE, VIEW_HANDLE) + &update(TREE, length);
    let new = bind(TREE) + &aim(TREE, VIEW_HANDLE) + &store(TREE + 32, 2) + &update(TREE, length);
    let edit = KNOW.to_owned() + &edit(1, 'x');
    let commit = |result: &Result<(), PluginError>| match result {
        Err(PluginError::Commit(refusal)) => Some(refusal.status()),
        Err(error) => panic!("{error}"),
        Ok(()) => None,
    };
    for (command, revision) in [
        (old.clone(), Some(0)),
        (edit.clone() + &new, Some(1)),
        // An edit after the tree, unless another tree follows.
        (old.clone() + &edit, None),
        (old + &edit + &new, Some(1)),
    ] {
        let mut code = plugin();
        code.bytes(TREE, &word("view"));
        code.command = command;
        let mut host = started(&[code.build(UPPER)]);
        let mut buffer = abc();
        let result = host.run_command(RUN, &mut buffer);
        let expected = revision.is_none().then_some(Status::StaleRevision);
        assert_eq!(commit(&result), expected);
        let view = revision.map(|_| shown(revision, "view"));
        assert_eq!(tree(&host, VIEW), view.as_ref());
        // The edit is gone too.
        assert_eq!(buffer.revision(), revision.unwrap_or(0));
        assert_eq!(buffer.text() == "xbc", revision == Some(1));
        // Another document has nothing to do with this one.
        host.close_document();
        assert_eq!(tree(&host, VIEW), None);
    }
}

#[test]
fn a_tree_without_a_document_outlives_it() {
    let mut code = plugin();
    code.bytes(TREE, &word("hello"));
    code.activate += &(aim(TREE, PANEL_HANDLE) + &update(TREE, word("hello").len()));
    let mut host = started(&[code.build(UPPER)]);
    host.close_document();
    assert_eq!(tree(&host, PANEL), Some(&shown(None, "hello")));
}

/// The caller shows the text and calls a service, whose edit makes that old.
#[test]
fn the_edit_of_a_provider_makes_a_tree_old() {
    let length = word("view").len();
    let mut provider = Code::default();
    provider.activate = provider.provide(SERVICE, "1.0.0");
    provider.command = KNOW.to_owned();
    provider.service = edit(1, 'z') + OK;
    let mut code = plugin();
    code.bytes(TREE, &word("view"));
    code.command =
        bind(TREE) + &aim(TREE, VIEW_HANDLE) + &update(TREE, length) + &code.use_service(SERVICE);
    let mut host = started(&[code.build(UPPER), provider.build(A)]);
    let mut buffer = abc();
    assert_eq!(host.run_command("example.aaaaa.run", &mut buffer), Ok(()));
    let result = host.run_command(RUN, &mut buffer);
    assert!(
        matches!(&result, Err(PluginError::Commit(r)) if r.status() == Status::StaleRevision),
        "{result:?}"
    );
    assert_eq!((buffer.text().as_str(), tree(&host, VIEW)), ("abc", None));
}

/// A provider shows the text and then traps, so its tree is gone and cannot
/// make its caller's edit fail.
#[test]
fn the_tree_of_an_instance_that_stopped_does_not_count() {
    let length = word("view").len();
    let mut provider = Code::default();
    let view = input(
        "surface",
        "example.aaaaa.aview",
        r#","document_bound":true"#,
    );
    provider.activate = provider.provide(SERVICE, "1.0.0") + &provider.surface(VIEW_HANDLE, &view);
    provider.bytes(TREE, &word("view"));
    provider.command = bind(TREE) + &aim(TREE, VIEW_HANDLE);
    provider.service = format!(
        "(if (i64.ne (i64.load (i32.const 7000)) (i64.const 0)) (then unreachable))
         (i64.store (i32.const 7000) (i64.const 1)) {} {OK}",
        update(TREE, length)
    );
    let mut code = Code::default();
    let call = code.use_service(SERVICE);
    code.command = KNOW.to_owned() + &call + &ignore(&code.use_service(SERVICE)) + &edit(1, 'x');
    let mut host = started(&[code.build(UPPER), provider.build(A)]);
    let mut buffer = abc();
    assert_eq!(host.run_command("example.aaaaa.run", &mut buffer), Ok(()));
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "xbc");
    assert_eq!(tree(&host, "example.aaaaa.aview"), None);
    assert_eq!(host.stores_created(), 3);
}

/// A provider shows "one", then fails after it showed "two".
#[test]
fn a_provider_that_fails_leaves_the_tree_before_it() {
    let length = word("one").len();
    let mut provider = Code::default();
    let panel = input("panel", "example.aaaaa.panel", "");
    provider.activate =
        provider.provide(SERVICE, "1.0.0") + &provider.surface(PANEL_HANDLE, &panel);
    provider.bytes(TREE, &word("one"));
    provider.bytes(OTHER, &word("two"));
    provider.service = format!(
        "(if (i64.ne (i64.load (i32.const 7000)) (i64.const 0))
           (then {} {} (return (i32.const -19))))
         (i64.store (i32.const 7000) (i64.const 1))
         {} {} {OK}",
        aim(OTHER, PANEL_HANDLE),
        update(OTHER, length),
        aim(TREE, PANEL_HANDLE),
        update(TREE, length)
    );
    let mut code = Code::default();
    let call = code.use_service(SERVICE);
    code.command = call + &ignore(&code.use_service(SERVICE));
    let mut host = started(&[code.build(UPPER), provider.build(A)]);
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
    let one = shown(None, "one");
    assert_eq!(tree(&host, "example.aaaaa.panel"), Some(&one));
}

#[test]
fn a_call_that_fails_leaves_the_tree_before_it() {
    for (end, traps) in [("(return (i32.const -19))", false), ("unreachable", true)] {
        let mut code = plugin();
        code.bytes(OTHER, &word("old"));
        code.bytes(TREE, &word("new"));
        code.activate += &(aim(OTHER, PANEL_HANDLE) + &update(OTHER, word("old").len()));
        code.command = aim(TREE, PANEL_HANDLE) + &update(TREE, word("new").len()) + end;
        code.render = aim(TREE, PANEL_HANDLE) + &write(TREE, word("new").len()) + end;
        let mut host = started(&[code.build(UPPER)]);
        let mut buffer = abc();
        assert!(host.run_command(RUN, &mut buffer).is_err());
        assert!(open(&mut host, PANEL, &mut buffer).is_err());
        // After a trap, the plugin starts anew and shows "old" again.
        assert_eq!(tree(&host, PANEL), Some(&shown(None, "old")));
        // Traps of a render count too.
        assert!(open(&mut host, PANEL, &mut buffer).is_err());
        assert_eq!(host.surfaces().is_empty(), traps);
        let unknown = Err(PluginError::UnknownSurface(PANEL.to_owned()));
        assert_eq!(open(&mut host, PANEL, &mut buffer) == unknown, traps);
    }
}

#[test]
fn a_render_receives_its_place_and_answers_with_a_tree() {
    // It says what it received.
    let mut code = plugin();
    code.render = "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
          (i32.const 4000) (i32.const 1000)))
        (drop (call $error_set (local.get $call) (i32.const 8000) (local.get $length)))
        (return (i32.const 1))"
        .to_owned();
    let mut host = started(&[code.build(UPPER)]);
    let mut buffer = abc();
    assert_eq!(buffer.replace(0..0, "x"), Ok(()));
    let mut says = |id, reason, size| match host.render_surface(id, reason, size, &mut buffer) {
        Err(PluginError::Failed { status: 1, message }) => message,
        other => panic!("{other:?}"),
    };
    let panel = |reason, width, height| {
        format!(
            r#","reason":"{reason}","width":{width},"height":{height},"document":null,"revision":0}}"#
        )
    };
    for (reason, name) in [
        (RenderReason::Open, "open"),
        (RenderReason::Resize, "resize"),
        (RenderReason::Update, "update"),
        (RenderReason::Document, "document"),
    ] {
        let text = says(PANEL, reason, (0, u32::MAX));
        assert!(text.starts_with(r#"{"surface":"00000000000000"#), "{text}");
        assert_eq!(text[29..], panel(name, 0, u32::MAX));
    }
    let text = says(VIEW, RenderReason::Open, (320, 200));
    let end = r#","reason":"open","width":320,"height":200,"document":"00000000000000"#;
    assert!(text[29..].starts_with(end), "{text}");
    assert_eq!(text[29 + end.len() + 2..], *r#"","revision":2}"#);

    // The plugin has a handle of the document now, but the panel has not.
    let text = says(PANEL, RenderReason::Open, (320, 200));
    assert_eq!(text[29..], panel("open", 320, 200));

    // The panel answers without a document, the view with it.
    let length = word("hello").len();
    let mut code = plugin();
    code.bytes(TREE, &word("hello"));
    code.render = aim(TREE, PANEL_HANDLE) + &write(TREE, length);
    let mut host = started(&[code.build(UPPER)]);
    assert_eq!(open(&mut host, PANEL, &mut buffer), Ok(()));
    assert_eq!(tree(&host, PANEL), Some(&shown(None, "hello")));
    let mut code = plugin();
    code.bytes(TREE, &word("hello"));
    code.render = answer_view(length, 2);
    let mut host = started(&[code.build(UPPER)]);
    assert_eq!(open(&mut host, VIEW, &mut buffer), Ok(()));
    assert_eq!(tree(&host, VIEW), Some(&shown(Some(1), "hello")));
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn an_answer_for_something_else_shows_nothing() {
    let length = word("hello").len();
    let panel = aim(TREE, PANEL_HANDLE) + &write(TREE, length);
    let know = "(i64.store (i32.const 144) (i64.load (i32.const 14024)))";
    for (id, render, status) in [
        (PANEL, String::new(), Status::BadSize),
        (PANEL, write(TREE, 60), Status::BadSize),
        (PANEL, panel.clone() + &panel, Status::BadSize),
        // A batch.
        (
            PANEL,
            store(TREE, 0x0001_5441_4250) + &panel,
            Status::BadMagic,
        ),
        // The other surface; a document where there is none, and none where
        // there is one.
        (VIEW, panel.clone(), Status::InvalidArgument),
        (
            PANEL,
            store(TREE + 24, 1) + &store(TREE + 32, 1) + &panel,
            Status::InvalidArgument,
        ),
        (
            VIEW,
            aim(TREE, VIEW_HANDLE) + &write(TREE, length),
            Status::InvalidArgument,
        ),
        // The other surface, with the right document.
        (
            VIEW,
            answer_view(length, 1).replace(&aim(TREE, VIEW_HANDLE), &aim(TREE, PANEL_HANDLE)),
            Status::InvalidArgument,
        ),
        // A style that is not there, and another document.
        (
            PANEL,
            format!("(i32.store (i32.const {}) (i32.const 2))", TREE + 56) + &panel,
            Status::InvalidArgument,
        ),
        (
            VIEW,
            answer_view(length, 1).replace(
                &aim(TREE, VIEW_HANDLE),
                &(aim(TREE, VIEW_HANDLE) + &store(TREE + 24, 99)),
            ),
            Status::StaleHandle,
        ),
        (VIEW, answer_view(length, 7), Status::StaleRevision),
        // It edits the text and answers for the one before.
        (
            VIEW,
            answer_view(length, 1) + know + &edit(1, 'x'),
            Status::StaleRevision,
        ),
    ] {
        let mut code = plugin();
        code.bytes(TREE, &word("hello"));
        code.render.clone_from(&render);
        let mut host = started(&[code.build(UPPER)]);
        let mut buffer = abc();
        // It answered, so this is no reason for quarantine.
        for _ in 0..4 {
            match open(&mut host, id, &mut buffer) {
                Err(PluginError::Output(refusal)) => assert_eq!(refusal.status(), status),
                other => panic!("{other:?} {render}"),
            }
        }
        assert_eq!((tree(&host, id), buffer.revision()), (None, 0));
        assert_eq!(host.diagnostics(), []);
    }
}

/// Nodes that all have the same long text: the record is short.
pub fn overlapping(count: usize, length: usize) -> Vec<u8> {
    let mut nodes = vec![(1, ROOT, 0, 0, "")];
    nodes.resize(count + 1, (3, 0, 0, 0, ""));
    let mut bytes = record(&nodes);
    let at = bytes.len();
    let int = |value: usize| u32::try_from(value).unwrap_or(0).to_le_bytes();
    for node in 1..=count {
        let span = 48 + node * 24 + 16;
        bytes[span..span + 4].copy_from_slice(&int(at));
        bytes[span + 4..span + 8].copy_from_slice(&int(length));
    }
    bytes.resize(at + length, b'a');
    let size = int(bytes.len());
    bytes[8..12].copy_from_slice(&size);
    bytes
}

/// The texts of a tree cost what they have together, and each node costs 20.
#[test]
fn a_tree_costs_fuel() {
    for (bytes, needs) in [
        // 800,000 bytes, so 100,000 units.
        (overlapping(200, 4_000), 100_000 + 4_020),
        // The nodes alone.
        (overlapping(800, 1), 16_020),
    ] {
        for (fuel, enough) in [(needs + 5_000, true), (needs - 100, false)] {
            let length = bytes.len();
            let limits = |_: &str| Limits {
                fuel,
                background_fuel: fuel,
                ..Limits::default()
            };
            let mut code = plugin();
            code.bytes(30_000, &bytes);
            code.render = aim(30_000, PANEL_HANDLE) + &write(30_000, length);
            code.command = aim(30_000, PANEL_HANDLE) + &update(30_000, length);
            let files = [code.build(UPPER)];
            for render in [false, true] {
                let mut host = host_with(&files, &Quarantine::default(), limits);
                host.start(&mut Buffer::default());
                let result = if render {
                    open(&mut host, PANEL, &mut abc())
                } else {
                    host.run_command(RUN, &mut abc())
                };
                let expected = if enough {
                    Ok(())
                } else {
                    Err(PluginError::Limit(Limit::Fuel(fuel)))
                };
                assert_eq!(result, expected, "{render}");
                assert_eq!(tree(&host, PANEL).is_some(), enough);
            }
        }
    }
}

/// All trees of a plugin together take at most 16 times its message limit.
/// Each of these takes a bit more than 6 times that.
#[test]
fn the_trees_of_a_plugin_take_limited_memory() {
    let bytes = overlapping(20, 3_100);
    let limits = |_: &str| Limits {
        message: 10_000,
        ..Limits::default()
    };
    let show = |handle: usize| aim(30_000, handle) + &update(30_000, bytes.len());
    let full = Err(failed(Status::LimitExceeded));
    let host = |commands: &[String]| {
        let mut code = plugin();
        let third = input("panel", "example.upper.three", "");
        let third = code.surface(7_416, &third);
        code.activate += &third;
        code.bytes(30_000, &bytes);
        code.render = aim(30_000, 7_416) + &write(30_000, bytes.len());
        for (index, command) in commands.iter().enumerate() {
            let _ = write!(
                code.command,
                "(if (i64.eq (i64.load (i32.const 7000)) (i64.const {index}))
                   (then (i64.store (i32.const 7000) (i64.const {}))
                     {command} (return (i32.const 0))))",
                index + 1
            );
        }
        let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        assert_eq!(host.diagnostics(), []);
        host
    };
    let (one, two, three) = (show(PANEL_HANDLE), show(VIEW_HANDLE), show(7_416));
    // Over calls: two fit, also when one is replaced, but not three.
    let mut plugin = host(&[one.clone(), two.clone(), one.clone(), three.clone()]);
    for _ in 0..3 {
        assert_eq!(plugin.run_command(RUN, &mut abc()), Ok(()));
    }
    assert_eq!(plugin.run_command(RUN, &mut abc()), full);
    // Neither as the answer of a render.
    let result = open(&mut plugin, "example.upper.three", &mut abc());
    assert!(
        matches!(&result, Err(PluginError::Output(r)) if r.status() == Status::LimitExceeded),
        "{result:?}"
    );
    assert_eq!(tree(&plugin, "example.upper.three"), None);
    // In one call: what a later tree replaces is there until it ends.
    let mut plugin = host(&[one.clone() + &one, one.clone() + &two + &one, two + &three]);
    assert_eq!(plugin.run_command(RUN, &mut abc()), Ok(()));
    assert_eq!(plugin.run_command(RUN, &mut abc()), full);
    // The panel still has its tree from the first call.
    assert_eq!(plugin.run_command(RUN, &mut abc()), full);
}

/// A batch counts as a whole, so the order of its trees does not matter: one
/// surface has a tree of 12 times the limit of a message, and the batch makes
/// that a small one and gives the other surface one of 6 times.
#[test]
fn a_batch_counts_as_a_whole() {
    let limits = |_: &str| Limits {
        message: 10_000,
        ..Limits::default()
    };
    let large = overlapping(40, 3_000);
    let half = overlapping(20, 3_100);
    let second = 24 + half.len().next_multiple_of(8);
    let after_large = 24 + large.len().next_multiple_of(8);
    for (trees, handles, change, expected) in [
        (
            [half.clone(), word("a")],
            [(24, VIEW_HANDLE), (second, PANEL_HANDLE)],
            String::new(),
            Ok(()),
        ),
        (
            [word("a"), half.clone()],
            [(24, PANEL_HANDLE), (104, VIEW_HANDLE)],
            String::new(),
            Ok(()),
        ),
        // Each fits alone, but not both; and a bad handle comes before that.
        (
            [large.clone(), half.clone()],
            [(24, PANEL_HANDLE), (after_large, VIEW_HANDLE)],
            String::new(),
            Err(failed(Status::LimitExceeded)),
        ),
        (
            [large.clone(), half],
            [(24, PANEL_HANDLE), (after_large, VIEW_HANDLE)],
            store(40_000 + after_large + 16, 99),
            Err(failed(Status::StaleHandle)),
        ),
    ] {
        let batch = batch(&trees);
        let mut code = plugin();
        code.bytes(30_000, &large);
        code.bytes(40_000, &batch);
        code.activate += &(aim(30_000, PANEL_HANDLE) + &update(30_000, large.len()));
        for (at, handle) in handles {
            code.command += &aim(40_000 + at, handle);
        }
        code.command += &(change + &update(40_000, batch.len()));
        let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        assert_eq!(host.diagnostics(), []);
        assert_eq!(host.run_command(RUN, &mut abc()), expected);
        assert_eq!(tree(&host, VIEW).is_some(), expected.is_ok());
    }
}

/// The same for a provider that is called more than once in one action. The
/// first call replaces the tree of the action before, which then does not
/// count when the next call shows one on the other surface.
#[test]
fn a_tree_that_a_provider_replaced_does_not_count() {
    let bytes = overlapping(20, 3_100);
    let limits = |_: &str| Limits {
        message: 10_000,
        ..Limits::default()
    };
    for (calls, expected) in [(2, Ok(())), (3, Err(failed(Status::PluginFailed)))] {
        let mut provider = Code::default();
        let panel = input("panel", "example.aaaaa.panel", "");
        provider.activate =
            provider.provide(SERVICE, "1.0.0") + &provider.surface(PANEL_HANDLE, &panel);
        let other = provider.surface(VIEW_HANDLE, &panel.replace(".panel", ".other"));
        provider.activate += &other;
        provider.bytes(30_000, &bytes);
        let show = |handle: usize| aim(30_000, handle) + &update(30_000, bytes.len());
        provider.command = show(PANEL_HANDLE);
        provider.service = format!(
            "(if (i64.eqz (i64.load (i32.const 7000)))
               (then (i64.store (i32.const 7000) (i64.const 1))
                 {} {OK} (return (i32.const 0))))
             {} {OK}",
            show(PANEL_HANDLE),
            show(VIEW_HANDLE)
        );
        let mut code = Code::default();
        for _ in 0..calls {
            code.command = std::mem::take(&mut code.command) + &code.use_service(SERVICE);
        }
        let files = [code.build(UPPER), provider.build(A)];
        let mut host = host_with(&files, &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        assert_eq!(host.run_command("example.aaaaa.run", &mut abc()), Ok(()));
        assert_eq!(host.run_command(RUN, &mut abc()), expected);
    }
}

#[test]
fn a_surface_needs_ui_render() {
    let files = [plugin().build(UPPER)];
    let settings = trusted(&files, |_| Mode::Eager);
    let mut host = PluginHost::new(
        named_files(&files),
        &Policy::Digest,
        &Quarantine::default(),
        |id| Settings {
            grants: grants_but("ui.render"),
            ..settings(id)
        },
    );
    host.start(&mut Buffer::default());
    let denied = Problem::Start(failed(Status::Denied));
    assert_eq!(problems(&host), [(UPPER, &denied)]);
    assert_eq!(host.surfaces().len(), 0);
}

#[test]
fn a_registration_of_a_surface_is_checked() {
    let new = input("panel", "example.upper.new", "");
    let styles = |count: usize| {
        let styles = vec![r#""a""#; count].join(",");
        new.replace(r#""text","code""#, &styles)
    };
    let more = |more: &str| input("surface", "example.upper.new", more);
    let taken = |id: &str| new.replace("example.upper.new", id);
    for (input, status) in [
        (new.clone(), None),
        (styles(0), None),
        (styles(256), None),
        (styles(257), Some(Status::LimitExceeded)),
        (more(r#","document_bound":false"#), None),
        (more(r#","document_bound":1"#), Some(Status::BadJson)),
        (more(r#","languages":[]"#), Some(Status::BadJson)),
        (new.replace("\"title\"", "\"name\""), Some(Status::BadJson)),
        (
            new.replace("\"styles\"", "\"style\""),
            Some(Status::BadJson),
        ),
        (new.replace(r#""code""#, "1"), Some(Status::BadJson)),
        (taken("example.aaaaa.new"), Some(Status::BadJson)),
        (taken(PANEL), Some(Status::InvalidArgument)),
        (taken(VIEW), Some(Status::InvalidArgument)),
        (taken(RUN), Some(Status::InvalidArgument)),
    ] {
        let mut code = plugin();
        code.command = code.request(REGISTER, &input);
        let mut host = started(&[code.build(UPPER)]);
        let expected = status.map_or(Ok(()), |status| Err(failed(status)));
        let count = 2 + usize::from(expected.is_ok());
        assert_eq!(host.run_command(RUN, &mut abc()), expected, "{input}");
        assert_eq!(host.surfaces().len(), count);
    }
    // The name of anything else that it registered.
    for other in [
        r#""point":"transform","title":"T""#,
        r#""point":"highlighter","languages":[],"styles":[]"#,
        r#""point":"service","version":"1.0.0""#,
    ] {
        let mut code = plugin();
        let other = format!(r#"{{"id":"example.upper.new",{other}}}"#);
        let other = code.request(REGISTER, &other);
        code.activate += &other;
        code.command = code.request(REGISTER, &new);
        let mut host = started(&[code.build(UPPER)]);
        let taken = Err(failed(Status::InvalidArgument));
        assert_eq!(host.run_command(RUN, &mut abc()), taken);
        assert_eq!(host.surfaces().len(), 2);
    }
    // Twice in one call; and nothing else can take its name.
    let command = format!(r#"{{"point":"command","id":"{PANEL}","title":"T"}}"#);
    for (first, second) in [(&new, &new), (&new, &command)] {
        let mut code = plugin();
        code.command = code.request(REGISTER, first) + &code.request(REGISTER, second);
        let mut host = started(&[code.build(UPPER)]);
        let taken = Err(failed(Status::InvalidArgument));
        assert_eq!(host.run_command(RUN, &mut abc()), taken);
        assert_eq!(host.surfaces().len(), 2);
    }
}

/// All that a plugin registers takes no more room than one message.
#[test]
fn surfaces_count_towards_what_a_plugin_keeps() {
    let limits = |_: &str| Limits {
        message: 4_000,
        ..Limits::default()
    };
    let long = "t".repeat(1_800);
    let title = input("panel", "example.upper.new", "").replace("\"T\"", &format!("\"{long}\""));
    let many = vec![r#""a""#; 80].join(",");
    let many = input("panel", "example.upper.new", "").replace(r#""text","code""#, &many);
    for new in [title, many] {
        let mut code = plugin();
        let first = code.request(REGISTER, &new);
        let second = code.request(REGISTER, &new.replace("upper.new", "upper.old"));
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
        assert_eq!(host.surfaces().len(), 2);
        code.command = each;
        let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
        host.start(&mut Buffer::default());
        assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
        assert_eq!(host.run_command(RUN, &mut abc()), full);
        assert_eq!(host.surfaces().len(), 3);
    }
}

#[test]
fn the_events_of_a_render_follow_it() {
    let mut code = plugin();
    code.bytes(TREE, &word("hello"));
    let publish = code.publish("example.upper.said", "{}");
    code.render = aim(TREE, PANEL_HANDLE) + &write(TREE, word("hello").len()) + &publish;
    let mut other = Code::default();
    other.activate = other.subscribe("example.upper.said");
    other.event = "unreachable".to_owned();
    let mut host = started(&[code.build(UPPER), other.build(A)]);
    assert_eq!(open(&mut host, PANEL, &mut abc()), Ok(()));
    let problems = problems(&host);
    assert!(
        matches!(problems[..], [(A, Problem::Event(..))]),
        "{problems:?}"
    );
}

fn begin(host: &mut PluginHost, id: &str, buffer: &Buffer) -> std::thread::JoinHandle<()> {
    let call = host.start_surface(id, RenderReason::Open, (320, 200), buffer);
    let call = call.unwrap_or_else(|error| panic!("{error}"));
    let has_begun = call.has_begun();
    let worker = std::thread::spawn(move || call.run());
    while !has_begun() {
        std::thread::yield_now();
    }
    worker
}

/// How the renders ended.
type Ends = Vec<(RenderTarget, Option<Result<(), PluginError>>)>;

fn ends(host: &mut PluginHost, buffer: &mut Buffer) -> Ends {
    host.finish_jobs(buffer);
    let rendered = host.take_rendered().into_iter();
    rendered.map(|end| (end.target, end.result)).collect()
}

#[test]
fn a_surface_that_renders_beside_the_user_shows_the_same_tree() {
    let length = word("hello").len();
    let panel = aim(TREE, PANEL_HANDLE) + &write(TREE, length);
    for (id, render, expected) in [
        (PANEL, panel, shown(None, "hello")),
        (VIEW, answer_view(length, 1), shown(Some(0), "hello")),
    ] {
        let target = || RenderTarget::Surface(id.to_owned());
        let mut code = plugin();
        code.bytes(TREE, &word("hello"));
        code.render = render;
        let code = code.build(UPPER);
        let mut host = started(std::slice::from_ref(&code));
        let mut buffer = abc();
        let worker = begin(&mut host, id, &buffer);
        let busy = host.start_surface(id, RenderReason::Open, (320, 200), &buffer);
        assert_eq!(busy.map(drop), Err(PluginError::Busy));
        assert!(worker.join().is_ok());
        assert_eq!(tree(&host, id), None);
        assert_eq!(ends(&mut host, &mut buffer), [(target(), Some(Ok(())))]);
        assert_eq!(ends(&mut host, &mut buffer), []);
        assert_eq!(tree(&host, id), Some(&expected));

        // Only a surface that shows the document has no use for another text,
        // or for none.
        let is_bound = id == VIEW;
        let result = || (!is_bound).then_some(Ok(()));
        let kept = || (!is_bound).then_some(&expected);
        let mut host = started(std::slice::from_ref(&code));
        let worker = begin(&mut host, id, &buffer);
        buffer.insert("x");
        assert!(worker.join().is_ok());
        assert_eq!(ends(&mut host, &mut buffer), [(target(), result())]);
        assert_eq!(tree(&host, id), kept());
        let mut host = started(&[code]);
        let mut buffer = abc();
        let worker = begin(&mut host, id, &buffer);
        host.close_document();
        assert!(worker.join().is_ok());
        assert_eq!(ends(&mut host, &mut buffer), [(target(), result())]);
        assert_eq!(tree(&host, id), kept());
        assert_eq!(host.diagnostics(), []);
    }
}

#[test]
fn a_surface_that_closes_cancels_its_render() {
    let mut code = plugin();
    code.render = "(loop $again
          (br_if $again (i32.eqz (call $is_cancelled (local.get $call)))))
        (return (i32.const -12))"
        .to_owned();
    let mut host = patient(&[code.build(UPPER)]);
    let mut buffer = abc();
    let worker = begin(&mut host, PANEL, &buffer);
    host.cancel_surface(VIEW);
    assert_eq!(ends(&mut host, &mut buffer), []);
    host.cancel_surface(PANEL);
    assert!(worker.join().is_ok());
    let cancelled = (RenderTarget::Surface(PANEL.to_owned()), None);
    assert_eq!(ends(&mut host, &mut buffer), [cancelled]);
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn a_surface_that_fails_beside_the_user_is_named_once() {
    let mut code = plugin();
    code.render = "(return (i32.const 5))".to_owned();
    let mut host = started(&[code.build(UPPER)]);
    let mut buffer = abc();
    let error = PluginError::Failed {
        status: 5,
        message: String::new(),
    };
    for _ in 0..3 {
        assert!(begin(&mut host, PANEL, &buffer).join().is_ok());
        let failed = (
            RenderTarget::Surface(PANEL.to_owned()),
            Some(Err(error.clone())),
        );
        assert_eq!(ends(&mut host, &mut buffer), [failed]);
    }
    let problem = Problem::Surface(PANEL.to_owned(), error);
    assert_eq!(problems(&host), [(UPPER, &problem)]);
}

/// Its edit would ask for the next render, without an end.
#[test]
fn the_render_of_a_surface_cannot_edit() {
    let length = word("hello").len();
    let know = "(i64.store (i32.const 144) (i64.load (i32.const 14024)))";
    let edit = "(if (call $request (local.get $call) (i32.const 0x0102)
           (i32.const 128) (i32.const 65) (i32.const 1000))
         (then unreachable))";
    let mut code = plugin();
    code.bytes(TREE, &word("hello"));
    code.render = answer_view(length, 2) + know + edit;
    let file = code.build(UPPER);
    for is_beside in [true, false] {
        let mut host = started(std::slice::from_ref(&file));
        let mut buffer = abc();
        let result = if is_beside {
            assert!(begin(&mut host, VIEW, &buffer).join().is_ok());
            ends(&mut host, &mut buffer).pop().and_then(|end| end.1)
        } else {
            Some(open(&mut host, VIEW, &mut buffer))
        };
        match result {
            Some(Err(PluginError::Commit(refusal))) => {
                assert_eq!(refusal.status(), Status::Unsupported);
            }
            other => panic!("{is_beside}: {other:?}"),
        }
        assert_eq!((buffer.text().as_str(), buffer.revision()), ("abc", 0));
        assert_eq!(tree(&host, VIEW), None);
        let metrics: Vec<_> = host.metrics().collect();
        assert_eq!((metrics[0].1.calls, metrics[0].1.failed), (1, 1));
    }
}

#[test]
fn a_new_instance_registers_its_surfaces_anew() {
    let mut code = plugin();
    code.command = "unreachable".to_owned();
    let mut host = started(&[code.build(UPPER)]);
    let of = |host: &PluginHost| {
        let ids = host.surfaces().into_iter();
        ids.map(Surface::registration).collect::<Vec<_>>()
    };
    let old = of(&host);
    assert_eq!(of(&host), old);
    assert!(host.run_command(RUN, &mut abc()).is_err());
    let _ = open(&mut host, VIEW, &mut abc());
    let new = of(&host);
    assert_eq!(new.len(), old.len());
    assert!(new.iter().all(|new| !old.contains(new)));
}

#[test]
fn an_unknown_surface_starts_nothing() {
    let mut host = super::host(&[plugin().build(UPPER)]);
    let unknown = PluginError::UnknownSurface(PANEL.to_owned());
    assert_eq!(open(&mut host, PANEL, &mut abc()), Err(unknown.clone()));
    assert_eq!(host.stores_created(), 0);
    assert_eq!(
        unknown.to_string(),
        "no plugin has registered the surface \"example.upper.panel\""
    );
}

/// A plugin whose panel shows a button, and that runs `action` for a press.
fn with_button(action: &str) -> Code {
    let button = record(&[(9, ROOT, 7, 0, ""), (3, 0, 0, 0, "a")]);
    let mut code = plugin();
    code.bytes(TREE, &button);
    code.activate += &(aim(TREE, PANEL_HANDLE) + &update(TREE, button.len()));
    action.clone_into(&mut code.action);
    code
}

fn button(host: &PluginHost) -> Tree {
    let shown = tree(host, PANEL).cloned();
    shown.unwrap_or_else(|| panic!("the panel shows nothing"))
}

#[test]
fn a_press_says_which_button_and_which_document() {
    let says = "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
          (i32.const 4000) (i32.const 1000)))
        (drop (call $error_set (local.get $call) (i32.const 8000) (local.get $length)))
        (return (i32.const 1))";
    let mut host = started(&[with_button(says).build(UPPER)]);
    let mut buffer = abc();
    assert_eq!(buffer.replace(0..0, "x"), Ok(()));
    let shown = button(&host);
    let mut says = |has_document| {
        let result = host.act_in_panel(
            PANEL,
            &shown,
            (Did::Press(7), &BTreeMap::new()),
            has_document,
            &mut buffer,
        );
        match result {
            Err(PluginError::Failed { status: 1, message }) => message,
            other => panic!("{other:?}"),
        }
    };
    let text = says(false);
    assert!(text.starts_with(r#"{"surface":"00000000000000"#), "{text}");
    let end = r#","action":7,"kind":"press","document":null,"revision":0,"texts":{}}"#;
    assert_eq!(text[29..], *end);
    let text = says(true);
    let end = r#","action":7,"kind":"press","document":"00000000000000"#;
    assert!(text[29..].starts_with(end), "{text}");
    assert_eq!(text[29 + end.len() + 2..], *r#"","revision":2,"texts":{}}"#);
}

#[test]
fn an_action_has_the_texts_of_the_input_lines() {
    let says = "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
          (i32.const 4000) (i32.const 1000)))
        (drop (call $error_set (local.get $call) (i32.const 8000) (local.get $length)))
        (return (i32.const 1))";
    let nodes = [
        (1, ROOT, 0, 0, ""),
        (10, 0, 7, 0, "first"),
        (9, 0, 8, 0, ""),
        (3, 2, 0, 0, "a"),
    ];
    let mut code = with_button(says);
    let shown = record(&nodes);
    code.bytes(TREE + 512, &shown);
    code.activate += &(aim(TREE + 512, PANEL_HANDLE) + &update(TREE + 512, shown.len()));
    let file = code.build(UPPER);
    let mut host = started(std::slice::from_ref(&file));
    let tree = button(&host);
    assert_eq!(tree.nodes[1].text, "first");
    let texts = BTreeMap::from([(7, "a \"b\"".to_owned()), (9, String::new())]);
    for (did, begins) in [
        (Did::Submit(7), r#"","action":7,"kind":"submit","#),
        (Did::Press(8), r#"","action":8,"kind":"press","#),
    ] {
        let result = host.act_in_panel(PANEL, &tree, (did, &texts), false, &mut abc());
        let Err(PluginError::Failed { message, .. }) = result else {
            panic!("{result:?}");
        };
        assert!(message[28..].starts_with(begins), "{message}");
        let end = r#""texts":{"7":"a \"b\"","9":""}}"#;
        assert!(message.ends_with(end), "{message}");
    }
    // Each of them is for its own kind of node.
    for did in [Did::Press(7), Did::Submit(8)] {
        let result = host.act_in_panel(PANEL, &tree, (did, &texts), false, &mut abc());
        assert_eq!(result, Ok(()), "{did:?}");
    }
    // What the plugin could not read is not sent.
    let mut host = host_with(&[file], &Quarantine::default(), |_| Limits {
        message: 1_000,
        ..Limits::default()
    });
    host.start(&mut abc());
    let tree = button(&host);
    let texts = BTreeMap::from([(7, "a".repeat(1_000))]);
    let result = host.act_in_panel(PANEL, &tree, (Did::Submit(7), &texts), false, &mut abc());
    assert_eq!(result, Err(PluginError::ActionTooLong(1_000)));
}

/// The plugin does not even run, so nothing fails.
#[test]
fn a_press_in_another_tree_is_dropped() {
    let mut host = started(&[with_button("unreachable").build(UPPER)]);
    let mut buffer = abc();
    let shown = button(&host);
    let mut older = shown.clone();
    "b".clone_into(&mut older.nodes[1].text);
    for (id, tree, action) in [
        (PANEL, &older, 7),
        (PANEL, &shown, 8),
        (VIEW, &shown, 7),
        ("example.upper.none", &shown, 7),
    ] {
        let result = host.act_in_panel(
            id,
            tree,
            (Did::Press(action), &BTreeMap::new()),
            true,
            &mut buffer,
        );
        assert_eq!(result, Ok(()), "{id} {action}");
    }
    let result = host.act_in_panel(
        PANEL,
        &shown,
        (Did::Press(7), &BTreeMap::new()),
        true,
        &mut buffer,
    );
    assert!(matches!(result, Err(PluginError::Trap(_))), "{result:?}");
}

#[test]
fn a_press_edits_the_document_in_one_step() {
    let before = r#"{"surface":"0000000000000000","action":7,"kind":"press","document":""#;
    let know = format!(
        "(drop (call $input_read (local.get $call) (i32.const {}) (i32.const 8000)
           (i32.const 16) (i32.const 1000)))",
        before.len()
    );
    let edits = know + &hex(8_000, 144) + &edit(1, 'x') + &edit(2, 'y');
    let mut host = started(&[with_button(&edits).build(UPPER)]);
    let mut buffer = abc();
    let shown = button(&host);
    let result = host.act_in_panel(
        PANEL,
        &shown,
        (Did::Press(7), &BTreeMap::new()),
        true,
        &mut buffer,
    );
    assert_eq!(result, Ok(()));
    assert_eq!(buffer.text(), "ybc");
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "abc");
}

/// The user waits for the press, and nobody for the job.
#[test]
fn a_press_takes_the_plugin_from_its_job() {
    let mut code = with_button("");
    code.job = "(loop $on (br $on))".to_owned();
    let spawn = code.request(0x0207, r#"{"name":"example.upper.long","params":{}}"#);
    code.activate += &spawn;
    let mut host = started(&[code.build(UPPER)]);
    let mut buffer = abc();
    let call = host.start_job(&buffer);
    let call = call.unwrap_or_else(|| panic!("no job"));
    let has_begun = call.has_begun();
    let worker = std::thread::spawn(move || call.run());
    while !has_begun() {
        std::thread::yield_now();
    }
    let shown = button(&host);
    let result = host.act_in_panel(
        PANEL,
        &shown,
        (Did::Press(7), &BTreeMap::new()),
        true,
        &mut buffer,
    );
    assert_eq!(result, Ok(()));
    assert!(worker.join().is_ok());
}

#[test]
fn only_a_panel_has_buttons_a_side_and_a_shortcut() {
    let button = record(&[(9, ROOT, 7, 0, ""), (3, 0, 0, 0, "a")]);
    let mut code = plugin();
    code.bytes(TREE, &button);
    code.activate += &(aim(TREE, VIEW_HANDLE) + &update(TREE, button.len()));
    let refused = |code: &Code, status| {
        let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), |_| {
            Limits::default()
        });
        host.start(&mut abc());
        let problem = Problem::Start(failed(status));
        assert_eq!(problems(&host), [(UPPER, &problem)]);
    };
    refused(&code, Status::InvalidArgument);
    for (point, more, status) in [
        ("panel", r#","side":"top""#, Status::InvalidArgument),
        ("panel", r#","side":1"#, Status::BadJson),
        ("panel", r#","shortcut":1"#, Status::BadJson),
        ("surface", r#","side":"left""#, Status::BadJson),
        ("surface", r#","shortcut":"f6""#, Status::BadJson),
    ] {
        let mut code = Code::default();
        code.activate = code.surface(PANEL_HANDLE, &input(point, PANEL, more));
        refused(&code, status);
    }
    let mut code = Code::default();
    let more = r#","side":"left","shortcut":"f6""#;
    code.activate = code.surface(PANEL_HANDLE, &input("panel", PANEL, more));
    let host = started(&[code.build(UPPER)]);
    let panel = host.surfaces()[0];
    assert_eq!(
        (panel.side, panel.shortcut.as_deref()),
        (Side::Left, Some("f6"))
    );
}

#[test]
fn what_a_surface_counts_is_itself_its_texts_and_its_styles() {
    let surface = Surface {
        id: "i".repeat(5),
        title: "t".repeat(7),
        kind: SurfaceKind::Panel,
        styles: vec!["s".repeat(11), "s".repeat(13)],
        document_bound: false,
        side: Side::Left,
        shortcut: Some("k".repeat(17)),
        tree: None,
        handle: 0,
    };
    let styles = 2 * size_of::<String>() + 11 + 13;
    let expected = size_of::<Surface>() + 5 + 7 + 17 + styles;
    assert_eq!(surface.size(), expected);
}

#[test]
fn what_a_tree_takes_is_itself_its_nodes_and_their_texts() {
    let expected = size_of::<Tree>() + 3 * size_of::<Node>() + 5;
    assert_eq!(crate::surfaces::tree_size(3, 5), expected);
}

/// A press in the panel of [`with_button`].
fn press(host: &mut PluginHost, buffer: &mut Buffer) -> Result<(), PluginError> {
    let shown = button(host);
    let pressed = (Did::Press(7), &BTreeMap::new());
    host.act_in_panel(PANEL, &shown, pressed, false, buffer)
}

/// The input of that press for the surface `handle`.
fn pressed(handle: u64) -> String {
    format!(
        r#"{{"surface":"{handle:016x}","action":7,"kind":"press","document":null,"revision":0,"texts":{{}}}}"#
    )
}

#[test]
fn a_press_names_the_panel_that_it_was_in() {
    let says = "(drop (call $input_read (local.get $call) (i32.const 0) (i32.const 8000)
          (i32.const 4000) (i32.const 1000)))
        (drop (call $error_set (local.get $call) (i32.const 8000) (local.get $length)))
        (return (i32.const 1))";
    let mut host = started(&[with_button(says).build(UPPER)]);
    let surfaces = host.surfaces().into_iter();
    let panel = surfaces.filter(|surface| surface.id == PANEL);
    let handle = panel.map(Surface::registration).next().unwrap_or_default();
    let said = PluginError::Failed {
        status: 1,
        message: pressed(handle),
    };
    assert_eq!(press(&mut host, &mut abc()), Err(said));
}

#[test]
fn an_action_may_fill_the_message_limit() {
    let mut host = started(&[with_button("").build(UPPER)]);
    let length = pressed(0).len();
    for (limit, expected) in [
        (length, Ok(())),
        (length - 1, Err(PluginError::ActionTooLong(length - 1))),
    ] {
        host.plugins[0].limits.message = limit;
        assert_eq!(press(&mut host, &mut abc()), expected);
    }
}

#[test]
fn a_tree_from_a_highlighter_is_shown_only_for_the_text_that_is_open() {
    let mut code = plugin();
    let late = word("late");
    code.bytes(TREE, &late);
    // A highlight without spans, for the document and revision of its input.
    let mut answer = b"PHLT\x01\0\0\0\x28\0\0\0".to_vec();
    answer.resize(40, 0);
    code.bytes(OTHER, &answer);
    let input = r#"{"point":"highlighter","id":"example.upper.syntax","languages":["rust"],"styles":["keyword"]}"#;
    let register = code.request(REGISTER, input);
    code.activate += &register;
    code.highlight = bind(TREE)
        + &aim(TREE, VIEW_HANDLE)
        + &update(TREE, late.len())
        + &format!(
            "(drop (call $input_read (local.get $call) (i32.const 16)
               (i32.const {}) (i32.const 16) (i32.const 1000)))",
            OTHER + 16
        )
        + &write(OTHER, answer.len());
    let files = [code.build(UPPER)];
    for (is_open, closes, shows) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        let mut host = started(&files);
        let mut buffer = abc();
        let highlighter = ("example.upper.syntax", "rust");
        let call = host.start_highlight(highlighter, 0..3, 1, is_open, None, &buffer);
        call.unwrap_or_else(|error| panic!("{error}")).run();
        if closes {
            host.close_document();
        }
        host.finish_jobs(&mut buffer);
        assert_eq!(tree(&host, VIEW).is_some(), shows, "{is_open} {closes}");
    }
}
