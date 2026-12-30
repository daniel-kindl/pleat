//! The names that the parts of a document define, and the value of each one: that of the
//! first part that defines it. A change costs only the names that it touches.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::iter::Peekable;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::thread;

use super::PART_SIZE;

/// What the value of a name counts: also the room in the list of its part and in
/// [`Values`].
pub const fn size_of_value(name: &str, value: &str) -> usize {
    name.len() + value.len() + 3 * PART_SIZE
}

/// How many things are freed at once where they are.
pub const MOST_FREED: usize = 4_096;

/// The number of a chunk that is gone, whose parts still have to leave the [`Values`].
pub const GONE: usize = usize::MAX;

/// How many large things can wait for the worker: what one answer takes away.
pub const MOST_WAITING: usize = 4;

/// A thread that frees large things, one after the other.
pub struct Worker(SyncSender<Box<dyn Send>>);

impl Worker {
    pub fn new() -> Self {
        let (sender, things) = sync_channel(MOST_WAITING);
        // Without a thread, nobody receives, so all is freed where it is.
        drop(thread::Builder::new().spawn(move || things.into_iter().for_each(drop)));
        Self(sender)
    }

    /// Frees something on the thread, or here if too much waits for it.
    pub fn free(&self, all: Box<dyn Send>) {
        drop(self.0.try_send(all));
    }
}

/// Frees something that has `count` things in it. Many would take longer than a frame, so
/// a [`Worker`] frees them.
pub fn free<T: Send + 'static>(count: usize, all: T) {
    static WORKER: LazyLock<Worker> = LazyLock::new(Worker::new);
    if count > MOST_FREED {
        WORKER.free(Box::new(all));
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

    fn is_gone(&self) -> bool {
        self.numbers().0 == GONE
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

/// Definitions in their order, with their values.
#[derive(Debug, Default)]
struct Definitions(BTreeMap<Definition, Arc<str>>);

impl Definitions {
    fn names(&self) -> impl Iterator<Item = &Arc<str>> {
        self.0.keys().map(|(name, ..)| name)
    }

    /// The value that the first definition of a name has.
    fn first(&self, name: &Arc<str>) -> Option<Arc<str>> {
        let mut from = self.0.range((Arc::clone(name), None, 0)..);
        let ((own, ..), value) = from.next()?;
        (own == name).then(|| Arc::clone(value))
    }
}

/// Whether `names` has a name. They are in their order, and so are the questions.
fn has_name<'a>(names: &mut Peekable<impl Iterator<Item = &'a Arc<str>>>, name: &Arc<str>) -> bool {
    while names.next_if(|own| *own < name).is_some() {}
    names.peek() == Some(&name)
}

#[derive(Debug, Default)]
pub struct Values {
    /// The first definition of a name is the one that counts.
    all: Definitions,
    /// What they count, and what they counted when the first of the old values came, or what
    /// the old values counted when many came at once.
    size: usize,
    kept: usize,
    /// The names that have another value now, or none, with the one that still counts.
    /// A hash map would take longer than a frame to grow.
    old: BTreeMap<Arc<str>, Arc<str>>,
    /// All definitions before many of them went at once. For the names that are not in `old`,
    /// they still count. Some places in it are gone, so it is only read, by the name.
    old_all: Option<Definitions>,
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
            self.all.0.insert(key, Arc::clone(value));
            self.size += size_of_value(name, value);
            self.changed(name, before);
        }
    }

    pub fn remove(&mut self, defined: &Defined) {
        for (index, (name, value)) in defined.names.iter().enumerate() {
            let before = self.first(name);
            let key = (Arc::clone(name), defined.place.clone(), index);
            self.all.0.remove(&key);
            self.size -= size_of_value(name, value);
            self.changed(name, before);
        }
    }

    /// Whether it takes longer to remove `count` definitions one by one than to look at all.
    pub fn are_many(&self, count: usize) -> bool {
        count > MOST_FREED && count > self.all.0.len() / 16
    }

    /// Removes all definitions whose chunk is [`GONE`]. The values stay for now.
    pub fn remove_gone(&mut self) {
        let is_kept = |place: &Option<Arc<Place>>| place.as_ref().is_some_and(|own| !own.is_gone());
        if let Some(before) = &self.old_all {
            // The names that are new since then keep their values too. All are in the order of
            // the names, so one walk finds them.
            let mut known = (before.names().peekable(), self.old.keys().peekable());
            let mut new = Vec::new();
            let mut last = None;
            for ((name, place, _), value) in &self.all.0 {
                let is_first = last != Some(name);
                last = Some(name);
                if is_first
                    && !is_kept(place)
                    && !has_name(&mut known.0, name)
                    && !has_name(&mut known.1, name)
                {
                    self.old_size += size_of_value(name, value);
                    new.push((Arc::clone(name), Arc::clone(value)));
                }
            }
            self.old.append(&mut new.into_iter().collect());
        }
        let mut size = 0;
        let kept = self
            .all
            .0
            .iter()
            .filter(|((_, place, _), _)| is_kept(place));
        let kept = kept.map(|(key, value)| {
            size += size_of_value(&key.0, value);
            (key.clone(), Arc::clone(value))
        });
        let kept = Definitions(kept.collect());
        let all = std::mem::replace(&mut self.all, kept);
        if self.old_all.is_some() {
            free(all.0.len(), all);
        } else {
            if self.old.is_empty() {
                self.kept = 0;
            }
            self.old_size += self.size;
            self.old_all = Some(all);
        }
        // These have room, and what comes after them has as much as after the first old value.
        self.kept = self.kept.max(self.old_size);
        self.size = size;
    }

    /// The value that the definitions as they are now give to a name.
    fn first(&self, name: &Arc<str>) -> Option<Arc<str>> {
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
        self.all.first(name)
    }

    /// The value of a name before many definitions went.
    fn before(&self, name: &Arc<str>) -> Option<Arc<str>> {
        self.old_all.as_ref()?.first(name)
    }

    /// A definition of `name` came or went. Its value was `before`, and it stays for now.
    fn changed(&mut self, name: &Arc<str>, before: Option<Arc<str>>) {
        let old = self.old.remove(name);
        if let Some(old) = &old {
            self.old_size -= size_of_value(name, old);
        }
        if old.is_none() && self.before(name).is_some() {
            return;
        }
        let was_old = old.is_some();
        let Some(own) = old.or(before) else {
            // A name that is new has a value at once.
            self.version += 1;
            return;
        };
        // The definitions before many went would else count for the name, also if they have none.
        let is_hidden =
            was_old && self.old_all.is_some() && self.before(name).as_ref() != Some(&own);
        if is_hidden || self.first(name).as_ref() != Some(&own) {
            if !self.has_old() {
                self.kept = self.size;
            }
            self.old_size += size_of_value(name, &own);
            self.old.insert(Arc::clone(name), own);
        }
    }

    /// The value of a name that counts.
    pub fn get(&self, name: &str) -> Option<Arc<str>> {
        let old = self.old.get(name).cloned();
        let name = name.into();
        old.or_else(|| self.before(&name))
            .or_else(|| self.first(&name))
    }

    pub fn has_old(&self) -> bool {
        !self.old.is_empty() || self.old_all.is_some()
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
        if let Some(old) = self.old_all.take() {
            free(old.0.len(), old);
        }
        self.old_size = 0;
        self.version += 1;
    }

    /// What the definitions as they are now count.
    #[cfg(test)]
    pub const fn size(&self) -> usize {
        self.size
    }

    /// How many values it keeps.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        let old_all = self.old_all.as_ref().map_or(0, |all| all.0.len());
        self.all.0.len() + self.old.len() + old_all
    }
}
