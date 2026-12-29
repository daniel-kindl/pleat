//! A plugin for the conformance tests of the SDK (AC-016): it registers one
//! contribution at each extension point of plugin API 0.4 and shows what it
//! receives there.

use pleat_plugin_sdk::{
    Action, ActionKind, Appearance, Change, Command, Edit, Error, Event, FileType, FinishedJob,
    HighlightRequest, HighlightSpan, Host, ImageFolder, Job, Level, Mark, Mode, Node, Outline,
    Part, Plugin, Range, Render, Renderer, Replacement, ServiceCall, Side, Status, TextPlace,
    TextStyle, Theme, Transform, View, Workspace, WorkspaceAction, WorkspaceAnswer, WorkspaceCall,
    json_of_texts, plugin, texts_of_json,
};

#[cfg(target_family = "wasm")]
plugin!(Points, include_str!("../wasm.json"));
#[cfg(not(target_family = "wasm"))]
plugin!(Points, include_str!("../native.json"));

/// The service of the other plugin.
const OTHER: &str = "example.aaaaa.echo";

struct Points {
    /// The surface that shows what the plugin received last.
    log: u64,
    /// The panel with a button.
    keys: u64,
    /// The workspace `kept`: its title and roots.
    kept: Option<(String, Vec<String>)>,
}

impl Plugin for Points {
    fn activate(host: &Host) -> Result<Self, Error> {
        host.register_command("example.points.run", "Run")?;
        let shortcut = "ctrl+shift+u";
        host.register_command_with_shortcut("example.points.short", "Short", shortcut)?;
        host.register_highlighter("example.points.syntax", &["rust", "c"], &["name", "text"])?;
        host.register_transform("example.points.reverse", "Reverse \"it\"")?;
        let file_type = FileType {
            title: "Points \"file\"",
            language: "points",
            extensions: &["points", "p.ts"],
            names: &["Points\u{e9}"],
        };
        host.register_file_type("example.points.file", &file_type)?;
        let renderer = Renderer {
            title: "Preview",
            languages: &["points", "rust"],
            modes: &[Mode::Preview, Mode::Split],
            styles: &["text", "code"],
            parts: false,
        };
        host.register_renderer("example.points.view", &renderer)?;
        let in_parts = Renderer {
            languages: &["pieces"],
            parts: true,
            ..renderer
        };
        host.register_renderer("example.points.pieces", &in_parts)?;
        let theme = Theme {
            title: "Dusk",
            appearance: Appearance::Dark,
            tokens: &[("text", "#e8e6e3"), ("example.points.own", "#3A4a5e80")],
        };
        host.register_theme("example.points.dusk", &theme)?;
        host.register_workspace_provider("example.points.spaces", "Spaces")?;
        let panel = View {
            title: "Panel",
            styles: &["text", "code"],
            document_bound: true,
        };
        host.register_panel("example.points.panel", &panel)?;
        let keys = View {
            title: "Keys",
            styles: &["text"],
            document_bound: false,
        };
        let keys = host.register_panel_at("example.points.keys", &keys, Side::Left, Some("f6"))?;
        let log = View {
            title: "Log",
            styles: &["text"],
            document_bound: false,
        };
        let log = host.register_surface("example.points.log", &log)?;
        host.register_service("example.points.echo", "1.2.0")?;
        host.subscribe("example.upper.said")?;
        Ok(Self {
            log,
            keys,
            kept: None,
        })
    }

    /// Calls the other plugin's service and puts what it answers in front of
    /// the document. Then it publishes an event. The other command spawns two
    /// jobs, and cancels one of them.
    fn command(&mut self, host: &Host, command: &Command) -> Result<(), Error> {
        if command.command == "example.points.short" {
            let gone = host.spawn_job("example.points.gone", "{}")?;
            host.cancel_job(gone)?;
            let params = format!(r#"{{"document":"{:016x}"}}"#, command.document);
            return host.spawn_job("example.points.job", &params).map(drop);
        }
        for level in [Level::Error, Level::Warn, Level::Info, Level::Debug] {
            host.log(level, "The command runs")?;
        }
        if host.is_cancelled() {
            return Err(Error::new(Status::Cancelled, String::new()));
        }
        let newer = host.find_service(OTHER, "^2");
        let status = newer.err().map(|error| error.status());
        let service = host.find_service(OTHER, "^1.1")?;
        let answer = host.call_service(service.handle, "say", r#"{"n":1.50}"#)?;
        let text = format!(
            "{} {} {status:?} {answer}\n",
            service.provider, service.version
        );
        host.edit(&Edit {
            document: command.document,
            base_revision: command.revision,
            replacements: vec![Replacement {
                start: 0,
                end: 0,
                text: &text,
            }],
        })?;
        host.publish("example.points.ran", r#"{"n":1.50}"#)
    }

    /// Styles each `x`. It comes 8 bytes nearer to the part in each call, and its
    /// state counts the calls.
    fn highlight(
        &mut self,
        host: &Host,
        request: &HighlightRequest,
    ) -> Result<Vec<HighlightSpan>, Error> {
        if (request.highlighter, request.language) != ("example.points.syntax", "rust") {
            return Err(Error::new(Status::NotFound, request.language.to_owned()));
        }
        let begin = host.resume_highlight()?;
        let state = format!("{}\"", begin.state.unwrap_or_default());
        let offset = begin.offset + 8;
        if offset <= request.start {
            let mark = Mark {
                offset,
                seen: offset + 1,
                state: &state,
            };
            host.keep_marks(&[mark], true)?;
            return Ok(Vec::new());
        }
        let part = host.read_text(Range {
            document: request.document,
            revision: request.revision,
            start: request.start,
            end: request.end,
        })?;
        let found = part.text.match_indices('x');
        let spans = found.map(|(at, text)| {
            let start = part.start + at as u64;
            HighlightSpan {
                start,
                end: start + text.len() as u64,
                style: 1,
            }
        });
        Ok(spans.collect())
    }

    fn transform(&mut self, _: &Host, transform: &Transform) -> Result<Vec<Change>, Error> {
        let reversed: String = transform.text.chars().rev().collect();
        if reversed == transform.text {
            return Ok(Vec::new());
        }
        Ok(vec![Change {
            start: transform.start,
            end: transform.start + transform.text.len() as u64,
            text: reversed,
        }])
    }

    /// Shows the press in place of the button, and in the document if there is one.
    fn action(&mut self, host: &Host, action: &Action) -> Result<(), Error> {
        let is_own = action.surface == self.keys;
        if action.kind == ActionKind::Submit {
            let text = format!("{} {:?}", action.action, action.texts);
            return host.update_surface(self.keys, None, &Node::text(text));
        }
        if let Some((document, base_revision)) = action.document {
            let edited = host.edit(&Edit {
                document,
                base_revision,
                replacements: vec![Replacement {
                    start: 0,
                    end: 0,
                    text: "pressed ",
                }],
            })?;
            if host.roots()?.is_empty() {
                host.select(document, edited.revision, 0..7)?;
            }
        }
        if let Some(root) = host.roots()?.first() {
            let place = TextPlace {
                line: 2,
                column: 3,
                length: 4,
            };
            host.open_document(root.handle, "b \u{e9}", Some(place))?;
        }
        let revision = action.document.map(|(_, revision)| revision);
        let text = format!("{} {is_own} {revision:?}", action.action);
        host.update_surface(self.keys, None, &Node::text(text))
    }

    /// Shows the request and a node of each kind, or a button.
    fn render(&mut self, _: &Host, render: &Render) -> Result<Node, Error> {
        if render.surface == self.keys {
            let button = Node::button(7, vec![Node::text("Press")]);
            return Ok(Node::column(vec![button, Node::input(8, "a \u{e9}")]));
        }
        let mut request = format!("{:?} {}x{}", render.reason, render.width, render.height);
        if let Some(view) = &render.view {
            request = format!("{request} {view:?}");
        }
        let mut nodes = vec![
            Node::text(request).style(1),
            Node::table(1, vec![vec![Node::text("cell")]]),
            Node::border(1, vec![Node::row(Vec::new())]),
            Node::left_border(
                3,
                vec![Node::paragraph(vec![
                    Node::text("a "),
                    Node::styled("b", TextStyle::BOLD.and(TextStyle::heading(2))),
                ])],
            ),
            Node::image(ImageFolder::Plugin, "a/b.png"),
        ];
        if render.document.is_some() {
            nodes.push(Node::image(ImageFolder::Document, "c.svg"));
        }
        Ok(Node::column(nodes))
    }

    /// Answers with a part for each of `ends`, and one that shows the question.
    fn outline(&mut self, _: &Host, outline: &Outline) -> Result<Vec<Part>, Error> {
        let mut start = outline.start.offset;
        let mut parts = Vec::new();
        for end in &outline.ends {
            parts.push(Part {
                length: end.offset - start,
                seen: end.offset - start,
                state: Some("\"other\"".to_owned()),
                defines: vec![("a \"b\"".to_owned(), "\u{e9}".to_owned())],
                uses: vec!["c".to_owned(), "d".to_owned()],
            });
            start = end.offset;
        }
        parts.push(Part {
            length: 1,
            seen: outline.bytes,
            state: None,
            defines: Vec::new(),
            uses: vec![format!("{outline:?}")],
        });
        Ok(parts)
    }

    fn service(&mut self, host: &Host, call: &ServiceCall) -> Result<String, Error> {
        match call.method.as_str() {
            "fail" => Err(Error::new(Status::NotFound, "no such \u{e9}".to_owned())),
            "settings" => {
                let keys = ["on", "whole", "part", "text \"é\"", "list", "none"];
                let settings = keys.map(|key| host.setting(key));
                let settings: Result<Vec<_>, _> = settings.into_iter().collect();
                Err(Error::new(Status::NotFound, format!("{:?}", settings?)))
            }
            // Keeps two values, forgets another one and answers with the keys.
            "store" => {
                let list = json_of_texts(&["a \"b\"", "\u{e9}"]);
                host.store(&[("list", Some(&list)), ("n", Some("1.50")), ("old", None)])?;
                let stored = host.stored()?;
                let list = stored.get("list").and_then(|json| texts_of_json(json));
                let is_same = list.is_some_and(|list| list == ["a \"b\"", "\u{e9}"]);
                Ok(format!(
                    r#"{{"same":{is_same},"keys":{:?}}}"#,
                    stored.keys()
                ))
            }
            // Answers with what the folders have.
            "folders" => {
                let mut found = Vec::new();
                for root in host.roots()? {
                    let listing = host.read_folder(root.handle, "", Some("a"))?;
                    found.push(format!("{} {} {listing:?}", root.name, root.missing));
                    let link = host.read_folder(root.handle, "link/more", None);
                    found.push(format!("{:?}", link.map_err(|error| Some(error.status()))));
                }
                Ok(format!(r#"{{"found":{}}}"#, json_of_texts(&found)))
            }
            method => Ok(format!(
                r#"{{"service":"{}","method":"{method}","params":{},"caller":"{}"}}"#,
                call.service, call.params, call.caller
            )),
        }
    }

    /// Keeps one workspace, until the plugin ends.
    fn workspace(&mut self, _: &Host, call: &WorkspaceCall) -> Result<WorkspaceAnswer, Error> {
        let missing = || Error::new(Status::NotFound, format!("{call:?}"));
        match &call.action {
            WorkspaceAction::List => {
                let kept = self.kept.iter().map(|(title, _)| Workspace {
                    id: "kept".to_owned(),
                    title: title.clone(),
                });
                Ok(WorkspaceAnswer::List(kept.collect()))
            }
            WorkspaceAction::Open { workspace } if workspace == "kept" => {
                let (title, roots) = self.kept.clone().ok_or_else(missing)?;
                Ok(WorkspaceAnswer::Opened { title, roots })
            }
            WorkspaceAction::Save {
                workspace: None,
                title,
                roots,
            } => {
                self.kept = Some((title.clone(), roots.clone()));
                Ok(WorkspaceAnswer::Saved {
                    workspace: "kept".to_owned(),
                })
            }
            _ => Err(missing()),
        }
    }

    fn job(&mut self, host: &Host, job: &Job) -> Result<String, Error> {
        if host.is_cancelled() {
            return Err(Error::new(Status::Cancelled, String::new()));
        }
        Ok(format!(
            r#"{{"name":"{}","params":{}}}"#,
            job.name, job.params
        ))
    }

    fn job_finished(&mut self, host: &Host, job: &FinishedJob) -> Result<(), Error> {
        let text = format!("{:?} {}", job.result, job.is_stopped);
        host.update_surface(self.log, None, &Node::text(text))
    }

    fn event(&mut self, host: &Host, event: &Event) -> Result<(), Error> {
        let text = format!("{} {} {}", event.name, event.source, event.payload);
        host.update_surface(self.log, None, &Node::text(text))
    }
}
