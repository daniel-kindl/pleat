//! R-016: a plugin keeps workspaces, named sets of directories. The host only
//! passes the directories on, as text.

use std::path::PathBuf;

use pleat_kernel::Buffer;

use super::events::{Code, ECHO, TEXTS, grants_but, host_with, problems, started};
use super::{RUN, abc, named_files, trusted};
use crate::json;
use crate::workspaces::{Answer, Question, check_root};
use crate::{
    Limits, Mode, PluginError, PluginHost, Policy, Problem, Quarantine, Refusal, Settings, Status,
    Workspace, WorkspaceContent, WorkspaceProvider,
};

const UPPER: &str = "example.upper";
const SPACES: &str = "example.upper.spaces";
const REGISTER: u32 = 0x0201;
/// Two directories of this system that nobody has.
const ROOTS: [&str; 2] = if cfg!(windows) {
    ["Q:\\pleat \u{e9}\\none", "\\\\pleat.invalid\\share"]
} else {
    ["/pleat \u{e9}/none", "/pleat.invalid/\"share\""]
};

/// The input that registers the provider `example.upper.<id>`.
fn input(id: &str) -> String {
    format!(r#"{{"point":"workspace_provider","id":"example.upper.{id}","title":"T"}}"#)
}

/// A plugin that registers `example.upper.spaces` when it starts and answers
/// with `code`.
fn provider(workspace: &str) -> Code {
    let mut code = Code {
        workspace: workspace.to_owned(),
        ..Code::default()
    };
    code.activate = code.request(REGISTER, &input("spaces"));
    code
}

/// Code that answers with `output`.
fn answer(code: &mut Code, output: &str) -> String {
    let at = TEXTS + code.used;
    code.used += output.len();
    let text = output.replace('\\', "\\\\").replace('"', "\\\"");
    let data = format!("(data (i32.const {at}) \"{text}\")\n");
    code.data += &data;
    format!(
        "(drop (call $output_write (local.get $call) (i32.const {at}) (i32.const {})))",
        output.len()
    )
}

/// A plugin whose provider always answers with `output`.
fn answering(output: &str) -> Code {
    let mut code = provider("");
    code.workspace = answer(&mut code, output);
    code
}

/// `text` as JSON has it.
fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn paths(roots: &[&str]) -> Vec<PathBuf> {
    roots.iter().map(PathBuf::from).collect()
}

fn failed(status: Status) -> PluginError {
    PluginError::Failed {
        status: status.code(),
        message: String::new(),
    }
}

/// The status of an error of the host about an input or an output.
fn refused(error: &PluginError) -> Option<(&'static str, Status)> {
    match error {
        PluginError::Input(refusal) => Some(("input", refusal.status())),
        PluginError::Output(refusal) => Some(("output", refusal.status())),
        _ => None,
    }
}

#[test]
fn a_workspace_provider_is_registered_as_it_was_written() {
    let mut host = started(&[provider("").build(UPPER)]);
    let expected = WorkspaceProvider {
        id: SPACES.to_owned(),
        title: "T".to_owned(),
    };
    assert_eq!(host.workspace_providers(), [&expected]);
    host.disable(UPPER, &mut abc());
    assert_eq!(host.workspace_providers(), [] as [&WorkspaceProvider; 0]);
    let unknown = PluginError::UnknownWorkspaceProvider(SPACES.to_owned());
    assert_eq!(host.list_workspaces(SPACES, &mut abc()), Err(unknown));
}

#[test]
fn a_workspace_provider_needs_both_capabilities() {
    for (missing, count) in [
        ("ui.render", 1),
        ("workspace.read", 0),
        ("workspace.write", 0),
    ] {
        let files = [provider("").build(UPPER)];
        let settings = trusted(&files, |_| Mode::Eager);
        let quarantine = Quarantine::default();
        let files = named_files(&files);
        let mut host = PluginHost::new(files, &Policy::Digest, &quarantine, |id| Settings {
            grants: grants_but(missing),
            ..settings(id)
        });
        host.start(&mut Buffer::default());
        assert_eq!(host.workspace_providers().len(), count, "{missing}");
        let denied = [(UPPER, &Problem::Start(failed(Status::Denied)))];
        assert_eq!(problems(&host), denied[count..], "{missing}");
    }
}

#[test]
fn a_registration_of_a_workspace_provider_follows_the_document() {
    let good = input("new");
    let json = Some(Status::BadJson);
    let invalid = Some(Status::InvalidArgument);
    for (input, status) in [
        (good.clone(), None),
        (good.replace("\"title\"", "\"name\""), json),
        (good.replace("\"T\"", "1"), json),
        (good.replace("\"T\"", "\"T\",\"roots\":[]"), json),
        (good.replace("upper.new", "other.new"), json),
        (good.replace("upper.new", "upper.spaces"), invalid),
        (good.replace("upper.new", "upper.run"), invalid),
    ] {
        let mut code = provider("");
        code.command = code.request(REGISTER, &input);
        let mut host = started(&[code.build(UPPER)]);
        let expected = status.map_or(Ok(()), |status| Err(failed(status)));
        let count = 1 + usize::from(expected.is_ok());
        assert_eq!(host.run_command(RUN, &mut abc()), expected, "{input}");
        assert_eq!(host.workspace_providers().len(), count, "{input}");
    }
    // Nothing else can take its name.
    let mut code = provider("");
    let command = r#"{"point":"command","id":"example.upper.spaces","title":"T"}"#;
    code.command = code.request(REGISTER, command);
    let mut host = started(&[code.build(UPPER)]);
    let taken = Err(failed(Status::InvalidArgument));
    assert_eq!(host.run_command(RUN, &mut abc()), taken);
}

/// All that a plugin registers takes no more room than one message.
#[test]
fn workspace_providers_count_towards_what_a_plugin_keeps() {
    let limits = |_: &str| Limits {
        message: 4_000,
        ..Limits::default()
    };
    let title = |id: &str| input(id).replace("\"T\"", &format!("{:?}", "t".repeat(2_500)));
    let mut code = Code::default();
    code.activate = code.request(REGISTER, &title("spaces"));
    code.command = code.request(REGISTER, &title("new"));
    let mut host = host_with(&[code.build(UPPER)], &Quarantine::default(), limits);
    host.start(&mut Buffer::default());
    let full = Err(failed(Status::LimitExceeded));
    assert_eq!(host.run_command(RUN, &mut abc()), full);
    assert_eq!(host.workspace_providers().len(), 1);
}

#[test]
fn a_provider_receives_what_is_asked() {
    let mut host = started(&[provider(ECHO).build(UPPER)]);
    let buffer = &mut abc();
    let expect = |error: Option<PluginError>, keys: &str| {
        let message = format!(r#"{{"provider":"{SPACES}",{keys}}}"#);
        assert_eq!(error, Some(PluginError::Failed { status: 1, message }));
    };
    let list = host.list_workspaces(SPACES, buffer).err();
    expect(list, r#""action":"list""#);
    let open = host.open_workspace(SPACES, "h \"\\\u{e9}", buffer).err();
    expect(open, r#""action":"open","workspace":"h \"\\é""#);
    let roots = format!(r#"["{}","{}"]"#, quoted(ROOTS[0]), quoted(ROOTS[1]));
    let mut save = |workspace, roots: &[&str]| {
        let result = host.save_workspace(SPACES, workspace, "a\n\"b\"", &paths(roots), buffer);
        result.err()
    };
    let keys = r#""action":"save","workspace":"#;
    let title = r#""title":"a\n\"b\"","roots":"#;
    expect(
        save(Some("home"), &ROOTS),
        &format!(r#"{keys}"home",{title}{roots}"#),
    );
    expect(save(None, &[]), &format!("{keys}null,{title}[]"));
}

#[test]
fn what_a_provider_may_not_receive_does_not_reach_it() {
    let limits = |_: &str| Limits {
        message: 4_000,
        ..Limits::default()
    };
    let files = [provider(ECHO).build(UPPER)];
    let mut host = host_with(&files, &Quarantine::default(), limits);
    host.start(&mut Buffer::default());
    let buffer = &mut abc();
    let mut save = |id: Option<&str>, title: &str, roots: &[PathBuf]| {
        let error = host.save_workspace(SPACES, id, title, roots, buffer).err();
        error.as_ref().and_then(refused)
    };
    let invalid = Some(("input", Status::InvalidArgument));
    let limit = Some(("input", Status::LimitExceeded));
    let long = "a".repeat(129);
    assert_eq!(save(Some(&long[1..]), "", &[]), None);
    assert_eq!(save(Some(&long), "", &[]), limit);
    assert_eq!(save(Some(""), "", &[]), invalid);
    assert_eq!(save(Some("a\0"), "", &[]), invalid);
    assert_eq!(save(None, "a\0", &[]), invalid);
    assert_eq!(save(None, "", &paths(&["relative"])), invalid);
    let root = if cfg!(windows) { "C:\\" } else { "/" };
    assert_eq!(save(None, "", &paths(&[root; 256])), None);
    assert_eq!(save(None, "", &paths(&[root; 257])), limit);
    // It does not fit in one message of the plugin.
    assert_eq!(save(None, &"t".repeat(4_000), &[]), limit);
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"/a\xff");
        assert_eq!(save(None, "", &[PathBuf::from(name)]), invalid);
    }
    for id in ["", "a\0"] {
        let error = host.open_workspace(SPACES, id, buffer).err();
        assert_eq!(error.as_ref().and_then(refused), invalid);
    }
}

#[test]
fn a_provider_answers() {
    let buffer = &mut abc();
    let list = r#"{"workspaces":[{"id":"b \u00e9","title":""},{"id":"a","title":"A"}]}"#;
    let mut host = started(&[answering(list).build(UPPER)]);
    let workspace = |id: &str, title: &str| Workspace {
        id: id.to_owned(),
        title: title.to_owned(),
    };
    let expected = vec![workspace("b \u{e9}", ""), workspace("a", "A")];
    assert_eq!(host.list_workspaces(SPACES, buffer), Ok(expected));

    let mut host = started(&[answering(r#"{"workspace":"n 1"}"#).build(UPPER)]);
    let mut save = |id| host.save_workspace(SPACES, id, "", &paths(&ROOTS), buffer);
    assert_eq!(save(None), Ok("n 1".to_owned()));
    assert_eq!(save(Some("n 1")), Ok("n 1".to_owned()));
    // The one that it was to save.
    let other = save(Some("n 2")).err();
    let other = other.as_ref().and_then(refused);
    assert_eq!(other, Some(("output", Status::InvalidArgument)));
    assert_eq!(host.diagnostics(), []);

    let code = provider(&format!("(return (i32.const {}))", Status::NotFound.code()));
    let mut host = started(&[code.build(UPPER)]);
    let unknown = Err(failed(Status::NotFound));
    assert_eq!(host.open_workspace(SPACES, "gone", buffer), unknown);
}

/// The caller gets each root as the provider wrote it, whatever is there: a
/// link stays a link, and what is missing or no directory is no error.
#[test]
fn roots_come_back_as_they_were_written() {
    let folder = std::env::temp_dir().join(format!("pleat-roots-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    let place = |name: &str| {
        let path = folder.join(name);
        path.to_str()
            .unwrap_or_else(|| panic!("no text"))
            .to_owned()
    };
    std::fs::write(folder.join("file"), "").unwrap_or_else(|error| panic!("{error}"));
    let mut roots = vec![place("file"), place("missing"), place("file")];
    #[cfg(unix)]
    {
        let link = std::os::unix::fs::symlink("loop", folder.join("loop"));
        link.unwrap_or_else(|error| panic!("{error}"));
        roots.push(place("loop"));
    }
    roots.extend(ROOTS.map(str::to_owned));
    let listed: Vec<_> = roots.iter().map(|r| format!("\"{}\"", quoted(r))).collect();
    let output = format!(r#"{{"title":"T","roots":[{}]}}"#, listed.join(","));
    let mut host = started(&[answering(&output).build(UPPER)]);
    let content = host.open_workspace(SPACES, "home", &mut abc());
    std::fs::remove_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    let title = "T".to_owned();
    assert_eq!(content, Ok(WorkspaceContent { title, roots }));
    assert_eq!(host.diagnostics(), []);
}

/// A lookup leaves no trace that a test could see on each system, so this one
/// reads the code: it has nothing that reaches the file system or a server.
#[test]
fn the_host_does_not_look_a_root_up() {
    let code = include_str!("../workspaces.rs");
    assert!(code.contains("fn check_root("));
    for name in [
        "fs::",
        "net::",
        "env::",
        "process::",
        "File",
        "canonicalize",
        "metadata",
        "exists",
        "is_dir",
        "is_file",
        "is_symlink",
        "read_dir",
        "read_link",
        "absolute(",
    ] {
        assert!(!code.contains(name), "{name}");
    }
}

/// A root is no grant, and no request reads a directory.
#[test]
fn a_root_gives_the_plugin_no_access() {
    let root = if cfg!(windows) { "C:\\" } else { "/" };
    let output = format!(r#"{{"title":"T","roots":["{}"]}}"#, quoted(root));
    let mut code = answering(&output);
    code.command = code.request(0x0104, r#"{"path":"/"}"#);
    let mut host = started(&[code.build(UPPER)]);
    let grants = host.plugins[0].grants.clone();
    let buffer = &mut abc();
    assert!(host.open_workspace(SPACES, "home", buffer).is_ok());
    assert_eq!(host.plugins[0].grants, grants);
    let unsupported = Err(failed(Status::Unsupported));
    assert_eq!(host.run_command(RUN, buffer), unsupported);
}

/// An answer that breaks a rule undoes what the call did.
#[test]
fn only_a_good_answer_has_effects() {
    for (output, count) in [(r#"{"workspaces":[]}"#, 1), (r#"{"workspaces":{}}"#, 0)] {
        let mut code = answering(output);
        let register = code.request(REGISTER, &input("new"));
        code.workspace += &register;
        let mut host = started(&[code.build(UPPER)]);
        let result = host.list_workspaces(SPACES, &mut abc());
        let status = result.as_ref().err().and_then(refused);
        let expected = (count == 0).then_some(("output", Status::BadJson));
        assert_eq!(status, expected, "{output}");
        assert_eq!(host.workspace_providers().len(), 1 + count, "{output}");
    }
}

fn read(question: &Question, output: &str) -> Result<Answer, Status> {
    let answer = json::parse(output).and_then(|object| question.read(object));
    answer.map_err(|refusal| refusal.status())
}

#[test]
fn an_answer_follows_the_document() {
    let json = Err(Status::BadJson);
    let invalid = Err(Status::InvalidArgument);
    let limit = Err(Status::LimitExceeded);
    let list = |items: &str| format!(r#"{{"workspaces":[{items}]}}"#);
    let one = |id: &str| format!(r#"{{"id":"{id}","title":""}}"#);
    let many = |count: usize| {
        let items: Vec<_> = (0..count).map(|index| one(&index.to_string())).collect();
        list(&items.join(","))
    };
    for (output, expected) in [
        (list(""), Ok(())),
        (list(&one("a")), Ok(())),
        (list(&one("")), invalid),
        (list(&one("a\\u0000")), json),
        (list(&one(&"\u{e9}".repeat(64))), Ok(())),
        (list(&one(&"a".repeat(129))), limit),
        (list(&[one("a"), one("A")].join(",")), Ok(())),
        (list(&[one("a"), one("a")].join(",")), invalid),
        (many(4_096), Ok(())),
        (many(4_097), limit),
        (list("1"), json),
        (list(r#"{"id":"a"}"#), json),
        (list(r#"{"id":1,"title":""}"#), json),
        (list(r#"{"id":"a","title":"","roots":[]}"#), json),
        ("{}".to_owned(), json),
        (r#"{"workspaces":[],"more":1}"#.to_owned(), json),
        (r#"{"workspaces":"a"}"#.to_owned(), json),
    ] {
        let start = output.chars().take(200).collect::<String>();
        assert_eq!(
            read(&Question::List, &output).map(drop),
            expected,
            "{start}"
        );
    }

    let root = quoted(if cfg!(windows) { "C:\\" } else { "/" });
    let open = |roots: &str| format!(r#"{{"title":"","roots":[{roots}]}}"#);
    let many = |count: usize| open(&vec![format!("\"{root}\""); count].join(","));
    for (output, expected) in [
        (open(""), Ok(())),
        (many(256), Ok(())),
        (many(257), limit),
        (open("\"a\""), invalid),
        (open("\"\""), invalid),
        (open("1"), json),
        (r#"{"roots":[]}"#.to_owned(), json),
        (r#"{"title":""}"#.to_owned(), json),
        (r#"{"title":"","roots":{}}"#.to_owned(), json),
        (r#"{"title":"","roots":[],"id":"a"}"#.to_owned(), json),
    ] {
        let start = output.chars().take(200).collect::<String>();
        assert_eq!(
            read(&Question::Open, &output).map(drop),
            expected,
            "{start}"
        );
    }

    for (output, expected) in [
        (r#"{"workspace":"a"}"#, Ok(())),
        (r#"{"workspace":""}"#, invalid),
        (r#"{"workspace":null}"#, json),
        (r#"{"workspace":"a","title":""}"#, json),
        ("{}", json),
    ] {
        let new = Question::Save(None);
        assert_eq!(read(&new, output).map(drop), expected, "{output}");
    }
}

#[test]
fn a_root_is_an_absolute_path_of_its_system() {
    let status = |path: &str, windows| {
        let refusal = check_root(path, windows).err();
        refusal.as_ref().map(Refusal::status)
    };
    for (path, linux, windows) in [
        ("/", true, false),
        ("/a", true, false),
        ("/a b/\u{e9}/...", true, false),
        ("/a/.hidden/b..c", true, false),
        ("//server/share", true, false),
        ("/a\\..\\b", true, false),
        ("/.", false, false),
        ("/..", false, false),
        ("/a/../b", false, false),
        ("/a/./b", false, false),
        ("/a/..", false, false),
        ("/a\0", false, false),
        ("", false, false),
        ("a", false, false),
        ("./a", false, false),
        ("~/a", false, false),
        ("file:///a", false, false),
        ("C:\\", false, true),
        ("c:\\a b\\\u{e9}\\...", false, true),
        ("C:\\a\\", false, true),
        ("C:", false, false),
        ("C:a", false, false),
        ("C:/a", false, false),
        ("C:\\a/b", false, false),
        ("C:\\a\\..\\b", false, false),
        ("C:\\.", false, false),
        ("C:\\a\0", false, false),
        ("1:\\a", false, false),
        ("CD:\\a", false, false),
        ("\u{e9}:\\a", false, false),
        ("\\", false, false),
        ("\\a", false, false),
        ("\\\\server\\share", false, true),
        ("\\\\server\\share\\a", false, true),
        ("\\\\server\\share\\..", false, false),
        ("\\\\server", false, false),
        ("\\\\server\\", false, false),
        ("\\\\server\\\\a", false, false),
        ("\\\\\\share", false, false),
        ("\\\\?\\C:\\a", false, false),
        ("\\\\.\\C:\\a", false, false),
        ("\\\\?\\UNC\\server\\share", false, false),
        ("\\??\\C:\\a", false, false),
        ("//server/share\\a", true, false),
    ] {
        for (system, good) in [(false, linux), (true, windows)] {
            let expected = (!good).then_some(Status::InvalidArgument);
            assert_eq!(status(path, system), expected, "{path:?} {system}");
        }
    }
}

#[test]
fn a_question_may_fill_the_message_limit() {
    let mut host = started(&[answering(r#"{"workspaces":[]}"#).build(UPPER)]);
    let question = format!(r#"{{"provider":"{SPACES}","action":"list"}}"#);
    host.plugins[0].limits.message = question.len();
    assert_eq!(host.list_workspaces(SPACES, &mut abc()), Ok(Vec::new()));
    host.plugins[0].limits.message = question.len() - 1;
    let refused = host.list_workspaces(SPACES, &mut abc());
    assert!(matches!(refused, Err(PluginError::Input(_))), "{refused:?}");
}

#[test]
fn a_question_takes_the_plugin_back_from_what_has_not_begun() {
    let mut code = answering(r#"{"workspaces":[]}"#);
    let input = r#"{"point":"highlighter","id":"example.upper.syntax","languages":["rust"],"styles":["text"]}"#;
    let register = code.request(REGISTER, input);
    code.activate += &register;
    let mut host = started(&[code.build(UPPER)]);
    let mut buffer = abc();
    let highlighter = ("example.upper.syntax", "rust");
    let call = host.start_highlight(highlighter, 0..3, 1, true, None, &buffer);
    assert!(call.is_ok());
    assert_eq!(host.list_workspaces(SPACES, &mut buffer), Ok(Vec::new()));
}
