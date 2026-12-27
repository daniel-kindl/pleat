//! The requests that reach other plugins: services and events (R-018;
//! sections 11.5 and 11.6).

use pleat_plugin_api::{Refusal, Status};
use pleat_strings::plugins as strings;

use super::transaction::{Event, ServiceCall, StagedJob, own};
use super::{Answer, Call, utf8};
use crate::jobs::{MAX_JOBS, not_in_a_job};
use crate::manifest::{Fields, bad, identifier, own_identifier, version_requirement};
use crate::roots::CHANGED;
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
        self.check_no_job()?;
        let object = json::parse(utf8(input)?)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_SERVICE_FIND, object);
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
        self.check_no_job()?;
        let text = utf8(input)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_SERVICE_CALL, json::parse(text)?);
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
        let mut fields = Fields::new(strings::reason::INPUT_OF_EVENT_SUBSCRIBE, object);
        let name = identifier(fields.string("event")?)?;
        fields.end()?;
        // `pleat.job.finished` goes to the plugin whose job ended, without a
        // subscription (section 11.7).
        if name.starts_with(HOST_EVENTS) && name != CHANGED {
            return Err(Refusal::new(
                Status::NotFound,
                strings::reason::no_event_of_pleat(&format_args!("{name:?}")),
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
        let mut fields = Fields::new(strings::reason::INPUT_OF_EVENT_PUBLISH, json::parse(text)?);
        let name = own_identifier(&self.manifest.id, fields.string("event")?)?;
        let payload = fields.required("payload")?;
        fields.end()?;
        if name.starts_with(HOST_EVENTS) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::event_of_pleat(&format_args!("{name:?}")),
            ));
        }
        let payload = self.wrapped(text, "payload", &payload)?;
        let size = self.transaction.events_size + name.len() + payload.len();
        if size > self.message_limit {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::events_too_long(&self.message_limit),
            ));
        }
        self.transaction.events_size = size;
        let event = Event { name, payload };
        self.transaction.events.push((self.plugin, event));
        Ok(b"{}".to_vec())
    }

    /// Refuses what needs the host, which is not there in a job.
    fn check_no_job(&self) -> Answer<()> {
        self.cancelled
            .as_ref()
            .map_or(Ok(()), |_| Err(not_in_a_job()))
    }

    pub(super) fn job_spawn(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let text = utf8(input)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_JOB_SPAWN, json::parse(text)?);
        let name = own_identifier(&self.manifest.id, fields.string("name")?)?;
        let params = fields.required("params")?;
        fields.end()?;
        let params = self.wrapped(text, "params", &params)?;
        let staged = own(self.plugin, &self.transaction.jobs);
        let sizes = staged.map(|job| job.params.len());
        let queued = self.jobs.iter().map(|(_, size)| *size);
        let sizes = sizes.chain(queued).collect::<Vec<_>>();
        self.charge(sizes.len() as u64)?;
        let over = |what: String| Err(Refusal::new(Status::LimitExceeded, what));
        if sizes.len() >= MAX_JOBS {
            return over(strings::reason::too_many_jobs(&MAX_JOBS));
        }
        if sizes.iter().sum::<usize>() + params.len() > self.message_limit {
            return over(strings::reason::jobs_too_long(&self.message_limit));
        }
        let handle = self.handles.next();
        let job = StagedJob {
            handle,
            name,
            params,
            is_stopped: false,
        };
        self.transaction.jobs.push((self.plugin, job));
        Ok(format!(r#"{{"job":"{handle:016x}"}}"#).into_bytes())
    }

    pub(super) fn job_cancel(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let object = json::parse(utf8(input)?)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_JOB_CANCEL, object);
        let handle = json_handle(&fields.string("job")?)?;
        fields.end()?;
        if self.job == Some(handle) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::CANCELS_ITSELF.to_owned(),
            ));
        }
        self.charge(self.jobs.len() as u64)?;
        if !self.transaction.cancel_job(self.plugin, handle) {
            let place = self.jobs.iter().position(|(queued, _)| *queued == handle);
            let place = place.ok_or_else(|| {
                Refusal::new(
                    Status::StaleHandle,
                    strings::reason::JOB_DOES_NOT_WAIT.to_owned(),
                )
            })?;
            // The host does it after this call, also if it fails: until then
            // no job of this plugin can begin.
            if !self.cancelled_jobs.push(handle) {
                return Err(Refusal::new(
                    Status::Cancelled,
                    strings::reason::JOB_CANCELLED.to_owned(),
                ));
            }
            self.jobs.remove(place);
        }
        Ok(b"{}".to_vec())
    }

    /// The text of `value`, the object at `key` of the message `json`, if the
    /// host can wrap it in a message of its own (section 11.1).
    fn wrapped(&self, json: &str, key: &str, value: &json::Value) -> Answer<String> {
        if !matches!(value, json::Value::Object(_)) {
            return Err(bad(strings::reason::no_object(&key)));
        }
        let too_much = |what: String| Err(Refusal::new(Status::LimitExceeded, what));
        if value.depth() > MAX_WRAPPED_DEPTH {
            return too_much(strings::reason::nests_too_deep(&key, &MAX_WRAPPED_DEPTH));
        }
        let text = json::raw(json, key)
            .ok_or_else(|| Refusal::new(Status::Internal, strings::reason::cannot_be_read(&key)))?;
        let room = wrapped_room(self.message_limit);
        if text.len() > room {
            return too_much(strings::reason::value_too_long(&key, &room));
        }
        Ok(text)
    }
}

/// Checks that `output` is a JSON object that the host can wrap in a message of
/// at most `message_limit` bytes (section 11.1).
pub fn check_wrapped(output: &[u8], message_limit: usize) -> Answer<()> {
    let depth = json::Value::Object(json::parse(utf8(output)?)?).depth();
    let room = wrapped_room(message_limit);
    if depth > MAX_WRAPPED_DEPTH || output.len() > room {
        return Err(Refusal::new(
            Status::LimitExceeded,
            strings::reason::too_long_or_deep(&room, &MAX_WRAPPED_DEPTH),
        ));
    }
    Ok(())
}

/// A handle in JSON: exactly 16 lowercase hexadecimal digits (section 5).
pub(super) fn json_handle(text: &str) -> Answer<u64> {
    let digit = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    let handle = Some(text).filter(|text| text.len() == 16 && text.bytes().all(digit));
    handle
        .and_then(|text| u64::from_str_radix(text, 16).ok())
        .ok_or_else(|| bad(strings::reason::no_handle(&format_args!("{text:?}"))))
}

/// Only a call that no host makes has none, as in the tests of this module.
pub fn no_host() -> Refusal {
    Refusal::new(Status::Internal, strings::reason::NO_HOST.to_owned())
}
