//! One call into a plugin and the host functions it may use
//! (`docs/abi/v1.md`, section 8). It works on byte slices and knows no
//! runtime, so each adapter (WASM, native) gives a plugin the same rules.
//!
//! The effects of a call are staged in its [`Transaction`]; the host commits
//! them only after the call succeeded (section 8.8).

use std::collections::HashSet;
use std::ops::Range as ByteRange;
use std::sync::Arc;

use pleat_kernel::{Buffer, EditError, RopeStorage, TextStorage};
use pleat_plugin_api::{
    Edit, EditResult, Highlight, HighlightSpan, Items, MAX_ERROR_LENGTH, MAX_LOG_LENGTH,
    MAX_STYLES, MESSAGE_LIMIT, Range, Record, Refusal, RenderTree, Status, TextChunk,
    edit_text_size, invoke, read_items, request, tree_text_size, write_batch,
};

use crate::grants::Grants;
use crate::json;
use crate::limits::Limit;
use crate::manifest::{
    Command, Fields, Highlighter, Manifest, Transform, bad, identifier, own_identifier, strings,
    version, version_requirement,
};
use crate::surfaces::{
    Node, OwnSurface, Rendering, StagedTree, Surface, SurfaceKind, TREE_ROOM, Tree, tree_size,
};
use crate::versions::{API, Api, Deprecation};
use crate::{PluginHost, Service, StyledRange, next};

/// How many bytes that the host reads or writes cost one unit of fuel: as
/// many as one WASM instruction moves.
const BYTES_PER_FUEL: u64 = 8;
/// The fuel that each range read, each replacement of an edit, each span
/// of a highlight and each node of a tree costs.
const FUEL_PER_ITEM: u64 = 20;

/// The fuel for `bytes` that the host reads or writes.
pub const fn fuel_for(bytes: u64) -> u64 {
    bytes / BYTES_PER_FUEL
}

/// The room that the host keeps in a message for its own part around a
/// plugin's JSON object (section 11.1).
const ENVELOPE_SIZE: usize = 4_096;
/// The most levels of such an object.
const MAX_WRAPPED_DEPTH: usize = 62;
/// How the names of the host's own events begin.
const HOST_EVENTS: &str = "pleat.";

/// The most bytes of a JSON object that the host wraps in a message of at
/// most `message_limit`.
pub const fn wrapped_room(message_limit: usize) -> usize {
    message_limit.saturating_sub(ENVELOPE_SIZE)
}

/// The size of a batch without items.
const BATCH_SIZE: usize = 24;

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
    /// The bytes of those events.
    events_size: usize,
    /// How many styles the highlighter that runs has.
    styles: usize,
    /// The spans it answered with.
    pub spans: Vec<StyledRange>,
    /// The surface that is rendered, if one is.
    rendering: Option<Rendering>,
}

/// The owner of an effect whose plugin's instance is gone: no index of one.
const NOBODY: usize = usize::MAX;

/// What a [`Transaction`] held at one time. Effects are only added, so their
/// number is enough.
pub struct Savepoint {
    text: Option<RopeStorage>,
    replacements: usize,
    commands: usize,
    transforms: usize,
    highlighters: usize,
    surfaces: usize,
    trees: usize,
    services: usize,
    subscriptions: usize,
    events: usize,
    events_size: usize,
}

impl Transaction {
    /// One that may edit `document`.
    pub fn on(document: Document) -> Self {
        Self {
            document: Some(document),
            ..Self::default()
        }
    }

    /// The same for a highlighter with this many styles.
    pub const fn with_styles(mut self, styles: usize) -> Self {
        self.styles = styles;
        self
    }

    /// The same for the `render` invocation of a surface.
    pub const fn rendering(mut self, rendering: Rendering) -> Self {
        self.rendering = Some(rendering);
        self
    }

    /// Checks that each surface gets a tree of the text as it is after the
    /// commit (section 8.8).
    pub fn check_trees(&self) -> Result<(), Refusal> {
        let revision = self.document.as_ref().map_or(0, Document::revision);
        let mut last = HashSet::new();
        let shown = self.trees.iter().filter(|(owner, _)| *owner != NOBODY);
        for (_, tree) in shown.rev() {
            let old = tree.revision != 0 && tree.revision != revision;
            if last.insert(tree.surface) && old {
                return Err(Refusal::new(
                    Status::StaleRevision,
                    "a tree is not of the text after the last edit".to_owned(),
                ));
            }
        }
        Ok(())
    }

    pub fn save(&self) -> Savepoint {
        let document = self.document.as_ref();
        Savepoint {
            text: document.map(|document| document.text.clone()),
            replacements: document.map_or(0, |document| document.staged.len()),
            commands: self.commands.len(),
            transforms: self.transforms.len(),
            highlighters: self.highlighters.len(),
            surfaces: self.surfaces.len(),
            trees: self.trees.len(),
            services: self.services.len(),
            subscriptions: self.subscriptions.len(),
            events: self.events.len(),
            events_size: self.events_size,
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
        self.surfaces.truncate(savepoint.surfaces);
        self.trees.truncate(savepoint.trees);
        self.services.truncate(savepoint.services);
        self.subscriptions.truncate(savepoint.subscriptions);
        self.events.truncate(savepoint.events);
        self.events_size = savepoint.events_size;
    }

    /// Takes what the plugin `index` registered, subscribed to and showed
    /// from it, as its instance is gone. The edits and events of its earlier
    /// calls that succeeded stay: they are not the instance's. The number of
    /// effects stays too, for the savepoints.
    pub fn disown(&mut self, index: usize) {
        let commands = self.commands.iter_mut().map(|(owner, _)| owner);
        let transforms = self.transforms.iter_mut().map(|(owner, _)| owner);
        let highlighters = self.highlighters.iter_mut().map(|(owner, _)| owner);
        let surfaces = self.surfaces.iter_mut().map(|(owner, _)| owner);
        let trees = self.trees.iter_mut().map(|(owner, _)| owner);
        let services = self.services.iter_mut().map(|(owner, _)| owner);
        let subscriptions = self.subscriptions.iter_mut().map(|(owner, _)| owner);
        let owners = commands
            .chain(transforms)
            .chain(highlighters)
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

/// The active document as one call sees it: a snapshot with the staged edits.
#[derive(Debug)]
pub struct Document {
    /// The plugin's handle, if it received one.
    handle: Option<u64>,
    /// The buffer's revision when the call began.
    base: u64,
    text: RopeStorage,
    /// The staged replacements, each in the text after the ones before it.
    staged: Vec<(ByteRange<usize>, String)>,
}

impl Document {
    pub fn new(handle: impl Into<Option<u64>>, buffer: &Buffer) -> Self {
        Self {
            handle: handle.into(),
            base: buffer.revision(),
            text: buffer.storage().clone(),
            staged: Vec::new(),
        }
    }

    /// The revision the call sees. The ABI's revisions are never 0 and the
    /// buffer's start there, so they are one higher. All staged edits
    /// together become one new revision.
    pub fn revision(&self) -> u64 {
        self.base + 1 + u64::from(!self.staged.is_empty())
    }

    /// Applies the staged edits to the buffer as one undo step, unless the
    /// buffer changed since the call began.
    pub fn commit(self, buffer: &mut Buffer) -> Result<(), Refusal> {
        if buffer.revision() != self.base {
            return Err(Refusal::new(
                Status::StaleRevision,
                "the document changed while the plugin ran".to_owned(),
            ));
        }
        buffer
            .replace_all(self.staged)
            .map_err(|error| Refusal::new(Status::Internal, error.to_string()))
    }

    /// Checks the handle and the revision of a request.
    fn check(&self, handle: u64, revision: u64) -> Result<(), Refusal> {
        if Some(handle) != self.handle {
            return Err(stale_document());
        }
        if revision != self.revision() {
            return Err(Refusal::new(
                Status::StaleRevision,
                format!(
                    "revision {revision} is not the current one, {}",
                    self.revision()
                ),
            ));
        }
        Ok(())
    }

    /// `offset` if it is a character boundary of the text.
    fn boundary(&self, offset: u64) -> Result<usize, Refusal> {
        let invalid = |error: &EditError| Refusal::new(Status::InvalidArgument, error.to_string());
        let len = self.text.len();
        let offset = usize::try_from(offset).unwrap_or(usize::MAX);
        if offset > len {
            return Err(invalid(&EditError::OutOfBounds { offset, len }));
        }
        if !self.text.is_char_boundary(offset) {
            return Err(invalid(&EditError::NotCharBoundary { offset }));
        }
        Ok(offset)
    }

    /// What `range` holds of the text, at most `room` bytes.
    fn clamp(&self, range: &Range, room: usize) -> Result<ByteRange<usize>, Refusal> {
        let start = self.boundary(range.start)?;
        let end = usize::try_from(range.end).unwrap_or(usize::MAX);
        let mut end = end.min(self.text.len()).min(start.saturating_add(room));
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        Ok(start..end)
    }

    /// The chunk with the text at `place`.
    fn read(&self, place: ByteRange<usize>) -> Vec<u8> {
        let chunk = TextChunk {
            document: self.handle.unwrap_or(0),
            revision: self.revision(),
            start: place.start as u64,
            length: self.text.len() as u64,
            text: &self.text.slice(place),
        };
        chunk.write()
    }

    /// The replacements of `edit`, from the last to the first, so each is
    /// right in the text after the ones before it.
    fn replacements(&self, edit: &Edit) -> Result<Vec<(ByteRange<usize>, String)>, Refusal> {
        self.check(edit.document, edit.base_revision)?;
        let entries = edit.replacements.iter().rev();
        entries
            .map(|entry| {
                let range = self.boundary(entry.start)?..self.boundary(entry.end)?;
                Ok((range, entry.text.to_owned()))
            })
            .collect()
    }

    /// Stages checked replacements. One that keeps the text as it was stages
    /// nothing, as in the buffer, so the revision is the one after a commit.
    fn stage(&mut self, replacements: Vec<(ByteRange<usize>, String)>) -> EditResult {
        for (range, text) in replacements {
            // The length first: a copy of a long range would cost no fuel.
            if range.len() != text.len() || self.text.slice(range.clone()) != text {
                self.text.splice(range.clone(), &text);
                self.staged.push((range, text));
            }
        }
        EditResult {
            document: self.handle.unwrap_or(0),
            revision: self.revision(),
        }
    }
}

fn stale_document() -> Refusal {
    Refusal::new(
        Status::StaleHandle,
        "the document handle is not valid".to_owned(),
    )
}

/// One call into a plugin. Each host function checks the call handle, so a
/// handle that the plugin kept from an earlier call is refused.
#[derive(Debug)]
pub struct Call {
    handle: u64,
    /// The index of the plugin that runs.
    plugin: usize,
    manifest: Arc<Manifest>,
    /// What configuration grants the plugin; nothing until
    /// [`with_grants`](Self::with_grants).
    grants: Option<Arc<Grants>>,
    /// The identifiers that all plugins registered before this call, but for
    /// those of services.
    registered: Vec<String>,
    /// The services and the subscriptions that the plugin had before this
    /// call.
    services: Vec<Service>,
    subscribed: Vec<String>,
    /// The panels and surfaces that the plugin has, the ones of this call too.
    surfaces: Vec<OwnSurface>,
    /// The bytes of the trees that the plugin keeps in the host: those its
    /// surfaces show, and those it staged.
    trees_size: usize,
    input: Vec<u8>,
    transaction: Transaction,
    /// The host, which is here while the plugin runs.
    host: Option<PluginHost>,
    /// The result of the last request, if it succeeded.
    result: Option<Vec<u8>>,
    /// Why the last request failed.
    failure: Option<Refusal>,
    /// The message that the plugin set.
    message: Option<String>,
    /// The bytes of the commands and subscriptions that the plugin has, the
    /// ones of this call too.
    own_size: usize,
    /// What it wrote, if this call has an output.
    output: Option<Vec<u8>>,
    /// The most bytes of one message (R-014).
    message_limit: usize,
    /// The limit that the plugin exhausted.
    exhausted: Option<Limit>,
    /// The fuel left for the work of the host. A native plugin is not
    /// metered.
    fuel: Option<u64>,
    /// Whether the host's work needed more than that.
    out_of_fuel: bool,
    /// Whether this is the plugin's last call.
    deactivating: bool,
    api: &'static Api,
    /// The deprecated requests it made.
    deprecated: Vec<&'static Deprecation>,
}

/// How a host function ends: a number for the plugin, or a refusal.
pub type Answer<T> = Result<T, Refusal>;

impl Call {
    pub const fn new(
        handle: u64,
        manifest: Arc<Manifest>,
        registered: Vec<String>,
        input: Vec<u8>,
        document: Option<Document>,
    ) -> Self {
        Self {
            handle,
            plugin: 0,
            manifest,
            grants: None,
            registered,
            services: Vec::new(),
            subscribed: Vec::new(),
            input,
            transaction: Transaction {
                document,
                commands: Vec::new(),
                transforms: Vec::new(),
                highlighters: Vec::new(),
                surfaces: Vec::new(),
                trees: Vec::new(),
                services: Vec::new(),
                subscriptions: Vec::new(),
                events: Vec::new(),
                events_size: 0,
                styles: 0,
                spans: Vec::new(),
                rendering: None,
            },
            surfaces: Vec::new(),
            trees_size: 0,
            host: None,
            result: None,
            failure: None,
            message: None,
            own_size: 0,
            output: None,
            message_limit: MESSAGE_LIMIT,
            exhausted: None,
            fuel: None,
            out_of_fuel: false,
            deactivating: false,
            api: &API,
            deprecated: Vec::new(),
        }
    }

    /// The same call on a host with `api`.
    pub const fn with_api(mut self, api: &'static Api) -> Self {
        self.api = api;
        self
    }

    /// The same call of the plugin `plugin`, which continues `transaction`.
    pub fn continuing(mut self, plugin: usize, transaction: Transaction) -> Self {
        self.plugin = plugin;
        self.transaction = transaction;
        self
    }

    /// The same call of a plugin that has registered these commands,
    /// transforms, highlighters, surfaces and services and subscribed to these
    /// events.
    /// All of them together, with the ones staged, take no more room than one
    /// message.
    pub fn with_own(
        mut self,
        commands: &[Command],
        transforms: &[Transform],
        highlighters: &[Highlighter],
        surfaces: &[Surface],
        services: &[Service],
        subscriptions: &[String],
    ) -> Self {
        let Transaction {
            commands: new_commands,
            transforms: new_transforms,
            highlighters: new_highlighters,
            surfaces: new_surfaces,
            trees,
            services: new_services,
            subscriptions: new_subscriptions,
            ..
        } = &self.transaction;
        let commands = commands.iter().chain(own(self.plugin, new_commands));
        let transforms = transforms.iter().chain(own(self.plugin, new_transforms));
        let highlighters = highlighters
            .iter()
            .chain(own(self.plugin, new_highlighters));
        let surfaces = surfaces.iter().chain(own(self.plugin, new_surfaces));
        let services = services.iter().chain(own(self.plugin, new_services));
        let subscriptions = subscriptions
            .iter()
            .chain(own(self.plugin, new_subscriptions));
        self.own_size = commands.map(Command::size).sum::<usize>()
            + transforms.map(Transform::size).sum::<usize>()
            + highlighters.map(Highlighter::size).sum::<usize>()
            + surfaces.clone().map(Surface::size).sum::<usize>()
            + services.clone().map(|s| s.id.len()).sum::<usize>()
            + subscriptions.clone().map(String::len).sum::<usize>();
        self.services = services.cloned().collect();
        self.subscribed = subscriptions.cloned().collect();
        self.surfaces = surfaces.map(OwnSurface::from).collect();
        self.trees_size = self.surfaces.iter().map(|surface| surface.shown).sum();
        for tree in own(self.plugin, trees) {
            let mut surfaces = self.surfaces.iter_mut();
            if let Some(surface) = surfaces.find(|own| own.handle == tree.surface) {
                self.trees_size -= std::mem::take(&mut surface.shown);
            }
            self.trees_size += tree.size;
        }
        self
    }

    /// The same call for an invocation with an output (section 8.6).
    pub fn with_output(mut self) -> Self {
        self.output = Some(Vec::new());
        self
    }

    /// The same call with what configuration grants the plugin.
    pub fn with_grants(mut self, grants: Arc<Grants>) -> Self {
        self.grants = Some(grants);
        self
    }

    /// The same call with the host that makes it.
    pub fn with_host(mut self, host: PluginHost) -> Self {
        self.host = Some(host);
        self
    }

    /// Gives the host back.
    pub const fn take_host(&mut self) -> Option<PluginHost> {
        self.host.take()
    }

    /// The same call with messages of at most `bytes`.
    pub const fn with_message_limit(mut self, bytes: usize) -> Self {
        self.message_limit = bytes;
        self
    }

    /// The same call for `deactivate`, which may create nothing (section
    /// 8.8).
    pub const fn deactivating(mut self) -> Self {
        self.deactivating = true;
        self
    }

    pub const fn handle(&self) -> u64 {
        self.handle
    }

    pub const fn input_length(&self) -> usize {
        self.input.len()
    }

    /// The limit that the plugin exhausted, which fails the call whatever it
    /// returns.
    pub const fn exhausted(&self) -> Option<Limit> {
        self.exhausted
    }

    /// Gives the host's work `fuel` from now on.
    pub const fn set_fuel(&mut self, fuel: u64) {
        self.fuel = Some(fuel);
    }

    /// The fuel that is left, or `None` if the work needed more.
    pub const fn fuel(&self) -> Option<u64> {
        if self.out_of_fuel { None } else { self.fuel }
    }

    /// Whether the host's work needed more fuel than there was.
    pub const fn is_out_of_fuel(&self) -> bool {
        self.out_of_fuel
    }

    /// Takes the fuel for work, before the host does it.
    fn charge(&mut self, cost: u64) -> Answer<()> {
        let Some(fuel) = self.fuel else {
            return Ok(());
        };
        let Some(left) = fuel.checked_sub(cost) else {
            self.out_of_fuel = true;
            return Err(Refusal::new(
                Status::LimitExceeded,
                "the call has too little fuel left".to_owned(),
            ));
        };
        self.fuel = Some(left);
        Ok(())
    }

    /// The deprecated requests that the plugin made, also if they failed.
    pub fn deprecated(&self) -> &[&'static Deprecation] {
        &self.deprecated
    }

    /// Ends the call: its staged effects and the message the plugin set.
    pub fn finish(self) -> (Transaction, Option<String>) {
        (self.transaction, self.message)
    }

    /// Takes what the plugin wrote as its output.
    pub fn take_output(&mut self) -> Vec<u8> {
        self.output.take().unwrap_or_default()
    }

    /// Checks and stages the output of an invocation of `kind`. Returns what
    /// is left for the caller: the output that only a service has.
    pub fn stage_output(&mut self, kind: u32, output: Vec<u8>) -> Answer<Vec<u8>> {
        match kind {
            invoke::TRANSFORM => self.edit_output(&output)?,
            invoke::HIGHLIGHT => self.highlight_output(&output)?,
            invoke::RENDER => self.render_output(&output)?,
            _ => return Ok(output),
        }
        Ok(Vec::new())
    }

    /// Stages the tree that a `render` invocation wrote, like the input of a
    /// `surface_update` request. It is for the surface and the document that
    /// the plugin received (section 11.8).
    fn render_output(&mut self, output: &[u8]) -> Answer<()> {
        // Not a batch, which a request may be.
        if !output.starts_with(&RenderTree::MAGIC) {
            return RenderTree::read(output).map(drop);
        }
        self.charge_trees(output)?;
        let tree = RenderTree::read(output)?;
        let other = self.transaction.rendering.is_none_or(|rendering| {
            tree.surface != rendering.surface || (tree.document != 0) != rendering.document_bound
        });
        if other {
            return Err(Refusal::new(
                Status::InvalidArgument,
                "the tree is for another surface or document than the render".to_owned(),
            ));
        }
        self.stage_trees(&[tree], false)
    }

    /// Takes the fuel for reading trees, whose texts may overlap, so they can
    /// be far longer than the input, which is paid for.
    fn charge_trees(&mut self, input: &[u8]) -> Answer<()> {
        let more = tree_text_size(input).saturating_sub(input.len() as u64);
        self.charge(fuel_for(more))
    }

    fn surface_update(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        self.charge_trees(input)?;
        let Items { items, batch } = read_items::<RenderTree>(input)?;
        let mut surfaces = HashSet::new();
        for (index, tree) in items.iter().enumerate() {
            if !surfaces.insert(tree.surface) {
                let twice = "an earlier item has a tree for the same surface".to_owned();
                return Err(Refusal::new(Status::InvalidArgument, twice).in_item(index));
            }
        }
        self.stage_trees(&items, batch)?;
        Ok(Vec::new())
    }

    /// Stages trees of distinct surfaces, or none of them.
    fn stage_trees(&mut self, trees: &[RenderTree<'_>], batch: bool) -> Answer<()> {
        let nodes = trees.iter().map(|tree| tree.nodes.len() as u64);
        let look = trees.len() as u64 * self.surfaces.len() as u64;
        self.charge(nodes.sum::<u64>() * FUEL_PER_ITEM + look)?;
        let limit = self.message_limit.saturating_mul(TREE_ROOM);
        let mut replaced = 0;
        let mut added = 0_usize;
        let mut places = Vec::new();
        for (index, tree) in trees.iter().enumerate() {
            let place = self.check_tree(tree);
            let place = place.map_err(|refusal| item(batch, index, refusal))?;
            let text = tree.nodes.iter().map(|node| node.text.len()).sum();
            let size = tree_size(tree.nodes.len(), text);
            replaced += self.surfaces[place].shown;
            added = added.saturating_add(size);
            places.push((place, size));
        }
        // A batch counts as a whole, whatever the order of its trees.
        let kept = (self.trees_size - replaced).saturating_add(added);
        if kept > limit {
            return Err(Refusal::new(
                Status::LimitExceeded,
                format!("the trees of the plugin need more than {limit} bytes"),
            ));
        }
        self.trees_size = kept;
        for (tree, (place, size)) in trees.iter().zip(places) {
            self.surfaces[place].shown = 0;
            let nodes = tree.nodes.iter().map(|node| Node {
                kind: node.kind,
                parent: node.parent,
                style: usize::try_from(node.style).unwrap_or(usize::MAX),
                text: node.text.to_owned(),
            });
            let staged = StagedTree {
                surface: tree.surface,
                revision: tree.revision,
                size,
                tree: Tree {
                    // The buffer counts from 0.
                    revision: tree.revision.checked_sub(1),
                    nodes: nodes.collect(),
                },
            };
            self.transaction.trees.push((self.plugin, staged));
        }
        Ok(())
    }

    /// Checks what a tree names. Returns the place of its surface.
    fn check_tree(&self, tree: &RenderTree<'_>) -> Answer<usize> {
        let mut surfaces = self.surfaces.iter();
        let place = surfaces.position(|own| own.handle == tree.surface);
        let place = place.ok_or_else(|| {
            Refusal::new(
                Status::StaleHandle,
                "the surface handle is not valid".to_owned(),
            )
        })?;
        let styles = self.surfaces[place].styles;
        for (index, node) in tree.nodes.iter().enumerate() {
            if usize::try_from(node.style).map_or(true, |style| style >= styles) {
                return Err(Refusal::new(
                    Status::InvalidArgument,
                    format!(
                        "node {index} has style {}, but the surface has {styles}",
                        node.style
                    ),
                ));
            }
        }
        if tree.document != 0 {
            let document = self.transaction.document.as_ref();
            let document = document.ok_or_else(stale_document)?;
            document.check(tree.document, tree.revision)?;
        }
        Ok(place)
    }

    /// Stages the spans that a highlighter wrote, for the text that it
    /// received.
    fn highlight_output(&mut self, output: &[u8]) -> Answer<()> {
        let highlight = Highlight::read(output)?;
        self.charge(highlight.spans.len() as u64 * FUEL_PER_ITEM)?;
        let styles = self.transaction.styles;
        let mut known = Vec::new();
        for (index, &HighlightSpan { style, .. }) in highlight.spans.iter().enumerate() {
            let style = usize::try_from(style).unwrap_or(usize::MAX);
            if style >= styles {
                return Err(Refusal::new(
                    Status::InvalidArgument,
                    format!("span {index} has style {style}, but the highlighter has {styles}"),
                ));
            }
            known.push(style);
        }
        let document = self.transaction.document.as_ref();
        let document = document.ok_or_else(stale_document)?;
        document.check(highlight.document, highlight.revision)?;
        if !document.staged.is_empty() {
            return Err(Refusal::new(
                Status::StaleRevision,
                "the highlighter changed the text".to_owned(),
            ));
        }
        let spans = highlight.spans.iter().zip(known).map(|(span, style)| {
            Ok(StyledRange {
                range: document.boundary(span.start)?..document.boundary(span.end)?,
                style,
            })
        });
        self.transaction.spans = spans.collect::<Answer<_>>()?;
        Ok(())
    }

    /// Stages `output`, the edit that a transform wrote, like the input of an
    /// `edit` request (section 8.6).
    fn edit_output(&mut self, output: &[u8]) -> Answer<()> {
        // Not a batch, which a request may be.
        if !output.starts_with(&Edit::MAGIC) {
            return Edit::read(output).map(drop);
        }
        self.edit(output).map(drop)
    }

    fn check(&self, call: u64) -> Answer<()> {
        if call == self.handle {
            Ok(())
        } else {
            Err(stale_call())
        }
    }

    /// `input_read`: what there is to copy.
    pub fn input_read(&self, call: u64, offset: usize) -> Answer<&[u8]> {
        self.check(call)?;
        rest(&self.input, offset)
    }

    /// `result_read`: what there is to copy.
    pub fn result_read(&self, call: u64, offset: usize) -> Answer<&[u8]> {
        self.check(call)?;
        let result = self.result.as_ref().ok_or_else(|| {
            Refusal::new(
                Status::NotFound,
                "no request succeeded in this call".to_owned(),
            )
        })?;
        rest(result, offset)
    }

    /// `output_write`: appends to the output.
    pub fn output_write(&mut self, call: u64, data: &[u8]) -> Answer<()> {
        self.check(call)?;
        let limit = self.message_limit;
        let output = self.output.as_mut().ok_or_else(|| {
            Refusal::new(
                Status::InvalidArgument,
                "this call has no output".to_owned(),
            )
        })?;
        if data.len() > limit - output.len() {
            self.exhausted = Some(Limit::Message(limit));
            return Err(Refusal::new(
                Status::LimitExceeded,
                format!("the output is longer than {limit} bytes"),
            ));
        }
        output.extend(data);
        Ok(())
    }

    /// `error_set`.
    pub fn error_set(&mut self, call: u64, message: &[u8]) -> Answer<()> {
        self.check(call)?;
        if message.len() > MAX_ERROR_LENGTH {
            return Err(Refusal::new(
                Status::LimitExceeded,
                format!("the message is longer than {MAX_ERROR_LENGTH} bytes"),
            ));
        }
        self.message = Some(protocol_text(message)?.to_owned());
        Ok(())
    }

    /// `error_get`: the whole message, which the plugin gets only if it fits
    /// its buffer.
    pub fn error_get(&self, call: u64) -> Answer<String> {
        self.check(call)?;
        let message = self.failure.as_ref().map(Refusal::to_string);
        Ok(message.unwrap_or_default())
    }

    /// `is_cancelled`. Nothing cancels a command while it runs: the host
    /// waits for it.
    pub fn is_cancelled(&self, call: u64) -> Answer<bool> {
        self.check(call).map(|()| false)
    }

    /// `log`. The message is checked and dropped: Pleat has no local log
    /// before plan increment 14 (R-040).
    pub fn log(&self, call: u64, level: u32, message: &[u8]) -> Answer<()> {
        self.check(call)?;
        if !(1..=4).contains(&level) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                format!("there is no log level {level}"),
            ));
        }
        // A longer message is cut at a character boundary (section 6).
        let cut = &message[..message.len().min(MAX_LOG_LENGTH)];
        let whole = match std::str::from_utf8(cut) {
            Err(error) if cut.len() < message.len() && error.error_len().is_none() => {
                &cut[..error.valid_up_to()]
            }
            _ => cut,
        };
        protocol_text(whole).map(drop)
    }

    /// `request`: the length of the result. `input` is the refusal if the
    /// adapter found an argument outside the plugin's memory: that is a
    /// failed request too, with a message and no result.
    pub fn request(&mut self, call: u64, kind: u32, input: Answer<&[u8]>) -> Answer<usize> {
        self.check(call)?;
        self.result = None;
        self.failure = None;
        match input.and_then(|input| self.answer(kind, input)) {
            Ok(result) => Ok(self.result.insert(result).len()),
            Err(refusal) => Err(self.failure.insert(refusal).clone()),
        }
    }

    fn answer(&mut self, kind: u32, input: &[u8]) -> Answer<Vec<u8>> {
        let limit = self.message_limit;
        if input.len() > limit {
            self.exhausted = Some(Limit::Message(limit));
            return Err(Refusal::new(
                Status::LimitExceeded,
                format!("the input of a request is longer than {limit} bytes"),
            ));
        }
        if let Some(deprecation) = self.api.deprecation(kind) {
            if let Some(((major, minor), _)) = deprecation.removed {
                let Deprecation { name, instead, .. } = deprecation;
                return Err(Refusal::new(
                    Status::Unsupported,
                    format!("plugin API {major}.{minor} removed `{name}`: use `{instead}`"),
                ));
            }
            self.deprecated.push(deprecation);
        }
        let creates = [
            request::REGISTER,
            request::EVENT_SUBSCRIBE,
            request::JOB_SPAWN,
        ];
        if self.deactivating && creates.contains(&kind) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                "a plugin that stops can create nothing".to_owned(),
            ));
        }
        match kind {
            request::TEXT_READ => {
                self.grant("document.read")?;
                self.text_read(input)
            }
            request::EDIT => {
                self.grant("document.edit")?;
                self.edit(input)
            }
            request::SURFACE_UPDATE => {
                self.grant("ui.render")?;
                self.surface_update(input)
            }
            request::REGISTER => self.register(input),
            request::EVENT_SUBSCRIBE => {
                self.grant("events.subscribe")?;
                self.event_subscribe(input)
            }
            request::EVENT_PUBLISH => {
                self.grant("events.publish")?;
                self.event_publish(input)
            }
            request::SERVICE_FIND => {
                self.grant("services.call")?;
                self.service_find(input)
            }
            request::SERVICE_CALL => {
                self.grant("services.call")?;
                self.service_call(input)
            }
            // The other kinds of API 0.1 come with plan increment 12.
            _ => {
                if let Some(capability) = capability(kind) {
                    self.grant(capability)?;
                }
                Err(Refusal::new(
                    Status::Unsupported,
                    format!("this Pleat has no request {kind:#06x}"),
                ))
            }
        }
    }

    /// Checks that the manifest declares `capability` and configuration
    /// grants it (R-014).
    fn grant(&self, capability: &str) -> Answer<()> {
        let denied = |reason| Err(Refusal::new(Status::Denied, reason));
        let declared = &self.manifest.capabilities;
        if !declared.iter().any(|declared| declared == capability) {
            return denied(format!("the manifest does not declare `{capability}`"));
        }
        let grants = self.grants.as_ref();
        if !grants.is_some_and(|grants| grants.contains(capability)) {
            return denied(format!("configuration does not grant `{capability}`"));
        }
        Ok(())
    }

    fn text_read(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let Items { items, batch } = read_items::<Range>(input)?;
        self.charge(items.len() as u64 * FUEL_PER_ITEM)?;
        let in_batch = |index| move |refusal: Refusal| item(batch, index, refusal);
        let document = self.transaction.document.as_ref();
        for (index, range) in items.iter().enumerate() {
            let document = document.ok_or_else(stale_document);
            document
                .and_then(|document| {
                    // Revision 0 asks for the one the call sees.
                    let revision = match range.revision {
                        0 => document.revision(),
                        revision => revision,
                    };
                    document.check(range.document, revision)
                })
                .map_err(in_batch(index))?;
        }
        let document = document.ok_or_else(stale_document)?;
        // Every item gets its fixed part; the text shares the rest in order.
        let fixed = if batch { BATCH_SIZE } else { 0 } + items.len() * TextChunk::EMPTY_SIZE;
        // In a batch every item is a multiple of 8, so the room is one too and
        // the padding always fits.
        let limit = if batch {
            self.message_limit / 8 * 8
        } else {
            self.message_limit
        };
        let mut room = limit.checked_sub(fixed).ok_or_else(|| {
            Refusal::new(
                Status::LimitExceeded,
                format!(
                    "the result is longer than {} bytes, also without text",
                    self.message_limit
                ),
            )
        })?;
        let mut places = Vec::new();
        for (index, range) in items.iter().enumerate() {
            let place = document.clamp(range, room).map_err(in_batch(index))?;
            // The padding of an item counts too.
            room = room.saturating_sub(place.len().next_multiple_of(8));
            places.push(place);
        }
        // Nothing is read before all ranges are right and the result is paid
        // for.
        self.charge(fuel_for((limit - room) as u64))?;
        let document = self.transaction.document.as_ref();
        let document = document.ok_or_else(stale_document)?;
        let chunks = places.into_iter().map(|place| document.read(place));
        Ok(answer_items(batch, TextChunk::MAGIC, chunks.collect()))
    }

    fn edit(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        // Texts may overlap, so they can be far longer than the input, which
        // is paid for.
        let more = edit_text_size(input).saturating_sub(input.len() as u64);
        self.charge(fuel_for(more))?;
        let Items { items, batch } = read_items::<Edit>(input)?;
        let replacements = items.iter().map(|edit| edit.replacements.len() as u64);
        self.charge(replacements.sum::<u64>() * FUEL_PER_ITEM)?;
        let mut documents = HashSet::new();
        for (index, edit) in items.iter().enumerate() {
            if !documents.insert(edit.document) {
                let twice = "an earlier item edits the same document".to_owned();
                return Err(Refusal::new(Status::InvalidArgument, twice).in_item(index));
            }
        }
        // All items are checked before the first one is staged.
        let document = self.transaction.document.as_mut();
        let document = document.ok_or_else(|| item(batch, 0, stale_document()))?;
        let mut checked = Vec::new();
        for (index, edit) in items.iter().enumerate() {
            let replacements = document.replacements(edit);
            checked.push(replacements.map_err(|refusal| item(batch, index, refusal))?);
        }
        let results = checked
            .into_iter()
            .map(|replacements| document.stage(replacements).write());
        Ok(answer_items(batch, EditResult::MAGIC, results.collect()))
    }

    fn register(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let mut fields = Fields::new("the input of `register`", json::parse(utf8(input)?)?);
        let point = fields.string("point")?;
        let capabilities: &[&str] = match point.as_str() {
            "command" => &["commands.register"],
            "highlighter" => &["document.read"],
            "transform" => &["document.read", "document.edit"],
            "panel" | "surface" => &["ui.render"],
            "service" => &["services.provide"],
            _ => &[],
        };
        for capability in capabilities {
            self.grant(capability)?;
        }
        // The other extension points come with a later API.
        if capabilities.is_empty() {
            return Err(Refusal::new(
                Status::Unsupported,
                format!("this Pleat has no extension point {point:?}"),
            ));
        }
        let id = own_identifier(&self.manifest.id, fields.string("id")?)?;
        if point == "service" {
            let version = version(&fields.string("version")?)?;
            fields.end()?;
            return self.register_service(Service { id, version });
        }
        if point == "highlighter" {
            let languages = strings("languages", fields.required("languages")?)?;
            let styles = strings("styles", fields.required("styles")?)?;
            fields.end()?;
            return self.register_highlighter(Highlighter {
                id,
                languages,
                styles,
            });
        }
        let title = fields.string("title")?;
        if let Some(kind) = match point.as_str() {
            "panel" => Some(SurfaceKind::Panel),
            "surface" => Some(SurfaceKind::Surface),
            _ => None,
        } {
            return self.register_surface(kind, id, title, fields);
        }
        if point == "transform" {
            fields.end()?;
            self.check_new(&id)?;
            let transform = Transform { id, title };
            self.own_size = self.kept(transform.size())?;
            self.transaction.transforms.push((self.plugin, transform));
            return Ok(b"{}".to_vec());
        }
        // Checked only: shortcuts come with the shell (plan increment 12).
        match fields.optional("shortcut") {
            None | Some(json::Value::String(_)) => {}
            Some(_) => return Err(bad("`shortcut` is not a string".to_owned())),
        }
        fields.end()?;
        self.check_new(&id)?;
        let command = Command { id, title };
        self.own_size = self.kept(command.size())?;
        self.transaction.commands.push((self.plugin, command));
        Ok(b"{}".to_vec())
    }

    fn register_surface(
        &mut self,
        kind: SurfaceKind,
        id: String,
        title: String,
        mut fields: Fields,
    ) -> Answer<Vec<u8>> {
        let styles = strings("styles", fields.required("styles")?)?;
        let document_bound = match fields.optional("document_bound") {
            None => false,
            Some(json::Value::Bool(bound)) => bound,
            Some(_) => return Err(bad("`document_bound` is not true or false".to_owned())),
        };
        fields.end()?;
        check_styles(&styles)?;
        self.check_new(&id)?;
        let mut surface = Surface {
            id,
            title,
            kind,
            styles,
            document_bound,
            tree: None,
            handle: 0,
        };
        let own_size = self.kept(surface.size())?;
        let host = self.host.as_mut().ok_or_else(no_host)?;
        surface.handle = next(&mut host.next_handle);
        self.own_size = own_size;
        self.surfaces.push(OwnSurface::from(&surface));
        let result = format!(r#"{{"handle":"{:016x}"}}"#, surface.handle);
        self.transaction.surfaces.push((self.plugin, surface));
        Ok(result.into_bytes())
    }

    fn register_highlighter(&mut self, mut highlighter: Highlighter) -> Answer<Vec<u8>> {
        let languages = highlighter.languages.into_iter().map(identifier);
        highlighter.languages = languages.collect::<Answer<_>>()?;
        check_styles(&highlighter.styles)?;
        self.check_new(&highlighter.id)?;
        self.own_size = self.kept(highlighter.size())?;
        let staged = &mut self.transaction.highlighters;
        staged.push((self.plugin, highlighter));
        Ok(b"{}".to_vec())
    }

    fn register_service(&mut self, service: Service) -> Answer<Vec<u8>> {
        self.check_new(&service.id)?;
        self.own_size = self.kept(service.id.len())?;
        self.transaction.services.push((self.plugin, service));
        Ok(b"{}".to_vec())
    }

    /// Checks that nothing is registered as `id` (section 11.3).
    fn check_new(&mut self, id: &str) -> Answer<()> {
        let count = self.registered.len()
            + self.services.len()
            + self.transaction.commands.len()
            + self.transaction.transforms.len()
            + self.transaction.highlighters.len()
            + self.transaction.surfaces.len()
            + self.transaction.services.len();
        self.charge(count as u64)?;
        let Transaction {
            commands,
            transforms,
            highlighters,
            surfaces,
            services,
            ..
        } = &self.transaction;
        let known = self.registered.iter();
        let mut known = known
            .chain(owned(commands).map(|command| &command.id))
            .chain(owned(transforms).map(|transform| &transform.id))
            .chain(owned(highlighters).map(|highlighter| &highlighter.id))
            .chain(owned(surfaces).map(|surface| &surface.id))
            .chain(self.services.iter().map(|service| &service.id))
            .chain(owned(services).map(|service| &service.id));
        if known.any(|known| known == id) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                format!("{id:?} is registered already"),
            ));
        }
        Ok(())
    }

    fn service_find(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let object = json::parse(utf8(input)?)?;
        let mut fields = Fields::new("the input of `service_find`", object);
        let id = identifier(fields.string("service")?)?;
        let version = version_requirement(&fields.string("version")?)?;
        fields.end()?;
        let count = self.host.as_ref().map_or(0, PluginHost::service_count);
        self.charge(count as u64)?;
        let host = self.host.as_mut().ok_or_else(no_host)?;
        let (handle, provider, version) = host.find_service(self.plugin, &id, &version)?;
        let result = format!(
            r#"{{"handle":"{handle:016x}","provider":"{provider}","version":"{version}"}}"#
        );
        Ok(result.into_bytes())
    }

    fn service_call(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let text = utf8(input)?;
        let mut fields = Fields::new("the input of `service_call`", json::parse(text)?);
        let handle = json_handle(&fields.string("handle")?)?;
        let method = identifier(fields.string("method")?)?;
        let params = fields.required("params")?;
        fields.end()?;
        let params = self.wrapped(text, "params", &params)?;
        let call = ServiceCall {
            handle,
            method,
            params,
        };
        // The provider's call continues the transaction, with the host.
        let mut host = self.host.take().ok_or_else(no_host)?;
        let transaction = std::mem::take(&mut self.transaction);
        let (transaction, answer) =
            host.call_service(self.plugin, &call, self.message_limit, transaction);
        self.transaction = transaction;
        self.host = Some(host);
        answer
    }

    /// The text of `value`, the object at `key` of the message `json`, if the
    /// host can wrap it in a message of its own (section 11.1).
    fn wrapped(&self, json: &str, key: &str, value: &json::Value) -> Answer<String> {
        if !matches!(value, json::Value::Object(_)) {
            return Err(bad(format!("`{key}` is not an object")));
        }
        let too_much = |what: String| Err(Refusal::new(Status::LimitExceeded, what));
        if value.depth() > MAX_WRAPPED_DEPTH {
            return too_much(format!(
                "`{key}` nests deeper than {MAX_WRAPPED_DEPTH} levels"
            ));
        }
        let text = json::raw(json, key)
            .ok_or_else(|| Refusal::new(Status::Internal, format!("`{key}` cannot be read")))?;
        let room = wrapped_room(self.message_limit);
        if text.len() > room {
            return too_much(format!("`{key}` is longer than {room} bytes"));
        }
        Ok(text)
    }

    /// The bytes that the plugin keeps in the host with `more`, if it may.
    fn kept(&self, more: usize) -> Answer<usize> {
        let limit = self.message_limit;
        let kept = self.own_size + more;
        if kept <= limit {
            return Ok(kept);
        }
        Err(Refusal::new(
            Status::LimitExceeded,
            format!("what the plugin registers needs more than {limit} bytes"),
        ))
    }

    fn event_subscribe(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let object = json::parse(utf8(input)?)?;
        let mut fields = Fields::new("the input of `event_subscribe`", object);
        let name = identifier(fields.string("event")?)?;
        fields.end()?;
        // The only one of API 0.1 goes to the plugin whose job ended, without
        // a subscription (section 11.7).
        if name.starts_with(HOST_EVENTS) {
            return Err(Refusal::new(
                Status::NotFound,
                format!("no plugin can subscribe to an event {name:?} of Pleat"),
            ));
        }
        let staged = &self.transaction.subscriptions;
        let count = self.subscribed.len() + staged.len();
        self.charge(count as u64)?;
        // A second subscription changes nothing.
        let known = own(self.plugin, &self.transaction.subscriptions).any(|s| *s == name)
            || self.subscribed.contains(&name);
        if !known {
            self.own_size = self.kept(name.len())?;
            self.transaction.subscriptions.push((self.plugin, name));
        }
        Ok(b"{}".to_vec())
    }

    fn event_publish(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let text = utf8(input)?;
        let mut fields = Fields::new("the input of `event_publish`", json::parse(text)?);
        let name = own_identifier(&self.manifest.id, fields.string("event")?)?;
        let payload = fields.required("payload")?;
        fields.end()?;
        if name.starts_with(HOST_EVENTS) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                format!("{name:?} is the name of an event of Pleat"),
            ));
        }
        let payload = self.wrapped(text, "payload", &payload)?;
        let size = self.transaction.events_size + name.len() + payload.len();
        if size > self.message_limit {
            return Err(Refusal::new(
                Status::LimitExceeded,
                format!(
                    "the events of one call need more than {} bytes",
                    self.message_limit
                ),
            ));
        }
        self.transaction.events_size = size;
        let event = Event { name, payload };
        self.transaction.events.push((self.plugin, event));
        Ok(b"{}".to_vec())
    }
}

fn check_styles(styles: &[String]) -> Answer<()> {
    if styles.len() <= MAX_STYLES {
        return Ok(());
    }
    Err(Refusal::new(
        Status::LimitExceeded,
        format!("there are more than {MAX_STYLES} styles"),
    ))
}

/// The effects whose plugin's instance is still there.
fn owned<T>(staged: &[(usize, T)]) -> impl Iterator<Item = &T> {
    let staged = staged.iter().filter(|(owner, _)| *owner != NOBODY);
    staged.map(|(_, effect)| effect)
}

/// What of `staged` belongs to `plugin`.
fn own<T>(plugin: usize, staged: &[(usize, T)]) -> impl Iterator<Item = &T> + Clone {
    let own = staged.iter().filter(move |(index, _)| *index == plugin);
    own.map(|(_, effect)| effect)
}

/// A handle in JSON: exactly 16 lowercase hexadecimal digits (section 5).
fn json_handle(text: &str) -> Answer<u64> {
    let digit = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    let handle = Some(text).filter(|text| text.len() == 16 && text.bytes().all(digit));
    handle
        .and_then(|text| u64::from_str_radix(text, 16).ok())
        .ok_or_else(|| bad(format!("{text:?} is not a handle")))
}

/// Only a call that no host makes has none, as in the tests of this module.
fn no_host() -> Refusal {
    Refusal::new(Status::Internal, "the call has no host".to_owned())
}

/// The refusal of a call handle that is not the running call's.
pub fn stale_call() -> Refusal {
    Refusal::new(
        Status::StaleHandle,
        "the call handle is not valid".to_owned(),
    )
}

/// The capability of a request kind that the host does not answer yet.
const fn capability(kind: u32) -> Option<&'static str> {
    match kind {
        request::JOB_SPAWN | request::JOB_CANCEL => Some("jobs.spawn"),
        _ => None,
    }
}

/// `refusal`, with the index of its item if the input is a batch.
fn item(batch: bool, index: usize, refusal: Refusal) -> Refusal {
    if batch {
        refusal.in_item(index)
    } else {
        refusal
    }
}

/// The result of a request that takes one record or a batch.
fn answer_items(batch: bool, magic: [u8; 4], items: Vec<Vec<u8>>) -> Vec<u8> {
    if batch {
        write_batch(magic, &items)
    } else {
        items.into_iter().next().unwrap_or_default()
    }
}

/// What `source` holds from `offset` on.
fn rest(source: &[u8], offset: usize) -> Answer<&[u8]> {
    source.get(offset..).ok_or_else(|| {
        Refusal::new(
            Status::BadLength,
            format!("offset {offset} is past the end ({} bytes)", source.len()),
        )
    })
}

fn utf8(bytes: &[u8]) -> Answer<&str> {
    std::str::from_utf8(bytes)
        .map_err(|_| Refusal::new(Status::InvalidUtf8, "the text is not UTF-8".to_owned()))
}

/// Text that is not a document's: no byte order mark and no U+0000 (section
/// 3.3).
fn protocol_text(bytes: &[u8]) -> Answer<&str> {
    let text = utf8(bytes)?;
    if text.starts_with('\u{feff}') || text.contains('\0') {
        return Err(Refusal::new(
            Status::InvalidArgument,
            "the text has a byte order mark or a U+0000".to_owned(),
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
