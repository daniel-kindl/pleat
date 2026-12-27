//! Workspaces that plugins keep: named sets of directories (R-016;
//! `docs/abi/v1.md`, sections 11.3 and 11.9).
//!
//! Until the user confirmed a directory that a plugin names, it is only a
//! text: a lookup could contact a server. So nothing here looks one up, and
//! the caller gets it as text.

use std::collections::HashSet;
use std::path::PathBuf;

use pleat_kernel::Buffer;
use pleat_plugin_api::{
    MAX_ID_LENGTH, MAX_WORKSPACE_ROOTS, MAX_WORKSPACES, Refusal, Status, invoke,
};
use pleat_strings::plugins as strings;
use serde_json::Value as Json;

use crate::call::{Document, Transaction};
use crate::json::{Object, Value};
use crate::manifest::{Fields, bad, strings};
use crate::{Plugin, PluginError, PluginHost};

/// A provider of workspaces that a plugin registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceProvider {
    /// Its identifier.
    pub id: String,
    /// What the user sees.
    pub title: String,
}

impl WorkspaceProvider {
    /// The bytes of its texts.
    pub(crate) const fn size(&self) -> usize {
        self.id.len() + self.title.len()
    }
}

/// A workspace in the list of its provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    /// The provider's name for it, 1 to 128 bytes.
    pub id: String,
    /// What the user sees.
    pub title: String,
}

/// What a workspace has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceContent {
    /// What the user sees.
    pub title: String,
    /// Its directories: absolute paths as the plugin wrote them. Do not use
    /// one before the user confirmed exactly this path for this provider.
    pub roots: Vec<String>,
}

/// What a provider is asked, as far as its answer depends on it.
#[derive(Debug)]
pub enum Question {
    /// Which workspaces there are.
    List,
    /// What a workspace has.
    Open,
    /// To save this one, or a new one.
    Save(Option<String>),
}

/// What a provider answered.
#[derive(Debug)]
pub enum Answer {
    List(Vec<Workspace>),
    Open(WorkspaceContent),
    Save(String),
}

impl Question {
    /// Reads and checks the answer.
    pub fn read(&self, output: Object) -> Result<Answer, Refusal> {
        let mut fields = Fields::new(strings::reason::OUTPUT_OF_WORKSPACE, output);
        let answer = match self {
            Self::List => Answer::List(workspaces(fields.required("workspaces")?)?),
            Self::Open => {
                let title = fields.string("title")?;
                let roots = strings("roots", fields.required("roots")?)?;
                check_roots(&roots)?;
                Answer::Open(WorkspaceContent { title, roots })
            }
            Self::Save(asked) => {
                let saved = fields.string("workspace")?;
                check_id(&saved)?;
                if asked.as_ref().is_some_and(|asked| *asked != saved) {
                    return Err(invalid(strings::reason::saved_another(&format_args!(
                        "{saved:?}"
                    ))));
                }
                Answer::Save(saved)
            }
        };
        fields.end()?;
        Ok(answer)
    }
}

fn workspaces(list: Value) -> Result<Vec<Workspace>, Refusal> {
    let Value::Array(items) = list else {
        return Err(bad(strings::reason::WORKSPACES_NO_ARRAY.to_owned()));
    };
    if items.len() > MAX_WORKSPACES {
        return Err(over(strings::reason::too_many_workspaces(&MAX_WORKSPACES)));
    }
    let items = items.into_iter().map(|item| {
        let Value::Object(item) = item else {
            return Err(bad(strings::reason::WORKSPACE_NO_OBJECT.to_owned()));
        };
        let mut fields = Fields::new(strings::reason::A_WORKSPACE, item);
        let workspace = Workspace {
            id: fields.string("id")?,
            title: fields.string("title")?,
        };
        fields.end()?;
        check_id(&workspace.id)?;
        Ok(workspace)
    });
    let items = items.collect::<Result<Vec<_>, _>>()?;
    let mut known = HashSet::new();
    if let Some(twice) = items.iter().find(|item| !known.insert(&item.id)) {
        return Err(invalid(strings::reason::workspace_twice(&format_args!(
            "{:?}",
            twice.id
        ))));
    }
    Ok(items)
}

fn check_id(id: &str) -> Result<(), Refusal> {
    if id.len() > MAX_ID_LENGTH {
        return Err(over(strings::reason::workspace_id_too_long(&MAX_ID_LENGTH)));
    }
    if id.is_empty() || id.contains('\0') {
        return Err(invalid(strings::reason::no_workspace_id(&format_args!(
            "{id:?}"
        ))));
    }
    Ok(())
}

fn check_roots(roots: &[String]) -> Result<(), Refusal> {
    if roots.len() > MAX_WORKSPACE_ROOTS {
        return Err(over(strings::reason::too_many_roots(&MAX_WORKSPACE_ROOTS)));
    }
    let mut roots = roots.iter();
    roots.try_for_each(|root| check_root(root, cfg!(windows)))
}

/// Checks a path as a text (section 11.9), for Windows or for Linux.
pub fn check_root(path: &str, windows: bool) -> Result<(), Refusal> {
    let absolute = if windows {
        !path.contains('/') && (has_drive(path) || has_share(path))
    } else {
        path.starts_with('/')
    };
    let separator = if windows { '\\' } else { '/' };
    let mut parts = path.split(separator);
    if absolute && !path.contains('\0') && !parts.any(|part| part == "." || part == "..") {
        return Ok(());
    }
    Err(invalid(strings::reason::no_directory(&format_args!(
        "{path:?}"
    ))))
}

/// Whether `path` starts with a drive, such as `C:\`.
fn has_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes[1..].starts_with(b":\\")
}

/// Whether `path` starts with `\\server\share`. A device path, which starts
/// with `\\?\` or `\\.\`, does not.
fn has_share(path: &str) -> bool {
    let mut parts = path.strip_prefix("\\\\").unwrap_or_default().split('\\');
    let server = parts.next().unwrap_or_default();
    let share = parts.next().unwrap_or_default();
    !["", "?", "."].contains(&server) && !share.is_empty()
}

fn invalid(reason: String) -> Refusal {
    Refusal::new(Status::InvalidArgument, reason)
}

fn over(reason: String) -> Refusal {
    Refusal::new(Status::LimitExceeded, reason)
}

impl PluginHost {
    /// The registered providers of workspaces. Only a plugin that has started
    /// has any, and no trigger is for one.
    #[must_use]
    pub fn workspace_providers(&self) -> Vec<&WorkspaceProvider> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active
            .flat_map(|active| &active.workspace_providers)
            .collect()
    }

    /// Asks a provider which workspaces it has. `buffer` is the open document,
    /// here and in the other calls.
    ///
    /// # Errors
    ///
    /// A [`PluginError`].
    pub fn list_workspaces(
        &mut self,
        provider: &str,
        buffer: &mut Buffer,
    ) -> Result<Vec<Workspace>, PluginError> {
        let action = r#""action":"list""#;
        match self.ask(provider, action, Question::List, buffer)? {
            Answer::List(workspaces) => Ok(workspaces),
            Answer::Open(_) | Answer::Save(_) => unreachable!("it answers the question"),
        }
    }

    /// Asks a provider what the workspace `id` has. Its roots are only texts
    /// and give the plugin no access.
    ///
    /// # Errors
    ///
    /// A [`PluginError`]; the plugin returns [`Status::NotFound`] if it has no
    /// such workspace.
    pub fn open_workspace(
        &mut self,
        provider: &str,
        id: &str,
        buffer: &mut Buffer,
    ) -> Result<WorkspaceContent, PluginError> {
        check_id(id).map_err(PluginError::Input)?;
        let action = format!(r#""action":"open","workspace":{}"#, Json::from(id));
        match self.ask(provider, &action, Question::Open, buffer)? {
            Answer::Open(content) => Ok(content),
            Answer::List(_) | Answer::Save(_) => unreachable!("it answers the question"),
        }
    }

    /// Asks a provider to save the workspace `id`, or a new one, and returns
    /// its identifier. Each root is an absolute path, whose name has to be
    /// valid UTF-8.
    ///
    /// # Errors
    ///
    /// A [`PluginError`]; the plugin returns [`Status::NotFound`] if it has no
    /// such workspace.
    pub fn save_workspace(
        &mut self,
        provider: &str,
        id: Option<&str>,
        title: &str,
        roots: &[PathBuf],
        buffer: &mut Buffer,
    ) -> Result<String, PluginError> {
        let roots = check_save(id, title, roots).map_err(PluginError::Input)?;
        let action = format!(
            r#""action":"save","workspace":{},"title":{},"roots":{}"#,
            Json::from(id),
            Json::from(title),
            Json::from(roots)
        );
        let question = Question::Save(id.map(str::to_owned));
        match self.ask(provider, &action, question, buffer)? {
            Answer::Save(id) => Ok(id),
            Answer::List(_) | Answer::Open(_) => unreachable!("it answers the question"),
        }
    }

    /// Runs the `workspace` invocation of a provider, with these keys.
    fn ask(
        &mut self,
        provider: &str,
        action: &str,
        question: Question,
        buffer: &mut Buffer,
    ) -> Result<Answer, PluginError> {
        let result = self.only_ask(provider, action, question, buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`ask`](Self::ask) without the events that follow.
    fn only_ask(
        &mut self,
        provider: &str,
        action: &str,
        question: Question,
        buffer: &mut Buffer,
    ) -> Result<Answer, PluginError> {
        self.take_back_where(|active| active.workspace_providers.iter().any(|p| p.id == provider));
        self.begin();
        self.settle();
        let mut plugins = self.plugins.iter().enumerate();
        let Some((index, limit, document)) = plugins.find_map(|(index, plugin)| {
            let active = plugin.active()?;
            let mut providers = active.workspace_providers.iter();
            let registered = providers.any(|known| known.id == provider);
            registered.then_some((index, plugin.limits.message, active.document))
        }) else {
            return Err(PluginError::UnknownWorkspaceProvider(provider.to_owned()));
        };
        // Identifiers need no escapes in JSON.
        let input = format!(r#"{{"provider":"{provider}",{action}}}"#);
        if input.len() > limit {
            return Err(PluginError::Input(over(
                strings::reason::workspace_too_long(&limit),
            )));
        }
        let transaction = Transaction::on(Document::new(document, buffer)).asking(question);
        let result = self.invoke(
            index,
            invoke::WORKSPACE,
            input.into_bytes(),
            transaction,
            buffer,
        );
        self.stop_quarantined();
        let Some(answer) = result?.workspaces else {
            unreachable!("a call without an answer fails");
        };
        Ok(answer)
    }
}

/// Checks what the host is to save, and returns the roots as texts.
fn check_save(id: Option<&str>, title: &str, roots: &[PathBuf]) -> Result<Vec<String>, Refusal> {
    id.map_or(Ok(()), check_id)?;
    if title.contains('\0') {
        return Err(invalid(strings::reason::NUL_IN_TITLE.to_owned()));
    }
    let roots = roots.iter().map(|root| {
        let text = root.to_str().map(str::to_owned);
        text.ok_or_else(|| invalid(strings::reason::name_not_utf_8(&root.display())))
    });
    let roots = roots.collect::<Result<Vec<_>, _>>()?;
    check_roots(&roots)?;
    Ok(roots)
}
