# Plugin API 0.2

Status: approved by the owner on 2026-12-26, with the four decisions as
proposed. A part is in force once a slice of plan increment 11f has moved it into
[v1.md](v1.md), with its code. Done: the version and `file_type` (11f1),
`renderer` (11f2).

Plugin API 0.2 adds the four extension points of R-016 that API 0.1 only
reserves: `file_type`, `renderer`, `theme` and `workspace_provider`. No record
layout, magic number or function table changes, so the ABI version stays 1. The
section numbers are those of v1.md.

## Decisions of the owner

1. **Source renderers.** R-016 names "source/preview/split renderers". The
   source mode is always Pleat's own text view, styled by a `highlighter`,
   which API 0.1 has. A `renderer` gives the preview and split modes. A plugin
   that draws the editable text itself would be the inline rendering that R-016
   leaves for later.
2. **File-type handlers.** A handler says which language a file has,
   by its name. The language then selects the highlighter and the renderer. It
   does not read or convert the file, because the text of the document is
   authoritative (R-033).
3. **Roots of a workspace.** A directory that a provider names is only
   a text until the user confirms it, and it never gives the plugin access.
   Otherwise a plugin with `workspace.read` could name `/` and read everything,
   and one without any access could make Pleat contact a server by naming a
   network path.
4. **Long documents in a preview.** In 0.2, a renderer always shows the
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
| Workspaces in one list | 4,096 |
| Roots of one workspace | 256 |

## `register` (section 11.3)

| `point` | Capability | Further keys |
| --- | --- | --- |
| `theme` | `ui.render` | `title` (string), `appearance` (`"light"` or `"dark"`), `tokens` (object of token names and colors) |
| `workspace_provider` | `workspace.read` and `workspace.write` | `title` (string) |

The result is `{}` for each. As for the other points, the identifier starts with
the plugin's own, and a second registration of it fails.

### `file_type`

In [v1.md](v1.md), section 11.3.

### `renderer`

In [v1.md](v1.md), sections 11.3 and 11.8.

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

`pleat_abi.h` gets `PLEAT_INVOKE_WORKSPACE` 8.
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
