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
    Edit, EditResult, Items, MAX_ERROR_LENGTH, MAX_LOG_LENGTH, MESSAGE_LIMIT, Range, Refusal,
    Status, TextChunk, edit_text_size, read_items, request, write_batch,
};

use crate::PluginHost;
use crate::grants::Grants;
use crate::json;
use crate::limits::Limit;
use crate::manifest::{Command, Fields, Manifest, bad, identifier, own_identifier};
use crate::versions::{API, Api, Deprecation};

/// How many bytes that the host reads or writes cost one unit of fuel: as
/// many as one WASM instruction moves.
const BYTES_PER_FUEL: u64 = 8;
/// The fuel that each range read and each replacement of an edit costs.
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

/// What a call may change, and nothing else changed yet.
#[derive(Debug)]
pub struct Transaction {
    /// The active document; none during `activate` and `deactivate`.
    pub document: Option<Document>,
    /// The commands it registered.
    pub commands: Vec<Command>,
    /// The events it subscribed to.
    pub subscriptions: Vec<String>,
    /// The events it published, in order.
    pub events: Vec<Event>,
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
    handle: u64,
    /// The buffer's revision when the call began.
    base: u64,
    text: RopeStorage,
    /// The staged replacements, each in the text after the ones before it.
    staged: Vec<(ByteRange<usize>, String)>,
}

impl Document {
    pub fn new(handle: u64, buffer: &Buffer) -> Self {
        Self {
            handle,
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
        if handle != self.handle {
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
            document: self.handle,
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
            document: self.handle,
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
    manifest: Arc<Manifest>,
    /// What configuration grants the plugin; nothing until
    /// [`with_grants`](Self::with_grants).
    grants: Option<Arc<Grants>>,
    /// The commands that all plugins registered before this call.
    registered: Vec<Command>,
    /// The events that the plugin subscribed to before this call.
    subscribed: Vec<String>,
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
    /// The bytes of the events that it published in this call.
    events_size: usize,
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
        registered: Vec<Command>,
        input: Vec<u8>,
        document: Option<Document>,
    ) -> Self {
        Self {
            handle,
            manifest,
            grants: None,
            registered,
            subscribed: Vec::new(),
            input,
            transaction: Transaction {
                document,
                commands: Vec::new(),
                subscriptions: Vec::new(),
                events: Vec::new(),
            },
            host: None,
            result: None,
            failure: None,
            message: None,
            own_size: 0,
            events_size: 0,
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

    /// The same call of a plugin that has registered these commands and
    /// subscribed to these events. All of them together take no more room
    /// than one message.
    pub fn with_own(mut self, commands: &[Command], subscriptions: &[String]) -> Self {
        self.own_size = commands.iter().map(Command::size).sum::<usize>()
            + subscriptions.iter().map(String::len).sum::<usize>();
        self.subscribed = subscriptions.to_vec();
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

    /// `output_write`. The host makes no invocation with an output yet
    /// (section 8.6), so it is always refused.
    pub fn output_write(&self, call: u64) -> Answer<()> {
        self.check(call)?;
        Err(Refusal::new(
            Status::InvalidArgument,
            "this call has no output".to_owned(),
        ))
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
            request::REGISTER => self.register(input),
            request::EVENT_SUBSCRIBE => {
                self.grant("events.subscribe")?;
                self.event_subscribe(input)
            }
            request::EVENT_PUBLISH => {
                self.grant("events.publish")?;
                self.event_publish(input)
            }
            // The other kinds of API 0.1 come with plan increments 10 and 11.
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
        // The other extension points come with plan increments 10 and 11.
        if point != "command" {
            return Err(Refusal::new(
                Status::Unsupported,
                format!("this Pleat has no extension point {point:?}"),
            ));
        }
        let id = own_identifier(&self.manifest.id, fields.string("id")?)?;
        let title = fields.string("title")?;
        // Checked only: shortcuts come with the shell (plan increment 12).
        match fields.optional("shortcut") {
            None | Some(json::Value::String(_)) => {}
            Some(_) => return Err(bad("`shortcut` is not a string".to_owned())),
        }
        fields.end()?;
        self.charge((self.registered.len() + self.transaction.commands.len()) as u64)?;
        let staged = &self.transaction.commands;
        if self.registered.iter().chain(staged).any(|c| c.id == id) {
            return Err(Refusal::new(
                Status::InvalidArgument,
                format!("the command {id:?} is registered already"),
            ));
        }
        let command = Command { id, title };
        self.own_size = self.kept(command.size())?;
        self.transaction.commands.push(command);
        Ok(b"{}".to_vec())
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
            format!("the plugin's commands and subscriptions need more than {limit} bytes"),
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
        let staged = &self.transaction.subscriptions;
        // A second subscription changes nothing.
        if !self.subscribed.iter().chain(staged).any(|s| *s == name) {
            self.own_size = self.kept(name.len())?;
            self.transaction.subscriptions.push(name);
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
        if !matches!(payload, json::Value::Object(_)) {
            return Err(bad("`payload` is not an object".to_owned()));
        }
        let too_much = |what: String| Err(Refusal::new(Status::LimitExceeded, what));
        if payload.depth() > MAX_WRAPPED_DEPTH {
            return too_much(format!(
                "`payload` nests deeper than {MAX_WRAPPED_DEPTH} levels"
            ));
        }
        let payload = json::raw(text, "payload")
            .ok_or_else(|| Refusal::new(Status::Internal, "`payload` cannot be read".to_owned()))?;
        let room = wrapped_room(self.message_limit);
        if payload.len() > room {
            return too_much(format!("`payload` is longer than {room} bytes"));
        }
        let size = self.events_size + name.len() + payload.len();
        if size > self.message_limit {
            return too_much(format!(
                "the events of one call need more than {} bytes",
                self.message_limit
            ));
        }
        self.events_size = size;
        self.transaction.events.push(Event { name, payload });
        Ok(b"{}".to_vec())
    }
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
        request::SURFACE_UPDATE => Some("ui.render"),
        request::SERVICE_FIND | request::SERVICE_CALL => Some("services.call"),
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
