//! A plugin for the smoke suite (plan increment 11c3): its panel shows the
//! images that the lines of the document name, from the folder of the plugin
//! or of the document. F4 opens the panel of the sample plugin `lines`, so
//! this one answers the same command.

use pleat_plugin_sdk::{Error, Host, ImageFolder, Node, Plugin, Range, Render, View, plugin};

#[cfg(target_family = "wasm")]
plugin!(Pictures, include_str!("../wasm.json"));
#[cfg(not(target_family = "wasm"))]
plugin!(Pictures, include_str!("../native.json"));

struct Pictures;

impl Plugin for Pictures {
    fn activate(host: &Host) -> Result<Self, Error> {
        let view = View {
            title: "Pictures",
            styles: &["text"],
            document_bound: true,
        };
        host.register_panel("example.pictures.panel", &view)?;
        Ok(Self)
    }

    fn render(&mut self, host: &Host, render: &Render) -> Result<Node, Error> {
        let Some((document, revision)) = render.document else {
            return Ok(Node::text("no document"));
        };
        let mut lines = String::new();
        let mut start = 0;
        loop {
            let part = host.read_text(Range {
                document,
                revision,
                start,
                end: u64::MAX,
            })?;
            if part.text.is_empty() {
                break;
            }
            start = part.end();
            lines.push_str(&part.text);
        }
        let node = |line: &str| match line.split_once(' ') {
            Some(("plugin", path)) => Node::image(ImageFolder::Plugin, path),
            Some(("document", path)) => Node::image(ImageFolder::Document, path),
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
