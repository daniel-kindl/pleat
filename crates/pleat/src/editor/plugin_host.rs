//! The plugin host of the window, with the installed plugins (plan increments
//! 4c and 12b).

use gpui::{Context, Window};
use pleat_config::Settings;
use pleat_kernel::Buffer;
use pleat_plugins::{Diagnostic, Highlighted, PluginError, PluginHost, Problem, Showing};

use super::plugin_folder::{self, Installed};
use super::window_tools::FileOpened;
use super::{Editor, Plugins, quarantine};
use crate::config::{Config, more};
use crate::log;
use crate::plugin_data;
use crate::strings;

impl Editor {
    /// Runs the command `id` of a plugin. When it fails, the status line says
    /// why, and it has changed nothing.
    pub fn run_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        self.run_in_host(id, PluginHost::run_command, window, cx);
    }

    /// Runs the text transform `id` of a plugin on the selection, likewise.
    pub(super) fn run_transform(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        self.run_in_host(id, PluginHost::run_transform, window, cx);
    }

    /// Runs the part `id` of a plugin, on an empty text instead of a read-only one.
    pub(super) fn run_in_host(
        &mut self,
        id: &str,
        run: impl FnOnce(&mut PluginHost, &str, &mut Buffer) -> Result<(), PluginError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut host) = self.plugin_host(strings::PLUGIN_DID_NOT_RUN, window, cx) else {
            return;
        };
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        let mut other = Buffer::new();
        let buffer = if self.is_read_only() {
            &mut other
        } else {
            &mut self.buffer
        };
        let result = run(&mut host, id, buffer);
        if let Err(error) = &result {
            log::command_failed(host.plugin_of(id).unwrap_or("unknown"), error);
        }
        let range = match host.take_showing() {
            Some(Showing::File(opening)) => {
                self.tools.update(cx, |tools, cx| {
                    tools.opening = Some(opening);
                    cx.emit(FileOpened);
                });
                None
            }
            Some(Showing::Range(range)) => Some(range),
            None => None,
        };
        self.put_host(host, cx);
        let said = result.as_ref().err().map(ToString::to_string);
        let said = said.unwrap_or_default();
        let failure = self.after_plugins(known, revision, &said, window, cx);
        if let Some(range) = range {
            self.select_range(range, window, cx);
            window.focus(&self.focus_handle, cx);
        }
        if result.is_err() {
            self.report(
                strings::command_failed(&id, &format!("{said}{failure}")),
                cx,
            );
        } else if !failure.is_empty() {
            // An event after the command.
            self.report(strings::a_plugin_failed(&failure), cx);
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
            self.report(strings::plugins_are_off(&failure), cx);
            return None;
        }
        // What was wrong the first time may be repaired.
        self.start_plugins(window, cx);
        let host = self.take_host(cx);
        if host.is_none() {
            self.report(failure.to_owned(), cx);
        }
        host
    }

    fn take_host(&self, cx: &mut Context<Self>) -> Option<PluginHost> {
        self.tools.update(cx, |tools, _| tools.plugins.take())
    }

    /// Gives back what [`Self::plugin_host`] took.
    pub(super) fn put_host(&self, host: PluginHost, cx: &mut Context<Self>) {
        self.tools.update(cx, |tools, _| tools.plugins = Some(host));
    }

    fn set_plugin_notice(&self, notice: Option<String>, cx: &mut Context<Self>) {
        self.tools
            .update(cx, |tools, _| tools.plugin_notice = notice);
        cx.notify();
    }

    /// Reads the installed plugins and starts the eager ones, unless plugins
    /// are off or this window has them. The window goes on saying what is wrong
    /// with one.
    pub(super) fn start_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if Plugins::now(cx) != Plugins::On || self.tools.read(cx).plugins.is_some() {
            return;
        }
        let quarantine = match quarantine::shared(cx) {
            Ok(quarantine) => quarantine,
            Err(error) => {
                self.set_plugin_notice(Some(error), cx);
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
        host.set_storages(plugin_data::storages(cx));
        // None runs yet that could hear of them.
        host.set_roots(self.tools.read(cx).roots.clone(), &mut Buffer::new());
        if !problems.is_empty() {
            let files = i64::try_from(problems.len()).unwrap_or(i64::MAX);
            let count = ("files", log::Field::Number(files));
            log::warning("files of plugins cannot be read", &[count]);
        }
        for id in &missing {
            log::info(
                "a plugin of the settings has no file",
                &[("plugin", log::Field::Name(id))],
            );
        }
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        if self.is_read_only() {
            // An event must not edit this text, so they get another one.
            host.start(&mut Buffer::new());
            host.close_document();
        } else {
            host.start(&mut self.buffer);
        }
        for diagnostic in host.diagnostics() {
            log::diagnostic(diagnostic);
            if diagnostic.problem == Problem::Quarantined {
                // It has a banner.
                eprintln!("pleat: {diagnostic}");
            } else {
                problems.push(diagnostic.to_string());
            }
        }
        self.put_host(host, cx);
        for problem in &problems {
            eprintln!("pleat: {problem}");
        }
        let said = problems.first().map(|first| {
            let more = more(problems.len());
            strings::warning(&format!("{first}{more}"))
        });
        let state = self.after_plugins(known, revision, said.as_deref().unwrap_or(""), window, cx);
        self.set_plugin_notice(said.map(|said| said + &state), cx);
    }

    /// Follows a changed configuration: grants hold from the next call, and a
    /// disabled plugin stops. The rest waits for a restart.
    pub(super) fn configure_plugins(
        &mut self,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let configure = |host: &mut PluginHost, buffer: &mut Buffer, cx: &mut Context<Self>| {
            // First: a plugin that stops may read them.
            host.set_values(|id| Config::plugin_values(id, cx));
            host.configure(|id| settings.plugins.get(id), buffer);
        };
        self.tools.update(cx, |tools, _| tools.configurations += 1);
        let (_, failure) = self.in_host(configure, false, window, cx);
        if !failure.is_empty() {
            self.report(strings::a_plugin_failed(&failure), cx);
        }
    }

    /// Shows what the ended background jobs of the plugins did. The status
    /// line says why one failed. Returns the answers of highlighters, which may
    /// be for other documents. Only the shown one has a view of a renderer.
    pub(super) fn finish_jobs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Highlighted> {
        let mut answers = Vec::new();
        let mut rendered = Vec::new();
        let finish = |host: &mut PluginHost, buffer: &mut Buffer| {
            host.finish_jobs(buffer);
            answers = host.take_highlighted();
            rendered = host.take_rendered();
        };
        self.in_host_or_say(finish, window, cx);
        self.take_rendered(&rendered, cx);
        self.take_rendered_panels(&rendered, window, cx);
        answers
    }

    /// Runs `body` with the host of the window, if it has one, and follows it.
    /// The status line says what went wrong.
    pub(super) fn in_host_or_say(
        &mut self,
        body: impl FnOnce(&mut PluginHost, &mut Buffer),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = |host: &mut PluginHost, buffer: &mut Buffer, _: &mut Context<Self>| {
            body(host, buffer);
        };
        let (problems, failure) = self.in_host(body, true, window, cx);
        if let Some(first) = problems.first() {
            let more = more(problems.len());
            self.report(format!("{first}{more}{failure}"), cx);
        } else if !failure.is_empty() {
            self.report(strings::a_plugin_failed(&failure), cx);
        }
    }

    /// Runs `body` with the host of the window, if it has one, and follows it.
    /// Returns the new problems, and what [`Self::after_plugins`] does. With
    /// `says_first`, the caller's message has the first problem.
    pub(super) fn in_host(
        &mut self,
        body: impl FnOnce(&mut PluginHost, &mut Buffer, &mut Context<Self>),
        says_first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<String>, String) {
        let Some(mut host) = self.take_host(cx) else {
            return (Vec::new(), String::new());
        };
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        // As in `start_plugins`: no plugin knows a read-only text.
        let mut other = Buffer::new();
        let buffer = if self.is_read_only() {
            &mut other
        } else {
            &mut self.buffer
        };
        body(&mut host, buffer, cx);
        let new = host.diagnostics()[known..].iter();
        let new = new.inspect(|diagnostic| log::diagnostic(diagnostic));
        let problems: Vec<_> = new.map(ToString::to_string).collect();
        for problem in &problems {
            eprintln!("pleat: {problem}");
        }
        self.put_host(host, cx);
        let said = problems.first().filter(|_| says_first);
        let said = said.map_or("", String::as_str);
        let failure = self.after_plugins(known, revision, said, window, cx);
        (problems, failure)
    }

    /// Follows a call of the host, which had `known` diagnostics before it,
    /// when the text had `revision`: the text and the panels are up to date,
    /// a newly disabled plugin is kept so, and the jobs that wait begin.
    /// Returns what a message about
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
            .tools
            .read(cx)
            .plugins
            .as_ref()
            .map_or(&[][..], |host| &host.diagnostics()[known..]);
        let state = plugin_state(new, said);
        if new.iter().any(|new| new.problem == Problem::Quarantined) {
            // It is off in the other windows too, which say so.
            cx.refresh_windows();
        }
        // Also after a call that failed: an event may have edited the text.
        if self.buffer.revision() != revision {
            self.text_changed(window, cx);
        }
        self.sync_panels(window, cx);
        self.sync_view(window, cx);
        self.sync_proposals(cx);
        self.offer_themes(cx);
        self.start_jobs(cx);
        Self::write_plugin_data(cx);
        let unsaved = quarantine::save(cx)
            .err()
            .map_or_else(String::new, |error| strings::cannot_keep_disabled(&error));
        format!("{state}{unsaved}")
    }

    /// Writes what the plugins keep, if a call changed it. The status line says
    /// why that failed.
    fn write_plugin_data(cx: &Context<Self>) {
        let Some(write) = plugin_data::write_changed(cx) else {
            return;
        };
        cx.spawn(async move |editor, cx| {
            if let Some(problem) = write.await {
                // The document may be closed by now.
                let _ = editor.update(cx, |editor, cx| editor.report(problem, cx));
            }
        })
        .detach();
    }

    /// Starts the background jobs of the plugins that can run now.
    fn start_jobs(&self, cx: &mut Context<Self>) {
        let other = Buffer::new();
        let buffer = if self.is_read_only() {
            &other
        } else {
            &self.buffer
        };
        self.tools
            .update(cx, |tools, cx| tools.start_jobs(buffer, cx));
    }

    /// Says which themes the plugins of the window have now.
    fn offer_themes(&self, cx: &mut Context<Self>) {
        let tools = self.tools.read(cx);
        let themes = tools.plugins.as_ref().map_or_default(PluginHost::themes);
        let themes = themes.into_iter().cloned().collect::<Vec<_>>();
        crate::theme::offer(self.tools.entity_id(), &themes, cx);
    }
}

/// What a message about a failure adds when a plugin does not run any more, as
/// the `new` diagnostics say, but not what it has `said` already.
fn plugin_state(new: &[Diagnostic], said: &str) -> String {
    let mut problems = new.iter().map(|diagnostic| &diagnostic.problem);
    if problems.clone().any(|p| *p == Problem::Quarantined) {
        let disabled = said.contains(&Problem::Quarantined.to_string());
        let state = if disabled { "" } else { strings::NOW_DISABLED };
        return state.to_owned();
    }
    let restart = problems.find_map(|problem| match problem {
        Problem::Restart(error) => Some((problem.to_string(), error.to_string())),
        _ => None,
    });
    match restart {
        Some((problem, _)) if said.contains(&problem) => String::new(),
        Some((_, error)) if said.contains(&error) => strings::DID_NOT_START_AGAIN.to_owned(),
        Some((_, error)) => strings::did_not_start_again(&error),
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
