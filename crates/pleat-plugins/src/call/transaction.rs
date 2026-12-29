//! What a call may change, staged until the call succeeded (section 8.8).

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use pleat_kernel::{Buffer, RopeStorage};
use pleat_plugin_api::{Refusal, Status};
use pleat_strings::plugins as strings;

use super::{Document, Highlighting};
use crate::manifest::{Command, FileType, Highlighter, Renderer, Transform};
use crate::parts::{Outline, PartAnswer};
use crate::storage::Staged;
use crate::surfaces::{Rendering, StagedTree, Surface};
use crate::workspaces::{Answer, Question};
use crate::{Highlights, Service, Showing, Theme, WorkspaceProvider};

/// What a call may change, and nothing else changed yet. The effects of the
/// services that it called are here too, so each names its plugin by index.
#[derive(Debug, Default)]
pub struct Transaction {
    /// The active document; none during `activate` and `deactivate`.
    pub document: Option<Document>,
    /// The commands it registered.
    pub commands: Vec<(usize, Command)>,
    /// The text transforms it registered.
    pub transforms: Vec<(usize, Transform)>,
    /// The highlighters it registered.
    pub highlighters: Vec<(usize, Highlighter)>,
    /// The file types it registered.
    pub file_types: Vec<(usize, FileType)>,
    /// The renderers it registered.
    pub renderers: Vec<(usize, Renderer)>,
    /// The themes it registered.
    pub themes: Vec<(usize, Theme)>,
    /// The workspace providers it registered.
    pub workspace_providers: Vec<(usize, WorkspaceProvider)>,
    /// The panels and surfaces it registered.
    pub surfaces: Vec<(usize, Surface)>,
    /// The trees it sent, in order: a later one replaces an earlier one of
    /// the same surface.
    pub trees: Vec<(usize, StagedTree)>,
    /// The services it registered.
    pub services: Vec<(usize, Service)>,
    /// The events it subscribed to.
    pub subscriptions: Vec<(usize, String)>,
    /// The events it published, in order.
    pub events: Vec<(usize, Event)>,
    /// The jobs it spawned, in order.
    pub jobs: Vec<(usize, StagedJob)>,
    /// The bytes of those events.
    pub(super) events_size: usize,
    /// What it changes in the storages of plugins.
    pub stored: BTreeMap<usize, Arc<Staged>>,
    /// What the highlighter that runs was asked.
    pub(super) highlighting: Option<Highlighting>,
    /// What it answered.
    pub found: Highlights,
    /// The surface that is rendered, if one is.
    pub(super) rendering: Option<Rendering>,
    /// What a renderer is asked about the parts of its document, if it is.
    pub(super) outline: Option<Outline>,
    /// What it answered, or the tree of the part that it drew.
    pub answer: Option<PartAnswer>,
    /// What a workspace provider is asked, if one is.
    pub(super) question: Option<Question>,
    /// What it answered.
    pub workspaces: Option<Answer>,
    /// What it shows to the user. No service can do that, so a [`Savepoint`]
    /// needs nothing of it.
    pub showing: Option<Showing>,
    /// The revision in which it selected a range.
    pub(super) selected_at: Option<u64>,
}

/// The owner of an effect whose plugin's instance is gone: no index of one.
const NOBODY: usize = usize::MAX;

/// What a [`Transaction`] held at one time. Most effects are only added, so
/// their number is enough.
pub struct Savepoint {
    text: Option<RopeStorage>,
    replacements: usize,
    commands: usize,
    transforms: usize,
    highlighters: usize,
    file_types: usize,
    renderers: usize,
    themes: usize,
    workspace_providers: usize,
    surfaces: usize,
    trees: usize,
    services: usize,
    subscriptions: usize,
    events: usize,
    events_size: usize,
    jobs: usize,
    stored: BTreeMap<usize, Arc<Staged>>,
}

impl Transaction {
    /// One that may edit `document`.
    pub fn on(document: Document) -> Self {
        Self {
            document: Some(document),
            ..Self::default()
        }
    }

    /// The same for a highlighter, whose answer is about `range` of `revision`.
    pub fn highlighting(
        mut self,
        asked: Highlighting,
        revision: u64,
        range: std::ops::Range<usize>,
    ) -> Self {
        self.highlighting = Some(asked);
        self.found = Highlights {
            revision,
            range,
            ..Highlights::default()
        };
        self
    }

    /// The same for the `render` invocation of a surface.
    pub const fn rendering(mut self, rendering: Rendering) -> Self {
        self.rendering = Some(rendering);
        self
    }

    /// The same for the `outline` invocation of a renderer.
    pub fn outlining(mut self, outline: Outline) -> Self {
        self.outline = Some(outline);
        self
    }

    /// The same for the `workspace` invocation of a provider.
    pub fn asking(mut self, question: Question) -> Self {
        self.question = Some(question);
        self
    }

    /// Checks that each surface gets a tree of the text as it is after the
    /// commit, and that a selection is in that text (section 8.8).
    pub fn check_trees(&self) -> Result<(), Refusal> {
        let revision = self.document.as_ref().map_or(0, Document::revision);
        if self
            .selected_at
            .is_some_and(|selected| selected != revision)
        {
            return Err(Refusal::new(
                Status::StaleRevision,
                strings::reason::OLD_SELECTION.to_owned(),
            ));
        }
        let mut last = HashSet::new();
        let shown = self.trees.iter().filter(|(owner, _)| *owner != NOBODY);
        for (_, tree) in shown.rev() {
            let old = tree.revision != 0 && tree.revision != revision;
            if last.insert(tree.surface) && old {
                return Err(Refusal::new(
                    Status::StaleRevision,
                    strings::reason::OLD_TREE.to_owned(),
                ));
            }
        }
        Ok(())
    }

    /// Commits the edits of a call that ran beside the user, who may have
    /// changed `buffer` or, unless it `is_open`, closed the document.
    pub fn commit_later(&mut self, is_open: bool, buffer: &mut Buffer) -> Result<(), Refusal> {
        let mut edited = false;
        if let Some(document) = self.document.take() {
            if is_open && document.is_current(buffer) {
                self.document = Some(document);
                self.check_trees()?;
                let document = self.document.take();
                return document.map_or(Ok(()), |document| document.commit(buffer));
            }
            edited = document.is_edited();
        }
        let mut trees = self.trees.iter().filter(|(owner, _)| *owner != NOBODY);
        if edited || trees.any(|(_, tree)| tree.revision != 0) {
            return Err(Refusal::new(
                Status::StaleRevision,
                strings::reason::DOCUMENT_CHANGED_BESIDE_A_JOB.to_owned(),
            ));
        }
        Ok(())
    }

    /// Takes back a job that the plugin spawned in this transaction. The number
    /// of effects stays, for the savepoints. Returns whether there was one.
    pub fn cancel_job(&mut self, plugin: usize, handle: u64) -> bool {
        let mut jobs = self.jobs.iter_mut();
        let found = jobs.find(|(owner, job)| *owner == plugin && job.handle == handle);
        found.map(|(owner, _)| *owner = NOBODY).is_some()
    }

    pub fn save(&self) -> Savepoint {
        let document = self.document.as_ref();
        Savepoint {
            text: document.map(|document| document.text.clone()),
            replacements: document.map_or(0, |document| document.staged.len()),
            commands: self.commands.len(),
            transforms: self.transforms.len(),
            highlighters: self.highlighters.len(),
            file_types: self.file_types.len(),
            renderers: self.renderers.len(),
            themes: self.themes.len(),
            workspace_providers: self.workspace_providers.len(),
            surfaces: self.surfaces.len(),
            trees: self.trees.len(),
            services: self.services.len(),
            subscriptions: self.subscriptions.len(),
            events: self.events.len(),
            events_size: self.events_size,
            jobs: self.jobs.len(),
            stored: self.stored.clone(),
        }
    }

    /// Drops every effect since `savepoint`.
    pub fn restore(&mut self, savepoint: Savepoint) {
        if let (Some(document), Some(text)) = (&mut self.document, savepoint.text) {
            document.text = text;
            document.staged.truncate(savepoint.replacements);
        }
        self.commands.truncate(savepoint.commands);
        self.transforms.truncate(savepoint.transforms);
        self.highlighters.truncate(savepoint.highlighters);
        self.file_types.truncate(savepoint.file_types);
        self.renderers.truncate(savepoint.renderers);
        self.themes.truncate(savepoint.themes);
        self.workspace_providers
            .truncate(savepoint.workspace_providers);
        self.surfaces.truncate(savepoint.surfaces);
        self.trees.truncate(savepoint.trees);
        self.services.truncate(savepoint.services);
        self.subscriptions.truncate(savepoint.subscriptions);
        self.events.truncate(savepoint.events);
        self.events_size = savepoint.events_size;
        self.jobs.truncate(savepoint.jobs);
        self.stored = savepoint.stored;
    }

    /// Takes what the plugin `index` registered, subscribed to and showed
    /// from it, as its instance is gone. The edits and events of its earlier
    /// calls that succeeded stay: they are not the instance's. The number of
    /// effects stays too, for the savepoints.
    pub fn disown(&mut self, index: usize) {
        let commands = self.commands.iter_mut().map(|(owner, _)| owner);
        let transforms = self.transforms.iter_mut().map(|(owner, _)| owner);
        let highlighters = self.highlighters.iter_mut().map(|(owner, _)| owner);
        let file_types = self.file_types.iter_mut().map(|(owner, _)| owner);
        let renderers = self.renderers.iter_mut().map(|(owner, _)| owner);
        let themes = self.themes.iter_mut().map(|(owner, _)| owner);
        let providers = self.workspace_providers.iter_mut();
        let providers = providers.map(|(owner, _)| owner);
        let surfaces = self.surfaces.iter_mut().map(|(owner, _)| owner);
        let trees = self.trees.iter_mut().map(|(owner, _)| owner);
        let services = self.services.iter_mut().map(|(owner, _)| owner);
        let subscriptions = self.subscriptions.iter_mut().map(|(owner, _)| owner);
        let owners = commands
            .chain(transforms)
            .chain(highlighters)
            .chain(file_types)
            .chain(renderers)
            .chain(themes)
            .chain(providers)
            .chain(surfaces)
            .chain(trees)
            .chain(services)
            .chain(subscriptions);
        for owner in owners.filter(|owner| **owner == index) {
            *owner = NOBODY;
        }
    }

    /// Gives the document the handle that another plugin has of it, if any,
    /// and returns the one before.
    pub const fn change_handle(&mut self, handle: Option<u64>) -> Option<u64> {
        match &mut self.document {
            Some(document) => std::mem::replace(&mut document.handle, handle),
            None => None,
        }
    }
}

/// What a plugin asks of a service.
pub struct ServiceCall {
    pub handle: u64,
    pub method: String,
    /// A JSON object, as the plugin wrote it.
    pub params: String,
}

impl ServiceCall {
    /// The input of the provider's call. Identifiers need no escapes in JSON.
    pub fn input(&self, service: &str, caller: &str) -> Vec<u8> {
        let Self { method, params, .. } = self;
        format!(
            r#"{{"service":"{service}","method":"{method}","params":{params},"caller":"{caller}"}}"#
        )
        .into_bytes()
    }
}

/// A background job that a plugin spawned.
#[derive(Debug)]
pub struct StagedJob {
    pub handle: u64,
    pub name: String,
    /// A JSON object, as the plugin wrote it.
    pub params: String,
    /// Whether the user stopped it.
    pub is_stopped: bool,
}

/// An event that a plugin published.
#[derive(Debug)]
pub struct Event {
    pub name: String,
    /// A JSON object, as the plugin wrote it.
    pub payload: String,
}

impl Event {
    /// The input of the call that delivers it from the plugin `source`.
    /// Identifiers need no escapes in JSON.
    pub fn input(&self, source: &str) -> Vec<u8> {
        let Self { name, payload } = self;
        format!(r#"{{"event":"{name}","payload":{payload},"source":"{source}"}}"#).into_bytes()
    }
}

/// The effects whose plugin's instance is still there.
pub fn owned<T>(staged: &[(usize, T)]) -> impl Iterator<Item = &T> {
    let staged = staged.iter().filter(|(owner, _)| *owner != NOBODY);
    staged.map(|(_, effect)| effect)
}

/// What of `staged` belongs to `plugin`.
pub fn own<T>(plugin: usize, staged: &[(usize, T)]) -> impl Iterator<Item = &T> + Clone {
    let own = staged.iter().filter(move |(index, _)| *index == plugin);
    own.map(|(_, effect)| effect)
}
