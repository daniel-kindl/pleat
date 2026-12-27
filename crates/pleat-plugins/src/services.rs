//! Services that plugins provide for each other (R-018; `docs/abi/v1.md`,
//! sections 8.3, 8.8 and 11.5). A provider runs inside its caller's call and
//! continues its transaction.

use pleat_plugin_api::{Refusal, Status, invoke};
use pleat_strings::plugins as strings;
use semver::{Version, VersionReq};

use crate::call::{Answer, ServiceCall, Transaction, wrapped_room};
use crate::{Plugin, PluginError, PluginHost, Problem, Restart, Service, State, Trigger, json};

/// The most service calls inside each other (section 6 of the ABI document).
const MAX_NESTED_CALLS: usize = 8;

/// How many times its fuel for one call a provider may bring the fuel of all
/// providers to, after one action of the user. Each call has its own fuel, so
/// without this a caller could buy any amount with little of its own.
const PROVIDER_BUDGETS: u64 = 10;

/// What a plugin's handle of a service stands for.
#[derive(Clone)]
pub struct ServiceHandle {
    pub handle: u64,
    /// The plugin that has the handle, and the one that provides the service.
    pub holder: usize,
    pub provider: usize,
    pub service: Service,
}

impl PluginHost {
    /// How many services there are to look through.
    pub(crate) fn service_count(&self) -> usize {
        let plugins = self.plugins.iter();
        let count = |plugin: &Plugin| {
            let services = match &plugin.state {
                State::Active(active) => &active.services,
                _ if plugin.restart == Restart::Now => &plugin.stopped_services,
                _ => &plugin.manifest.services,
            };
            services.len()
        };
        self.service_handles.len() + plugins.map(count).sum::<usize>()
    }

    /// `service_find`: the handle of the plugin `holder`, the provider and the
    /// version. Starts nothing: the first call does.
    pub(crate) fn find_service(
        &mut self,
        holder: usize,
        id: &str,
        version: &VersionReq,
    ) -> Answer<(u64, String, Version)> {
        let mut other = None;
        for &provider in &self.order {
            let plugin = &self.plugins[provider];
            if self.quarantine.contains(&plugin.manifest.id) {
                continue;
            }
            let services = match &plugin.state {
                State::Active(active) => &active.services,
                State::Ready(_) if plugin.restart == Restart::Now => &plugin.stopped_services,
                State::Ready(_) | State::Failed(_) if plugin.answers(Trigger::Service(id)) => {
                    &plugin.manifest.services
                }
                _ => continue,
            };
            let Some(service) = services.iter().find(|service| service.id == id) else {
                continue;
            };
            if !version.matches(&service.version) {
                other = Some(service.version.clone());
                continue;
            }
            let known = self.service_handles.iter().find(|known| {
                known.holder == holder && known.provider == provider && known.service == *service
            });
            let handle = known.map(|known| known.handle);
            let service = service.clone();
            let found = service.version.clone();
            let handle = handle.unwrap_or_else(|| {
                let handle = self.handles.next();
                self.service_handles.push(ServiceHandle {
                    handle,
                    holder,
                    provider,
                    service,
                });
                handle
            });
            return Ok((handle, self.plugins[provider].manifest.id.clone(), found));
        }
        Err(other.map_or_else(
            || {
                Refusal::new(
                    Status::NotFound,
                    strings::reason::no_provider(&format_args!("{id:?}")),
                )
            },
            |other| {
                Refusal::new(
                    Status::Incompatible,
                    strings::reason::other_service_version(
                        &format_args!("{id:?}"),
                        &other,
                        &version,
                    ),
                )
            },
        ))
    }

    /// `service_call` of the plugin `caller`, whose messages have at most
    /// `limit` bytes. The provider continues the caller's transaction; if it
    /// fails, only its own effects are gone (section 8.8).
    pub(crate) fn call_service(
        &mut self,
        caller: usize,
        call: &ServiceCall,
        limit: usize,
        mut transaction: Transaction,
    ) -> (Transaction, Answer<Vec<u8>>) {
        self.service_calls += 1;
        let service = self.prepare_service(caller, call);
        let answer = match service {
            Err(refusal) => Err(refusal),
            Ok(service) => {
                let savepoint = transaction.save();
                let provider = service.provider;
                let active = self.plugins[provider].active();
                let handle = active.and_then(|active| active.document);
                let before = transaction.change_handle(handle);
                let input = call.input(&service.service.id, &self.plugins[caller].manifest.id);
                let (after, result) = self.enter(provider, invoke::SERVICE, input, transaction);
                transaction = after;
                transaction.change_handle(before);
                let returned = result.is_ok();
                let result = result.and_then(|output| match checked_output(&output) {
                    Ok(()) => Ok(output),
                    Err(refusal) => Err(PluginError::Output(refusal)),
                });
                self.count_refused(provider, returned, &result);
                let answer = match result {
                    Ok(output) if output.len() <= limit => Ok(output),
                    Ok(_) => Err(Refusal::new(
                        Status::LimitExceeded,
                        strings::reason::result_too_long(&limit),
                    )),
                    Err(error) => {
                        let refusal = provider_failed(&error);
                        self.report(provider, Problem::Service(service.service.id, error));
                        Err(refusal)
                    }
                };
                if answer.is_err() {
                    transaction.restore(savepoint);
                }
                answer
            }
        };
        self.service_calls -= 1;
        (transaction, answer)
    }

    /// Checks that a service can be called now, and starts its provider if it
    /// waits for that.
    fn prepare_service(&mut self, caller: usize, call: &ServiceCall) -> Answer<ServiceHandle> {
        let refuse = |status, message: &str| Err(Refusal::new(status, message.to_owned()));
        if let Some(service) = self.known_service(caller, call.handle) {
            self.take_back(service.provider);
        }
        // Only now: a job that is cancelled may lose its instance.
        let Some(service) = self.known_service(caller, call.handle) else {
            return refuse(Status::StaleHandle, strings::reason::STALE_SERVICE);
        };
        let provider = &self.plugins[service.provider];
        let running = provider.active().is_some_and(|a| a.program.is_none());
        if running || self.is_changing(service.provider) {
            return refuse(Status::Reentrant, strings::reason::PROVIDER_RUNS);
        }
        if self.service_calls > MAX_NESTED_CALLS {
            return refuse(Status::LimitExceeded, strings::reason::NESTED_CALLS);
        }
        if call.params.len() > wrapped_room(provider.limits.message) {
            return refuse(Status::LimitExceeded, strings::reason::PARAMS_TOO_LONG);
        }
        if self.provider_fuel >= provider.limits.fuel.saturating_mul(PROVIDER_BUDGETS) {
            return refuse(
                Status::LimitExceeded,
                strings::reason::SERVICES_USED_TOO_MUCH,
            );
        }
        if provider.is_waiting() {
            let id = provider.manifest.id.clone();
            let mut failed = self.start_where(|plugin| plugin.manifest.id == id);
            if let Some(at) = failed
                .iter()
                .position(|(index, _)| *index == service.provider)
            {
                return Err(provider_failed(&failed.swap_remove(at).1));
            }
        }
        let active = self.plugins[service.provider].active();
        if active.is_some_and(|active| active.services.contains(&service.service)) {
            Ok(service)
        } else {
            refuse(
                Status::PluginFailed,
                strings::reason::SERVICE_NOT_REGISTERED,
            )
        }
    }

    /// The service with this handle of `caller`, unless its provider is
    /// disabled.
    fn known_service(&self, caller: usize, handle: u64) -> Option<ServiceHandle> {
        let mut handles = self.service_handles.iter();
        let known = handles.find(|known| known.handle == handle && known.holder == caller)?;
        let id = &self.plugins[known.provider].manifest.id;
        (!self.quarantine.contains(id)).then(|| known.clone())
    }

    /// Whether a plugin, or one that it requires, runs its `activate` or its
    /// `deactivate`.
    fn is_changing(&self, index: usize) -> bool {
        let state = &self.plugins[index].state;
        let changing = matches!(state, State::Starting | State::Stopping);
        let mut requires = self.requires[index].iter();
        changing || requires.any(|&required| self.is_changing(required))
    }
}

/// Checks the output of a service: a JSON object (section 11.1).
fn checked_output(output: &[u8]) -> Answer<()> {
    let text = std::str::from_utf8(output)
        .map_err(|_| Refusal::new(Status::InvalidUtf8, strings::reason::NOT_UTF_8.to_owned()))?;
    json::parse(text).map(drop)
}

/// What the caller of a provider that failed gets: its message, if it set one.
fn provider_failed(error: &PluginError) -> Refusal {
    let message = match error {
        PluginError::Failed { message, .. } if !message.is_empty() => message.clone(),
        _ => error.to_string(),
    };
    Refusal::new(Status::PluginFailed, message)
}
