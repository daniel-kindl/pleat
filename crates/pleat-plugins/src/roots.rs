//! The folders of the window that plugins can read (section 11.12).

use std::fs::File;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pleat_files::folder::Folder;
use pleat_kernel::Buffer;

use crate::{Handles, PluginHost};

/// The event that tells a plugin of other folders.
pub const CHANGED: &str = "pleat.workspace.changed";

/// A folder that the user opened in the window. One that only a provider of
/// workspaces named must not be here.
#[derive(Clone, Debug)]
pub struct Root {
    /// Where it is, as the user chose it.
    pub path: PathBuf,
    /// None if it was not there at the last look.
    pub folder: Option<Arc<Folder>>,
}

/// What a plugin shows to the user who asked for it.
#[derive(Debug)]
pub enum Showing {
    /// A file, in a tab.
    File(Opening),
    /// A range of the text of the active document.
    Range(Range<usize>),
}

/// A file of a [`Root`] that a plugin opened for the user.
#[derive(Debug)]
pub struct Opening {
    /// Where the file was then.
    pub path: PathBuf,
    /// The file itself, whatever is at the path by now.
    pub file: File,
    /// What to select in it.
    pub place: Option<TextPlace>,
}

/// A place in a text that can be another one than the plugin knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextPlace {
    /// Its line, from 0.
    pub line: usize,
    /// The byte in the line where it begins.
    pub column: usize,
    /// Its bytes.
    pub length: usize,
}

/// The folders as they are now, also for a call on another thread.
#[derive(Clone, Debug, Default)]
pub struct Roots(Arc<Mutex<Known>>);

#[derive(Debug, Default)]
struct Known {
    roots: Vec<Root>,
    given: Vec<Given>,
}

/// A handle that a plugin got.
#[derive(Debug)]
struct Given {
    handle: u64,
    plugin: usize,
    path: PathBuf,
}

impl Root {
    fn is_same(&self, other: &Self) -> bool {
        let is_same = match (&self.folder, &other.folder) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        is_same && self.path.as_os_str() == other.path.as_os_str()
    }
}

impl Roots {
    fn lock(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns whether something changed.
    pub fn set(&self, roots: Vec<Root>) -> bool {
        let mut known = self.lock();
        let old = &known.roots;
        if old.len() == roots.len() && old.iter().zip(&roots).all(|(a, b)| a.is_same(b)) {
            return false;
        }
        known.roots = roots;
        let Known { roots, given } = &mut *known;
        let is_there = |given: &Given| {
            let mut roots = roots.iter();
            roots.any(|root| root.path.as_os_str() == given.path.as_os_str())
        };
        given.retain(is_there);
        true
    }

    /// How many there are.
    pub fn count(&self) -> usize {
        self.lock().roots.len()
    }

    /// All of them, each with its handle for `plugin`.
    pub fn of(&self, plugin: usize, handles: &Handles) -> Vec<(u64, Root)> {
        let mut known = self.lock();
        let Known { roots, given } = &mut *known;
        let roots = roots.iter().map(|root| {
            let same = |given: &&Given| {
                given.plugin == plugin && given.path.as_os_str() == root.path.as_os_str()
            };
            let found = given.iter().find(same).map(|given| given.handle);
            let handle = found.unwrap_or_else(|| {
                let handle = handles.next();
                let path = root.path.clone();
                given.push(Given {
                    handle,
                    plugin,
                    path,
                });
                handle
            });
            (handle, root.clone())
        });
        roots.collect()
    }

    /// The folder that `plugin` knows by `handle`, if it is still one.
    pub fn find(&self, plugin: usize, handle: u64) -> Option<Root> {
        let known = self.lock();
        let mut given = known.given.iter();
        let given = given.find(|given| given.plugin == plugin && given.handle == handle)?;
        let mut roots = known.roots.iter();
        let root = roots.find(|root| root.path.as_os_str() == given.path.as_os_str());
        root.cloned()
    }

    /// The instance of `plugin` is gone, so no other one gets its handles.
    pub fn forget(&self, plugin: usize) {
        self.lock().given.retain(|given| given.plugin != plugin);
    }
}

impl PluginHost {
    /// What the last command or button shows, if it does, once.
    pub const fn take_showing(&mut self) -> Option<Showing> {
        self.showing.take()
    }

    /// Gives the plugins the folders that the user opened in the window, and
    /// tells those that asked for it if there are others now.
    pub fn set_roots(&mut self, roots: Vec<Root>, buffer: &mut Buffer) {
        if !self.roots.set(roots) {
            return;
        }
        for index in self.order.clone() {
            self.tell_of_roots(index);
        }
        self.begin();
        self.deliver_events(buffer);
    }

    /// Tells a plugin, if it asked for that and may know, that it can read other
    /// folders.
    pub(crate) fn tell_of_roots(&mut self, index: usize) {
        let plugin = &self.plugins[index];
        let active = plugin.active();
        let may_read = plugin.grants.contains("workspace.read");
        if may_read
            && active.is_some_and(|active| active.subscriptions.iter().any(|e| e == CHANGED))
        {
            self.jobs.notify(index, CHANGED, "{}");
        }
    }
}
