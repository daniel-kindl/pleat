//! What the providers of workspaces answer (plan increment 12n2, R-016). The
//! window has the folders: see `shell/window_workspace.rs`.

use gpui::{App, Context, EventEmitter, SharedString, Window};
use pleat_kernel::Buffer;
use pleat_plugins::{PluginError, PluginHost, WorkspaceContent, WorkspaceProvider};

use super::Editor;
use super::palette::{Entry, Kind, Run};
use crate::log;
use crate::strings;

/// What the user chose in the palette. The window does it.
pub enum Chosen {
    /// Open the workspace `id`.
    Open { provider: String, id: String },
    /// Save the folders of the window as a new workspace.
    Save { provider: String, title: String },
}

impl EventEmitter<Chosen> for Editor {}

impl Editor {
    fn workspace_providers(&self, cx: &App) -> Vec<WorkspaceProvider> {
        let host = self.tools.read(cx).plugins.as_ref();
        let providers = host.map_or_default(PluginHost::workspace_providers);
        providers.into_iter().cloned().collect()
    }

    /// The plugin that has registered `provider`, by its identifier.
    pub(super) fn plugin_of(&self, provider: &str, cx: &App) -> String {
        let host = self.tools.read(cx).plugins.as_ref();
        let plugin = host.and_then(|host| host.plugin_of(provider));
        plugin.unwrap_or(provider).to_owned()
    }

    /// Asks a provider. The status line says what went wrong.
    fn ask_provider<T>(
        &mut self,
        provider: &str,
        ask: impl FnOnce(&mut PluginHost, &mut Buffer) -> Result<T, PluginError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<T, Option<PluginError>> {
        let mut answer = None;
        let ask = |host: &mut PluginHost, buffer: &mut Buffer, _: &mut Context<Self>| {
            answer = Some(ask(host, buffer));
        };
        let (_, failure) = self.in_host(ask, false, window, cx);
        match answer {
            Some(Ok(answer)) => {
                if !failure.is_empty() {
                    self.report(strings::a_plugin_failed(&failure), cx);
                }
                Ok(answer)
            }
            Some(Err(error)) => {
                log::command_failed(&self.plugin_of(provider, cx), &error);
                let said = format!("{error}{failure}");
                self.report(strings::command_failed(&provider, &said), cx);
                Err(Some(error))
            }
            None => {
                self.report(strings::PLUGIN_DID_NOT_RUN.to_owned(), cx);
                Err(None)
            }
        }
    }

    /// Lists the workspaces of all providers in the palette.
    pub(super) fn show_workspaces(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let providers = self.workspace_providers(cx);
        if providers.is_empty() {
            self.report(strings::NO_WORKSPACE_PROVIDER.to_owned(), cx);
            return;
        }
        let mut entries = Vec::new();
        for WorkspaceProvider {
            id: provider,
            title,
        } in providers
        {
            let list = |host: &mut PluginHost, buffer: &mut Buffer| {
                host.list_workspaces(&provider, buffer)
            };
            // The others may have an answer.
            let Ok(workspaces) = self.ask_provider(&provider, list, window, cx) else {
                continue;
            };
            let from = SharedString::from(title);
            entries.extend(workspaces.into_iter().map(|workspace| {
                let run = Run::OpenWorkspace {
                    provider: provider.clone(),
                    id: workspace.id,
                };
                Entry::new(workspace.title, from.clone(), run)
            }));
        }
        self.show_list(Kind::Workspaces, entries, window, cx);
    }

    /// Asks for the title of a new workspace, and for its provider.
    pub(super) fn ask_for_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let providers = self.workspace_providers(cx);
        if providers.is_empty() {
            self.report(strings::NO_WORKSPACE_PROVIDER.to_owned(), cx);
            return;
        }
        let entries = providers.into_iter().map(|provider| {
            let title = strings::save_with(&provider.title);
            let from = SharedString::from(provider.id.clone());
            Entry::new(title, from, Run::SaveWorkspace(provider.id))
        });
        self.show_list(Kind::Title, entries.collect(), window, cx);
    }

    /// What the workspace has. Its folders are only texts yet.
    pub(super) fn read_workspace(
        &mut self,
        provider: &str,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<WorkspaceContent> {
        let open =
            |host: &mut PluginHost, buffer: &mut Buffer| host.open_workspace(provider, id, buffer);
        self.ask_provider(provider, open, window, cx).ok()
    }

    /// Saves the workspace `id`, or a new one, and returns its identifier.
    pub(super) fn write_workspace(
        &mut self,
        (provider, id): (&str, Option<&str>),
        title: &str,
        roots: &[std::path::PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, Option<PluginError>> {
        let save = |host: &mut PluginHost, buffer: &mut Buffer| {
            host.save_workspace(provider, id, title, roots, buffer)
        };
        self.ask_provider(provider, save, window, cx)
    }
}
