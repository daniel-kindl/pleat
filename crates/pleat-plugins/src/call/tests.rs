use std::sync::Arc;

use crate::limits::Limit;
use pleat_kernel::{Buffer, Selection};
use pleat_plugin_api::{
    Highlight, HighlightSpan, MAX_MARKS, MESSAGE_LIMIT, Status, request, write_batch,
};

use super::{Call, Document, Highlighting, Mark, StagedJob, Transaction, check_wrapped};
use crate::grants::Grants;
use crate::manifest::{
    CAPABILITIES, Command, FileType, Highlighter, Manifest, Renderer, Transform,
};
use crate::manifest_section::{blob, with_section};
use crate::storage::Staged;
use crate::surfaces::{Side, Surface, SurfaceKind, tree_size};
use crate::tests::surfaces::{batch, record as record_tree, word};
use crate::{
    Appearance, Service, Showing, Storages, Stored, StoredValues, Theme, WorkspaceProvider,
};

const MANIFEST: &str = include_str!("../../../../docs/abi/golden/manifest.json");
const REGISTER: &str = include_str!("../../../../docs/abi/golden/register-command.json");

/// The handle of the running call and that of its document.
const CALL: u64 = 5;
const DOCUMENT: u64 = 3;

fn manifest(json: &str) -> Arc<Manifest> {
    let file = with_section(b"\0asm\x01\0\0\0".to_vec(), &blob(json));
    Arc::new(Manifest::from_file(&file).unwrap_or_else(|error| panic!("{error}")))
}

/// A call of the golden plugin on `text`, whose revision is 1.
pub(super) fn call(text: &str) -> Call {
    call_with(MANIFEST, &Buffer::from_text(text))
}

fn call_with(json: &str, buffer: &Buffer) -> Call {
    let document = Document::new(DOCUMENT, buffer);
    Call::new(
        CALL,
        manifest(json),
        Vec::new(),
        b"input".to_vec(),
        Some(document),
    )
    .with_grants(granted())
}

/// Everything is granted here, so only the manifest decides.
fn granted() -> Arc<Grants> {
    Arc::new(Grants::new(CAPABILITIES).unwrap_or_else(|error| panic!("{error}")))
}

/// A record of `size` bytes with `longs` after its header.
fn record(magic: [u8; 4], longs: &[u64], rest: &[u8]) -> Vec<u8> {
    let mut bytes = [&magic[..], &[1, 0, 0, 0], &[0; 8]].concat();
    for long in longs {
        bytes.extend(long.to_le_bytes());
    }
    bytes.extend(rest);
    let size = u32::try_from(bytes.len()).unwrap_or(0);
    bytes[8..12].copy_from_slice(&size.to_le_bytes());
    bytes
}

fn range(revision: u64, start: u64, end: u64) -> Vec<u8> {
    record(*b"PRNG", &[DOCUMENT, revision, start, end], &[])
}

fn edit(revision: u64, entries: &[(u64, u64, &str)]) -> Vec<u8> {
    edit_of(DOCUMENT, revision, entries)
}

fn edit_of(document: u64, revision: u64, entries: &[(u64, u64, &str)]) -> Vec<u8> {
    let mut longs = vec![document, revision, entries.len() as u64];
    let mut texts = Vec::new();
    for (start, end, text) in entries {
        let at = 40 + 24 * entries.len() + texts.len();
        let at = if text.is_empty() { 0 } else { at as u64 };
        longs.extend([*start, *end, at | (text.len() as u64) << 32]);
        texts.extend(text.as_bytes());
    }
    record(*b"PEDT", &longs, &texts)
}

/// Runs a request and reads its whole result.
fn ask(call: &mut Call, kind: u32, input: &[u8]) -> Result<Vec<u8>, Status> {
    let length = call
        .request(CALL, kind, Ok(input))
        .map_err(|refusal| refusal.status())?;
    let result = call.result_read(CALL, 0).map(<[u8]>::to_vec);
    let result = result.map_err(|refusal| refusal.status())?;
    assert_eq!(result.len(), length);
    Ok(result)
}

/// The start, the document's length and the text of a chunk.
fn chunk(bytes: &[u8]) -> (u64, u64, &str) {
    let long = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or_default());
    let text = std::str::from_utf8(&bytes[64..]).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(long(40), long(32) + text.len() as u64);
    (long(32), long(48), text)
}

/// Reads `[start, end)` at the current revision.
fn read(call: &mut Call, start: u64, end: u64) -> Result<String, Status> {
    let bytes = ask(call, request::TEXT_READ, &range(0, start, end))?;
    Ok(chunk(&bytes).2.to_owned())
}

/// Runs an edit and returns the revision in its result.
fn revision_after(call: &mut Call, input: &[u8]) -> Result<u64, Status> {
    let result = ask(call, request::EDIT, input)?;
    assert_eq!(result.len(), 32);
    Ok(u64::from_le_bytes(
        result[24..].try_into().unwrap_or_default(),
    ))
}

/// Commits the document of `call` to `buffer`.
fn commit(call: Call, buffer: &mut Buffer) -> Result<(), Status> {
    let document = call.finish().0.document;
    let document = document.unwrap_or_else(|| panic!("no document"));
    document.commit(buffer).map_err(|refusal| refusal.status())
}

#[test]
fn a_read_is_clamped_to_the_text_and_to_characters() {
    let mut call = call("say h\u{e9}llo");
    assert_eq!(read(&mut call, 4, u64::MAX), Ok("h\u{e9}llo".to_owned()));
    // The end is inside the two bytes of the e with an accent.
    assert_eq!(read(&mut call, 4, 6), Ok("h".to_owned()));
    assert_eq!(read(&mut call, 5, 6), Ok(String::new()));
    assert_eq!(read(&mut call, 10, 10), Ok(String::new()));
    let bytes = ask(&mut call, request::TEXT_READ, &range(1, 0, 3));
    let bytes = bytes.unwrap_or_else(|status| panic!("{status:?}"));
    assert_eq!(chunk(&bytes), (0, 10, "say"));
    // The start must be a character boundary of the text.
    for start in [6, 11, u64::MAX] {
        assert_eq!(
            read(&mut call, start, u64::MAX),
            Err(Status::InvalidArgument)
        );
    }
}

#[test]
fn a_long_text_is_read_in_messages() {
    // 3 bytes a character, so a chunk of 999,936 bytes ends on a boundary
    // and the next one starts one byte later.
    let text = format!("x{}", "\u{65e5}".repeat(400_000));
    let mut call = call(&text);
    let mut seen = String::new();
    while seen.len() < text.len() {
        let input = range(0, seen.len() as u64, u64::MAX);
        let bytes = ask(&mut call, request::TEXT_READ, &input);
        let bytes = bytes.unwrap_or_else(|status| panic!("{status:?}"));
        assert!(bytes.len() <= MESSAGE_LIMIT);
        let (start, length, text) = chunk(&bytes);
        assert_eq!((start, length), (seen.len() as u64, 1_200_001));
        assert_ne!(text, "");
        seen.push_str(text);
    }
    assert_eq!(seen, text);

    // In a batch, the first items take the room and the last stay empty.
    let whole = range(0, 0, u64::MAX);
    let batch = write_batch(*b"PRNG", &[range(0, 0, 1), whole.clone(), whole]);
    let bytes = ask(&mut call, request::TEXT_READ, &batch);
    let bytes = bytes.unwrap_or_else(|status| panic!("{status:?}"));
    assert!(bytes.len() <= MESSAGE_LIMIT && bytes.len() > MESSAGE_LIMIT - 16);
    assert_eq!(chunk(&bytes[24..24 + 65]).2, "x");
    let last = &bytes[bytes.len() - 64..];
    assert_eq!(chunk(last), (0, 1_200_001, ""));
}

#[test]
fn edits_are_staged_as_one_undo_step() {
    let mut buffer = Buffer::from_text("one two");
    buffer
        .set_selection(Selection::new(4, 7))
        .unwrap_or_else(|error| panic!("{error}"));
    let mut call = call_with(MANIFEST, &buffer);
    let first = edit(1, &[(0, 3, "first"), (3, 3, "!"), (3, 3, "?"), (4, 7, "2")]);
    assert_eq!(revision_after(&mut call, &first), Ok(2));
    // Later requests see the staged text at the staged revision.
    assert_eq!(read(&mut call, 0, u64::MAX), Ok("first!? 2".to_owned()));
    assert_eq!(
        ask(&mut call, request::TEXT_READ, &range(1, 0, 1)),
        Err(Status::StaleRevision)
    );
    assert_eq!(
        revision_after(&mut call, &edit(1, &[(0, 0, "x")])),
        Err(Status::StaleRevision)
    );
    assert_eq!(revision_after(&mut call, &edit(2, &[(8, 9, "two")])), Ok(2));
    assert_eq!(buffer.text(), "one two");
    assert_eq!(commit(call, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "first!? two");
    // The buffer's revision is one lower than the ABI's.
    assert_eq!(buffer.revision(), 1);
    assert_eq!(buffer.selection(), Selection::new(8, 11));
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "one two");
    assert!(!buffer.can_undo());
}

#[test]
fn an_edit_that_keeps_the_text_keeps_the_revision() {
    let mut buffer = Buffer::from_text("abc");
    let mut call = call_with(MANIFEST, &buffer);
    let same = edit(1, &[(0, 1, "a"), (2, 2, "")]);
    assert_eq!(revision_after(&mut call, &same), Ok(1));
    assert_eq!(revision_after(&mut call, &edit(1, &[(0, 1, "")])), Ok(2));
    assert_eq!(commit(call, &mut buffer), Ok(()));
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("bc", 1));
}

#[test]
fn a_refused_edit_stages_nothing() {
    let mut buffer = Buffer::from_text("a\u{e9}b");
    let mut call = call_with(MANIFEST, &buffer);
    let one = edit(1, &[(0, 1, "x")]);
    let batch = |items: &[Vec<u8>]| write_batch(*b"PEDT", items);
    for (input, expected) in [
        // The last entry is bad: past the end, inside a character.
        (
            edit(1, &[(0, 1, "x"), (4, 5, "y")]),
            Status::InvalidArgument,
        ),
        (
            edit(1, &[(0, 1, "x"), (2, 3, "y")]),
            Status::InvalidArgument,
        ),
        (edit(1, &[(0, u64::MAX, "x")]), Status::InvalidArgument),
        (edit_of(CALL, 1, &[(0, 1, "x")]), Status::StaleHandle),
        (edit_of(0, 1, &[(0, 1, "x")]), Status::StaleHandle),
        (edit(2, &[(0, 1, "x")]), Status::StaleRevision),
        // The second item is bad, or edits the same document again.
        (
            batch(&[one.clone(), edit_of(9, 1, &[(0, 1, "x")])]),
            Status::StaleHandle,
        ),
        (batch(&[one.clone(), one.clone()]), Status::InvalidArgument),
        (range(1, 0, 1), Status::BadMagic),
        (Vec::new(), Status::BadSize),
    ] {
        assert_eq!(ask(&mut call, request::EDIT, &input), Err(expected));
        assert_eq!(read(&mut call, 0, 9), Ok("a\u{e9}b".to_owned()));
    }
    // A batch of one gets a batch back.
    let result = ask(&mut call, request::EDIT, &batch(&[one]));
    let result = result.unwrap_or_else(|status| panic!("{status:?}"));
    assert_eq!((&result[..4], result.len()), (&b"PBAT"[..], 24 + 32));
    assert_eq!(commit(call, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "x\u{e9}b");
}

#[test]
fn a_document_that_changed_keeps_the_newer_text() {
    let mut buffer = Buffer::from_text("abc");
    let mut call = call_with(MANIFEST, &buffer);
    assert_eq!(revision_after(&mut call, &edit(1, &[(0, 1, "x")])), Ok(2));
    buffer.insert("typed ");
    assert_eq!(commit(call, &mut buffer), Err(Status::StaleRevision));
    assert_eq!(buffer.text(), "typed abc");
}

#[test]
fn a_request_needs_its_declared_capability() {
    let without = |name: &str| MANIFEST.replace(&format!("\"{name}\""), "\"network.http\"");
    let buffer = Buffer::from_text("abc");
    for (capability, kind, input) in [
        ("document.read", request::TEXT_READ, range(0, 0, 1)),
        ("document.edit", request::EDIT, edit(1, &[(0, 1, "x")])),
        (
            "commands.register",
            request::REGISTER,
            REGISTER.as_bytes().to_vec(),
        ),
    ] {
        let mut allowed = call_with(MANIFEST, &buffer);
        assert!(ask(&mut allowed, kind, &input).is_ok(), "{capability}");
        let json = without(capability);
        assert_ne!(json, MANIFEST);
        let mut denied = call_with(&json, &buffer);
        assert_eq!(ask(&mut denied, kind, &input), Err(Status::Denied));
        // The capability comes first, so a bad input gives no other status
        // (`register` must read its input to know the capability).
        if kind != request::REGISTER {
            assert_eq!(ask(&mut denied, kind, b"bad"), Err(Status::Denied));
        }
        let transaction = denied.finish().0;
        assert_eq!(transaction.commands.len(), 0);
        assert!(transaction.document.is_some_and(|d| d.staged.is_empty()));
    }
}

#[test]
fn requests_that_come_later_are_unsupported() {
    let mut call = call("abc");
    for kind in [
        request::SURFACE_UPDATE,
        request::SERVICE_FIND,
        request::SERVICE_CALL,
        request::EVENT_SUBSCRIBE,
        request::EVENT_PUBLISH,
        request::JOB_SPAWN,
        request::JOB_CANCEL,
    ] {
        assert_eq!(ask(&mut call, kind, b"{}"), Err(Status::Denied), "{kind}");
    }
    for kind in [0, 0x0104, u32::MAX] {
        assert_eq!(ask(&mut call, kind, b"{}"), Err(Status::Unsupported));
    }
}

#[test]
fn a_command_is_registered_once_and_under_the_plugins_name() {
    let mut call = call("abc");
    let result = ask(&mut call, request::REGISTER, REGISTER.as_bytes());
    assert_eq!(result, Ok(b"{}".to_vec()));
    let point = |point: &str| REGISTER.replace("\"command\"", &format!("{point:?}"));
    for (input, expected) in [
        (REGISTER.to_owned(), Status::InvalidArgument),
        (
            REGISTER.replace("example.upper.run", "example.lower.run"),
            Status::BadJson,
        ),
        (REGISTER.replace("\"title\"", "\"titel\""), Status::BadJson),
        (REGISTER.replace("\"ctrl+shift+u\"", "1"), Status::BadJson),
        ("[]".to_owned(), Status::BadJson),
        (point("panel"), Status::Denied),
        // It takes no shortcut.
        (point("transform"), Status::BadJson),
        // It has no title.
        (point("highlighter"), Status::BadJson),
        (point("workspace_provider"), Status::Denied),
        (point("nothing"), Status::Unsupported),
    ] {
        assert_eq!(
            ask(&mut call, request::REGISTER, input.as_bytes()),
            Err(expected),
            "{input}"
        );
    }
    assert_eq!(
        ask(&mut call, request::REGISTER, b"{\"point\":\"\xff\"}"),
        Err(Status::InvalidUtf8)
    );
    let commands = call.finish().0.commands;
    let commands: Vec<_> = commands.into_iter().map(|(_, command)| command).collect();
    assert_eq!(
        commands,
        [Command {
            id: "example.upper.run".to_owned(),
            title: "Upper case selection".to_owned(),
            shortcut: Some("ctrl+shift+u".to_owned()),
        }]
    );
    // A command of an earlier call counts too.
    let ids = commands.into_iter().map(|command| command.id).collect();
    let mut later =
        Call::new(CALL, manifest(MANIFEST), ids, Vec::new(), None).with_grants(granted());
    assert_eq!(
        ask(&mut later, request::REGISTER, REGISTER.as_bytes()),
        Err(Status::InvalidArgument)
    );
}

#[test]
fn a_call_without_a_document_has_no_live_handle() {
    let mut call =
        Call::new(CALL, manifest(MANIFEST), Vec::new(), Vec::new(), None).with_grants(granted());
    assert_eq!(read(&mut call, 0, 1), Err(Status::StaleHandle));
    assert_eq!(
        ask(&mut call, request::EDIT, &edit(1, &[(0, 0, "x")])),
        Err(Status::StaleHandle)
    );
}

#[test]
fn every_host_function_refuses_another_call_handle() {
    let mut call = call("abc");
    for handle in [0, CALL - 1, CALL + 1, DOCUMENT] {
        let statuses = [
            call.input_read(handle, 0).err(),
            call.result_read(handle, 0).err(),
            call.output_write(handle, b"x").err(),
            call.error_set(handle, b"x").err(),
            call.error_get(handle).err(),
            call.is_cancelled(handle).err(),
            call.log(handle, 1, b"x").err(),
            call.request(handle, request::REGISTER, Ok(REGISTER.as_bytes()))
                .err(),
        ];
        for refusal in statuses {
            let status = refusal.map(|refusal| refusal.status());
            assert_eq!(status, Some(Status::StaleHandle));
        }
    }
    let (transaction, message) = call.finish();
    assert_eq!((transaction.commands.len(), message), (0, None));
}

#[test]
fn inputs_and_results_are_read_in_parts() {
    let mut call = call("abc");
    assert_eq!(call.input_read(CALL, 0), Ok(b"input".as_slice()));
    assert_eq!(call.input_read(CALL, 4), Ok(b"t".as_slice()));
    assert_eq!(call.input_read(CALL, 5), Ok(b"".as_slice()));
    let status = |answer: super::Answer<&[u8]>| answer.err().map(|refusal| refusal.status());
    assert_eq!(status(call.input_read(CALL, 6)), Some(Status::BadLength));
    // No request yet, one that succeeded, and one that failed after it.
    assert_eq!(status(call.result_read(CALL, 0)), Some(Status::NotFound));
    assert_eq!(read(&mut call, 0, 1), Ok("a".to_owned()));
    assert_eq!(call.result_read(CALL, 64), Ok(b"a".as_slice()));
    assert!(read(&mut call, 9, 9).is_err());
    assert_eq!(status(call.result_read(CALL, 0)), Some(Status::NotFound));
}

#[test]
fn the_message_of_a_failed_request_lasts_until_the_next_one() {
    let mut call = call("abc");
    assert_eq!(call.error_get(CALL), Ok(String::new()));
    assert!(read(&mut call, 9, 9).is_err());
    let expected = "offset 9 is past the end of the text (3 bytes)";
    assert_eq!(call.error_get(CALL), Ok(expected.to_owned()));
    assert_eq!(call.error_get(CALL), Ok(expected.to_owned()));
    assert!(read(&mut call, 0, 1).is_ok());
    assert_eq!(call.error_get(CALL), Ok(String::new()));
}

#[test]
fn texts_for_the_host_are_checked() {
    let mut call = call("abc");
    let status = |answer: super::Answer<()>| answer.err().map(|refusal| refusal.status());
    for (text, expected) in [
        (&b"\xff"[..], Status::InvalidUtf8),
        (b"a\0", Status::InvalidArgument),
        (b"\xef\xbb\xbfa", Status::InvalidArgument),
    ] {
        assert_eq!(status(call.error_set(CALL, text)), Some(expected));
        assert_eq!(status(call.log(CALL, 1, text)), Some(expected));
    }
    let long = "x".repeat(4_097);
    assert_eq!(status(call.log(CALL, 4, long.as_bytes())), None);
    // The cut is before a character that does not fit, and what follows it is
    // not read.
    let cut = [&long.as_bytes()[..4_095], "\u{e9}\0".as_bytes(), b"\xff"].concat();
    assert_eq!(status(call.log(CALL, 4, &cut)), None);
    let bad = [&long.as_bytes()[..4_094], b"\xffxx"].concat();
    assert_eq!(status(call.log(CALL, 4, &bad)), Some(Status::InvalidUtf8));
    for level in [0, 5] {
        assert_eq!(
            status(call.log(CALL, level, b"x")),
            Some(Status::InvalidArgument)
        );
    }
    assert_eq!(
        status(call.error_set(CALL, long.as_bytes())),
        Some(Status::LimitExceeded)
    );
    assert_eq!(status(call.error_set(CALL, &long.as_bytes()[1..])), None);
    assert_eq!(
        status(call.output_write(CALL, b"x")),
        Some(Status::InvalidArgument)
    );
    assert_eq!(call.is_cancelled(CALL), Ok(false));
    assert!(call.exhausted().is_none());
    assert_eq!(call.finish().1, Some(long[1..].to_owned()));
}

#[test]
fn an_input_over_the_message_limit_exhausts_the_call() {
    let mut call = call("abc");
    let long = vec![b' '; MESSAGE_LIMIT + 1];
    assert_eq!(
        ask(&mut call, request::REGISTER, &long[1..]),
        Err(Status::BadJson)
    );
    assert!(call.exhausted().is_none());
    assert_eq!(
        ask(&mut call, request::REGISTER, &long),
        Err(Status::LimitExceeded)
    );
    assert_eq!(call.exhausted(), Some(Limit::Message(MESSAGE_LIMIT)));
}

#[test]
fn one_chunk_fills_a_message_limit_that_is_no_multiple_of_8() {
    let read = |limit| {
        let mut call = call("abcdefghijkl").with_message_limit(limit);
        ask(&mut call, request::TEXT_READ, &range(0, 0, 12))
    };
    assert_eq!(read(71).map(|chunk| chunk.len()), Ok(71));
    assert_eq!(read(64).map(|chunk| chunk.len()), Ok(64));
    assert_eq!(read(63), Err(Status::LimitExceeded));
}

/// Each registration looks through all commands, so its cost grows with them.
#[test]
fn a_registration_costs_fuel_for_each_command_there_is() {
    let commands = |count: usize| {
        let command = |index| format!("example.other.{index}");
        (0..count).map(command).collect::<Vec<_>>()
    };
    let mut call =
        Call::new(CALL, manifest(MANIFEST), commands(500), Vec::new(), None).with_grants(granted());
    call.set_fuel(700);
    assert!(ask(&mut call, request::REGISTER, REGISTER.as_bytes()).is_ok());
    assert_eq!(call.fuel(), Some(200));
    let second = REGISTER.replace("upper.run", "upper.two");
    let second = ask(&mut call, request::REGISTER, second.as_bytes());
    assert_eq!((second, call.fuel()), (Err(Status::LimitExceeded), None));
}

/// A batch that fails at its last item reads nothing for the ones before it,
/// and a result is paid for before it is made.
#[test]
fn a_read_is_paid_for_first() {
    let mut call = call(&"x".repeat(1_000));
    call.set_fuel(1_000);
    // 40 units for the two ranges.
    let bad = write_batch(*b"PRNG", &[range(0, 0, 1_000), range(0, 2_000, 2_000)]);
    let refused = ask(&mut call, request::TEXT_READ, &bad);
    assert_eq!(refused, Err(Status::InvalidArgument));
    assert_eq!(call.fuel(), Some(960));
    // 20 units and 1,064 bytes.
    assert!(ask(&mut call, request::TEXT_READ, &range(0, 0, 1_000)).is_ok());
    assert_eq!(call.fuel(), Some(960 - 20 - 133));
    call.set_fuel(100);
    let poor = ask(&mut call, request::TEXT_READ, &range(0, 0, 1_000));
    assert_eq!((poor, call.fuel()), (Err(Status::LimitExceeded), None));
}

/// The host quotes what the plugin sent, but no more than an error message
/// holds.
#[test]
fn a_message_of_the_host_is_short() {
    let mut call = call("abc");
    let input = format!("{{\"point\":\"{}\"}}", "a".repeat(100_000));
    let refused = ask(&mut call, request::REGISTER, input.as_bytes());
    assert_eq!(refused, Err(Status::Unsupported));
    let length = call.error_get(CALL).map(|message| message.len());
    assert_eq!(length, Ok(4_096));
}

/// A call of a highlighter for the part at `start`, which can go on from
/// `resumed`.
fn highlighter(buffer: &Buffer, start: usize, resumed: Option<Mark>) -> Call {
    let asked = Highlighting {
        plugin: 0,
        styles: 1,
        start,
        resumed,
        has_kept: false,
    };
    let transaction = Transaction::on(Document::new(DOCUMENT, buffer));
    let transaction = transaction.highlighting(asked, 0, start..buffer.len());
    call_with(MANIFEST, buffer).continuing(0, transaction)
}

fn mark(offset: usize, seen: usize, state: &str) -> Mark {
    Mark {
        offset,
        seen,
        state: state.to_owned(),
    }
}

fn keep(marks: &str, again: bool) -> Vec<u8> {
    format!(r#"{{"marks":[{marks}],"again":{again}}}"#).into_bytes()
}

#[test]
fn a_highlighter_learns_where_it_can_go_on() {
    let buffer = Buffer::from_text("abc");
    for (resumed, expected) in [
        (None, r#"{"offset":0,"state":null}"#),
        (
            Some(mark(2, 9, "a \"b\"")),
            r#"{"offset":2,"state":"a \"b\""}"#,
        ),
    ] {
        let mut call = highlighter(&buffer, 3, resumed);
        let answer = ask(&mut call, request::HIGHLIGHT_RESUME, b"{}");
        assert_eq!(answer, Ok(expected.as_bytes().to_vec()));
        let typo = ask(&mut call, request::HIGHLIGHT_RESUME, br#"{"at":1}"#);
        assert_eq!(typo, Err(Status::BadJson));
    }
    // A command, and the plugin of a service that the highlighter calls.
    let transaction = highlighter(&buffer, 3, None).finish().0;
    let service = call_with(MANIFEST, &buffer).continuing(1, transaction);
    for mut other in [call("abc"), service] {
        for (kind, input) in [
            (request::HIGHLIGHT_RESUME, b"{}".to_vec()),
            (request::HIGHLIGHT_KEEP, keep("", false)),
        ] {
            assert_eq!(ask(&mut other, kind, &input), Err(Status::Unsupported));
        }
    }
}

#[test]
fn a_highlighter_keeps_marks_in_the_text() {
    let buffer = Buffer::from_text("a\u{e9}bc");
    let state = |length: usize| "s".repeat(length);
    let one =
        |offset: &str, seen: &str| format!(r#"{{"offset":{offset},"seen":{seen},"state":""}}"#);
    let many = |count: usize| vec![one("0", "0"); count].join(",");
    for (marks, expected) in [
        (one("6", "6"), Status::InvalidArgument),
        (one("2", "2"), Status::InvalidArgument),
        (one("3", "2"), Status::InvalidArgument),
        (one("-1", "2"), Status::InvalidArgument),
        (one("1.5", "2"), Status::BadJson),
        (many(2), Status::InvalidArgument),
        (
            [one("3", "3"), one("1", "3")].join(","),
            Status::InvalidArgument,
        ),
        (many(1_025), Status::LimitExceeded),
        (
            format!(r#"{{"offset":1,"seen":1,"state":"{}"}}"#, state(257)),
            Status::LimitExceeded,
        ),
        (r#"{"offset":1,"seen":1}"#.to_owned(), Status::BadJson),
        ("1".to_owned(), Status::BadJson),
    ] {
        let mut call = highlighter(&buffer, 5, None);
        let input = keep(&marks, false);
        let answer = ask(&mut call, request::HIGHLIGHT_KEEP, &input);
        assert_eq!(answer, Err(expected), "{marks:.80}");
        assert_eq!(call.finish().0.found.marks, []);
    }
    let mut call = highlighter(&buffer, 5, None);
    let input = format!(
        r#"{},{{"offset":5,"seen":99,"state":"{}"}}"#,
        one("0", "0"),
        state(256)
    );
    let input = keep(&input, false);
    let answer = ask(&mut call, request::HIGHLIGHT_KEEP, &input);
    assert_eq!(answer, Ok(b"{}".to_vec()));
    let twice = ask(&mut call, request::HIGHLIGHT_KEEP, &input);
    assert_eq!(twice, Err(Status::InvalidArgument));
    let found = call.finish().0.found;
    let kept = [mark(0, 0, ""), mark(5, 99, &state(256))];
    assert_eq!((&found.marks[..], found.again), (&kept[..], false));
}

/// Otherwise Pleat would ask without an end.
#[test]
fn a_highlighter_that_goes_on_comes_nearer_to_its_part() {
    let buffer = Buffer::from_text("abcdefgh");
    let one = |offset: usize| format!(r#"{{"offset":{offset},"seen":{offset},"state":""}}"#);
    let span = HighlightSpan {
        start: 0,
        end: 1,
        style: 0,
    };
    let answer = |marks: &str, count: usize| {
        let mut call = highlighter(&buffer, 6, Some(mark(2, 2, "")));
        let input = keep(marks, true);
        let kept = ask(&mut call, request::HIGHLIGHT_KEEP, &input);
        assert_eq!(kept, Ok(b"{}".to_vec()));
        let highlight = Highlight {
            document: DOCUMENT,
            revision: 1,
            spans: vec![span; count],
        };
        let output = call.highlight_output(&highlight.write());
        output.map_err(|refusal| refusal.status())
    };
    assert_eq!(answer(&one(3), 0), Ok(()));
    assert_eq!(answer(&[one(6), one(8)].join(","), 0), Ok(()));
    for marks in [String::new(), one(2), one(1), one(7)] {
        assert_eq!(answer(&marks, 0), Err(Status::InvalidArgument), "{marks}");
    }
    assert_eq!(answer(&one(3), 1), Err(Status::InvalidArgument));
}

fn status<T>(answer: super::Answer<T>) -> Option<Status> {
    answer.err().map(|refusal| refusal.status())
}

/// The golden manifest with `capability` in place of the one for commands.
fn manifest_with(capability: &str) -> String {
    let old = "\"commands.register\"";
    assert!(MANIFEST.contains(old));
    MANIFEST.replace(old, &format!("\"{capability}\""))
}

fn command(id: &str, title: &str) -> Command {
    Command {
        id: id.to_owned(),
        title: title.to_owned(),
        shortcut: None,
    }
}

fn service(id: &str) -> Service {
    Service {
        id: id.to_owned(),
        version: semver::Version::new(1, 0, 0),
    }
}

/// Staged effects of each kind, `count` times the same one.
fn times<T: Clone>(effect: T, count: usize) -> Vec<(usize, T)> {
    vec![(0, effect); count]
}

#[test]
fn a_registration_costs_fuel_for_each_thing_that_has_a_name() {
    let name = || "example.upper.other".to_owned();
    let mut call = call("abc");
    call.registered = vec![name(); 2];
    call.services = vec![service(&name()); 3];
    let staged = &mut call.transaction;
    staged.commands = times(command(&name(), "T"), 4);
    let transform = Transform {
        id: name(),
        title: name(),
    };
    staged.transforms = times(transform, 5);
    let highlighter = Highlighter {
        id: name(),
        languages: Vec::new(),
        styles: Vec::new(),
    };
    staged.highlighters = times(highlighter, 6);
    let file_type = FileType {
        id: name(),
        title: name(),
        language: name(),
        extensions: Vec::new(),
        names: Vec::new(),
    };
    staged.file_types = times(file_type, 7);
    let renderer = Renderer {
        id: name(),
        title: name(),
        languages: Vec::new(),
        modes: Vec::new(),
        styles: Vec::new(),
        parts: false,
    };
    staged.renderers = times(renderer, 8);
    let theme = Theme {
        id: name(),
        title: name(),
        appearance: Appearance::Dark,
        tokens: Vec::new(),
    };
    staged.themes = times(theme, 9);
    let provider = WorkspaceProvider {
        id: name(),
        title: name(),
    };
    staged.workspace_providers = times(provider, 10);
    let surface = Surface {
        id: name(),
        title: name(),
        kind: SurfaceKind::Panel,
        styles: Vec::new(),
        document_bound: false,
        side: Side::Left,
        shortcut: None,
        tree: None,
        handle: 0,
    };
    staged.surfaces = times(surface, 11);
    staged.services = times(service(&name()), 12);
    call.set_fuel(100);
    assert!(ask(&mut call, request::REGISTER, REGISTER.as_bytes()).is_ok());
    assert_eq!(call.fuel(), Some(100 - (2..=12).sum::<u64>()));
}

#[test]
fn what_a_plugin_has_counts_with_its_services_and_subscriptions() {
    let active = crate::Active {
        program: None,
        code: None,
        commands: vec![command("a.bb", "ccc")],
        transforms: Vec::new(),
        highlighters: Vec::new(),
        file_types: Vec::new(),
        renderers: Vec::new(),
        themes: Vec::new(),
        workspace_providers: Vec::new(),
        surfaces: Vec::new(),
        services: vec![service("ddddd")],
        subscriptions: vec!["eeeeee".to_owned()],
        document: None,
    };
    assert_eq!(call("abc").with_own(&active, &[]).own_size, 4 + 3 + 5 + 6);
}

#[test]
fn an_output_may_fill_the_message_limit() {
    let mut call = call("abc").with_output().with_message_limit(4);
    assert_eq!(status(call.output_write(CALL, b"abcd")), None);
    assert_eq!(status(call.output_write(CALL, b"")), None);
    let over = call.output_write(CALL, b"e");
    assert_eq!(status(over), Some(Status::LimitExceeded));
}

#[test]
fn a_whole_message_for_the_log_ends_with_a_whole_character() {
    let call = call("abc");
    let cut = call.log(CALL, 1, b"a\xc3");
    assert_eq!(status(cut), Some(Status::InvalidUtf8));
}

#[test]
fn a_highlighter_keeps_as_many_marks_as_the_limit_says_and_pays_for_each() {
    let buffer = Buffer::from_text(&"x".repeat(MAX_MARKS));
    let marks = |count: usize| {
        let one = |at| format!(r#"{{"offset":{at},"seen":{at},"state":""}}"#);
        keep(&(0..count).map(one).collect::<Vec<_>>().join(","), false)
    };
    let mut most = highlighter(&buffer, MAX_MARKS, None);
    let kept = ask(&mut most, request::HIGHLIGHT_KEEP, &marks(MAX_MARKS));
    assert_eq!(kept, Ok(b"{}".to_vec()));
    let mut two = highlighter(&buffer, 5, None);
    two.set_fuel(100);
    assert!(ask(&mut two, request::HIGHLIGHT_KEEP, &marks(2)).is_ok());
    assert_eq!(two.fuel(), Some(100 - 2 * 20));
}

#[test]
fn the_events_of_a_call_may_fill_the_message_limit() {
    let input = br#"{"event":"example.upper.said","payload":{"n":1}}"#;
    let size = "example.upper.said".len() + r#"{"n":1}"#.len();
    let mut call = call("abc");
    call.transaction.events_size = MESSAGE_LIMIT - size;
    assert_eq!(status(call.event_publish(input)), None);
    let over = call.event_publish(input);
    assert_eq!(status(over), Some(Status::LimitExceeded));
}

#[test]
fn the_jobs_that_wait_may_fill_the_message_limit() {
    let input = br#"{"name":"example.upper.work","params":{}}"#;
    let spawn = |waiting: usize| {
        let mut call = call("abc").with_jobs(vec![(1, waiting)]);
        status(call.job_spawn(input))
    };
    assert_eq!(spawn(MESSAGE_LIMIT - 2), None);
    assert_eq!(spawn(MESSAGE_LIMIT - 1), Some(Status::LimitExceeded));
}

#[test]
fn an_output_may_nest_as_deep_as_the_host_can_wrap() {
    let nested = |levels: usize| {
        let open = r#"{"a":"#.repeat(levels - 1);
        format!("{open}{{}}{}", "}".repeat(levels - 1))
    };
    let checked = |levels| {
        let output = nested(levels);
        status(check_wrapped(output.as_bytes(), MESSAGE_LIMIT))
    };
    assert_eq!(checked(62), None);
    assert_eq!(checked(63), Some(Status::LimitExceeded));
}

#[test]
fn cancelling_a_staged_job_leaves_the_others() {
    let job = |handle| StagedJob {
        handle,
        name: String::new(),
        params: String::new(),
        is_stopped: false,
    };
    let mut transaction = Transaction {
        jobs: vec![(0, job(1)), (0, job(2))],
        ..Transaction::default()
    };
    assert!(!transaction.cancel_job(0, 3));
    assert!(transaction.cancel_job(0, 2));
    let own = transaction.jobs.iter().filter(|(owner, _)| *owner == 0);
    assert_eq!(own.map(|(_, job)| job.handle).collect::<Vec<_>>(), [1]);
}

#[test]
fn a_panel_can_stand_on_the_right() {
    let json = manifest_with("ui.render");
    let mut call = call_with(&json, &Buffer::from_text("abc"));
    let input =
        br#"{"point":"panel","id":"example.upper.p","title":"T","styles":[],"side":"right"}"#;
    assert!(ask(&mut call, request::REGISTER, input).is_ok());
    let sides = call.finish().0.surfaces.into_iter();
    let sides: Vec<_> = sides.map(|(_, surface)| surface.side).collect();
    assert_eq!(sides, [Side::Right]);
}

/// A call with `count` panels of one style, and their handles.
fn with_panels(count: usize) -> (Call, Vec<u64>) {
    let json = manifest_with("ui.render");
    let mut call = call_with(&json, &Buffer::from_text("abc"));
    for index in 0..count {
        let input = format!(
            r#"{{"point":"panel","id":"example.upper.p{index}","title":"T","styles":["text"]}}"#
        );
        assert!(ask(&mut call, request::REGISTER, input.as_bytes()).is_ok());
    }
    let handles = call.surfaces.iter().map(|surface| surface.handle).collect();
    (call, handles)
}

/// `tree` for the surface with `handle`.
fn on_surface(mut tree: Vec<u8>, handle: u64) -> Vec<u8> {
    tree[16..24].copy_from_slice(&handle.to_le_bytes());
    tree
}

#[test]
fn trees_cost_fuel_for_each_node_and_each_surface_that_is_searched() {
    let (mut call, handles) = with_panels(3);
    let two = record_tree(&[(1, u32::MAX, 0, 0, ""), (3, 0, 0, 0, "a")]);
    let trees = batch(&[
        on_surface(two, handles[0]),
        on_surface(word("b"), handles[1]),
    ]);
    call.set_fuel(1_000);
    assert!(ask(&mut call, request::SURFACE_UPDATE, &trees).is_ok());
    assert_eq!(call.fuel(), Some(1_000 - 3 * 20 - 2 * 3));
}

#[test]
fn the_trees_of_a_plugin_may_fill_their_room() {
    let (call, handles) = with_panels(1);
    let mut call = call.with_message_limit(1_000);
    let tree = on_surface(word("abcd"), handles[0]);
    let size = tree_size(1, 4);
    let room = 16 * 1_000;
    call.trees_size = room - size + 1;
    let over = ask(&mut call, request::SURFACE_UPDATE, &tree);
    assert_eq!(over, Err(Status::LimitExceeded));
    call.trees_size = room - size;
    assert!(ask(&mut call, request::SURFACE_UPDATE, &tree).is_ok());
    assert_eq!(call.trees_size, room);
}

#[test]
fn a_selection_may_be_a_caret() {
    let mut call = call("abc").asked_for();
    let input = br#"{"document":"0000000000000003","revision":1,"start":1,"end":1}"#;
    let selected = ask(&mut call, request::DOCUMENT_SELECT, input);
    assert_eq!(selected, Ok(b"{}".to_vec()));
    let showing = call.finish().0.showing;
    assert!(matches!(showing, Some(Showing::Range(range)) if range == (1..1)));
}

#[test]
fn values_over_the_message_limit_are_not_read_to_the_end() {
    let call = call("abc").with_message_limit(10);
    let key = "a".to_owned();
    let values = std::iter::once((&key, "\"0123456789\""))
        .chain(std::iter::from_fn(|| panic!("a value after the limit")));
    let answer = call.values_of("the input", b"{}", values);
    assert_eq!(status(answer), Some(Status::LimitExceeded));
}

#[test]
fn a_storage_costs_fuel_for_its_keys_the_staged_ones_and_its_bytes() {
    let text = r#"{"a":1,"bb":"0123456789012345"}"#;
    let kept = StoredValues::parse(text).unwrap_or_else(|error| panic!("{error}"));
    let mut call = call("abc");
    call.storages = Storages::new(move |_| Stored::Values(kept.clone()));
    let mut staged = Staged::default();
    let added = staged.add(r#"{"c":1,"d":2,"e":3}"#);
    assert_eq!(status(added), None);
    call.transaction.stored.insert(0, Arc::new(staged));
    call.set_fuel(1_000);
    assert_eq!(status(call.storage_get(b"{}")), None);
    let needed = (2 + 3) * 20 + text.len() as u64 / 8;
    assert_eq!(call.fuel(), Some(1_000 - needed));
}

#[test]
fn what_a_call_changes_costs_fuel_for_each_item() {
    let used = |change: &dyn Fn(&mut Call) -> super::Answer<Vec<u8>>| {
        let mut call = call("abc");
        call.set_fuel(1_000);
        assert_eq!(status(change(&mut call)), None);
        1_000 - call.fuel().unwrap_or(0)
    };
    let one = used(&|call| call.storage_set(br#"{"values":{"a":1}}"#));
    let three = used(&|call| call.storage_set(br#"{"values":{"a":1,"b":2,"c":3}}"#));
    assert_eq!(three - one, 2 * 20);
    let texts = [(0, 0, "x"), (1, 1, "x"), (2, 2, "x")];
    let one = used(&|call| call.edit(&edit(1, &texts[..1])));
    let three = used(&|call| call.edit(&edit(1, &texts)));
    assert_eq!(three - one, 2 * 20);
}

#[test]
fn a_subscription_costs_fuel_for_each_one_before_it() {
    let mut call = call("abc");
    call.subscribed = vec!["a.b".to_owned(); 2];
    call.transaction.subscriptions = times("a.c".to_owned(), 3);
    call.set_fuel(100);
    let answer = call.event_subscribe(br#"{"event":"a.d"}"#);
    assert_eq!(status(answer), None);
    assert_eq!(call.fuel(), Some(100 - 5));
}

#[test]
fn an_output_may_be_as_long_as_the_host_can_wrap() {
    let output = br#"{"a":"b"}"#;
    // What the host puts around it takes 4,096 bytes at most.
    let checked = |room: usize| status(check_wrapped(output, 4_096 + room));
    assert_eq!(checked(output.len()), None);
    for room in [output.len() - 1, output.len() - 2] {
        assert_eq!(checked(room), Some(Status::LimitExceeded));
    }
}

#[test]
fn values_may_fill_the_message_limit() {
    let answer = |limit| {
        let call = call("abc").with_message_limit(limit);
        let key = "a".to_owned();
        status(call.values_of("the input", b"{}", std::iter::once((&key, "1"))))
    };
    let length = r#"{"values":{"a":1}}"#.len();
    assert_eq!(answer(length), None);
    assert_eq!(answer(length - 1), Some(Status::LimitExceeded));
}
