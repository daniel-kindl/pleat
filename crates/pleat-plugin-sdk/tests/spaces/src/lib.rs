//! A plugin for the smoke suite (plan increment 12n2): two providers of
//! workspaces. Each has a workspace whose folders stand in the setting `roots`,
//! one on each line, and the ones that the user saved since the plugin started. And
//! a panel on the left with more buttons than fit (13d). With the setting `ask`,
//! another one has an input line and a button for work without an end, and a text
//! transform adds a word (13e).

use pleat_plugin_sdk::{
    Action, Change, Error, FinishedJob, Host, Job, Node, Plugin, Render, Setting, Side, Status,
    TextPlace, Transform, View, Workspace, WorkspaceAction, WorkspaceAnswer, WorkspaceCall, plugin,
};

plugin!(Spaces, include_str!("../wasm.json"));

/// The workspace of the setting.
const TEAM: &str = "team";

/// How many buttons the panel has.
const KEYS: u16 = 60;

/// The panel with a line of text and its buttons.
fn keys(line: &str, numbers: impl Iterator<Item = u16>) -> Node {
    let buttons = numbers.map(|number| {
        let label = Node::row(vec![Node::text("Key"), Node::text(number.to_string())]);
        Node::button(number, vec![label])
    });
    Node::column([Node::text(line)].into_iter().chain(buttons).collect())
}

/// The panel with an input line and two buttons.
fn ask(answer: &str) -> Node {
    let go = Node::button(2, vec![Node::text("Go")]);
    let work = Node::button(3, vec![Node::text("Work")]);
    Node::column(vec![Node::text(answer), Node::input(1, "start"), go, work])
}

struct Spaces {
    /// The panel with the buttons.
    keys: u64,
    /// Its line of text and its last button.
    shown: (String, u16),
    /// The one with the input line.
    ask: Option<u64>,
    /// Its line of text.
    answer: String,
    /// Provider, title and roots of each. The place is the identifier.
    saved: Vec<(String, String, Vec<String>)>,
}

impl Plugin for Spaces {
    fn activate(host: &Host) -> Result<Self, Error> {
        host.register_workspace_provider("example.spaces.first", "First")?;
        host.register_workspace_provider("example.spaces.second", "Second")?;
        let view = View {
            title: "Keys",
            styles: &["text"],
            document_bound: false,
        };
        let keys = host.register_panel_at("example.spaces.keys", &view, Side::Left, Some("f2"))?;
        let has_line = host.setting("ask")? == Some(Setting::Bool(true));
        let ask = has_line.then(|| {
            let view = View {
                title: "Ask",
                ..view
            };
            host.register_panel_at("example.spaces.ask", &view, Side::Left, Some("f5"))
        });
        if has_line {
            host.register_transform("example.spaces.add", "Add a word")?;
        }
        Ok(Self {
            keys,
            shown: ("press one".to_owned(), KEYS),
            ask: ask.transpose()?,
            answer: "ask".to_owned(),
            saved: Vec::new(),
        })
    }

    fn render(&mut self, _: &Host, render: &Render) -> Result<Node, Error> {
        if self.ask == Some(render.surface) {
            return Ok(ask(&self.answer));
        }
        Ok(keys(&self.shown.0, 1..=self.shown.1))
    }

    fn transform(&mut self, _: &Host, transform: &Transform) -> Result<Vec<Change>, Error> {
        Ok(vec![Change {
            start: transform.start,
            end: transform.start,
            text: "word".to_owned(),
        }])
    }

    /// Says which one it was. After the last one, only the first ones are left. With
    /// a folder, the fourth opens a file in it at a place, and the fifth without one.
    fn action(&mut self, host: &Host, action: &Action) -> Result<(), Error> {
        if self.ask == Some(action.surface) {
            let text = action.texts.get(&1).map_or("", String::as_str);
            if action.action == 3 {
                host.spawn_job("example.spaces.work", "{}")?;
            }
            self.answer = format!("{:?} {}: {text}", action.kind, action.action);
            return host.update_surface(action.surface, None, &ask(&self.answer));
        }
        let place = TextPlace {
            line: 2,
            column: 4,
            length: 3,
        };
        if let (Some(root), 4 | 5) = (host.roots()?.first(), action.action) {
            let place = (action.action == 4).then_some(place);
            host.open_document(root.handle, "in/place.txt", place)?;
        }
        let has_document = action.document.is_some();
        let line = format!("pressed {} {has_document}", action.action);
        let last = if action.action == KEYS { 2 } else { KEYS };
        let tree = keys(&line, 1..=last);
        self.shown = (line, last);
        host.update_surface(self.keys, None, &tree)
    }

    fn job(&mut self, host: &Host, _: &Job) -> Result<String, Error> {
        for _ in 0..100_000 {
            if host.is_cancelled() {
                return Err(Error::new(Status::Cancelled, String::new()));
            }
        }
        Ok("{}".to_owned())
    }

    /// Another job follows, as in a long search, until the user stops it.
    fn job_finished(&mut self, host: &Host, job: &FinishedJob) -> Result<(), Error> {
        match self.ask {
            Some(panel) if job.is_stopped => {
                self.answer = "stopped".to_owned();
                host.update_surface(panel, None, &ask(&self.answer))
            }
            _ => host.spawn_job("example.spaces.work", "{}").map(drop),
        }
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
