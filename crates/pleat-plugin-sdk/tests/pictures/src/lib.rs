//! A plugin for the smoke suite (plan increment 11c3): its panel shows the
//! images that the lines of the document name, from the folder of the plugin
//! or of the document. F4 opens the panel of the sample plugin `lines`, so
//! this one answers the same command. Its text transform (plan increment 12d1)
//! reverses the selected text. Its command (12d2) does nothing, and wants the
//! shortcut of the sample plugin `uppercase`. Its theme (12e2) has the color of
//! the token that it adds, for the last line of the panel. Its other command
//! (12j2) writes the number of lines before the text, in a job; with a
//! selection, the job goes on until it is cancelled.

use pleat_plugin_sdk::{
    Appearance, Change, Command, Edit, Error, Host, ImageFolder, Job, Node, Plugin, Range, Render,
    Replacement, Status, Theme, Transform, View, plugin,
};

#[cfg(target_family = "wasm")]
plugin!(Pictures, include_str!("../wasm.json"));
#[cfg(not(target_family = "wasm"))]
plugin!(Pictures, include_str!("../native.json"));

const COUNT: &str = "example.pictures.count";

struct Pictures {
    /// The document of the last command, with its revision.
    document: (u64, u64),
}

impl Plugin for Pictures {
    fn activate(host: &Host) -> Result<Self, Error> {
        let view = View {
            title: "Pictures",
            styles: &["text", "example.pictures.end"],
            document_bound: true,
        };
        host.register_panel("example.pictures.panel", &view)?;
        let dusk = Theme {
            title: "Dusk",
            appearance: Appearance::Dark,
            tokens: &[
                ("background", "#101418"),
                ("text", "#e8e6e3"),
                ("example.pictures.end", "#8fb8de"),
            ],
        };
        host.register_theme("example.pictures.dusk", &dusk)?;
        host.register_transform("example.pictures.reverse", "Reverse selection")?;
        let shortcut = "ctrl+shift+u";
        host.register_command_with_shortcut("example.pictures.none", "Do nothing", shortcut)?;
        host.register_command(COUNT, "Count lines")?;
        Ok(Self { document: (0, 0) })
    }

    fn command(&mut self, host: &Host, command: &Command) -> Result<(), Error> {
        if command.command != COUNT {
            return Ok(());
        }
        self.document = (command.document, command.revision);
        let params = format!(r#"{{"wait":{}}}"#, command.anchor != command.head);
        host.spawn_job("example.pictures.lines", &params).map(drop)
    }

    fn job(&mut self, host: &Host, job: &Job) -> Result<String, Error> {
        while job.params.contains("true") {
            if host.is_cancelled() {
                return Err(Error::new(Status::Cancelled, String::new()));
            }
        }
        let (document, revision) = self.document;
        let lines = text(host, document, revision)?.lines().count();
        host.edit(&Edit {
            document,
            base_revision: revision,
            replacements: vec![Replacement {
                start: 0,
                end: 0,
                text: &format!("{lines} lines\n"),
            }],
        })?;
        Ok("{}".to_owned())
    }

    fn transform(&mut self, _: &Host, transform: &Transform) -> Result<Vec<Change>, Error> {
        Ok(vec![Change {
            start: transform.start,
            end: transform.start + transform.text.len() as u64,
            text: transform.text.chars().rev().collect(),
        }])
    }

    fn render(&mut self, host: &Host, render: &Render) -> Result<Node, Error> {
        let Some((document, revision)) = render.document else {
            return Ok(Node::text("no document"));
        };
        let lines = text(host, document, revision)?;
        let node = |line: &str| match line.split_once(' ') {
            Some(("plugin", path)) => Node::image(ImageFolder::Plugin, path),
            Some(("document", path)) => Node::image(ImageFolder::Document, path),
            _ if line == "the end" => Node::text(line).style(1),
            _ => Node::text(line),
        };
        // What has ` | ` between it is in one row.
        let nodes = lines.lines().map(|line| match line.split_once(" | ") {
            Some((left, right)) => Node::row(vec![node(left), node(right)]),
            None => node(line),
        });
        Ok(Node::column(nodes.collect()))
    }
}

/// The whole text of a document.
fn text(host: &Host, document: u64, revision: u64) -> Result<String, Error> {
    let mut text = String::new();
    let mut start = 0;
    loop {
        let part = host.read_text(Range {
            document,
            revision,
            start,
            end: u64::MAX,
        })?;
        if part.text.is_empty() {
            return Ok(text);
        }
        start = part.end();
        text.push_str(&part.text);
    }
}
