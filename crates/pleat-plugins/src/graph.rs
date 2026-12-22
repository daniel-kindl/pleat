//! Which plugins may start and in what order, from their manifests alone
//! (R-019). Runs no plugin code.

use std::fmt;

use crate::manifest::Manifest;

/// Why a dependency cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// No accepted plugin has its identifier.
    Missing,
    /// Several plugins have its identifier, so none of them loads.
    Duplicate,
    /// Configuration disables it.
    Disabled,
    /// Its file is not trusted (R-025).
    Untrusted,
    /// It failed too often (R-022).
    Quarantined,
    /// Its version is not one that the manifest asks for.
    Version {
        /// What the manifest asks for.
        needed: String,
        /// What is installed.
        found: String,
    },
    /// It may not start itself, because of its own dependencies.
    Blocked,
}

impl fmt::Display for Unavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => formatter.write_str("is not installed"),
            Self::Duplicate => formatter.write_str("is installed more than once"),
            Self::Disabled => formatter.write_str("is disabled"),
            Self::Untrusted => formatter.write_str("is not trusted"),
            Self::Quarantined => formatter.write_str("is disabled because it failed repeatedly"),
            Self::Version { needed, found } => {
                write!(formatter, "has version {found}, but {needed} is needed")
            }
            Self::Blocked => formatter.write_str("cannot start itself"),
        }
    }
}

/// What is wrong with the dependencies of one plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DependencyProblem {
    /// Another plugin has the same identifier. The plugin does not load.
    Duplicate,
    /// It cannot have a plugin that it requires. The plugin does not load.
    Required {
        /// The other plugin.
        id: String,
        /// Why it cannot be used.
        reason: Unavailable,
    },
    /// These plugins, itself included, require each other in a circle. None
    /// of them loads.
    Cycle(Vec<String>),
    /// It has to do without a plugin that it can use.
    Optional {
        /// The other plugin.
        id: String,
        /// Why it cannot be used.
        reason: Unavailable,
    },
    /// The optional dependency on this plugin is part of a circle, so it
    /// does not count.
    OptionalCycle(String),
}

impl fmt::Display for DependencyProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate => {
                formatter.write_str("the plugin does not load: another one has the same identifier")
            }
            Self::Required { id, reason } => write!(
                formatter,
                "the plugin does not load: it requires {id}, which {reason}"
            ),
            Self::Cycle(ids) => write!(
                formatter,
                "the plugin does not load: these plugins require each other: {}",
                ids.join(", ")
            ),
            Self::Optional { id, reason } => {
                write!(formatter, "the plugin runs without {id}, which {reason}")
            }
            Self::OptionalCycle(id) => write!(
                formatter,
                "the optional dependency on {id} is part of a circle and does not count"
            ),
        }
    }
}

/// The plugins that may start.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Graph {
    /// Every plugin that may start, each after the ones it depends on.
    pub order: Vec<usize>,
    /// For each plugin, the ones that it requires directly. Empty for a
    /// plugin that may not start.
    pub requires: Vec<Vec<usize>>,
    /// What is wrong, with the plugin that has the problem.
    pub problems: Vec<(usize, DependencyProblem)>,
}

/// A plugin and why it may not start, apart from its dependencies.
pub type Node<'a> = (&'a Manifest, Option<Unavailable>);

/// An edge to a plugin that is there and has a version that will do.
struct Edge {
    to: usize,
    optional: bool,
}

/// Resolves the dependencies of `plugins`, each with why it may not start
/// whatever its dependencies are, if there is a reason.
pub fn resolve(plugins: &[Node<'_>]) -> Graph {
    let mut problems = Vec::new();
    let mut may_start: Vec<bool> = plugins.iter().map(|(_, out)| out.is_none()).collect();
    for (index, (manifest, _)) in plugins.iter().enumerate() {
        if named(plugins, &manifest.id).len() > 1 {
            may_start[index] = false;
            problems.push((index, DependencyProblem::Duplicate));
        }
    }

    let mut edges = connect(plugins, &mut may_start, &mut problems);

    // Circles of required dependencies.
    let reached: Vec<Vec<bool>> = (0..plugins.len())
        .map(|from| reach(&edges, from, |edge| !edge.optional))
        .collect();
    for index in 0..plugins.len() {
        if reached[index][index] {
            may_start[index] = false;
            let circle = (0..plugins.len())
                .filter(|&other| reached[index][other] && reached[other][index])
                .map(|other| plugins[other].0.id.clone())
                .collect();
            problems.push((index, DependencyProblem::Cycle(circle)));
        }
    }

    // A plugin that requires a blocked one is blocked too. One that is
    // blocked already has its reason.
    loop {
        let next = (0..plugins.len()).find_map(|index| {
            let blocked = |edge: &&Edge| !edge.optional && !may_start[edge.to];
            let edge = edges[index].iter().find(blocked);
            edge.filter(|_| may_start[index])
                .map(|edge| (index, edge.to))
        });
        let Some((index, to)) = next else { break };
        may_start[index] = false;
        let id = plugins[to].0.id.clone();
        problems.push((index, unavailable(false, id, Unavailable::Blocked)));
    }

    // A blocked plugin does not run without an optional one: it does not run.
    problems.retain(|(index, problem)| {
        may_start[*index] || !matches!(problem, DependencyProblem::Optional { .. })
    });

    // Only plugins that may start are left, so every required edge is good.
    for (index, usable) in edges.iter_mut().enumerate() {
        if !may_start[index] {
            usable.clear();
        }
        usable.retain(|edge| {
            if !may_start[edge.to] {
                let id = plugins[edge.to].0.id.clone();
                problems.push((index, unavailable(true, id, Unavailable::Blocked)));
            }
            may_start[edge.to]
        });
    }
    let reached: Vec<Vec<bool>> = (0..plugins.len())
        .map(|from| reach(&edges, from, |_| true))
        .collect();
    for (index, usable) in edges.iter_mut().enumerate() {
        usable.retain(|edge| {
            let circle = edge.optional && (edge.to == index || reached[edge.to][index]);
            if circle {
                let id = plugins[edge.to].0.id.clone();
                problems.push((index, DependencyProblem::OptionalCycle(id)));
            }
            !circle
        });
    }

    let requires = edges
        .iter()
        .map(|usable| {
            let required = usable.iter().filter(|edge| !edge.optional);
            required.map(|edge| edge.to).collect()
        })
        .collect();
    problems.sort_by_key(|&(index, _)| index);
    Graph {
        order: in_order(&edges, &may_start),
        requires,
        problems,
    }
}

/// The plugins with the identifier `id`.
fn named(plugins: &[Node<'_>], id: &str) -> Vec<usize> {
    let all = plugins.iter().enumerate();
    all.filter(|(_, (manifest, _))| manifest.id == id)
        .map(|(index, _)| index)
        .collect()
}

/// The edges that could be used, of the plugins that may start. A plugin
/// with another required dependency may not start.
fn connect(
    plugins: &[Node<'_>],
    may_start: &mut [bool],
    problems: &mut Vec<(usize, DependencyProblem)>,
) -> Vec<Vec<Edge>> {
    let mut edges = Vec::new();
    for (index, (manifest, _)) in plugins.iter().enumerate() {
        let mut usable = Vec::new();
        let dependencies = if may_start[index] {
            manifest.dependencies.as_slice()
        } else {
            &[]
        };
        for dependency in dependencies {
            let optional = dependency.optional;
            let reason = match named(plugins, &dependency.id)[..] {
                [] => Unavailable::Missing,
                [to] if let Some(reason) = &plugins[to].1 => reason.clone(),
                [to] if dependency.version.matches(&plugins[to].0.version) => {
                    usable.push(Edge { to, optional });
                    continue;
                }
                [to] => Unavailable::Version {
                    needed: dependency.version.to_string(),
                    found: plugins[to].0.version.to_string(),
                },
                _ => Unavailable::Duplicate,
            };
            may_start[index] &= optional;
            problems.push((index, unavailable(optional, dependency.id.clone(), reason)));
        }
        edges.push(usable);
    }
    edges
}

/// The plugins that may start, each after the ones its edges lead to. The
/// edges have no circle, so each round finds a plugin.
fn in_order(edges: &[Vec<Edge>], may_start: &[bool]) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::new();
    while let Some(next) = (0..edges.len()).find(|index| {
        let placed = |edge: &Edge| order.contains(&edge.to);
        may_start[*index] && !order.contains(index) && edges[*index].iter().all(placed)
    }) {
        order.push(next);
    }
    order
}

const fn unavailable(optional: bool, id: String, reason: Unavailable) -> DependencyProblem {
    if optional {
        DependencyProblem::Optional { id, reason }
    } else {
        DependencyProblem::Required { id, reason }
    }
}

/// The plugins that one or more edges lead to from `from`.
fn reach(edges: &[Vec<Edge>], from: usize, follow: impl Fn(&Edge) -> bool) -> Vec<bool> {
    let mut reached = vec![false; edges.len()];
    let mut left = vec![from];
    while let Some(at) = left.pop() {
        for edge in edges[at].iter().filter(|edge| follow(edge)) {
            if !reached[edge.to] {
                reached[edge.to] = true;
                left.push(edge.to);
            }
        }
    }
    reached
}

#[cfg(test)]
mod tests;
