//! A plugin's manifest: what it is, needs and offers, read from its file
//! without running it (`docs/abi/v1.md`, sections 2, 6, 11.2 and 13; R-015,
//! R-020).

use pleat_plugin_api::{ABI_VERSION, MAX_ID_LENGTH, Refusal, Status};
use semver::{Version, VersionReq};

use crate::ViewMode;
use crate::json::{self, Object, Value};
use crate::section::{self, Target};
use crate::versions::{API, Api, ApiVersion};

/// The most bytes of an identifier or a plugin's name.
const MAX_NAME: usize = MAX_ID_LENGTH;
/// The capability names (section 13).
pub const CAPABILITIES: [&str; 17] = [
    "document.read",
    "document.edit",
    "workspace.read",
    "workspace.write",
    "fs.read",
    "fs.write",
    "clipboard.read",
    "clipboard.write",
    "ui.render",
    "commands.register",
    "events.subscribe",
    "events.publish",
    "services.provide",
    "services.call",
    "jobs.spawn",
    "storage.private",
    "network.http",
];

/// A dependency on another plugin (R-019).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    /// The other plugin's identifier.
    pub id: String,
    /// The versions that will do.
    pub version: VersionReq,
    /// Whether the plugin also works without it.
    pub optional: bool,
}

/// A command that the plugin registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// Its identifier.
    pub id: String,
    /// What the user sees.
    pub title: String,
    /// The shortcut that the plugin proposes when it registers the command, as
    /// it wrote it.
    pub shortcut: Option<String>,
}

impl Command {
    /// The bytes of its texts.
    pub(crate) fn size(&self) -> usize {
        self.id.len() + self.title.len() + self.shortcut.as_ref().map_or(0, String::len)
    }
}

/// A text transform that the plugin registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transform {
    /// Its identifier.
    pub id: String,
    /// What the user sees.
    pub title: String,
}

impl Transform {
    /// The bytes of its texts.
    pub(crate) const fn size(&self) -> usize {
        self.id.len() + self.title.len()
    }
}

/// A highlighter that the plugin registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlighter {
    /// Its identifier.
    pub id: String,
    /// The languages it knows.
    pub languages: Vec<String>,
    /// The theme tokens of its styles; a span has the index of one.
    pub styles: Vec<String>,
}

impl Highlighter {
    /// The bytes of its texts and of the lists, whose texts may be short.
    pub(crate) fn size(&self) -> usize {
        let lists = self.languages.iter().chain(&self.styles);
        self.id.len()
            + lists
                .map(|text| size_of::<String>() + text.len())
                .sum::<usize>()
    }
}

/// A file type that the plugin registers: which files have a language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileType {
    /// Its identifier.
    pub id: String,
    /// What the user sees.
    pub title: String,
    /// The language of the files.
    pub language: String,
    /// The ends of their names after a dot, without regard to ASCII case.
    pub extensions: Vec<String>,
    /// Their whole names.
    pub names: Vec<String>,
}

impl FileType {
    /// The bytes of its texts and of the lists, whose texts may be short.
    pub(crate) fn size(&self) -> usize {
        let lists = self.extensions.iter().chain(&self.names);
        self.id.len()
            + self.title.len()
            + self.language.len()
            + lists
                .map(|text| size_of::<String>() + text.len())
                .sum::<usize>()
    }
}

/// A renderer that the plugin registers: it shows a document in a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renderer {
    /// Its identifier.
    pub id: String,
    /// What the user sees.
    pub title: String,
    /// The languages of the documents.
    pub languages: Vec<String>,
    /// The modes it has.
    pub modes: Vec<ViewMode>,
    /// The theme tokens of its styles; a node has the index of one.
    pub styles: Vec<String>,
}

impl Renderer {
    /// Whether it has `mode` for documents in `language`.
    pub(crate) fn shows(&self, language: &str, mode: ViewMode) -> bool {
        self.modes.contains(&mode) && self.languages.iter().any(|known| known == language)
    }

    /// The bytes of its texts and of the lists, whose texts may be short.
    pub(crate) fn size(&self) -> usize {
        let lists = self.languages.iter().chain(&self.styles);
        self.id.len()
            + self.title.len()
            + lists
                .map(|text| size_of::<String>() + text.len())
                .sum::<usize>()
    }
}

/// A service that the plugin provides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// Its identifier.
    pub id: String,
    /// Its version.
    pub version: Version,
}

/// The two kinds of plugins (R-012).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A WASM core module, which runs in a sandbox.
    Wasm,
    /// A dynamic library, which runs as part of Pleat.
    Native,
}

/// What a plugin says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// The plugin's identifier.
    pub id: String,
    /// The name the user sees.
    pub name: String,
    /// The plugin's version.
    pub version: Version,
    /// What its file is.
    pub kind: Kind,
    /// Every capability the plugin may use.
    pub capabilities: Vec<String>,
    /// The triggers that can start it when it is lazy, such as
    /// `on_command:<id>`.
    pub activation: Vec<String>,
    /// The plugins it needs.
    pub dependencies: Vec<Dependency>,
    /// The commands it registers, listed without running it.
    pub commands: Vec<Command>,
    /// The services it provides, listed without running it.
    pub services: Vec<Service>,
}

impl Manifest {
    /// Reads the manifest of the plugin `file` and checks that this host can
    /// run it. Runs none of its code.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] if the file is no WASM core module and no library for
    /// this system, if its manifest is missing, duplicated or malformed, or
    /// if it is for another ABI version, API version or kind of plugin.
    pub fn from_file(file: &[u8]) -> Result<Self, Refusal> {
        Self::for_host(file, &API, &Target::HOST)
    }

    /// [`from_file`](Self::from_file) for a host with `api` on `target`.
    pub(crate) fn for_host(file: &[u8], api: &Api, target: &Target) -> Result<Self, Refusal> {
        let (kind, json) = section::manifest_json(file, target)?;
        let manifest = json::parse(json)?;
        // First: a manifest for another version may have other keys.
        check_versions(&manifest, api)?;
        Self::from_object(manifest, kind)
    }

    fn from_object(manifest: Object, file: Kind) -> Result<Self, Refusal> {
        let mut fields = Fields::new("the manifest", manifest);
        // Read above; taken here so that they are not unknown keys.
        fields.required("api")?;
        fields.required("abi")?;
        let id = identifier(fields.string("id")?)?;
        let name = fields.string("name")?;
        if name.len() > MAX_NAME {
            return Err(too_long("name"));
        }
        let version = version(&fields.string("version")?)?;
        let kind = match fields.string("kind")?.as_str() {
            "wasm" => Kind::Wasm,
            "native" => Kind::Native,
            kind => return Err(bad(format!("unknown kind {kind:?}"))),
        };
        if kind != file {
            let reason = match file {
                Kind::Wasm => "the manifest is for a native plugin, but the file is WASM",
                Kind::Native => "the manifest is for a WASM plugin, but the file is a library",
            };
            return Err(Refusal::new(Status::Incompatible, reason.to_owned()));
        }
        let capabilities = strings("capabilities", fields.required("capabilities")?)?;
        for (index, capability) in capabilities.iter().enumerate() {
            if !CAPABILITIES.contains(&capability.as_str()) {
                return Err(bad(format!("unknown capability {capability:?}")));
            }
            if capabilities[..index].contains(capability) {
                return Err(bad(format!("capability {capability:?} is listed twice")));
            }
        }
        let activation = strings("activation", fields.required("activation")?)?;
        activation.iter().try_for_each(|entry| trigger(entry))?;
        let dependencies = objects("dependencies", fields.optional("dependencies"))?
            .into_iter()
            .map(dependency)
            .collect::<Result<_, _>>()?;
        let (commands, services) = match fields.optional("contributes") {
            None => (Vec::new(), Vec::new()),
            Some(Value::Object(object)) => contributions(&id, object)?,
            Some(_) => return Err(bad("`contributes` is not an object".to_owned())),
        };
        fields.end()?;
        Ok(Self {
            id,
            name,
            version,
            kind,
            capabilities,
            activation,
            dependencies,
            commands,
            services,
        })
    }
}

pub fn bad(reason: String) -> Refusal {
    Refusal::new(Status::BadJson, reason)
}

fn too_long(what: &str) -> Refusal {
    Refusal::new(
        Status::LimitExceeded,
        format!("`{what}` is longer than {MAX_NAME} bytes"),
    )
}

/// The keys of an object that were not read yet.
pub struct Fields {
    /// What the object is, for the messages.
    of: &'static str,
    left: Object,
}

impl Fields {
    pub const fn new(of: &'static str, left: Object) -> Self {
        Self { of, left }
    }

    pub fn optional(&mut self, key: &str) -> Option<Value> {
        let index = self.left.iter().position(|(name, _)| name == key)?;
        Some(self.left.swap_remove(index).1)
    }

    pub fn required(&mut self, key: &str) -> Result<Value, Refusal> {
        self.optional(key)
            .ok_or_else(|| bad(format!("{} has no `{key}`", self.of)))
    }

    pub fn string(&mut self, key: &str) -> Result<String, Refusal> {
        match self.required(key)? {
            Value::String(text) => Ok(text),
            _ => Err(bad(format!("`{key}` of {} is not a string", self.of))),
        }
    }

    /// Refuses the keys that nobody read: a typo fails loudly.
    pub fn end(self) -> Result<(), Refusal> {
        match self.left.first() {
            None => Ok(()),
            Some((key, _)) => Err(bad(format!("{} has an unknown key {key:?}", self.of))),
        }
    }
}

/// Checks the two versions of section 2 (R-020).
fn check_versions(manifest: &Object, host: &Api) -> Result<(), Refusal> {
    let get = |key: &str| {
        let entry = manifest.iter().find(|(name, _)| name == key);
        entry
            .map(|(_, value)| value)
            .ok_or_else(|| bad(format!("the manifest has no `{key}`")))
    };
    let Value::Integer(abi) = get("abi")? else {
        return Err(bad("`abi` of the manifest is not an integer".to_owned()));
    };
    if *abi != i64::from(ABI_VERSION) {
        return Err(Refusal::new(
            Status::Incompatible,
            format!("it needs plugin ABI {abi}, but this Pleat has {ABI_VERSION}"),
        ));
    }
    let api = match get("api")? {
        Value::String(text) => api_version(text).map(|version| (text, version)),
        _ => None,
    };
    let Some((text, version)) = api else {
        return Err(bad(
            "`api` of the manifest is not a version such as \"0.2\"".to_owned(),
        ));
    };
    if !host.runs(version) {
        return Err(Refusal::new(
            Status::Incompatible,
            format!(
                "it needs plugin API {text}, but this Pleat has {}.{}",
                host.version.0, host.version.1
            ),
        ));
    }
    Ok(())
}

fn api_version(text: &str) -> Option<ApiVersion> {
    let number = |digits: &str| {
        let plain = digits.bytes().all(|byte| byte.is_ascii_digit())
            && (digits == "0" || !digits.starts_with('0'));
        plain.then(|| digits.parse().ok()).flatten()
    };
    let (major, minor) = text.split_once('.')?;
    Some((number(major)?, number(minor)?))
}

/// Whether `text` can be the identifier of a plugin: such a text is also a
/// plain name for a file, whatever the user wrote in a table.
#[must_use]
pub fn is_identifier(text: &str) -> bool {
    identifier(text.to_owned()).is_ok()
}

/// An identifier: `^[a-z0-9]+([._-][a-z0-9]+)*$`, at most 128 bytes.
pub fn identifier(text: String) -> Result<String, Refusal> {
    if text.len() > MAX_NAME {
        return Err(too_long("id"));
    }
    let word = |word: &str| {
        !word.is_empty()
            && word
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    };
    if text.split(['.', '_', '-']).all(word) {
        Ok(text)
    } else {
        Err(bad(format!("{text:?} is not an identifier")))
    }
}

/// An identifier of the plugin's own: it starts with the plugin's and a dot.
pub fn own_identifier(plugin: &str, id: String) -> Result<String, Refusal> {
    let id = identifier(id)?;
    if id
        .strip_prefix(plugin)
        .is_some_and(|rest| rest.starts_with('.'))
    {
        Ok(id)
    } else {
        Err(bad(format!("{id:?} does not start with \"{plugin}.\"")))
    }
}

pub fn version(text: &str) -> Result<Version, Refusal> {
    Version::parse(text).map_err(|error| bad(format!("{text:?} is not a version: {error}")))
}

pub fn version_requirement(text: &str) -> Result<VersionReq, Refusal> {
    VersionReq::parse(text)
        .map_err(|error| bad(format!("{text:?} is not a version requirement: {error}")))
}

/// Checks a trigger of R-015.
fn trigger(text: &str) -> Result<(), Refusal> {
    match text.split_once(':') {
        Some(("on_command" | "on_service" | "on_language", id)) => {
            identifier(id.to_owned()).map(drop)
        }
        Some(("on_extension" | "on_view", value)) if !value.is_empty() => Ok(()),
        _ => Err(bad(format!("unknown activation trigger {text:?}"))),
    }
}

fn dependency(object: Object) -> Result<Dependency, Refusal> {
    let mut fields = Fields::new("a dependency", object);
    let id = identifier(fields.string("id")?)?;
    let version = version_requirement(&fields.string("version")?)?;
    let Value::Bool(optional) = fields.required("optional")? else {
        return Err(bad("`optional` of a dependency is not a boolean".to_owned()));
    };
    fields.end()?;
    Ok(Dependency {
        id,
        version,
        optional,
    })
}

fn contributions(plugin: &str, object: Object) -> Result<(Vec<Command>, Vec<Service>), Refusal> {
    let mut fields = Fields::new("`contributes`", object);
    let commands = objects("commands", fields.optional("commands"))?
        .into_iter()
        .map(|object| {
            let mut fields = Fields::new("a command", object);
            let id = own_identifier(plugin, fields.string("id")?)?;
            let title = fields.string("title")?;
            fields.end()?;
            Ok(Command {
                id,
                title,
                shortcut: None,
            })
        })
        .collect::<Result<_, _>>()?;
    let services = objects("services", fields.optional("services"))?
        .into_iter()
        .map(|object| {
            let mut fields = Fields::new("a service", object);
            let id = own_identifier(plugin, fields.string("id")?)?;
            let version = version(&fields.string("version")?)?;
            fields.end()?;
            Ok(Service { id, version })
        })
        .collect::<Result<_, _>>()?;
    fields.end()?;
    Ok((commands, services))
}

fn array(key: &str, value: Value) -> Result<Vec<Value>, Refusal> {
    match value {
        Value::Array(values) => Ok(values),
        _ => Err(bad(format!("`{key}` is not an array"))),
    }
}

pub fn strings(key: &str, value: Value) -> Result<Vec<String>, Refusal> {
    array(key, value)?
        .into_iter()
        .map(|value| match value {
            Value::String(text) => Ok(text),
            _ => Err(bad(format!("`{key}` holds a value that is not a string"))),
        })
        .collect()
}

/// The objects of an optional array; none if it is absent.
fn objects(key: &str, value: Option<Value>) -> Result<Vec<Object>, Refusal> {
    value
        .map_or(Ok(Vec::new()), |value| array(key, value))?
        .into_iter()
        .map(|value| match value {
            Value::Object(object) => Ok(object),
            _ => Err(bad(format!("`{key}` holds a value that is not an object"))),
        })
        .collect()
}

#[cfg(test)]
mod tests;
