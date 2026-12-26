//! Runs work beside the thread of the windows (plan increment 12j; spec
//! R-036).
//!
//! A pool has a fixed largest number of threads. It starts one only when work
//! waits and no thread is free, so a Pleat that has nothing to do in the
//! background has none. Work runs in the order in which it was given.
//!
//! Whoever drops a [`Job`] cancels it: work that still waits never runs, and
//! work that runs can ask its [`Cancel`] and stop. Nothing else stops it, so
//! long work has to ask.

use std::collections::VecDeque;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

/// The most threads by default, if there are enough cores (R-036).
const MOST_THREADS: usize = 4;

/// The threads by default: one core stays free for the windows.
#[must_use]
pub fn default_threads() -> usize {
    threads_for(thread::available_parallelism().map_or(1, usize::from))
}

fn threads_for(cores: usize) -> usize {
    cores.saturating_sub(1).clamp(1, MOST_THREADS)
}

/// A pool of threads. When it is dropped, waiting work never runs, and each
/// thread ends after the work that it runs.
pub struct Workers(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    /// Work was given, or the pool is gone.
    changed: Condvar,
    /// The most threads.
    limit: usize,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<(u64, Work)>,
    /// The number of the next work.
    next: u64,
    threads: usize,
    /// How many of the threads wait for work.
    idle: usize,
    closed: bool,
}

type Work = Box<dyn FnOnce() + Send>;

impl Workers {
    /// A pool of at most `limit` threads, and at least one.
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            limit: limit.max(1),
        }))
    }

    /// Gives `work` to the pool. It runs once a thread is free.
    pub fn spawn<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Cancel) -> T + Send + 'static,
    ) -> Job<T> {
        let cancel = Cancel::default();
        let (sender, result) = async_channel::bounded(1);
        let asked = cancel.clone();
        let work: Work = Box::new(move || {
            // Nobody may want the result any more.
            let _ = sender.try_send(work(&asked));
        });
        let id = self.0.give(work);
        Job {
            shared: Arc::clone(&self.0),
            id,
            cancel,
            result,
        }
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.closed = true;
        let waiting = std::mem::take(&mut state.waiting);
        drop(state);
        self.0.changed.notify_all();
        // Without the lock: what the work holds may be a job too.
        drop(waiting);
    }
}

impl fmt::Debug for Workers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = formatter.debug_struct("Workers");
        shown.field("limit", &self.0.limit).finish_non_exhaustive()
    }
}

impl Shared {
    /// No work runs under the lock, so a panic leaves the state whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn give(self: &Arc<Self>, work: Work) -> u64 {
        let mut state = self.lock();
        let id = state.next;
        state.next += 1;
        state.waiting.push_back((id, work));
        if state.waiting.len() > state.idle && state.threads < self.limit {
            let shared = Arc::clone(self);
            let thread = thread::Builder::new().name("worker".to_owned());
            if thread.spawn(move || shared.run()).is_ok() {
                state.threads += 1;
            } else if state.threads == 0 {
                // Its job ends without a result, and does not wait forever.
                let work = state.waiting.pop_back();
                drop(state);
                drop(work);
                return id;
            }
        }
        drop(state);
        self.changed.notify_one();
        id
    }

    /// What a thread does until the pool is gone.
    fn run(&self) {
        while let Some(work) = self.take() {
            // In a release build a panic ends Pleat. In a test it ends the
            // job, which then has no result, and the thread goes on.
            let _ = catch_unwind(AssertUnwindSafe(work));
        }
    }

    /// Waits for the next work; none once the pool is gone.
    fn take(&self) -> Option<Work> {
        let mut state = self.lock();
        while !state.closed {
            if let Some((_, work)) = state.waiting.pop_front() {
                return Some(work);
            }
            state.idle += 1;
            let woken = self.changed.wait(state);
            state = woken.unwrap_or_else(PoisonError::into_inner);
            state.idle -= 1;
        }
        None
    }

    /// Takes work back that no thread has begun.
    fn take_back(&self, id: u64) {
        let mut state = self.lock();
        let found = state.waiting.binary_search_by_key(&id, |(id, _)| *id);
        let work = found.ok().and_then(|index| state.waiting.remove(index));
        drop(state);
        drop(work);
    }
}

/// Work that was given to [`Workers`]. To drop it cancels it.
pub struct Job<T> {
    shared: Arc<Shared>,
    id: u64,
    cancel: Cancel,
    result: async_channel::Receiver<T>,
}

impl<T> Job<T> {
    /// Waits for the result. There is none if the work panicked, the pool is
    /// gone or the system gave it no thread. To drop the future cancels the
    /// work too.
    pub async fn result(self) -> Option<T> {
        self.result.recv().await.ok()
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.0.store(true, Ordering::Relaxed);
        self.shared.take_back(self.id);
    }
}

impl<T> fmt::Debug for Job<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = formatter.debug_struct("Job");
        shown.field("id", &self.id).finish_non_exhaustive()
    }
}

/// Tells work whether somebody still wants its result.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// Whether nobody wants the result any more.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests;
