//! The inputs of the invocations that the host writes as JSON
//! (`docs/abi/v1.md`, sections 11.5 to 11.9), and the outputs that the plugin writes so.

use std::collections::BTreeMap;

use pleat_plugin_api::{Refusal as Error, Status};

use crate::json::{Fields, string, strings};

/// An event that the plugin subscribed to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Its name.
    pub name: String,
    /// The JSON object that the publisher sent, as it was written.
    pub payload: String,
    /// The identifier of the plugin that published it, or `pleat`.
    pub source: String,
}

impl Event {
    pub(crate) fn read(json: &[u8]) -> Result<Self, Error> {
        let fields = Fields::read(json)?;
        Ok(Self {
            name: fields.string("event")?,
            payload: fields.raw("payload")?.to_owned(),
            source: fields.string("source")?,
        })
    }
}

/// A job that the plugin spawned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// Its handle, which [`Host::spawn_job`](crate::Host::spawn_job) returned.
    pub job: u64,
    /// Its name.
    pub name: String,
    /// The JSON object that it was spawned with, as it was written.
    pub params: String,
}

impl Job {
    pub(crate) fn read(json: &[u8]) -> Result<Self, Error> {
        let fields = Fields::read(json)?;
        Ok(Self {
            job: fields.handle("job")?,
            name: fields.string("name")?,
            params: fields.raw("params")?.to_owned(),
        })
    }
}

/// How a job of the plugin ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedJob {
    /// The job's handle.
    pub job: u64,
    /// The JSON object that it answered with, or why there is none:
    /// [`Status::Cancelled`], [`Status::StaleRevision`] if it changed a text
    /// that has another revision now, or another status.
    pub result: Result<String, Status>,
    /// Whether the user stopped it, so the plugin does not begin it again. Pleat
    /// also cancels a job to run another call of the plugin.
    pub is_stopped: bool,
}

impl FinishedJob {
    /// The event that says so.
    const EVENT: &str = "pleat.job.finished";

    /// What the event says, if it is that one.
    pub(crate) fn of(event: &Event) -> Result<Option<Self>, Error> {
        if event.name != Self::EVENT {
            return Ok(None);
        }
        let fields = Fields::read(event.payload.as_bytes())?;
        let status = fields.raw("status")?;
        let status = status
            .parse()
            .map_err(|_| Error::new(Status::BadJson, "the status is no integer".to_owned()))?;
        let result = if status == 0 {
            Ok(fields.raw("output")?.to_owned())
        } else {
            Err(Status::from_code(status).unwrap_or(Status::PluginFailed))
        };
        Ok(Some(Self {
            job: fields.handle("job")?,
            result,
            is_stopped: fields.has("stopped") && fields.raw("stopped")? == "true",
        }))
    }
}

/// A call of a service that the plugin registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceCall {
    /// The service's identifier.
    pub service: String,
    /// The method.
    pub method: String,
    /// The JSON object that the caller sent, as it was written.
    pub params: String,
    /// The identifier of the plugin that calls.
    pub caller: String,
}

impl ServiceCall {
    pub(crate) fn read(json: &[u8]) -> Result<Self, Error> {
        let fields = Fields::read(json)?;
        Ok(Self {
            service: fields.string("service")?,
            method: fields.string("method")?,
            params: fields.raw("params")?.to_owned(),
            caller: fields.string("caller")?,
        })
    }
}

/// A request to draw a panel, a surface or a view of a renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Render {
    /// Its handle, which registering it returned. A view gets its handle here,
    /// with the reason [`Reason::Open`].
    pub surface: u64,
    /// Why Pleat asks.
    pub reason: Reason,
    /// Its width in logical pixels.
    pub width: u64,
    /// Its height in logical pixels.
    pub height: u64,
    /// The handle and the revision of the document to draw; none unless the
    /// surface is bound to one.
    pub document: Option<(u64, u64)>,
    /// What the view of a renderer shows; none for a panel or a surface.
    pub view: Option<RenderView>,
}

/// What a view of a renderer shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderView {
    /// The renderer's identifier.
    pub renderer: String,
    /// The mode of the view.
    pub mode: Mode,
    /// The language of the document.
    pub language: String,
}

/// How a renderer shows a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// In place of its text.
    Preview,
    /// Beside its text.
    Split,
}

impl Mode {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Preview => "preview",
            Self::Split => "split",
        }
    }
}

/// Why Pleat asks for a new tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// The surface opens.
    Open,
    /// It has a new size.
    Resize,
    /// Pleat wants to show the newest state.
    Update,
    /// Its document has a new revision.
    Document,
}

impl Render {
    pub(crate) fn read(json: &[u8]) -> Result<Self, Error> {
        let fields = Fields::read(json)?;
        let reason = match fields.string("reason")?.as_str() {
            "open" => Reason::Open,
            "resize" => Reason::Resize,
            "update" => Reason::Update,
            "document" => Reason::Document,
            other => {
                return Err(Error::new(
                    Status::Unsupported,
                    format!("the SDK does not know the reason {other:?} to render"),
                ));
            }
        };
        let document = document(&fields)?;
        let view = if fields.has("renderer") {
            let name = fields.string("mode")?;
            let mut modes = [Mode::Preview, Mode::Split].into_iter();
            let mode = modes.find(|mode| mode.name() == name).ok_or_else(|| {
                Error::new(
                    Status::Unsupported,
                    format!("the SDK does not know the mode {name:?} of a view"),
                )
            })?;
            Some(RenderView {
                renderer: fields.string("renderer")?,
                mode,
                language: fields.string("language")?,
            })
        } else {
            None
        };
        Ok(Self {
            view,
            surface: fields.handle("surface")?,
            reason,
            width: fields.integer("width")?,
            height: fields.integer("height")?,
            document,
        })
    }
}

/// What the user did in a panel of the plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// The panel's handle, which registering it returned.
    pub surface: u64,
    /// What the user did.
    pub kind: ActionKind,
    /// The number of the button or the input line.
    pub action: u16,
    /// The text of each input line of the panel, by its number.
    pub texts: BTreeMap<u16, String>,
    /// The handle and the revision of the active document, if there is one that
    /// can change.
    pub document: Option<(u64, u64)>,
}

/// What the user did in a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActionKind {
    /// Pressed a button.
    Press,
    /// Pressed Enter in an input line.
    Submit,
}

impl Action {
    pub(crate) fn read(json: &[u8]) -> Result<Self, Error> {
        let fields = Fields::read(json)?;
        let kind = match &*fields.string("kind")? {
            "press" => ActionKind::Press,
            "submit" => ActionKind::Submit,
            kind => {
                return Err(Error::new(
                    Status::Unsupported,
                    format!("the SDK does not know the kind {kind:?} of an action"),
                ));
            }
        };
        let no_number = || Error::new(Status::BadJson, "the action has no number".to_owned());
        let action = u16::try_from(fields.integer("action")?).map_err(|_| no_number())?;
        let texts = Fields::read(fields.raw("texts")?.as_bytes())?;
        let texts = texts.strings_by_key()?.into_iter().map(|(key, text)| {
            let line = key.parse().map_err(|_| no_number())?;
            Ok((line, text))
        });
        Ok(Self {
            surface: fields.handle("surface")?,
            kind,
            action,
            texts: texts.collect::<Result<_, Error>>()?,
            document: document(&fields)?,
        })
    }
}

/// The document of a message, with its revision.
fn document(fields: &Fields<'_>) -> Result<Option<(u64, u64)>, Error> {
    Ok(match fields.raw("document")? {
        "null" => None,
        _ => Some((fields.handle("document")?, fields.integer("revision")?)),
    })
}

/// A call of a workspace provider that the plugin registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceCall {
    /// The provider's identifier.
    pub provider: String,
    /// What Pleat asks of it.
    pub action: WorkspaceAction,
}

/// What Pleat asks of a workspace provider.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WorkspaceAction {
    /// Which workspaces there are; the answer is [`WorkspaceAnswer::List`].
    List,
    /// What a workspace has; the answer is [`WorkspaceAnswer::Opened`].
    Open {
        /// Its identifier.
        workspace: String,
    },
    /// To keep a workspace; the answer is [`WorkspaceAnswer::Saved`].
    Save {
        /// The identifier of the one to change; none for a new one.
        workspace: Option<String>,
        /// Its title.
        title: String,
        /// The absolute paths of its directories.
        roots: Vec<String>,
    },
}

/// The answer of a workspace provider. Pleat refuses one that does not belong
/// to the action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceAnswer {
    /// All workspaces, at most 4,096.
    List(Vec<Workspace>),
    /// What a workspace has.
    Opened {
        /// Its title.
        title: String,
        /// The absolute paths of its directories, at most 256. The user has
        /// to confirm each one, and none gives the plugin access.
        roots: Vec<String>,
    },
    /// A workspace is kept.
    Saved {
        /// Its identifier, the same one if Pleat named one.
        workspace: String,
    },
}

/// A workspace in a [`WorkspaceAnswer::List`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    /// The provider's own name for it, 1 to 128 bytes without U+0000, which no
    /// other one in the list has.
    pub id: String,
    /// What the user sees.
    pub title: String,
}

impl WorkspaceCall {
    pub(crate) fn read(json: &[u8]) -> Result<Self, Error> {
        let fields = Fields::read(json)?;
        let action = match fields.string("action")?.as_str() {
            "list" => WorkspaceAction::List,
            "open" => WorkspaceAction::Open {
                workspace: fields.string("workspace")?,
            },
            "save" => WorkspaceAction::Save {
                workspace: match fields.raw("workspace")? {
                    "null" => None,
                    _ => Some(fields.string("workspace")?),
                },
                title: fields.string("title")?,
                roots: fields.strings("roots")?,
            },
            other => {
                return Err(Error::new(
                    Status::Unsupported,
                    format!("the SDK does not know the action {other:?} of a workspace"),
                ));
            }
        };
        Ok(Self {
            provider: fields.string("provider")?,
            action,
        })
    }
}

impl WorkspaceAnswer {
    pub(crate) fn write(&self) -> String {
        match self {
            Self::List(workspaces) => {
                let items = workspaces.iter().map(|Workspace { id, title }| {
                    format!(r#"{{"id":{},"title":{}}}"#, string(id), string(title))
                });
                let items: Vec<_> = items.collect();
                format!(r#"{{"workspaces":[{}]}}"#, items.join(","))
            }
            Self::Opened { title, roots } => {
                let roots: Vec<_> = roots.iter().map(String::as_str).collect();
                let (title, roots) = (string(title), strings(&roots));
                format!(r#"{{"title":{title},"roots":{roots}}}"#)
            }
            Self::Saved { workspace } => format!(r#"{{"workspace":{}}}"#, string(workspace)),
        }
    }
}

#[cfg(test)]
mod tests {
    use pleat_fixtures::Damage;

    use super::*;

    #[test]
    fn an_action_that_the_sdk_does_not_know_is_unsupported() {
        let read = |action: &str| {
            let json = format!(r#"{{"provider":"example.a.b","action":"{action}"}}"#);
            WorkspaceCall::read(json.as_bytes())
        };
        let list = WorkspaceCall {
            provider: "example.a.b".to_owned(),
            action: WorkspaceAction::List,
        };
        assert_eq!(read("list"), Ok(list));
        let error = read("remove").err().map(|error| error.status());
        assert_eq!(error, Some(Status::Unsupported));
    }

    #[test]
    fn the_end_of_a_job_is_its_output_or_a_status() {
        let read = |name: &str, status: &str| {
            let payload = format!(r#"{{"job":"00000000000000ff",{status},"output":{{"n":1}}}}"#);
            FinishedJob::of(&Event {
                name: name.to_owned(),
                payload,
                source: "pleat".to_owned(),
            })
        };
        let name = "pleat.job.finished";
        for (status, result) in [
            (r#""status":0"#, Ok(r#"{"n":1}"#.to_owned())),
            (r#""status":-12"#, Err(Status::Cancelled)),
            (r#""stopped":true,"status":-12"#, Err(Status::Cancelled)),
            (r#""status":-9999"#, Err(Status::PluginFailed)),
        ] {
            let job = FinishedJob {
                job: 255,
                result,
                is_stopped: status.contains("stopped"),
            };
            assert_eq!(read(name, status), Ok(Some(job)));
        }
        assert_eq!(read("example.other.event", r#""status":0"#), Ok(None));
        let error = read(name, r#""status":"""#)
            .err()
            .map(|error| error.status());
        assert_eq!(error, Some(Status::BadJson));
    }

    #[test]
    fn an_action_names_its_node_and_has_the_texts() {
        let read = |kind: &str, action: &str, document: &str| {
            let json = format!(
                r#"{{"surface":"0000000100000005","action":{action},"kind":"{kind}","document":{document},"revision":7,"texts":{{"1":"a\n","65535":""}}}}"#
            );
            Action::read(json.as_bytes())
        };
        let action = Action {
            surface: 0x0000_0001_0000_0005,
            kind: ActionKind::Press,
            action: u16::MAX,
            texts: BTreeMap::from([(1, "a\n".to_owned()), (u16::MAX, String::new())]),
            document: Some((255, 7)),
        };
        let read_one = read("press", "65535", "\"00000000000000ff\"");
        assert_eq!(read_one, Ok(action.clone()));
        let unbound = Action {
            document: None,
            ..action
        };
        assert_eq!(read("press", "65535", "null"), Ok(unbound.clone()));
        let submitted = Action {
            kind: ActionKind::Submit,
            ..unbound
        };
        assert_eq!(read("submit", "65535", "null"), Ok(submitted));
        for (kind, number, status) in [
            ("drop", "1", Status::Unsupported),
            ("press", "65536", Status::BadJson),
        ] {
            let error = read(kind, number, "null").err();
            assert_eq!(error.map(|error| error.status()), Some(status));
        }
    }

    #[test]
    fn a_render_request_names_each_reason() {
        let read = |reason: &str, document: &str| {
            let json = format!(
                r#"{{"surface":"0000000100000005","reason":"{reason}","width":3,"height":4,"document":{document},"revision":7}}"#
            );
            Render::read(json.as_bytes())
        };
        for (name, reason) in [
            ("open", Reason::Open),
            ("resize", Reason::Resize),
            ("update", Reason::Update),
            ("document", Reason::Document),
        ] {
            let render = Render {
                surface: 0x0000_0001_0000_0005,
                reason,
                width: 3,
                height: 4,
                document: Some((255, 7)),
                view: None,
            };
            assert_eq!(read(name, "\"00000000000000ff\""), Ok(render.clone()));
            let unbound = Render {
                document: None,
                ..render
            };
            assert_eq!(read(name, "null"), Ok(unbound));
        }
        let error = read("other", "null").err().map(|error| error.status());
        assert_eq!(error, Some(Status::Unsupported));
    }

    #[test]
    fn a_render_request_for_a_view_names_its_renderer() {
        let read = |mode: &str| {
            let json = format!(
                r#"{{"surface":"0000000100000005","reason":"open","width":3,"height":4,"document":"00000000000000ff","revision":7,"renderer":"example.md.view","mode":"{mode}","language":"markdown"}}"#
            );
            Render::read(json.as_bytes()).map(|render| render.view)
        };
        for (name, mode) in [("preview", Mode::Preview), ("split", Mode::Split)] {
            let view = RenderView {
                renderer: "example.md.view".to_owned(),
                mode,
                language: "markdown".to_owned(),
            };
            assert_eq!(read(name), Ok(Some(view)));
        }
        let error = read("source").err().map(|error| error.status());
        assert_eq!(error, Some(Status::Unsupported));
    }

    /// AC-044: a damaged copy of `source` is refused, or `write` gives a
    /// message that reads back as the same value.
    fn check<T: PartialEq + std::fmt::Debug>(
        source: &str,
        read: impl Fn(&[u8]) -> Result<T, Error>,
        write: impl Fn(&T) -> String,
    ) {
        let parts = [
            "{", "}", "[", "]", "\"", ":", ",", "\\", "\\u0000", "\\ud800", "null", "true", "-1",
            "0", "65536", "\n", "\0", "\u{e9}",
        ];
        assert!(read(source.as_bytes()).is_ok(), "{source}");
        let mut taken = 0;
        for seed in 0..20_000 {
            let mut damage = Damage::new(seed, &parts);
            let message = if seed % 2 == 0 {
                damage.text(source).into_bytes()
            } else {
                damage.bytes(source.as_bytes())
            };
            let Ok(value) = read(&message) else {
                continue;
            };
            taken += 1;
            let written = write(&value);
            assert_eq!(
                read(written.as_bytes()),
                Ok(value),
                "seed {seed}: {written}"
            );
        }
        assert!(taken > 200, "{source}: {taken} taken");
    }

    /// The members `document` and `revision` of a message.
    fn document_members(document: Option<(u64, u64)>) -> String {
        document.map_or_else(
            || r#""document":null"#.to_owned(),
            |(handle, revision)| format!(r#""document":"{handle:016x}","revision":{revision}"#),
        )
    }

    #[test]
    fn a_damaged_event_or_job_is_refused_or_reads_back() {
        check(
            r#"{"event":"example.a.b","payload":{"n":[1,"}"]},"source":"example.a"}"#,
            Event::read,
            |event| {
                let (name, source) = (string(&event.name), string(&event.source));
                let payload = &event.payload;
                format!(r#"{{"event":{name},"payload":{payload},"source":{source}}}"#)
            },
        );
        check(
            r#"{"job":"00000001000000ff","name":"count","params":{"n":[1,"}"]}}"#,
            Job::read,
            |Job { job, name, params }| {
                let name = string(name);
                format!(r#"{{"job":"{job:016x}","name":{name},"params":{params}}}"#)
            },
        );
        let finished = |payload: &[u8]| {
            // An event has text only.
            let payload = String::from_utf8_lossy(payload).into_owned();
            FinishedJob::of(&Event {
                name: FinishedJob::EVENT.to_owned(),
                payload,
                source: "pleat".to_owned(),
            })
        };
        let write = |finished: &Option<FinishedJob>| {
            let Some(finished) = finished else {
                return String::new();
            };
            let (status, output) = match &finished.result {
                Ok(output) => (0, output.as_str()),
                Err(status) => (status.code(), "null"),
            };
            let (job, stopped) = (finished.job, finished.is_stopped);
            format!(
                r#"{{"job":"{job:016x}","status":{status},"stopped":{stopped},"output":{output}}}"#
            )
        };
        for status in [r#""status":0"#, r#""status":-12,"stopped":true"#] {
            let source = format!(r#"{{"job":"00000001000000ff",{status},"output":{{"n":1}}}}"#);
            check(&source, finished, write);
        }
    }

    #[test]
    fn a_damaged_call_is_refused_or_reads_back() {
        check(
            r#"{"service":"example.a.b","method":"count","params":{"n":[1,"}"]},"caller":"example.c"}"#,
            ServiceCall::read,
            |call| {
                let [service, method, caller] =
                    [&call.service, &call.method, &call.caller].map(|text| string(text));
                let params = &call.params;
                format!(
                    r#"{{"service":{service},"method":{method},"params":{params},"caller":{caller}}}"#
                )
            },
        );
        let write = |call: &WorkspaceCall| {
            let action = match &call.action {
                WorkspaceAction::List => r#""action":"list""#.to_owned(),
                WorkspaceAction::Open { workspace } => {
                    format!(r#""action":"open","workspace":{}"#, string(workspace))
                }
                WorkspaceAction::Save {
                    workspace,
                    title,
                    roots,
                } => {
                    let workspace = workspace.as_deref().map_or("null".to_owned(), string);
                    let roots: Vec<_> = roots.iter().map(String::as_str).collect();
                    let (title, roots) = (string(title), strings(&roots));
                    format!(
                        r#""action":"save","workspace":{workspace},"title":{title},"roots":{roots}"#
                    )
                }
            };
            format!(r#"{{"provider":{},{action}}}"#, string(&call.provider))
        };
        for action in [
            r#""list""#,
            r#""open","workspace":"a""#,
            r#""save","workspace":null,"title":"A","roots":["/a","/\u00e9"]"#,
            r#""save","workspace":"a","title":"A","roots":[]"#,
        ] {
            let source = format!(r#"{{"provider":"example.a.b","action":{action}}}"#);
            check(&source, WorkspaceCall::read, write);
        }
    }

    #[test]
    fn a_damaged_request_to_draw_is_refused_or_reads_back() {
        let write = |render: &Render| {
            let reason = match render.reason {
                Reason::Open => "open",
                Reason::Resize => "resize",
                Reason::Update => "update",
                Reason::Document => "document",
            };
            let view = render.view.as_ref().map_or_else(String::new, |view| {
                let (renderer, language) = (string(&view.renderer), string(&view.language));
                let mode = view.mode.name();
                format!(r#","renderer":{renderer},"mode":"{mode}","language":{language}"#)
            });
            let (surface, width, height) = (render.surface, render.width, render.height);
            let document = document_members(render.document);
            format!(
                r#"{{"surface":"{surface:016x}","reason":"{reason}","width":{width},"height":{height},{document}{view}}}"#
            )
        };
        let view = r#","renderer":"example.a.b","mode":"split","language":"markdown""#;
        for (document, view) in [("null", ""), (r#""0000000100000005""#, view)] {
            let source = format!(
                r#"{{"surface":"0000000100000006","reason":"open","width":300,"height":200,"document":{document},"revision":7{view}}}"#
            );
            check(&source, Render::read, write);
        }
    }

    #[test]
    fn a_damaged_action_is_refused_or_reads_back() {
        check(
            r#"{"surface":"0000000100000005","action":2,"kind":"submit","document":"0000000100000006","revision":7,"texts":{"1":"a\n","65535":"","12":"\u00e9"}}"#,
            Action::read,
            |action| {
                let kind = match action.kind {
                    ActionKind::Press => "press",
                    ActionKind::Submit => "submit",
                };
                let texts = action.texts.iter();
                let texts = texts.map(|(line, text)| format!(r#""{line}":{}"#, string(text)));
                let texts = texts.collect::<Vec<_>>().join(",");
                let (surface, number) = (action.surface, action.action);
                let document = document_members(action.document);
                format!(
                    r#"{{"surface":"{surface:016x}","action":{number},"kind":"{kind}",{document},"texts":{{{texts}}}}}"#
                )
            },
        );
    }
}
