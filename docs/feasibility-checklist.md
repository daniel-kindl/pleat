# Feasibility checklist (R-048)

The full manual functional checklist of the feasibility gate (spec R-048,
AC-048; plan, increments 4b, 4c and 5). A person runs it by hand with real
input devices. The automated smoke suite covers part of the same ground in CI;
it does not replace this checklist.

Status: written ahead of increment 4b, before the prototype exists. Steps name
only what the spec fixes. Where a step needs a prototype gesture, such as a key
binding, a menu entry or how the plugin command is invoked, it says "(gesture:
4b)" or "(gesture: 4c)", and that increment fills it in before the first
recorded run. No run is recorded yet.

## Where it runs

Per the plan (increment 5) and spec R-048:

| Installation | Runs |
| --- | --- |
| Bazzite 45 on the reference machine (Wayland) | 4b once without item 10; 4c item 10; increment 5 complete |
| Windows on the reference machine (dual boot, build ≥ 26100) | increment 5 complete |
| The owner's Windows 11 notebook (build ≥ 26100) | increment 5 complete |

The other R-003 environments get CI smoke evidence only.

## Before each run

- Build the prototype at the commit under test with
  `cargo build --workspace --release --locked` and record the commit.
- Generate the benchmark fixtures:
  `cargo run --release --locked -p pleat-fixtures`.
- Create the checklist files in a scratch directory, not in the repository:
  - `ascii.txt`: `hello world` and a final LF.
  - `unicode.txt`, UTF-8 without BOM, one line each, LF endings:
    1. `e` followed by U+0301 COMBINING ACUTE ACCENT, then `x`
    2. `👩‍💻` (U+1F469 U+200D U+1F4BB), then `x`
    3. `abc مرحبا def` (Latin, Arabic, Latin)
    4. `abc שלום def` (Latin, Hebrew, Latin)
    5. `مرحبا abc` (an Arabic paragraph with embedded Latin)
- Record in the run table: date, installation, OS build, kernel (Linux), GPU
  and driver, compositor or session type, display mode and scaling, keyboard
  layout, IME and its version, prototype commit, tester.
- Windows: the session is unlocked, the lid is open and the display stays on
  for the whole run. With the lid closed Windows is in Modern Standby and
  presents almost nothing.
- Linux: a real Wayland session on the GPU, not Xvfb or headless Weston.

## Items

Each item passes only when every expected result holds. Record FAIL with what
was seen. A step that cannot be performed is a FAIL, not a skip.

### 1. Window

Steps:
1. Start the prototype with `ascii.txt` as its command-line argument.
2. Move the window, minimize it, restore it, maximize it and restore it again.
3. Switch to another application and back.

Expected:
- A window opens with the file's text and accepts input without a further click.
- The window has the platform's normal decorations, title and taskbar or dock
  entry, and every window operation above works.
- After restore and refocus the content is intact and redrawn, without
  artifacts or a blank frame that stays.

### 2. Text rendering

Steps:
1. Open `unicode.txt`.
2. Look at each line at 100 % scaling, and at 150 % or 200 % if the display
   offers it. Record the scaling used.

Expected:
- All glyphs are drawn: no empty boxes (tofu) for the Latin, Arabic, Hebrew,
  combining-mark and emoji text. Record the fallback font if one is used.
- The accent of line 1 sits on the `e`; the emoji of line 2 shows as one glyph.
- Arabic letters are joined in their contextual forms.
- Text is sharp at each scaling and does not overlap between lines.

### 3. Real OS keyboard input

Uses a physical keyboard, not injected events.

Steps:
1. In `ascii.txt`, type `The quick brown fox` at the end of the line.
2. Move the caret with Left, Right, Home and End, and select with Shift plus
   those keys.
3. Delete with Backspace and Delete, including a selection.
4. Type a character that needs a dead key or AltGr on the tester's layout,
   such as `é` or `@`. Record the layout.
5. Hold a letter key for two seconds.

Expected:
- Each keystroke appears at the caret once, in order, without visible delay.
- Caret and selection move and extend as the keys say; Backspace and Delete
  remove the selection or one grapheme.
- Dead-key and AltGr characters arrive as the composed character.
- Key repeat inserts at the platform's repeat rate and stops on release.

### 4. Japanese IME, commit and cancel

Linux: Fcitx 5 with Mozc, or IBus with Mozc; Windows: Microsoft IME
(Japanese). Record which.

Steps:
1. Turn the IME on and type `nihongo`.
2. Convert with Space and commit with Enter.
3. Type `kanji`, convert, then cancel with Escape until the preedit is gone.
4. Type `a`, then move the caret with an arrow key while the preedit is open.

Expected:
- While composing, the preedit shows inline at the caret, marked as
  uncommitted, and the candidate window appears next to it.
- Commit inserts the converted text, such as `日本語`, once at the caret; the
  buffer holds only the committed text.
- Cancel leaves the buffer as it was before step 3, with no stray characters.
- Step 4 either commits or cancels the preedit as the platform does; it never
  duplicates text or leaves a preedit that cannot be removed. Record which.

### 5. Bidi layout and caret

The spec requires visual order with logical-order storage and correct caret
movement (R-008, AC-008). It does not fix whether the arrow keys move
logically or visually; increment 4b records the prototype's model here before
the first run. Model: (4b).

Steps, on lines 3 to 5 of `unicode.txt`:
1. Look at the line layout.
2. Move the caret through each line, one keypress at a time, from the start to
   the end, then back.
3. Click at several points inside and at the edges of the RTL run.
4. Type `X` at the boundary between the Latin and the RTL text, and inside the
   RTL text. Undo after each.
5. Select across the boundary with Shift and the arrow keys.

Expected:
- Lines 3 and 4 show the RTL word with its letters right to left between the
  Latin words; line 5 is an RTL paragraph, starting at the right, with `abc`
  reading left to right.
- Every logical position of the line can be reached; the caret never skips a
  grapheme and never stops twice at the same logical position.
- The caret is drawn at the visual place of its logical position; at a
  direction boundary it shows on the side of the run it belongs to.
- A click puts the caret at the nearest grapheme boundary under the pointer.
- Typed text appears where the caret was drawn and is stored at the caret's
  logical position (check with a save and a byte comparison, or the test
  driver); undo restores the line.
- A selection across the boundary highlights exactly the selected logical
  range, which can show as two visual pieces.

### 6. Clipboard

Steps:
1. Select `hello` in the prototype and copy (gesture: 4b). Paste into another
   application, such as a terminal or a text editor of the OS.
2. Copy line 3 of `unicode.txt` from another application and paste it into the
   prototype.
3. Cut a selection and paste it at another place.

Expected:
- The other application receives exactly `hello`.
- The prototype inserts the pasted text exactly, including the Arabic, with no
  added or lost line ending. Repeat with line 2 (the emoji).
- Cut removes the selection and pastes it once.

### 7. Resize

Steps:
1. Open the 10,000-line fixture `target/fixtures/fixtures-v1-10k-lines.txt`
   and place the caret near the middle of the view.
2. Drag the window edge and corner slowly and fast, larger and smaller,
   down to the smallest size the window allows.
3. Maximize and restore.

Expected:
- Content redraws during and after the drag, with no frames that stay stretched
  or black, and the text does not scale.
- The caret and the selection stay on the same text; the view keeps the caret
  visible.
- The prototype does not hang or crash at the smallest size.

### 8. Native file dialog

Steps:
1. Open a file through the open dialog (gesture: 4b): choose `ascii.txt`.
2. Edit it and save through the save-as dialog under a new name in the
   scratch directory.
3. Open the dialog again and cancel it.

Expected:
- The dialog is the platform's own, not one drawn by the prototype. Record
  which (on Linux, for example, the desktop portal's file chooser).
- The chosen file opens; the saved file has the edited text and the original
  file is unchanged.
- Cancel changes nothing and returns focus to the prototype.

### 9. Clean shutdown

Steps:
1. Close the window with the window's close button.
2. Start it again, then close it with the platform shortcut (Alt+F4 on
   Windows, the compositor's close action on Linux).
3. Start it from a terminal and close it.

Expected:
- The process exits promptly with exit status 0; record the time. No process
  remains (check with Task Manager or `ps`).
- The terminal shows no panic, crash report or error output.
- Saved files are complete; nothing is written outside the scratch directory
  and the prototype's directory (spec C-010 exclusions apply).
- With unsaved edits, the prototype's behavior is recorded (prompt, discard or
  keep). The prototype does not have to prompt; shell behavior is later work.

### 10. Sample plugin

Increment 4c adds the plugin. Run on Bazzite in 4c, and everywhere in
increment 5.

Steps:
1. Type `abc`, select it, and run the sample plugin's command (gesture: 4c).
2. Undo.
3. Run the command with no selection, and on a selection with Arabic text.

Expected:
- The selection becomes `ABC`.
- Undo restores `abc`.
- No selection and non-ASCII text give the result that 4c defines, and never a
  crash, a hang or a partial edit. Expected result: (4c).

## Run record

One row for each run. A PASS needs a recorded run; until then each item
stays open.

| Date | Installation and OS build | Prototype commit | Tester | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| | | | | | | | | | | | | | | |
