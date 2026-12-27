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
| `syntax-highlight` | Highlighting a long text in steps |
| `markdown` | Text styles, paragraphs |
| `workspace` | Private storage |
| `file-explorer` | Folders of the workspace, buttons, opening a file |
| `search` | Folders and files of the workspace, buttons, an input line, opening a file at a place |

## 1. Private storage

| Kind | Value | Input | Result | Capability | Effects |
| --- | --- | --- | --- | --- | --- |
| `storage_get` | 0x0209 | `{"keys": [<string>, ...]}`, or `{}` for all | `{"values": {<key>: <value>, ...}}`, only keys that exist | `storage.private` | None |
| `storage_set` | 0x020A | `{"values": {<key>: <value or null>, ...}}` | `{}` | `storage.private` | Stages the values, written after the commit (8.8). `null` removes a key |

- A key is a string of 1 to 128 bytes without U+0000. A value is any JSON that
  11.1 allows in a plugin's own object, at most 60 levels deep.
- The size of the storage is the length of the JSON object with all keys and
  values, written without spaces between its parts. It is at most 900,000 bytes, or
  the message limit of the plugin less 4,096 bytes if that is lower, so
  `storage_get` can always answer. A `storage_set` that goes over it with what the
  transaction sees fails with `PLEAT_ERR_LIMIT_EXCEEDED` and stages nothing.
- A later request in the same transaction sees the staged values, as with `edit`.
  What a failed `service_call` staged goes with its other effects (8.8).
- All windows share one storage for each plugin. At the commit, Pleat merges the
  staged keys into what the storage has then, in one step. Of two transactions on
  one key, the later commit wins. If the result is over the limit, the transaction
  fails as when a document changed meanwhile (8.8), with
  `PLEAT_ERR_LIMIT_EXCEEDED`.
- Pleat keeps the values in `data/plugins/plugin-<id>.json` and writes the file
  whole, through another file that takes its place. The prefix keeps an identifier
  such as `con` from naming a device on Windows. Pleat reads only a regular file
  there, and follows no link. If it cannot read the file, it does not write over it:
  each request fails with `PLEAT_ERR_INTERNAL`, and the log says so once.
- If a write fails, the values stay for this process, and Pleat tells the user.
- Pleat never deletes the file. A disabled plugin finds its values again.

## 2. The folders of the workspace

A window has a workspace: the folders that the user opened in it (plan increment
12n). A plugin with `workspace.read` can read those that the user opened himself,
and never one that only a provider named (11.9), also not after a restart.

| Kind | Value | Input | Result | Capability |
| --- | --- | --- | --- | --- |
| `workspace_roots` | 0x020B | `{}` | `{"roots": [{"root": <handle>, "name": <string>, "path": <string or null>, "missing": <boolean>}, ...]}` | `workspace.read` |
| `folder_read` | 0x020C | `{"root": <handle>, "path": <relative path>, "after": <string or null>}` | `{"entries": [{"name": <string>, "kind": <kind>, "size": <integer>}, ...], "skipped": <integer>, "more": <boolean>}` | `workspace.read` |
| `file_read` | 0x020D | `{"root": <handle>, "path": <relative path>, "offset": <integer>, "length": <integer>}` | The bytes of the file, not JSON | `workspace.read` |

- `workspace_roots` lists only the folders that the plugin can read, in the order
  of the workspace. `path` is null if it is not valid UTF-8, and `name` then has
  U+FFFD for each wrong part. The host event `pleat.workspace.changed`, with the
  payload `{}`, tells each subscriber of a change.
- A handle is for one plugin instance in one window. It is stale when the folder
  leaves the workspace or the plugin loses its grant, also between two requests of
  one call.
- A relative path is at most 32,768 bytes long. It has the separator `/` on each
  system, no empty component, no `.` or `..` and no U+0000. The empty path is the
  folder itself. On Windows a component also has no `\` and no `:`, does not end with
  a dot or a space, and is not the name of a device, such as `con` or `nul.txt`.
  Anything else fails with `PLEAT_ERR_INVALID_ARGUMENT`.
- `kind` is `"file"`, `"folder"`, `"link"` or `"other"`. `size` is 0 for all but a
  file. Entries are in byte order of their names. JSON cannot hold a name that is
  not valid UTF-8: such names are in no answer, and `skipped` is how many the folder
  has. `after` is a name, and the answer begins after it in this order, also when no
  entry has that name any more. `more` says that there are others. One answer has at
  most 4,096 entries and fits one message.
- **Links.** Pleat opens the folder once, when the user opens it, and each component
  of a path from there without following a link. So a request never leaves the
  folder, also when something is replaced meanwhile. A path with a link in it fails
  with `PLEAT_ERR_DENIED`. A junction or another reparse point of Windows that
  points elsewhere is a link. The folder itself can be a link that the user chose.
- `offset` and `length` are 0 or more. `file_read` gives at most the bytes that exist
  and that fit one message, and none for a `length` of 0 or at or after the end. Only
  a regular file can be read: a pipe or a device fails with
  `PLEAT_ERR_INVALID_ARGUMENT`, without waiting for it.
- What does not exist fails with `PLEAT_ERR_NOT_FOUND`, and what the system refuses
  with `PLEAT_ERR_DENIED`. `error_get` has the reason of the system.
- A file on disk can differ from its open document. A plugin that wants the text of
  the active document asks for it with `text_read`.
- **Cancellation.** While a job runs, the user can stop it without the plugin: the
  title of its panel then has the button "Stop", which `Escape` in the panel also
  runs. It cancels the running and the queued jobs of the plugin (11.7). Pleat checks
  the cancellation before each request, between the entries of a folder and after
  each 64 KiB of a file, and the plugin polls `is_cancelled` at least once for each
  64 KiB that it works on.
  - A job of a WASM plugin that has not ended after 250 ms loses its instance, as
    after a trap, but no failure is counted. The next call gets a new instance, so
    calls into one instance never overlap (8.7).
  - A native plugin cannot be interrupted. Its next call waits for the job, and the
    panel says so.
  - No program can end a read that hangs in the system, as on a network drive. Its
    thread ends with it, and no other request follows. At most 2 such threads exist in
    the process. While there are 2, `folder_read`, `file_read` and `document_open` fail
    with `PLEAT_ERR_INTERNAL`, so they take no thread of the pool for other work.

`workspace.write`, `fs.read` and `fs.write` stay without a request.

## 3. Opening a document

| Kind | Value | Input | Result | Capability | Effects |
| --- | --- | --- | --- | --- | --- |
| `document_open` | 0x020E | `{"root": <handle>, "path": <relative path>, "line": <integer>, "column": <integer>, "length": <integer>}` | `{}` | `workspace.read` | Shows the file after the commit |
| `document_select` | 0x020F | `{"document": <handle>, "revision": <integer>, "start": <integer>, "end": <integer>}` | `{}` | `document.read` | Selects the range after the commit |

- Only a call that the user started can do this: `command` and `action` (section
  4). Another invocation, and a `service` that such a call asks for something, fails
  with `PLEAT_ERR_DENIED`, so no plugin takes the keyboard away by itself. One
  transaction can have one of the two requests, once; another one fails with
  `PLEAT_ERR_INVALID_ARGUMENT`.
- `document_open` shows the tab of the file or opens one, in the window of the call,
  as when the user chooses the file. The keyboard goes to the text. Pleat opens the
  file as `file_read` does, before the commit, and the document gets its text from
  that opened file. So nothing that takes the place of the file meanwhile is read. If
  the folder has left the workspace, nothing opens.
- `line` counts from 1, and 0 leaves the caret where it is. `column` counts bytes
  in the line from 0, and `length` is the length of the selection in bytes. Pleat
  lowers each to what exists and to a character boundary, because the text may
  have changed. If `line` is 0, the two others are 0 too.
- If the text cannot be shown, the user sees the reason. The plugin does not.
- `document_select` is for the document of the call, whose handle the call got.
  `start <= end`, both within the text and on character boundaries, or it fails with
  `PLEAT_ERR_INVALID_ARGUMENT`. `revision` is the one that the call sees, or it fails
  with `PLEAT_ERR_STALE_REVISION`. The conditions 3 and 4 of 8.8 hold for that
  document as for one that a staged tree names: if the user changed it meanwhile, the
  transaction fails.

## 4. Buttons and an input line

Two new node kinds of a render tree (7.8), for panels alone. In a surface and in the
view of a renderer they fail with `PLEAT_ERR_INVALID_ARGUMENT`.

| Kind | Value | `value` | `text` | Children |
| --- | --- | --- | --- | --- |
| Button | 9 | Action number, from 1 | empty | Any but a button or an input line, at least one |
| Input line | 10 | Action number, from 1 | The text that it starts with, without a line break | None |

- An action number is 1 to 65,535 and unique in its tree. A tree has at most 16
  input lines. No button or input line stands in a button, at any depth.
- **Into a panel and out of it.** The command of the user that opens a panel (`F4`,
  the palette or its shortcut) gives it the keyboard, on its first button or input
  line. If the panel is open without the keyboard, the same command gives it the
  keyboard, and if it has it, closes the panel. `Escape` gives the keyboard back to
  the text, after a running job has stopped; the panel stays open. A plugin cannot
  do any of this.
- `Down` and `Up`, or `Tab` and `Shift+Tab`, go to the next and the previous button
  or input line of the panel, and stop at the last and the first one. `Enter` and a
  click run a button. The focused one has the outline of DESIGN.md, and it stays in
  view.
- After a new tree, a panel that has the keyboard keeps it on the control of the same
  kind with the same action number. Without one, the keyboard is on the panel itself,
  where typing does nothing, and the next arrow key goes to a control. A new tree
  never moves the keyboard into a panel.
- The text of an input line belongs to the user. It is one line of at most 4,096
  bytes, and the input of an `action` with all texts of the panel fits one message of
  the plugin: typing and pasting take no more than that, and the line shows it. A new
  tree whose texts, with the ones that the user keeps, would not fit fails with
  `PLEAT_ERR_LIMIT_EXCEEDED`. The room is counted with the longest numbers and
  handles that the input can have. A new tree with the same input line keeps it, unless the
  node has another `text` than in the tree before: then it has that one. An input
  line that a tree does not have is forgotten.
- Input methods, selection and clipboard work in it as in the palette.
- Pleat draws the title of a panel, and it always names the plugin.

A new invocation tells the plugin:

| Kind | Value | Input | Output | Fuel (WASM) | Cancelled when |
| --- | --- | --- | --- | --- | --- |
| `action` | 9 | JSON | Empty | Interactive | The plugin or the host shuts down |

```json
{"surface": "0000000300000001", "action": 7, "kind": "press",
 "texts": {"1": "needle"}, "document": "0000000100000002", "revision": 7}
```

- `kind` is `"press"` for a button, and `"submit"` for `Enter` in an input line.
  There is none for each typed character in 0.3.
- `texts` has the text of each input line of the surface. Each key is its action
  number in decimal digits without a leading zero.
- `document` and `revision` are the active document of the window and its revision, as
  for a `command` (7.9), or null and 0 if there is none. So `document_select` works
  for it. A plugin that shows results of a document compares both: the user may have
  gone to another one or changed the text since.
- An action belongs to the tree that was shown when the user did it. If that tree,
  the surface or the window is gone before the call begins, it is dropped.
- The call can do what a `command` can. Its answer is normally a
  `surface_update`.
- A new trigger is not needed: the plugin made the tree, so it runs.

`register` of a `panel` gets the optional key `side`: `"left"` or `"right"`, which
is the default, and the optional key `shortcut`, as for a command: it runs the
command that opens the panel. A panel on the left stands below the document list.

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
- An image has no place in a paragraph. A plugin ends the paragraph before it and
  begins another one after it, so an image in a line of Markdown is a block.
- Outside a paragraph, each text node is a block of its own, as before.

## 6. Highlighting a long text in steps

What a line looks like can depend on a comment or a string that opened anywhere
before it, and one call has too little fuel to read a long text up to there. So a
highlighter can leave marks in the text and go on from them. Pleat keeps the marks,
because it knows each edit, and the plugin keeps nothing between two calls.

| Kind | Value | Input | Result | Capability | Effects |
| --- | --- | --- | --- | --- | --- |
| `highlight_resume` | 0x0210 | `{}` | `{"offset": <integer>, "state": <string or null>}` | `document.read` | None |
| `highlight_keep` | 0x0211 | `{"marks": [{"offset": <integer>, "seen": <integer>, "state": <string>}, ...], "again": <boolean>}` | `{}` | `document.read` | Stages the marks |

- Both work only in a `highlight` invocation with one request, not with a batch, and
  fail elsewhere with `PLEAT_ERR_UNSUPPORTED`. Pleat sends one request in each.
  A second `highlight_keep` in one invocation fails with `PLEAT_ERR_INVALID_ARGUMENT`.
- A mark says: the highlighter can go on at `offset` with `state`, a text of its own
  of at most 256 bytes, as if it had read everything before. Offsets count bytes from
  the beginning of the document. `offset` is not after the end of the text and is on a
  character boundary, and `offset <= seen`.
- `offset` and `state` depend on nothing but the first `seen` bytes of the text. That
  counts everything the highlighter looked at, also what the mark that it began from
  depends on. If it looked for more text and found the end, `seen` is greater than the
  length of the text.
- An edit drops each mark whose `seen` lies after the first byte that changed. Undo,
  redo and a change of several places count from their first place. A text that Pleat
  reads anew from its file, another language, another highlighter and plugins that
  start anew, as after an update, begin without marks. An answer for an older revision
  leaves none.
- `highlight_resume` gives the last mark at or before the `start` of the request that
  Pleat still has. Without one it gives offset 0 and the state null, so a highlighter
  can always begin there.
- One request has at most 1,024 marks, and their offsets rise strictly. A wrong value
  fails with `PLEAT_ERR_INVALID_ARGUMENT`, and too many or a longer state with
  `PLEAT_ERR_LIMIT_EXCEEDED`. Pleat may drop marks that lie close together.
- `again` says that the highlighter did not get as far as the part. Then its answer has
  no spans, and one of its marks lies after the offset that `highlight_resume` gives
  and not after `start`, or the answer is not valid (`PLEAT_ERR_INVALID_ARGUMENT`), as
  after another error. Pleat keeps the old colors and asks again for what is visible
  then. It keeps the last mark of the answer that is not after `start` at least until
  that question is answered, unless an edit drops it. So each question about the same
  part begins further on, and the last one reaches it.
- An answer that was cancelled or failed leaves no marks.

Pleat asks for at most 64 KiB of text at once, and for no more bytes than the message
of the plugin has room for spans: `(message limit - 40) / 24`. A longer part comes in
several requests. The place between two of them is on a character boundary, but it can
be anywhere in a line, a word or a string. The colors of a character must not depend on
how the text was cut (11.3).

## 7. Changes of rules in v1.md

- Validation (3.4): step 9 allows the bits of `flags` that this document gives a node
  kind. The `flags` of the header stay 0. Pleat checks the API version of a plugin
  before it runs any of its code (section 2), so no record of a plugin for 0.2 is read
  by these rules, and the ABI version stays 1. `pleat_abi.h` gets the new constants.
- File types (11.3): two plugins that give one file the same language are no
  conflict, so there is no diagnostic. `markdown` and `syntax-highlight` both know
  Markdown files, and each works without the other.
- Transactions (8.8): `storage_set`, `document_open` and `document_select` are
  staged, and a nested step that fails takes its own with it.
- Limits (6): 1,024 marks in one `highlight_keep`, each with a state of 256 bytes;
  private storage 900,000 bytes; 4,096 entries in one `folder_read`; 16
  input lines in one tree; 4,096 bytes in one input line.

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
  button at some depth, one with an unknown flag, and the JSON of each request. The
  first is refused by the rules of 0.2.
- The conformance plugins in Rust and C11 use each request and node in WASM and in
  native form (AC-012, AC-016), and the fixture of AC-014 tries each one without
  its grant.
- The fuzz targets of render trees and of JSON input get the new forms.
- Highlighting: random texts with random edits, undo, redo and changes of several
  places. After each one, the colors that come from the kept marks are those of a
  highlighter that reads the text from its beginning. Also a comment that opens far
  before the part, a highlighter that asks to go on without a new mark, and a part that
  begins in the middle of a word.
- Storage: two windows that fill it together, a value exactly at the limit, a failed
  service call, a link and a broken file in its place.
- Input: a tree that puts an input line where a button had the keyboard, an action
  whose tree is gone, and a text that is too long.
- Cancellation within 250 ms while a folder is listed, a file is read and the plugin
  computes.
- Paths: `..`, absolute paths, a drive, a link, a junction, a folder that is
  replaced by a link while it is read and before `document_open` reads it, a device
  name of Windows, a pipe and a name that is not UTF-8.
