//! A Pleat plugin that turns the ASCII letters of the selection into upper
//! case, or into lower case with the setting `lower = true`. It builds as a WASM
//! module and as a native library.

use pleat_plugin_sdk::{Command, Edit, Error, Host, Plugin, Range, Replacement, Setting, plugin};

#[cfg(target_family = "wasm")]
plugin!(Uppercase, include_str!("../wasm.json"));
#[cfg(not(target_family = "wasm"))]
plugin!(Uppercase, include_str!("../native.json"));

struct Uppercase;

impl Plugin for Uppercase {
    fn activate(host: &Host) -> Result<Self, Error> {
        let (id, title) = ("example.upper.run", "Upper case selection");
        host.register_command_with_shortcut(id, title, "ctrl+shift+u")?;
        Ok(Self)
    }

    fn command(&mut self, host: &Host, command: &Command) -> Result<(), Error> {
        let lower = host.setting("lower")? == Some(Setting::Bool(true));
        // The selection's anchor and head come in either order.
        let mut start = command.anchor.min(command.head);
        let end = command.anchor.max(command.head);
        // A long selection comes in several messages.
        while start < end {
            let selected = host.read_text(Range {
                document: command.document,
                // The current one, which has the edits made so far.
                revision: 0,
                start,
                end,
            })?;
            let text = if lower {
                selected.text.to_ascii_lowercase()
            } else {
                selected.text.to_ascii_uppercase()
            };
            host.edit(&Edit {
                document: selected.document,
                base_revision: selected.revision,
                replacements: vec![Replacement {
                    start,
                    end: selected.end(),
                    text: &text,
                }],
            })?;
            start = selected.end();
        }
        Ok(())
    }
}
