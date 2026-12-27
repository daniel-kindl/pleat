# Plugin API 0.3 (proposal)

Status: proposal of 2026-12-27. The owner asked the agent to design and build
the additions that the bundled plugins of plan increment 13 need. An independent
review comes before any code. Each part moves into [v1.md](v1.md) with its code,
as the parts of [0.2](api-0.2.md) did.

Every addition is a new request kind, a new invocation kind, a new node kind, a
bit of a field that had to be 0, or a new key. No layout, magic number or
function table changes, so the ABI version stays 1. A plugin runs only with its
own minor version while the API is `0.x` (R-020), so each plugin for 0.2 needs
`"api": "0.3"` and a new build. No Pleat is released, so that is only the
samples, the templates and the test plugins.

## What each plugin needs

| Plugin | Needs |
| --- | --- |
| `syntax-highlight` | Nothing new |
| `markdown` | Text styles, paragraphs |
| `workspace` | Private storage |
| `file-explorer` | Folders of the workspace, buttons, opening a file |
| `search` | Folders and files of the workspace, buttons, an input line, opening a file at a place |

## 1. Private storage

| Kind | Value | Input | Result | Capability | Effects |
| --- | --- | --- | --- | --- | --- |
| `storage_get` | 0x0209 | `{"keys": [<string>, ...]}`, or `{}` for all | `{"values": {<key>: <value>, ...}}`, only keys that exist | `storage.private` | None |
| `storage_set` | 0x020A | `{"values": {<key>: <value or null>, ...}}` | `{}` | `storage.private` | Stages the values, written after the commit (8.8). `null` removes a key |

- A key is a string of 1 to 128 bytes without U+0000, and a value is any JSON
  that 11.1 allows in a plugin's own object.
- A plugin has at most 1,000,000 bytes, counted as the JSON object of all its
  keys and values. A `storage_set` over that fails with
  `PLEAT_ERR_LIMIT_EXCEEDED` and stages nothing.
- A later request in the same transaction sees the staged values, as with `edit`.
  Of two transactions, the one that commits last wins, key by key.
- Pleat keeps them in `data/plugins/<id>.json` and writes the file whole, through
  another file that takes its place. All windows share one storage for each
  plugin. A file that Pleat cannot read is not written over: each request
  fails with `PLEAT_ERR_INTERNAL`, and the log says so once.
- If a write fails, the values stay for this process, and Pleat tells the user.
- Pleat never deletes the file. A disabled plugin finds its values again.

## 2. The folders of the workspace

A window has a workspace: the folders that the user opened in it (plan increment
12n). A plugin with `workspace.read` can read those that the user opened himself,
and never one that only a provider named (11.9).

| Kind | Value | Input | Result | Capability |
| --- | --- | --- | --- | --- |
| `workspace_roots` | 0x020B | `{}` | `{"roots": [{"root": <handle>, "name": <string>, "path": <string or null>, "missing": <boolean>}, ...]}` | `workspace.read` |
| `folder_read` | 0x020C | `{"root": <handle>, "path": <relative path>, "after": <string or null>}` | `{"entries": [{"name": <string>, "kind": <kind>, "size": <integer>}, ...], "skipped": <integer>, "more": <boolean>}` | `workspace.read` |
| `file_read` | 0x020D | `{"root": <handle>, "path": <relative path>, "offset": <integer>, "length": <integer>}` | The bytes of the file, not JSON | `workspace.read` |

- `workspace_roots` lists only the folders that the plugin can read, in the order
  of the workspace. `path` is null if it is not valid UTF-8. A handle is stale when
  the folder leaves the workspace or the plugin loses its grant. The host event
  `pleat.workspace.changed`, with the payload `{}`, tells of a change to each
  subscriber.
- A relative path has the separator `/` on each system, no empty component and no
  `.` or `..`. The empty path is the folder itself. On Windows a component also
  has no `\` and no `:`. Anything else fails with `PLEAT_ERR_INVALID_ARGUMENT`.
- `kind` is `"file"`, `"folder"`, `"link"` or `"other"`. Entries are in byte
  order of their names. `after` continues after a name, and `more` says that there
  are others: one answer has at most 4,096 entries and fits one message. `skipped`
  counts the names in this answer that are not valid UTF-8, which JSON cannot hold.
- **Links.** Pleat opens each component of a path without following a link, so a
  request never leaves the folder, also when a folder is replaced meanwhile. A
  path with a link in it fails with `PLEAT_ERR_DENIED`. A junction or another
  reparse point of Windows is a link.
- `file_read` gives at most the bytes that exist and that fit one message, and none
  at or after the end. Only a regular file can be read: a pipe or a device fails
  with `PLEAT_ERR_INVALID_ARGUMENT`, without waiting for it.
- What does not exist fails with `PLEAT_ERR_NOT_FOUND`, and what the system refuses
  with `PLEAT_ERR_DENIED`. `error_get` has the reason of the system.
- A file on disk can differ from its open document. A plugin that wants the text of
  the active document asks for it with `text_read`.
- These requests can wait for a disk. A plugin asks for one folder at a time in an
  interactive call, and does longer work in a job. While a job runs, Pleat checks
  its cancellation before each request and after each 1 MB.

`workspace.write`, `fs.read` and `fs.write` stay without a request.

## 3. Opening a document

| Kind | Value | Input | Result | Capability | Effects |
| --- | --- | --- | --- | --- | --- |
| `document_open` | 0x020E | `{"root": <handle>, "path": <relative path>, "line": <integer>, "column": <integer>, "length": <integer>}` | `{}` | `workspace.read` | Shows the file after the commit |
| `document_select` | 0x020F | `{"document": <handle>, "revision": <integer>, "start": <integer>, "end": <integer>}` | `{}` | `document.read` | Selects the range after the commit |

- Only a call that the user started can do this: `command` and `action` (section
  4). In another invocation it fails with `PLEAT_ERR_DENIED`, so no plugin takes
  the keyboard away by itself. One call can have one of the two, once.
- `document_open` shows the tab of the file or opens one, in the window of the call,
  as when the user chooses the file. The keyboard goes to the text.
- `line` counts from 1, and 0 leaves the caret where it is. `column` counts bytes
  in the line from 0, and `length` is the length of the selection in bytes. Pleat
  lowers each to what exists and to a character boundary, because the text may
  have changed. If `line` is 0, the two others are 0 too.
- If the file cannot be opened, the user sees the reason. The plugin does not.

## 4. Buttons and an input line

Two new node kinds of a render tree (7.8), for panels and surfaces. In the view of
a renderer they fail with `PLEAT_ERR_INVALID_ARGUMENT`.

| Kind | Value | `value` | `text` | Children |
| --- | --- | --- | --- | --- |
| Button | 9 | Action number, from 1 | empty | Any but a button or an input line, at least one |
| Input line | 10 | Action number, from 1 | The text that it starts with, without a line break | None |

- An action number is unique in its tree.
- `Tab` and `Shift+Tab` go through the buttons and the input lines of a panel, and
  `Down` and `Up` too, except that they are the only keys for that inside a long
  list. `Enter` and a click run a button. The focused one has the outline of
  DESIGN.md, and it stays in view.
- After a new tree, the focus stays on the same action number, or goes to the
  nearest one before it.
- The text of an input line belongs to the user. A new tree keeps it, unless the
  input line has another `text` than in the tree before: then it has that one.
- Input methods, selection and clipboard work in it as in the palette.

A new invocation tells the plugin:

| Kind | Value | Input | Output | Fuel (WASM) | Cancelled when |
| --- | --- | --- | --- | --- | --- |
| `action` | 9 | JSON | Empty | Interactive | The plugin or the host shuts down |

```json
{"surface": "0000000300000001", "action": 7, "kind": "press",
 "texts": {"1": "needle"}}
```

- `kind` is `"press"` for a button, and `"submit"` for `Enter` in an input line.
  There is none for each typed character in 0.3.
- `texts` has the text of each input line of the surface, by its action number.
- An action of a tree that is not the shown one any more is not sent.
- The call can do what a `command` can. Its answer is normally a
  `surface_update`.
- A new trigger is not needed: the plugin made the tree, so it runs.

`register` of a `panel` gets the optional key `side`: `"left"` or `"right"`, which
is the default. A panel on the left stands below the document list.

## 5. Text styles and paragraphs

`flags` of a text node (7.8), which had to be 0:

| Bits | Meaning |
| --- | --- |
| 0 | Bold |
| 1 | Italic |
| 2 | Struck through |
| 3 | Underlined |
| 4 | Monospaced |
| 8 to 10 | Size: 0 as the surface, 1 to 6 as a heading of that level |

`flags` of a border node: bit 0 draws only its left edge, as for a quote. Each other
bit, and `flags` of each other kind, stay 0. A size of 7 is not valid.

| Kind | Value | `value` | `text` | Children |
| --- | --- | --- | --- | --- |
| Paragraph | 11 | 0 | empty | Text nodes only, at least one |

- The text nodes of a paragraph follow each other in one text, which wraps at the
  width of the paragraph and has the direction of its first strong character. A
  line break in a text node is a break in the paragraph.
- Outside a paragraph, each text node is a block of its own, as before.

## Changes in the limits

- A plugin has at most 1,000,000 bytes of private storage.
- `folder_read` has at most 4,096 entries in one answer.

## Not in 0.3

- Writing, creating, renaming or deleting files. No requirement of the first
  release needs it.
- Reading through a link, also one that stays inside its folder. The explorer
  shows it as a link.
- Links in a preview that the user can follow, and check boxes that change the
  text: both are input into a view of a renderer.
- An input event for each character, a tree that scrolls to a node, drag and drop
  and context menus.
- A part of a document in a preview (decision 4 of 0.2).

## Checks

- Golden payloads: a tree with each new node kind and flag, one with a button in a
  button, one with an unknown flag, and the JSON of each request.
- The conformance plugins in Rust and C11 use each request and node in WASM and in
  native form (AC-012, AC-016), and the fixture of AC-014 tries each one without
  its grant.
- The fuzz targets of render trees and of JSON input get the new forms.
- Paths: `..`, absolute paths, a drive, a link, a junction, a folder that is
  replaced by a link while it is read, a pipe and a name that is not UTF-8.
