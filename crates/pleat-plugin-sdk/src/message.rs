//! The inputs of the invocations that the host writes as JSON
//! (`docs/abi/v1.md`, sections 11.5, 11.6 and 11.8).

use pleat_plugin_api::{Refusal as Error, Status};

use crate::json::Fields;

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
        let document = match fields.raw("document")? {
            "null" => None,
            _ => Some((fields.handle("document")?, fields.integer("revision")?)),
        };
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
