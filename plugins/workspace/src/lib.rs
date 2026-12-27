//! The bundled plugin that keeps the workspaces of the user: named sets of
//! folders (spec R-016, plan increment 13c).
//!
//! Its storage has one key for each workspace, with the title and the folders as
//! a list of texts. So two windows that save different workspaces do not
//! disturb each other, and a workspace that is broken hides no other one.

use std::collections::{BTreeMap, BTreeSet};

use pleat_plugin_sdk::{
    Error, Host, Plugin, Status, Workspace, WorkspaceAction, WorkspaceAnswer, WorkspaceCall,
    json_of_texts, plugin, texts_of_json,
};

plugin!(Workspaces, include_str!("../plugin.json"));

/// What each key begins with. The rest is the identifier of the workspace, a
/// number.
const PREFIX: &str = "workspace.";

/// The most workspaces that Pleat takes in a list.
const MOST: usize = 4_096;

struct Workspaces;

impl Plugin for Workspaces {
    fn activate(host: &Host) -> Result<Self, Error> {
        host.register_workspace_provider("pleat.workspace.saved", "Pleat")?;
        Ok(Self)
    }

    fn workspace(&mut self, host: &Host, call: &WorkspaceCall) -> Result<WorkspaceAnswer, Error> {
        let stored = host.stored()?;
        match &call.action {
            WorkspaceAction::List => Ok(WorkspaceAnswer::List(list(&stored))),
            WorkspaceAction::Open { workspace } => {
                let (title, roots) = open(&stored, workspace)?;
                Ok(WorkspaceAnswer::Opened { title, roots })
            }
            WorkspaceAction::Save {
                workspace,
                title,
                roots,
            } => {
                let workspace = place(&stored, workspace.as_deref())?;
                let texts: Vec<_> = [title].into_iter().chain(roots).collect();
                let key = format!("{PREFIX}{workspace}");
                host.store(&[(&key, Some(&json_of_texts(&texts)))])?;
                Ok(WorkspaceAnswer::Saved { workspace })
            }
            _ => Err(Error::new(
                Status::Unsupported,
                "this plugin is too old for that".to_owned(),
            )),
        }
    }
}

/// The title and the folders of a workspace.
fn read(json: &str) -> Option<(String, Vec<String>)> {
    let mut texts = texts_of_json(json)?.into_iter();
    Some((texts.next()?, texts.collect()))
}

/// The number of the workspace that `key` has, if it is one that [`place`] gave.
/// One identifier that Pleat refuses would hide all workspaces.
fn number(key: &str) -> Option<u64> {
    let id = key.strip_prefix(PREFIX)?;
    let number = id.parse::<u64>().ok()?;
    (number.to_string() == id).then_some(number)
}

/// The workspaces by their title.
fn list(stored: &BTreeMap<String, String>) -> Vec<Workspace> {
    let workspaces = stored.iter().filter_map(|(key, json)| {
        let id = number(key)?.to_string();
        let (title, _) = read(json)?;
        Some(Workspace { id, title })
    });
    let mut workspaces: Vec<_> = workspaces.take(MOST).collect();
    workspaces.sort_by_cached_key(|workspace| workspace.title.to_lowercase());
    workspaces
}

fn open(stored: &BTreeMap<String, String>, id: &str) -> Result<(String, Vec<String>), Error> {
    let json = stored
        .get(&format!("{PREFIX}{id}"))
        .ok_or_else(no_workspace)?;
    read(json).ok_or_else(|| {
        let reason = "the stored workspace has no title and folders";
        Error::new(Status::Internal, reason.to_owned())
    })
}

/// The identifier under which a workspace is kept: its own, or for a new one a
/// number that none has.
fn place(stored: &BTreeMap<String, String>, id: Option<&str>) -> Result<String, Error> {
    let numbers: BTreeSet<_> = stored.keys().filter_map(|key| number(key)).collect();
    if let Some(id) = id {
        let mut ids = numbers.iter().map(u64::to_string);
        return ids.find(|known| known == id).ok_or_else(no_workspace);
    }
    if numbers.len() >= MOST {
        let reason = format!("there are {MOST} workspaces already");
        return Err(Error::new(Status::LimitExceeded, reason));
    }
    // After the last one, or where one is free if that has the highest number.
    let next = numbers.last().map_or(Some(1), |last| last.checked_add(1));
    let next = next.or_else(|| (1..=u64::MAX).find(|number| !numbers.contains(number)));
    next.map(|next| next.to_string()).ok_or_else(no_workspace)
}

fn no_workspace() -> Error {
    Error::new(Status::NotFound, "there is no such workspace".to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use pleat_plugin_sdk::{Status, json_of_texts};

    use super::{MOST, list, open, place};

    fn stored(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        let entries = entries.iter();
        entries
            .map(|(key, json)| ((*key).to_owned(), (*json).to_owned()))
            .collect()
    }

    #[test]
    fn workspaces_are_listed_by_title_without_the_broken_ones() {
        let stored = stored(&[
            ("workspace.1", r#"["b","/x"]"#),
            ("workspace.2", r#"["A"]"#),
            ("workspace.3", r#"{"title":"c"}"#),
            ("workspace.4", "[]"),
            ("other", r#"["d"]"#),
            // None of these is one that the plugin made.
            ("workspace.", r#"["e","/x"]"#),
            ("workspace.05", r#"["f","/x"]"#),
            ("workspace.x\0", r#"["g","/x"]"#),
        ]);
        let found = list(&stored);
        let found: Vec<_> = found.iter().map(|w| (&*w.id, &*w.title)).collect();
        assert_eq!(found, [("2", "A"), ("1", "b")]);
    }

    #[test]
    fn a_workspace_opens_as_it_was_kept() {
        let texts = ["a \"b\"", "/one", "/two\nlines"];
        let stored = stored(&[
            ("workspace.7", &json_of_texts(&texts)),
            ("workspace.8", "[]"),
        ]);
        let roots = texts[1..].iter().map(|root| (*root).to_owned()).collect();
        assert_eq!(open(&stored, "7"), Ok((texts[0].to_owned(), roots)));
        for (id, status) in [("8", Status::Internal), ("9", Status::NotFound)] {
            let found = open(&stored, id).map_err(|error| error.status());
            assert_eq!(found, Err(status));
        }
    }

    #[test]
    fn a_new_workspace_replaces_no_other_one() {
        let known = stored(&[("workspace.2", "[]"), ("workspace.10", r#"["a"]"#)]);
        assert_eq!(place(&known, None).as_deref(), Ok("11"));
        assert_eq!(place(&stored(&[]), None).as_deref(), Ok("1"));
        assert_eq!(place(&known, Some("10")).as_deref(), Ok("10"));
        let highest = |other| stored(&[("workspace.18446744073709551615", "[]"), (other, "[]")]);
        assert_eq!(place(&highest("workspace.1"), None).as_deref(), Ok("2"));
        assert_eq!(place(&highest("workspace.7"), None).as_deref(), Ok("1"));
        let missing = place(&known, Some("3")).map_err(|error| error.status());
        assert_eq!(missing, Err(Status::NotFound));
        let full = (0..MOST).map(|id| (format!("workspace.{id}"), "[\"a\"]".to_owned()));
        let full = place(&full.collect(), None).map_err(|error| error.status());
        assert_eq!(full, Err(Status::LimitExceeded));
    }
}
