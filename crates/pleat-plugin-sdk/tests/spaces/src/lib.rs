//! A plugin for the smoke suite (plan increment 12n2): two providers of
//! workspaces. Each has a workspace whose folders stand in the setting `roots`,
//! one on each line, and the ones that the user saved since the plugin started.

use pleat_plugin_sdk::{
    Error, Host, Plugin, Setting, Status, Workspace, WorkspaceAction, WorkspaceAnswer,
    WorkspaceCall, plugin,
};

plugin!(Spaces, include_str!("../wasm.json"));

/// The workspace of the setting.
const TEAM: &str = "team";

#[derive(Default)]
struct Spaces {
    /// Provider, title and roots of each. The place is the identifier.
    saved: Vec<(String, String, Vec<String>)>,
}

impl Plugin for Spaces {
    fn activate(host: &Host) -> Result<Self, Error> {
        host.register_workspace_provider("example.spaces.first", "First")?;
        host.register_workspace_provider("example.spaces.second", "Second")?;
        Ok(Self::default())
    }

    fn workspace(&mut self, host: &Host, call: &WorkspaceCall) -> Result<WorkspaceAnswer, Error> {
        let missing = || Error::new(Status::NotFound, "no such workspace".to_owned());
        let place = |id: &str| id.parse::<usize>().map_err(|_| missing());
        match &call.action {
            WorkspaceAction::List => {
                let team = Workspace {
                    id: TEAM.to_owned(),
                    title: "Team".to_owned(),
                };
                let saved = self.saved.iter().enumerate();
                let saved = saved.filter(|(_, (provider, ..))| *provider == call.provider);
                let saved = saved.map(|(place, (_, title, _))| Workspace {
                    id: place.to_string(),
                    title: title.clone(),
                });
                Ok(WorkspaceAnswer::List(
                    [team].into_iter().chain(saved).collect(),
                ))
            }
            WorkspaceAction::Open { workspace } if workspace == TEAM => {
                let Some(Setting::Text(roots)) = host.setting("roots")? else {
                    return Err(missing());
                };
                Ok(WorkspaceAnswer::Opened {
                    title: "Team".to_owned(),
                    roots: roots.lines().map(str::to_owned).collect(),
                })
            }
            WorkspaceAction::Open { workspace } => {
                let saved = self.saved.get(place(workspace)?).ok_or_else(missing)?;
                Ok(WorkspaceAnswer::Opened {
                    title: saved.1.clone(),
                    roots: saved.2.clone(),
                })
            }
            WorkspaceAction::Save {
                workspace,
                title,
                roots,
            } => {
                let saved = (call.provider.clone(), title.clone(), roots.clone());
                let place = match workspace {
                    Some(id) => {
                        let place = place(id)?;
                        *self.saved.get_mut(place).ok_or_else(missing)? = saved;
                        place
                    }
                    None => {
                        self.saved.push(saved);
                        self.saved.len() - 1
                    }
                };
                Ok(WorkspaceAnswer::Saved {
                    workspace: place.to_string(),
                })
            }
            _ => Err(missing()),
        }
    }
}
