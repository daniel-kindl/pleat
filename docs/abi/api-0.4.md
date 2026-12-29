# Plugin API 0.4 (proposal)

Status: proposal of 2026-12-29. The owner decided on that day that the view of a long
document shows all of it, and that the plugin API grows for it (plan 13f, AC-035).
Each part moves into [v1.md](v1.md) with its code, as the parts of
[0.3](api-0.3.md) did.

Every addition is a new request kind or a new key. No layout, magic number or function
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

## 1. A view in parts

A renderer that can show a part of a document says so when it registers:

```json
{"point": "renderer", "id": "example.md.view", "languages": ["markdown"],
 "modes": ["preview", "split"], "parts": true}
```

Without `parts`, or with `false`, nothing changes for it. With `true`, Pleat never asks
for the whole document. It asks for parts that follow each other without a gap, and shows
their trees below each other. A part begins at an offset with a `state`, a text of the
plugin of at most 256 bytes that says what goes on there, such as an open block of code.
The first part begins at 0 with the state null.

The input of `render` (11.8) gets the key `part`:

```json
{"part": {"start": 8192, "state": null, "most": 4096, "shows": true,
          "facts": ["[home]: https://example.org"]}}
```

The plugin reads the text from `start` on with `text_read` and answers with a new request:

| Kind | Value | Input | Result | Capability | Effects |
| --- | --- | --- | --- | --- | --- |
| `render_cut` | 0x0212 | `{"cuts": [{"end": <integer>, "seen": <integer>, "state": <string or null>, "facts": [<string>, ...]}, ...]}` | `{}` | `document.read` | Stages the cuts |

- It works only in a `render` invocation with the key `part` and fails elsewhere with
  `PLEAT_ERR_UNSUPPORTED`. A second one in one invocation fails with
  `PLEAT_ERR_INVALID_ARGUMENT`.
- With `shows`, the answer has one tree, for the text from `start` to `end`, and one cut.
- Without `shows`, Pleat only wants to know where the parts are. The answer has no tree,
  and 1 to 1,024 cuts: each part begins where the one before it ends, with its state. A
  plugin gives as many as its fuel allows and need not reach the end of the document:
  Pleat goes on from the last one. Both answers for one `start` and `state` must cut at
  the same place.
- `end` is on a character boundary and after the beginning of its part, except in an
  empty document. `end` is the length of the text exactly for the last part.
- `most` is how long a part should be, in bytes. The plugin ends it at the last good place
  before that. If a block is longer, the part ends after the block, or inside the block
  with a state from which the next part goes on. No part is longer than 65,536 bytes.
- The tree, the cut and the facts of a part depend on nothing but `start`, `state`, `most`,
  the bytes of the text from `start` to `seen`, and for the tree also the `facts` of the
  input. `seen` is not before `end`. If the plugin looked for more text and found the end
  of the document, `seen` is greater than the length of the text, as in 11.10.
- `facts` are what other parts have to know of this one, such as the target of a link
  that a reference names. Pleat gives each call with `shows` the facts of all parts, in
  the order of the document. A fact has at most 4,096 bytes, a part at most 256 facts, and
  the document 65,536 bytes: Pleat leaves out what comes after that. The tree must be
  right without a fact that is missing, as for a reference without a target.
- A wrong value fails with `PLEAT_ERR_INVALID_ARGUMENT`, and too many or too long ones
  with `PLEAT_ERR_LIMIT_EXCEEDED`. An answer without cuts, or with a tree where none
  belongs or none where one does, is not valid, and the view shows the error as for each
  failed render.
- An answer that was cancelled or failed, or that is for an older revision, leaves nothing.

## 2. What Pleat does with the parts

- **An edit.** A part stays as it is if the edit lies wholly before its start or at or
  after its `seen`. Pleat moves the parts after the edit by the difference in length. It
  asks again from the first part that changed. As soon as an answer ends where a moved
  part begins, with the same state, all parts from there on are right again, since they
  depend on nothing before them. So an edit costs the changed block, and only a change
  that opens or closes something, such as a fence, goes on through the document.
- **What it asks for.** The cuts first, in the background, from the first unknown one on.
  Then the trees of the visible parts, and at most one viewport above and below. Trees
  far from the viewport go away and come back when they are needed.
- **Facts.** If the facts of the document change, the shown trees are drawn again. The old
  ones stay until then.
- **Heights.** Pleat measures a part when it lays it out, and until then takes the mean
  height of a byte of the measured parts. What the user looks at does not move when a
  part above it gets its height.
- **A limit of its own.** Pleat keeps at most 65,536 parts, which is 256 MB of text at
  4 KiB each, and says after the last one that the document goes on.
- Cancellation, fuel, handles and revisions are those of 11.8. A new instance, renderer or
  language begins without parts. A change between `preview` and `split`, or of the width,
  keeps the cuts and the trees, and lays them out again.

## 3. The Markdown plugin

The plugin finds the cuts with a scan of the lines, which costs a few units for each byte,
and runs its parser only on the part that it draws.

- A good place is a line after an empty one that begins with at most three spaces, is no
  item of a list and no line of a quote, and lies in no fenced block and no raw HTML that
  ends only with its own mark. Each block before it is closed there, by the rules of
  CommonMark, so the parser gives the same blocks from there on.
- A block that is longer than a part is cut at a line. The state says how it goes on: the
  fence of a block of code, or the kind and the next number of a list between two of its
  own items. Another long block, such as a paragraph of 60 KiB, a deep quote or a long
  table, is cut without that. The view can differ from the whole document there: a table
  goes on as text. The plan names this limit.
- The facts are the definitions of links. A definition counts for the whole document, and
  the first one wins.

## 4. How it is proved

- A differential test: for each example of the CommonMark suite, for joined random
  examples and for 2,000 random edits of a long document, the trees of the parts below
  each other are the tree of the whole text, wherever no block is longer than a part.
- After each random edit, the kept and moved cuts are the ones that a scan of the whole
  new text gives.
- An edit of one line in 100,000 lines asks for the changed part and the visible ones, and
  no more than three viewports of lines are laid out, at each place of the document.
- Golden payloads and each wrong answer, in C and Rust, WASM and native.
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
