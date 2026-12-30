//! A plugin for the smoke suite (plan increment 11c3): its panel shows the
//! images that the lines of the document name, from the folder of the plugin
//! or of the document. Its text transform (plan increment 12d1)
//! reverses the selected text. Its command (12d2) does nothing, and wants the
//! shortcut of the sample plugin `uppercase`. Its theme (12e2) has the color of
//! the token that it adds, for the last line of the panel. Its other command
//! (12j2) writes the number of lines before the text, in a job; with a
//! selection, the job goes on until it is cancelled. Its highlighter (12k)
//! knows the files `*.pic`: a word that begins an image, and strings, which may
//! have several lines. Its renderer (12l) shows these files as the panel does,
//! under a line with the mode and the language. Its custom surface (12m) shows
//! why it was drawn and how often. The panel and the renderer fail for a text
//! that begins with `fail`, or with `quote`, which they put in their message,
//! and stop for one that begins with `trap`. Another renderer shows the files
//! `*.pix`, whatever they have.

use pleat_plugin_sdk::{
    Appearance, Change, Command, Edit, Error, FileType, HighlightRequest, HighlightSpan, Host,
    ImageFolder, Job, Mode, Node, Plugin, Range, Render, Renderer, Replacement, Status, Theme,
    Transform, View, plugin,
};

#[cfg(target_family = "wasm")]
plugin!(Pictures, include_str!("../wasm.json"));
#[cfg(not(target_family = "wasm"))]
plugin!(Pictures, include_str!("../native.json"));

const COUNT: &str = "example.pictures.count";

/// The language of the second renderer.
const OTHER: &str = "other-pictures";

/// How far before a range the highlighter begins.
const BEFORE: u64 = 8192;

struct Pictures {
    /// The document of the last command, with its revision.
    document: (u64, u64),
    /// How often the custom surface was drawn.
    drawings: u32,
}

impl Plugin for Pictures {
    fn activate(host: &Host) -> Result<Self, Error> {
        let view = View {
            title: "Pictures",
            styles: &["text", "example.pictures.end"],
            document_bound: true,
        };
        host.register_panel("example.pictures.panel", &view)?;
        let view = View {
            title: "Drawings",
            document_bound: false,
            ..view
        };
        host.register_surface("example.pictures.drawings", &view)?;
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
        let file_type = FileType {
            title: "Pictures",
            language: "pictures",
            extensions: &["pic"],
            names: &[],
        };
        host.register_file_type("example.pictures.file", &file_type)?;
        let styles = ["syntax-type", "syntax-string"];
        host.register_highlighter("example.pictures.syntax", &["pictures"], &styles)?;
        let renderer = Renderer {
            title: "Picture view",
            languages: &["pictures"],
            modes: &[Mode::Preview, Mode::Split],
            styles: &["text", "example.pictures.end"],
            parts: false,
        };
        host.register_renderer("example.pictures.view", &renderer)?;
        let other_file = FileType {
            title: "Other pictures",
            language: OTHER,
            extensions: &["pix"],
            names: &[],
        };
        host.register_file_type("example.pictures.other-file", &other_file)?;
        let other = Renderer {
            title: "Other view",
            languages: &[OTHER],
            ..renderer
        };
        host.register_renderer("example.pictures.other-view", &other)?;
        Ok(Self {
            document: (0, 0),
            drawings: 0,
        })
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

    /// A string that began more than [`BEFORE`] bytes before the range is not
    /// seen, so the work does not depend on the size of the document.
    fn highlight(
        &mut self,
        host: &Host,
        request: &HighlightRequest,
    ) -> Result<Vec<HighlightSpan>, Error> {
        let mut start = request.start.saturating_sub(BEFORE);
        let (document, revision) = (request.document, request.revision);
        let mut text = part(host, document, revision, start..request.end);
        // That can be inside a character, which has at most four bytes.
        for _ in 0..3 {
            if start == 0 || text.is_ok() {
                break;
            }
            start -= 1;
            text = part(host, document, revision, start..request.end);
        }
        let text = text?;
        let mut spans = Vec::new();
        let mut add = |from: usize, to: usize, style| {
            let (from, to) = (start + from as u64, start + to as u64);
            if to > request.start {
                let start = from.max(request.start);
                spans.push(HighlightSpan {
                    start,
                    end: to,
                    style,
                });
            }
        };
        let mut at = 0;
        // Every second piece is a string.
        for (index, piece) in text.split('"').enumerate() {
            if index % 2 == 1 {
                let end = (at + piece.len() + 1).min(text.len());
                add(at - 1, end, 1);
            } else {
                for word in ["plugin", "document"] {
                    for (found, _) in piece.match_indices(word) {
                        add(at + found, at + found + word.len(), 0);
                    }
                }
            }
            at += piece.len() + 1;
        }
        spans.sort_by_key(|span| span.start);
        Ok(spans)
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
            self.drawings += 1;
            let reason = format!("{:?}", render.reason).to_lowercase();
            let count = Node::text(self.drawings.to_string());
            return Ok(Node::column(vec![Node::text(reason).style(1), count]));
        };
        if render
            .view
            .as_ref()
            .is_some_and(|view| view.language == OTHER)
        {
            return Ok(Node::text("the other renderer"));
        }
        let lines = text(host, document, revision)?;
        if lines.starts_with("fail") {
            let message = "the text begins with fail".to_owned();
            return Err(Error::new(Status::InvalidArgument, message));
        }
        if lines.starts_with("quote") {
            let message = lines.lines().next().unwrap_or_default().to_owned();
            return Err(Error::new(Status::InvalidArgument, message));
        }
        assert!(!lines.starts_with("trap"), "the text begins with trap");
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
        let Some(view) = &render.view else {
            return Ok(Node::column(nodes.collect()));
        };
        let mode = match view.mode {
            Mode::Preview => "preview",
            Mode::Split => "split",
        };
        let first = Node::text(format!("{mode} of {}", view.language));
        Ok(Node::column(std::iter::once(first).chain(nodes).collect()))
    }
}

/// The whole text of a document.
fn text(host: &Host, document: u64, revision: u64) -> Result<String, Error> {
    part(host, document, revision, 0..u64::MAX)
}

fn part(
    host: &Host,
    document: u64,
    revision: u64,
    range: std::ops::Range<u64>,
) -> Result<String, Error> {
    let mut text = String::new();
    let mut start = range.start;
    loop {
        let part = host.read_text(Range {
            document,
            revision,
            start,
            end: range.end,
        })?;
        if part.text.is_empty() {
            return Ok(text);
        }
        start = part.end();
        text.push_str(&part.text);
    }
}
