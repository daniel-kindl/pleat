//! The bundled plugin that shows the files of the folders that the user opened
//! (spec R-028, plan increment 13d).
//!
//! A press of a folder only says that it is open. A job reads it and draws the
//! panel, because a folder can be large or on a slow drive, and a press has little
//! fuel. Pleat stops the job when the user presses again, and then another one
//! does the rest. With "Stop", the user ends it for good.

mod files;

use files::{Files, Item, Place};
use pleat_plugin_sdk::{
    Action, Error, Event, FinishedJob, Host, Job, Node, Plugin, Render, Side, Status, View, plugin,
};
use pleat_strings::file_explorer as strings;

plugin!(Explorer, include_str!("../plugin.json"));

/// The event that says that there are other folders.
const CHANGED: &str = "pleat.workspace.changed";

struct Explorer {
    /// The panel.
    panel: u64,
    files: Files,
    /// The job that reads and draws, until it has ended.
    job: Option<u64>,
    /// Something changed while that job ran, so another one has to draw it.
    again: bool,
}

impl Explorer {
    /// Reads the open folders that wait for it, and draws the panel.
    fn show(&mut self, host: &Host) -> Result<(), Error> {
        if self.job.is_none() {
            self.job = Some(host.spawn_job("pleat.file-explorer.show", "{}")?);
        } else {
            self.again = true;
        }
        Ok(())
    }
}

/// The entries of the folder at `place`.
fn read(host: &Host, place: &Place, files: &mut Files) -> Result<(), Error> {
    let mut entries = Vec::new();
    loop {
        let after = entries
            .last()
            .map(|entry: &pleat_plugin_sdk::Entry| &*entry.name);
        let listing = host.read_folder(place.root, &place.path, after)?;
        entries.extend(listing.entries);
        if !listing.more || entries.len() >= files::MOST_READ {
            files.set(place, entries, listing.skipped, listing.more);
            return Ok(());
        }
    }
}

impl Plugin for Explorer {
    fn activate(host: &Host) -> Result<Self, Error> {
        let view = View {
            title: strings::TITLE,
            styles: &files::STYLES,
            document_bound: false,
        };
        let id = "pleat.file-explorer.files";
        let panel = host.register_panel_at(id, &view, Side::Left, Some("ctrl+shift+e"))?;
        host.subscribe(CHANGED)?;
        Ok(Self {
            panel,
            files: Files::default(),
            job: None,
            again: false,
        })
    }

    fn render(&mut self, host: &Host, _: &Render) -> Result<Node, Error> {
        self.files.set_roots(host.roots()?);
        Ok(self.files.draw())
    }

    fn action(&mut self, host: &Host, action: &Action) -> Result<(), Error> {
        match self.files.item(action.action) {
            Some(Item::File(place)) => host.open_document(place.root, &place.path, None),
            Some(Item::Folder(place)) => {
                self.files.toggle(place);
                self.show(host)
            }
            None => Ok(()),
        }
    }

    fn event(&mut self, host: &Host, event: &Event) -> Result<(), Error> {
        if event.name != CHANGED {
            return Ok(());
        }
        self.files.set_roots(host.roots()?);
        self.files.read_again();
        self.show(host)
    }

    fn job(&mut self, host: &Host, _: &Job) -> Result<String, Error> {
        // What changed before now is in this drawing.
        self.again = false;
        for place in self.files.waiting() {
            match read(host, &place, &mut self.files) {
                Ok(()) => {}
                Err(error) if error.status() == Status::Cancelled => return Err(error),
                Err(error) => self.files.set_problem(&place, &error.to_string()),
            }
        }
        host.update_surface(self.panel, None, &self.files.draw())?;
        Ok("{}".to_owned())
    }

    fn job_finished(&mut self, host: &Host, job: &FinishedJob) -> Result<(), Error> {
        if self.job == Some(job.job) {
            self.job = None;
            let again = std::mem::take(&mut self.again);
            let is_cancelled = job.result == Err(Status::Cancelled);
            if is_cancelled && job.is_stopped {
                self.files.stop();
            }
            if is_cancelled || again {
                return self.show(host);
            }
        }
        Ok(())
    }
}
