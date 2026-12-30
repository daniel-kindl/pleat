# Plugin API 0.4

Status: built in plan increment 13f. The owner decided on 2026-12-29 that the view of a
long document shows all of it, and that the plugin API grows for it (AC-035). What a
plugin sees is in [v1.md](v1.md), as for [0.3](api-0.3.md).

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

In [v1.md](v1.md), sections 11.3 and 11.15.

## 2. `outline`: where the parts are

In [v1.md](v1.md), sections 8.6 and 11.15.

## 3. `render`: the tree of a part

In [v1.md](v1.md), section 11.15. The build changed these points of sections 1 to 3:

- The statuses of a wrong answer are named, as for the marks of 11.10.
- `outline` has no `reason`, so the first `render` after it says `open`.
- The 262,144 bytes of `names` count as JSON writes them, and `names` and `ends` each take
  at most half a message. Control characters are six times as long in JSON, so an input
  could otherwise be longer than a message.
- An answer that goes on after one of `ends` with the same state is refused.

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
- **What it keeps.** At most 64 trees and 16 MB of them, those near the viewport. It keeps
  more only if more are visible: the trees of up to 512 visible parts and of the two beside
  them. Past 62 visible parts, another one gets a tree only while those before it have 16 MB at
  most, so the last one and the two beside can go over that. At most
  1,000,000 parts and 64 MB for them with their states and names; an entry counts at least
  64 bytes, also an empty one. The old values of names, which stay until all parts are
  known, count too, and go first if there is no room. If a document needs more, the view says
  after the last part that the document goes on. With parts of 1 KiB, that is hundreds of megabytes of text.
- **Parts that show nothing** take no place and no tree. A frame looks at no more than 1,024
  parts. Parts that surely show nothing do not count, but one that uses a name does, as it
  can show something later. So more than 1,024 of these in a row can hide what follows. To
  look at more of them in each frame would hold up the window. In Markdown, such a part has
  only links by name that have no text, as `[][a]`; a definition uses no name.
- **What goes at once.** After a new instance, one answer can take the place of all old
  entries. Pleat looks at them once, and another thread frees them.
  That takes up to 9 ms on the reference machine with 900,000 parts, or with 190,000 that
  each define a name. Two cases take longer, once: an answer that leaves a large part of an
  index full of definitions (up to 39 ms), and an edit that deletes a text of 600,000 parts
  or more (78 ms, and 340 ms if the index is full of definitions).
  If many definitions go a second time before all parts are known, as after two new
  instances in a row, that answer takes up to 23 ms.
- Fuel, handles, revisions and a failed call are as in 11.8. A new instance, renderer or
  language begins without parts. A change between `preview` and `split`, or of the width,
  keeps the parts and the trees, and lays them out again.

## 5. The Markdown plugin

`outline` looks at the lines where they alone show the blocks, which costs a few units for
each byte. Where they do not, as in a list, a table or a long block, the parser reads the
text. One answer has the parser read about 64 KiB, so that it stays in the fuel of a call.

- **A place that the lines show:** a line after an empty one that begins in column 0 with
  neither a space nor a tab nor the mark of an item or a quote. What stands in a list has
  an indent of at least two columns, so no block goes on there. If a fence or raw HTML of
  the kinds 1 to 5 of CommonMark can be open in a way that the lines do not show, the
  parser goes on.
- **A place that the parser shows:** each line that begins a block, an item or a row of a
  table, at most eight levels deep, and a line inside a block of code or HTML. The state
  says what goes on: the quotes and items with their marks, indents and numbers, and then
  the fence, the kind of HTML, the columns of the table or the number of the next item. At
  a place between two blocks of the document itself it says only that a block is before
  it, for the space between them, so the state is not null there.
- **How a part is drawn.** The parser reads it behind some lines that open what its state
  says. These lines show nothing. So the parser reads each line of a part as in the whole
  document, and such a cut cannot be seen and can lie at one of `ends`. Pleat's tables have
  columns of equal width, so the rows of two parts stand below each other. The mark of an
  item that goes on is made of spaces that are as wide as digits and a dot, which in some
  fonts is a few pixels off.
- **A cut lies in an item only** if there is no other place in the next 4,096 bytes.
- **A paragraph stays whole up to 4,096 bytes,** also if the part gets longer than it should
  be. A longer one is cut after each 4,096 bytes from its beginning, at the last line break
  or space before that, or else at a character. That is a limit that can be seen: the next
  piece begins on a new line, and marks such as `**` that the cut separates show as they are
  written. An edit in such a paragraph draws it from there to its end. In a very narrow
  view, one such piece can have more lines than the viewport.
- **A line of code or HTML that is longer than 32 KiB is cut inside,** and so is the line
  that opens or ends a block of code. The state says so, and the next part goes on as the
  same block, so no cut can be seen. What has no such place is a limit:
  - A definition of a link, a rule, a row of a table, or the first two lines of a table
    together, of more than 32 KiB is cut as a paragraph, so its next piece shows as text.
    So is a fence with that many marks. The empty lines behind a definition count too. Of a tag alone on so long a line, the first piece
    shows as text. A heading, or a table whose first line is longer than 4,096 bytes, is cut
    as a paragraph of that length.
  - In a quote or an item, a definition has no place before it, and none after it if the
    text below it has other marks or spaces. Nor have empty lines there. If one part has
    more than about 28 KiB of these, what follows shows outside of the quote or the item. The
    same is true for a second definition of a name, anywhere, and for more than eight levels.
  - Indented code loses the spaces of a line of more than 32 KiB where it is cut, and an
    empty line if there is no other place. So does HTML that ends at an empty line.
  - If an edit makes a paragraph of more than 4,096 bytes that begins with `[` a definition,
    the old cuts can stay, and the view shows its pieces until the plugin starts again.
  - If the first 4,096 bytes of a line of a paragraph are a block of their own, as with three
    backticks that begin code inside the line, they show as that block. A long paragraph
    right below a definition that begins with a quotation mark can show as the title of it.
  - The plugin reads at most 64 KiB at once. What a longer line has after that does not
    count, so a fence with more spaces than that behind it goes on as code.
  - A carriage return without a line feed is no end of a line for the cuts, but it is one for
    the parser.
- `defines` are the definitions of links, and `uses` is each label that the parser looks
  up, both as Unicode folds their case, which is the same for two labels that the parser
  takes for one.
  A part can have at most 256 of each. More links than that stay as they are written,
  unless the part itself has the definition.
  Only an image shows its address. Pleat gets at most 4,096 bytes of one: of a longer
  address, an image whose label is in `uses` shows the beginning with an ellipsis behind it.
- The tree of a part has a limit of its own: if it is too large for the window, it shows the
  beginning and says that the part goes on.

What the build changed in sections 4 and 5:

- The kernel did not keep the changed ranges. It now keeps the last 4,096 of them for the
  view. After more, Pleat asks for all parts anew.
- There is no index from a name to the parts that use it. Pleat looks at the names of the
  visible parts when a value changed.
- After a new instance of the plugin, the old trees stay until the new ones come, as in the
  view of a whole document.
- The draft had the parser only draw. The lines alone do not say where a long list or a
  block inside of an item can be cut.
- The draft cut a long item at 4,096 bytes so that it could be seen. The state now says what
  goes on in the item, so only a long paragraph has such a cut.
- `outline` cannot say how it chose between two right places without reading on, so 11.15
  asks only that the part is right for what it has `seen`.

## 6. How it is proved

- **The same as the whole.** For each example of the CommonMark suite, for joined random
  examples and for documents of long lists, tables, quotes and blocks of code, the trees of
  the parts, joined where a block goes on, are the tree of the whole text. The cuts are
  random ones too, given as `ends`. Paragraphs and items over 4,096 bytes are left out by a
  rule in the test, not by hand. For them, and for all others, the view after an edit is the
  one that a fresh outline gives, but for the definition that an edit makes, a limit above.
- **The same with forced cuts.** The lengths of 4,096 bytes and 32 KiB are a parameter of the
  scan. With 8 to 64 bytes for them, the parts of each example, with both ends of a line, and
  of random documents of long lines show the tree of the whole. Of a paragraph that is
  longer than the limit, the pieces together have its letters, and so has a cut line of
  indented code. A cut in a shorter one is an error, and each other block has to be the same.
  The rules of the test leave out the limits above.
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
