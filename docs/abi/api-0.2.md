# Proposal: plugin API 0.2

Status: PROPOSED. Nothing here is in force until the owner approves it. Then the
slices of plan increment 11f move it into [v1.md](v1.md), each with its code.

Plugin API 0.2 adds the four extension points of R-016 that API 0.1 only
reserves: `file_type`, `renderer`, `theme` and `workspace_provider`. No record
layout, magic number or function table changes, so the ABI version stays 1. The
section numbers are those of v1.md.

## Decisions for the owner

1. **Source renderers.** R-016 names "source/preview/split renderers". Proposed:
   the source mode is always Pleat's own text view, styled by a `highlighter`,
   which API 0.1 has. A `renderer` gives the preview and split modes. A plugin
   that draws the editable text itself would be the inline rendering that R-016
   leaves for later.
2. **File-type handlers.** Proposed: a handler says which language a file has,
   by its name. The language then selects the highlighter and the renderer. It
   does not read or convert the file, because the text of the document is
   authoritative (R-033).
3. **Roots of a workspace.** Proposed: a directory that a provider names is
   shown, but gives the plugin no access to it. Otherwise a plugin with
   `workspace.read` could name `/` and read everything.

## Version (section 2)

The API version becomes 0.2. While the API is `0.x`, a plugin runs only with the
same minor version (R-020), so a plugin for 0.1 needs `"api": "0.2"` and a new
build. No Pleat is released, so this affects only the samples, the templates and
the test plugins, which change in the first slice. All four points belong to 0.2:
until its slice is merged, a point returns `PLEAT_ERR_UNSUPPORTED`.

## Limits (section 6)

| Limit | Value |
| --- | --- |
| Tokens in one theme | 1,024 |
| Extensions, and file names, in one file type | 256 each |
| Languages of one renderer | 256 |
| Workspaces in one list | 4,096 |
| Roots of one workspace | 256 |

## `register` (section 11.3)

| `point` | Capability | Further keys |
| --- | --- | --- |
| `file_type` | `document.read` | `title` (string), `language` (identifier), `extensions` (optional array of strings), `names` (optional array of strings) |
| `renderer` | `document.read` and `ui.render` | `title` (string), `languages` (array of language identifiers), `modes` (array of `"preview"` and `"split"`), `styles` (array of theme token names, at most 256) |
| `theme` | `ui.render` | `title` (string), `appearance` (`"light"` or `"dark"`), `tokens` (object of token names and colors) |
| `workspace_provider` | `workspace.read` and `workspace.write` | `title` (string) |

The result is `{}` for each. As for the other points, the identifier starts with
the plugin's own, and a second registration of it fails.

### `file_type`

```json
{"point": "file_type", "id": "example.md.file", "title": "Markdown",
 "language": "markdown", "extensions": ["md", "markdown"], "names": ["README"]}
```

- At least one extension or name is required. Each has 1 to 128 bytes and no
  `/`, `\` or U+0000. An extension has no dot at its start or end.
- A name matches the whole file name exactly. An extension matches the end of
  the file name after a dot, without regard to ASCII case. `d.ts` matches
  `a.d.ts`.
- A name wins over an extension, and a longer extension over a shorter one.

### `renderer`

```json
{"point": "renderer", "id": "example.md.view", "title": "Markdown",
 "languages": ["markdown"], "modes": ["preview", "split"], "styles": ["text"]}
```

- `languages` and `modes` are not empty and have no duplicates.
- In `preview`, the tree of the renderer takes the place of the text. In
  `split`, it is beside it. The user can always go back to the source.
- The tree only shows the document. The text changes only through edits.

### `theme`

```json
{"point": "theme", "id": "example.dusk", "title": "Dusk", "appearance": "dark",
 "tokens": {"text": "#e8e6e3", "background": "#1d1f21", "selection": "#3a4a5e80"}}
```

- A color is `#rrggbb` or `#rrggbbaa` in hexadecimal. A token name follows the
  rules of an identifier (section 6). Anything else fails with
  `PLEAT_ERR_INVALID_ARGUMENT`.
- A token that the theme does not have gets its value from Pleat's own theme of
  the same `appearance`. A token that nobody uses is kept and has no effect,
  because it can belong to a plugin that is not installed.
- A theme takes effect only when the user selects it.

### More than one candidate

Several file types can match a file, and several renderers a language. The first
of these that gives one decides: the user's configuration, Pleat itself, the
plugin with the lowest identifier in byte order, the lowest identifier of the
contribution in byte order. Pleat reports a conflict between plugins as a
diagnostic.

## Views of a renderer (sections 5, 8.6 and 11.8)

Pleat opens a view when the user selects a mode of the renderer for a document.
It creates a surface handle for the view and invokes `render` (kind 6), as for a
surface with `document_bound`, with three more keys:

```json
{"surface": "0000000300000001", "reason": "open", "width": 640, "height": 800,
 "document": "0000000100000002", "revision": 7,
 "renderer": "example.md.view", "mode": "split", "language": "markdown"}
```

- A plugin can have several views at the same time, also of one document. The
  handle tells them apart. For panels and surfaces, the three keys are absent.
- The handle is valid until the view closes, the document closes or the plugin
  stops. `surface_update` accepts it. A change between `preview` and `split`
  keeps it: Pleat renders again with the reason `resize`.
- A new instance of the plugin (section 8.4) gets a new handle and the reason
  `open`.
- If a render fails, Pleat shows the message in the view and the text stays
  usable.
- `styles` indices, revisions, cancellation, fuel and limits are those of a
  surface. So one tree has at most 65,536 nodes and one message: a longer
  document needs a renderer that shows a part of it.

## Workspaces (sections 8.6 and 11.9, both new)

| Kind | Value | Input | Output | Fuel (WASM) | Cancelled when |
| --- | --- | --- | --- | --- | --- |
| `workspace` | 8 | JSON (11.9) | JSON | Interactive | The plugin or the host shuts down |

A provider keeps named sets of directories. The input names the provider and an
action:

| `action` | Further input keys | Output |
| --- | --- | --- |
| `list` | None | `{"workspaces": [{"id": <string>, "title": <string>}, ...]}` |
| `open` | `workspace` (string) | `{"title": <string>, "roots": [<path>, ...]}` |
| `save` | `workspace` (string, or null for a new one), `title` (string), `roots` (array of paths) | `{"workspace": <string>}` |

```json
{"provider": "example.work.spaces", "action": "open", "workspace": "home"}
```

- The `id` of a workspace is the provider's own: 1 to 128 bytes without U+0000,
  unique in one list.
- A path is absolute on the system that Pleat runs on, in that system's form, and
  has no U+0000. Any other path makes the output invalid (8.8). A directory that
  does not exist is shown as missing. A workspace can have no roots.
- JSON holds only UTF-8, so Pleat does not save a workspace with a directory
  whose name is not valid UTF-8, and says so.
- A root gives the plugin no access. What `workspace.read` and `workspace.write`
  cover is decided by the directories that the user opened or confirmed.
- An unknown workspace fails with `PLEAT_ERR_NOT_FOUND`.

## Header and SDK

`pleat_abi.h` gets `PLEAT_API_VERSION_MINOR` 2 and `PLEAT_INVOKE_WORKSPACE` 8.
The SDK for Rust gets a method of `Host` for each point and the method
`workspace` of the trait `Plugin`. `Render` gets the renderer, the mode and the
language of a view.

## Not in 0.2

- **Storage.** API 0.1 names `storage.private` but has no request for it, so a
  provider in WASM forgets its workspaces when Pleat closes. The bundled
  `workspace` plugin (13) needs that request, as an addition of its own.
- **Themes and file names without running the plugin.** No lazy trigger of R-015
  fits a theme or a name such as `Makefile`, so such a plugin has to start
  eagerly. Extensions have `on_extension`, and renderers `on_language` and
  `on_view`.
- Defaults for a plugin's own tokens (R-031, with the shell in 12), tokens that
  are not colors, detection of a language from the content of a file, and input
  into a view.
- Inline rendered editing, which R-016 leaves for later.
