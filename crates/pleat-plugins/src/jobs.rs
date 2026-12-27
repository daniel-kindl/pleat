//! Background jobs of plugins (R-019, R-036; `docs/abi/v1.md`, section 11.7).
//!
//! The host queues what plugins spawn. [`PluginHost::start_job`] gives the
//! next call to the caller, which runs it on another thread, and
//! [`PluginHost::finish_jobs`] commits what has ended. Until then the plugin's
//! program is there, so its events wait. An interactive call to the plugin
//! takes the program back, which cancels the job.

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use pleat_kernel::Buffer;
use pleat_plugin_api::{Refusal, Status, invoke};

use crate::call::{Call, CancelledJobs, Document, StagedJob, Transaction, check_wrapped};
use crate::runtime::{Function, Program, Stop};
use crate::{Active, Kind, Plugin, PluginError, PluginHost, Problem, RenderReason};

/// The most jobs of one plugin that wait.
pub const MAX_JOBS: usize = 100;

/// How long an interactive call waits for a cancelled job of a WASM plugin.
/// One that does not return by then loses its instance.
const GRACE: Duration = Duration::from_millis(100);

/// The event that tells a plugin that its job ended.
pub const FINISHED: &str = "pleat.job.finished";

/// The jobs of the plugins of one host, and the calls that wait for one.
#[derive(Default)]
pub struct Jobs {
    /// In the order in which they were spawned, each with its plugin.
    queued: VecDeque<(usize, StagedJob)>,
    /// At most one for each plugin.
    running: Vec<Running>,
    /// The event calls that plugins have not got yet: the plugin, the name of
    /// the event and the input.
    due: VecDeque<(usize, String, Vec<u8>)>,
    /// How many documents have closed.
    closed: u64,
}

struct Running {
    plugin: usize,
    job: StagedJob,
    /// [`Jobs::closed`] when it began.
    closed: u64,
    slot: Arc<Slot>,
}

/// Where the call of a job is handed over.
struct Slot {
    state: Mutex<State>,
    ended: Condvar,
    cancelled: Arc<AtomicBool>,
    /// What the call cancels, also if it never returns.
    cancelled_jobs: CancelledJobs,
}

enum State {
    /// No thread has begun it.
    Waiting(Box<dyn Program>, Box<Call>),
    Running,
    Ended(Box<Ended>),
    /// No thread will run it.
    Dropped(Box<dyn Program>),
    /// The host has the program, or has given it up.
    Gone,
}

struct Ended {
    program: Box<dyn Program>,
    call: Call,
    result: Result<i32, Stop>,
    fuel: u64,
}

/// What the host got back from a job that it took back.
enum TakenBack {
    /// It had not begun.
    Unused(Box<dyn Program>),
    Ended(Box<Ended>),
    /// It has no result: it runs on and nobody waits for it, or no thread ran
    /// it and here is its program.
    Lost(Option<Box<dyn Program>>),
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the call ended without a result.
    fn is_gone(&self) -> bool {
        matches!(*self.lock(), State::Dropped(_) | State::Gone)
    }

    /// The result, once there is one.
    fn take_ended(&self) -> Option<Box<Ended>> {
        let mut state = self.lock();
        match std::mem::replace(&mut *state, State::Gone) {
            State::Ended(ended) => Some(ended),
            other => {
                *state = other;
                None
            }
        }
    }

    /// Cancels the call and waits for its program, at most for `grace`.
    fn take_back(&self, grace: Option<Duration>) -> TakenBack {
        self.cancelled.store(true, Ordering::Relaxed);
        let begin = Instant::now();
        let mut state = self.lock();
        while matches!(*state, State::Running) {
            state = match grace {
                None => {
                    let woken = self.ended.wait(state);
                    woken.unwrap_or_else(PoisonError::into_inner)
                }
                Some(grace) => {
                    let Some(left) = grace.checked_sub(begin.elapsed()) else {
                        break;
                    };
                    let woken = self.ended.wait_timeout(state, left);
                    woken.unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
        match std::mem::replace(&mut *state, State::Gone) {
            State::Waiting(program, _) => TakenBack::Unused(program),
            State::Ended(ended) => TakenBack::Ended(ended),
            State::Dropped(program) => TakenBack::Lost(Some(program)),
            State::Running | State::Gone => TakenBack::Lost(None),
        }
    }
}

/// A call of a plugin for a job, for another thread to run.
pub struct JobCall(Arc<Slot>);

impl JobCall {
    /// Runs it, unless the host has taken it back. The host must then be told
    /// with [`PluginHost::finish_jobs`].
    pub fn run(self) {
        let slot = &self.0;
        let mut state = slot.lock();
        let (mut program, call) = match std::mem::replace(&mut *state, State::Running) {
            State::Waiting(program, call) => (program, call),
            other => {
                *state = other;
                return;
            }
        };
        drop(state);
        // A panic of the host in the call must not leave the window waiting.
        let _ends = Ends(slot);
        let (call, result, fuel) = program.call(Function::Invoke(invoke::JOB), *call);
        let mut state = slot.lock();
        // The host may have given it up.
        if matches!(*state, State::Running) {
            *state = State::Ended(Box::new(Ended {
                program,
                call,
                result,
                fuel,
            }));
        }
    }

    /// Begins it and ends without a result, as a panic does.
    #[cfg(test)]
    pub(crate) fn lose(self) {
        let ends = Ends(&self.0);
        *ends.0.lock() = State::Running;
    }

    /// Whether a thread has begun it, for a test that has given it away.
    #[cfg(test)]
    pub(crate) fn has_begun(&self) -> impl Fn() -> bool + use<> {
        let slot = Arc::clone(&self.0);
        move || !matches!(*slot.lock(), State::Waiting(..))
    }
}

impl Drop for JobCall {
    /// A pool without a thread drops its work.
    fn drop(&mut self) {
        let mut state = self.0.lock();
        *state = match std::mem::replace(&mut *state, State::Gone) {
            State::Waiting(program, _) => State::Dropped(program),
            other => other,
        };
    }
}

/// Ends the call of a slot when it is dropped, also without a result.
struct Ends<'a>(&'a Slot);

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        if matches!(*state, State::Running) {
            *state = State::Gone;
        }
        drop(state);
        self.0.ended.notify_all();
    }
}

impl fmt::Debug for JobCall {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("JobCall").finish_non_exhaustive()
    }
}

/// How a job ended, for its plugin.
enum End {
    Output(Vec<u8>),
    Failed(i32),
}

impl Jobs {
    /// The jobs of a plugin that wait, each with the bytes that it keeps.
    pub fn queued_of(&self, plugin: usize) -> Vec<(u64, usize)> {
        let own = self.queued.iter().filter(|(owner, _)| *owner == plugin);
        own.map(|(_, job)| (job.handle, job.params.len())).collect()
    }

    pub fn spawn(&mut self, jobs: Vec<(usize, StagedJob)>) {
        self.queued.extend(jobs);
    }

    /// Whether a job of the plugin runs, so nothing else of it can.
    pub fn is_running(&self, plugin: usize) -> bool {
        self.running.iter().any(|running| running.plugin == plugin)
    }

    /// How many event calls no plugin has got yet.
    pub fn due(&self) -> usize {
        self.due.len()
    }

    /// Gives back what [`next_due`](Self::next_due) took.
    pub fn put_off(&mut self, plugin: usize, event: String, input: Vec<u8>) {
        self.due.push_front((plugin, event, input));
    }

    /// Takes the next event call that waited for a job, if its plugin is free
    /// now.
    pub fn next_due(&mut self) -> Option<(usize, String, Vec<u8>)> {
        let mut due = self.due.iter();
        let place = due.position(|(plugin, ..)| !self.is_running(*plugin))?;
        self.due.remove(place)
    }

    /// Keeps an event call until the job of its plugin has ended. Returns
    /// whether there was room for it.
    pub fn hold(&mut self, plugin: usize, event: String, input: Vec<u8>) -> bool {
        let waiting = self.due.iter().filter(|(owner, ..)| *owner == plugin);
        let has_room = waiting.count() < crate::MAX_EVENT_CALLS;
        if has_room {
            self.due.push_back((plugin, event, input));
        }
        has_room
    }

    /// The open document closed, so a job that saw it cannot change it.
    pub const fn close_document(&mut self) {
        self.closed += 1;
    }

    fn finished(&mut self, plugin: usize, job: &StagedJob, end: &End) {
        let (status, output) = match end {
            End::Output(output) => (0, String::from_utf8_lossy(output)),
            End::Failed(status) => (*status, "{}".into()),
        };
        let payload = format!(
            r#"{{"job":"{:016x}","status":{status},"output":{output}}}"#,
            job.handle
        );
        let input = format!(r#"{{"event":"{FINISHED}","payload":{payload},"source":"pleat"}}"#);
        let call = (plugin, FINISHED.to_owned(), input.into_bytes());
        self.due.push_back(call);
    }
}

impl PluginHost {
    /// Takes the next job whose plugin is free, to run on another thread.
    /// `buffer` is the open document, whose text it sees as it is now.
    pub fn start_job(&mut self, buffer: &Buffer) -> Option<JobCall> {
        let free = |plugin: &Plugin| plugin.active().is_some_and(|a| a.program.is_some());
        let mut queued = self.jobs.queued.iter();
        let place = queued.position(|(plugin, _)| free(&self.plugins[*plugin]))?;
        let (plugin, job) = self.jobs.queued.remove(place)?;
        let active = self.plugins[plugin].active_mut()?;
        let program = active.program.take()?;
        let document = Document::new(active.document, buffer);
        let input = format!(
            r#"{{"job":"{:016x}","name":"{}","params":{}}}"#,
            job.handle, job.name, job.params
        );
        let cancelled = Arc::new(AtomicBool::new(false));
        let call = self
            .call(plugin, input.into_bytes(), Transaction::on(document))
            .with_output()
            .for_job(job.handle, Arc::clone(&cancelled));
        let cancelled_jobs = call.cancelled_jobs();
        let slot = Arc::new(Slot {
            state: Mutex::new(State::Waiting(program, Box::new(call))),
            ended: Condvar::new(),
            cancelled,
            cancelled_jobs,
        });
        self.jobs.running.push(Running {
            plugin,
            job,
            closed: self.jobs.closed,
            slot: Arc::clone(&slot),
        });
        Some(JobCall(slot))
    }

    /// Commits the jobs that have ended to `buffer`, the open document, and
    /// tells their plugins. Then it delivers the events that waited for them.
    pub fn finish_jobs(&mut self, buffer: &mut Buffer) {
        let mut place = 0;
        while let Some(running) = self.jobs.running.get(place) {
            if let Some(ended) = running.slot.take_ended() {
                let running = self.jobs.running.remove(place);
                self.end_job(running, *ended, Some(buffer));
            } else if running.slot.is_gone() {
                let plugin = running.plugin;
                self.take_back(plugin);
            } else {
                place += 1;
            }
        }
        self.stop_quarantined();
        self.deliver_events(buffer);
    }

    /// Takes back the plugins that `chosen` finds and whose job runs, for an
    /// interactive call. That cancels the job, unless it has not begun.
    pub(crate) fn take_back_where(&mut self, chosen: impl Fn(&Active) -> bool) {
        let plugins = self.jobs.running.iter().map(|running| running.plugin);
        for index in plugins.collect::<Vec<_>>() {
            if self.plugins[index].active().is_some_and(&chosen) {
                self.take_back(index);
            }
        }
    }

    /// Takes the plugin back for a render that the user asked for. Another one
    /// waits for the job: the text may change with each key, and no job would
    /// ever end.
    ///
    /// # Errors
    ///
    /// [`PluginError::Busy`] if a job of the plugin runs on.
    pub(crate) fn free_for(
        &mut self,
        reason: RenderReason,
        chosen: impl Fn(&Active) -> bool,
    ) -> Result<(), PluginError> {
        if reason == RenderReason::Open {
            self.take_back_where(chosen);
            return Ok(());
        }
        let mut running = self.jobs.running.iter();
        let busy = running.any(|r| self.plugins[r.plugin].active().is_some_and(&chosen));
        if busy { Err(PluginError::Busy) } else { Ok(()) }
    }

    /// The same for one plugin.
    pub(crate) fn take_back(&mut self, index: usize) {
        let mut running = self.jobs.running.iter();
        let Some(place) = running.position(|running| running.plugin == index) else {
            return;
        };
        let running = self.jobs.running.remove(place);
        // Nothing can stop native code, and its library is there only once.
        let grace = (self.plugins[index].manifest.kind == Kind::Wasm).then_some(GRACE);
        match running.slot.take_back(grace) {
            TakenBack::Unused(program) => {
                if let Some(active) = self.active_mut(index) {
                    active.program = Some(program);
                }
                self.jobs.queued.push_front((index, running.job));
            }
            TakenBack::Ended(ended) => self.end_job(running, *ended, None),
            TakenBack::Lost(program) => {
                // What it cancelled stays so.
                self.cancel_queued(index, &running.slot.cancelled_jobs.take());
                if let (Some(program), Some(active)) = (program, self.active_mut(index)) {
                    active.program = Some(program);
                } else if self.plugins[index].manifest.kind == Kind::Native {
                    // A panic of the host lost its only instance.
                    self.report(index, Problem::JobLost(running.job.name));
                    self.stop_one(index);
                    return;
                } else {
                    self.drop_instance(index, &mut Transaction::default());
                }
                let end = End::Failed(Status::Cancelled.code());
                self.jobs.finished(index, &running.job, &end);
                self.report(index, Problem::JobLost(running.job.name));
            }
        }
    }

    /// Follows the new grants of a plugin: a job that runs has the old ones.
    pub(crate) fn follow_grants(&mut self, index: usize) {
        self.take_back(index);
        if !self.plugins[index].grants.contains("jobs.spawn") {
            let queued = self.jobs.queued_of(index).into_iter();
            let queued: Vec<_> = queued.map(|(handle, _)| handle).collect();
            self.cancel_queued(index, &queued);
        }
    }

    /// Cancels every job of a plugin that is to stop. It hears of none.
    pub(crate) fn cancel_jobs(&mut self, index: usize) {
        self.take_back(index);
        self.jobs.queued.retain(|(owner, _)| *owner != index);
        self.jobs.due.retain(|(owner, ..)| *owner != index);
    }

    /// Cancels jobs of a plugin that wait, as its call asked (section 11.7).
    pub(crate) fn cancel_queued(&mut self, index: usize, handles: &[u64]) {
        for handle in handles {
            let mut queued = self.jobs.queued.iter();
            let own = |(owner, job): &(usize, StagedJob)| *owner == index && job.handle == *handle;
            let place = queued.position(own);
            if let Some((_, job)) = place.and_then(|place| self.jobs.queued.remove(place)) {
                let end = End::Failed(Status::Cancelled.code());
                self.jobs.finished(index, &job, &end);
            }
        }
    }

    /// Takes the program of a job back and commits what it staged to `buffer`.
    /// Without one the job was cancelled.
    fn end_job(&mut self, running: Running, ended: Ended, buffer: Option<&mut Buffer>) {
        let Running {
            plugin,
            job,
            closed,
            ..
        } = running;
        let Ended {
            program,
            call,
            result,
            fuel,
        } = ended;
        let function = Function::Invoke(invoke::JOB);
        let (mut transaction, result) = self.completed(plugin, function, call, result, fuel);
        self.put_back(plugin, program, &mut transaction, &result);
        let limit = self.plugins[plugin].limits.message;
        let result = result.and_then(|output| {
            check_wrapped(&output, limit).map_err(PluginError::Output)?;
            Ok(output)
        });
        let end = match (result, buffer) {
            (result, None) => {
                if let Err(error) = result
                    && error.stopped_plugin()
                {
                    self.report(plugin, Problem::Job(job.name.clone(), error));
                }
                End::Failed(Status::Cancelled.code())
            }
            (Err(error), Some(_)) => {
                let status = job_status(&error);
                self.report(plugin, Problem::Job(job.name.clone(), error));
                End::Failed(status)
            }
            (Ok(output), Some(buffer)) => {
                let is_open = closed == self.jobs.closed;
                match transaction.commit_later(is_open, buffer) {
                    Ok(()) => {
                        self.commit(transaction);
                        End::Output(output)
                    }
                    Err(refusal) => {
                        let status = refusal.status().code();
                        let error = PluginError::Commit(refusal);
                        self.report(plugin, Problem::Job(job.name.clone(), error));
                        End::Failed(status)
                    }
                }
            }
        };
        self.jobs.finished(plugin, &job, &end);
    }
}

/// What a plugin hears about its job that failed (section 11.7).
fn job_status(error: &PluginError) -> i32 {
    match error {
        PluginError::Limit(_) => Status::LimitExceeded,
        PluginError::Failed { status, .. } if *status < 0 => return *status,
        PluginError::Output(refusal) if refusal.status() == Status::LimitExceeded => {
            Status::LimitExceeded
        }
        PluginError::Output(_) => Status::BadJson,
        _ => Status::PluginFailed,
    }
    .code()
}

/// The refusal of a request that a job cannot make: the other plugin may run
/// on the thread of the windows.
pub fn not_in_a_job() -> Refusal {
    Refusal::new(
        Status::Unsupported,
        "a background job cannot use services yet".to_owned(),
    )
}
