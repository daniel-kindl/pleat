//! The plugin host of the window, with the installed plugins (plan increments
//! 4c and 12b).

use gpui::{App, Context, Window};
use pleat_config::Settings;
use pleat_kernel::Buffer;
use pleat_plugins::{Diagnostic, PluginError, PluginHost, Problem};

use super::plugin_folder::{self, Installed};
use super::{Editor, Plugins, quarantine};
use crate::config::{Config, more};

impl Editor {
    /// Runs the command `id` of a plugin. When it fails, the status line says
    /// why, and it has changed nothing.
    pub fn run_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.run_in_host(id, PluginHost::run_command, window, cx);
    }

    /// Runs the text transform `id` of a plugin on the selection, likewise.
    pub(super) fn run_transform(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.run_in_host(id, PluginHost::run_transform, window, cx);
    }

    fn run_in_host(
        &mut self,
        id: &str,
        run: fn(&mut PluginHost, &str, &mut Buffer) -> Result<(), PluginError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_read_only(cx) {
            return;
        }
        let Some(mut host) = self.plugin_host("The plugin did not run", window, cx) else {
            return;
        };
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        let result = run(&mut host, id, &mut self.buffer);
        self.plugins = Some(host);
        let said = result.as_ref().err().map(ToString::to_string);
        let said = said.unwrap_or_default();
        let failure = self.after_plugins(known, revision, &said, window, cx);
        if result.is_err() {
            self.report(format!("{id} failed: {said}{failure}"), cx);
        } else if !failure.is_empty() {
            // An event after the command.
            self.report(format!("A plugin failed{failure}"), cx);
        }
    }

    /// Takes the host of the window. The caller puts it back. Without one, the
    /// status line says why, after `failure`.
    pub(super) fn plugin_host(
        &mut self,
        failure: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PluginHost> {
        if Plugins::now(cx) != Plugins::On {
            self.report(format!("{failure}: plugins are off"), cx);
            return None;
        }
        // What was wrong the first time may be repaired.
        self.start_plugins(window, cx);
        if self.plugins.is_none() {
            self.report(failure.to_owned(), cx);
        }
        self.plugins.take()
    }

    /// Reads the installed plugins and starts the eager ones, unless plugins
    /// are off or this window has them. The window goes on saying what is wrong
    /// with one.
    pub(super) fn start_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if Plugins::now(cx) != Plugins::On || self.plugins.is_some() {
            return;
        }
        let quarantine = match quarantine::shared(cx) {
            Ok(quarantine) => quarantine,
            Err(error) => {
                self.plugin_notice = Some(error);
                cx.notify();
                return;
            }
        };
        plugin_folder::read_once(cx);
        let Installed {
            mut host,
            unreadable: mut problems,
            missing,
        } = plugin_folder::installed(cx.global(), &Config::settings(cx), &quarantine);
        host.set_values(|id| Config::plugin_values(id, cx));
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        if self.read_only.is_some() {
            // An event must not edit this text, so they get another one.
            host.start(&mut Buffer::new());
            host.close_document();
        } else {
            host.start(&mut self.buffer);
        }
        problems.extend(host.diagnostics().iter().map(ToString::to_string));
        // Last: a problem above may be why.
        problems.extend(missing);
        self.plugins = Some(host);
        for problem in &problems {
            eprintln!("pleat: {problem}");
        }
        let said = problems.first().map(|first| {
            let more = more(problems.len());
            format!("Warning: {first}{more}")
        });
        let state = self.after_plugins(known, revision, said.as_deref().unwrap_or(""), window, cx);
        self.plugin_notice = said.map(|said| said + &state);
        cx.notify();
    }

    /// Follows a changed configuration: grants hold from the next call, and a
    /// disabled plugin stops. The rest waits for a restart.
    pub(super) fn configure_plugins(
        &mut self,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut host) = self.plugins.take() else {
            return;
        };
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        // As in `start_plugins`: no plugin knows a read-only text.
        let mut other = Buffer::new();
        let buffer = if self.read_only.is_some() {
            &mut other
        } else {
            &mut self.buffer
        };
        // First: a plugin that stops may read them.
        host.set_values(|id| Config::plugin_values(id, cx));
        host.configure(|id| settings.plugins.get(id), buffer);
        for diagnostic in &host.diagnostics()[known..] {
            eprintln!("pleat: {diagnostic}");
        }
        self.plugins = Some(host);
        let failure = self.after_plugins(known, revision, "", window, cx);
        if !failure.is_empty() {
            self.report(format!("A plugin failed{failure}"), cx);
        }
    }

    /// Follows a call of the host, which had `known` diagnostics before it,
    /// when the text had `revision`: the text and the panel are up to date,
    /// and a newly disabled plugin is kept so. Returns what a message about
    /// a failure adds to what it has `said`.
    pub(super) fn after_plugins(
        &mut self,
        known: usize,
        revision: u64,
        said: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let new = self
            .plugins
            .as_ref()
            .map_or(&[][..], |host| &host.diagnostics()[known..]);
        let state = plugin_state(new, said);
        // Also after a call that failed: an event may have edited the text.
        if self.buffer.revision() != revision {
            self.text_changed(window, cx);
        }
        self.sync_panel(window, cx);
        self.sync_proposals(cx);
        self.offer_themes(cx);
        let unsaved = quarantine::save(cx)
            .err()
            .map_or_else(String::new, |error| {
                format!(". Pleat cannot keep it disabled after a restart: {error}")
            });
        format!("{state}{unsaved}")
    }

    /// Says which themes the plugins of the window have now.
    fn offer_themes(&self, cx: &mut Context<Self>) {
        let themes = self.plugins.as_ref().map_or_default(PluginHost::themes);
        crate::theme::offer(cx.entity_id(), &themes, cx);
    }

    /// Tells the plugins to stop when the window closes or the app quits.
    /// The recovery session is closed from its own hooks, whatever a plugin
    /// does. Fuel ends a WASM plugin that does not return.
    pub(super) fn stop_plugins_at_the_end(cx: &Context<Self>) {
        let window = cx.entity_id();
        cx.on_release(move |editor, cx| {
            editor.stop_plugins(cx);
            crate::theme::offer(window, &[], cx);
        })
        .detach();
        cx.on_app_quit(|editor, cx| {
            editor.stop_plugins(cx);
            std::future::ready(())
        })
        .detach();
    }

    fn stop_plugins(&mut self, cx: &App) {
        let Some(mut host) = self.plugins.take() else {
            return;
        };
        let known = host.diagnostics().len();
        host.stop();
        // No window is left to show them.
        for diagnostic in &host.diagnostics()[known..] {
            eprintln!("pleat: {diagnostic}");
        }
        if let Err(error) = quarantine::save(cx) {
            eprintln!("pleat: {error}");
        }
    }
}

/// What a message about a failure adds when a plugin does not run any more, as
/// the `new` diagnostics say, but not what it has `said` already.
fn plugin_state(new: &[Diagnostic], said: &str) -> String {
    let mut problems = new.iter().map(|diagnostic| &diagnostic.problem);
    if problems.clone().any(|p| *p == Problem::Quarantined) {
        let disabled = said.contains(&Problem::Quarantined.to_string());
        let state = if disabled { "" } else { ". It is now disabled" };
        return state.to_owned();
    }
    let restart = problems.find_map(|problem| match problem {
        Problem::Restart(error) => Some((problem.to_string(), error.to_string())),
        _ => None,
    });
    match restart {
        Some((problem, _)) if said.contains(&problem) => String::new(),
        Some((_, error)) if said.contains(&error) => ". It did not start again".to_owned(),
        Some((_, error)) => format!(". It did not start again: {error}"),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use pleat_plugins::{Diagnostic, PluginError, Problem};

    use super::plugin_state;

    #[test]
    fn a_failure_says_that_the_plugin_does_not_run_any_more() {
        let new = |problem| Diagnostic {
            plugin: "example.upper".to_owned(),
            problem,
        };
        let trap = || PluginError::Trap("reason".to_owned());
        let restart = new(Problem::Restart(trap()));
        assert_eq!(plugin_state(&[], ""), "");
        // The message has this one.
        assert_eq!(plugin_state(&[new(Problem::Start(trap()))], ""), "");
        assert_eq!(
            plugin_state(&[new(Problem::Quarantined), restart.clone()], "a"),
            ". It is now disabled"
        );
        let said = PluginError::Quarantined.to_string();
        assert_eq!(
            plugin_state(&[restart.clone(), new(Problem::Quarantined)], &said),
            ""
        );
        // No reason twice.
        let restart = [restart];
        let reason = trap().to_string();
        assert_eq!(
            plugin_state(&restart, "a"),
            format!(". It did not start again: {reason}")
        );
        assert_eq!(plugin_state(&restart, &reason), ". It did not start again");
        assert_eq!(plugin_state(&restart, &restart[0].problem.to_string()), "");
    }
}
