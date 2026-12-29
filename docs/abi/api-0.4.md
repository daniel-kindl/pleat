# Plugin API 0.4 (proposal)

Status: proposal of 2026-12-29. The owner decided on that day that the view of a long
document shows all of it, and that the plugin API grows for it (plan 13f, AC-035).
Each part moves into [v1.md](v1.md) with its code, as the parts of
[0.3](api-0.3.md) did.

Every addition is a new invocation kind or a new key. No layout, magic number or function
table changes, so the ABI version stays 1. A plugin runs only with its own minor version
while the API is `0.x` (R-020), so each plugin needs `"api": "0.4"` and a new build. No
Pleat is released, so that is only the bundled plugins, the samples, the templates and
the test plugins.

## The problem

A renderer gives one tree for the whole document. One tree holds 64 KiB of text, so the
view of a longer document ends there. And each edit draws the whole tree again, which
AC-035 forbids for a document of 100,000 lines.

Pleat cannot cut the document itself: where a block of Markdown ends depends on what
opened before it, and only the plugin knows the language. The plugin cannot keep the
cuts itself either: a call of it does not see what an edit changed, and its instance can
go away between two calls.

So the plugin finds the cuts, Pleat keeps them, and the plugin draws one part at a time.

## 1. A renderer that draws parts

It says so when it registers. The other keys are those of 11.3:

```json
{"point": "renderer", "id": "example.md.view", "title": "Preview", "styles": ["text"],
 "languages": ["markdown"], "modes": ["preview", "split"], "parts": true}
```

Without `parts`, or with `false`, nothing changes for it. With `true`, Pleat asks it with
`outline` where the parts of the document are, and with `render` for the tree of one
part. Pleat shows the trees below each other without a space. `surface_update` for such a
view fails with `PLEAT_ERR_UNSUPPORTED`.

## 2. `outline`: where the parts are

| Kind | Value | Input | Output | Fuel (WASM) | Cancelled when |
| --- | --- | --- | --- | --- | --- |
| `outline` | 10 | JSON, below | JSON, below | Background | The document gets a newer revision |

```json
{"surface": "0000000300000001", "document": "0000000100000002", "revision": 7,
 "renderer": "example.md.view", "language": "markdown",
 "start": 8192, "state": null, "bytes": 1024, "lines": 16,
 "ends": [{"offset": 9120, "state": null}, {"offset": 10240, "state": null}]}
```

```json
{"parts": [{"length": 928, "seen": 930, "state": null,
            "defines": {"home": "https://example.org"}, "uses": ["home"]}]}
```

- The parts follow each other from `start` on without a gap. `state` is a text of the
  plugin of at most 256 bytes that says what goes on at the beginning of a part, such as
  an open block of code. The first part of a document begins at 0 with the state null, and
  the `state` of an answer is the one at the end of its part.
- The answer has 1 to 1,024 parts. A plugin gives as many as its fuel allows and need not
  reach the end of the document: Pleat goes on from the last one.
- `length` is at least 1 and at most 65,536, and the part ends on a character boundary.
  Only an empty document has one part of the length 0. `seen` counts from the beginning of
  the part, as `length` does, and is not less than it: the plugin looked at so many bytes.
  If it looked for more text and found the end of the document, `seen` reaches past it, as
  in 11.10. So `seen` of the last part always does.
- `bytes` and `lines` are how long a part should be at most. The plugin can make a part
  longer if it must not be cut there, but a part must fit one tree and one message.
- `ends` are where right parts begin that Pleat already has, moved with the text, with their
  states: at most 1,024, and their offsets rise. The plugin ends a part at one of them if
  that is a right place for it, also when the part could go on, and also when the part gets
  up to twice as long as it should be. Without this rule, two new bytes would move each cut
  after them. If a part ends at one of `ends` with the same state, the answer stops there:
  Pleat knows what follows.
- So where a part ends can depend on earlier edits, and what the view shows must not. If a
  cut can be seen, as one inside a long paragraph, its place depends only on the text from
  the beginning of the block on, and never on `ends`.
- What the plugin says of a part depends on nothing but `state`, `bytes`, `lines`, `ends`
  and the `seen` bytes from its beginning. It does not depend on `start`, so Pleat can move
  the part.
- `uses` are names that the part looks up, and `defines` are names that it gives a value,
  such as the target of a link. A name and a value have at most 4,096 bytes each. A
  part has at most 256 of each. The plugin writes a name in one way only, as Markdown
  compares labels without case. It can name something that nobody defines.
- A wrong value fails the call as an answer that is not valid, and the view shows the error
  as for each failed render. Pleat does not ask again until the text changes.

## 3. `render`: the tree of a part

The input is the one of 11.8 with the key `part`:

```json
{"part": {"start": 8192, "length": 928, "state": null,
          "names": {"home": "https://example.org"}}}
```

- The output is one tree for exactly this part, with the document and the revision, as in
  11.8. It shows nothing of another part.
- `names` has each name in `uses` of the part that a part of the document defines. If
  several define it, the first one in the document counts. All of them together have at
  most 262,144 bytes. Pleat leaves out what comes after that, in the order of `uses`, as
  if nobody defined it.
- The tree depends on nothing but `state`, `names` and the text of the part, and not on
  `start` or on the text after the part. What the plugin has to know of that text is in the
  state.
- Pleat asks for one part after the other in a view, so none cancels another. A new revision
  cancels the call that runs (8.6), also if its part stays right. Pleat keeps only trees
  that are complete, and uses such a tree again as long as its part and its names are right.

## 4. What Pleat does

- **An edit.** Pleat keeps the changed ranges, each by itself. A part is right as long as
  each change lies wholly before its beginning or at or after the end of what it saw. An
  insertion exactly at the beginning of a part changes this part. Pleat moves each right
  part by what was inserted and removed before it.
- **After an edit** it asks for the outline from the first wrong part on. If the answer ends
  where a right part begins, with the state that this one had, the right parts from there
  on count again, up to the next wrong one, where the same begins anew. So an edit costs
  the changed block. Only a change that opens or closes something, such as a fence, goes
  on through the document, and then in the background.
- **What it asks for.** The outline of the first visible parts, their trees, then the rest of
  the outline. Trees for the visible parts and one part above and below. For a short
  document the outline is there before the first tree, so no link changes after it shows.
- **Names.** Pleat has an index from each name to the parts that define it and use it. If the
  value that counts changes, only the shown parts that use the name are drawn again. The
  old tree stays until the new one is there.
- **Heights.** Pleat measures a part when it lays it out, and until then takes the mean
  height of a byte of the measured parts. What the user looks at does not move when a
  part above it gets its height.
- **What it keeps.** At most 64 trees and 16 MB of them, those near the viewport. At most
  1,000,000 parts and 64 MB for them with their states and names; an entry counts at least
  64 bytes, also an empty one. If a document needs more, the view says after the last part
  that the document goes on. With parts of 1 KiB, that is hundreds of megabytes of text.
- Fuel, handles, revisions and a failed call are as in 11.8. A new instance, renderer or
  language begins without parts. A change between `preview` and `split`, or of the width,
  keeps the parts and the trees, and lays them out again.

## 5. The Markdown plugin

`outline` scans the lines, which costs a few units for each byte. The parser runs only for
the part that is drawn.

- **A place where everything is closed:** a line after an empty one that begins in column 0
  with neither a space nor a tab, that is no item of a list and no line of a quote, and
  that lies in no fenced block and no raw HTML that ends only with its own mark (kinds 1
  to 5 of CommonMark). What stands in a list has an indent of at least two columns, so no
  block goes on there. The state is null.
- **Inside a long block,** the state says what goes on: a fenced block with its fence and
  indent, raw HTML with its kind, a list between two of its own items with its mark and the
  next number, a table between two rows with its columns, and a quote with the state of what
  is in it. Such a cut cannot be seen, so it can lie at one of `ends`. Pleat's tables have
  columns of equal width, so the rows of two parts stand below each other.
- **A paragraph, and an item of a list, stay whole up to 4,096 bytes,** also if the part gets
  longer than it should be. A longer one is cut after each 4,096 bytes from its beginning,
  at the last line break or space before that, or else at a character. That is a limit that
  can be seen: the next piece begins on a new line, and marks such as `**` that the cut
  separates show as they are written. An edit in such a paragraph draws it from there to
  its end. In a very narrow view, one such piece can have more lines than the viewport.
- `defines` are the definitions of links and `uses` is each text in brackets that can be a
  label, written as CommonMark compares labels.
- The tree of a part has a limit of its own: if addresses make it too large for a message,
  it shows the beginning and says that the part goes on.

## 6. How it is proved

- **The same as the whole.** For each example of the CommonMark suite, for joined random
  examples and for documents of long lists, tables, quotes and blocks of code, the trees of
  the parts, joined where a block goes on, are the tree of the whole text. The cuts are
  random ones too, given as `ends`. Paragraphs and items over 4,096 bytes are left out by a
  rule in the test, not by hand. For them, and for all others, the view after an edit is the
  one that a fresh outline gives.
- **After an edit.** After each of 2,000 random edits, undos and changes of several places,
  the parts of the document, drawn, give the tree of the whole new text. An edit of two
  bytes in a document of equal short paragraphs asks for the parts around it alone.
- **AC-035.** An edit of one line in 100,000 lines asks for the outline of the changed block
  and the trees of the changed and the newly visible parts. At each place of that document,
  at most three viewports of lines are laid out, counted as drawn lines after wrapping, in
  the preview and in a split view of half the width.
- Golden payloads and each wrong answer, in C and Rust, WASM and native. A plugin that
  answers with one byte for each part, or with the most names, stays in the limits of what
  Pleat keeps.
- As smoke cases on X11, Wayland and Windows: the end of a document of 100,000 lines is
  shown, a reference in the first part finds its definition in the last one, and an edit
  shows up in the split view without a jump.

## What was not chosen

- **One tree without a limit.** It would take memory and time with the length of the
  document, and each edit would draw all of it.
- **Pleat asks for a range of lines, as for colors.** A plugin cannot know what a line in
  the middle is without the text before it, and a tree has no lines.
- **The plugin tells which part of its tree changed.** The plugin would need the edit and
  its last tree. It loses both with its instance.
- **One call that gives the cut and the tree.** The first draft had it. Two answers for one
  part could then differ, and each cut would cost a parse.
