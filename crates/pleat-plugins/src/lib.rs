//! Plugin host of Pleat (plan increments 4c and 9; spec R-012, R-013, R-015,
//! R-019, R-020, R-021, R-022, R-025).
//!
//! Before any plugin code loads, the host reads every [`Manifest`] from its
//! file, refuses one that is malformed or made for another version, checks
//! that the user trusts the file (R-025), and resolves the dependencies. A
//! plugin starts with the host, or on its first trigger if it is lazy, after
//! the plugins it requires. It runs through the plugin ABI v1
//! (`docs/abi/v1.md`): it registers its commands when it is activated, and a
//! command reads and edits the document through host requests. The edits of
//! one call are staged, and the host makes them as one undo step after the
//! call succeeded, or not at all.
//!
//! WASM plugins run in Wasmi behind an internal runtime trait, so another
//! runtime can replace it and no Wasmi type appears in this crate's public
//! interface. The Wasmi engine is created only when the first WASM plugin
//! starts. Native plugins are libraries that run as part of Pleat, so they
//! need the user's explicit trust; `pleat-native` holds the unsafe code.
//!
//! Each call of a WASM plugin gets a budget of fuel, and its memory, tables
//! and messages have limits (R-014). A plugin that exhausts one is stopped,
//! and a new instance takes its place, as after a trap.
//!
//! A plugin gets only the capabilities that its manifest declares and
//! configuration grants (R-014).
//!
//! A plugin that fails three times within ten minutes is disabled until the
//! user enables it again ([`Quarantine`], R-022).
//!
//! Plugins that do not know each other exchange events (R-018). What a call
//! publishes is delivered after it succeeded, before the host returns. They
//! also call each other's services, inside the caller's call and transaction:
//! the host moves into each running call, so a call can run another plugin.
//!
//! A plugin may also register text transforms, which get the selected text and
//! answer with an edit, and highlighters, which answer with styled spans
//! (R-016). It describes panels and custom surfaces as trees that the host
//! draws (R-017).
//!
//! Not here yet: cancellation, jobs and settings (plan increment 12).

mod call;
mod grants;
mod graph;
mod json;
mod limits;
mod manifest;
mod native;
mod quarantine;
mod section;
mod services;
mod surfaces;
mod trust;
mod versions;
mod wasm;

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use pleat_kernel::{Buffer, TextStorage};
use pleat_plugin_api::{
    Command as CommandInput, HighlightRequest, Transform as TransformInput, invoke,
};

use call::{Call, Document, Event, Transaction, wrapped_room};
use graph::Graph;
use section::Target;
use services::ServiceHandle;
use versions::{API, Api, Deprecation};
use wasm::WasmiRuntime;

pub use grants::Grants;
pub use graph::{DependencyProblem, Unavailable};
pub use limits::{Limit, Limits};
pub use manifest::{Command, Dependency, Highlighter, Kind, Manifest, Service, Transform};
pub use pleat_plugin_api::{ImageFolder, NodeKind, Refusal, Status};
pub use quarantine::Quarantine;
pub use surfaces::{Node, RenderReason, Surface, SurfaceKind, Tree};
pub use trust::{Digest, Distrust, ParseError, Policy, Publisher};

/// The most event calls after one action of the user. Each has its own fuel,
/// so without this two plugins that answer each other's events would never
/// end. Together they get as much as one background job.
const MAX_EVENT_CALLS: usize = 100;

/// What a highlighter says about the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlights {
    /// The revision of the buffer that the ranges are for. The buffer has a
    /// newer one if an event that followed made a plugin edit it: the ranges
    /// are of no use then (R-036).
    pub revision: u64,
    /// The styled ranges, sorted. None is empty and no two overlap, and each
    /// begins and ends on a character boundary. The text between them has no
    /// style.
    pub spans: Vec<StyledRange>,
}

/// A range of the document with a style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledRange {
    /// The bytes.
    pub range: Range<usize>,
    /// The index of the style in [`Highlighter::styles`].
    pub style: usize,
}

/// Why a plugin could not load or run. Its call changed nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    /// The host refused the plugin before it ran any of its code.
    Refused(Refusal),
    /// The module is not valid WASM, or the module or library cannot load.
    Load(String),
    /// The module or library does not export this item with the type the ABI names.
    MissingExport(&'static str),
    /// The plugin trapped.
    Trap(String),
    /// The plugin exhausted this limit, so the host stopped it.
    Limit(Limit),
    /// The plugin returned an error.
    Failed {
        /// The status it returned.
        status: i32,
        /// The message it set; empty if it set none.
        message: String,
    },
    /// A plugin that it requires did not start.
    Dependency {
        /// The other plugin.
        id: String,
        /// Why that one did not start.
        reason: Box<Self>,
    },
    /// No plugin has registered this command.
    UnknownCommand(String),
    /// No plugin has registered this text transform.
    UnknownTransform(String),
    /// No plugin has registered this highlighter for this language.
    UnknownHighlighter {
        /// The highlighter.
        id: String,
        /// The language.
        language: String,
    },
    /// No plugin has registered this panel or surface.
    UnknownSurface(String),
    /// The selection is longer than the plugin can receive in one message of
    /// at most this many bytes.
    SelectionTooLong(usize),
    /// The plugin of the command is disabled because it failed too often.
    Quarantined,
    /// The plugin's edits could not be made.
    Commit(Refusal),
    /// The output is not what the ABI allows: the JSON object of a service,
    /// the edit of a transform, the spans of a highlighter, or a render tree.
    Output(Refusal),
}

impl PluginError {
    /// Whether the host stopped the plugin: it trapped or used up a limit,
    /// also with its output. That counts towards quarantine and makes a WASM
    /// plugin start anew, unlike an error that it returned.
    const fn stopped_plugin(&self) -> bool {
        matches!(self, Self::Trap(_) | Self::Limit(_))
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => write!(formatter, "the plugin was refused: {refusal}"),
            Self::Load(reason) => write!(formatter, "the plugin did not load: {reason}"),
            Self::MissingExport(name) => write!(
                formatter,
                "the plugin does not export `{name}` with the type of plugin ABI 1"
            ),
            Self::Trap(reason) => write!(formatter, "the plugin trapped: {reason}"),
            Self::Limit(limit) => {
                write!(formatter, "the plugin used more than its limit of {limit}")
            }
            Self::Failed { status, message } if message.is_empty() => {
                write!(formatter, "the plugin returned error {status}")
            }
            Self::Failed { status, message } => {
                write!(formatter, "the plugin returned error {status}: {message}")
            }
            Self::Dependency { id, reason } => {
                write!(formatter, "it requires {id}, which did not start: {reason}")
            }
            Self::UnknownCommand(id) => {
                write!(formatter, "no plugin has registered the command {id:?}")
            }
            Self::UnknownTransform(id) => {
                write!(formatter, "no plugin has registered the transform {id:?}")
            }
            Self::UnknownHighlighter { id, language } => write!(
                formatter,
                "no plugin has registered the highlighter {id:?} for {language:?}"
            ),
            Self::UnknownSurface(id) => {
                write!(formatter, "no plugin has registered the surface {id:?}")
            }
            Self::SelectionTooLong(limit) => write!(
                formatter,
                "the selection does not fit in the plugin's message limit of {limit} bytes"
            ),
            Self::Quarantined => formatter.write_str(QUARANTINED),
            Self::Output(refusal) => write!(formatter, "the plugin's output is wrong: {refusal}"),
            Self::Commit(refusal) => {
                write!(formatter, "the plugin's edits could not be made: {refusal}")
            }
        }
    }
}

impl std::error::Error for PluginError {}

/// What the user reads about a plugin in quarantine.
const QUARANTINED: &str = "the plugin is disabled because it failed 3 times in 10 minutes. \
     To enable it, close Pleat and remove it from data/quarantine.toml";

/// Compiles the code of plugins of one kind.
trait Runtime {
    /// Compiles a plugin whose manifest was accepted. Runs none of its code.
    fn compile(&mut self, file: &[u8]) -> Result<Rc<dyn Code>, PluginError>;

    /// How many engines it has created.
    fn engines_created(&self) -> usize;

    /// How many stores it has created: one for each plugin it tried to load.
    fn stores_created(&self) -> usize;
}

/// The compiled code of one plugin, which every instance of it shares.
trait Code {
    /// Creates an instance to run within `limits`. Runs none of its code.
    fn load(&self, limits: Limits) -> Result<Box<dyn Program>, PluginError>;
}

/// The loaded code of one plugin.
trait Program {
    /// Calls a function of the plugin. Gives the call back, and the status
    /// the function returned, or why it did not return, and the fuel it used.
    fn call(&mut self, function: Function, call: Call) -> (Call, Result<i32, Stop>, u64);
}

/// Why a plugin function did not return.
#[derive(Debug)]
enum Stop {
    /// It trapped.
    Trap(String),
    /// It exhausted a limit.
    Limit(Limit),
}

/// The functions of a plugin that the host calls.
#[derive(Clone, Copy, Debug)]
enum Function {
    /// `activate`.
    Activate,
    /// `invoke` with this kind.
    Invoke(u32),
    /// `deactivate`.
    Deactivate,
}

/// When a plugin starts (R-015).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Never.
    Disabled,
    /// With the host.
    Eager,
    /// On the first of the triggers in its manifest, or when a plugin that
    /// requires it starts.
    Lazy,
}

/// What configuration says about one plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// When it starts.
    pub mode: Mode,
    /// The SHA-256 of its file, recorded when the user installed it.
    pub digest: Option<Digest>,
    /// Whether the user trusts it, with that SHA-256, to run as native code
    /// outside the sandbox. It means nothing for a WASM plugin.
    pub native_trusted: bool,
    /// How much it may use.
    pub limits: Limits,
    /// What it may do. This binds the requests of a native plugin too, but
    /// its code can do anything that Pleat can.
    pub grants: Grants,
}

/// Something that starts the lazy plugins whose manifest names it (R-015).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger<'a> {
    /// The command with this identifier runs.
    Command(&'a str),
    /// A document in this language opens.
    Language(&'a str),
    /// A file with this extension opens.
    Extension(&'a str),
    /// This view mode opens.
    View(&'a str),
    /// The service with this identifier is used.
    Service(&'a str),
}

/// As the manifest writes it.
impl fmt::Display for Trigger<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, value) = match self {
            Self::Command(id) => ("command", id),
            Self::Language(id) => ("language", id),
            Self::Extension(extension) => ("extension", extension),
            Self::View(mode) => ("view", mode),
            Self::Service(id) => ("service", id),
        };
        write!(formatter, "on_{kind}:{value}")
    }
}

/// An installed plugin that the host has not read yet.
#[derive(Clone, Debug)]
pub struct PluginFile {
    /// The file's name, for the diagnostic if its manifest is refused.
    pub name: String,
    /// Where the file is.
    pub path: PathBuf,
    /// What the file holds.
    pub bytes: Vec<u8>,
    /// What the `.minisig` next to it holds, if there is one.
    pub signature: Option<Vec<u8>>,
}

/// Something about one plugin that the user should know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// The plugin's identifier, or the name of its file if the manifest was
    /// refused.
    pub plugin: String,
    /// What happened.
    pub problem: Problem,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.plugin, self.problem)
    }
}

/// What a [`Diagnostic`] is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The manifest was refused, so the plugin does not load.
    Refused(Refusal),
    /// The file is not trusted, so the plugin does not load.
    Untrusted(Distrust),
    /// It failed too often, so it is disabled until the user enables it
    /// again (R-022).
    Quarantined,
    /// Something is wrong with its dependencies.
    Dependency(DependencyProblem),
    /// It did not start. The next trigger tries again.
    Start(PluginError),
    /// The host stopped it in a call, and it did not start again. The next
    /// action of the user tries again.
    Restart(PluginError),
    /// It failed when it was told to stop. It is stopped all the same.
    Stop(PluginError),
    /// It failed on the event with this name.
    Event(String, PluginError),
    /// It did not get the event with this name, whose payload is longer than
    /// its message limit allows.
    EventTooLong(String),
    /// It failed when another plugin called the service with this name.
    Service(String, PluginError),
    /// It published this event, but too many followed from one action, so
    /// Pleat dropped this one and the ones after it.
    TooManyEvents(String),
    /// It uses a host request that a later plugin API will not have. Said
    /// once each time the plugin starts.
    Deprecated {
        /// The request.
        request: &'static str,
        /// What the plugin should use.
        instead: &'static str,
        /// The first plugin API that says so, major and minor.
        since: (u64, u64),
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => PluginError::Refused(refusal.clone()).fmt(formatter),
            Self::Untrusted(reason) => {
                write!(formatter, "the plugin does not load: {reason}")
            }
            Self::Quarantined => formatter.write_str(QUARANTINED),
            Self::Dependency(problem) => problem.fmt(formatter),
            Self::Start(error) => write!(formatter, "the plugin did not start: {error}"),
            Self::Restart(error) => {
                write!(
                    formatter,
                    "the plugin stopped and did not start again: {error}"
                )
            }
            Self::Stop(error) => write!(formatter, "the plugin failed as it stopped: {error}"),
            Self::Event(name, error) => {
                write!(
                    formatter,
                    "the plugin failed on the event {name:?}: {error}"
                )
            }
            Self::Service(name, error) => {
                write!(
                    formatter,
                    "the plugin failed as the service {name:?}: {error}"
                )
            }
            Self::EventTooLong(name) => write!(
                formatter,
                "the plugin did not get the event {name:?}, which is longer than its messages may be"
            ),
            Self::TooManyEvents(name) => write!(
                formatter,
                "Pleat dropped the event {name:?} and the ones after it: more than \
                 {MAX_EVENT_CALLS} event calls followed from one action"
            ),
            Self::Deprecated {
                request,
                instead,
                since: (major, minor),
            } => write!(
                formatter,
                "the plugin uses `{request}`, which is deprecated since plugin API \
                 {major}.{minor}: use `{instead}`"
            ),
        }
    }
}

/// A plugin whose manifest was accepted.
struct Plugin {
    manifest: Arc<Manifest>,
    path: PathBuf,
    mode: Mode,
    limits: Limits,
    grants: Arc<Grants>,
    state: State,
    /// Whether the host stopped it in a call and it has not started anew yet.
    restart: Restart,
    /// The services of the instance that the host stopped, for a caller that
    /// looks for them before the plugin has started anew.
    stopped_services: Vec<Service>,
    /// Why it did not start the last time.
    failure: Option<PluginError>,
    /// The deprecated requests it has made since it started, each once.
    deprecated: Vec<&'static Deprecation>,
}

/// When a plugin that the host stopped in a call starts anew.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Restart {
    /// The host did not stop it.
    No,
    /// When the action is over, or when a service call needs it.
    Now,
    /// This action tried, and it did not start. The next one tries again: a
    /// plugin may have no trigger. Each time counts towards quarantine, so
    /// this ends.
    NextAction,
}

enum State {
    /// Disabled, not trusted, blocked by its dependencies, or stopped.
    Off,
    /// It may start.
    Ready(Source),
    /// Its `activate` runs.
    Starting,
    /// A native plugin that did not start, and why. Its library stays loaded
    /// until Pleat ends (R-027), so it gets no second try.
    Failed(PluginError),
    /// It has started.
    Active(Active),
    /// Its `deactivate` runs.
    Stopping,
}

/// What an instance of a plugin comes from: the file that the host checked.
enum Source {
    File(Vec<u8>),
    /// Compiled, once a WASM plugin was to start. The runtime keeps all that
    /// it compiles, so it compiles a file only once.
    Code(Rc<dyn Code>),
}

/// A plugin that has started.
struct Active {
    /// `None` while it runs.
    program: Option<Box<dyn Program>>,
    /// To start it anew; none for a native plugin.
    code: Option<Rc<dyn Code>>,
    commands: Vec<Command>,
    /// The text transforms it registered.
    transforms: Vec<Transform>,
    /// The highlighters it registered.
    highlighters: Vec<Highlighter>,
    /// The panels and surfaces it registered.
    surfaces: Vec<Surface>,
    /// The services it registered.
    services: Vec<Service>,
    /// The events it subscribed to.
    subscriptions: Vec<String>,
    /// Its handle of the open document, once it received one.
    document: Option<u64>,
}

impl Plugin {
    const fn active(&self) -> Option<&Active> {
        match &self.state {
            State::Active(active) => Some(active),
            State::Off | State::Ready(_) | State::Starting | State::Failed(_) | State::Stopping => {
                None
            }
        }
    }

    const fn active_mut(&mut self) -> Option<&mut Active> {
        match &mut self.state {
            State::Active(active) => Some(active),
            State::Off | State::Ready(_) | State::Starting | State::Failed(_) | State::Stopping => {
                None
            }
        }
    }

    /// Whether the host stopped it in a call and it has not started anew yet.
    fn starts_anew(&self) -> bool {
        self.is_waiting() && self.restart != Restart::No
    }

    /// Whether a trigger starts it, or says again why it cannot.
    const fn is_waiting(&self) -> bool {
        matches!(self.state, State::Ready(_) | State::Failed(_))
    }

    /// Whether `trigger` is one that its manifest names.
    fn answers(&self, trigger: Trigger<'_>) -> bool {
        let trigger = trigger.to_string();
        self.manifest.activation.contains(&trigger)
    }
}

/// Starts plugins and runs their commands. It knows one open document, the
/// one of the editor window.
pub struct PluginHost {
    api: &'static Api,
    wasm: Box<dyn Runtime>,
    plugins: Vec<Plugin>,
    /// Every plugin that may start, each after the ones it depends on.
    order: Vec<usize>,
    /// For each plugin, the ones it requires directly.
    requires: Vec<Vec<usize>>,
    diagnostics: Vec<Diagnostic>,
    quarantine: Quarantine,
    /// The published events that have not been delivered, each with the index
    /// of its publisher.
    events: VecDeque<(usize, Event)>,
    service_handles: Vec<ServiceHandle>,
    /// How many calls of plugins run inside each other, and how many of those
    /// are of services.
    running: usize,
    service_calls: usize,
    /// The fuel that calls inside other ones used since the last action.
    provider_fuel: u64,
    /// The next handle. Each is used once, so a stale one never comes back
    /// and no plugin gets another one's.
    next_handle: u64,
}

impl fmt::Debug for PluginHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PluginHost")
            .field("engines_created", &self.engines_created())
            .field("stores_created", &self.stores_created())
            .field("plugins", &self.plugins.len())
            .field("diagnostics", &self.diagnostics)
            .finish_non_exhaustive()
    }
}

impl PluginHost {
    /// Reads the manifests of the installed plugins, checks the files
    /// under `policy` and resolves the dependencies. `settings` gives what
    /// configuration says about the plugin with an identifier, and
    /// `quarantine` which ones may not start. Runs no plugin code, loads no
    /// library and creates no WASM engine; what is wrong with a plugin is in
    /// [`diagnostics`](Self::diagnostics).
    pub fn new(
        files: Vec<PluginFile>,
        policy: &Policy,
        quarantine: &Quarantine,
        settings: impl Fn(&str) -> Settings,
    ) -> Self {
        Self::with_api(files, policy, quarantine, settings, &API)
    }

    /// [`new`](Self::new) with another plugin API than this Pleat's.
    fn with_api(
        files: Vec<PluginFile>,
        policy: &Policy,
        quarantine: &Quarantine,
        settings: impl Fn(&str) -> Settings,
        api: &'static Api,
    ) -> Self {
        let mut diagnostics = Vec::new();
        let mut plugins = Vec::new();
        // For each plugin, why it may not start.
        let mut out = Vec::new();
        for file in files {
            let manifest = match Manifest::for_host(&file.bytes, api, &Target::HOST) {
                Ok(manifest) => manifest,
                Err(refusal) => {
                    diagnostics.push(Diagnostic {
                        plugin: file.name,
                        problem: Problem::Refused(refusal),
                    });
                    continue;
                }
            };
            let Settings {
                mode,
                digest,
                native_trusted,
                limits,
                grants,
            } = settings(&manifest.id);
            let trusted = || {
                policy.check(&file.bytes, digest, file.signature.as_deref())?;
                match manifest.kind {
                    Kind::Wasm => Ok(()),
                    Kind::Native => trust::check_native(&file.bytes, native_trusted, digest),
                }
            };
            out.push(if mode == Mode::Disabled {
                Some(Unavailable::Disabled)
            } else if quarantine.contains(&manifest.id) {
                diagnostics.push(Diagnostic {
                    plugin: manifest.id.clone(),
                    problem: Problem::Quarantined,
                });
                Some(Unavailable::Quarantined)
            } else if let Err(reason) = trusted() {
                diagnostics.push(Diagnostic {
                    plugin: manifest.id.clone(),
                    problem: Problem::Untrusted(reason),
                });
                Some(Unavailable::Untrusted)
            } else {
                None
            });
            plugins.push(Plugin {
                mode,
                limits,
                grants: Arc::new(grants),
                manifest: Arc::new(manifest),
                path: file.path,
                state: State::Ready(Source::File(file.bytes)),
                deprecated: Vec::new(),
                restart: Restart::No,
                stopped_services: Vec::new(),
                failure: None,
            });
        }
        let manifests = plugins.iter().map(|plugin| &*plugin.manifest);
        let nodes: Vec<_> = manifests.zip(out).collect();
        let Graph {
            order,
            requires,
            problems,
        } = graph::resolve(&nodes);
        for (index, plugin) in plugins.iter_mut().enumerate() {
            if !order.contains(&index) {
                plugin.state = State::Off;
            }
        }
        diagnostics.extend(problems.into_iter().map(|(index, problem)| Diagnostic {
            plugin: plugins[index].manifest.id.clone(),
            problem: Problem::Dependency(problem),
        }));
        Self {
            api,
            wasm: Box::new(WasmiRuntime::default()),
            plugins,
            order,
            requires,
            diagnostics,
            quarantine: quarantine.clone(),
            events: VecDeque::new(),
            service_handles: Vec::new(),
            running: 0,
            service_calls: 0,
            provider_fuel: 0,
            next_handle: 1,
        }
    }

    /// A host without plugins. It takes the place of one that moved into a
    /// running call.
    fn vacant() -> Self {
        Self {
            api: &API,
            wasm: Box::new(WasmiRuntime::default()),
            plugins: Vec::new(),
            order: Vec::new(),
            requires: Vec::new(),
            diagnostics: Vec::new(),
            quarantine: Quarantine::default(),
            events: VecDeque::new(),
            service_handles: Vec::new(),
            running: 0,
            service_calls: 0,
            provider_fuel: 0,
            next_handle: 1,
        }
    }

    /// How many WASM engines this host has created: 0 before the first
    /// plugin starts, then 1 (R-013).
    #[must_use]
    pub fn engines_created(&self) -> usize {
        self.wasm.engines_created()
    }

    /// How many WASM stores this host has created: one for each start of a
    /// plugin (R-013).
    #[must_use]
    pub fn stores_created(&self) -> usize {
        self.wasm.stores_created()
    }

    /// What went wrong so far, in the order it happened.
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Starts the eager plugins, and the ones they require. One that fails
    /// gives a diagnostic and stops no other but its dependents.
    ///
    /// Here and in the other functions that take it, `buffer` is the open
    /// document: a plugin may edit it when it receives an event.
    pub fn start(&mut self, buffer: &mut Buffer) {
        self.start_where(|plugin| plugin.mode == Mode::Eager);
        self.deliver_events(buffer);
    }

    /// Starts the plugins that name `trigger` in their manifest and have not
    /// started, and the ones they require. One that fails gives a diagnostic
    /// and starts anew on its next trigger.
    pub fn trigger(&mut self, trigger: Trigger<'_>, buffer: &mut Buffer) {
        self.start_for(trigger);
        self.deliver_events(buffer);
    }

    /// Starts the chosen plugins that are ready, each after the ones it
    /// requires, but for one that has to start anew. Returns the ones that
    /// failed.
    fn start_where(&mut self, chosen: impl Fn(&Plugin) -> bool) -> Vec<(usize, PluginError)> {
        // Another window's host may have put one in quarantine.
        self.stop_quarantined();
        let mut starting = vec![false; self.plugins.len()];
        // From the last to the first, so a plugin comes before what it
        // requires.
        for &index in self.order.iter().rev() {
            let plugin = &self.plugins[index];
            if starting[index] || (plugin.is_waiting() && chosen(plugin)) {
                starting[index] = true;
                // What it requires mattered when it started first (R-019). It
                // ran on without it, so it also starts anew without it.
                if plugin.starts_anew() {
                    continue;
                }
                for &required in &self.requires[index] {
                    starting[required] = true;
                }
            }
        }
        let mut failed: Vec<(usize, PluginError)> = Vec::new();
        for index in self.order.clone() {
            if !starting[index] {
                continue;
            }
            // Inside a call, one in quarantine has not been stopped yet, and
            // neither have the ones that require it.
            let quarantined = self.quarantine.contains(&self.plugins[index].manifest.id);
            let plugin = &mut self.plugins[index];
            // It had its try in this action. A plugin that started before it
            // may have called its service, for example.
            if !quarantined && plugin.restart == Restart::NextAction && plugin.is_waiting() {
                failed.extend(plugin.failure.clone().map(|error| (index, error)));
                continue;
            }
            let anew = plugin.starts_anew();
            if anew {
                plugin.restart = Restart::NextAction;
            }
            let requires = &self.requires[index];
            let mut blocking = failed.iter().filter(|_| !anew);
            let blocked = blocking.find(|(other, _)| requires.contains(other));
            let result = if quarantined {
                Err(PluginError::Quarantined)
            } else if let Some((other, error)) = blocked {
                Err(PluginError::Dependency {
                    id: self.plugins[*other].manifest.id.clone(),
                    reason: Box::new(error.clone()),
                })
            } else {
                self.start_one(index)
            };
            if let Err(error) = result {
                // `stop_quarantined` reports the others.
                if error != PluginError::Quarantined && self.plugins[index].is_waiting() {
                    let problem = if anew {
                        Problem::Restart
                    } else {
                        Problem::Start
                    };
                    self.report(index, problem(error.clone()));
                }
                failed.push((index, error));
            }
        }
        self.stop_quarantined();
        failed
    }

    /// Starts a plugin, unless it has started. If that fails, a WASM plugin
    /// stays ready, and a new instance gets the next try.
    fn start_one(&mut self, index: usize) -> Result<(), PluginError> {
        // Native code that failed is not tried again: the same failure.
        let tries = !matches!(self.plugins[index].state, State::Failed(_));
        let result = self.activate(index);
        let plugin = &mut self.plugins[index];
        plugin.failure = result.clone().err();
        if let Err(error) = &result {
            if plugin.manifest.kind == Kind::Native {
                plugin.state = State::Failed(error.clone());
            }
            if tries {
                self.quarantine.failed(&plugin.manifest.id);
            }
        }
        result
    }

    /// Stops the plugins that are in quarantine and have not been stopped.
    /// Not while a plugin runs: it may be the one to stop, or require it.
    fn stop_quarantined(&mut self) {
        if self.running > 0 {
            return;
        }
        // Anew after each: a plugin that stops may put any other one there.
        while let Some(index) = self.order.iter().copied().find(|&index| {
            let plugin = &self.plugins[index];
            let stopped = matches!(plugin.state, State::Off);
            !stopped && self.quarantine.contains(&plugin.manifest.id)
        }) {
            self.report(index, Problem::Quarantined);
            self.turn_off(index, &Unavailable::Quarantined);
        }
    }

    /// Stops the plugins in quarantine and starts anew the ones that the host
    /// stopped in a call. For when no plugin runs: inside a call, a plugin
    /// starts only when the call needs it.
    fn settle(&mut self) {
        self.stop_quarantined();
        // One that starts may stop another one. This ends: each time counts
        // towards quarantine.
        let restarts = |plugin: &Plugin| plugin.restart == Restart::Now;
        while self.plugins.iter().any(restarts) {
            // It may need a service, and does not pay for the action before.
            self.provider_fuel = 0;
            self.start_where(restarts);
        }
    }

    /// Begins an action of the user: a plugin that did not start anew after
    /// an earlier one gets another try, by the next [`settle`](Self::settle)
    /// or [`start_for`](Self::start_for). Each function of the host that runs
    /// a plugin for the user is one, but not [`disable`](Self::disable).
    fn begin(&mut self) {
        for plugin in &mut self.plugins {
            if plugin.restart == Restart::NextAction {
                plugin.restart = Restart::Now;
            }
        }
    }

    /// Begins an action with `trigger`. Returns the plugins that did not
    /// start. One that has to start anew and answers it gets one try.
    fn start_for(&mut self, trigger: Trigger<'_>) -> Vec<(usize, PluginError)> {
        self.begin();
        self.start_where(|plugin| plugin.restart == Restart::Now || plugin.answers(trigger))
    }

    /// Drops the instance of a WASM plugin that the host stopped in a call,
    /// with everything it registered: its memory may be half changed, so it
    /// is not deactivated either. Only the plugins that require it stay. A
    /// new instance starts when the plugin is needed or in
    /// [`settle`](Self::settle).
    fn drop_instance(&mut self, index: usize, transaction: &mut Transaction) {
        let plugin = &mut self.plugins[index];
        if let State::Active(active) = &mut plugin.state {
            let Some(code) = active.code.take() else {
                unreachable!("only a WASM plugin is stopped in a call");
            };
            plugin.stopped_services = std::mem::take(&mut active.services);
            plugin.state = State::Ready(Source::Code(code));
            plugin.restart = Restart::Now;
        }
        self.drop_service_handles(index);
        transaction.disown(index);
    }

    /// Makes the service handles of a plugin, and the ones that others have
    /// of its services, stale.
    fn drop_service_handles(&mut self, index: usize) {
        self.service_handles
            .retain(|h| h.holder != index && h.provider != index);
    }

    /// Loads and activates a plugin that has not started.
    fn activate(&mut self, index: usize) -> Result<(), PluginError> {
        let plugin = &mut self.plugins[index];
        let source = match &mut plugin.state {
            State::Off | State::Starting | State::Active(_) | State::Stopping => return Ok(()),
            State::Failed(error) => return Err(error.clone()),
            State::Ready(source) => source,
        };
        let mut program = match source {
            Source::File(file) if plugin.manifest.kind == Kind::Native => {
                native::load(&plugin.path, file)?
            }
            Source::File(file) => {
                let code = self.wasm.compile(file)?;
                *source = Source::Code(Rc::clone(&code));
                code.load(plugin.limits)?
            }
            Source::Code(code) => code.load(plugin.limits)?,
        };
        plugin.deprecated.clear();
        let State::Ready(source) = std::mem::replace(&mut plugin.state, State::Starting) else {
            unreachable!("it was ready above");
        };
        let call = self.call(index, Vec::new(), Transaction::default());
        let (transaction, result) = self.run(index, &mut *program, Function::Activate, call);
        if let Err(error) = result {
            self.plugins[index].state = State::Ready(source);
            self.service_handles.retain(|h| h.holder != index);
            return Err(error);
        }
        self.plugins[index].restart = Restart::No;
        self.plugins[index].state = State::Active(Active {
            program: Some(program),
            code: match source {
                Source::Code(code) => Some(code),
                Source::File(_) => None,
            },
            commands: Vec::new(),
            transforms: Vec::new(),
            highlighters: Vec::new(),
            surfaces: Vec::new(),
            services: Vec::new(),
            subscriptions: Vec::new(),
            document: None,
        });
        self.commit(transaction);
        Ok(())
    }

    /// A plugin that has started; none also for an effect that lost its
    /// plugin.
    fn active_mut(&mut self, index: usize) -> Option<&mut Active> {
        self.plugins.get_mut(index).and_then(Plugin::active_mut)
    }

    /// Gives each plugin what it staged, but for the document's edits.
    fn commit(&mut self, transaction: Transaction) {
        for (index, command) in transaction.commands {
            if let Some(active) = self.active_mut(index) {
                active.commands.push(command);
            }
        }
        for (index, transform) in transaction.transforms {
            if let Some(active) = self.active_mut(index) {
                active.transforms.push(transform);
            }
        }
        for (index, highlighter) in transaction.highlighters {
            if let Some(active) = self.active_mut(index) {
                active.highlighters.push(highlighter);
            }
        }
        for (index, surface) in transaction.surfaces {
            if let Some(active) = self.active_mut(index) {
                active.surfaces.push(surface);
            }
        }
        self.show(transaction.trees);
        for (index, service) in transaction.services {
            if let Some(active) = self.active_mut(index) {
                active.services.push(service);
            }
        }
        for (index, event) in transaction.subscriptions {
            if let Some(active) = self.active_mut(index) {
                active.subscriptions.push(event);
            }
        }
        self.events.extend(transaction.events);
    }

    /// A call of a plugin, which sees what the plugins have registered.
    fn call(&mut self, index: usize, input: Vec<u8>, transaction: Transaction) -> Call {
        let handle = next(&mut self.next_handle);
        let plugin = &self.plugins[index];
        let manifest = Arc::clone(&plugin.manifest);
        let call = Call::new(handle, manifest, self.registered(), input, None)
            .continuing(index, transaction)
            .with_api(self.api)
            .with_message_limit(plugin.limits.message)
            .with_grants(Arc::clone(&plugin.grants));
        match plugin.active() {
            Some(active) => {
                let Active {
                    commands,
                    transforms,
                    highlighters,
                    surfaces,
                    services,
                    subscriptions,
                    ..
                } = active;
                call.with_own(
                    commands,
                    transforms,
                    highlighters,
                    surfaces,
                    services,
                    subscriptions,
                )
            }
            None => call,
        }
    }

    /// Runs one call and returns its staged effects, which count only if it
    /// succeeded, and its output.
    fn run(
        &mut self,
        index: usize,
        program: &mut dyn Program,
        function: Function,
        call: Call,
    ) -> (Transaction, Result<Vec<u8>, PluginError>) {
        self.running += 1;
        let host = std::mem::replace(self, Self::vacant());
        let (mut call, result, fuel) = program.call(function, call.with_host(host));
        if let Some(host) = call.take_host() {
            *self = host;
        }
        self.running -= 1;
        if self.running > 0 {
            self.provider_fuel += fuel;
        }
        self.report_deprecated(index, call.deprecated());
        let mut output = Ok(call.take_output());
        if let (Function::Invoke(kind), Ok(0)) = (function, &result) {
            let limits = self.plugins[index].limits;
            // The host's work on it costs what is left, as in a request.
            if self.plugins[index].manifest.kind == Kind::Wasm {
                call.set_fuel(limits.fuel.saturating_sub(fuel));
            }
            output = output.and_then(|output| match call.stage_output(kind, output) {
                Ok(left) => Ok(left),
                Err(_) if call.is_out_of_fuel() => {
                    Err(PluginError::Limit(Limit::Fuel(limits.fuel)))
                }
                Err(refusal) => Err(PluginError::Output(refusal)),
            });
        }
        // A native plugin cannot be stopped, so its call fails now.
        let exhausted = call.exhausted();
        let (transaction, message) = call.finish();
        let result = match (result, exhausted) {
            (Err(Stop::Trap(reason)), _) => Err(PluginError::Trap(reason)),
            (Err(Stop::Limit(limit)), _) | (Ok(_), Some(limit)) => Err(PluginError::Limit(limit)),
            (Ok(0), None) => output,
            (Ok(status), None) => Err(PluginError::Failed {
                status,
                message: message.unwrap_or_default(),
            }),
        };
        (transaction, result)
    }

    /// Delivers the published events, and the ones that follow from them, in
    /// order. Each goes to the plugins that have subscribed to it by then.
    fn deliver_events(&mut self, buffer: &mut Buffer) {
        self.deliver_all_events(buffer);
        self.provider_fuel = 0;
    }

    fn deliver_all_events(&mut self, buffer: &mut Buffer) {
        self.settle();
        let mut calls = 0;
        while let Some((publisher, event)) = self.events.pop_front() {
            let source = Arc::clone(&self.plugins[publisher].manifest);
            for index in self.order.clone() {
                let Some(active) = self.plugins[index].active() else {
                    continue;
                };
                if index == publisher || !active.subscriptions.contains(&event.name) {
                    continue;
                }
                if event.payload.len() > wrapped_room(self.plugins[index].limits.message) {
                    self.report(index, Problem::EventTooLong(event.name.clone()));
                    continue;
                }
                if calls == MAX_EVENT_CALLS {
                    self.report(publisher, Problem::TooManyEvents(event.name));
                    self.events.clear();
                    return;
                }
                calls += 1;
                let document = Transaction::on(Document::new(active.document, buffer));
                let input = event.input(&source.id);
                if let Err(error) = self.invoke(index, invoke::EVENT, input, document, buffer) {
                    self.report(index, Problem::Event(event.name.clone(), error));
                }
                self.settle();
            }
        }
    }

    /// Runs one invocation of a plugin that has started, and commits its
    /// effects if it succeeded. Returns the spans of a highlighter.
    fn invoke(
        &mut self,
        index: usize,
        kind: u32,
        input: Vec<u8>,
        transaction: Transaction,
        buffer: &mut Buffer,
    ) -> Result<Vec<StyledRange>, PluginError> {
        let (mut transaction, result) = self.enter(index, kind, input, transaction);
        result?;
        transaction.check_trees().map_err(PluginError::Commit)?;
        // First, as it is the only effect that can fail.
        if let Some(document) = transaction.document.take() {
            document.commit(buffer).map_err(PluginError::Commit)?;
        }
        let spans = std::mem::take(&mut transaction.spans);
        self.commit(transaction);
        Ok(spans)
    }

    /// Runs one invocation of a plugin that has started and does not run. It
    /// continues `transaction`.
    fn enter(
        &mut self,
        index: usize,
        kind: u32,
        input: Vec<u8>,
        transaction: Transaction,
    ) -> (Transaction, Result<Vec<u8>, PluginError>) {
        let active = self.plugins[index].active_mut();
        let Some(mut program) = active.and_then(|active| active.program.take()) else {
            unreachable!("the caller checked that the plugin can run");
        };
        let mut call = self.call(index, input, transaction);
        // Every kind but these two has an output (section 8.6).
        if ![invoke::COMMAND, invoke::EVENT].contains(&kind) {
            call = call.with_output();
        }
        let (mut transaction, result) =
            self.run(index, &mut *program, Function::Invoke(kind), call);
        if result.as_ref().is_err_and(PluginError::stopped_plugin) {
            self.quarantine.failed(&self.plugins[index].manifest.id);
            // The library of a native plugin stays loaded (R-027), and its
            // function did return.
            if self.plugins[index].manifest.kind == Kind::Wasm {
                drop(program);
                self.drop_instance(index, &mut transaction);
                return (transaction, result);
            }
        }
        // Nothing stops a plugin while it runs.
        if let Some(active) = self.plugins[index].active_mut() {
            active.program = Some(program);
        }
        (transaction, result)
    }

    fn report(&mut self, index: usize, problem: Problem) {
        self.diagnostics.push(Diagnostic {
            plugin: self.plugins[index].manifest.id.clone(),
            problem,
        });
    }

    /// Reports the deprecated requests of a call that the plugin has not made
    /// before.
    fn report_deprecated(&mut self, index: usize, deprecated: &[&'static Deprecation]) {
        for &deprecation in deprecated {
            let known = &mut self.plugins[index].deprecated;
            if known.iter().any(|d| d.request == deprecation.request) {
                continue;
            }
            known.push(deprecation);
            self.report(
                index,
                Problem::Deprecated {
                    request: deprecation.name,
                    instead: deprecation.instead,
                    since: deprecation.since,
                },
            );
        }
    }

    /// The identifiers that the plugins have registered, but for those of
    /// services.
    fn registered(&self) -> Vec<String> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active
            .flat_map(|active| {
                let commands = active.commands.iter().map(|command| &command.id);
                let transforms = active.transforms.iter().map(|transform| &transform.id);
                let highlighters = active.highlighters.iter().map(|h| &h.id);
                let surfaces = active.surfaces.iter().map(|surface| &surface.id);
                commands
                    .chain(transforms)
                    .chain(highlighters)
                    .chain(surfaces)
            })
            .cloned()
            .collect()
    }

    /// Whether a plugin that `trigger` starts is disabled because it failed
    /// too often.
    #[must_use]
    pub fn is_quarantined(&self, trigger: Trigger<'_>) -> bool {
        self.plugins
            .iter()
            .any(|plugin| plugin.answers(trigger) && self.quarantine.contains(&plugin.manifest.id))
    }

    /// The commands that can run: the registered ones, and those that would
    /// start a plugin that has not started, as its manifest lists them.
    #[must_use]
    pub fn commands(&self) -> Vec<&Command> {
        let mut commands = Vec::new();
        for plugin in &self.plugins {
            match &plugin.state {
                State::Off | State::Starting | State::Stopping => {}
                State::Ready(_) | State::Failed(_) => {
                    let listed = plugin.manifest.commands.iter();
                    commands.extend(listed.filter(|c| plugin.answers(Trigger::Command(&c.id))));
                }
                State::Active(active) => commands.extend(&active.commands),
            }
        }
        commands
    }

    /// Runs a command on the open document `buffer`, after it started the
    /// plugins that have the command as a trigger. All the edits of the
    /// command together are one undo step, and the selection keeps its place
    /// in the text.
    ///
    /// # Errors
    ///
    /// A [`PluginError`] if no plugin has the command, or if its plugin does
    /// not start, traps, exhausts a limit or returns an error. The command has
    /// then changed nothing, but a plugin that it started may have published
    /// an event, and one that received it may have edited the buffer.
    pub fn run_command(&mut self, command: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
        let result = self.run_only_command(command, buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`run_command`](Self::run_command) without the events that follow.
    fn run_only_command(&mut self, command: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
        let failed = self.start_for(Trigger::Command(command));
        let handles = &mut self.next_handle;
        let mut active = self.plugins.iter_mut().enumerate();
        let Some((index, active)) = active.find_map(|(index, plugin)| {
            let active = plugin.active_mut()?;
            let registered = active.commands.iter().any(|c| c.id == command);
            registered.then_some((index, active))
        }) else {
            // Of the plugins that the command starts, the one whose
            // identifier the command begins with says why it is not there.
            let mut failed = failed.into_iter().filter(|(index, _)| {
                let plugin = &self.plugins[*index];
                let rest = command.strip_prefix(plugin.manifest.id.as_str());
                rest.is_some_and(|rest| rest.starts_with('.'))
                    && plugin.answers(Trigger::Command(command))
            });
            let unknown = || {
                let mut plugins = self.plugins.iter().map(|plugin| &plugin.manifest);
                let disabled = plugins.any(|manifest| {
                    manifest.commands.iter().any(|c| c.id == command)
                        && self.quarantine.contains(&manifest.id)
                });
                if disabled {
                    PluginError::Quarantined
                } else {
                    PluginError::UnknownCommand(command.to_owned())
                }
            };
            return Err(failed.next().map_or_else(unknown, |(_, error)| error));
        };
        let handle = *active.document.get_or_insert_with(|| next(handles));
        let document = Document::new(handle, buffer);
        let selection = buffer.selection();
        let input = CommandInput {
            document: handle,
            revision: document.revision(),
            anchor: selection.anchor() as u64,
            head: selection.head() as u64,
            command,
            arguments: "",
        };
        let input = input.write();
        let transaction = Transaction::on(document);
        let result = self.invoke(index, invoke::COMMAND, input, transaction, buffer);
        self.stop_quarantined();
        result.map(drop)
    }

    /// The text transforms that can run. Only a plugin that has started has
    /// any: no trigger names one.
    #[must_use]
    pub fn transforms(&self) -> Vec<&Transform> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active.flat_map(|active| &active.transforms).collect()
    }

    /// Runs a text transform on the selection of the open document `buffer`.
    /// Its edits are one undo step.
    ///
    /// # Errors
    ///
    /// A [`PluginError`]; the document is as it was.
    pub fn run_transform(&mut self, id: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
        let result = self.run_only_transform(id, buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`run_transform`](Self::run_transform) without the events that follow.
    fn run_only_transform(&mut self, id: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
        self.begin();
        self.settle();
        let handles = &mut self.next_handle;
        let mut plugins = self.plugins.iter_mut().enumerate();
        let Some((index, limit, active)) = plugins.find_map(|(index, plugin)| {
            let limit = plugin.limits.message;
            let active = plugin.active_mut()?;
            let registered = active.transforms.iter().any(|t| t.id == id);
            registered.then_some((index, limit, active))
        }) else {
            return Err(PluginError::UnknownTransform(id.to_owned()));
        };
        let selected = buffer.selection().range();
        // Before the text is copied.
        if TransformInput::EMPTY_SIZE + id.len() + selected.len() > limit {
            return Err(PluginError::SelectionTooLong(limit));
        }
        let handle = *active.document.get_or_insert_with(|| next(handles));
        let document = Document::new(handle, buffer);
        let input = TransformInput {
            document: handle,
            revision: document.revision(),
            start: selected.start as u64,
            transform: id,
            text: &buffer.storage().slice(selected),
        };
        let input = input.write();
        let transaction = Transaction::on(document);
        let result = self.invoke(index, invoke::TRANSFORM, input, transaction, buffer);
        self.stop_quarantined();
        result.map(drop)
    }

    /// The highlighters that can run. Only a plugin that has started has any;
    /// [`Trigger::Language`] starts the ones for a language.
    #[must_use]
    pub fn highlighters(&self) -> Vec<&Highlighter> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active.flat_map(|active| &active.highlighters).collect()
    }

    /// Asks a highlighter for the styles of `range` of the open document
    /// `buffer`, which is in `language`. An end of the range that is not in
    /// the text, or inside a character, moves back to the nearest place. A
    /// styled range may begin before `range` and end after it.
    ///
    /// # Errors
    ///
    /// A [`PluginError`].
    pub fn highlight(
        &mut self,
        id: &str,
        language: &str,
        range: Range<usize>,
        buffer: &mut Buffer,
    ) -> Result<Highlights, PluginError> {
        let result = self.only_highlight(id, language, range, buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`highlight`](Self::highlight) without the events that follow.
    fn only_highlight(
        &mut self,
        id: &str,
        language: &str,
        range: Range<usize>,
        buffer: &mut Buffer,
    ) -> Result<Highlights, PluginError> {
        self.begin();
        self.settle();
        let handles = &mut self.next_handle;
        let mut plugins = self.plugins.iter_mut().enumerate();
        let Some((index, styles, active)) = plugins.find_map(|(index, plugin)| {
            let active = plugin.active_mut()?;
            let mut highlighters = active.highlighters.iter();
            let highlighter = highlighters.find(|h| h.id == id)?;
            let knows = highlighter.languages.iter().any(|known| known == language);
            let styles = highlighter.styles.len();
            knows.then_some((index, styles, active))
        }) else {
            return Err(PluginError::UnknownHighlighter {
                id: id.to_owned(),
                language: language.to_owned(),
            });
        };
        let text = buffer.storage();
        let place = |offset: usize| {
            let mut offset = offset.min(text.len());
            while !text.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        let start = place(range.start);
        let handle = *active.document.get_or_insert_with(|| next(handles));
        let document = Document::new(handle, buffer);
        let input = HighlightRequest {
            document: handle,
            revision: document.revision(),
            start: start as u64,
            end: place(range.end).max(start) as u64,
            highlighter: id,
            language,
        };
        let input = input.write();
        let revision = buffer.revision();
        let transaction = Transaction::on(document).with_styles(styles);
        let result = self.invoke(index, invoke::HIGHLIGHT, input, transaction, buffer);
        self.stop_quarantined();
        result.map(|spans| Highlights { revision, spans })
    }

    /// Tells the host that the open document closed or that another one took
    /// its place: the handles that plugins hold of it become stale, and no
    /// surface shows it any more.
    pub fn close_document(&mut self) {
        for active in self.plugins.iter_mut().filter_map(Plugin::active_mut) {
            active.document = None;
            for surface in &mut active.surfaces {
                surface.tree.take_if(|tree| tree.revision.is_some());
            }
        }
    }

    /// Stops the plugin `id`, if it is there, after the plugins that require
    /// it. Their commands are gone, and they do not start again in this
    /// host (R-027).
    pub fn disable(&mut self, id: &str, buffer: &mut Buffer) {
        let found = |&&index: &&usize| self.plugins[index].manifest.id == id;
        let Some(&disabled) = self.order.iter().find(found) else {
            return;
        };
        if matches!(self.plugins[disabled].state, State::Off) {
            return;
        }
        self.turn_off(disabled, &Unavailable::Disabled);
        // One that stopped may have called a service that failed too often.
        self.stop_quarantined();
        self.deliver_events(buffer);
    }

    /// Stops a plugin after the ones that require it, and tells those why.
    fn turn_off(&mut self, disabled: usize, why: &Unavailable) {
        // Each plugin comes after the ones it requires.
        let mut stopping = vec![disabled];
        for &index in &self.order {
            if matches!(self.plugins[index].state, State::Off) {
                continue;
            }
            let requires = &self.requires[index];
            if let Some(&required) = requires.iter().find(|other| stopping.contains(other)) {
                stopping.push(index);
                let reason = if required == disabled {
                    why.clone()
                } else {
                    Unavailable::Blocked
                };
                self.diagnostics.push(Diagnostic {
                    plugin: self.plugins[index].manifest.id.clone(),
                    problem: Problem::Dependency(DependencyProblem::Required {
                        id: self.plugins[required].manifest.id.clone(),
                        reason,
                    }),
                });
            }
        }
        for index in stopping.into_iter().rev() {
            self.stop_one(index);
        }
    }

    /// Stops every plugin, each before the ones it depends on. None starts
    /// again in this host, and none receives an event any more.
    pub fn stop(&mut self) {
        for index in self.order.clone().into_iter().rev() {
            self.stop_one(index);
        }
    }

    /// Deactivates a plugin if it has started, and drops it with everything
    /// it registered, also if that fails.
    fn stop_one(&mut self, index: usize) {
        let state = std::mem::replace(&mut self.plugins[index].state, State::Stopping);
        let ran = if let State::Active(Active {
            program: Some(mut program),
            ..
        }) = state
        {
            let call = self.call(index, Vec::new(), Transaction::default());
            let call = call.deactivating();
            Some(self.run(index, &mut *program, Function::Deactivate, call))
        } else {
            None
        };
        self.plugins[index].state = State::Off;
        self.plugins[index].restart = Restart::No;
        // Also if it never started: others may have found its services.
        self.drop_service_handles(index);
        let Some((transaction, result)) = ran else {
            return;
        };
        match result {
            Ok(_) => self.commit(transaction),
            Err(error) => {
                let counts = error.stopped_plugin();
                self.report(index, Problem::Stop(error));
                if counts && self.quarantine.failed(&self.plugins[index].manifest.id) {
                    self.report(index, Problem::Quarantined);
                }
            }
        }
    }
}

/// Takes the next handle.
const fn next(handle: &mut u64) -> u64 {
    let taken = *handle;
    *handle += 1;
    taken
}

#[cfg(test)]
#[path = "../samples/manifest_section.rs"]
mod manifest_section;
#[cfg(test)]
mod tests;
