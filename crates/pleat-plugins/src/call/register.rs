//! What a call registers with the `register` request (section 11.3).

use pleat_plugin_api::{MAX_STYLES, Refusal, Status};

use super::messages::no_host;
use super::transaction::owned;
use super::{Answer, Call, Transaction, utf8};
use crate::manifest::{
    Command, Fields, Highlighter, Transform, bad, identifier, own_identifier, strings, version,
};
use crate::surfaces::{OwnSurface, Surface, SurfaceKind};
use crate::{Service, json, next};

impl Call {
    pub(super) fn register(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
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
