# Configuration

Pleat reads its settings from the file `pleat.toml` in its own folder, next to the program. The file is [TOML](https://toml.io), in UTF-8. Pleat works without it and never writes it.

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

## Mistakes in the file

- A key that Pleat does not know gives a warning, and the other keys hold.
- With a mistake in the TOML, or a value that a key does not take, Pleat uses no setting of the file. It starts with the defaults and the flags, and says which line is wrong and why.

A wrong value in a flag ends the start with a message.

Pleat reads the file when it starts. A change needs a restart.

## Keys

1 MB is 1,000,000 bytes.

| Key | Values | Default | Meaning |
| --- | --- | --- | --- |
| `files.autosave` | `true` or `false` | `false` | Save a document that has a file without a key press. |
| `files.autosave_delay` | whole number of seconds, 1 to 3600 | `30` | How long after the last edit autosave saves. |
| `files.reload` | `"auto"` or `"prompt"` | `"auto"` | When another program changes the file of a document without edits: show the new text at once, or offer to. |
| `editor.undo_budget` | whole number of MB, 1 to 4096 | `64` | The most memory for the undo history of one document. The oldest changes go first. |
| `recovery.cap` | whole number of MB, 1 to 65536 | `256` | The most disk space for the checkpoints of unsaved edits. |
