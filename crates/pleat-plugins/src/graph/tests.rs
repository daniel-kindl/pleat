use semver::{Version, VersionReq};

use super::{DependencyProblem, Graph, Unavailable, resolve};
use crate::{Dependency, Manifest};

/// A plugin `id` of version 1.0.0. Each dependency is an identifier, with a
/// `?` at its end if it is optional and `@<range>` after it for a range.
fn plugin(id: &str, dependencies: &[&str]) -> Manifest {
    let dependency = |text: &&str| {
        let (name, range) = text.split_once('@').unwrap_or((text, "^1"));
        Dependency {
            id: name.trim_end_matches('?').to_owned(),
            version: VersionReq::parse(range).unwrap_or_else(|error| panic!("{error}")),
            optional: name.ends_with('?'),
        }
    };
    Manifest {
        id: id.to_owned(),
        name: id.to_owned(),
        version: Version::new(1, 0, 0),
        kind: crate::Kind::Wasm,
        capabilities: Vec::new(),
        activation: Vec::new(),
        dependencies: dependencies.iter().map(dependency).collect(),
        commands: Vec::new(),
        services: Vec::new(),
    }
}

/// Resolves `plugins`; an identifier with a `!` before it is disabled.
/// Returns the identifiers in order and the problems with theirs.
fn resolved(plugins: &[(&str, &[&str])]) -> (Vec<String>, Vec<(String, DependencyProblem)>) {
    let manifests: Vec<_> = plugins
        .iter()
        .map(|(id, dependencies)| {
            let manifest = plugin(id.trim_start_matches('!'), dependencies);
            (
                manifest,
                id.starts_with('!').then_some(Unavailable::Disabled),
            )
        })
        .collect();
    let input: Vec<_> = manifests.iter().map(|(m, out)| (m, out.clone())).collect();
    let Graph {
        order, problems, ..
    } = resolve(&input);
    let id = |index: usize| manifests[index].0.id.clone();
    (
        order.into_iter().map(id).collect(),
        problems
            .into_iter()
            .map(|(index, problem)| (id(index), problem))
            .collect(),
    )
}

fn required(id: &str, reason: Unavailable) -> DependencyProblem {
    let id = id.to_owned();
    DependencyProblem::Required { id, reason }
}

fn optional(id: &str, reason: Unavailable) -> DependencyProblem {
    let id = id.to_owned();
    DependencyProblem::Optional { id, reason }
}

fn cycle(ids: &[&str]) -> DependencyProblem {
    DependencyProblem::Cycle(ids.iter().map(|&id| id.to_owned()).collect())
}

/// Checks the order and the problems of `plugins` and an unrelated plugin,
/// which must stay usable.
#[track_caller]
fn check(plugins: &[(&str, &[&str])], order: &[&str], problems: &[(&str, DependencyProblem)]) {
    let mut all = plugins.to_vec();
    all.push(("other", &[]));
    let (found, reported) = resolved(&all);
    let mut order = order.to_vec();
    order.push("other");
    let mut sorted = found.clone();
    sorted.sort_by_key(|id| id == "other");
    assert_eq!(sorted, order);
    let reported: Vec<_> = reported
        .iter()
        .map(|(id, problem)| (id.as_str(), problem.clone()))
        .collect();
    assert_eq!(reported, problems);
}

#[test]
fn a_dependency_comes_before_its_dependents() {
    check(
        &[("c", &["b", "a?"]), ("b", &["a"]), ("a", &[])],
        &["a", "b", "c"],
        &[],
    );
    check(
        &[
            ("top", &["left", "right?"]),
            ("left", &["base"]),
            ("right", &["base"]),
            ("base", &[]),
        ],
        &["base", "left", "right", "top"],
        &[],
    );
}

#[test]
fn plugins_with_one_identifier_block_each_other() {
    // Also when both are disabled: the user must see why neither could load.
    for id in ["a", "!a"] {
        check(
            &[(id, &[]), (id, &[]), ("needs", &["a"]), ("uses", &["a?"])],
            &["uses"],
            &[
                ("a", DependencyProblem::Duplicate),
                ("a", DependencyProblem::Duplicate),
                ("needs", required("a", Unavailable::Duplicate)),
                ("uses", optional("a", Unavailable::Duplicate)),
            ],
        );
    }
}

#[test]
fn a_dependency_that_is_not_there_blocks_only_who_requires_it() {
    check(
        &[("needs", &["a"]), ("uses", &["a?"])],
        &["uses"],
        &[
            ("needs", required("a", Unavailable::Missing)),
            ("uses", optional("a", Unavailable::Missing)),
        ],
    );
    check(
        &[("!a", &[]), ("needs", &["a"]), ("uses", &["a?"])],
        &["uses"],
        &[
            ("needs", required("a", Unavailable::Disabled)),
            ("uses", optional("a", Unavailable::Disabled)),
        ],
    );
    let other = || Unavailable::Version {
        needed: ">=1.0.1, <3".to_owned(),
        found: "1.0.0".to_owned(),
    };
    check(
        &[
            ("a", &[]),
            ("needs", &["a@>=1.0.1, <3"]),
            ("uses", &["a?@>=1.0.1, <3"]),
        ],
        &["a", "uses"],
        &[
            ("needs", required("a", other())),
            ("uses", optional("a", other())),
        ],
    );
}

#[test]
fn a_blocked_plugin_blocks_who_requires_it() {
    check(
        &[
            ("third", &["second"]),
            ("second", &["first"]),
            ("first", &["gone"]),
            ("uses", &["second?"]),
        ],
        &["uses"],
        &[
            ("third", required("second", Unavailable::Blocked)),
            ("second", required("first", Unavailable::Blocked)),
            ("first", required("gone", Unavailable::Missing)),
            ("uses", optional("second", Unavailable::Blocked)),
        ],
    );
}

#[test]
fn a_blocked_plugin_does_not_run_without_an_optional_one() {
    for optional in ["gone?", "a?", "blocked?"] {
        check(
            &[("a", &["needed", optional]), ("blocked", &["needed"])],
            &[],
            &[
                ("a", required("needed", Unavailable::Missing)),
                ("blocked", required("needed", Unavailable::Missing)),
            ],
        );
    }
    check(&[("a", &["a", "gone?"])], &[], &[("a", cycle(&["a"]))]);
}

#[test]
fn a_required_cycle_blocks_every_plugin_in_it() {
    check(&[("a", &["a"])], &[], &[("a", cycle(&["a"]))]);
    check(
        &[
            ("a", &["b"]),
            ("b", &["c"]),
            ("c", &["a"]),
            // Not in the cycle, before it and after it.
            ("needs", &["b"]),
            ("base", &[]),
        ],
        &["base"],
        &[
            ("a", cycle(&["a", "b", "c"])),
            ("b", cycle(&["a", "b", "c"])),
            ("c", cycle(&["a", "b", "c"])),
            ("needs", required("b", Unavailable::Blocked)),
        ],
    );
}

#[test]
fn an_optional_edge_in_a_cycle_does_not_count() {
    let ignored = |id: &str| DependencyProblem::OptionalCycle(id.to_owned());
    check(&[("a", &["a?"])], &["a"], &[("a", ignored("a"))]);
    check(
        &[("a", &["b?"]), ("b", &["a"])],
        &["a", "b"],
        &[("a", ignored("b"))],
    );
    check(
        &[("a", &["b?"]), ("b", &["a?"])],
        &["a", "b"],
        &[("a", ignored("b")), ("b", ignored("a"))],
    );
    // An optional edge out of a cycle still counts for the order.
    check(
        &[("a", &["b?", "c?"]), ("b", &["a"]), ("c", &[])],
        &["c", "a", "b"],
        &[("a", ignored("b"))],
    );
    // A disabled plugin is in no cycle.
    check(
        &[("a", &["b?"]), ("!b", &["a"])],
        &["a"],
        &[("a", optional("b", Unavailable::Disabled))],
    );
}

#[test]
fn a_problem_names_the_plugins_and_the_reason() {
    for (problem, text) in [
        (
            required("a.b", Unavailable::Missing),
            "the plugin does not load: it requires a.b, which is not installed",
        ),
        (
            optional("a.b", Unavailable::Disabled),
            "the plugin runs without a.b, which is disabled",
        ),
        (
            cycle(&["a", "b"]),
            "the plugin does not load: these plugins require each other: a, b",
        ),
    ] {
        assert_eq!(problem.to_string(), text);
    }
}
