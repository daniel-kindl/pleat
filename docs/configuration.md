# Configuration

Pleat reads its settings from the file `pleat.toml` in its own folder, next to the program. The file is [TOML](https://toml.io), in UTF-8. Pleat works without it and never writes it. It and each other file here have at most 1 MiB.

```toml
[files]
autosave = true
autosave_delay = 10

[recovery]
cap = 512
```

## Which value holds

1. The default.
2. `pleat.toml`, over the default.
3. The flag `--set <key>=<value>`, over the file, for this start alone. It can be given several times: `pleat --set files.autosave=true --set files.reload=prompt notes.txt`. Close a running Pleat of the same folder first.

## Plugins

A plugin is a file in the folder `plugins` next to the program: a WASM module, or a native library (`.so` on Linux, `.dll` on Windows). It runs only if `pleat.toml` has a table with its identifier:

```toml
[plugins."example.upper"]
digest = "<the SHA-256 of the file>"
grants = ["document.read", "document.edit", "commands.register"]
```

For a plugin without a table, the window shows the identifier and the SHA-256 that you can record. Get the plugin from somebody you trust: the SHA-256 proves that the file did not change, not who made it.

With `trust.policy = "signed"`, the file needs a signature of one of `trust.publishers`, made with [minisign](https://jedisct1.github.io/minisign/), next to it: `<file>.minisig`. A native plugin also needs its `digest` and `native_trusted = true`.

Copy a plugin into the folder while Pleat is closed. To remove one, close Pleat and delete its file. Its table can stay.

## Check the files

`pleat --verify` compares the files next to the program with the signed release manifest and names each one that differs. It opens no window, changes nothing, needs no network and takes no other word. A running Pleat goes on. It ends with 0 only if the signature holds and each listed file is as signed. See [trust](trust/README.md), also for what it cannot find.

## Themes

`ui.theme` names the theme: `pleat-dark`, `pleat-light`, a file of your own, or the theme of a plugin, such as `example.dusk`. The theme `dusk` is the file `themes/dusk.toml` next to `pleat.toml`:

```toml
appearance = "dark"

[tokens]
background = "#1d1f21"
accent = "#8fb8de"
```

`appearance` is `"dark"` or `"light"`. A color is `#rrggbb`, or `#rrggbbaa` with an opacity. A token that the file does not have gets its color from Pleat's theme with the same `appearance`.

| Color of | Token |
| --- | --- |
| The ground of a document | `background` |
| The ground around it, such as the status line and the palette | `surface` |
| The ground of selected text, and of the selected line of a list | `selection` |
| The lines between the parts of the window | `line` |
| Text | `text` |
| Text that says less, such as a shortcut or a comment | `muted` |
| The caret, and keywords in source code | `accent` |
| Text on the accent color | `on-accent` |
| What you have to look at | `warning` |
| Types and keys, and strings and numbers in source code | `syntax-type`, `syntax-string` |

A plugin can add tokens, whose names start with its identifier, for its panels. Set them in the same table, in quotes: `"example.lines.count" = "#8fb8de"`. If the theme has no color for such a token, text and lines there have the colors `text` and `line` of the theme.

The theme of a plugin holds while the plugin runs, so give the plugin the mode `eager`. Without it the window has the colors of `pleat-dark` and says why. If you have a file with the same name, the file holds.

A saved theme applies within a second. With a mistake in the file, or without it, the colors before it go on holding, and the window says what is wrong.

## Shortcuts

The table `[keys]` says which command a shortcut runs, by its identifier. An empty text takes a shortcut away:

```toml
[keys]
"ctrl+shift+u" = "example.upper.run"
"ctrl+w" = ""
```

A shortcut is `ctrl`, `alt` and `shift`, in any order, and a key, with `+` between them. It needs `ctrl` or `alt`, or is a function key, `f1` to `f24`: the other keys write text or move the caret. A key is a letter, a digit or a sign of ASCII, or one of `backspace`, `delete`, `down`, `end`, `enter`, `escape`, `home`, `insert`, `left`, `pagedown`, `pageup`, `right`, `space`, `tab` and `up`. For a sign that needs Shift, write the sign without `shift`, such as `ctrl+!`.

These are the commands of Pleat. The palette, `ctrl+shift+p`, lists the commands of plugins with their identifiers. Their text transforms can have a shortcut too, which works once the plugin runs.

| Command | Identifier | Shortcut without a setting |
| --- | --- | --- |
| Show all commands | `pleat.palette` | `ctrl+shift+p` |
| Undo | `pleat.undo` | `ctrl+z` |
| Redo | `pleat.redo` | `ctrl+shift+z`, `ctrl+y` |
| Select all | `pleat.select-all` | `ctrl+a` |
| Copy | `pleat.copy` | `ctrl+c` |
| Cut | `pleat.cut` | `ctrl+x` |
| Paste | `pleat.paste` | `ctrl+v` |
| Open file… | `pleat.open` | `ctrl+o` |
| Open folder… | `pleat.open-folder` | `ctrl+shift+o` |
| Close folder | `pleat.close-folder` |  |
| Open workspace… | `pleat.open-workspace` |  |
| Save workspace… | `pleat.save-workspace` |  |
| New window | `pleat.new-window` | `ctrl+shift+n` |
| Save | `pleat.save` | `ctrl+s` |
| Save as… | `pleat.save-as` | `ctrl+shift+s` |
| Save as UTF-8 | `pleat.save-as-utf-8` | `f8` |
| Reopen with the next encoding | `pleat.reopen-with-next-encoding` | `f6` |
| Reload from disk | `pleat.reload-from-disk` | `alt+r` |
| Overwrite the file on disk | `pleat.overwrite` | `alt+o` |
| Compare with the file on disk | `pleat.compare-with-disk` | `alt+c` |
| Recover edits | `pleat.recover` | `f9` |
| Discard recovered edits | `pleat.discard-recovery` | `shift+f9` |
| Show or hide the panels | `pleat.show-panel` | `f4` |
| Show or hide the preview | `pleat.show-preview` | `ctrl+shift+v` |
| Show or hide the split view | `pleat.show-split-view` | `alt+v` |
| Keep plugins off | `pleat.keep-plugins-off` | `f7` |
| Turn plugins on | `pleat.turn-plugins-on` | `shift+f7` |
| Close the first banner of a plugin | `pleat.close-banner` |  |
| Close tab | `pleat.close` | `ctrl+w` |
| Next tab | `pleat.next-tab` | `ctrl+tab` |
| Previous tab | `pleat.previous-tab` | `ctrl+shift+tab` |
| Show or hide the document list | `pleat.show-document-list` | `ctrl+b` |
| Move the tab to a new pane | `pleat.split-pane` | `ctrl+\` |
| Next pane | `pleat.next-pane` | `alt+right` |
| Previous pane | `pleat.previous-pane` | `alt+left` |
| Show the metrics of the plugins | `pleat.show-plugin-metrics` |  |
| Start or stop a profile | `pleat.toggle-profile` |  |

The metrics are a new document: for each plugin of the window how long it took to start, its calls, their time and fuel, and its memory. A profile has the same for the time between two runs of its command, and how long Pleat took to draw the texts. Pleat sends neither anywhere.

Your shortcuts win over the ones of Pleat, and these over the ones that plugins propose. If two commands of plugins want the same shortcut, neither gets it, and the window names both: choose one in `[keys]`. What a plugin proposes holds once it runs. A shortcut for its command in `[keys]` works before that too, and starts it.

## Settings of a plugin

A plugin can have settings of its own, in the file `config/plugins/<identifier>.toml` next to `pleat.toml`, such as `config/plugins/example.upper.toml`:

```toml
lower = true
```

The description of the plugin lists its keys: Pleat does not know them, so it does not warn about a wrong one. A plugin sees only its own file. A saved change is there at the next thing that the plugin does. The file does not say whether a plugin runs or what it may do: only `pleat.toml` does.

Pleat follows the files of the plugins that had a table in `pleat.toml` at its start. There is no flag for these settings.

With a mistake in the TOML, a number that is `inf` or `nan`, a text with U+0000 or more than 62 levels, no setting of the file holds. When this happens while Pleat runs, or the file is gone, the settings before it go on holding. The window says what is wrong.

## Mistakes in the file

- A key that Pleat does not know gives a warning, and the other keys hold.
- A command that is not there says so when you press its shortcut.
- With a mistake in the TOML, or a value that a key does not take, Pleat uses no setting of the file. It starts with the defaults and the flags, and says which line is wrong and why.

A wrong value in a flag ends the start with a message.

## A change while Pleat runs

Pleat reads the file again when you save it, and what you changed applies within a second. When the file has a mistake or is gone, the settings before it go on holding, and the window says what is wrong.

These wait for the next start, and the window names them:

- `recovery.cap`, `trust.policy` and `trust.publishers`.
- A plugin that is new or enabled again.
- Each key of a plugin but `grants`. The mode `"disabled"` applies at once too: the plugin stops, and so it does when its table is gone.
- The files of plugins. When one of them, or its signature, is replaced or deleted, Pleat goes on with the plugins that it read at its start. A file that it could not read then needs a restart too.

## Logs

What goes wrong is in `logs/` in the folder of Pleat, one line of JSON for each entry. The entries name files, plugins and kinds of errors. They have no text of a document or of the clipboard, and of the settings only the names of files, such as that of a theme. Pleat sends them nowhere.

When Pleat crashes, it writes a report there, `crash-<time>-<process>-<count>.txt`: the version, the system, the place in the source and the calls that led there. The message of the crash is in it only if it is a constant of the source, since another one can quote a document.

A crash that Pleat cannot catch that way, such as one inside a native plugin, leaves `crash-<time>-<process>-fault.txt`, with the time of the start: the version, the system, where the program and each native plugin were in memory, the kind of the crash, the address of the code and, for a wrong access, the address that it wanted. The next start names the report in the log. Pleat writes it while it breaks, so now and then there is none. While Pleat runs, it keeps the file without a crash in it, and deletes it at the end.

A change of `logs.days` or `logs.size` applies within an hour.

## Keys

1 MB is 1,000,000 bytes.

| Key | Values | Default | Meaning |
| --- | --- | --- | --- |
| `files.autosave` | `true` or `false` | `false` | Save a document that has a file without a key press. |
| `files.autosave_delay` | whole number of seconds, 1 to 3600 | `30` | How long after the last edit autosave saves. |
| `files.reload` | `"auto"` or `"prompt"` | `"auto"` | When another program changes the file of a document without edits: show the new text at once, or offer to. |
| `editor.undo_budget` | whole number of MB, 1 to 4096 | `64` | The most memory for the undo history of one document. The oldest changes go first. |
| `ui.theme` | `"pleat-dark"`, `"pleat-light"` or the name of a theme file or of a plugin's theme | `"pleat-dark"` | The colors of the windows. |
| `recovery.cap` | whole number of MB, 1 to 65536 | `256` | The most disk space for the checkpoints of unsaved edits. |
| `logs.days` | whole number of days, 1 to 365 | `7` | How long Pleat keeps its logs and crash reports. |
| `logs.size` | whole number of MB, 1 to 1000 | `25` | The most disk space for the logs and the crash reports. The oldest go first. |
| `trust.policy` | `"digest"` or `"signed"` | `"digest"` | What makes a plugin trusted: the SHA-256 in its table, or a signature of a publisher. |
| `trust.publishers` | list of public keys of minisign | `[]` | The publishers whose signature counts with the policy `"signed"`. |
| `plugins."<id>".mode` | `"disabled"`, `"eager"` or `"lazy"` | `"lazy"` | When it starts: never, with each window, or when something needs it. |
| `plugins."<id>".digest` | SHA-256, 64 hexadecimal digits | none | The file that you installed. A file with another SHA-256 does not run. It proves that the file did not change, not who made it. |
| `plugins."<id>".native_trusted` | `true` or `false` | `false` | Let a native plugin with this `digest` run. Its code can do all that Pleat can. A WASM plugin does not need it. |
| `plugins."<id>".grants` | list of capabilities | `[]` | What it may do, of the capabilities that it asks for. |
| `plugins."<id>".limits.memory` | whole number of MB, 1 to 4096 | `64` | The memory of a WASM plugin. |
| `plugins."<id>".limits.table_elements` | whole number of elements, 1 to 1000000 | `4096` | The elements of all tables of a WASM plugin. |
| `plugins."<id>".limits.fuel` | whole number of units, 1 to 1000000000 | `10000000` | The work of one call of a WASM plugin: about one unit for each instruction. |
| `plugins."<id>".limits.background_fuel` | whole number of units, 1 to 4000000000 | `1000000000` | The same for one background job or one render of a view or a panel. |
| `plugins."<id>".limits.message` | whole number of MB, 1 to 64 | `1` | One message between Pleat and the plugin. |
