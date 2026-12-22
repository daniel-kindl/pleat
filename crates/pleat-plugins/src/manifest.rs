//! A plugin's manifest: what it is, needs and offers, read from its file
//! without running it (`docs/abi/v1.md`, sections 2, 6, 11.2 and 13; R-015,
//! R-020).

use std::fmt;

use semver::{Version, VersionReq};

use crate::json::{self, Object, Value};
use crate::section;

/// The ABI version the host supports.
const ABI: i64 = 1;
/// The plugin API version of the host, major and minor.
const API: (u64, u64) = (0, 1);
/// The most bytes of an identifier or a plugin's name.
const MAX_NAME: usize = 128;
/// The most bytes of an error message (section 6).
const MAX_MESSAGE: usize = 4_096;
/// The capability names (section 13).
const CAPABILITIES: [&str; 17] = [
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

/// The status that the ABI gives to a reason for a refusal (section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// A value breaks a rule of the ABI.
    InvalidArgument,
    /// A wrong magic number.
    BadMagic,
    /// Another ABI version in a record's header.
    BadVersion,
    /// A record's size is too small or larger than the bytes present.
    BadSize,
    /// An offset or length points outside its record or file.
    BadLength,
    /// Text that is not UTF-8.
    InvalidUtf8,
    /// Another ABI or API version, or another kind of file.
    Incompatible,
    /// A length or depth is over its limit.
    LimitExceeded,
    /// The JSON breaks the rules of the ABI or the manifest.
    BadJson,
}

/// Why the host refuses a plugin before any of its code loads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    status: Status,
    reason: String,
}

impl Refusal {
    /// The reason can quote the plugin's file, so it is cut to the limit of
    /// a message.
    pub(crate) fn new(status: Status, mut reason: String) -> Self {
        reason.truncate(reason.floor_char_boundary(MAX_MESSAGE));
        Self { status, reason }
    }

    /// The ABI's status for it.
    #[must_use]
    pub const fn status(&self) -> Status {
        self.status
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.reason)
    }
}

impl std::error::Error for Refusal {}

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
}

/// A service that the plugin provides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// Its identifier.
    pub id: String,
    /// Its version.
    pub version: Version,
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
    /// Reads the manifest of the WASM plugin `file` and checks that this
    /// host can run it. Runs none of its code.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] if the file is no WASM core module, if its manifest is
    /// missing, duplicated or malformed, or if it is for another ABI
    /// version, API version or kind of plugin.
    pub fn from_wasm(file: &[u8]) -> Result<Self, Refusal> {
        let manifest = json::parse(section::manifest_json(file)?)?;
        // First: a manifest for another version may have other keys.
        check_versions(&manifest)?;
        Self::from_object(manifest)
    }

    fn from_object(manifest: Object) -> Result<Self, Refusal> {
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
        match fields.string("kind")?.as_str() {
            "wasm" => {}
            "native" => {
                return Err(Refusal::new(
                    Status::Incompatible,
                    "the manifest is for a native plugin, but the file is WASM".to_owned(),
                ));
            }
            kind => return Err(bad(format!("unknown kind {kind:?}"))),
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
            capabilities,
            activation,
            dependencies,
            commands,
            services,
        })
    }
}

fn bad(reason: String) -> Refusal {
    Refusal::new(Status::BadJson, reason)
}

fn too_long(what: &str) -> Refusal {
    Refusal::new(
        Status::LimitExceeded,
        format!("`{what}` is longer than {MAX_NAME} bytes"),
    )
}

/// The keys of an object that were not read yet.
struct Fields {
    /// What the object is, for the messages.
    of: &'static str,
    left: Object,
}

impl Fields {
    const fn new(of: &'static str, left: Object) -> Self {
        Self { of, left }
    }

    fn optional(&mut self, key: &str) -> Option<Value> {
        let index = self.left.iter().position(|(name, _)| name == key)?;
        Some(self.left.swap_remove(index).1)
    }

    fn required(&mut self, key: &str) -> Result<Value, Refusal> {
        self.optional(key)
            .ok_or_else(|| bad(format!("{} has no `{key}`", self.of)))
    }

    fn string(&mut self, key: &str) -> Result<String, Refusal> {
        match self.required(key)? {
            Value::String(text) => Ok(text),
            _ => Err(bad(format!("`{key}` of {} is not a string", self.of))),
        }
    }

    /// Refuses the keys that nobody read: a typo fails loudly.
    fn end(self) -> Result<(), Refusal> {
        match self.left.first() {
            None => Ok(()),
            Some((key, _)) => Err(bad(format!("{} has an unknown key {key:?}", self.of))),
        }
    }
}

/// Checks the two versions of section 2. While the API is 0.x, its minor
/// must be the host's (R-020).
fn check_versions(manifest: &Object) -> Result<(), Refusal> {
    let get = |key: &str| {
        let entry = manifest.iter().find(|(name, _)| name == key);
        entry
            .map(|(_, value)| value)
            .ok_or_else(|| bad(format!("the manifest has no `{key}`")))
    };
    let Value::Integer(abi) = get("abi")? else {
        return Err(bad("`abi` of the manifest is not an integer".to_owned()));
    };
    if *abi != ABI {
        return Err(Refusal::new(
            Status::Incompatible,
            format!("it needs plugin ABI {abi}, but this Pleat has {ABI}"),
        ));
    }
    let api = match get("api")? {
        Value::String(text) => api_version(text).map(|version| (text, version)),
        _ => None,
    };
    let Some((text, version)) = api else {
        return Err(bad(
            "`api` of the manifest is not a version such as \"0.1\"".to_owned(),
        ));
    };
    if version != API {
        return Err(Refusal::new(
            Status::Incompatible,
            format!(
                "it needs plugin API {text}, but this Pleat has {}.{}",
                API.0, API.1
            ),
        ));
    }
    Ok(())
}

fn api_version(text: &str) -> Option<(u64, u64)> {
    let number = |digits: &str| {
        let plain = digits.bytes().all(|byte| byte.is_ascii_digit())
            && (digits == "0" || !digits.starts_with('0'));
        plain.then(|| digits.parse().ok()).flatten()
    };
    let (major, minor) = text.split_once('.')?;
    Some((number(major)?, number(minor)?))
}

/// An identifier: `^[a-z0-9]+([._-][a-z0-9]+)*$`, at most 128 bytes.
fn identifier(text: String) -> Result<String, Refusal> {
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

fn version(text: &str) -> Result<Version, Refusal> {
    Version::parse(text).map_err(|error| bad(format!("{text:?} is not a version: {error}")))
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
    let version = fields.string("version")?;
    let version = VersionReq::parse(&version)
        .map_err(|error| bad(format!("{version:?} is not a version requirement: {error}")))?;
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
    // A plugin's own identifiers start with its identifier and a dot.
    let own = |id: String| {
        let id = identifier(id)?;
        if id
            .strip_prefix(plugin)
            .is_some_and(|rest| rest.starts_with('.'))
        {
            Ok(id)
        } else {
            Err(bad(format!("{id:?} does not start with \"{plugin}.\"")))
        }
    };
    let mut fields = Fields::new("`contributes`", object);
    let commands = objects("commands", fields.optional("commands"))?
        .into_iter()
        .map(|object| {
            let mut fields = Fields::new("a command", object);
            let id = own(fields.string("id")?)?;
            let title = fields.string("title")?;
            fields.end()?;
            Ok(Command { id, title })
        })
        .collect::<Result<_, _>>()?;
    let services = objects("services", fields.optional("services"))?
        .into_iter()
        .map(|object| {
            let mut fields = Fields::new("a service", object);
            let id = own(fields.string("id")?)?;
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

fn strings(key: &str, value: Value) -> Result<Vec<String>, Refusal> {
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
