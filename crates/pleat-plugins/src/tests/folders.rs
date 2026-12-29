//! A plugin reads the folders that the user opened, and nothing else (section
//! 11.12). `pleat-files` tests the way through a folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pleat_kernel::Buffer;

use super::events::{Code, ECHO, TEXTS, grants, grants_but, problems, started};
use super::services::{OK, providing};
use super::{MANIFEST, abc};
use crate::call::Call;
use crate::manifest::{CAPABILITIES, Manifest};
use crate::manifest_section::{blob, with_section};
use crate::roots::Roots;
use crate::{
    Folder, Grants, Handles, PluginError, PluginHost, Problem, Root, Settings, Showing, Status,
    TextPlace,
};

const OTHER: &str = "example.aaaaa";

const ROOTS: u32 = 0x020B;
const READ: u32 = 0x020C;
const READ_FILE: u32 = 0x020D;
const OPEN: u32 = 0x020E;
const SELECT: u32 = 0x020F;
const CHANGED: &str = "pleat.workspace.changed";
/// The handle of each call here.
const CALL: u64 = 5;

/// A new folder, which is gone at the end.
pub struct Place(PathBuf);

impl Place {
    pub fn new(name: &str) -> Self {
        let name = format!("pleat-plugins-{name}-{}", std::process::id());
        let place = Self(std::env::temp_dir().join(name));
        let made = std::fs::create_dir_all(&place.0);
        made.unwrap_or_else(|error| panic!("{error}"));
        place
    }

    pub fn add(&self, name: &str, text: &str) {
        let written = std::fs::write(self.0.join(name), text);
        written.unwrap_or_else(|error| panic!("{name}: {error}"));
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn name(&self) -> String {
        let name = self.0.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    pub fn root(&self) -> Root {
        let folder = Folder::open(&self.0).unwrap_or_else(|error| panic!("{error}"));
        Root {
            path: self.0.clone(),
            folder: Some(Arc::new(folder)),
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A window with these folders, which has no plugin of its own.
struct Window {
    roots: Roots,
    handles: Handles,
}

impl Window {
    fn new(roots: Vec<Root>) -> Self {
        let window = Self {
            roots: Roots::default(),
            handles: Handles::default(),
        };
        let is_other = !roots.is_empty();
        assert_eq!(window.roots.set(roots), is_other);
        window
    }

    /// A call of the plugin `plugin`.
    fn call(&self, plugin: usize) -> Call {
        let old = r#""commands.register"]"#;
        assert_eq!(MANIFEST.matches(old).count(), 1);
        let json = MANIFEST.replace(old, r#""commands.register", "workspace.read"]"#);
        let file = with_section(b"\0asm\x01\0\0\0".to_vec(), &blob(&json));
        let manifest = Manifest::from_file(&file).unwrap_or_else(|error| panic!("{error}"));
        let grants = Grants::new(CAPABILITIES).unwrap_or_else(|error| panic!("{error}"));
        Call::new(CALL, Arc::new(manifest), Vec::new(), Vec::new(), None)
            .continuing(plugin, crate::call::Transaction::default())
            .with_grants(Arc::new(grants))
            .with_handles(self.handles.clone())
            .with_roots(self.roots.clone())
    }
}

fn ask(call: &mut Call, kind: u32, input: &str) -> Result<String, Status> {
    let asked = call.request(CALL, kind, Ok(input.as_bytes()));
    asked.map_err(|refusal| refusal.status())?;
    let result = call.result_read(CALL, 0);
    let result = result.unwrap_or_else(|refusal| panic!("{refusal}"));
    Ok(String::from_utf8_lossy(result).into_owned())
}

fn read(call: &mut Call, root: u64, path: &str, after: &str) -> Result<String, Status> {
    let input = format!(r#"{{"root":"{root:016x}","path":"{path}","after":{after}}}"#);
    ask(call, READ, &input)
}

#[test]
fn a_plugin_lists_the_folders_and_what_is_in_them() {
    let place = Place::new("lists");
    place.add("b", "four");
    place.add("a\u{e9}", "");
    let missing = Root {
        path: place.0.join("missing"),
        folder: None,
    };
    let window = Window::new(vec![place.root(), missing]);
    let mut call = window.call(0);
    let path = |path: PathBuf| serde_json::json!(path.to_string_lossy());
    let expected = format!(
        r#"{{"roots":[{{"root":"{:016x}","name":"{}","path":{},"missing":false}},{{"root":"{:016x}","name":"missing","path":{},"missing":true}}]}}"#,
        1,
        place.name(),
        path(place.0.clone()),
        2,
        path(place.0.join("missing")),
    );
    assert_eq!(ask(&mut call, ROOTS, "{}"), Ok(expected.clone()));
    // The same handles, also in the next call.
    assert_eq!(ask(&mut window.call(0), ROOTS, "{}"), Ok(expected));
    let all = r#"{"entries":[{"name":"aé","kind":"file","size":0},{"name":"b","kind":"file","size":4}],"skipped":0,"more":false}"#;
    assert_eq!(read(&mut call, 1, "", "null"), Ok(all.to_owned()));
    let rest = r#"{"entries":[{"name":"b","kind":"file","size":4}],"skipped":0,"more":false}"#;
    assert_eq!(read(&mut call, 1, "", "\"aé\""), Ok(rest.to_owned()));
    for (root, path, after, status) in [
        (2, "", "null", Status::NotFound),
        (1, "none", "null", Status::NotFound),
        (1, "b", "null", Status::InvalidArgument),
        (1, "..", "null", Status::InvalidArgument),
        (1, "/", "null", Status::InvalidArgument),
        (1, "", "1", Status::BadJson),
        (3, "", "null", Status::StaleHandle),
    ] {
        let result = read(&mut call, root, path, after);
        assert_eq!(result, Err(status), "{root} {path:?} {after}");
    }
    for input in [
        "{}",
        r#"{"root":"1","path":"","after":null}"#,
        r#"{"root":"0000000000000001","path":""}"#,
        r#"{"root":"0000000000000001","path":"","after":null,"more":1}"#,
    ] {
        assert_eq!(ask(&mut call, READ, input), Err(Status::BadJson), "{input}");
    }
}

#[test]
fn a_handle_is_for_one_instance_and_for_as_long_as_the_folder_is_there() {
    let (one, two) = (Place::new("one"), Place::new("two"));
    let window = Window::new(vec![one.root(), two.root()]);
    let (mut first, mut second) = (window.call(0), window.call(1));
    assert!(ask(&mut first, ROOTS, "{}").is_ok() && ask(&mut second, ROOTS, "{}").is_ok());
    for (root, is_first) in [(1, true), (3, false)] {
        let of_first = read(&mut first, root, "", "null");
        let of_second = read(&mut second, root, "", "null");
        assert_eq!((of_first.is_ok(), of_second.is_ok()), (is_first, !is_first));
        let other = if is_first { of_second } else { of_first };
        assert_eq!(other, Err(Status::StaleHandle));
    }
    // It leaves the window in the middle of the call, and comes back.
    let root = two.root();
    assert!(window.roots.set(vec![root.clone()]));
    assert!(!window.roots.set(vec![root]));
    assert_eq!(read(&mut first, 1, "", "null"), Err(Status::StaleHandle));
    assert!(read(&mut first, 2, "", "null").is_ok());
    assert!(window.roots.set(vec![two.root(), one.root()]));
    assert_eq!(read(&mut first, 1, "", "null"), Err(Status::StaleHandle));
    window.roots.forget(0);
    assert_eq!(read(&mut first, 2, "", "null"), Err(Status::StaleHandle));
    assert!(read(&mut second, 4, "", "null").is_ok());
}

#[test]
fn an_answer_fits_a_message() {
    let place = Place::new("parts");
    for index in 0..40 {
        place.add(&format!("{index:02}"), "");
    }
    let window = Window::new(vec![place.root()]);
    let mut call = window.call(0).with_message_limit(400);
    assert!(ask(&mut call, ROOTS, "{}").is_ok());
    let (mut names, mut after) = (Vec::new(), "null".to_owned());
    loop {
        let part = read(&mut call, 1, "", &after).unwrap_or_else(|status| panic!("{status:?}"));
        assert!(part.len() <= 400, "{part}");
        let part: serde_json::Value = serde_json::from_str(&part).unwrap_or_default();
        let entries = part["entries"].as_array().cloned().unwrap_or_default();
        names.extend(entries.iter().map(|entry| entry["name"].to_string()));
        after = names.last().cloned().unwrap_or_default();
        if part["more"] != true {
            break;
        }
    }
    let all: Vec<_> = (0..40).map(|index| format!("\"{index:02}\"")).collect();
    assert_eq!(names, all);
    let mut call = window.call(0).with_message_limit(80);
    assert_eq!(
        read(&mut call, 1, "", "null"),
        Err(Status::LimitExceeded),
        "no entry fits"
    );
}

#[test]
fn a_look_at_a_folder_costs_fuel_and_can_be_cancelled() {
    let place = Place::new("fuel");
    for index in 0..10 {
        place.add(&index.to_string(), "");
    }
    let window = Window::new(vec![place.root()]);
    let mut call = window.call(0);
    assert!(ask(&mut call, ROOTS, "{}").is_ok());
    call.set_fuel(300);
    assert_eq!(
        read(&mut call, 1, "", "null"),
        Err(Status::LimitExceeded),
        "each entry costs"
    );
    assert!(call.is_out_of_fuel());
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut call = window.call(0).beside(Arc::clone(&cancelled));
    assert!(read(&mut call, 1, "", "null").is_ok());
    cancelled.store(true, Ordering::Relaxed);
    assert_eq!(read(&mut call, 1, "", "null"), Err(Status::Cancelled));
}

#[test]
fn a_plugin_reads_parts_of_a_file() {
    let place = Place::new("part");
    place.add("a", &"0123456789".repeat(20_000));
    let window = Window::new(vec![place.root()]);
    let read = |call: &mut Call, path: &str, more: &str| {
        let root = r#""root":"0000000000000001""#;
        ask(
            call,
            READ_FILE,
            &format!(r#"{{{root},"path":"{path}",{more}}}"#),
        )
    };
    let mut call = window.call(0).with_message_limit(150_000);
    assert!(ask(&mut call, ROOTS, "{}").is_ok());
    for (offset, length, expected) in [
        (0, 3, "012"),
        (199_998, 10, "89"),
        (200_000, 10, ""),
        // The largest number of JSON.
        (9_007_199_254_740_991_i64, 10, ""),
        (5, 0, ""),
    ] {
        let more = format!(r#""offset":{offset},"length":{length}"#);
        assert_eq!(read(&mut call, "a", &more), Ok(expected.to_owned()));
    }
    // As much as a message holds, over several looks at the file.
    let all = read(&mut call, "a", r#""offset":1,"length":200000"#);
    assert_eq!(all, Ok("1234567890".repeat(15_000)));
    let part = r#""offset":0,"length":1"#;
    for (path, more, status) in [
        ("none", part, Status::NotFound),
        ("", part, Status::InvalidArgument),
        ("../a", part, Status::InvalidArgument),
        ("a", r#""offset":-1,"length":1"#, Status::InvalidArgument),
        ("a", r#""offset":0,"length":-1"#, Status::InvalidArgument),
        ("a", r#""offset":0"#, Status::BadJson),
    ] {
        assert_eq!(read(&mut call, path, more), Err(status), "{path:?} {more}");
    }
    call.set_fuel(10_000);
    let all = r#""offset":0,"length":150000"#;
    assert_eq!(read(&mut call, "a", all), Err(Status::LimitExceeded));
    assert!(call.is_out_of_fuel());
    let cancelled = Arc::new(AtomicBool::new(true));
    let mut call = window.call(0).beside(cancelled);
    assert_eq!(read(&mut call, "a", part), Err(Status::Cancelled));
}

#[test]
fn a_call_of_the_user_selects_a_range() {
    let window = Window::new(Vec::new());
    let buffer = Buffer::from_text("a\u{e9}b");
    // The first revision of the ABI is 1.
    let revision = buffer.revision() + 1;
    let with_document = || {
        let document = crate::call::Document::new(9, &buffer);
        let transaction = crate::call::Transaction::on(document);
        window.call(0).continuing(0, transaction)
    };
    let input = |document: u64, revision: u64, start: i64, end: i64| {
        format!(
            r#"{{"document":"{document:016x}","revision":{revision},"start":{start},"end":{end}}}"#
        )
    };
    let good = input(9, revision, 1, 3);
    let denied = ask(&mut with_document(), SELECT, &good);
    assert_eq!(denied, Err(Status::Denied));
    let mut call = with_document().asked_for();
    for (input, status) in [
        (input(8, revision, 1, 3), Status::StaleHandle),
        (input(9, revision + 1, 1, 3), Status::StaleRevision),
        (input(9, revision, 3, 1), Status::InvalidArgument),
        (input(9, revision, 1, 2), Status::InvalidArgument),
        (input(9, revision, 1, 5), Status::InvalidArgument),
        (input(9, revision, -1, 3), Status::InvalidArgument),
        ("{}".to_owned(), Status::BadJson),
    ] {
        assert_eq!(ask(&mut call, SELECT, &input), Err(status), "{input}");
    }
    assert_eq!(ask(&mut call, SELECT, &good), Ok("{}".to_owned()));
    assert_eq!(ask(&mut call, SELECT, &good), Err(Status::InvalidArgument));
    let transaction = call.finish().0;
    assert!(matches!(&transaction.showing, Some(Showing::Range(range)) if *range == (1..3)));
    assert!(transaction.check_trees().is_ok());
    // Without a document.
    let mut call = window.call(0).asked_for();
    let stale = ask(&mut call, SELECT, &good);
    assert_eq!(stale, Err(Status::StaleHandle));
}

#[test]
fn a_call_of_the_user_opens_one_file() {
    let place = Place::new("opens");
    place.add("a", "old");
    let window = Window::new(vec![place.root()]);
    let input = |root: u64, path: &str, more: &str| {
        format!(r#"{{"root":"{root:016x}","path":"{path}",{more}}}"#)
    };
    let plain = r#""line":0,"column":0,"length":0"#;
    let place_of = |more: &str| {
        let mut call = window.call(0).asked_for();
        assert!(ask(&mut call, ROOTS, "{}").is_ok());
        let answer = ask(&mut call, OPEN, &input(1, "a", more));
        let found = match call.finish().0.showing {
            Some(Showing::File(found)) => Some(found),
            _ => None,
        };
        assert_eq!(answer.is_ok(), found.is_some());
        answer.map(|_| found.map(|found| (found.path, found.place)))
    };
    let path = place.path().join("a");
    assert_eq!(place_of(plain), Ok(Some((path.clone(), None))));
    let expected = TextPlace {
        line: 4,
        column: 2,
        length: 1,
    };
    assert_eq!(
        place_of(r#""line":5,"column":2,"length":1"#),
        Ok(Some((path, Some(expected))))
    );
    for (more, status) in [
        (r#""line":0,"column":2,"length":0"#, Status::InvalidArgument),
        (r#""line":0,"column":0,"length":2"#, Status::InvalidArgument),
        (
            r#""line":-1,"column":0,"length":0"#,
            Status::InvalidArgument,
        ),
        (r#""line":1.5,"column":0,"length":0"#, Status::BadJson),
        (r#""line":1,"column":0"#, Status::BadJson),
    ] {
        assert_eq!(place_of(more), Err(status), "{more}");
    }
    let mut call = window.call(0).asked_for();
    for (root, path, status) in [
        (1, "none", Status::NotFound),
        (1, "", Status::InvalidArgument),
        (1, "../a", Status::InvalidArgument),
        (2, "a", Status::StaleHandle),
    ] {
        let answer = ask(&mut call, OPEN, &input(root, path, plain));
        assert_eq!(answer, Err(status), "{path}");
    }
    // One that failed does not count, and there is no second one.
    let good = input(1, "a", plain);
    assert_eq!(ask(&mut call, OPEN, &good), Ok("{}".to_owned()));
    assert_eq!(ask(&mut call, OPEN, &good), Err(Status::InvalidArgument));
    let mut call = window.call(0);
    assert_eq!(ask(&mut call, OPEN, &good), Err(Status::Denied));
}

/// Code that asks for the folders and opens the file `a` of the first one.
fn opens_a(code: &mut Code) -> String {
    let roots = code.request(ROOTS, "{}");
    let at = TEXTS + code.used + r#"{"root":""#.len();
    let input = r#"{"root":"0000000000000000","path":"a","line":0,"column":0,"length":0}"#;
    // The handle comes after `{"roots":[{"root":"`.
    format!(
        "{roots} (drop (call $result_read (local.get $call) (i32.const 19) (i32.const {at})
             (i32.const 16) (i32.const 1000)))
         {}",
        code.request(OPEN, input)
    )
}

#[test]
fn only_what_the_user_asked_for_opens_a_file_and_only_if_it_succeeds() {
    let place = Place::new("asked");
    place.add("a", "");
    let failure = "(return (i32.const 1))";
    for (fails, opens) in [(false, true), (true, false)] {
        let mut code = Code::default();
        code.command = opens_a(&mut code) + if fails { failure } else { "" };
        let mut host = started(&[code.build("example.upper")]);
        host.set_roots(vec![place.root()], &mut Buffer::new());
        let result = host.run_command(super::RUN, &mut abc());
        assert_eq!(result.is_ok(), opens, "{result:?}");
        assert_eq!(host.take_showing().is_some(), opens);
        assert!(host.take_showing().is_none(), "once");
    }
    let denied = Status::Denied.code();
    // An event that the command causes.
    let mut hears = Code::default();
    hears.activate = hears.subscribe("example.upper.ran");
    hears.event = opens_a(&mut hears);
    let mut code = Code::default();
    code.command = code.publish("example.upper.ran", "{}");
    let mut host = started(&[hears.build(OTHER), code.build("example.upper")]);
    host.set_roots(vec![place.root()], &mut Buffer::new());
    assert_eq!(host.run_command(super::RUN, &mut abc()), Ok(()));
    let problems = problems(&host);
    assert!(
        matches!(
            problems.as_slice(),
            [(_, Problem::Event(_, PluginError::Failed { status, .. }))] if *status == denied
        ),
        "{problems:?}"
    );
    assert!(host.take_showing().is_none());
    // A service that the command calls.
    let mut service = providing(OTHER);
    service.service = opens_a(&mut service) + OK;
    let service = service.build(OTHER);
    let mut code = Code::default();
    code.command = code.use_service(&format!("{OTHER}.echo"));
    let mut host = started(&[service, code.build("example.upper")]);
    host.set_roots(vec![place.root()], &mut Buffer::new());
    let failed = host.run_command(super::RUN, &mut abc());
    let status = failed.err().and_then(|error| error.status());
    assert_eq!(status, Some(Status::PluginFailed.code()));
    assert!(host.take_showing().is_none());
}

fn receiver() -> Vec<u8> {
    let mut code = Code::default();
    code.activate = code.subscribe(CHANGED);
    code.event = ECHO.to_owned();
    code.build("example.upper")
}

/// How often the plugin heard of other folders.
fn heard(host: &PluginHost) -> usize {
    let input = format!(r#"{{"event":"{CHANGED}","payload":{{}},"source":"pleat"}}"#);
    let echo = PluginError::Failed {
        status: 1,
        message: input,
    };
    let expected = Problem::Event(CHANGED.to_owned(), echo);
    let problems = problems(host);
    assert!(problems.iter().all(|(_, problem)| **problem == expected));
    problems.len()
}

#[test]
fn a_plugin_hears_of_other_folders() {
    let place = Place::new("event");
    let mut host = started(&[receiver()]);
    let root = place.root();
    for (roots, times) in [
        (vec![root.clone()], 1),
        (vec![root], 1),
        // The same path, opened again.
        (vec![place.root()], 2),
        (Vec::new(), 3),
        (Vec::new(), 3),
    ] {
        host.set_roots(roots, &mut Buffer::new());
        assert_eq!(heard(&host), times);
    }
    // With a grant that comes back, the handles are others too.
    let handle = {
        host.set_roots(vec![place.root()], &mut Buffer::new());
        host.roots.of(0, &Handles::default())[0].0
    };
    assert!(host.roots.find(0, handle).is_some());
    for (grants, times) in [
        // It has no use for that now.
        (grants_but("workspace.read"), 4),
        (grants(), 5),
        (grants(), 5),
    ] {
        let settings = Settings {
            grants,
            ..Settings::default()
        };
        host.configure(|_| Some(&settings), &mut Buffer::new());
        assert!(host.roots.find(0, handle).is_none());
        assert_eq!(heard(&host), times);
    }
    // Another event of Pleat has no subscription.
    let mut code = Code::default();
    code.command = code.subscribe("pleat.workspace.other");
    let mut host = started(&[code.build("example.upper")]);
    let failed = host.run_command(super::RUN, &mut abc());
    let status = failed.err().and_then(|error| error.status());
    assert_eq!(status, Some(Status::NotFound.code()));
}

#[test]
fn a_list_of_the_folders_costs_fuel_for_each_and_for_its_bytes() {
    let places = [Place::new("fuel-one"), Place::new("fuel-two")];
    let window = Window::new(places.iter().map(Place::root).collect());
    assert_eq!(window.roots.count(), 2);
    let mut call = window.call(0);
    call.set_fuel(10_000);
    let roots = ask(&mut call, ROOTS, "{}").unwrap_or_else(|status| panic!("{status:?}"));
    let needed = 2 * 20 + roots.len() as u64 / 8;
    assert_eq!(call.fuel(), Some(10_000 - needed));
}

#[test]
fn an_entry_fits_a_message_up_to_its_last_byte() {
    let place = Place::new("boundary");
    place.add("a", "");
    let window = Window::new(vec![place.root()]);
    let entry = r#"{"name":"a","kind":"file","size":0}"#;
    // The entry, what comes before it, a comma, and the rest of the answer.
    let needed = r#"{"entries":["#.len() + 1 + entry.len() + 64;
    for (limit, fits) in [(needed, true), (needed - 1, false)] {
        let mut call = window.call(0);
        let roots = ask(&mut call, ROOTS, "{}").unwrap_or_else(|status| panic!("{status:?}"));
        let root = roots.split(r#""root":""#).nth(1).unwrap_or_default();
        let root = u64::from_str_radix(&root[..16], 16).unwrap_or_else(|error| panic!("{error}"));
        let mut call = call.with_message_limit(limit);
        let listed = read(&mut call, root, "", "null");
        let expected = if fits {
            Ok(format!(
                r#"{{"entries":[{entry}],"skipped":0,"more":false}}"#
            ))
        } else {
            Err(Status::LimitExceeded)
        };
        assert_eq!(listed, expected);
    }
}

#[test]
fn a_folder_that_stays_missing_is_no_change() {
    let missing = || Root {
        path: PathBuf::from("gone"),
        folder: None,
    };
    let roots = Roots::default();
    assert!(roots.set(vec![missing()]));
    assert!(!roots.set(vec![missing()]));
}

#[test]
fn a_list_of_the_folders_may_fill_the_message_limit() {
    let place = Place::new("full");
    let window = Window::new(vec![place.root()]);
    let answer = |limit| ask(&mut window.call(0).with_message_limit(limit), ROOTS, "{}");
    let roots = answer(1_000_000).unwrap_or_else(|status| panic!("{status:?}"));
    assert!(answer(roots.len()).is_ok());
    for limit in [roots.len() - 1, roots.len() - 2] {
        assert_eq!(answer(limit), Err(Status::LimitExceeded));
    }
}
