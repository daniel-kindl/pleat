//! What the host says about a failure, and how often.

use pleat_plugin_api::{Refusal, Status};

use super::{host, named, sample};
use crate::{Limit, PluginError, Problem};

#[test]
fn a_refusal_of_each_kind_keeps_its_status() {
    let refusal = || Refusal::new(Status::Denied, "no".to_owned());
    for error in [
        PluginError::Refused(refusal()),
        PluginError::Input(refusal()),
        PluginError::Commit(refusal()),
        PluginError::Output(refusal()),
    ] {
        assert_eq!(error.status(), Some(Status::Denied.code()), "{error:?}");
    }
}

#[test]
fn an_error_without_a_message_says_only_its_status() {
    let error = PluginError::Failed {
        status: 7,
        message: String::new(),
    };
    assert_eq!(error.to_string(), "the plugin returned error 7");
}

#[test]
fn a_problem_gives_the_error_behind_it() {
    let error = PluginError::Trap("t".to_owned());
    let problem = Problem::Start(error.clone());
    assert_eq!(problem.error(), Some(&error));
    assert_eq!(error.kind(), "trap");
    assert_eq!(problem.kind(), "did not start");
}

#[test]
fn a_limit_says_what_it_counts() {
    let said = [
        Limit::Memory(1),
        Limit::TableElements(2),
        Limit::Fuel(3),
        Limit::Message(4),
    ]
    .map(|limit| limit.to_string());
    assert_eq!(
        said,
        [
            "1 bytes of memory",
            "2 table elements",
            "3 units of fuel for one call",
            "4 bytes for one message",
        ]
    );
}

#[test]
fn a_problem_is_reported_once_for_each_plugin_and_each_kind() {
    let mut host = host(&[sample(), named(&sample(), "example.other")]);
    let too_many = Problem::TooManyEvents("e".to_owned());
    for (plugin, problem) in [
        (0, Problem::Quarantined),
        (0, too_many.clone()),
        (1, Problem::Quarantined),
        (0, Problem::Quarantined),
    ] {
        host.report_once(plugin, problem);
    }
    assert_eq!(host.diagnostics().len(), 3);
}
