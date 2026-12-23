//! The plugin host of the window, with the one plugin that the prototype has
//! (plan increment 4c), until `pleat.toml` lists the installed ones (12).

use gpui::{App, Context, Window};
use pleat_plugins::{
    Diagnostic, Grants, Limits, Mode, PluginFile, PluginHost, Policy, Problem, Quarantine, Settings,
};

use super::{Editor, Plugins, RunPlugin, quarantine};

/// The file name of the compiled sample plugin, which the prototype loads
/// from the folder of its own binary (plan increment 4c).
const SAMPLE_PLUGIN: &str = "uppercase.wasm";

/// Names another file in that folder, for the native sample, until
/// `pleat.toml` lists the installed plugins (plan increment 12).
const PLUGIN_FILE_ENV: &str = "PLEAT_PLUGIN_FILE";

/// `on` trusts the sample plugin to run as native code, until `pleat.toml`
/// has `native_trusted` (plan increment 12, R-025).
const PLUGIN_NATIVE_ENV: &str = "PLEAT_PLUGIN_NATIVE_TRUSTED";

/// Gives the SHA-256 of the sample plugin until `pleat.toml` records the
/// digests of the installed plugins (plan increment 12). Without it, the
/// plugin is not trusted (R-025).
const PLUGIN_DIGEST_ENV: &str = "PLEAT_PLUGIN_DIGEST";

/// Names the capabilities that the sample plugin gets, with commas between
/// them, until `pleat.toml` grants them (plan increment 12). Without it, the
/// plugin gets none (R-014).
const PLUGIN_GRANTS_ENV: &str = "PLEAT_PLUGIN_GRANTS";

/// The command that the sample plugin registers.
const SAMPLE_COMMAND: &str = "example.upper.run";

impl Editor {
    /// Runs the sample plugin on the selection. Without a selection, or when
    /// the plugin fails, the text stays as it is and the status line says
    /// why.
    pub(super) fn run_plugin(
        &mut self,
        _: &RunPlugin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_read_only(cx) {
            return;
        }
        if self.buffer.selection().is_empty() {
            self.report("Select text to run the plugin".to_owned(), cx);
            return;
        }
        let Some(mut host) = self.plugin_host("The plugin did not run", cx) else {
            return;
        };
        let known = host.diagnostics().len();
        let revision = self.buffer.revision();
        let result = host.run_command(SAMPLE_COMMAND, &mut self.buffer);
        self.plugins = Some(host);
        let said = result.as_ref().err().map(ToString::to_string);
        let said = said.unwrap_or_default();
        let failure = self.after_plugins(known, revision, &said, window, cx);
        if result.is_ok() {
            self.text_changed(window, cx);
            self.status = "Ran the sample plugin".into();
        } else {
            self.report(format!("The sample plugin failed: {said}{failure}"), cx);
        }
    }

    /// Takes the host with the sample plugin, which the first use reads. The
    /// caller puts it back. Without one, the status line says why, after
    /// `failure`.
    pub(super) fn plugin_host(
        &mut self,
        failure: &str,
        cx: &mut Context<Self>,
    ) -> Option<PluginHost> {
        if Plugins::now(cx) != Plugins::On {
            self.report(format!("{failure}: plugins are off"), cx);
            return None;
        }
        if let Some(host) = self.plugins.take() {
            return Some(host);
        }
        let host = quarantine::shared(cx).and_then(|q| read_sample_plugin(&q));
        host.map_err(|message| self.report(message, cx)).ok()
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
        let unsaved = quarantine::save(cx)
            .err()
            .map_or_else(String::new, |error| {
                format!(". Pleat cannot keep it disabled after a restart: {error}")
            });
        format!("{state}{unsaved}")
    }

    /// Tells the plugins to stop when the window closes or the app quits.
    /// The recovery session is closed from its own hooks, whatever a plugin
    /// does. Fuel ends a WASM plugin that does not return.
    pub(super) fn stop_plugins_at_the_end(cx: &Context<Self>) {
        cx.on_release(|editor, cx| editor.stop_plugins(cx)).detach();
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

/// A host with the sample plugin from the folder of the running binary. The
/// plugin is lazy: its command starts it.
fn read_sample_plugin(quarantine: &Quarantine) -> Result<PluginHost, String> {
    let name = std::env::var(PLUGIN_FILE_ENV).unwrap_or_else(|_| SAMPLE_PLUGIN.to_owned());
    if std::path::Path::new(&name).file_name() != Some(name.as_ref()) {
        return Err(format!("{PLUGIN_FILE_ENV} is not a file name: {name}"));
    }
    let path = std::env::current_exe()
        .map_err(|error| format!("Cannot find the sample plugin: {error}"))?
        .with_file_name(&name);
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("Cannot read the sample plugin {}: {error}", path.display()))?;
    let native_trusted = std::env::var(PLUGIN_NATIVE_ENV).is_ok_and(|value| value == "on");
    let digest = match std::env::var(PLUGIN_DIGEST_ENV) {
        Ok(text) => Some(
            text.parse()
                .map_err(|error| format!("{PLUGIN_DIGEST_ENV}: {error}"))?,
        ),
        Err(_) => None,
    };
    let grants = match std::env::var(PLUGIN_GRANTS_ENV) {
        Err(std::env::VarError::NotPresent) => String::new(),
        grants => grants.map_err(|error| format!("{PLUGIN_GRANTS_ENV}: {error}"))?,
    };
    let names = grants.split(',').filter(|name| !name.is_empty());
    let grants = Grants::new(names).map_err(|error| format!("{PLUGIN_GRANTS_ENV}: {error}"))?;
    let file = PluginFile {
        name,
        path: path.clone(),
        bytes,
        signature: None,
    };
    let host = PluginHost::new(vec![file], &Policy::Digest, quarantine, |_| Settings {
        mode: Mode::Lazy,
        digest,
        native_trusted,
        limits: Limits::default(),
        grants: grants.clone(),
    });
    match host.diagnostics().first() {
        None => Ok(host),
        Some(diagnostic) => Err(format!(
            "Cannot load the sample plugin {}: {}",
            path.display(),
            diagnostic.problem
        )),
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
