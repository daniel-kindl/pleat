//! One search, which goes on step by step.

use std::collections::BTreeMap;

use pleat_plugin_sdk::{Error, Host, Range, Root, Status};

use crate::lines::Lines;
use crate::matcher::{Matcher, Query};
use crate::results::{Results, Source};
use crate::walk::{Next, Walk};

/// The bytes of one step: the plugin asks after each one whether it is cancelled.
const PART: u64 = 65_536;

/// The most results of one step.
const HITS: usize = 1_000;

/// The most problems that the panel names.
const MOST_PROBLEMS: usize = 50;

/// What a result and a request cost, as the bytes that take as long to search.
const COST_OF_HIT: usize = 128;
const COST_OF_REQUEST: usize = 4_096;

/// Where a search is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Runs,
    Done,
    /// There are too many results.
    Full,
    /// The user stopped it.
    Stopped,
    /// The text or the folders are others now.
    Old,
    Failed(String),
}

/// See the module.
#[derive(Debug)]
pub struct Search {
    query: Query,
    matcher: Option<Matcher>,
    walk: Walk,
    /// The names of the folders, by their handles.
    names: BTreeMap<u64, String>,
    /// The document that it searches, with its revision.
    pub document: Option<(u64, u64)>,
    reads: Option<Reads>,
    pub results: Results,
    /// What was not searched, and why.
    pub problems: Vec<String>,
    /// How many more there are.
    pub more_problems: usize,
    pub state: State,
}

/// The text that is read now.
#[derive(Debug)]
struct Reads {
    source: Source,
    offset: u64,
    size: u64,
    lines: Lines,
    /// Whether all of it was read.
    is_read: bool,
    /// Whether the lines that were read last were searched.
    is_searched: bool,
}

impl Reads {
    fn new(source: Source, size: u64) -> Self {
        Self {
            source,
            offset: 0,
            size,
            lines: Lines::default(),
            is_read: false,
            is_searched: true,
        }
    }
}

impl Search {
    /// In the active document, with its handle, its revision.
    pub fn in_document(query: Query, document: (u64, u64)) -> Self {
        Self {
            document: Some(document),
            reads: Some(Reads::new(Source::Document, 0)),
            ..Self::in_folders(query, &[])
        }
    }

    pub fn in_folders(query: Query, roots: &[Root]) -> Self {
        let there = roots.iter().filter(|root| !root.missing);
        let mut search = Self {
            query,
            matcher: None,
            walk: Walk::new(there.map(|root| root.handle)),
            names: BTreeMap::new(),
            document: None,
            reads: None,
            results: Results::default(),
            problems: Vec::new(),
            more_problems: 0,
            state: State::Runs,
        };
        for root in roots {
            // Two folders can have one name.
            let is_only = roots.iter().filter(|other| other.name == root.name).count() == 1;
            let path = root.path.as_ref().filter(|_| !is_only);
            let name = path.unwrap_or(&root.name).clone();
            if root.missing {
                search.problem(&format!("{name}: the folder is missing"));
            }
            search.names.insert(root.handle, name);
        }
        search
    }

    pub fn runs(&self) -> bool {
        self.state == State::Runs
    }

    /// Ends it, if it runs. What it found stays.
    pub fn end(&mut self, state: State) {
        if self.runs() {
            if let Some(reads) = self.reads.take() {
                self.results.end(reads.source);
            }
            self.matcher = None;
            self.state = state;
        }
    }

    /// The path of a file for the user, with the folder if there are several.
    pub fn path(&self, root: u64, path: &str) -> String {
        match self.names.get(&root) {
            Some(name) if path.is_empty() => name.clone(),
            Some(name) if self.names.len() > 1 => format!("{name}/{path}"),
            _ => path.to_owned(),
        }
    }

    fn problem(&mut self, problem: &str) {
        if self.problems.len() < MOST_PROBLEMS {
            self.problems.push(problem.to_owned());
        } else {
            self.more_problems += 1;
        }
    }

    /// Does the next step of a job that began with `all` and has `left`. Returns what
    /// it cost, at least as much as `left` if the rest is for another job.
    ///
    /// # Errors
    ///
    /// Only that the call was cancelled. The search can go on then.
    pub fn step(&mut self, host: &Host, left: usize, all: usize) -> Result<usize, Error> {
        if self.matcher.is_none() {
            match Matcher::new(&self.query) {
                Ok(matcher) => {
                    self.matcher = Some(matcher);
                    // A large expression takes much of the fuel.
                    return Ok(left);
                }
                Err(problem) => {
                    self.end(State::Failed(problem));
                    return Ok(0);
                }
            }
        }
        if let Some(reads) = &self.reads {
            return if reads.is_searched {
                self.read(host)
            } else {
                Ok(self.find(left, all))
            };
        }
        match self.walk.step() {
            None => self.end(State::Done),
            Some(Next::File { root, path, size }) => {
                if u32::try_from(size).is_ok() {
                    self.reads = Some(Reads::new(Source::File { root, path }, size));
                } else {
                    let path = self.path(root, &path);
                    self.problem(&format!("{path}: larger than 4 GB"));
                }
            }
            Some(Next::Folder { root, path, after }) => {
                self.read_folder(host, root, &path, after.as_deref())?;
            }
        }
        Ok(COST_OF_REQUEST)
    }

    fn read_folder(
        &mut self,
        host: &Host,
        root: u64,
        path: &str,
        after: Option<&str>,
    ) -> Result<(), Error> {
        let shown = self.path(root, path);
        match host.read_folder(root, path, after) {
            Ok(listing) => {
                if listing.skipped > 0 && after.is_none() {
                    let count = listing.skipped;
                    self.problem(&format!("{shown}: {count} names that are not UTF-8"));
                }
                if !self.walk.entries(listing.entries, listing.more) {
                    self.problem(&format!("{shown}: too many entries, some are left out"));
                }
            }
            Err(error) if error.status() == Status::Cancelled => return Err(error),
            Err(error) => {
                self.problem(&format!("{shown}: {error}"));
                self.walk.read();
            }
        }
        Ok(())
    }

    /// Reads the next part of a text.
    fn read(&mut self, host: &Host) -> Result<usize, Error> {
        let Some(reads) = &mut self.reads else {
            return Ok(0);
        };
        let (offset, end) = (reads.offset, reads.offset + PART);
        let part = match (&reads.source, self.document) {
            (Source::File { root, path }, _) => {
                let bytes = host.read_file(*root, path, offset, PART);
                bytes.map(|bytes| {
                    // A short part is the last one.
                    let is_last = (bytes.len() as u64) < PART;
                    let left = reads.size.saturating_sub(end);
                    (bytes, if is_last { 0 } else { left })
                })
            }
            (Source::Document, Some((document, revision))) => {
                let text = host.read_text(Range {
                    document,
                    revision,
                    start: offset,
                    end,
                });
                text.map(|text| {
                    let left = text.length.saturating_sub(text.end());
                    let left = if text.text.is_empty() { 0 } else { left };
                    (text.text.into_bytes(), left)
                })
            }
            (Source::Document, None) => return Ok(0),
        };
        let (bytes, left) = match part {
            Ok(part) => part,
            Err(error) if error.status() == Status::Cancelled => return Err(error),
            Err(error) => {
                self.leave(&error);
                return Ok(COST_OF_REQUEST);
            }
        };
        reads.offset += bytes.len() as u64;
        let left = usize::try_from(left).unwrap_or(usize::MAX);
        reads.is_read = left == 0;
        reads.is_searched = false;
        if reads.lines.feed(&bytes, left).is_err() {
            self.results.forget();
            let reads = self.reads.take();
            if let Some(Source::File { root, path }) = reads.map(|reads| reads.source) {
                let path = self.path(root, &path);
                self.problem(&format!("{path}: not UTF-8"));
            }
        }
        Ok(COST_OF_REQUEST + bytes.len())
    }

    /// Searches what was read. Returns what it cost.
    fn find(&mut self, left: usize, all: usize) -> usize {
        let (Some(reads), Some(matcher)) = (&mut self.reads, &mut self.matcher) else {
            return 0;
        };
        let before = self.results.found();
        matcher.left = left;
        let mut has_room = true;
        let results = &mut self.results;
        reads.is_searched = reads.lines.search(matcher, HITS, all, |hit| {
            has_room = results.push(hit);
            has_room
        });
        let ends = reads.is_searched && reads.is_read;
        let is_cut = !reads.is_searched;
        let slow = left - matcher.left;
        let hits = self.results.found() - before;
        if !has_room {
            self.end(State::Full);
        } else if ends {
            self.end_text();
        }
        if is_cut && hits < HITS {
            // The next line costs more than what is left.
            return left;
        }
        hits * COST_OF_HIT + slow
    }

    /// The text was searched to its end.
    fn end_text(&mut self) {
        let Some(reads) = self.reads.take() else {
            return;
        };
        let place = match &reads.source {
            Source::File { root, path } => self.path(*root, path),
            Source::Document => "The document".to_owned(),
        };
        for line in &reads.lines.too_long {
            self.problem(&format!("{place}: line {line} is longer than 16 MB"));
        }
        for line in &reads.lines.too_slow {
            self.problem(&format!(
                "{place}: line {line} is too long for this expression"
            ));
        }
        self.results.end(reads.source);
        if self.results.is_full() {
            self.end(State::Full);
        } else if self.document.is_some() {
            self.end(State::Done);
        }
    }

    /// The text cannot be read, or not any more.
    fn leave(&mut self, error: &Error) {
        self.results.forget();
        match self.reads.take().map(|reads| reads.source) {
            Some(Source::File { root, path }) => {
                let path = self.path(root, &path);
                self.problem(&format!("{path}: {error}"));
            }
            Some(Source::Document) => self.end(State::Old),
            None => {}
        }
    }
}
