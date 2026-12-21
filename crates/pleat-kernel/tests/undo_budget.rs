//! Undo budget (spec R-010a, AC-010a, plan increment 8c): seeded random edits,
//! undos and redos under small budgets, against a model that applies the
//! spec's rule on its own: over the budget, the oldest whole transactions go
//! first, and the current text never changes. When only redo history is
//! left (after undos and a lower budget), the redo transactions farthest
//! from the current text go first, so the rest can still be redone in order.

use std::collections::VecDeque;

use pleat_kernel::{Buffer, DEFAULT_UNDO_BUDGET, Selection, UNDO_TRANSACTION_OVERHEAD};

const SEEDS: u64 = 50;
const OPERATIONS: usize = 400;

/// `SplitMix64`: small, seeded and stable across platforms and versions.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    /// A value in `0..bound`; `bound` must not be 0.
    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound as u64).unwrap_or(0)
    }

    /// A char boundary of `text`.
    fn boundary(&mut self, text: &str) -> usize {
        let boundaries: Vec<usize> = text
            .char_indices()
            .map(|(offset, _)| offset)
            .chain([text.len()])
            .collect();
        boundaries[self.below(boundaries.len())]
    }

    fn piece(&mut self) -> String {
        const PIECES: [&str; 6] = ["a", "bc", "\r\n", "e\u{301}", "\u{65E5}", "long text "];
        let count = 1 + self.below(4);
        (0..count)
            .map(|_| PIECES[self.below(PIECES.len())])
            .collect()
    }
}

/// One transaction in the model: the text before and after it.
struct Entry {
    before: String,
    after: String,
    cost: usize,
}

struct Model {
    text: String,
    undo: VecDeque<Entry>,
    redo: Vec<Entry>,
    budget: usize,
    evictions: usize,
}

impl Model {
    fn bytes(&self) -> usize {
        self.undo
            .iter()
            .chain(&self.redo)
            .map(|entry| entry.cost)
            .sum()
    }

    fn evict(&mut self) {
        while self.bytes() > self.budget {
            if self.undo.pop_front().is_none() {
                // The bottom of the redo stack is the farthest redo.
                self.redo.remove(0);
            }
            self.evictions += 1;
        }
    }

    fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
        self.evict();
    }

    fn edit(&mut self, start: usize, end: usize, inserted: &str) {
        let before = self.text.clone();
        let cost = UNDO_TRANSACTION_OVERHEAD + (end - start) + inserted.len();
        self.text.replace_range(start..end, inserted);
        if self.text == before {
            return;
        }
        self.redo.clear();
        self.undo.push_back(Entry {
            before,
            after: self.text.clone(),
            cost,
        });
        self.evict();
    }

    fn undo(&mut self) -> bool {
        let Some(entry) = self.undo.pop_back() else {
            return false;
        };
        self.text.clone_from(&entry.before);
        self.redo.push(entry);
        true
    }

    fn redo(&mut self) -> bool {
        let Some(entry) = self.redo.pop() else {
            return false;
        };
        self.text.clone_from(&entry.after);
        self.undo.push_back(entry);
        true
    }
}

fn assert_same(buffer: &Buffer, model: &Model, context: &str) {
    assert_eq!(buffer.text(), model.text, "text, {context}");
    assert_eq!(
        buffer.can_undo(),
        !model.undo.is_empty(),
        "can_undo, {context}"
    );
    assert_eq!(
        buffer.can_redo(),
        !model.redo.is_empty(),
        "can_redo, {context}"
    );
    assert_eq!(
        buffer.history_bytes(),
        model.bytes(),
        "history bytes, {context}"
    );
    assert!(
        buffer.history_bytes() <= buffer.undo_budget(),
        "history over the budget, {context}"
    );
}

/// Runs one seed and returns how many transactions the model evicted.
fn run(seed: u64, budget: usize) -> usize {
    let mut random = Random(seed);
    let original = "first line\nsecond line\n";
    let mut buffer = Buffer::from_text(original);
    buffer.set_undo_budget(budget);
    let mut model = Model {
        text: original.to_owned(),
        undo: VecDeque::new(),
        redo: Vec::new(),
        budget,
        evictions: 0,
    };
    for step in 0..OPERATIONS {
        let context = format!("seed {seed}, budget {budget}, step {step}");
        match random.below(12) {
            0 | 1 => assert_eq!(buffer.undo(), model.undo(), "undo result, {context}"),
            2 => assert_eq!(buffer.redo(), model.redo(), "redo result, {context}"),
            3 => {
                // Change the budget mid-run, often below what the redo
                // history holds.
                let new_budget = [0, budget / 2, budget, 2 * budget][random.below(4)];
                let before = buffer.text();
                buffer.set_undo_budget(new_budget);
                model.set_budget(new_budget);
                assert_eq!(
                    buffer.text(),
                    before,
                    "a budget change kept the text, {context}"
                );
            }
            _ => {
                let mut start = random.boundary(&model.text);
                let mut end = random.boundary(&model.text);
                if start > end {
                    std::mem::swap(&mut start, &mut end);
                }
                if random.below(3) == 0 {
                    end = start;
                }
                let inserted = random.piece();
                buffer
                    .replace(start..end, &inserted)
                    .unwrap_or_else(|error| panic!("replace failed: {error}, {context}"));
                model.edit(start, end, &inserted);
            }
        }
        assert_same(&buffer, &model, &context);
    }

    // Full undo ends at the state just before the oldest kept transaction,
    // and full redo comes back to the newest state: the bottom of the redo
    // stack, or the current text when nothing was undone.
    let current = buffer.text();
    let oldest = model
        .undo
        .front()
        .map_or_else(|| current.clone(), |entry| entry.before.clone());
    let newest = model
        .redo
        .first()
        .map_or(current, |entry| entry.after.clone());
    while buffer.undo() {}
    assert_eq!(
        buffer.text(),
        oldest,
        "full undo, seed {seed}, budget {budget}"
    );
    while buffer.redo() {}
    assert_eq!(
        buffer.text(),
        newest,
        "full redo, seed {seed}, budget {budget}"
    );
    model.evictions
}

#[test]
fn random_history_matches_the_model_under_small_budgets() {
    let mut evictions = 0;
    for seed in 0..SEEDS {
        for budget in [0, 100, 300, 1_000] {
            evictions += run(seed, budget);
        }
    }
    assert!(evictions > 0, "the budgets are small enough to evict");
}

#[test]
fn without_eviction_full_undo_restores_the_original() {
    let original = "one two three\n";
    let mut buffer = Buffer::from_text(original);
    for word in ["alpha ", "beta ", "gamma "] {
        buffer.insert(word);
    }
    buffer
        .replace(0..3, "ONE")
        .unwrap_or_else(|error| panic!("{error}"));
    let last = buffer.text();
    while buffer.undo() {}
    assert_eq!(buffer.text(), original);
    while buffer.redo() {}
    assert_eq!(buffer.text(), last);
}

#[test]
fn over_the_budget_the_oldest_transactions_go_first() {
    // Each insert of one byte costs the overhead plus one byte.
    let cost = UNDO_TRANSACTION_OVERHEAD + 1;
    let mut buffer = Buffer::from_text("");
    buffer.set_undo_budget(3 * cost);
    for letter in ["a", "b", "c", "d", "e"] {
        buffer.insert(letter);
    }
    assert_eq!(buffer.text(), "abcde", "eviction never changes the text");
    assert_eq!(buffer.history_bytes(), 3 * cost);
    while buffer.undo() {}
    assert_eq!(buffer.text(), "ab", "the two oldest inserts were evicted");
    while buffer.redo() {}
    assert_eq!(buffer.text(), "abcde");
}

#[test]
fn a_transaction_larger_than_the_budget_leaves_no_history() {
    let mut buffer = Buffer::from_text("");
    buffer.set_undo_budget(UNDO_TRANSACTION_OVERHEAD + 3);
    buffer.insert("abcd");
    assert_eq!(buffer.text(), "abcd");
    assert!(!buffer.can_undo());
    assert_eq!(buffer.history_bytes(), 0);
}

#[test]
fn lowering_the_budget_evicts_at_once_and_keeps_the_text() {
    let mut buffer = Buffer::from_text("");
    for letter in ["a", "b", "c", "d"] {
        buffer.insert(letter);
    }
    buffer.undo();
    buffer.set_undo_budget(2 * (UNDO_TRANSACTION_OVERHEAD + 1));
    assert_eq!(buffer.text(), "abc");
    assert_eq!(buffer.history_bytes(), 2 * (UNDO_TRANSACTION_OVERHEAD + 1));
    // The redo entry is the newest state, so only the oldest undo entries go.
    assert!(buffer.can_redo());
    while buffer.undo() {}
    assert_eq!(buffer.text(), "ab");
}

#[test]
fn a_lower_budget_trims_the_farthest_redo_when_no_undo_is_left() {
    let cost = UNDO_TRANSACTION_OVERHEAD + 1;
    let mut buffer = Buffer::from_text("");
    for letter in ["a", "b", "c"] {
        buffer.insert(letter);
    }
    while buffer.undo() {}
    assert_eq!(buffer.text(), "");
    buffer.set_undo_budget(cost);
    assert_eq!(buffer.text(), "", "trimming redo never changes the text");
    assert_eq!(buffer.history_bytes(), cost);
    assert!(buffer.redo());
    assert_eq!(buffer.text(), "a", "the nearest redo stays");
    assert!(!buffer.redo());
    buffer.set_undo_budget(0);
    assert_eq!(buffer.history_bytes(), 0);
    assert!(!buffer.can_undo());
    assert!(!buffer.can_redo());
    assert_eq!(buffer.text(), "a");
}

#[test]
fn the_default_budget_is_64_mb() {
    assert_eq!(DEFAULT_UNDO_BUDGET, 64_000_000);
    assert_eq!(Buffer::new().undo_budget(), DEFAULT_UNDO_BUDGET);
    assert_eq!(Buffer::from_text("x").undo_budget(), DEFAULT_UNDO_BUDGET);
}

#[test]
fn a_reopened_document_has_no_history() {
    let directory = std::env::temp_dir().join(format!("pleat-undo-budget-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap_or_else(|error| panic!("{error}"));
    let path = directory.join("doc.txt");
    let mut buffer = Buffer::from_text("text\n");
    buffer
        .set_selection(Selection::caret(4))
        .unwrap_or_else(|error| panic!("{error}"));
    buffer.insert(" more");
    buffer.save(&path).unwrap_or_else(|error| panic!("{error}"));
    assert!(buffer.can_undo());
    drop(buffer);
    let reopened = Buffer::open(&path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(reopened.text(), "text more\n");
    assert!(!reopened.can_undo());
    assert!(!reopened.can_redo());
    assert_eq!(reopened.history_bytes(), 0);
    std::fs::remove_dir_all(&directory).unwrap_or_else(|error| panic!("{error}"));
}
