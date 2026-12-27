//! One search, which goes on step by step.

use std::collections::BTreeMap;

use pleat_plugin_sdk::{Error, Host, Range, Root, Status};

use crate::lines::Lines;
use crate::matcher::{Matcher, Query};
use crate::results::{Results, Source};
use crate::walk::{Next, Walk};

/// The bytes of one step: the plugin asks after each one whether it is cancelled.
const PART: u64 = 65_536;

/// What a step costs at most: a small part of the time that Pleat waits for a job which
/// it cancels.
const STEP: usize = 100_000;

/// The most bytes of a file: the results have an offset of 32 bits.
const MOST_FILE: u64 = u32::MAX as u64;

/// The most problems that the panel names.
const MOST_PROBLEMS: usize = 50;

/// What a request costs.
const COST_OF_REQUEST: usize = 4_096;

/// What an entry of a folder costs, which comes as text.
const COST_OF_ENTRY: usize = 90;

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

    /// Does the next step. Returns what it cost.
    ///
    /// # Errors
    ///
    /// Only that the call was cancelled. The search can go on then.
    pub fn step(&mut self, host: &Host) -> Result<usize, Error> {
        if self.matcher.is_none() {
            match Matcher::new(&self.query) {
                Ok(matcher) => {
                    self.matcher = Some(matcher);
                    // A large expression takes much of the fuel of a job.
                    return Ok(usize::MAX);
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
                Ok(self.find())
            };
        }
        match self.walk.step() {
            None => self.end(State::Done),
            Some(Next::File { root, path, size }) => {
                if size <= MOST_FILE {
                    self.reads = Some(Reads::new(Source::File { root, path }, size));
                } else {
                    self.too_large(root, &path);
                }
            }
            Some(Next::Folder { root, path, after }) => {
                return self.read_folder(host, root, &path, after.as_deref());
            }
        }
        Ok(COST_OF_REQUEST)
    }

    /// Reads the next entries of a folder. Returns what it cost.
    #[inline(never)]
    fn read_folder(
        &mut self,
        host: &Host,
        root: u64,
        path: &str,
        after: Option<&str>,
    ) -> Result<usize, Error> {
        let shown = self.path(root, path);
        let mut costs = COST_OF_REQUEST;
        match host.read_folder(root, path, after) {
            Ok(listing) => {
                costs += listing.entries.len() * COST_OF_ENTRY;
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
        Ok(costs)
    }

    /// Reads the next part of a text.
    #[inline(never)]
    fn read(&mut self, host: &Host) -> Result<usize, Error> {
        let Some(reads) = &mut self.reads else {
            return Ok(0);
        };
        let (offset, end) = (reads.offset, reads.offset + PART);
        let part = match (&reads.source, self.document) {
            (Source::File { root, path }, _) => {
                let bytes = host.read_file(*root, path, offset, PART);
                bytes.map(|bytes| {
                    // Only a short part is the last one: the file may have grown.
                    let is_last = (bytes.len() as u64) < PART;
                    let left = reads.size.saturating_sub(end).max(1);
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
        if reads.offset > MOST_FILE {
            self.results.forget();
            if let Some(Source::File { root, path }) = self.reads.take().map(|reads| reads.source) {
                self.too_large(root, &path);
            }
            return Ok(COST_OF_REQUEST);
        }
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

    fn too_large(&mut self, root: u64, path: &str) {
        let path = self.path(root, path);
        self.problem(&format!("{path}: larger than 4 GB"));
    }

    /// Searches what was read. Returns what it cost.
    #[inline(never)]
    fn find(&mut self) -> usize {
        let (Some(reads), Some(matcher)) = (&mut self.reads, &mut self.matcher) else {
            return 0;
        };
        matcher.left = STEP;
        let mut has_room = true;
        let results = &mut self.results;
        reads.is_searched = reads.lines.search(matcher, |hit| {
            has_room = results.push(hit);
            has_room
        });
        let ends = reads.is_searched && reads.is_read;
        let costs = STEP - matcher.left;
        if !has_room {
            self.end(State::Full);
        } else if ends {
            self.end_text();
        }
        // Also a step that found nothing to do ends some time.
        costs + 1
    }

    /// The text was searched to its end.
    #[inline(never)]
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
        self.results.end(reads.source);
        if self.results.is_full() {
            self.end(State::Full);
        } else if self.document.is_some() {
            self.end(State::Done);
        }
    }

    /// The text cannot be read, or not any more.
    #[inline(never)]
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
