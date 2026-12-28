//! When a plugin starts, stops and starts anew (R-015, R-019, R-022).

use std::sync::Arc;
use std::time::Instant;

use pleat_kernel::Buffer;

use crate::call::Transaction;
use crate::runtime::Function;
use crate::{
    Active, DependencyProblem, Diagnostic, Grants, Kind, Mode, Plugin, PluginError, PluginHost,
    Problem, Restart, Settings, Source, State, Storages, Trigger, Unavailable, Values, native,
};

impl PluginHost {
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
    pub(crate) fn start_where(
        &mut self,
        chosen: impl Fn(&Plugin) -> bool,
    ) -> Vec<(usize, PluginError)> {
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
    pub(crate) fn stop_quarantined(&mut self) {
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
            self.turn_off(&[index], &Unavailable::Quarantined);
        }
    }

    /// Stops the plugins in quarantine and starts anew the ones that the host
    /// stopped in a call. For when no plugin runs: inside a call, a plugin
    /// starts only when the call needs it.
    pub(crate) fn settle(&mut self) {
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
    pub(crate) fn begin(&mut self) {
        for plugin in &mut self.plugins {
            if plugin.restart == Restart::NextAction {
                plugin.restart = Restart::Now;
            }
        }
    }

    /// Begins an action with `trigger`. Returns the plugins that did not
    /// start. One that has to start anew and answers it gets one try.
    pub(crate) fn start_for(&mut self, trigger: Trigger<'_>) -> Vec<(usize, PluginError)> {
        self.start_for_any(&[trigger])
    }

    /// The same with each of `triggers`.
    pub(crate) fn start_for_any(&mut self, triggers: &[Trigger<'_>]) -> Vec<(usize, PluginError)> {
        self.begin();
        self.start_where(|plugin| {
            plugin.restart == Restart::Now
                || triggers.iter().any(|&trigger| plugin.answers(trigger))
        })
    }

    /// Loads and activates a plugin that has not started.
    fn activate(&mut self, index: usize) -> Result<(), PluginError> {
        let begin = Instant::now();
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
                *source = Source::Code(Arc::clone(&code));
                code.load(plugin.limits)?
            }
            Source::Code(code) => code.load(plugin.limits)?,
        };
        plugin.deprecated.clear();
        let State::Ready(source) = std::mem::replace(&mut plugin.state, State::Starting) else {
            unreachable!("it was ready above");
        };
        let call = self.call(index, Vec::new(), Transaction::default());
        let (mut transaction, result) = self.run(index, &mut *program, Function::Activate, call);
        let result = result.and_then(|_| self.commit_storage(&mut transaction));
        if let Err(error) = result {
            self.plugins[index].state = State::Ready(source);
            self.plugins[index].counters.stopped();
            self.service_handles.retain(|h| h.holder != index);
            self.roots.forget(index);
            return Err(error);
        }
        self.plugins[index].restart = Restart::No;
        self.plugins[index].state = State::Active(Box::new(Active {
            program: Some(program),
            code: match source {
                Source::Code(code) => Some(code),
                Source::File(_) => None,
            },
            commands: Vec::new(),
            transforms: Vec::new(),
            highlighters: Vec::new(),
            file_types: Vec::new(),
            renderers: Vec::new(),
            themes: Vec::new(),
            workspace_providers: Vec::new(),
            surfaces: Vec::new(),
            services: Vec::new(),
            subscriptions: Vec::new(),
            document: None,
        }));
        self.commit(transaction);
        self.plugins[index].counters.started(begin.elapsed());
        Ok(())
    }

    /// Drops the instance of a WASM plugin that the host stopped in a call,
    /// with everything it registered: its memory may be half changed, so it
    /// is not deactivated either. Only the plugins that require it stay. A
    /// new instance starts when the plugin is needed or in
    /// [`settle`](Self::settle), but not if it is to stop for good.
    pub(crate) fn drop_instance(&mut self, index: usize, transaction: &mut Transaction) {
        let plugin = &mut self.plugins[index];
        if let State::Active(active) = &mut plugin.state {
            let Some(code) = active.code.take() else {
                unreachable!("only a WASM plugin is stopped in a call");
            };
            plugin.stopped_services = std::mem::take(&mut active.services);
            plugin.state = State::Ready(Source::Code(code));
            plugin.restart = Restart::Now;
            plugin.counters.stopped();
        }
        if plugin.leaving {
            plugin.state = State::Off;
            plugin.restart = Restart::No;
        }
        self.drop_handles(index);
        self.leave_views(index);
        transaction.disown(index);
    }

    /// Makes the handles of a plugin, and the ones that others have of its
    /// services, stale.
    fn drop_handles(&mut self, index: usize) {
        self.service_handles
            .retain(|h| h.holder != index && h.provider != index);
        self.roots.forget(index);
    }

    /// Commits what `activate` or `deactivate` staged for the storages.
    fn commit_storage(&self, transaction: &mut Transaction) -> Result<(), PluginError> {
        let commit = self.commit_with_storage(transaction, |_| Ok(()));
        commit.map_err(PluginError::Commit)
    }

    /// Gives the plugins the storages in which they keep values. For before the
    /// first one starts; without it, what they keep is gone with the host.
    pub fn set_storages(&mut self, storages: Storages) {
        self.storages = storages;
    }

    /// Gives each plugin the settings of its own that `values` has for its
    /// identifier (R-026). They hold from the next call.
    pub fn set_values(&mut self, values: impl Fn(&str) -> Arc<Values>) {
        for plugin in &mut self.plugins {
            plugin.values = values(&plugin.manifest.id);
        }
    }

    /// Follows what configuration says now (R-027). `settings` gives it for the
    /// plugin with an identifier, and nothing for one that it does not change.
    /// The grants hold from the next call; what a plugin registered with older
    /// ones stays. A job that runs with other ones is cancelled, and without
    /// `jobs.spawn` so is one that waits. A disabled plugin stops, as in [`disable`](Self::disable).
    /// The rest holds only in a new host.
    pub fn configure<'a>(
        &mut self,
        settings: impl Fn(&str) -> Option<&'a Settings>,
        buffer: &mut Buffer,
    ) {
        let mut disabled = Vec::new();
        let mut changed = Vec::new();
        let mut reads_others = Vec::new();
        // First all the grants: a plugin that stops may call another one.
        for (index, plugin) in self.plugins.iter_mut().enumerate() {
            if let Some(settings) = settings(&plugin.manifest.id) {
                if *plugin.grants != settings.grants {
                    let reads = |grants: &Grants| grants.contains("workspace.read");
                    if reads(&plugin.grants) != reads(&settings.grants) {
                        reads_others.push(index);
                    }
                    plugin.grants = Arc::new(settings.grants.clone());
                    changed.push(index);
                }
                if settings.mode == Mode::Disabled {
                    disabled.push(index);
                }
            }
        }
        for &index in &changed {
            self.follow_grants(index);
        }
        for &index in &reads_others {
            // The handles that it had are of no use any more.
            self.roots.forget(index);
            self.tell_of_roots(index);
        }
        self.disable_all(&disabled, buffer);
        if !changed.is_empty() {
            self.deliver_events(buffer);
        }
    }

    /// Stops the plugin `id`, if it is there, after the plugins that require
    /// it. Their commands are gone, and they do not start again in this
    /// host (R-027).
    pub fn disable(&mut self, id: &str, buffer: &mut Buffer) {
        let found = |plugin: &Plugin| plugin.manifest.id == id;
        let disabled = self.plugins.iter().position(found);
        self.disable_all(disabled.as_slice(), buffer);
    }

    /// Stops these plugins, and only then delivers what they published.
    fn disable_all(&mut self, disabled: &[usize], buffer: &mut Buffer) {
        let runs = |&index: &usize| !matches!(self.plugins[index].state, State::Off);
        let disabled: Vec<_> = disabled.iter().copied().filter(runs).collect();
        if disabled.is_empty() {
            return;
        }
        self.turn_off(&disabled, &Unavailable::Disabled);
        // One that stopped may have called a service that failed too often.
        self.stop_quarantined();
        self.deliver_events(buffer);
    }

    /// Stops plugins after the ones that require them, and tells those why.
    fn turn_off(&mut self, disabled: &[usize], why: &Unavailable) {
        // Each plugin comes after the ones it requires.
        let mut stopping = Vec::new();
        for &index in &self.order {
            if matches!(self.plugins[index].state, State::Off) {
                continue;
            }
            if disabled.contains(&index) {
                stopping.push(index);
                continue;
            }
            let requires = &self.requires[index];
            if let Some(&required) = requires.iter().find(|other| stopping.contains(other)) {
                stopping.push(index);
                let reason = if disabled.contains(&required) {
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
        // One that stops may call a service: that must not start any of these.
        for &index in &stopping {
            let plugin = &mut self.plugins[index];
            plugin.leaving = true;
            if plugin.is_waiting() {
                plugin.state = State::Off;
                plugin.restart = Restart::No;
                self.drop_handles(index);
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
    pub(crate) fn stop_one(&mut self, index: usize) {
        self.cancel_jobs(index);
        let state = std::mem::replace(&mut self.plugins[index].state, State::Stopping);
        let program = if let State::Active(active) = state {
            active.program
        } else {
            None
        };
        let ran = if let Some(mut program) = program {
            let call = self.call(index, Vec::new(), Transaction::default());
            let call = call.deactivating();
            Some(self.run(index, &mut *program, Function::Deactivate, call))
        } else {
            None
        };
        self.plugins[index].state = State::Off;
        self.plugins[index].restart = Restart::No;
        self.plugins[index].counters.stopped();
        // Also if it never started: others may have found its services.
        self.drop_handles(index);
        self.leave_views(index);
        let Some((mut transaction, result)) = ran else {
            return;
        };
        match result.and_then(|_| self.commit_storage(&mut transaction)) {
            Ok(()) => self.commit(transaction),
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
