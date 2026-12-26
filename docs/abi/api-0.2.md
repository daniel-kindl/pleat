# Plugin API 0.2

Status: approved by the owner on 2026-12-26, with the four decisions as
proposed. Every part is in force: plan increments 11f1 to 11f4 moved them into
[v1.md](v1.md), with their code.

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
the test plugins, which changed in the first slice.

## `register` (section 11.3)

The result is `{}` for each. As for the other points, the identifier starts with
the plugin's own, and a second registration of it fails.

### `file_type`

In [v1.md](v1.md), section 11.3.

### `renderer`

In [v1.md](v1.md), sections 11.3 and 11.8.

### `theme`

In [v1.md](v1.md), section 11.3.

### `workspace_provider`

In [v1.md](v1.md), sections 8.6, 11.3 and 11.9.

## Not in 0.2

- **Storage.** API 0.1 names `storage.private` but has no request for it, so a
  provider in WASM forgets its workspaces when Pleat closes. The bundled
  `workspace` plugin (13) needs that request, as an addition of its own.
- **Themes and file names without running the plugin.** No lazy trigger of R-015
  fits a theme, a workspace provider or a name such as `Makefile`, so such a
  plugin has to start eagerly. Extensions have `on_extension`, and renderers `on_language` and
  `on_view`.
- A preview of a part of a document (decision 4).
- Defaults for a plugin's own tokens (R-031, with the shell in 12), tokens that
  are not colors, detection of a language from the content of a file, and input
  into a view.
- Inline rendered editing, which R-016 leaves for later.
