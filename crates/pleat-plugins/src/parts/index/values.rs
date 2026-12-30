//! The names that the parts of a document define, and the value of each one: that of the
//! first part that defines it. A change costs only the names that it touches.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::PART_SIZE;

/// What the value of a name counts: also the room in the list of its part and in
/// [`Values`].
pub const fn size_of_value(name: &str, value: &str) -> usize {
    name.len() + value.len() + 3 * PART_SIZE
}

/// How far the places of two parts are from each other, if there is room for it.
const STEP: u128 = 1 << 100;

/// Free places between two parts that define names.
#[derive(Clone, Copy, Debug)]
pub struct Places {
    last: u128,
    step: u128,
}

impl Places {
    /// `count` places after `before` and before `after`, unless there is no room for them.
    pub fn between(before: u128, after: u128, count: usize) -> Option<Self> {
        let step = (after - before) / (count as u128 + 1);
        (step > 0).then_some(Self {
            last: before,
            step: step.min(STEP),
        })
    }

    pub const fn next(&mut self) -> u128 {
        self.last += self.step;
        self.last
    }
}

/// The names that a part defines.
#[derive(Debug, Default)]
pub struct Defined {
    /// A later part has a higher one.
    pub place: u128,
    pub names: Vec<(Rc<str>, Rc<str>)>,
}

#[derive(Debug, Default)]
pub struct Values {
    /// Each definition by its name, the place of its part, and its number in the part. So the
    /// first one of a name is the one that counts.
    all: BTreeMap<(Rc<str>, u128, usize), Rc<str>>,
    /// What they count, and what they counted when the first of the old values came.
    size: usize,
    kept: usize,
    /// The names that have another value now, or none, with the one that still counts.
    old: HashMap<Rc<str>, Rc<str>>,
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
            let key = (Rc::clone(name), defined.place, index);
            self.all.insert(key, Rc::clone(value));
            self.size += size_of_value(name, value);
            self.changed(name, before);
        }
    }

    pub fn remove(&mut self, defined: &Defined) {
        for (index, (name, value)) in defined.names.iter().enumerate() {
            let before = self.first(name);
            self.all.remove(&(Rc::clone(name), defined.place, index));
            self.size -= size_of_value(name, value);
            self.changed(name, before);
        }
    }

    /// The value that the definitions as they are now give to a name.
    fn first(&self, name: &Rc<str>) -> Option<Rc<str>> {
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
        let mut from = self.all.range((Rc::clone(name), 0, 0)..);
        let ((own, ..), value) = from.next()?;
        (own == name).then(|| Rc::clone(value))
    }

    /// A definition of `name` came or went. Its value was `before`, and it stays for now.
    fn changed(&mut self, name: &Rc<str>, before: Option<Rc<str>>) {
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
            self.old.insert(Rc::clone(name), own);
        }
    }

    /// The value of a name that counts.
    pub fn get(&self, name: &str) -> Option<Rc<str>> {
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
        self.old = HashMap::new();
        self.old_size = 0;
        self.version += 1;
    }

    /// How many values it keeps.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.all.len() + self.old.len()
    }

    /// Gives new places to all `parts` that define names, which are in their order.
    pub fn place_anew<'a>(&mut self, parts: impl Iterator<Item = &'a mut Defined>) {
        self.all.clear();
        for (number, defined) in (1..).zip(parts) {
            defined.place = number * STEP;
            for (index, (name, value)) in defined.names.iter().enumerate() {
                #[cfg(test)]
                self.visits.set(self.visits.get() + 1);
                let key = (Rc::clone(name), defined.place, index);
                self.all.insert(key, Rc::clone(value));
            }
        }
    }
}
