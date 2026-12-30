//! One call into a plugin and the host functions it may use
//! (`docs/abi/v1.md`, section 8). It works on byte slices and knows no
//! runtime, so each adapter (WASM, native) gives a plugin the same rules.
//!
//! The effects of a call are staged in its [`Transaction`]; the host commits
//! them only after the call succeeded (section 8.8).

mod document;
mod folders;
mod marks;
mod messages;
mod parts;
mod reading;
mod register;
mod settings;
mod storage;
mod transaction;
mod trees;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pleat_plugin_api::{
    MAX_ERROR_LENGTH, MAX_LOG_LENGTH, MESSAGE_LIMIT, Refusal, Status, invoke, request,
};
use pleat_strings::plugins as strings;

use crate::grants::Grants;
use crate::limits::{Limit, Limits};
use crate::manifest::{Command, FileType, Highlighter, Manifest, Renderer, Transform};
use crate::roots::Roots;
use crate::surfaces::{OwnSurface, Surface};
use crate::versions::{API, Api, Deprecation};
use crate::{
    Active, Handles, Highlights, PluginHost, Service, Storages, Theme, Values, View,
    WorkspaceProvider,
};

use transaction::own;

pub use document::Document;
pub use marks::{Highlighting, Mark};
pub use messages::{check_wrapped, wrapped_room};
pub use reading::Reading;
pub use settings::MAX_VALUE_DEPTH;
pub use transaction::{Event, ServiceCall, StagedJob, Transaction};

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

/// What a call is for, where that changes what it can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    /// The plugin's last call: it can create nothing.
    Deactivate,
    /// The user asked for it, so it can show a document.
    User,
    Other,
}

/// The capability that every request of this kind needs. An extension point has
/// its own ones.
const fn capability_of(kind: u32) -> Option<&'static str> {
    match kind {
        request::TEXT_READ
        | request::DOCUMENT_SELECT
        | request::HIGHLIGHT_RESUME
        | request::HIGHLIGHT_KEEP => Some("document.read"),
        request::EDIT => Some("document.edit"),
        request::SURFACE_UPDATE => Some("ui.render"),
        request::EVENT_SUBSCRIBE => Some("events.subscribe"),
        request::EVENT_PUBLISH => Some("events.publish"),
        request::SERVICE_FIND | request::SERVICE_CALL => Some("services.call"),
        request::JOB_SPAWN | request::JOB_CANCEL => Some("jobs.spawn"),
        request::STORAGE_GET | request::STORAGE_SET => Some("storage.private"),
        request::WORKSPACE_ROOTS
        | request::FOLDER_READ
        | request::FILE_READ
        | request::DOCUMENT_OPEN => Some("workspace.read"),
        _ => None,
    }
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
    /// The plugin's own settings.
    values: Arc<Values>,
    /// What all plugins keep.
    storages: Storages,
    /// The folders of the window that it can read.
    roots: Roots,
    /// The identifiers that all plugins registered before this call, but for
    /// those of services.
    registered: Vec<String>,
    /// The services and the subscriptions that the plugin had before this
    /// call.
    services: Vec<Service>,
    subscribed: Vec<String>,
    /// The panels, surfaces and views that the plugin has, the ones of this call
    /// too.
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
    /// What it is for, where that changes what it can do.
    purpose: Purpose,
    /// Gives handles to what it creates.
    handles: Handles,
    /// The job that it runs, if it does.
    job: Option<u64>,
    /// Whether it has the fuel of work that nobody waits for.
    has_background_fuel: bool,
    /// Whether it is cancelled, for a call beside the user.
    cancelled: Option<Arc<AtomicBool>>,
    /// The jobs of the plugin that wait, each with its bytes.
    jobs: Vec<(u64, usize)>,
    /// Those of them that it cancelled.
    cancelled_jobs: CancelledJobs,
    /// Whether it reads a file or a folder now.
    reading: Reading,
    api: &'static Api,
    /// The deprecated requests it made.
    deprecated: Vec<&'static Deprecation>,
}

/// How a host function ends: a number for the plugin, or a refusal.
pub type Answer<T> = Result<T, Refusal>;

/// The jobs that a call has cancelled, until the host takes them.
#[derive(Clone, Debug)]
pub struct CancelledJobs(Arc<Mutex<Option<Vec<u64>>>>);

impl Default for CancelledJobs {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Some(Vec::new()))))
    }
}

impl CancelledJobs {
    fn lock(&self) -> MutexGuard<'_, Option<Vec<u64>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns whether the host still takes it.
    fn push(&self, handle: u64) -> bool {
        let mut jobs = self.lock();
        jobs.as_mut().map(|jobs| jobs.push(handle)).is_some()
    }

    pub fn take(&self) -> Vec<u64> {
        self.lock().take().unwrap_or_default()
    }
}

impl Call {
    pub fn new(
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
            values: Arc::new(Values::new()),
            storages: Storages::default(),
            roots: Roots::default(),
            registered,
            services: Vec::new(),
            subscribed: Vec::new(),
            input,
            transaction: Transaction {
                document,
                commands: Vec::new(),
                transforms: Vec::new(),
                highlighters: Vec::new(),
                file_types: Vec::new(),
                renderers: Vec::new(),
                themes: Vec::new(),
                workspace_providers: Vec::new(),
                surfaces: Vec::new(),
                trees: Vec::new(),
                services: Vec::new(),
                subscriptions: Vec::new(),
                events: Vec::new(),
                jobs: Vec::new(),
                events_size: 0,
                stored: BTreeMap::new(),
                highlighting: None,
                found: Highlights::default(),
                rendering: None,
                outline: None,
                answer: None,
                question: None,
                workspaces: None,
                showing: None,
                selected_at: None,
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
            purpose: Purpose::Other,
            handles: Handles::default(),
            job: None,
            has_background_fuel: false,
            cancelled: None,
            jobs: Vec::new(),
            cancelled_jobs: CancelledJobs::default(),
            reading: Reading::default(),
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

    /// The same call of a plugin that has registered and subscribed to what
    /// `active` holds, and shows `views`.
    /// All of it together, with what is staged, takes no more room than one
    /// message.
    pub fn with_own(mut self, active: &Active, views: &[View]) -> Self {
        let Active {
            commands,
            transforms,
            highlighters,
            file_types,
            renderers,
            themes,
            workspace_providers,
            surfaces,
            services,
            subscriptions,
            ..
        } = active;
        let Transaction {
            commands: new_commands,
            transforms: new_transforms,
            highlighters: new_highlighters,
            file_types: new_file_types,
            renderers: new_renderers,
            themes: new_themes,
            workspace_providers: new_providers,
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
        let file_types = file_types.iter().chain(own(self.plugin, new_file_types));
        let renderers = renderers.iter().chain(own(self.plugin, new_renderers));
        let themes = themes.iter().chain(own(self.plugin, new_themes));
        let providers = workspace_providers.iter();
        let providers = providers.chain(own(self.plugin, new_providers));
        let surfaces = surfaces.iter().chain(own(self.plugin, new_surfaces));
        let services = services.iter().chain(own(self.plugin, new_services));
        let subscriptions = subscriptions
            .iter()
            .chain(own(self.plugin, new_subscriptions));
        self.own_size = commands.map(Command::size).sum::<usize>()
            + transforms.map(Transform::size).sum::<usize>()
            + highlighters.map(Highlighter::size).sum::<usize>()
            + file_types.map(FileType::size).sum::<usize>()
            + renderers.map(Renderer::size).sum::<usize>()
            + themes.map(Theme::size).sum::<usize>()
            + providers.map(WorkspaceProvider::size).sum::<usize>()
            + surfaces.clone().map(Surface::size).sum::<usize>()
            + services.clone().map(|s| s.id.len()).sum::<usize>()
            + subscriptions.clone().map(String::len).sum::<usize>();
        self.services = services.cloned().collect();
        self.subscribed = subscriptions.cloned().collect();
        let views = views.iter().filter(|view| view.plugin == self.plugin);
        let views = views.filter_map(OwnSurface::of_view);
        self.surfaces = surfaces.map(OwnSurface::from).chain(views).collect();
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

    /// The same call with the settings of the plugin's own.
    pub fn with_values(mut self, values: Arc<Values>) -> Self {
        self.values = values;
        self
    }

    /// The same call of a plugin that keeps its values in `storages`.
    pub fn with_storages(mut self, storages: Storages) -> Self {
        self.storages = storages;
        self
    }

    /// The same call in a window with these folders.
    pub fn with_roots(mut self, roots: Roots) -> Self {
        self.roots = roots;
        self
    }

    /// The same call, which gives out handles of `handles`.
    pub fn with_handles(mut self, handles: Handles) -> Self {
        self.handles = handles;
        self
    }

    /// The same call of a plugin whose jobs `queued` wait.
    pub fn with_jobs(mut self, queued: Vec<(u64, usize)>) -> Self {
        self.jobs = queued;
        self
    }

    /// The same call for the job `handle`.
    pub const fn for_job(mut self, handle: u64) -> Self {
        self.job = Some(handle);
        self.with_background_fuel()
    }

    /// The same call for work that runs while the user goes on, such as a
    /// render.
    pub const fn with_background_fuel(mut self) -> Self {
        self.has_background_fuel = true;
        self
    }

    /// The same call on another thread than the windows', until `cancelled`.
    pub fn beside(mut self, cancelled: Arc<AtomicBool>) -> Self {
        self.cancelled = Some(cancelled);
        self
    }

    /// The jobs that waited and that the plugin cancelled. That holds also if
    /// this call never returns.
    pub fn cancelled_jobs(&self) -> CancelledJobs {
        self.cancelled_jobs.clone()
    }

    /// Whether it reads a file or a folder, also if it never returns.
    pub fn reading(&self) -> Reading {
        self.reading.clone()
    }

    /// The fuel that it may use of `limits`.
    pub const fn fuel_limit(&self, limits: &Limits) -> u64 {
        if self.has_background_fuel {
            limits.background_fuel
        } else {
            limits.fuel
        }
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
        self.purpose = Purpose::Deactivate;
        self
    }

    pub const fn asked_for(mut self) -> Self {
        self.purpose = Purpose::User;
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
                strings::reason::LITTLE_FUEL.to_owned(),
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
            invoke::OUTLINE => self.outline_output(&output)?,
            invoke::WORKSPACE => self.workspace_output(&output)?,
            _ => return Ok(output),
        }
        Ok(Vec::new())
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
        let result = self
            .result
            .as_ref()
            .ok_or_else(|| Refusal::new(Status::NotFound, strings::reason::NO_RESULT.to_owned()))?;
        rest(result, offset)
    }

    /// `output_write`: appends to the output.
    pub fn output_write(&mut self, call: u64, data: &[u8]) -> Answer<()> {
        self.check(call)?;
        self.cancelled()?;
        let limit = self.message_limit;
        let output = self.output.as_mut().ok_or_else(|| {
            Refusal::new(
                Status::InvalidArgument,
                strings::reason::NO_OUTPUT.to_owned(),
            )
        })?;
        if data.len() > limit - output.len() {
            self.exhausted = Some(Limit::Message(limit));
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::output_too_long(&limit),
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
                strings::reason::message_too_long(&MAX_ERROR_LENGTH),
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
        self.check(call).map(|()| self.cancelled().is_err())
    }

    fn cancelled(&self) -> Answer<()> {
        match &self.cancelled {
            Some(cancelled) if cancelled.load(Ordering::Relaxed) => Err(Refusal::new(
                Status::Cancelled,
                strings::reason::CALL_CANCELLED.to_owned(),
            )),
            _ => Ok(()),
        }
    }

    /// `log`. The message is checked and dropped: Pleat has no local log
    /// before plan increment 14 (R-040).
    pub fn log(&self, call: u64, level: u32, message: &[u8]) -> Answer<()> {
        self.check(call)?;
        if !(1..=4).contains(&level) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::no_log_level(&level),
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
        let input = self.cancelled().and(input);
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
                strings::reason::input_too_long(&limit),
            ));
        }
        if let Some(deprecation) = self.api.deprecation(kind) {
            if let Some(((major, minor), _)) = deprecation.removed {
                let Deprecation { name, instead, .. } = deprecation;
                return Err(Refusal::new(
                    Status::Unsupported,
                    strings::reason::removed(&major, &minor, &name, &instead),
                ));
            }
            self.deprecated.push(deprecation);
        }
        let creates = [
            request::REGISTER,
            request::EVENT_SUBSCRIBE,
            request::JOB_SPAWN,
        ];
        if self.purpose == Purpose::Deactivate && creates.contains(&kind) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::STOPS.to_owned(),
            ));
        }
        if let Some(capability) = capability_of(kind) {
            self.grant(capability)?;
        }
        match kind {
            request::TEXT_READ => self.text_read(input),
            request::EDIT => self.edit(input),
            request::SURFACE_UPDATE => self.surface_update(input),
            request::REGISTER => self.register(input),
            request::SETTINGS_GET => self.settings_get(input),
            request::EVENT_SUBSCRIBE => self.event_subscribe(input),
            request::EVENT_PUBLISH => self.event_publish(input),
            request::SERVICE_FIND => self.service_find(input),
            request::SERVICE_CALL => self.service_call(input),
            request::JOB_SPAWN => self.job_spawn(input),
            request::JOB_CANCEL => self.job_cancel(input),
            request::STORAGE_GET => self.storage_get(input),
            request::STORAGE_SET => self.storage_set(input),
            request::WORKSPACE_ROOTS => self.workspace_roots(input),
            request::FOLDER_READ => self.folder_read(input),
            request::FILE_READ => self.file_read(input),
            request::DOCUMENT_OPEN => self.document_open(input),
            request::DOCUMENT_SELECT => self.document_select(input),
            request::HIGHLIGHT_RESUME => self.highlight_resume(input),
            request::HIGHLIGHT_KEEP => self.highlight_keep(input),
            _ => Err(Refusal::new(
                Status::Unsupported,
                strings::reason::no_request(&format_args!("{kind:#06x}")),
            )),
        }
    }

    /// Checks that the manifest declares `capability` and configuration
    /// grants it (R-014).
    fn grant(&self, capability: &str) -> Answer<()> {
        let denied = |reason| Err(Refusal::new(Status::Denied, reason));
        let declared = &self.manifest.capabilities;
        if !declared.iter().any(|declared| declared == capability) {
            return denied(strings::reason::not_declared(&capability));
        }
        let grants = self.grants.as_ref();
        if !grants.is_some_and(|grants| grants.contains(capability)) {
            return denied(strings::reason::not_granted(&capability));
        }
        Ok(())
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
            strings::reason::registers_too_much(&limit),
        ))
    }
}

/// The refusal of a call handle that is not the running call's.
pub fn stale_call() -> Refusal {
    Refusal::new(Status::StaleHandle, strings::reason::STALE_CALL.to_owned())
}

/// `refusal`, with the index of its item if the input is a batch.
fn item(batch: bool, index: usize, refusal: Refusal) -> Refusal {
    if batch {
        refusal.in_item(index)
    } else {
        refusal
    }
}

/// What `source` holds from `offset` on.
fn rest(source: &[u8], offset: usize) -> Answer<&[u8]> {
    source.get(offset..).ok_or_else(|| {
        Refusal::new(
            Status::BadLength,
            strings::reason::past_the_end(&offset, &source.len()),
        )
    })
}

fn utf8(bytes: &[u8]) -> Answer<&str> {
    std::str::from_utf8(bytes).map_err(|_| {
        Refusal::new(
            Status::InvalidUtf8,
            strings::reason::TEXT_NOT_UTF_8.to_owned(),
        )
    })
}

/// Text that is not a document's: no byte order mark and no U+0000 (section
/// 3.3).
fn protocol_text(bytes: &[u8]) -> Answer<&str> {
    let text = utf8(bytes)?;
    if text.starts_with('\u{feff}') || text.contains('\0') {
        return Err(Refusal::new(
            Status::InvalidArgument,
            strings::reason::MARK_OR_NUL.to_owned(),
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
