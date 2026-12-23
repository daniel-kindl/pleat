//! A Pleat plugin that turns the ASCII letters of the selection into upper
//! case. It builds as a WASM module and as a native library.

use pleat_plugin_sdk::{Command, Edit, Error, Host, Plugin, Range, Replacement, plugin};

#[cfg(target_family = "wasm")]
plugin!(Uppercase, include_str!("../wasm.json"));
#[cfg(not(target_family = "wasm"))]
plugin!(Uppercase, include_str!("../native.json"));

struct Uppercase;

impl Plugin for Uppercase {
    fn activate(host: &Host) -> Result<Self, Error> {
        host.register_command("example.upper.run", "Upper case selection")?;
        Ok(Self)
    }

    fn command(&mut self, host: &Host, command: &Command) -> Result<(), Error> {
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
            host.edit(&Edit {
                document: selected.document,
                base_revision: selected.revision,
                replacements: vec![Replacement {
                    start,
                    end: selected.end(),
                    text: &selected.text.to_ascii_uppercase(),
                }],
            })?;
            start = selected.end();
        }
        Ok(())
    }
}
