//! Calls of plugins beside the user: background jobs (R-019, R-036;
//! `docs/abi/v1.md`, section 11.7), highlighters and renders.
//!
//! The host queues what plugins spawn. [`PluginHost::start_job`] gives the
//! next call to the caller, which runs it on another thread, and
//! [`PluginHost::finish_jobs`] commits what has ended. Until then the plugin's
//! program is there, so its events wait. An interactive call to the plugin
//! takes the program back, which cancels the job.

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use pleat_kernel::Buffer;
use pleat_plugin_api::{Refusal, Status, invoke};
use pleat_strings::plugins as strings;

use crate::call::{
    Call, CancelledJobs, Document, Mark, Reading, StagedJob, Transaction, check_wrapped,
};
use crate::metrics::{self, Used};
use crate::parts::{Answered, PartAnswer};
use crate::running::refuse_edits;
use crate::runtime::{Function, Program, Stop};
use crate::{
    Active, Highlights, Kind, Plugin, PluginError, PluginHost, Problem, RenderReason, ViewId,
};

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
    /// The answers of highlighters that nobody has taken yet.
    highlighted: Vec<Highlighted>,
    /// The same for renders.
    rendered: Vec<Rendered>,
    /// The same for renderers that draw a document in parts.
    answered: Vec<Answered>,
}

struct Running {
    plugin: usize,
    work: Work,
    /// [`Jobs::closed`] when it began.
    closed: u64,
    slot: Arc<Slot>,
}

/// What a call beside the user is for.
enum Work {
    Job(StagedJob),
    Highlight(Asked),
    Render(AskedTree),
}

/// What the jobs of a plugin do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobState {
    /// There is none.
    #[default]
    None,
    /// One runs or waits.
    Working,
    /// The user stopped them. One is native code, which nothing ends but itself.
    Stopping,
}

/// What a plugin renders beside the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderTarget {
    /// A view of a renderer.
    View(ViewId),
    /// The panel or surface with this identifier.
    Surface(String),
}

/// What a plugin was asked to render.
pub struct AskedTree {
    pub target: RenderTarget,
    /// The revision of the buffer.
    pub revision: u64,
    /// It shows the document, so it is of no use for another text.
    pub document_bound: bool,
    pub asks: Asks,
    /// The plugin got the handle of a view with it.
    pub is_new: bool,
    /// It is the first tree of a view that is drawn in parts.
    pub is_first: bool,
}

/// What exactly it was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    /// The tree of all that it shows.
    Tree,
    /// The parts of the document.
    Outline,
    /// The tree of one part.
    Part,
}

/// How a render that ran beside the user ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// Of what.
    pub target: RenderTarget,
    /// The revision of the text that it saw.
    pub revision: u64,
    /// Nothing if it was cancelled or the text is another one now. Otherwise
    /// the view shows its tree, or it failed.
    pub result: Option<Result<(), PluginError>>,
}

/// What a highlighter was asked.
struct Asked {
    highlighter: String,
    tag: u64,
    /// The revision of the buffer.
    revision: u64,
    /// Whether the text is the one of the open document.
    is_open: bool,
}

/// What a highlighter that ran beside the user answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlighted {
    /// What [`PluginHost::start_highlight`] was given.
    pub tag: u64,
    /// The revision of the text that it saw.
    pub revision: u64,
    /// Nothing if it was cancelled.
    pub result: Option<Result<Highlights, PluginError>>,
}

/// Where a call is handed over.
struct Slot {
    function: Function,
    state: Mutex<State>,
    ended: Condvar,
    cancelled: Arc<AtomicBool>,
    /// What the call cancels, also if it never returns.
    cancelled_jobs: CancelledJobs,
    /// Whether the call reads a file or a folder now.
    reading: Reading,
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
    used: Used,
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
            State::Running => {
                self.reading.give_up();
                TakenBack::Lost(None)
            }
            State::Gone => TakenBack::Lost(None),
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
        let (call, result, used) = metrics::measure(&mut *program, slot.function, *call);
        let mut state = slot.lock();
        // The host may have given it up.
        if matches!(*state, State::Running) {
            *state = State::Ended(Box::new(Ended {
                program,
                call,
                result,
                used,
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

/// The call that tells `plugin` of an event of Pleat.
fn from_pleat(plugin: usize, event: &str, payload: &str) -> (usize, String, Vec<u8>) {
    let input = format!(r#"{{"event":"{event}","payload":{payload},"source":"pleat"}}"#);
    (plugin, event.to_owned(), input.into_bytes())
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
        let stopped = if job.is_stopped {
            r#""stopped":true,"#
        } else {
            ""
        };
        let payload = format!(
            r#"{{"job":"{:016x}",{stopped}"status":{status},"output":{output}}}"#,
            job.handle
        );
        self.due.push_back(from_pleat(plugin, FINISHED, &payload));
    }

    /// Keeps how a render ended until somebody takes it. A renderer that draws in
    /// parts has an answer.
    fn ended(
        &mut self,
        asked: &AskedTree,
        result: Option<Result<Option<PartAnswer>, PluginError>>,
    ) {
        let revision = asked.revision;
        match asked.target {
            RenderTarget::View(view) if asked.asks != Asks::Tree => self.answered.push(Answered {
                view,
                revision,
                result: result.and_then(Result::transpose),
            }),
            _ => self.rendered.push(Rendered {
                target: asked.target.clone(),
                revision,
                result: result.map(|result| result.map(drop)),
            }),
        }
    }

    /// Tells a plugin of an event of Pleat that stands for all before it: a
    /// plugin that has not got the last one gets only this.
    pub fn notify(&mut self, plugin: usize, event: &str, payload: &str) {
        self.due
            .retain(|(owner, name, _)| *owner != plugin || name != event);
        self.due.push_back(from_pleat(plugin, event, payload));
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
        let call = self
            .call(plugin, input.into_bytes(), Transaction::on(document))
            .for_job(job.handle);
        Some(self.hand_over(plugin, Work::Job(job), program, call))
    }

    /// Asks a highlighter, as [`highlight`](Self::highlight), but on another
    /// thread: [`finish_jobs`](Self::finish_jobs) has the answer for
    /// [`take_highlighted`](Self::take_highlighted), with this `tag`. Unless
    /// `buffer` `is_open`, it is another text than the open document. The
    /// highlighter can go on from `mark`. The answer can be about less than
    /// `range`: it says how far it goes.
    ///
    /// # Errors
    ///
    /// [`PluginError::Busy`] if something of the plugin runs, or another
    /// [`PluginError`].
    pub fn start_highlight(
        &mut self,
        (id, language): (&str, &str),
        range: Range<usize>,
        tag: u64,
        is_open: bool,
        mark: Option<Mark>,
        buffer: &Buffer,
    ) -> Result<JobCall, PluginError> {
        let (plugin, input, transaction) =
            self.highlight_call((id, language), range, is_open, mark, buffer)?;
        let active = self.plugins[plugin].active_mut();
        let Some(program) = active.and_then(|active| active.program.take()) else {
            return Err(PluginError::Busy);
        };
        let call = self.call(plugin, input, transaction);
        let asked = Asked {
            highlighter: id.to_owned(),
            tag,
            revision: buffer.revision(),
            is_open,
        };
        Ok(self.hand_over(plugin, Work::Highlight(asked), program, call))
    }

    /// Tells the highlighter that was asked with `tag` that its answer is of
    /// no use any more. It does not wait for it.
    pub fn cancel_highlight(&mut self, tag: u64) {
        for running in &self.jobs.running {
            if matches!(&running.work, Work::Highlight(asked) if asked.tag == tag) {
                running.slot.cancelled.store(true, Ordering::Relaxed);
            }
        }
    }

    /// The answers of highlighters since the last time.
    pub fn take_highlighted(&mut self) -> Vec<Highlighted> {
        std::mem::take(&mut self.jobs.highlighted)
    }

    /// Tells the renderer of a view that its tree is of no use any more, if it
    /// renders one. It does not wait for it.
    pub fn cancel_render(&self, view: ViewId) {
        self.cancel_renders(|asked| asked.target == RenderTarget::View(view));
    }

    /// The same for the panel or surface `id`.
    pub fn cancel_surface(&self, id: &str) {
        self.cancel_renders(
            |asked| matches!(&asked.target, RenderTarget::Surface(own) if own == id),
        );
    }

    pub(crate) fn cancel_renders(&self, chosen: impl Fn(&AskedTree) -> bool) {
        for running in &self.jobs.running {
            if matches!(&running.work, Work::Render(asked) if chosen(asked)) {
                running.slot.cancelled.store(true, Ordering::Relaxed);
            }
        }
    }

    /// How the renders ended since the last time.
    pub fn take_rendered(&mut self) -> Vec<Rendered> {
        std::mem::take(&mut self.jobs.rendered)
    }

    /// What the renderers that draw in parts answered since the last time.
    pub fn take_answered(&mut self) -> Vec<Answered> {
        std::mem::take(&mut self.jobs.answered)
    }

    /// Makes a render ready for another thread.
    pub(crate) fn hand_over_render(
        &mut self,
        plugin: usize,
        asked: AskedTree,
        input: Vec<u8>,
        transaction: Transaction,
    ) -> Result<JobCall, PluginError> {
        let active = self.plugins[plugin].active_mut();
        let Some(program) = active.and_then(|active| active.program.take()) else {
            return Err(PluginError::Busy);
        };
        let call = self.call(plugin, input, transaction).with_background_fuel();
        Ok(self.hand_over(plugin, Work::Render(asked), program, call))
    }

    /// Makes a call of a plugin ready for another thread.
    fn hand_over(
        &mut self,
        plugin: usize,
        work: Work,
        program: Box<dyn Program>,
        call: Call,
    ) -> JobCall {
        let cancelled = Arc::new(AtomicBool::new(false));
        let call = call.with_output().beside(Arc::clone(&cancelled));
        let kind = match work {
            Work::Job(_) => invoke::JOB,
            Work::Highlight(_) => invoke::HIGHLIGHT,
            Work::Render(AskedTree {
                asks: Asks::Outline,
                ..
            }) => invoke::OUTLINE,
            Work::Render(_) => invoke::RENDER,
        };
        let (cancelled_jobs, reading) = (call.cancelled_jobs(), call.reading());
        let slot = Arc::new(Slot {
            function: Function::Invoke(kind),
            state: Mutex::new(State::Waiting(program, Box::new(call))),
            ended: Condvar::new(),
            cancelled,
            cancelled_jobs,
            reading,
        });
        self.jobs.running.push(Running {
            plugin,
            work,
            closed: self.jobs.closed,
            slot: Arc::clone(&slot),
        });
        JobCall(slot)
    }

    /// Commits the jobs that have ended to `buffer`, the open document, and
    /// tells their plugins. Then it delivers the events that waited for them.
    pub fn finish_jobs(&mut self, buffer: &mut Buffer) {
        let mut place = 0;
        while let Some(running) = self.jobs.running.get(place) {
            if let Some(ended) = running.slot.take_ended() {
                let running = self.jobs.running.remove(place);
                self.end(running, *ended, Some(buffer));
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
        // Nothing can stop native code, and its library is there only once. The
        // fuel of a highlighter or a renderer ends it soon.
        let is_wasm = self.plugins[index].manifest.kind == Kind::Wasm;
        let is_job = matches!(running.work, Work::Job(_));
        let grace = (is_wasm && is_job).then_some(GRACE);
        match running.slot.take_back(grace) {
            TakenBack::Unused(program) => {
                if let Some(active) = self.active_mut(index) {
                    active.program = Some(program);
                }
                match running.work {
                    Work::Job(job) => self.jobs.queued.push_front((index, job)),
                    Work::Highlight(asked) => self.jobs.highlighted.push(asked.cancelled()),
                    Work::Render(asked) => self.not_rendered(&asked, None),
                }
            }
            TakenBack::Ended(ended) => self.end(running, *ended, None),
            TakenBack::Lost(program) => {
                // What it cancelled stays so.
                self.cancel_queued(index, &running.slot.cancelled_jobs.take());
                let was_dropped = program.is_some();
                if let (Some(program), Some(active)) = (program, self.active_mut(index)) {
                    active.program = Some(program);
                } else if is_wasm {
                    self.drop_instance(index, &mut Transaction::default());
                }
                match running.work {
                    Work::Job(job) => {
                        let end = End::Failed(Status::Cancelled.code());
                        self.jobs.finished(index, &job, &end);
                        self.report(index, Problem::JobLost(job.name));
                    }
                    Work::Highlight(asked) => {
                        let mut answer = asked.cancelled();
                        // To ask again at once would not help.
                        answer.result = was_dropped.then_some(Err(PluginError::Busy));
                        self.jobs.highlighted.push(answer);
                    }
                    Work::Render(asked) => {
                        let result = was_dropped.then_some(Err(PluginError::Busy));
                        self.not_rendered(&asked, result);
                    }
                }
                if !is_wasm && !was_dropped {
                    // A panic of the host lost its only instance.
                    self.stop_one(index);
                }
            }
        }
    }

    /// The plugin of the panel or surface `id`, if it runs.
    fn owner_of(&self, id: &str) -> Option<usize> {
        let has = |active: &Active| active.surfaces.iter().any(|surface| surface.id == id);
        let mut plugins = self.plugins.iter();
        plugins.position(|plugin| plugin.active().is_some_and(has))
    }

    /// What the jobs of the plugin of the panel or surface `id` do.
    #[must_use]
    pub fn job_state(&self, id: &str) -> JobState {
        let Some(index) = self.owner_of(id) else {
            return JobState::None;
        };
        let mut running = self.jobs.running.iter();
        let running = running.find_map(|running| match &running.work {
            Work::Job(job) if running.plugin == index => Some(job.is_stopped),
            _ => None,
        });
        match running {
            Some(true) => JobState::Stopping,
            Some(false) => JobState::Working,
            None if self.jobs.queued.iter().any(|(owner, _)| *owner == index) => JobState::Working,
            None => JobState::None,
        }
    }

    /// Stops the jobs of the plugin of the panel or surface `id` for the user. The
    /// plugin hears that, with the other events that wait. It waits a moment for a
    /// WASM plugin, whose job then ends in any case, and never for a native one.
    pub fn stop_jobs(&mut self, id: &str, buffer: &mut Buffer) {
        if let Some(index) = self.owner_of(id) {
            let is_wasm = self.plugins[index].manifest.kind == Kind::Wasm;
            let mut running = self.jobs.running.iter_mut();
            let own = running.find(|running| running.plugin == index);
            if let Some((job, slot)) = own.and_then(|running| match &mut running.work {
                Work::Job(job) => Some((job, &running.slot)),
                Work::Highlight(_) | Work::Render(_) => None,
            }) {
                job.is_stopped = true;
                slot.cancelled.store(true, Ordering::Relaxed);
                if is_wasm {
                    self.take_back(index);
                }
            }
            let queued = self.jobs.queued.iter_mut();
            let own = queued.filter(|(owner, _)| *owner == index);
            let handles: Vec<_> = own
                .map(|(_, job)| {
                    job.is_stopped = true;
                    job.handle
                })
                .collect();
            self.cancel_queued(index, &handles);
        }
        self.finish_jobs(buffer);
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

    /// Takes the program of a call back and commits what it staged to `buffer`.
    /// Without one the call was cancelled.
    fn end(&mut self, running: Running, ended: Ended, buffer: Option<&mut Buffer>) {
        let Running {
            plugin,
            work,
            closed,
            slot,
        } = running;
        let Ended {
            program,
            call,
            result,
            used,
        } = ended;
        let (mut transaction, result) = self.completed(plugin, slot.function, call, result, used);
        self.put_back(plugin, program, &mut transaction, &result);
        let is_open = closed == self.jobs.closed;
        match work {
            Work::Job(job) => {
                let buffer = buffer.filter(|_| !job.is_stopped);
                self.end_job(plugin, &job, transaction, result, is_open, buffer);
            }
            Work::Highlight(asked) => {
                // The answer to a question that nobody asks any more.
                let is_cancelled = slot.cancelled.load(Ordering::Relaxed);
                let buffer = buffer.filter(|_| !is_cancelled);
                self.end_highlight(plugin, &asked, transaction, result, is_open, buffer);
            }
            Work::Render(asked) => {
                let is_cancelled = slot.cancelled.load(Ordering::Relaxed);
                let is_current = |buffer: &&mut Buffer| {
                    let is_same = is_open && buffer.revision() == asked.revision;
                    !is_cancelled && (is_same || !asked.document_bound)
                };
                let buffer = buffer.filter(is_current);
                self.end_render(plugin, &asked, transaction, result, (is_open, buffer));
            }
        }
    }

    /// A render that no thread ran to its end.
    fn not_rendered(&mut self, asked: &AskedTree, result: Option<Result<(), PluginError>>) {
        if let RenderTarget::View(view) = asked.target {
            self.not_seen(view, asked.is_new, asked.is_first);
        }
        self.jobs
            .ended(asked, result.map(|result| result.map(|()| None)));
    }

    /// Shows the tree of a render, unless nobody wants it: then there is no
    /// `buffer`.
    fn end_render(
        &mut self,
        plugin: usize,
        asked: &AskedTree,
        mut transaction: Transaction,
        result: Result<Vec<u8>, PluginError>,
        (is_open, buffer): (bool, Option<&mut Buffer>),
    ) {
        let is_wanted = buffer.is_some();
        let returned = result.is_ok();
        let result = result.and_then(|_| {
            let Some(buffer) = buffer else {
                return Ok(None);
            };
            refuse_edits(&transaction)?;
            let committed = self.commit_with_storage(&mut transaction, |transaction| {
                transaction.commit_later(is_open, buffer)
            });
            committed.map(Some).map_err(PluginError::Commit)
        });
        self.count_refused(plugin, returned, &result);
        let ended = match result {
            Ok(None) => None,
            Ok(Some(())) => {
                let answer = transaction.answer.take();
                self.commit(transaction);
                Some(Ok(answer))
            }
            // It may say that it was cancelled.
            Err(error) if !is_wanted && !error.stopped_plugin() => None,
            Err(error) => {
                let problem = match &asked.target {
                    RenderTarget::Surface(id) => Some(Problem::Surface(id.clone(), error.clone())),
                    RenderTarget::View(id) => {
                        let view = self.views.iter().find(|view| view.id == *id);
                        view.map(|view| Problem::Render(view.renderer.clone(), error.clone()))
                    }
                };
                if let Some(problem) = problem {
                    self.report_once(plugin, problem);
                }
                Some(Err(error))
            }
        };
        self.jobs.ended(asked, ended);
    }

    fn end_highlight(
        &mut self,
        plugin: usize,
        asked: &Asked,
        mut transaction: Transaction,
        result: Result<Vec<u8>, PluginError>,
        is_open: bool,
        buffer: Option<&mut Buffer>,
    ) {
        let mut answer = asked.cancelled();
        let is_wanted = buffer.is_some();
        let returned = result.is_ok();
        let result = result.and_then(|_| {
            let Some(buffer) = buffer else {
                return Ok(None);
            };
            self.commit_with_storage(&mut transaction, |transaction| {
                transaction.commit_later(is_open && asked.is_open, buffer)
            })
            .map_err(PluginError::Commit)?;
            Ok(Some(std::mem::take(&mut transaction.found)))
        });
        self.count_refused(plugin, returned, &result);
        answer.result = match result {
            Ok(None) => None,
            Ok(Some(found)) => {
                self.commit(transaction);
                Some(Ok(found))
            }
            // It may say that it was cancelled.
            Err(error) if !is_wanted && !error.stopped_plugin() => None,
            Err(error) => {
                let problem = Problem::Highlight(asked.highlighter.clone(), error.clone());
                self.report_once(plugin, problem);
                Some(Err(error))
            }
        };
        self.jobs.highlighted.push(answer);
    }

    fn end_job(
        &mut self,
        plugin: usize,
        job: &StagedJob,
        mut transaction: Transaction,
        result: Result<Vec<u8>, PluginError>,
        is_open: bool,
        buffer: Option<&mut Buffer>,
    ) {
        let limit = self.plugins[plugin].limits.message;
        let returned = result.is_ok();
        let result = result.and_then(|output| {
            check_wrapped(&output, limit).map_err(PluginError::Output)?;
            Ok(output)
        });
        self.count_refused(plugin, returned, &result);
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
            (Ok(output), Some(buffer)) => match self
                .commit_with_storage(&mut transaction, |transaction| {
                    transaction.commit_later(is_open, buffer)
                }) {
                Ok(()) => {
                    self.commit(transaction);
                    End::Output(output)
                }
                Err(refusal) => {
                    let status = refusal.status().code();
                    let error = PluginError::Commit(refusal);
                    self.plugins[plugin].counters.refused();
                    self.report(plugin, Problem::Job(job.name.clone(), error));
                    End::Failed(status)
                }
            },
        };
        self.jobs.finished(plugin, job, &end);
    }
}

impl Asked {
    fn cancelled(&self) -> Highlighted {
        Highlighted {
            tag: self.tag,
            revision: self.revision,
            result: None,
        }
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
        strings::reason::NO_SERVICES_BESIDE.to_owned(),
    )
}
