//! A Pleat plugin. Its command inserts a text at the caret. Replace the
//! identifiers `example.hello` and `example.hello.run`, the names and the code
//! with your own, here and in `wasm.json` and `native.json`.

use pleat_plugin_sdk::{Command, Edit, Error, Host, Plugin, Replacement, plugin};

#[cfg(target_family = "wasm")]
plugin!(Hello, include_str!("../wasm.json"));
#[cfg(not(target_family = "wasm"))]
plugin!(Hello, include_str!("../native.json"));

struct Hello;

impl Plugin for Hello {
    /// Runs once, before everything else: registers what the plugin has.
    fn activate(host: &Host) -> Result<Self, Error> {
        host.register_command("example.hello.run", "Insert a greeting")?;
        Ok(Self)
    }

    fn command(&mut self, host: &Host, command: &Command) -> Result<(), Error> {
        host.edit(&Edit {
            document: command.document,
            base_revision: command.revision,
            replacements: vec![Replacement {
                start: command.head,
                end: command.head,
                text: "Hello",
            }],
        })?;
        Ok(())
    }
}
