//! A plugin for the tests of the SDK. Each command inserts something first,
//! and only `run` succeeds.

use pleat_plugin_sdk::{Command, Edit, Error, Host, Plugin, Range, Replacement, Status, plugin};

#[cfg(target_family = "wasm")]
const MANIFEST: &str = include_str!("../wasm.json");
#[cfg(not(target_family = "wasm"))]
const MANIFEST: &str = include_str!("../native.json");

plugin!(Fixture, MANIFEST);

struct Fixture {
    runs: u32,
}

impl Plugin for Fixture {
    fn activate(host: &Host) -> Result<Self, Error> {
        for command in ["run", "fail", "pass", "panic"] {
            host.register_command(&format!("example.upper.{command}"), command)?;
        }
        Ok(Self { runs: 0 })
    }

    fn command(&mut self, host: &Host, command: &Command) -> Result<(), Error> {
        host.edit(&Edit {
            document: command.document,
            base_revision: command.revision,
            replacements: vec![Replacement {
                start: 0,
                end: 0,
                text: &(self.runs + 1).to_string(),
            }],
        })?;
        match command.command {
            "example.upper.fail" => Err(Error::new(Status::NotFound, "no \u{e9} here".to_owned())),
            // The host's own error.
            "example.upper.pass" => host
                .read_text(Range {
                    document: command.document,
                    revision: 999,
                    start: 0,
                    end: 0,
                })
                .map(drop),
            "example.upper.panic" => panic!("on purpose {}", self.runs),
            _ => {
                self.runs += 1;
                Ok(())
            }
        }
    }
}
