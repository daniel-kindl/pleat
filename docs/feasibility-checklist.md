# Feasibility checklist (R-048)

The full manual functional checklist of the feasibility gate (spec R-048,
AC-048; plan, increments 4b, 4c and 5). A person runs it by hand with real
input devices. The automated smoke suite covers part of the same ground in CI;
it does not replace this checklist.

Status: written ahead of increment 4b. Steps name only what the spec fixes,
plus the prototype details that increments 4b and 4c filled in: the key
bindings, the bidi caret model, the dialog commands and, for item 10, the
plugin command. No run is recorded yet.

## Prototype keys

The prototype has no menu; every command is a key binding, the same on Linux
and Windows:

| Keys | Command |
| --- | --- |
| Left, Right | Move one grapheme in logical order |
| Shift+Left, Shift+Right | Extend the selection one grapheme |
| Home, End | Move to the start or the end of the line |
| Shift+Home, Shift+End | Extend the selection to the start or the end of the line |
| Ctrl+Left, Ctrl+Right | Move to the start of the previous word or the end of the next one |
| Ctrl+Shift+Left, Ctrl+Shift+Right | Extend the selection by a word |
| Up, Down | Move one line, keeping the column in grapheme clusters |
| Shift+Up, Shift+Down | Extend the selection by a line |
| Page Up, Page Down | Move by the rows the view shows |
| Shift+Page Up, Shift+Page Down | Extend the selection by a page |
| Ctrl+A | Select all |
| Backspace, Delete | Delete the selection, or else one grapheme |
| Enter | Insert a line break (LF) |
| Ctrl+Z; Ctrl+Shift+Z or Ctrl+Y | Undo; redo |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste |
| Ctrl+O | Open a file through the platform's open dialog |
| Ctrl+S | Save; without a file name, as Ctrl+Shift+S |
| Ctrl+Shift+S | Save as, through the platform's save dialog |
| F5 | Run the sample plugin on the selection (item 10) |
| F6 | Reopen the file with the next encoding (UTF-8, UTF-16LE, UTF-16BE, Windows-1252, Shift_JIS, GB18030, EUC-KR); refused with unsaved edits |
| F7, Shift+F7 | After two failed starts, when Pleat offers safe mode: keep plugins off, or turn them on |
| F8 | After a save the file's encoding cannot represent: save there as UTF-8 without a BOM. Does nothing once another message replaced the offer |
| Esc | Dismiss the offer in the status line |
| F9 | Recover the edits a crashed session left, offered in the status line at launch; refused with unsaved edits |
| Shift+F9 | Discard the offered edits for good |
| Alt+R | Reload a file that changed on disk; with edits, a second Alt+R discards them |
| Alt+O | Save over a file that changed on disk |
| Alt+C | Show the file as it is on disk, read-only, in another window |
| Ctrl+W | Close the window |

With `files.autosave = true` in `pleat.toml`, the text is also saved 30 s after
the last edit. The checklist runs without it.

Increment 7c added the word, line and page keys; the checklist items predate
them and do not use them.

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
- Windows: the session is unlocked, the display stays on and, on the notebook,
  the lid is open for the whole run. With the lid closed Windows is in Modern
  Standby and presents almost nothing. Record the session, display and lid
  state in the run notes (plan, Risks).
- Linux: a real Wayland session on the GPU, not Xvfb or headless Weston.

## Items

Each item has required results and observations.

- Required: what the spec fixes (R-008, R-048). The item passes only when
  every required result holds. Record FAIL with what was seen. A required step
  that cannot be performed is a FAIL, not a skip.
- Observe: behavior the spec leaves open. Record what was seen. An
  observation is never a FAIL; it informs later shell work.

### 1. Window

Steps:
1. Start the prototype with `ascii.txt` as its command-line argument.
2. Move the window, minimize it, restore it, maximize it and restore it again.
3. Switch to another application and back.

Required:
- A window opens and shows the file's text.
- After each window operation and after refocus, the window shows the text
  intact and accepts input.

Observe: whether input needs a click first, the decorations and title, any
blank or stale frame during the operations.

### 2. Text rendering

Steps:
1. Open `unicode.txt`.
2. Look at each line. Record the display scaling; if the display offers a
   second scaling, repeat there.

Required:
- No line shows missing-glyph boxes (tofu) for the Latin, Arabic, Hebrew or
  combining-mark text.
- The accent of line 1 is drawn on the `e`.
- Arabic letters are joined in their contextual forms.
- Lines do not overlap.

Observe: the fallback fonts used; whether the emoji of line 2 shows as one
glyph or as separate glyphs (Unicode permits either, UTS #51); sharpness at
each scaling.

### 3. Real OS keyboard input

Uses a physical keyboard, not injected events. Navigation and selection keys:
see Prototype keys.

Steps:
1. Open a fresh `ascii.txt`. Type `The quick brown fox` at the end of the
   line.
2. Move the caret by character and by line end, and select with the selection
   keys.
3. Delete with Backspace and Delete, including a selection.
4. Open `unicode.txt`. On line 1, move the caret from the start one step at a
   time to the end of the line, then press Backspace once after the accented
   `e`, then undo. Do the same on line 2 with the emoji.
5. Type a character that needs a dead key or AltGr on the tester's layout,
   such as `é` or `@`. Record the layout.
6. Hold a letter key, then release it.

Required:
- In step 1, each typed character appears at the caret once, in order.
- Backspace and Delete remove the selection, or else one grapheme.
- On lines 1 and 2, one caret step crosses the whole cluster (`e` with its
  accent, the whole emoji sequence), and one Backspace after it leaves only
  `x` on the line.

Observe: dead-key and AltGr results, key repeat, any visible delay.

### 4. Japanese IME, commit and cancel

Linux: Fcitx 5 with Mozc, or IBus with Mozc; Windows: Microsoft IME
(Japanese). Record which.

Steps:
1. In a fresh `ascii.txt`, turn the IME on at the end of the line and type
   `nihongo`.
2. Convert with Space and commit with Enter.
3. Type `kanji`, convert, then cancel with Escape until the composition is
   gone.
4. Type `a`, press an arrow key, then commit or cancel.

Required:
- Commit inserts the converted text, such as `日本語`, once at the caret; the
  buffer holds the committed text and no romaji or preedit residue.
- Cancel leaves the buffer as it was before step 3.
- Step 4 ends with the buffer holding either the committed text or nothing
  from the composition: no duplicate text and no composition that cannot be
  ended.

Observe: whether the preedit shows inline at the caret, where the candidate
window appears, and what the arrow key does (the IME may move within the
composition).

### 5. Bidi layout and caret

The spec requires visual order with logical-order storage and correct caret
movement (R-008, AC-008). It fixes neither whether arrow keys move logically
or visually nor the caret's side at a direction boundary, where one logical
offset has two visual positions. Increment 4b records its model here: for
each of lines 3 to 5, the visual caret position for each logical offset,
including the boundary affinity, and the key behavior.

Model (increment 4b, `crates/pleat/src/caret.rs`):

- Keys move logically: Right goes to the next logical offset, one grapheme
  further, whichever way the text runs on screen; Left goes back. Shift
  selects the logical range between the anchor and the caret.
- The caret at an offset is drawn at the leading edge of the grapheme that
  starts there: its left edge in left-to-right text, its right edge in
  right-to-left text. At the end of the line it is drawn at the trailing edge
  of the last grapheme. So at a direction boundary the caret stands beside
  the text that typing will extend.
- A line's paragraph direction comes from its first strong character (Unicode
  Bidirectional Algorithm P2 and P3). A right-to-left paragraph is aligned to
  the right edge of the view.
- A click puts the caret at the offset whose caret position is closest.

Visual positions, from left to right on screen, with `|` for the caret:

- Line 3, `abc مرحبا def`: on screen `abc ابحرم def`. Offsets 0 to 3: before
  `a`, `b`, `c` and the space. Offset 4 (before `م`): at the right end of
  the Arabic word. Offsets 6, 8, 10, 12: one letter further left each, the
  last one between `ا` and `ب`. Offset 14 (the space after the word): at the
  right end of the Arabic word again, the same place as offset 4. Offsets
  15 to 17: before `d`, `e`, `f`; 18: after `f`. No offset draws the caret
  between the first space and `ا`.
- Line 4, `abc שלום def`: the same with the Hebrew word: offsets 4 (before
  `ש`) and 12 (the space after the word) both at the right end of the word,
  6, 8, 10 one letter further left each.
- Line 5, `مرحبا abc`: on screen `abc ابحرم`, ending at the right edge of the
  view. Offset 0: the right end of the line. 2, 4, 6, 8: one letter further
  left each. 10 (the space): between the space and `ا`. 11 (before `a`): the
  left end of the line. 12, 13: before `b` and `c`. 14 (the end): after `c`.

Steps, on lines 3 to 5 of `unicode.txt`:
1. Look at the line layout.
2. Move the caret through each line, one keypress at a time, from the start to
   the end, then back.
3. Click inside the RTL word and at its edges.
4. Lines 3 and 4: put the caret at the logical offset after `abc ` (the
   boundary before the RTL word), type `X`, save, then undo. Line 5: put the
   caret at the logical offset before `abc`, type `X`, save, then undo. On
   each line, put the caret between the second and third letter of the RTL
   word, type `X`, save, then undo.
5. Select across the boundary with the selection keys.

Required:
- Lines 3 and 4 show the RTL word with its letters right to left between the
  Latin words; line 5 is an RTL paragraph that starts at the right, with `abc`
  reading left to right.
- Steps 2 and 3 match the model recorded by 4b, and every logical offset of
  the line can be reached.
- After each insertion in step 4, the saved line holds `X` at the logical
  offset of the caret (compare the saved bytes before the undo); the display then shows the
  line in the visual order of the Unicode Bidirectional Algorithm, in which
  `X` can stand away from where the caret was drawn. Undo restores the line.
- The selection covers exactly the selected logical range; it can show as
  two visual pieces.

### 6. Clipboard

Copy, cut and paste: Ctrl+C, Ctrl+X, Ctrl+V.

Steps:
1. Open a fresh `ascii.txt`, select `hello` and copy it. Paste it into
   another application, such as a terminal or an editor of the OS.
2. Copy line 3 of `unicode.txt` from another application and paste it into
   the prototype. Repeat with line 2 (the emoji).
3. Cut a selection and paste it at another place.

Required:
- The other application receives exactly `hello`.
- The prototype inserts the pasted text exactly, with no added or lost line
  ending (compare the saved bytes).
- Cut removes the selection and the paste inserts it once.

### 7. Resize

Steps:
1. Open the 10,000-line fixture `target/fixtures/fixtures-v1-10k-lines.txt`,
   scroll to the middle and select part of one line.
2. Drag the window edge and corner slowly and fast, larger and smaller,
   down to the smallest size the window allows.
3. Maximize and restore.

Required:
- After each resize the view redraws the text at its normal size.
- The caret and the selection stay on the same text.
- The prototype does not hang or crash, including at the smallest size.

Observe: stretched, black or stale frames during the drag; whether the view
keeps the caret visible.

### 8. Native file dialog

Open: Ctrl+O. Save as: Ctrl+Shift+S.

Steps:
1. Open `ascii.txt` through the open dialog.
2. Edit it and save it through the save-as dialog under a new name in the
   scratch directory.
3. Open the dialog again and cancel it.

Required:
- The dialog is the platform's own, not one drawn by the prototype. Record
  which (on Linux, for example, the desktop portal's file chooser).
- The chosen file opens; the new file holds the edited text and `ascii.txt`
  is unchanged.
- Cancel changes nothing in the buffer and the prototype accepts input again.

### 9. Clean shutdown

Steps:
1. Start the prototype from a terminal with a saved file and close it with
   the window's close button.
2. Start it again and close it with the platform's close shortcut (Alt+F4 on
   Windows, the compositor's close action on Linux).
3. Start it again, make an unsaved edit and close it.

Required:
- After steps 1 and 2 the process exits with status 0 and no process of it
  remains (check with Task Manager or `ps`).
- The terminal shows no panic or crash output.

Observe: the time to exit; what step 3 does (prompt, discard or keep). The
prototype does not have to prompt; shell behavior is later work. The write
audit is not part of this checklist; it belongs to AC-001 (increment 15).

### 10. Sample plugin

The sample plugin (`crates/pleat-plugins/samples/uppercase.wat`) turns the
ASCII letters `a`–`z` of its input into `A`–`Z` and keeps every other byte.
F5 runs it on the selection. The prototype loads it from `uppercase.wasm` in
the folder of its own binary, on the first F5. Compile it there with
`cargo run -p pleat-plugins --example sample-wasm -- target/release/uppercase.wasm`.
Pleat runs it only when `PLEAT_PLUGIN_DIGEST` holds the file's SHA-256 in
hexadecimal, which `sha256sum` prints, and the plugin works only with
`PLEAT_PLUGIN_GRANTS=document.read,document.edit,commands.register`. The smoke suite covers the same sample
as a native library (plan increment 9d).
Run on Bazzite in 4c, and everywhere in increment 5.

Steps:
1. In a fresh `ascii.txt`, type `abc`, select it, and press F5.
2. Undo.
3. Press End, so nothing is selected (undo restores the selection), and press
   F5.
4. Open `unicode.txt`, click on line 3 (`abc مرحبا def`), press Home, then
   Shift+End, and press F5.
5. Move `uppercase.wasm` away, restart the prototype, select text and press
   F5. Put it back.

Required:
- Step 1 turns the selection into `ABC`; undo restores `abc`.
- Step 3 leaves the text and the caret as they are; the status line says
  `Select text to run the plugin`.
- Step 4 gives `ABC مرحبا DEF`: the Arabic word is unchanged and still drawn
  right to left.
- Step 5 leaves the text as it is; the status line names the missing file.
- No step crashes, hangs or leaves a partial edit.

## Run record

One row for each run. An item without a recorded run stays open; it is
never a PASS.

| Date | Installation and OS build | Prototype commit | Tester | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| | | | | | | | | | | | | | | |

## Agent pre-runs

An agent pre-run drives the checklist with OS-injected input: a uinput
keyboard and pointer on Linux, `SendInput` on Windows. It is not a run of this checklist, which needs
a person with real input devices (item 3). It finds defects before the
owner's run and fills no cell of the run record.

| Date | Installation | Prototype commit | Result |
| --- | --- | --- | --- |
| 2026-12-20 | Bazzite 45.20261207, KDE Plasma Wayland, DP-1 1920x1080 at 144 Hz, scale 1, US layout | 2c5c97e | Items 1–3 and 5–10 met their required results with injected input. Item 4 not performed: no input method runs in the session and Mozc is not installed |
| 2026-12-20/21 (around midnight) | The owner's notebook: Windows 11 Pro 26300, AMD Radeon Graphics (driver 31.0.12016.9), 1920x1080 at 60 Hz, scale 150 %, US layout, AC power | 9086fa0 | Items 1–3 and 5–10 met their required results with injected input. Item 4 not performed: no Japanese IME is installed |
| 2026-12-21 | Bazzite 45, KDE Plasma 6.8.4 Wayland, IBus 1.5.35 with Anthy (ibus-anthy 1.5.18, already installed), US layout | 9c28259 | Item 4 met its required results with injected input; KWrite as a control gave the same results |

Findings of the Bazzite pre-run:

- **Emoji:** line 2 of `unicode.txt` shows no glyph for `👩‍💻`, only an
  empty gap; the caret still crosses it in one step. The installed emoji font
  is Noto Color Emoji in COLRv1 format. Item 2 does not require the emoji,
  but the editor shows nothing for it.
- **Clipboard:** copy out of pleat works on the desktop Wayland session:
  Ctrl+C with injected input put exactly `hello` on the clipboard, read back
  with `wl-paste`. Paste from another application also matched byte for
  byte, the emoji included.
- **Window size:** the window can be made 1 pixel wide (1x29 with the title
  bar); it does not crash there.
- **Unsaved edit:** closing with an unsaved edit discards it without a
  prompt.
- **Dialog:** Ctrl+O and Ctrl+Shift+S open the KDE portal file chooser
  (`xdg-desktop-portal-kde`).
- Not performed: item 2 at a second scaling (the session uses scale 1 only),
  item 3 step 5 (the US layout has no dead key or AltGr character).

Findings of the notebook pre-run:

- **Emoji:** line 2 shows `👩‍💻` as one color glyph, unlike Bazzite.
- **Clipboard:** copy out gave exactly `hello`; pastes matched byte for
  byte. A copy of several lines puts CRLF on the clipboard, and a paste of
  CRLF text inserts LF.
- **Dialog:** Ctrl+O and Ctrl+Shift+S open the Windows common file dialog.
- **Window size:** the smallest window is 198x56, the title bar only. It does
  not crash there.
- **Unsaved edit:** closing with an unsaved edit discards it without a
  prompt, as on Bazzite.
- **Scrolling:** one large wheel delta scrolls until the last line is at the
  top of the view. In the fixture that line is empty (after the final LF), so
  the view shows no text. The scroll limit allows this by design
  (`scroll_to` in `crates/pleat/src/editor.rs`).
- **Status line:** the missing-plugin message wraps to two lines and makes the
  status bar taller.
- Not performed: item 2 at a second scaling (display settings stay as they
  are), item 3 step 5 (the US layout has no dead key or AltGr character).

Findings of the Bazzite item 4 run (2026-12-21):

- **Setup:** IBus with the Anthy engine, which the checklist does not name
  (it names Mozc). For the run, KWin's input method was set to IBus and then
  restored.
- **Commit:** `nihongo`, Space, Enter inserted `日本語` once at the caret; the
  saved line held no romaji or preedit.
- **Cancel:** `kanji`, Space, then Escape three times left the buffer as it
  was.
- **Arrow during composition:** `a`, Left, Enter committed `あ` once.
- **Observed:** the preedit shows inline at the caret, underlined; the
  converted text shows inline, highlighted. The first Space converts in place
  without a candidate window.
- Not performed: the Microsoft IME on Windows (no Japanese IME on the
  notebook).
