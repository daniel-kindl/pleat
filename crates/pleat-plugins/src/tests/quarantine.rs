//! R-022: a plugin that fails three times within ten minutes is disabled,
//! also after a restart, until the user enables it again.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use pleat_kernel::Selection;

use super::lifecycle::dependent;
use super::{ACTIVATE, RUN, abc, module, module_text, named, named_files, trusted, wasm};
use crate::{
    DependencyProblem, Mode, PluginError, PluginHost, Policy, Problem, Quarantine, Trigger,
    Unavailable,
};

const TRAP: &str = "(drop (call $edit (local.get $call))) unreachable";
const LOWER: &str = "example.lower.run";
const MINUTE: Duration = Duration::from_mins(1);

/// A record whose clock the test moves.
fn with_clock() -> (Quarantine, Arc<Mutex<Instant>>) {
    let clock = Arc::new(Mutex::new(Instant::now()));
    let now = Arc::clone(&clock);
    let now = move || *now.lock().unwrap_or_else(PoisonError::into_inner);
    let quarantine = Quarantine::new(BTreeSet::new(), Box::new(now));
    (quarantine, clock)
}

fn pass(clock: &Mutex<Instant>, time: Duration) {
    *clock.lock().unwrap_or_else(PoisonError::into_inner) += time;
}

fn host(files: &[Vec<u8>], quarantine: &Quarantine) -> PluginHost {
    let settings = trusted(files, |_| Mode::Lazy);
    PluginHost::new(named_files(files), &Policy::Digest, quarantine, settings)
}

fn problems(host: &PluginHost) -> Vec<(&str, &Problem)> {
    let diagnostics = host.diagnostics().iter();
    diagnostics
        .map(|d| (d.plugin.as_str(), &d.problem))
        .collect()
}

/// Runs the command on "abc", which must stay as it was.
fn failure(host: &mut PluginHost, command: &str) -> PluginError {
    let mut buffer = abc();
    let result = host.run_command(command, &mut buffer);
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("abc", 0));
    result
        .err()
        .unwrap_or_else(|| panic!("the plugin succeeded"))
}

#[test]
fn the_third_trap_disables_the_plugin_and_no_other() {
    let trap = module(ACTIVATE, TRAP);
    let edit = named(
        &module(ACTIVATE, "(call $edit (local.get $call))"),
        "example.lower",
    );
    let quarantine = Quarantine::default();
    let mut host = host(&[trap, edit], &quarantine);
    for _ in 0..3 {
        assert_eq!(quarantine.unsaved(), None);
        assert!(matches!(failure(&mut host, RUN), PluginError::Trap(_)));
    }
    assert_eq!(problems(&host), [("example.upper", &Problem::Quarantined)]);
    assert!(host.is_quarantined(Trigger::Command(RUN)));
    assert!(!host.is_quarantined(Trigger::Command(LOWER)));
    // Its code does not run again.
    assert_eq!(failure(&mut host, RUN), PluginError::Quarantined);
    assert!(host.commands().iter().all(|command| command.id != RUN));
    let mut buffer = abc();
    assert_eq!(host.run_command(LOWER, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "xbc");
}

#[test]
fn quarantine_holds_after_a_restart_until_the_file_changes() {
    let trap = [module(ACTIVATE, TRAP)];
    let quarantine = Quarantine::default();
    let mut first = host(&trap, &quarantine);
    for _ in 0..3 {
        failure(&mut first, RUN);
    }
    let text = quarantine
        .unsaved()
        .unwrap_or_else(|| panic!("nothing to save"));
    assert!(
        text.ends_with("\nplugins = [\"example.upper\"]\n"),
        "{text}"
    );
    quarantine.saved();
    assert_eq!(quarantine.unsaved(), None);

    // A new version of the plugin stays disabled too.
    let edit = [module(ACTIVATE, "(call $edit (local.get $call))")];
    let read = |text: &str| Quarantine::parse(text).unwrap_or_else(|error| panic!("{error}"));
    let mut again = host(&edit, &read(&text));
    assert_eq!(problems(&again), [("example.upper", &Problem::Quarantined)]);
    assert_eq!(failure(&mut again, RUN), PluginError::Quarantined);
    assert_eq!(again.stores_created(), 0);
    let mut enabled = host(&edit, &read("plugins = []"));
    assert_eq!(enabled.run_command(RUN, &mut abc()), Ok(()));
}

const NONE: [(&str, &str); 0] = [];

#[test]
fn an_enabled_plugin_runs_in_a_new_host_with_no_failures_counted() {
    let trap = [module(ACTIVATE, TRAP)];
    let quarantine = Quarantine::default();
    let mut first = host(&trap, &quarantine);
    assert_eq!(first.quarantined(), NONE);
    for _ in 0..3 {
        failure(&mut first, RUN);
    }
    let disabled = first.quarantined();
    assert_eq!(disabled.len(), 1);
    assert_eq!(disabled[0].0, "example.upper");
    quarantine.saved();

    quarantine.enable("example.upper");
    let text = quarantine.unsaved().unwrap_or_default();
    assert!(text.ends_with("\nplugins = []\n"), "{text}");
    let mut second = host(&trap, &quarantine);
    assert_eq!(second.quarantined(), NONE);
    for _ in 0..2 {
        assert!(matches!(failure(&mut second, RUN), PluginError::Trap(_)));
        assert_eq!(second.quarantined(), NONE);
    }
    failure(&mut second, RUN);
    assert_eq!(second.quarantined().len(), 1);

    // Two failures and then Enable: none of them counts.
    quarantine.enable("example.upper");
    let mut third = host(&trap, &quarantine);
    failure(&mut third, RUN);
    failure(&mut third, RUN);
    quarantine.enable("example.upper");
    failure(&mut third, RUN);
    assert_eq!(third.quarantined(), NONE);
}

#[test]
fn only_plugins_that_would_run_are_named_as_disabled() {
    let files = [module(ACTIVATE, TRAP)];
    let record = Quarantine::parse("plugins = [\"example.upper\", \"example.gone\"]");
    let record = record.unwrap_or_else(|error| panic!("{error}"));
    let host = |mode| {
        let settings = trusted(&files, move |_| mode);
        PluginHost::new(named_files(&files), &Policy::Digest, &record, settings)
    };
    let ids = |host: &PluginHost| host.quarantined().len();
    assert_eq!(ids(&host(Mode::Lazy)), 1);
    assert_eq!(ids(&host(Mode::Disabled)), 0);
    let unnamed = PluginHost::new(named_files(&files), &Policy::Digest, &record, |_| None);
    assert_eq!(ids(&unnamed), 0);
    // Neither of two files with one identifier runs.
    let twice = [files[0].clone(), files[0].clone()];
    let settings = trusted(&twice, |_| Mode::Lazy);
    let twice = PluginHost::new(named_files(&twice), &Policy::Digest, &record, settings);
    assert_eq!(ids(&twice), 0);
}

#[test]
fn only_failures_within_ten_minutes_count() {
    // Whether a third failure this long after the second one, which comes
    // five minutes after the first, disables the plugin.
    let disabled = |time: Duration| {
        let (quarantine, clock) = with_clock();
        let mut host = host(&[module(ACTIVATE, TRAP)], &quarantine);
        failure(&mut host, RUN);
        pass(&clock, MINUTE * 5);
        failure(&mut host, RUN);
        pass(&clock, time);
        failure(&mut host, RUN);
        let disabled = quarantine.contains("example.upper");
        // The second one still counts for the next.
        failure(&mut host, RUN);
        assert!(quarantine.contains("example.upper"));
        disabled
    };
    assert!(disabled(MINUTE * 5));
    assert!(!disabled(MINUTE * 5 + Duration::from_millis(1)));
}

#[test]
fn a_success_in_between_does_not_help() {
    // Traps unless the selection is a backward one, whose anchor is not 0.
    let invoke = "(drop (call $input_read (local.get $call) (i32.const 32)
          (i32.const 5000) (i32.const 8) (i32.const 1000)))
        (if (i64.eqz (i64.load (i32.const 5000))) (then unreachable))
        (i32.const 0)";
    let mut backward = abc();
    let selection = Selection::new(3, 0);
    backward
        .set_selection(selection)
        .unwrap_or_else(|error| panic!("{error}"));
    let mut host = host(&[module(ACTIVATE, invoke)], &Quarantine::default());
    for _ in 0..2 {
        assert!(matches!(failure(&mut host, RUN), PluginError::Trap(_)));
        assert_eq!(host.run_command(RUN, &mut backward), Ok(()));
    }
    assert!(matches!(failure(&mut host, RUN), PluginError::Trap(_)));
    assert_eq!(failure(&mut host, RUN), PluginError::Quarantined);
}

#[test]
fn limits_and_failed_starts_count_and_returned_errors_do_not() {
    let after_three = |activate: &str, invoke: &str| {
        let mut host = host(&[module(activate, invoke)], &Quarantine::default());
        for _ in 0..3 {
            assert_ne!(failure(&mut host, RUN), PluginError::Quarantined);
        }
        failure(&mut host, RUN)
    };
    let endless = "(loop $l (br $l)) (i32.const 0)";
    assert_eq!(after_three(ACTIVATE, endless), PluginError::Quarantined);
    assert_eq!(
        after_three("(i32.const 7)", "(i32.const 0)"),
        PluginError::Quarantined
    );
    let returned = after_three(ACTIVATE, "(i32.const 7)");
    assert!(
        matches!(returned, PluginError::Failed { status: 7, .. }),
        "{returned:?}"
    );
}

#[test]
fn the_windows_of_pleat_count_together() {
    let file = [module(ACTIVATE, TRAP)];
    let quarantine = Quarantine::default();
    let (mut one, mut two) = (host(&file, &quarantine), host(&file, &quarantine));
    failure(&mut one, RUN);
    failure(&mut two, RUN);
    assert!(matches!(failure(&mut one, RUN), PluginError::Trap(_)));
    // It had started in the other window: it stops there too.
    assert_eq!(failure(&mut two, RUN), PluginError::Quarantined);
    assert_eq!(problems(&two), [("example.upper", &Problem::Quarantined)]);
}

#[test]
fn a_plugin_that_requires_one_in_quarantine_stops_but_is_not_in_it() {
    let (base, needs) = ("example.aaaaa", "example.bbbbb");
    let files = [named(&module(ACTIVATE, TRAP), base), dependent(needs, base)];
    let settings = trusted(&files, |_| Mode::Eager);
    let quarantine = Quarantine::default();
    let mut host = PluginHost::new(named_files(&files), &Policy::Digest, &quarantine, settings);
    host.start(&mut abc());
    let edit = "example.bbbbb.run";
    assert_eq!(host.run_command(edit, &mut abc()), Ok(()));
    for _ in 0..3 {
        failure(&mut host, "example.aaaaa.run");
    }
    let unknown = PluginError::UnknownCommand(edit.to_owned());
    assert_eq!(failure(&mut host, edit), unknown);
    let required = Problem::Dependency(DependencyProblem::Required {
        id: base.to_owned(),
        reason: Unavailable::Quarantined,
    });
    assert_eq!(
        problems(&host),
        [(base, &Problem::Quarantined), (needs, &required)]
    );
    assert!(!quarantine.contains(needs));
}

#[test]
fn a_trap_as_the_plugin_stops_counts() {
    let text = module_text(ACTIVATE, "unreachable", "(i32.const 0)");
    let file = [wasm(&text)];
    let quarantine = Quarantine::default();
    for closed in 1..=3 {
        let mut host = host(&file, &quarantine);
        assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
        host.stop();
        assert_eq!(quarantine.unsaved().is_some(), closed == 3);
    }
    // Stopping what quarantine disabled does not count again. The instance
    // that trapped is gone, but the one of another window has to stop.
    let both = [wasm(&module_text(ACTIVATE, "unreachable", TRAP))];
    let quarantine = Quarantine::default();
    let (mut one, mut host) = (host(&both, &quarantine), host(&both, &quarantine));
    host.trigger(Trigger::Command(RUN), &mut abc());
    for _ in 0..3 {
        failure(&mut one, RUN);
    }
    assert_eq!(problems(&one), [("example.upper", &Problem::Quarantined)]);
    assert_eq!(failure(&mut host, RUN), PluginError::Quarantined);
    let found = problems(&host);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].1, &Problem::Quarantined);
    assert!(matches!(found[1].1, Problem::Stop(PluginError::Trap(_))));
}

#[test]
fn a_file_that_pleat_cannot_keep_is_an_error() {
    for (text, reason) in [
        ("plugins = 1", "`plugins` is not a list"),
        (
            "plugins = [1]",
            "1 in `plugins` is not the name of a plugin",
        ),
        ("plugins = []\nother = 1", "unknown key `other`"),
    ] {
        let error = Quarantine::parse(text).err();
        assert_eq!(error.as_deref(), Some(reason));
    }
    let error = Quarantine::parse("plugins = []\nother").err();
    let error = error.unwrap_or_default();
    assert!(
        error.starts_with("line 2: ") && !error.contains('\n'),
        "{error}"
    );
    let empty = Quarantine::parse("").unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(empty.unsaved(), None);
}
