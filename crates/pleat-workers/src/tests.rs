use std::future::Future;
use std::pin::pin;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use super::{Job, Workers, threads_for};

/// Long enough for a slow computer, and only a broken pool takes it.
const LONG: Duration = Duration::from_secs(20);

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn wait<T>(job: Job<T>) -> Option<T> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut result = pin!(job.result());
    let begin = Instant::now();
    loop {
        if let Poll::Ready(result) = result.as_mut().poll(&mut context) {
            return result;
        }
        assert!(begin.elapsed() < LONG, "the job did not end");
        thread::park_timeout(LONG);
    }
}

/// Work that says when it runs and goes on until it is told to end.
fn hold(workers: &Workers, runs: &Sender<()>) -> (Job<()>, Sender<()>) {
    let (end, ended) = channel::<()>();
    let runs = runs.clone();
    let job = workers.spawn(move |_| {
        let _ = runs.send(());
        let _ = ended.recv_timeout(LONG);
    });
    (job, end)
}

fn expect_run(runs: &Receiver<()>) {
    assert!(runs.recv_timeout(LONG).is_ok(), "the work does not run");
}

#[test]
fn one_core_stays_free() {
    let threads = [0, 1, 2, 3, 4, 5, 64].map(threads_for);
    assert_eq!(threads, [1, 1, 1, 2, 3, 4, 4]);
}

#[test]
fn a_job_has_the_result_of_its_work() {
    let workers = Workers::new(2);
    let jobs: Vec<_> = (0..20).map(|n| workers.spawn(move |_| n * n)).collect();
    let results: Vec<_> = jobs.into_iter().map(wait).collect();
    let expected: Vec<_> = (0..20).map(|n| Some(n * n)).collect();
    assert_eq!(results, expected);
}

#[test]
fn a_thread_starts_only_for_work_that_would_wait() {
    let workers = Workers::new(2);
    assert_eq!(workers.0.lock().threads, 0);
    for _ in 0..10 {
        assert_eq!(wait(workers.spawn(|_| ())), Some(()));
        let begin = Instant::now();
        while workers.0.lock().idle == 0 {
            assert!(begin.elapsed() < LONG, "the thread is not free again");
            thread::yield_now();
        }
    }
    assert_eq!(workers.0.lock().threads, 1);
}

#[test]
fn a_pool_runs_no_more_at_once_than_it_has_threads() {
    let workers = Workers::new(2);
    let (runs, running) = channel();
    let (first, end_first) = hold(&workers, &runs);
    let (second, end_second) = hold(&workers, &runs);
    let (third, end_third) = hold(&workers, &runs);
    expect_run(&running);
    expect_run(&running);
    assert!(running.recv_timeout(Duration::from_millis(50)).is_err());
    assert_eq!(workers.0.lock().threads, 2);
    drop(end_first);
    expect_run(&running);
    drop((end_second, end_third));
    let results = [first, second, third].map(wait);
    assert_eq!(results, [Some(()); 3]);
}

#[test]
fn work_runs_in_the_order_it_was_given() {
    let workers = Workers::new(1);
    let (runs, running) = channel();
    let (held, end) = hold(&workers, &runs);
    expect_run(&running);
    let order = Arc::new(Mutex::new(Vec::new()));
    let jobs: Vec<_> = (0..10)
        .map(|n| {
            let order = Arc::clone(&order);
            workers.spawn(move |_| order.lock().map(|mut order| order.push(n)).is_ok())
        })
        .collect();
    drop(end);
    assert_eq!(wait(held), Some(()));
    assert!(jobs.into_iter().all(|job| wait(job) == Some(true)));
    let order = order.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*order, (0..10).collect::<Vec<_>>());
}

#[test]
fn cancelled_work_that_waits_never_runs() {
    let workers = Workers::new(1);
    let (runs, running) = channel();
    let (held, end) = hold(&workers, &runs);
    expect_run(&running);
    let (cancelled, _end) = hold(&workers, &runs);
    let kept = workers.spawn(|_| 7);
    assert_eq!(workers.0.lock().waiting.len(), 2);
    drop(cancelled);
    assert_eq!(workers.0.lock().waiting.len(), 1);
    drop(end);
    assert_eq!(wait(held), Some(()));
    assert_eq!(wait(kept), Some(7));
    assert!(running.try_recv().is_err());
}

#[test]
fn work_that_runs_learns_that_it_is_cancelled() {
    let workers = Workers::new(1);
    let (say, said) = channel();
    let job = workers.spawn(move |cancel| {
        let _ = say.send(cancel.is_cancelled());
        let begin = Instant::now();
        while !cancel.is_cancelled() && begin.elapsed() < LONG {
            thread::yield_now();
        }
        let _ = say.send(cancel.is_cancelled());
    });
    assert_eq!(said.recv_timeout(LONG), Ok(false));
    // The future that waits for the result has the job.
    drop(job.result());
    assert_eq!(said.recv_timeout(LONG), Ok(true));
}

#[test]
fn a_panic_ends_only_its_job() {
    let workers = Workers::new(1);
    let job: Job<()> = workers.spawn(|_| panic!("the work of a test"));
    assert_eq!(wait(job), None);
    assert_eq!(wait(workers.spawn(|_| 1)), Some(1));
    assert_eq!(workers.0.lock().threads, 1);
}

#[test]
fn the_jobs_of_a_pool_that_is_gone_end() {
    let workers = Workers::new(1);
    let (runs, running) = channel();
    let (held, end) = hold(&workers, &runs);
    expect_run(&running);
    let waiting = workers.spawn(|_| ());
    drop(workers);
    assert_eq!(wait(waiting), None);
    drop(end);
    assert_eq!(wait(held), Some(()));
}

#[test]
fn cancelled_work_may_hold_a_job() {
    let workers = Workers::new(1);
    let (runs, running) = channel();
    let (_held, _end) = hold(&workers, &runs);
    expect_run(&running);
    let inner = workers.spawn(|_| ());
    let outer = workers.spawn(move |_| drop(inner));
    drop(outer);
    assert_eq!(workers.0.lock().waiting.len(), 0);
}
