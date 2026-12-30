//! The names that the parts of a document define, and the value of each one: that of the
//! first part that defines it. A change costs only the names that it touches.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use super::PART_SIZE;

/// What the value of a name counts: also the room in the list of its part and in
/// [`Values`].
pub const fn size_of_value(name: &str, value: &str) -> usize {
    name.len() + value.len() + 3 * PART_SIZE
}

/// How many things are freed at once where they are.
const MOST_FREED: usize = 4_096;

/// Frees something that has `count` things in it. Many would take longer than a frame, so
/// another thread frees them.
pub fn free<T: Send + 'static>(count: usize, all: T) {
    if count > MOST_FREED {
        // Without a thread, it is freed here.
        drop(thread::Builder::new().spawn(move || drop(all)));
    }
}

/// Where a part is among the others: its chunk, and its place in the chunk. An edit gives new
/// ones to the parts of the chunks that it cuts anew, and a number to each chunk. The order of
/// the parts stays the same, so the [`Values`] stay sorted. One thread uses it, and another one
/// can [`free`] it.
#[derive(Debug, Default)]
pub struct Place {
    chunk: Mutex<Arc<AtomicUsize>>,
    part: AtomicUsize,
}

impl Place {
    pub fn set(&self, chunk: &Arc<AtomicUsize>, part: usize) {
        *self.chunk.lock().unwrap_or_else(PoisonError::into_inner) = Arc::clone(chunk);
        self.part.store(part, Relaxed);
    }

    fn numbers(&self) -> (usize, usize) {
        let chunk = self.chunk.lock().unwrap_or_else(PoisonError::into_inner);
        (chunk.load(Relaxed), self.part.load(Relaxed))
    }
}

impl Ord for Place {
    fn cmp(&self, other: &Self) -> Ordering {
        self.numbers().cmp(&other.numbers())
    }
}

impl PartialOrd for Place {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Place {}

/// The names that a part defines.
#[derive(Debug, Default)]
pub struct Defined {
    /// None if it defines nothing.
    pub place: Option<Arc<Place>>,
    pub names: Vec<(Arc<str>, Arc<str>)>,
}

/// A definition: its name, the place of its part, and its number in the part. No place is
/// before all others.
type Definition = (Arc<str>, Option<Arc<Place>>, usize);

#[derive(Debug, Default)]
pub struct Values {
    /// The first definition of a name is the one that counts.
    all: BTreeMap<Definition, Arc<str>>,
    /// What they count, and what they counted when the first of the old values came.
    size: usize,
    kept: usize,
    /// The names that have another value now, or none, with the one that still counts.
    old: HashMap<Arc<str>, Arc<str>>,
    old_size: usize,
    /// Counts the changes of the values that count.
    pub version: u64,
    /// How many definitions the changes looked at.
    #[cfg(test)]
    pub visits: std::cell::Cell<usize>,
}

impl Values {
    pub fn add(&mut self, defined: &Defined) {
        for (index, (name, value)) in defined.names.iter().enumerate() {
            let before = self.first(name);
            let key = (Arc::clone(name), defined.place.clone(), index);
            self.all.insert(key, Arc::clone(value));
            self.size += size_of_value(name, value);
            self.changed(name, before);
        }
    }

    pub fn remove(&mut self, defined: &Defined) {
        for (index, (name, value)) in defined.names.iter().enumerate() {
            let before = self.first(name);
            let key = (Arc::clone(name), defined.place.clone(), index);
            self.all.remove(&key);
            self.size -= size_of_value(name, value);
            self.changed(name, before);
        }
    }

    /// The value that the definitions as they are now give to a name.
    fn first(&self, name: &Arc<str>) -> Option<Arc<str>> {
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
        let mut from = self.all.range((Arc::clone(name), None, 0)..);
        let ((own, ..), value) = from.next()?;
        (own == name).then(|| Arc::clone(value))
    }

    /// A definition of `name` came or went. Its value was `before`, and it stays for now.
    fn changed(&mut self, name: &Arc<str>, before: Option<Arc<str>>) {
        let old = self.old.remove(name);
        if let Some(old) = &old {
            self.old_size -= size_of_value(name, old);
        }
        let Some(own) = old.or(before) else {
            // A name that is new has a value at once.
            self.version += 1;
            return;
        };
        if self.first(name).as_ref() != Some(&own) {
            if self.old.is_empty() {
                self.kept = self.size;
            }
            self.old_size += size_of_value(name, &own);
            self.old.insert(Arc::clone(name), own);
        }
    }

    /// The value of a name that counts.
    pub fn get(&self, name: &str) -> Option<Arc<str>> {
        let old = self.old.get(name).cloned();
        old.or_else(|| self.first(&name.into()))
    }

    pub fn has_old(&self) -> bool {
        !self.old.is_empty()
    }

    /// Whether the old values take more room than all had, and `room`.
    pub const fn is_full(&self, room: usize) -> bool {
        self.old_size > self.kept + room
    }

    /// What the old values count.
    pub const fn old_size(&self) -> usize {
        self.old_size
    }

    /// The definitions as they are now count.
    pub fn forget_old(&mut self) {
        let old = std::mem::take(&mut self.old);
        free(old.len(), old);
        self.old_size = 0;
        self.version += 1;
    }

    /// How many values it keeps.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.all.len() + self.old.len()
    }
}
