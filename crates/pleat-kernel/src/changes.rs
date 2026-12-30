//! Which places of a text changed, for one that keeps something about them.

/// The most changes that a text keeps for the one that follows it. What keeps
/// something about places looks at each of them, so with more it is as fast to
/// begin anew.
pub const MAX_CHANGES: usize = 4_096;

/// One replacement: `removed` bytes at `start` became `inserted` ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChange {
    /// Where it begins, in the text after the changes before it.
    pub start: usize,
    /// How many bytes it took away.
    pub removed: usize,
    /// How many bytes it put there.
    pub inserted: usize,
}

/// The changes since somebody took them. Nobody has yet for most texts, and then
/// a change costs nothing here.
#[derive(Clone, Debug, Default)]
pub struct Changes(Option<Vec<TextChange>>);

impl Changes {
    pub fn note(&mut self, start: usize, removed: usize, inserted: usize) {
        let Some(changes) = &mut self.0 else {
            return;
        };
        if changes.len() == MAX_CHANGES {
            self.0 = None;
            return;
        }
        changes.push(TextChange {
            start,
            removed,
            inserted,
        });
    }

    /// None if they are not known.
    pub fn take(&mut self) -> Option<Vec<TextChange>> {
        self.0.replace(Vec::new())
    }
}
