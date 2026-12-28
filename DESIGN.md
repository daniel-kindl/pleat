---
colors:
  dark:
    background: "#15171a"
    surface: "#1d2024"
    selection: "#33383f"
    line: "#363b42"
    text: "#d9dce1"
    muted: "#9ba1ab"
    accent: "#e0a458"
    on-accent: "#15171a"
    warning: "#e0a458"
    syntax-type: "#8fb8de"
    syntax-string: "#a3c08a"
  light:
    background: "#ffffff"
    surface: "#f3f4f5"
    selection: "#e2e5e8"
    line: "#cfd3d8"
    text: "#1f2328"
    muted: "#59606a"
    accent: "#8a5200"
    on-accent: "#ffffff"
    warning: "#8a5200"
    syntax-type: "#1c5a91"
    syntax-string: "#3f6620"
type:
  interface: "13px/20px"
  status-line: "12px"
  text: "13px/22px"
radius:
  control: "4px"
  palette: "8px"
size:
  tab-bar: "36px"
  status-line: "28px"
  document-list: "224px"
---

# Design of Pleat

The look of the shell. The colors are the ones of the themes `pleat-dark` and `pleat-light`. All spacing is a multiple of 4 px; a hairline is 1 px.

## Shell

- **Tabs** at the top of each pane. The active one has the background of the text and an accent line at its top; in a pane without focus it has neither the line nor the text color. A dot in the accent color marks a document with unsaved edits. Tabs that do not fit go behind a button with their number.
- **Document list**: a panel on the left with all documents of the window, for a window with many. It collapses completely. Its button is the first thing of the panel, and the first thing of the first tab bar while the panel is collapsed.
- **Status line** at the bottom: the path on the left; caret, encoding, line ending and language on the right.
- **Palette**: a centered box near the top, over the text.
- **Banners** for a conflict or a failed save: between the tabs and the text of their document, with a warning line at the left edge. Nothing else moves over the text.
- **Dialogs** only where Pleat needs an answer before it goes on, such as closing a document with unsaved edits.

## Contrast

Text has at least 4.5:1 on its background, in both themes. A focused control has a 2 px outline in the accent color.

## Decision log

- 2026-12-26, approved: direction A, tabs and a status line, with its amber accent.
- 2026-12-26, approved: the document list of direction B as a collapsible panel on the left, next to the tabs of A.
- 2026-12-26, proposed: the document list is collapsed at the first start, `Ctrl+B` toggles it, and Pleat remembers its state (from plan increment 12i on). It takes the keyboard when it opens, and `Esc` gives it back to the text.
- 2026-12-26, proposed: panes are side by side with equal widths, `Ctrl+\` moves the shown tab into a new one, and `Alt+Right` and `Alt+Left` go to the next and the previous one.
- 2026-12-26, proposed: Pleat draws its dialogs itself, in the middle of the window over a dimmed one, with the safe answer selected. The offer of safe mode and a disabled plugin have a banner over all panes, because they belong to no document.
- 2026-12-26, proposed: a banner of a document stands between its tabs and its text, with an edge in the warning color, and each choice names its shortcut. "Discard and reload" asks in a dialog with Cancel selected.
- 2026-12-26, proposed: the banner of a disabled plugin has Enable and Close. Close hides it until the next start, and the plugin stays off.
- 2026-12-27, proposed: the preview of a renderer stands in the place of the text (`Ctrl+Shift+V`), the split view beside it with equal widths (`Alt+V`). Both have a line with the name of the renderer on top, as a panel has, and the size of the text. A failure is the first line in the view.
- 2026-12-27, proposed: the panels and custom surfaces of plugins stand in one column on the right, with equal heights and a line between them. `F4` hides all of them and shows them again, and the palette opens and closes each one.
- 2026-12-27, proposed: a panel of a plugin can stand on the left, below the document list, and propose a shortcut. The shortcut opens the panel with the keyboard in it, takes the keyboard there, or closes the panel that has it. The arrow keys go from button to button, `Enter` presses one, and `Esc` gives the keyboard back to the text.
- 2026-12-27, proposed: a panel can have lines that the user types in, with a border that has the accent color while the keyboard is there. The arrow keys up and down go on to the next button or line. While a plugin works for longer than 200 ms, the title of its panel ends with "Stop", which `Esc` also runs.
- 2026-12-27, proposed: the file explorer stands on the left (`Ctrl+Shift+E`). It shows folders before files, with ▸ and ▾ for a closed and an open one, and what cannot open in the muted color.
- 2026-12-27, proposed: the search stands on the left (`Ctrl+Shift+F`): the input line, three options with □ and ■, the count, the pages, and then each file in the accent color with its results.
- 2026-12-27, approved: the file of a later launch opens as a tab in the window used last.
- 2026-12-27, proposed: `Ctrl+Shift+N` opens a new window with an untitled document.
- 2026-12-27, proposed: in source code, keywords and titles have the accent color, types and keys the color of types, strings, numbers and code in Markdown the color of strings, and comments the muted color.
- 2026-12-27, proposed: a restored tab whose file is missing shows its path and why in the place of the text, in the muted color, and tries again when the user comes back to it.
- 2026-12-26, rejected: B alone, a document list without tabs, in teal.
- 2026-12-26, rejected: C, one line for each pane and no tabs, in coral.
