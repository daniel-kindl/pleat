//! What each plugin uses (R-040, plan increment 14c).

use std::time::{Duration, Instant};

use crate::call::Call;
use crate::runtime::{Function, Program, Stop};
use crate::{Kind, PluginError, PluginHost};

/// What the calls of one plugin used. A call has also the time of what it asked
/// other plugins and the host for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    /// How often it started.
    pub starts: u64,
    /// How long the last start took, from its file to the end of `activate`.
    pub activation: Duration,
    /// How many calls have returned. `activate` and `deactivate` are none.
    pub calls: u64,
    /// How many of them failed, also because the host refused their effects.
    pub failed: u64,
    /// The time of all calls.
    pub time: Duration,
    /// The time of the longest one.
    pub longest: Duration,
    /// The fuel of all calls. Native code is not metered.
    pub fuel: Option<u64>,
    /// The bytes of its memory after its last call, while it runs. That of
    /// native code is not known.
    pub memory: Option<u64>,
}

/// What a plugin used since the host was made, and since the last
/// [`PluginHost::begin_profile`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Counters {
    total: Metrics,
    profile: Metrics,
}

/// What one call used.
#[derive(Clone, Copy, Debug)]
pub struct Used {
    pub fuel: u64,
    pub time: Duration,
    memory: Option<u64>,
}

impl Counters {
    fn each(&mut self, change: impl Fn(&mut Metrics)) {
        change(&mut self.total);
        change(&mut self.profile);
    }

    pub fn started(&mut self, activation: Duration) {
        self.each(|metrics| {
            metrics.starts += 1;
            metrics.activation = activation;
        });
    }

    /// Its instance is gone.
    pub fn stopped(&mut self) {
        self.each(|metrics| metrics.memory = None);
    }

    pub fn called(&mut self, function: Function, kind: Kind, used: Used, failed: bool) {
        self.each(|metrics| {
            metrics.memory = used.memory;
            if !matches!(function, Function::Invoke(_)) {
                return;
            }
            metrics.calls += 1;
            metrics.failed += u64::from(failed);
            metrics.time += used.time;
            metrics.longest = metrics.longest.max(used.time);
            if kind == Kind::Wasm {
                metrics.fuel = Some(metrics.fuel.unwrap_or(0).saturating_add(used.fuel));
            }
        });
    }

    /// The host refused what a call that did not fail wants to do.
    pub fn refused(&mut self) {
        self.each(|metrics| metrics.failed += 1);
    }
}

/// Runs a call, and says what it used.
pub fn measure(
    program: &mut dyn Program,
    function: Function,
    call: Call,
) -> (Call, Result<i32, Stop>, Used) {
    let start = Instant::now();
    let (call, result, fuel) = program.call(function, call);
    let used = Used {
        fuel,
        time: start.elapsed(),
        memory: program.memory(),
    };
    (call, result, used)
}

impl PluginHost {
    /// Counts a call that returned as failed if the host then refused its
    /// effects.
    pub(crate) fn count_refused<T>(
        &mut self,
        index: usize,
        returned: bool,
        result: &Result<T, PluginError>,
    ) {
        if returned && result.is_err() {
            self.plugins[index].counters.refused();
        }
    }

    /// What each installed plugin used since this host was made, with its
    /// identifier.
    pub fn metrics(&self) -> impl Iterator<Item = (&str, Metrics)> {
        self.counters().map(|(id, counters)| (id, counters.total))
    }

    /// The same since the last [`begin_profile`](Self::begin_profile).
    pub fn profile(&self) -> impl Iterator<Item = (&str, Metrics)> {
        self.counters().map(|(id, counters)| (id, counters.profile))
    }

    /// Forgets the last profile.
    pub fn begin_profile(&mut self) {
        for plugin in &mut self.plugins {
            plugin.counters.profile = Metrics {
                memory: plugin.counters.total.memory,
                ..Metrics::default()
            };
        }
    }

    fn counters(&self) -> impl Iterator<Item = (&str, Counters)> {
        let plugins = self.plugins.iter();
        plugins.map(|plugin| (plugin.manifest.id.as_str(), plugin.counters))
    }
}
