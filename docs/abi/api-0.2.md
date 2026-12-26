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
3. **Roots of a workspace.** Proposed: a directory that a provider names is only
   a text until the user confirms it, and it never gives the plugin access.
   Otherwise a plugin with `workspace.read` could name `/` and read everything,
   and one without any access could make Pleat contact a server by naming a
   network path.
4. **Long documents in a preview.** Proposed: in 0.2, a renderer always shows the
   whole document in one tree, so a document whose tree is over the limits has no
   preview, only a message. Showing a part needs a way to say which part of the
   text is visible beside a tree of another height, which is close to the source
   mapping that R-034 leaves for later. Pleat still lays out only the visible
   part of a tree (R-035). If the `markdown` plugin (13) needs more, that is an
   addition to the API before 13.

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
  the file name after a dot, without regard to ASCII case: `d.ts` matches
  `a.d.ts` and `A.D.TS`.
- Before Pleat selects a file type, it starts each lazy plugin whose
  `on_extension` has an extension that matches the file name by the same rule,
  and waits until its `activate` has returned. For `a.D.TS`, those are `d.ts` and
  `ts`. So a lazy plugin and an eager one give the same language.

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

Several file types can match a file. The first rule that leaves one decides:

1. The user's configuration.
2. A name wins over an extension.
3. A longer extension wins over a shorter one.
4. Pleat's own file type wins over a plugin's.
5. The lowest identifier of a plugin, then of the contribution, in byte order.

For a renderer, only those count that have the language and the requested mode.
Then rules 1, 4 and 5 decide. If rule 5 has to decide between two plugins, Pleat
reports the conflict as a diagnostic.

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
- Each tree for a view, from `render` or `surface_update`, must name the document
  of the view and the revision that the call sees. A tree without a document, or
  with another one, fails with `PLEAT_ERR_INVALID_ARGUMENT`, and one with another
  revision with `PLEAT_ERR_STALE_REVISION`. In a batch, the whole batch fails
  (7.3).
- The handle is valid until the view closes, the document closes or the plugin
  stops.
- When the user changes between `preview` and `split`, Pleat selects the renderer
  for the new mode. If it is the same renderer in the same instance, the view
  keeps its handle, and Pleat renders again with the reason `resize`. Otherwise
  the old view closes, and the other renderer gets a new view with the reason
  `open`.
- A new instance of the plugin (section 8.4) gets a new handle and the reason
  `open`.
- If a render fails, Pleat shows the message in the view and the text stays
  usable.
- `styles` indices, revisions, cancellation, fuel and limits are those of a
  surface. So one tree has at most 65,536 nodes and fits one message.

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

- A workspace identifier is the provider's own: a string of 1 to 128 bytes
  without U+0000. The rule holds for `id` and for `workspace` in each input and
  output. Identifiers are unique in one list. When `save` names a workspace, the
  output names the same one.
- A path is absolute and has no U+0000 and no `.` or `..` component. On Linux it
  starts with `/`. On Windows it starts with a drive, such as `C:\`, or is a
  network path `\\server\share`. Device paths, which start with `\\?\` or
  `\\.\`, are not allowed, and neither is `/`, which Windows also reads as a
  separator. A workspace can have no roots.
- An output that breaks a rule of this section fails with
  `PLEAT_ERR_INVALID_ARGUMENT`, one over a limit with
  `PLEAT_ERR_LIMIT_EXCEEDED`. The transaction has no effect (8.8).
- Pleat checks a path only as text. Until the user has confirmed a root, Pleat
  does not touch the file system for it: it does not check that the directory
  exists, follow a link or contact a server. It shows the paths and asks. It
  remembers the answer for this provider and exactly this path. After that, the
  root is like a directory that the user opened, and a missing one is shown as
  missing.
- A root gives the plugin no access, also after the user confirmed it to be
  shown. A grant for `workspace.read` or `workspace.write` covers only
  directories that the user opened without a provider.
- JSON holds only UTF-8, so Pleat does not save a workspace with a directory
  whose name is not valid UTF-8, and says so.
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
- A preview of a part of a document (decision 4).
- Defaults for a plugin's own tokens (R-031, with the shell in 12), tokens that
  are not colors, detection of a language from the content of a file, and input
  into a view.
- Inline rendered editing, which R-016 leaves for later.
