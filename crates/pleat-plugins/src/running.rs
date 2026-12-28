//! Runs a call of a plugin, commits what it staged, and delivers the events
//! that it published (R-018).

use std::sync::Arc;

use pleat_kernel::Buffer;
use pleat_plugin_api::{Refusal, Status, invoke};
use pleat_strings::plugins as strings;

use crate::call::{Call, Document, Transaction, wrapped_room};
use crate::metrics::{self, Used};
use crate::runtime::{Function, Program, Stop};
use crate::workspaces::Answer;
use crate::{Active, Highlights, Kind, Limit, Plugin, PluginError, PluginHost, Problem};

/// The most event calls after one action of the user. Each has its own fuel,
/// so without this two plugins that answer each other's events would never
/// end. Together they get as much as one background job.
pub const MAX_EVENT_CALLS: usize = 100;

/// What an invocation answered, for the one that asked.
pub struct Reply {
    /// The answer of a highlighter.
    pub found: Highlights,
    /// The answer of a workspace provider.
    pub workspaces: Option<Answer>,
}

/// A render cannot edit the document: each edit would ask for the next render,
/// without an end.
pub(crate) fn refuse_edits(transaction: &Transaction) -> Result<(), PluginError> {
    let document = transaction.document.as_ref();
    if !document.is_some_and(Document::is_edited) {
        return Ok(());
    }
    Err(PluginError::Commit(Refusal::new(
        Status::Unsupported,
        strings::reason::RENDER_EDITED.to_owned(),
    )))
}

impl PluginHost {
    /// A call of a plugin, which sees what the plugins have registered.
    pub(crate) fn call(&mut self, index: usize, input: Vec<u8>, transaction: Transaction) -> Call {
        let handle = self.handles.next();
        let plugin = &self.plugins[index];
        let manifest = Arc::clone(&plugin.manifest);
        let call = Call::new(handle, manifest, self.registered(), input, None)
            .continuing(index, transaction)
            .with_api(self.api)
            .with_message_limit(plugin.limits.message)
            .with_grants(Arc::clone(&plugin.grants))
            .with_handles(self.handles.clone())
            .with_jobs(self.jobs.queued_of(index))
            .with_values(Arc::clone(&plugin.values))
            .with_storages(self.storages.clone())
            .with_roots(self.roots.clone());
        match plugin.active() {
            Some(active) => call.with_own(active, &self.views),
            None => call,
        }
    }

    /// Runs one call and returns its staged effects, which count only if it
    /// succeeded, and its output.
    pub(crate) fn run(
        &mut self,
        index: usize,
        program: &mut dyn Program,
        function: Function,
        call: Call,
    ) -> (Transaction, Result<Vec<u8>, PluginError>) {
        self.running += 1;
        let host = std::mem::replace(self, Self::vacant());
        let (mut call, result, used) = metrics::measure(program, function, call.with_host(host));
        if let Some(host) = call.take_host() {
            *self = host;
        }
        self.running -= 1;
        if self.running > 0 {
            self.provider_fuel += used.fuel;
        }
        self.completed(index, function, call, result, used)
    }

    /// What a call of `function` that has returned staged, and its output. It
    /// used `used`.
    pub(crate) fn completed(
        &mut self,
        index: usize,
        function: Function,
        mut call: Call,
        result: Result<i32, Stop>,
        mut used: Used,
    ) -> (Transaction, Result<Vec<u8>, PluginError>) {
        self.report_deprecated(index, call.deprecated());
        let mut output = Ok(call.take_output());
        if let (Function::Invoke(kind), Ok(0)) = (function, &result) {
            let limit = call.fuel_limit(&self.plugins[index].limits);
            // The host's work on it costs what is left, as in a request.
            if self.plugins[index].manifest.kind == Kind::Wasm {
                call.set_fuel(limit.saturating_sub(used.fuel));
            }
            output = output.and_then(|output| match call.stage_output(kind, output) {
                Ok(left) => Ok(left),
                Err(_) if call.is_out_of_fuel() => Err(PluginError::Limit(Limit::Fuel(limit))),
                Err(refusal) => Err(PluginError::Output(refusal)),
            });
            if self.plugins[index].manifest.kind == Kind::Wasm {
                used.fuel = limit.saturating_sub(call.fuel().unwrap_or(0));
            }
        }
        // A native plugin cannot be stopped, so its call fails now.
        let exhausted = call.exhausted();
        self.cancel_queued(index, &call.cancelled_jobs().take());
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
        let plugin = &mut self.plugins[index];
        let kind = plugin.manifest.kind;
        plugin
            .counters
            .called(function, kind, used, result.is_err());
        (transaction, result)
    }

    /// Runs one invocation of a plugin that has started, and commits its
    /// effects if it succeeded.
    pub(crate) fn invoke(
        &mut self,
        index: usize,
        kind: u32,
        input: Vec<u8>,
        transaction: Transaction,
        buffer: &mut Buffer,
    ) -> Result<Reply, PluginError> {
        let (transaction, result) = self.enter(index, kind, input, transaction);
        result?;
        let effect = self.take_effect(transaction, buffer);
        self.count_refused(index, true, &effect);
        effect
    }

    /// The same for a render, which cannot edit the document.
    pub(crate) fn invoke_render(
        &mut self,
        index: usize,
        input: Vec<u8>,
        transaction: Transaction,
        buffer: &mut Buffer,
    ) -> Result<(), PluginError> {
        let (transaction, result) = self.enter(index, invoke::RENDER, input, transaction);
        let returned = result.is_ok();
        let result = result
            .and_then(|_| refuse_edits(&transaction))
            .and_then(|()| self.take_effect(transaction, buffer));
        self.count_refused(index, returned, &result);
        self.stop_quarantined();
        result.map(drop)
    }

    /// Commits what a call that succeeded staged.
    pub(crate) fn take_effect(
        &mut self,
        mut transaction: Transaction,
        buffer: &mut Buffer,
    ) -> Result<Reply, PluginError> {
        transaction.check_trees().map_err(PluginError::Commit)?;
        // First, as only these effects can fail.
        self.commit_with_storage(&mut transaction, |transaction| {
            let document = transaction.document.take();
            document.map_or(Ok(()), |document| document.commit(buffer))
        })
        .map_err(PluginError::Commit)?;
        let reply = Reply {
            found: std::mem::take(&mut transaction.found),
            workspaces: transaction.workspaces.take(),
        };
        self.commit(transaction);
        Ok(reply)
    }

    /// Commits what `transaction` staged for the storages, and what `commit`
    /// does: both or nothing. Another window may have changed a storage since
    /// the call began, so it can be too full now.
    pub(crate) fn commit_with_storage(
        &self,
        transaction: &mut Transaction,
        commit: impl FnOnce(&mut Transaction) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        let stored = std::mem::take(&mut transaction.stored);
        if stored.is_empty() {
            return commit(transaction);
        }
        let staged = stored.iter().map(|(index, staged)| {
            let plugin = &self.plugins[*index];
            (&*plugin.manifest.id, plugin.limits.message, &**staged)
        });
        let merged = self.storages.merge(staged)?;
        commit(transaction)?;
        merged.keep();
        Ok(())
    }

    /// Runs one invocation of a plugin that has started and does not run. It
    /// continues `transaction`.
    pub(crate) fn enter(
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
        // Every kind but these has an output (section 8.6).
        if ![invoke::COMMAND, invoke::EVENT, invoke::ACTION].contains(&kind) {
            call = call.with_output();
        }
        if [invoke::COMMAND, invoke::ACTION].contains(&kind) {
            call = call.asked_for();
        }
        if kind == invoke::RENDER {
            call = call.with_background_fuel();
        }
        let (mut transaction, result) =
            self.run(index, &mut *program, Function::Invoke(kind), call);
        self.put_back(index, program, &mut transaction, &result);
        (transaction, result)
    }

    /// Gives a plugin the program back that a call of it had. One that the host
    /// stopped in the call loses its instance.
    pub(crate) fn put_back(
        &mut self,
        index: usize,
        program: Box<dyn Program>,
        transaction: &mut Transaction,
        result: &Result<Vec<u8>, PluginError>,
    ) {
        if result.as_ref().is_err_and(PluginError::stopped_plugin) {
            self.quarantine.failed(&self.plugins[index].manifest.id);
            // The library of a native plugin stays loaded (R-027), and its
            // function did return.
            if self.plugins[index].manifest.kind == Kind::Wasm {
                drop(program);
                self.drop_instance(index, transaction);
                return;
            }
        }
        // Nothing stops a plugin while it runs.
        if let Some(active) = self.plugins[index].active_mut() {
            active.program = Some(program);
        }
    }

    /// A plugin that has started; none also for an effect that lost its
    /// plugin.
    pub(crate) fn active_mut(&mut self, index: usize) -> Option<&mut Active> {
        self.plugins.get_mut(index).and_then(Plugin::active_mut)
    }

    /// Gives each plugin what it staged, but for the document's edits.
    pub(crate) fn commit(&mut self, transaction: Transaction) {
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
        for (index, file_type) in transaction.file_types {
            if let Some(active) = self.active_mut(index) {
                active.file_types.push(file_type);
            }
        }
        for (index, renderer) in transaction.renderers {
            if let Some(active) = self.active_mut(index) {
                active.renderers.push(renderer);
            }
        }
        for (index, theme) in transaction.themes {
            if let Some(active) = self.active_mut(index) {
                active.themes.push(theme);
            }
        }
        for (index, provider) in transaction.workspace_providers {
            if let Some(active) = self.active_mut(index) {
                active.workspace_providers.push(provider);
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
        if let Some(opening) = transaction.opening {
            self.opening = Some(opening);
        }
        self.events.extend(transaction.events);
        let spawned = transaction.jobs.into_iter();
        self.jobs.spawn(
            spawned
                .filter(|(index, _)| *index < self.plugins.len())
                .collect(),
        );
    }

    /// Delivers the published events, and the ones that follow from them, in
    /// order. Each goes to the plugins that have subscribed to it by then.
    pub(crate) fn deliver_events(&mut self, buffer: &mut Buffer) {
        self.deliver_all_events(buffer);
        self.provider_fuel = 0;
    }

    fn deliver_all_events(&mut self, buffer: &mut Buffer) {
        self.settle();
        let mut calls = 0;
        // What waited for a job does not follow from this action.
        let mut waited = self.jobs.due();
        loop {
            if let Some((index, name, input)) = self.jobs.next_due() {
                if waited > 0 {
                    waited -= 1;
                    self.deliver(index, &name, input, buffer);
                    continue;
                }
                if calls == MAX_EVENT_CALLS {
                    self.report(index, Problem::TooManyEvents(name.clone()));
                    // The plugin hears of each of its jobs, after the next
                    // action.
                    self.jobs.put_off(index, name, input);
                    self.events.clear();
                    return;
                }
                calls += 1;
                self.deliver(index, &name, input, buffer);
                continue;
            }
            let Some((publisher, event)) = self.events.pop_front() else {
                return;
            };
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
                let input = event.input(&source.id);
                if self.jobs.is_running(index) {
                    if !self.jobs.hold(index, event.name.clone(), input) {
                        self.report(publisher, Problem::TooManyEvents(event.name.clone()));
                    }
                    continue;
                }
                if calls == MAX_EVENT_CALLS {
                    self.report(publisher, Problem::TooManyEvents(event.name));
                    self.events.clear();
                    return;
                }
                calls += 1;
                self.deliver(index, &event.name, input, buffer);
            }
        }
    }

    /// Tells a plugin of one event, if it has started.
    fn deliver(&mut self, index: usize, name: &str, input: Vec<u8>, buffer: &mut Buffer) {
        let Some(active) = self.plugins[index].active() else {
            return;
        };
        let document = Transaction::on(Document::new(active.document, buffer));
        if let Err(error) = self.invoke(index, invoke::EVENT, input, document, buffer) {
            self.report(index, Problem::Event(name.to_owned(), error));
        }
        self.settle();
    }

    /// The identifiers that the plugins have registered, but for those of
    /// services.
    pub(crate) fn registered(&self) -> Vec<String> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active
            .flat_map(|active| {
                let commands = active.commands.iter().map(|command| &command.id);
                let transforms = active.transforms.iter().map(|transform| &transform.id);
                let highlighters = active.highlighters.iter().map(|h| &h.id);
                let file_types = active.file_types.iter().map(|f| &f.id);
                let renderers = active.renderers.iter().map(|renderer| &renderer.id);
                let themes = active.themes.iter().map(|theme| &theme.id);
                let providers = active.workspace_providers.iter().map(|p| &p.id);
                let surfaces = active.surfaces.iter().map(|surface| &surface.id);
                commands
                    .chain(transforms)
                    .chain(highlighters)
                    .chain(file_types)
                    .chain(renderers)
                    .chain(themes)
                    .chain(providers)
                    .chain(surfaces)
            })
            .cloned()
            .collect()
    }
}
