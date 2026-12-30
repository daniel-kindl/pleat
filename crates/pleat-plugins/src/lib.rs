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
//! (R-016). A file type says which language a file has, by its name, and
//! a renderer shows a document in a view. A theme has colors. A plugin describes panels and custom surfaces as trees that the host
//! draws (R-017).
//!
//! A job runs on another thread, which the caller of the host has. Until it ends
//! the plugin has no other call, and an interactive one cancels it (R-036).

mod call;
mod contributions;
mod diagnostics;
mod file_types;
mod grants;
mod graph;
mod jobs;
mod json;
mod lifecycle;
mod limits;
mod log_name;
mod manifest;
mod metrics;
mod native;
mod parts;
mod quarantine;
pub mod release;
mod roots;
mod running;
mod runtime;
mod section;
mod services;
mod storage;
mod surfaces;
mod themes;
mod trust;
mod versions;
mod views;
mod wasm;
mod workspaces;

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use call::Event;
use graph::Graph;
use jobs::Jobs;
use metrics::Counters;
use roots::Roots;
use running::MAX_EVENT_CALLS;
use runtime::{Code, Program, Runtime};
use section::Target;
use services::ServiceHandle;
use versions::{API, Api, Deprecation};
use wasm::WasmiRuntime;

pub use call::{MAX_VALUE_DEPTH, Mark};
pub use contributions::{Highlights, StyledRange};
pub use diagnostics::{Diagnostic, PluginError, Problem};
pub use file_types::FilePattern;
pub use grants::Grants;
pub use graph::{DependencyProblem, Unavailable};
pub use jobs::{Highlighted, JobCall, JobState, RenderTarget, Rendered};
pub use limits::{Limit, Limits};
pub use manifest::{
    Command, Dependency, FileType, Highlighter, Kind, Manifest, Renderer, Service, Transform,
    is_identifier,
};
pub use metrics::Metrics;
pub use parts::{
    Answered, KnownPart, Outline, Part, PartAnswer, PartIndex, PartPlace, PartRender, Parts,
    sum_of_names,
};
pub use pleat_files::folder::Folder;
pub use pleat_plugin_api::{ImageFolder, NodeKind, Refusal, Status, TextStyle};
pub use quarantine::Quarantine;
pub use roots::{Opening, Root, Showing, TextPlace};
pub use storage::{Storages, Stored, StoredValues};
pub use surfaces::{Did, Node, RenderReason, Side, Surface, SurfaceKind, Tree};
pub use themes::{Appearance, Color, Theme};
pub use trust::{Digest, Distrust, ParseError, Policy, Publisher};
pub use views::{View, ViewId, ViewMode};
pub use workspaces::{Workspace, WorkspaceContent, WorkspaceProvider};

/// When a plugin starts (R-015).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Never.
    Disabled,
    /// With the host.
    Eager,
    /// On the first of the triggers in its manifest, or when a plugin that
    /// requires it starts.
    #[default]
    Lazy,
}

/// What configuration says about one plugin. `Default` is a lazy plugin that
/// nothing makes trusted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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

/// The settings of a plugin's own, which only it understands: each key with
/// its value as JSON of at most [`MAX_VALUE_DEPTH`] levels and without U+0000.
pub type Values = BTreeMap<String, String>;

/// Something that starts the lazy plugins whose manifest names it (R-015).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger<'a> {
    /// The command with this identifier runs.
    Command(&'a str),
    /// A document in this language opens.
    Language(&'a str),
    /// A file with this extension opens. ASCII case does not matter.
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

/// A plugin whose manifest was accepted.
struct Plugin {
    manifest: Arc<Manifest>,
    path: PathBuf,
    mode: Mode,
    limits: Limits,
    grants: Arc<Grants>,
    values: Arc<Values>,
    state: State,
    /// Whether the host stopped it in a call and it has not started anew yet.
    restart: Restart,
    /// Whether it is to stop for good: no call starts it again.
    leaving: bool,
    /// The services of the instance that the host stopped, for a caller that
    /// looks for them before the plugin has started anew.
    stopped_services: Vec<Service>,
    /// Why it did not start the last time.
    failure: Option<PluginError>,
    /// The deprecated requests it has made since it started, each once.
    deprecated: Vec<&'static Deprecation>,
    /// What it used.
    counters: Counters,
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
    Active(Box<Active>),
    /// Its `deactivate` runs.
    Stopping,
}

/// What an instance of a plugin comes from: the file that the host checked.
enum Source {
    File(Vec<u8>),
    /// Compiled, once a WASM plugin was to start. The runtime keeps all that
    /// it compiles, so it compiles a file only once.
    Code(Arc<dyn Code>),
}

/// A plugin that has started.
struct Active {
    /// `None` while it runs.
    program: Option<Box<dyn Program>>,
    /// To start it anew; none for a native plugin.
    code: Option<Arc<dyn Code>>,
    commands: Vec<Command>,
    /// The text transforms it registered.
    transforms: Vec<Transform>,
    /// The highlighters it registered.
    highlighters: Vec<Highlighter>,
    /// The file types it registered.
    file_types: Vec<FileType>,
    /// The renderers it registered.
    renderers: Vec<Renderer>,
    /// The themes it registered.
    themes: Vec<Theme>,
    /// The workspace providers it registered.
    workspace_providers: Vec<WorkspaceProvider>,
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
        let mut named = self.manifest.activation.iter();
        if let Trigger::Extension(extension) = trigger {
            let mut named = named.filter_map(|name| name.strip_prefix("on_extension:"));
            return named.any(|name| name.eq_ignore_ascii_case(extension));
        }
        let trigger = trigger.to_string();
        named.any(|name| *name == trigger)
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
    /// The views of the open document.
    views: Vec<View>,
    /// How many calls of plugins run inside each other, and how many of those
    /// are of services.
    running: usize,
    service_calls: usize,
    /// The fuel that calls inside other ones used since the last action.
    provider_fuel: u64,
    handles: Handles,
    jobs: Jobs,
    storages: Storages,
    roots: Roots,
    /// What the last command or button shows, until the window does.
    showing: Option<Showing>,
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
    /// configuration says about the plugin with an identifier, if it does, and
    /// `quarantine` which ones may not start. Runs no plugin code, loads no
    /// library and creates no WASM engine; what is wrong with a plugin is in
    /// [`diagnostics`](Self::diagnostics).
    pub fn new<S: Into<Option<Settings>>>(
        files: Vec<PluginFile>,
        policy: &Policy,
        quarantine: &Quarantine,
        settings: impl Fn(&str) -> S,
    ) -> Self {
        Self::with_api(files, policy, quarantine, settings, &API)
    }

    /// [`new`](Self::new) with another plugin API than this Pleat's.
    fn with_api<S: Into<Option<Settings>>>(
        files: Vec<PluginFile>,
        policy: &Policy,
        quarantine: &Quarantine,
        settings: impl Fn(&str) -> S,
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
            let configured = settings(&manifest.id).into();
            let unnamed = configured.is_none();
            let Settings {
                mode,
                digest,
                native_trusted,
                limits,
                grants,
            } = configured.unwrap_or_default();
            let trusted = || {
                policy.check(&file.bytes, digest, file.signature.as_deref())?;
                match manifest.kind {
                    Kind::Wasm => Ok(()),
                    Kind::Native => trust::check_native(&file.bytes, native_trusted, digest),
                }
            };
            out.push(if unnamed {
                diagnostics.push(Diagnostic {
                    plugin: manifest.id.clone(),
                    problem: Problem::NotConfigured(Digest::of(&file.bytes)),
                });
                Some(Unavailable::Disabled)
            } else if mode == Mode::Disabled {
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
                values: Arc::default(),
                manifest: Arc::new(manifest),
                path: file.path,
                state: State::Ready(Source::File(file.bytes)),
                deprecated: Vec::new(),
                counters: Counters::default(),
                restart: Restart::No,
                leaving: false,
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
            plugins,
            order,
            requires,
            diagnostics,
            quarantine: quarantine.clone(),
            ..Self::vacant()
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
            views: Vec::new(),
            running: 0,
            service_calls: 0,
            provider_fuel: 0,
            handles: Handles::default(),
            jobs: Jobs::default(),
            storages: Storages::default(),
            roots: Roots::default(),
            showing: None,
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

    fn report(&mut self, index: usize, problem: Problem) {
        self.diagnostics.push(Diagnostic {
            plugin: self.plugins[index].manifest.id.clone(),
            problem,
        });
    }

    /// Reports a problem that the user needs to know only once.
    fn report_once(&mut self, index: usize, problem: Problem) {
        let plugin = &self.plugins[index].manifest.id;
        let mut known = self.diagnostics.iter();
        if !known.any(|known| known.plugin == *plugin && known.problem == problem) {
            self.report(index, problem);
        }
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

    /// Tells the host that the open document closed or that another one took
    /// its place: the handles that plugins hold of it become stale, its views
    /// close, and no surface shows it any more.
    pub fn close_document(&mut self) {
        self.cancel_renders(|asked| asked.document_bound);
        self.views.clear();
        self.jobs.close_document();
        for active in self.plugins.iter_mut().filter_map(Plugin::active_mut) {
            active.document = None;
            for surface in &mut active.surfaces {
                surface.tree.take_if(|tree| tree.revision.is_some());
            }
        }
    }
}

/// Gives out the handles of one host, also to a call on another thread. Each
/// is used once, so a stale one never comes back and no plugin gets another
/// one's. The first is 1.
#[derive(Clone, Debug, Default)]
struct Handles(Arc<AtomicU64>);

impl Handles {
    fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }
}

#[cfg(test)]
#[path = "../samples/manifest_section.rs"]
mod manifest_section;
#[cfg(test)]
mod tests;
