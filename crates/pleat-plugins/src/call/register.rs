//! What a call registers with the `register` request (section 11.3).

use std::collections::HashSet;

use pleat_plugin_api::{
    MAX_FILE_PATTERN_LENGTH, MAX_FILE_PATTERNS, MAX_RENDERER_LANGUAGES, MAX_STYLES,
    MAX_THEME_TOKENS, Refusal, Status,
};
use pleat_strings::plugins as strings;

use super::transaction::owned;
use super::{Answer, Call, Transaction, utf8};
use crate::manifest::{
    Command, Fields, FileType, Highlighter, Renderer, Transform, bad, identifier, own_identifier,
    strings, version,
};
use crate::surfaces::{OwnSurface, Side, Surface, SurfaceKind};
use crate::{Appearance, Color, Service, Theme, ViewMode, WorkspaceProvider, json};

impl Call {
    pub(super) fn register(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let mut fields = Fields::new(
            strings::reason::INPUT_OF_REGISTER,
            json::parse(utf8(input)?)?,
        );
        let point = fields.string("point")?;
        let capabilities: &[&str] = match point.as_str() {
            "command" => &["commands.register"],
            "highlighter" | "file_type" => &["document.read"],
            "transform" => &["document.read", "document.edit"],
            "renderer" => &["document.read", "ui.render"],
            "panel" | "surface" | "theme" => &["ui.render"],
            "service" => &["services.provide"],
            "workspace_provider" => &["workspace.read", "workspace.write"],
            _ => &[],
        };
        for capability in capabilities {
            self.grant(capability)?;
        }
        if capabilities.is_empty() {
            return Err(Refusal::new(
                Status::Unsupported,
                strings::reason::no_extension_point(&format_args!("{point:?}")),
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
        if point == "file_type" {
            return self.register_file_type(id, title, fields);
        }
        if point == "renderer" {
            return self.register_renderer(id, title, fields);
        }
        if point == "theme" {
            return self.register_theme(id, title, fields);
        }
        if point == "workspace_provider" {
            fields.end()?;
            self.check_new(&id)?;
            let provider = WorkspaceProvider { id, title };
            self.own_size = self.kept(provider.size())?;
            let staged = &mut self.transaction.workspace_providers;
            staged.push((self.plugin, provider));
            return Ok(b"{}".to_vec());
        }
        if point == "transform" {
            fields.end()?;
            self.check_new(&id)?;
            let transform = Transform { id, title };
            self.own_size = self.kept(transform.size())?;
            self.transaction.transforms.push((self.plugin, transform));
            return Ok(b"{}".to_vec());
        }
        let shortcut = shortcut(&mut fields)?;
        fields.end()?;
        self.check_new(&id)?;
        let command = Command {
            id,
            title,
            shortcut,
        };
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
            Some(_) => return Err(bad(strings::reason::BOUND_NO_BOOLEAN.to_owned())),
        };
        let (side, shortcut) = match kind {
            SurfaceKind::Panel => (side(&mut fields)?, shortcut(&mut fields)?),
            SurfaceKind::Surface => (Side::default(), None),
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
            side,
            shortcut,
            tree: None,
            handle: 0,
        };
        let own_size = self.kept(surface.size())?;
        surface.handle = self.handles.next();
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

    fn register_file_type(
        &mut self,
        id: String,
        title: String,
        mut fields: Fields,
    ) -> Answer<Vec<u8>> {
        let language = identifier(fields.string("language")?)?;
        let mut patterns = |key: &str| match fields.optional(key) {
            None => Ok(Vec::new()),
            Some(value) => strings(key, value),
        };
        let file_type = FileType {
            id,
            title,
            language,
            extensions: patterns("extensions")?,
            names: patterns("names")?,
        };
        fields.end()?;
        check_patterns(&file_type)?;
        self.check_new(&file_type.id)?;
        self.own_size = self.kept(file_type.size())?;
        self.transaction.file_types.push((self.plugin, file_type));
        Ok(b"{}".to_vec())
    }

    fn register_renderer(
        &mut self,
        id: String,
        title: String,
        mut fields: Fields,
    ) -> Answer<Vec<u8>> {
        let languages = strings("languages", fields.required("languages")?)?;
        let modes = strings("modes", fields.required("modes")?)?;
        let styles = strings("styles", fields.required("styles")?)?;
        let parts = match fields.optional("parts") {
            None => false,
            Some(json::Value::Bool(parts)) => parts,
            Some(_) => return Err(bad(strings::reason::PARTS_NO_BOOLEAN.to_owned())),
        };
        fields.end()?;
        if languages.len() > MAX_RENDERER_LANGUAGES {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::too_many_languages(&MAX_RENDERER_LANGUAGES),
            ));
        }
        let languages = languages.into_iter().map(identifier);
        let languages = languages.collect::<Answer<Vec<_>>>()?;
        check_distinct("languages", &languages)?;
        check_distinct("modes", &modes)?;
        check_styles(&styles)?;
        let modes = modes.iter().map(|name| {
            ViewMode::named(name).ok_or_else(|| {
                Refusal::new(
                    Status::InvalidArgument,
                    strings::reason::UNKNOWN_MODE.to_owned(),
                )
            })
        });
        let renderer = Renderer {
            id,
            title,
            languages,
            modes: modes.collect::<Answer<_>>()?,
            styles,
            parts,
        };
        self.check_new(&renderer.id)?;
        self.own_size = self.kept(renderer.size())?;
        self.transaction.renderers.push((self.plugin, renderer));
        Ok(b"{}".to_vec())
    }

    fn register_theme(&mut self, id: String, title: String, mut fields: Fields) -> Answer<Vec<u8>> {
        let appearance = fields.string("appearance")?;
        let json::Value::Object(tokens) = fields.required("tokens")? else {
            return Err(bad(strings::reason::TOKENS_NO_OBJECT.to_owned()));
        };
        fields.end()?;
        let invalid = |reason| Refusal::new(Status::InvalidArgument, reason);
        let appearance = Appearance::named(&appearance)
            .ok_or_else(|| invalid(strings::reason::UNKNOWN_APPEARANCE.to_owned()))?;
        if tokens.len() > MAX_THEME_TOKENS {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::too_many_tokens(&MAX_THEME_TOKENS),
            ));
        }
        let tokens = tokens.into_iter().map(|(name, value)| {
            let name = identifier(name).map_err(|refusal| match refusal.status() {
                // The name is no value of a wrong type.
                Status::BadJson => invalid(refusal.to_string()),
                _ => refusal,
            })?;
            let json::Value::String(text) = value else {
                return Err(bad(strings::reason::color_no_string(&format_args!(
                    "{name:?}"
                ))));
            };
            let color = Color::parse(&text)
                .ok_or_else(|| invalid(strings::reason::no_color(&format_args!("{name:?}"))))?;
            Ok((name, color))
        });
        let theme = Theme {
            id,
            title,
            appearance,
            tokens: tokens.collect::<Answer<_>>()?,
        };
        self.check_new(&theme.id)?;
        self.own_size = self.kept(theme.size())?;
        self.transaction.themes.push((self.plugin, theme));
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
            + self.transaction.file_types.len()
            + self.transaction.renderers.len()
            + self.transaction.themes.len()
            + self.transaction.workspace_providers.len()
            + self.transaction.surfaces.len()
            + self.transaction.services.len();
        self.charge(count as u64)?;
        let Transaction {
            commands,
            transforms,
            highlighters,
            file_types,
            renderers,
            themes,
            workspace_providers,
            surfaces,
            services,
            ..
        } = &self.transaction;
        let known = self.registered.iter();
        let mut known = known
            .chain(owned(commands).map(|command| &command.id))
            .chain(owned(transforms).map(|transform| &transform.id))
            .chain(owned(highlighters).map(|highlighter| &highlighter.id))
            .chain(owned(file_types).map(|file_type| &file_type.id))
            .chain(owned(renderers).map(|renderer| &renderer.id))
            .chain(owned(themes).map(|theme| &theme.id))
            .chain(owned(workspace_providers).map(|provider| &provider.id))
            .chain(owned(surfaces).map(|surface| &surface.id))
            .chain(self.services.iter().map(|service| &service.id))
            .chain(owned(services).map(|service| &service.id));
        if known.any(|known| known == id) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::registered_already(&format_args!("{id:?}")),
            ));
        }
        Ok(())
    }
}

/// The shortcut that a command or a panel proposes.
fn shortcut(fields: &mut Fields) -> Answer<Option<String>> {
    match fields.optional("shortcut") {
        None => Ok(None),
        Some(json::Value::String(shortcut)) => Ok(Some(shortcut)),
        Some(_) => Err(bad(strings::reason::SHORTCUT_NO_STRING.to_owned())),
    }
}

/// The side of a panel.
fn side(fields: &mut Fields) -> Answer<Side> {
    match fields.optional("side") {
        None => Ok(Side::default()),
        Some(json::Value::String(side)) if side == "left" => Ok(Side::Left),
        Some(json::Value::String(side)) if side == "right" => Ok(Side::Right),
        Some(json::Value::String(_)) => Err(Refusal::new(
            Status::InvalidArgument,
            strings::reason::UNKNOWN_SIDE.to_owned(),
        )),
        Some(_) => Err(bad(strings::reason::UNKNOWN_SIDE.to_owned())),
    }
}

/// Checks that a list of a renderer has something, and nothing twice.
fn check_distinct(key: &str, texts: &[String]) -> Answer<()> {
    let mut known = HashSet::new();
    if !texts.is_empty() && texts.iter().all(|text| known.insert(text)) {
        return Ok(());
    }
    Err(Refusal::new(
        Status::InvalidArgument,
        strings::reason::empty_or_twice(&key),
    ))
}

fn check_styles(styles: &[String]) -> Answer<()> {
    if styles.len() <= MAX_STYLES {
        return Ok(());
    }
    Err(Refusal::new(
        Status::LimitExceeded,
        strings::reason::too_many_styles(&MAX_STYLES),
    ))
}

/// Checks the extensions and names of a file type (sections 6 and 11.3).
fn check_patterns(file_type: &FileType) -> Answer<()> {
    let FileType {
        extensions, names, ..
    } = file_type;
    if extensions.is_empty() && names.is_empty() {
        return Err(Refusal::new(
            Status::InvalidArgument,
            strings::reason::NO_PATTERN.to_owned(),
        ));
    }
    if extensions.len().max(names.len()) > MAX_FILE_PATTERNS {
        return Err(Refusal::new(
            Status::LimitExceeded,
            strings::reason::too_many_patterns(&MAX_FILE_PATTERNS),
        ));
    }
    for text in extensions.iter().chain(names) {
        if text.len() > MAX_FILE_PATTERN_LENGTH {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::pattern_too_long(&MAX_FILE_PATTERN_LENGTH),
            ));
        }
        // The JSON reader refused U+0000.
        if text.is_empty() || text.contains(['/', '\\']) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::no_file_pattern(&format_args!("{text:?}")),
            ));
        }
    }
    let dotted = |text: &&String| text.starts_with('.') || text.ends_with('.');
    if let Some(extension) = extensions.iter().find(dotted) {
        return Err(Refusal::new(
            Status::InvalidArgument,
            strings::reason::dot_at_the_end(&format_args!("{extension:?}")),
        ));
    }
    Ok(())
}
