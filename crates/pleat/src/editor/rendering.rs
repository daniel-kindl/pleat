//! What a plugin was asked to render beside the user, and how that went: a
//! view of the document (plan increment 12l), a panel or a custom surface
//! (12m).

use gpui::SharedString;
use pleat_plugins::{PluginError, RenderReason, ViewMode};

/// The document and the revision of a text, as [`super::Editor::content_key`].
pub(super) type TextKey = (u64, u64);

/// What to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Asked {
    /// None for a surface that does not show the document.
    pub text: Option<TextKey>,
    pub size: (u32, u32),
    /// None for a panel or a surface.
    pub mode: Option<ViewMode>,
}

/// See the module.
#[derive(Debug, Default)]
pub(super) struct Rendering {
    /// What the plugin was asked for last.
    asked: Option<Asked>,
    /// It was cancelled, or its plugin stopped later, so it is asked again.
    is_lost: bool,
    /// The plugin has not answered yet.
    is_running: bool,
    /// The plugin runs something else.
    waits: bool,
    /// Why the last render failed.
    pub problem: Option<SharedString>,
}

impl Rendering {
    /// Why the plugin is asked again, if it is, when the window needs `now`.
    pub fn reason(&self, now: Asked) -> Option<RenderReason> {
        match self.asked {
            _ if self.waits => None,
            None => Some(RenderReason::Open),
            Some(asked) if self.is_lost && asked == now => Some(RenderReason::Update),
            Some(asked) if asked.text != now.text => Some(RenderReason::Document),
            Some(asked) if asked != now => Some(RenderReason::Resize),
            Some(_) => None,
        }
    }

    /// Forgets what was asked: another plugin or a new view answers. What was
    /// wrong stays until it does.
    pub fn start_anew(&mut self) {
        *self = Self {
            problem: self.problem.take(),
            ..Self::default()
        };
    }

    /// Whether it waits until the plugin is free.
    pub const fn waits(&self) -> bool {
        self.waits
    }

    pub const fn is_running(&self) -> bool {
        self.is_running
    }

    /// The plugin does not know what it showed any more.
    pub const fn lose(&mut self) {
        self.is_lost = true;
    }

    /// The host was asked for `now`. Returns why nothing renders, unless the
    /// plugin is only busy: what runs ends with a `JobEnded`.
    pub fn begin(&mut self, now: Asked, started: Result<(), PluginError>) -> Option<PluginError> {
        if started == Err(PluginError::Busy) {
            self.waits = true;
            return None;
        }
        self.asked = Some(now);
        self.is_lost = false;
        self.is_running = started.is_ok();
        started.err()
    }

    /// Something of a plugin ended. Says whether this waited for it.
    pub const fn go_on(&mut self) -> bool {
        std::mem::replace(&mut self.waits, false)
    }

    /// The render ended with `result`, as [`pleat_plugins::Rendered`] has it.
    /// Returns why it failed.
    pub fn end<'a>(
        &mut self,
        result: Option<&'a Result<(), PluginError>>,
    ) -> Option<&'a PluginError> {
        self.is_running = false;
        match result {
            None => self.is_lost = true,
            Some(Ok(())) => self.problem = None,
            Some(Err(error)) => return Some(error),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use pleat_plugins::{PluginError, RenderReason, ViewMode};

    use super::{Asked, Rendering};

    const ASKED: Asked = Asked {
        text: Some((1, 0)),
        size: (300, 200),
        mode: Some(ViewMode::Split),
    };

    fn asked() -> Rendering {
        let mut rendering = Rendering::default();
        assert_eq!(rendering.reason(ASKED), Some(RenderReason::Open));
        assert_eq!(rendering.begin(ASKED, Ok(())), None);
        rendering
    }

    #[test]
    fn a_plugin_is_asked_for_each_text_size_and_mode_once() {
        let mut rendering = asked();
        assert_eq!(rendering.reason(ASKED), None);
        let edited = Asked {
            text: Some((1, 1)),
            size: (400, 200),
            ..ASKED
        };
        let wider = Asked {
            size: (400, 200),
            ..ASKED
        };
        // The same renderer in the other mode hears of it.
        let preview = Asked {
            mode: Some(ViewMode::Preview),
            ..ASKED
        };
        assert_eq!(rendering.reason(wider), Some(RenderReason::Resize));
        assert_eq!(rendering.reason(preview), Some(RenderReason::Resize));
        rendering.lose();
        assert_eq!(rendering.reason(ASKED), Some(RenderReason::Update));
        assert_eq!(rendering.reason(edited), Some(RenderReason::Document));
    }

    #[test]
    fn a_cancelled_render_is_asked_again_and_a_failed_one_is_not() {
        let mut rendering = asked();
        assert_eq!(rendering.end(None), None);
        assert_eq!(rendering.reason(ASKED), Some(RenderReason::Update));

        let mut rendering = asked();
        let failed = Err(PluginError::Quarantined);
        let error = rendering.end(Some(&failed));
        assert_eq!(error, Some(&PluginError::Quarantined));
        assert_eq!(rendering.reason(ASKED), None);

        let mut rendering = Rendering::default();
        let error = rendering.begin(ASKED, failed);
        assert_eq!(error, Some(PluginError::Quarantined));
        assert_eq!(rendering.reason(ASKED), None);
    }

    #[test]
    fn a_busy_plugin_is_asked_when_something_ends() {
        let mut rendering = Rendering::default();
        assert!(!rendering.go_on());
        let busy = Err(PluginError::Busy);
        assert_eq!(rendering.begin(ASKED, busy), None);
        assert_eq!(rendering.reason(ASKED), None);
        assert!(rendering.go_on());
        assert_eq!(rendering.reason(ASKED), Some(RenderReason::Open));
    }
}
