//! The requests that reach other plugins: services and events (R-018;
//! sections 11.5 and 11.6).

use pleat_plugin_api::{Refusal, Status};

use super::transaction::{Event, ServiceCall, own};
use super::{Answer, Call, utf8};
use crate::manifest::{Fields, bad, identifier, own_identifier, version_requirement};
use crate::{PluginHost, json};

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

impl Call {
    /// Keeps the answer of a workspace provider (section 11.9).
    pub(super) fn workspace_output(&mut self, output: &[u8]) -> Answer<()> {
        let output = json::parse(utf8(output)?)?;
        if let Some(question) = &self.transaction.question {
            self.transaction.workspaces = Some(question.read(output)?);
        }
        Ok(())
    }

    pub(super) fn service_find(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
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

    pub(super) fn service_call(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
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

    pub(super) fn event_subscribe(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let object = json::parse(utf8(input)?)?;
        let mut fields = Fields::new("the input of `event_subscribe`", object);
        let name = identifier(fields.string("event")?)?;
        fields.end()?;
        // The only one of API 0.2 goes to the plugin whose job ended, without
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

    pub(super) fn event_publish(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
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
pub fn no_host() -> Refusal {
    Refusal::new(Status::Internal, "the call has no host".to_owned())
}
