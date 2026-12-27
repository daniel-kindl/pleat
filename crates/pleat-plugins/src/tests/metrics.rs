//! What the host says that a plugin used (R-040).

use std::time::Duration;

use super::{ACTIVATE, RUN, abc, host_with, module, named};
use crate::{Metrics, Mode, PluginHost};

const PAGE: u64 = 65_536;

fn only(host: &PluginHost) -> (Metrics, Metrics) {
    let first = |mut all: Vec<(&str, Metrics)>| all.remove(0).1;
    (
        first(host.metrics().collect()),
        first(host.profile().collect()),
    )
}

#[test]
fn a_plugin_has_the_metrics_of_its_own_calls() {
    let idle = module(ACTIVATE, "(i32.const 0)");
    let files = [idle.clone(), named(&idle, "example.lower")];
    let mut host = host_with(&files, |_| Mode::Lazy);
    let unused: Vec<_> = host.metrics().collect();
    let expected = ["example.upper", "example.lower"].map(|id| (id, Metrics::default()));
    assert_eq!(unused, expected);

    let mut buffer = abc();
    for _ in 0..2 {
        assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    }
    let used: Vec<_> = host.metrics().collect();
    let metrics = used[0].1;
    assert_eq!((metrics.starts, metrics.calls, metrics.failed), (1, 2, 0));
    assert!(metrics.activation > Duration::ZERO);
    assert!(metrics.longest > Duration::ZERO && metrics.longest < metrics.time);
    assert!(metrics.fuel.is_some_and(|fuel| fuel > 0));
    assert_eq!(metrics.memory, Some(PAGE));
    assert_eq!(used[1], expected[1]);

    host.stop();
    let (after, _) = only(&host);
    let stopped = Metrics {
        memory: None,
        ..metrics
    };
    assert_eq!(after, stopped);
}

#[test]
fn a_profile_begins_anew_and_the_metrics_go_on() {
    let grows = module(ACTIVATE, "(drop (memory.grow (i32.const 1))) (i32.const 0)");
    let mut host = host_with(&[grows], |_| Mode::Lazy);
    let mut buffer = abc();
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    let (metrics, profile) = only(&host);
    assert_eq!(metrics, profile);

    host.begin_profile();
    let (metrics, profile) = only(&host);
    assert_eq!((metrics.starts, metrics.calls), (1, 1));
    let empty = Metrics {
        memory: Some(2 * PAGE),
        ..Metrics::default()
    };
    assert_eq!(profile, empty);

    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    let (metrics, profile) = only(&host);
    assert_eq!((metrics.starts, metrics.calls), (1, 2));
    assert_eq!((profile.starts, profile.calls), (0, 1));
    assert_eq!(profile.memory, Some(3 * PAGE));
    assert!(profile.fuel < metrics.fuel);
}

/// The host starts it anew, with a new memory.
#[test]
fn a_call_that_traps_has_failed() {
    let traps = module(ACTIVATE, "(drop (memory.grow (i32.const 1))) (unreachable)");
    let mut host = host_with(&[traps], |_| Mode::Lazy);
    assert!(host.run_command(RUN, &mut abc()).is_err());
    let (metrics, _) = only(&host);
    assert_eq!((metrics.starts, metrics.calls, metrics.failed), (2, 1, 1));
    assert_eq!(metrics.memory, Some(PAGE));
}
