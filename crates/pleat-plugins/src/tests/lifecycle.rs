//! When plugins start and stop (R-015, R-019, R-027).

use pleat_plugin_api::Status;

use super::{ACTIVATE, MANIFEST, RUN, abc, host, host_with, module, module_text, named, sample};
use crate::manifest_section::{blob, with_section};
use crate::{
    Command, DependencyProblem, Diagnostic, Mode, PluginError, PluginHost, Problem, State, Trigger,
    Unavailable,
};

/// The module of [`module`](super::module) without a manifest, whose command
/// edits the document.
fn bare(activate: &str, deactivate: &str) -> Vec<u8> {
    let text = module_text(activate, deactivate, "(call $edit (local.get $call))");
    wat::parse_str(text).unwrap_or_else(|error| panic!("{error}"))
}

/// A plugin `id` (as long as `example.upper`) that registers `<id>.run`,
/// with the triggers and dependencies of its manifest as JSON.
fn plugin(id: &str, triggers: &str, dependencies: &str) -> Vec<u8> {
    plugin_that(id, triggers, dependencies, ACTIVATE, "(i32.const 0)")
}

fn plugin_that(
    id: &str,
    triggers: &str,
    dependencies: &str,
    activate: &str,
    deactivate: &str,
) -> Vec<u8> {
    let command = r#"["on_command:example.upper.run"]"#;
    assert!(MANIFEST.contains(command));
    let manifest = MANIFEST.replace(
        command,
        &format!(r#"[{triggers}], "dependencies": [{dependencies}]"#),
    );
    let file = with_section(bare(activate, deactivate), &blob(&manifest));
    named(&file, id)
}

fn needs(id: &str) -> String {
    format!(r#"{{"id": "{id}", "version": "^0.1", "optional": false}}"#)
}

/// A plugin `id` that requires `other`.
pub fn dependent(id: &str, other: &str) -> Vec<u8> {
    plugin(id, "", &needs(other))
}

/// The identifiers of the plugins that have started.
fn started(host: &PluginHost) -> Vec<&str> {
    let started = |plugin: &&crate::Plugin| matches!(plugin.state, State::Active(_));
    let plugins = host.plugins.iter().filter(started);
    plugins.map(|plugin| plugin.manifest.id.as_str()).collect()
}

const UPPER: &str = "example.upper";
const A: &str = "example.aaaaa";
const B: &str = "example.bbbbb";
const C: &str = "example.ccccc";
const RUST: &str = r#""on_language:rust""#;

#[test]
fn a_disabled_plugin_never_starts() {
    let mut host = host_with(&[sample()], |_| Mode::Disabled);
    host.start(&mut abc());
    host.trigger(Trigger::Command(RUN), &mut abc());
    assert_eq!(host.commands(), [] as [&Command; 0]);
    assert_eq!(
        host.run_command(RUN, &mut abc()),
        Err(PluginError::UnknownCommand(RUN.to_owned()))
    );
    assert_eq!((host.engines_created(), host.stores_created()), (0, 0));
    // The user disabled it, so there is nothing to report.
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn only_an_eager_plugin_starts_with_the_host() {
    let files = [plugin(A, RUST, ""), plugin(B, RUST, "")];
    let mut lazy = host(&files);
    lazy.start(&mut abc());
    assert_eq!((lazy.engines_created(), lazy.stores_created()), (0, 0));
    let eager = |id: &str| if id == B { Mode::Eager } else { Mode::Lazy };
    let mut host = host_with(&files, eager);
    // Not before the host starts.
    assert_eq!((host.engines_created(), host.stores_created()), (0, 0));
    host.start(&mut abc());
    assert_eq!(started(&host), [B]);
    host.start(&mut abc());
    assert_eq!((host.engines_created(), host.stores_created()), (1, 1));
}

#[test]
fn a_lazy_plugin_starts_once_on_its_own_trigger() {
    for (trigger, name) in [
        (Trigger::Command("x.run"), "on_command:x.run"),
        (Trigger::Language("rust"), "on_language:rust"),
        (Trigger::Extension("rs"), "on_extension:rs"),
        (Trigger::View("split"), "on_view:split"),
        (Trigger::Service("x.find"), "on_service:x.find"),
    ] {
        let others = [
            Trigger::Command("rust"),
            Trigger::Language("rs"),
            Trigger::Extension("rust"),
            Trigger::View("rust"),
            Trigger::Service("rust"),
        ];
        let mut host = host(&[plugin(A, &format!("{name:?}"), "")]);
        for other in others {
            host.trigger(other, &mut abc());
        }
        assert_eq!(host.stores_created(), 0, "{name}");
        host.trigger(trigger, &mut abc());
        assert_eq!(started(&host), [A], "{name}");
        host.trigger(trigger, &mut abc());
        assert_eq!(host.stores_created(), 1, "{name}");
    }
}

#[test]
fn a_command_is_listed_only_if_it_can_run() {
    let run = format!("{A}.run");
    // Its command is no trigger, so nothing would start it.
    let mut host = host(&[plugin(A, RUST, "")]);
    assert_eq!(host.commands(), [] as [&Command; 0]);
    assert_eq!(
        host.run_command(&run, &mut abc()),
        Err(PluginError::UnknownCommand(run.clone()))
    );
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(host.commands().len(), 1);
    let mut buffer = abc();
    assert_eq!(host.run_command(&run, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "xbc");
}

#[test]
fn a_required_plugin_starts_first_and_an_optional_one_does_not() {
    let optional = needs(C).replace("false", "true");
    let dependencies = format!("{}, {optional}", needs(B));
    let mut host = host(&[
        plugin(A, RUST, &dependencies),
        plugin(B, "", ""),
        plugin(C, "", ""),
    ]);
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(started(&host), [A, B]);
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn a_plugin_does_not_start_if_one_it_requires_fails() {
    let mut host = host(&[
        plugin(A, RUST, &needs(B)),
        plugin(B, "", &needs(C)),
        plugin_that(C, "", "", "(i32.const -19)", "(i32.const 0)"),
        // Nothing to do with them.
        plugin("example.other", RUST, ""),
    ]);
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(started(&host), ["example.other"]);
    let failed = PluginError::Failed {
        status: -19,
        message: String::new(),
    };
    let needs = |id: &str, reason: &PluginError| PluginError::Dependency {
        id: id.to_owned(),
        reason: Box::new(reason.clone()),
    };
    let without_c = needs(C, &failed);
    let without_b = needs(B, &without_c);
    let expected = [(C, failed), (B, without_c), (A, without_b)];
    let expected = expected.map(|(id, error)| Diagnostic {
        plugin: id.to_owned(),
        problem: Problem::Start(error),
    });
    assert_eq!(host.diagnostics(), expected);
    // C was tried once, not once for each plugin that needs it.
    assert_eq!(host.stores_created(), 2);
}

#[test]
fn a_blocked_plugin_loads_nothing_and_the_others_run() {
    let mut host = host_with(
        &[
            plugin(A, RUST, &needs("example.gone")),
            sample(),
            plugin(B, RUST, ""),
            plugin(B, RUST, ""),
        ],
        |id| if id == A { Mode::Eager } else { Mode::Lazy },
    );
    host.start(&mut abc());
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(host.stores_created(), 0);
    let problem = |plugin: &str, problem| Diagnostic {
        plugin: plugin.to_owned(),
        problem: Problem::Dependency(problem),
    };
    assert_eq!(
        host.diagnostics(),
        [
            problem(
                A,
                DependencyProblem::Required {
                    id: "example.gone".to_owned(),
                    reason: Unavailable::Missing,
                }
            ),
            problem(B, DependencyProblem::Duplicate),
            problem(B, DependencyProblem::Duplicate),
        ]
    );
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
}

#[test]
fn a_command_that_a_required_plugin_registered_first_is_taken() {
    // `example.upper.run` is an identifier of `example.upper` and also one
    // of `example`, so the plugin that starts second cannot register it.
    let id = r#""id": "example.upper","#;
    assert!(MANIFEST.contains(id));
    let dependencies = format!(r#""id": "example", "dependencies": [{}],"#, needs(UPPER));
    let manifest = MANIFEST.replace(id, &dependencies);
    let dependent = with_section(bare(ACTIVATE, "(i32.const 0)"), &blob(&manifest));
    let mut host = host(&[dependent, module(ACTIVATE, "(i32.const 0)")]);
    host.trigger(Trigger::Command(RUN), &mut abc());
    assert_eq!(started(&host), [UPPER]);
    match host.diagnostics() {
        [
            Diagnostic {
                plugin,
                problem: Problem::Start(PluginError::Failed { status, .. }),
            },
        ] => {
            assert_eq!(plugin, "example");
            assert_eq!(*status, Status::InvalidArgument.code());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_command_says_why_its_plugin_did_not_start() {
    // The manifest need not list the command (`contributes` is optional).
    let start = MANIFEST.find(",\n  \"contributes\"").unwrap_or_default();
    assert_ne!(start, 0);
    let manifest = format!("{}}}", &MANIFEST[..start]);
    let file = with_section(bare("(i32.const -19)", "(i32.const 0)"), &blob(&manifest));
    let mut host = host(&[file]);
    match host.run_command(RUN, &mut abc()) {
        Err(PluginError::Failed { status, .. }) => assert_eq!(status, -19),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_command_names_the_required_plugin_that_did_not_start() {
    // The command is also one that `example` could register, but it is not
    // the plugin that the command starts.
    let id = r#""id": "example.upper","#;
    let trigger = r#""on_command:example.upper.run""#;
    assert!(MANIFEST.contains(id) && MANIFEST.contains(trigger));
    let contributes = MANIFEST.find(",\n  \"contributes\"").unwrap_or_default();
    assert_ne!(contributes, 0);
    let required = format!("{}}}", &MANIFEST[..contributes])
        .replace(id, r#""id": "example","#)
        .replace(trigger, "");
    let required = with_section(bare("(i32.const -19)", "(i32.const 0)"), &blob(&required));
    let dependencies = format!(r#"{id} "dependencies": [{}],"#, needs("example"));
    let dependent = MANIFEST.replace(id, &dependencies);
    let dependent = with_section(bare(ACTIVATE, "(i32.const 0)"), &blob(&dependent));
    let mut host = host(&[dependent, required]);
    match host.run_command(RUN, &mut abc()) {
        Err(PluginError::Dependency { id, .. }) => assert_eq!(id, "example"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_plugin_is_deactivated_once_and_can_create_nothing_then() {
    let mut host = host(&[plugin_that(A, RUST, "", ACTIVATE, ACTIVATE)]);
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(host.commands().len(), 1);
    host.stop();
    host.stop();
    // `deactivate` returns the status of the same `register` as `activate`.
    let failed = PluginError::Failed {
        status: Status::InvalidArgument.code(),
        message: String::new(),
    };
    assert_eq!(
        host.diagnostics(),
        [Diagnostic {
            plugin: A.to_owned(),
            problem: Problem::Stop(failed),
        }]
    );
    assert_eq!(host.commands(), [] as [&Command; 0]);
    assert_eq!(started(&host), [""; 0]);
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(host.stores_created(), 1);
}

#[test]
fn a_plugin_that_has_not_started_is_not_deactivated() {
    let mut host = host(&[plugin_that(A, RUST, "", ACTIVATE, "unreachable")]);
    host.stop();
    assert_eq!(host.stores_created(), 0);
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn disabling_a_plugin_stops_the_ones_that_require_it_first() {
    let stop =
        |id, dependencies: &str| plugin_that(id, RUST, dependencies, ACTIVATE, "(i32.const -19)");
    let mut host = host(&[
        stop(A, &needs(B)),
        stop(B, &needs(C)),
        stop(C, ""),
        sample(),
    ]);
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(started(&host), [A, B, C]);
    host.disable("example.gone", &mut abc());
    assert_eq!(host.diagnostics(), []);
    host.disable(C, &mut abc());
    assert_eq!(started(&host), [""; 0]);
    let required = |id: &str, reason| {
        let id = id.to_owned();
        Problem::Dependency(DependencyProblem::Required { id, reason })
    };
    let stopped = || {
        Problem::Stop(PluginError::Failed {
            status: -19,
            message: String::new(),
        })
    };
    let expected = [
        (B, required(C, Unavailable::Disabled)),
        (A, required(B, Unavailable::Blocked)),
        // The order in which they stopped.
        (A, stopped()),
        (B, stopped()),
        (C, stopped()),
    ];
    let expected = expected.map(|(id, problem)| Diagnostic {
        plugin: id.to_owned(),
        problem,
    });
    assert_eq!(host.diagnostics(), expected);
    // All three have stopped, so nothing more is said about them.
    for id in [A, B, C] {
        host.disable(id, &mut abc());
    }
    assert_eq!(host.diagnostics().len(), 5);
    host.trigger(Trigger::Language("rust"), &mut abc());
    assert_eq!(host.stores_created(), 3);
    // The unrelated plugin still runs.
    assert_eq!(host.run_command(RUN, &mut abc()), Ok(()));
}

#[test]
fn disabling_a_plugin_says_nothing_about_dependents_that_have_stopped() {
    let mut host = host(&[
        plugin(A, "", &needs(B)),
        plugin(B, "", &needs(C)),
        plugin(C, "", ""),
    ]);
    host.disable(B, &mut abc());
    assert_eq!(host.diagnostics().len(), 1);
    host.disable(C, &mut abc());
    assert_eq!(host.diagnostics().len(), 1);
}
