//! The bundled plugin that searches a document or the folders of the window (spec
//! R-032a, plan increment 13e).
//!
//! The panel only notes what the user wants. A job searches a part and draws the
//! panel, and then the next one goes on. Pleat stops a job when the user does
//! something with the panel, and the search goes on where it was. Only "Stop" ends it.

mod exact;
mod filter;
mod lines;
mod matcher;
mod panel;
mod results;
mod search;
mod walk;

use matcher::Query;
use panel::Options;
use pleat_plugin_sdk::{
    Action, ActionKind, Error, Event, FinishedJob, Host, Job, Node, Plugin, Range, Render, Side,
    Status, TextPlace, View, plugin,
};
use pleat_strings::search as strings;
use results::{PAGE, Source};
use search::{Search, State};

plugin!(Finder, include_str!("../plugin.json"));

/// The event that says that there are other folders.
const CHANGED: &str = "pleat.workspace.changed";

/// What one job does, as [`Matcher::left`](matcher::Matcher::left) counts it. The slowest
/// expression of the tests takes less than three quarters of the fuel with it.
const WORK: usize = 3_000_000;

/// The bytes of a line that a result shows before the match, and all of them.
const BEFORE: u32 = 30;
const SHOWN: u64 = 150;

struct Finder {
    /// The panel.
    panel: u64,
    options: Options,
    /// Whether the user chose where to search.
    has_scope: bool,
    search: Option<Search>,
    /// The first result on the page.
    first: usize,
    /// How many searches the user began.
    searches: u64,
    /// The pages that were drawn last, each as its search and its first result.
    pages: Vec<(u64, usize)>,
    /// The place of the newest of them.
    page: usize,
    /// The lines of the results on the page, as far as they were read.
    texts: Vec<String>,
    /// The job that searches and draws, until it has ended.
    job: Option<u64>,
    /// Something changed after that job began to draw, so another one has to.
    again: bool,
}

impl Finder {
    /// Lets a job go on with the search and draw the panel.
    fn show(&mut self, host: &Host) -> Result<(), Error> {
        if self.job.is_none() {
            self.job = Some(host.spawn_job("pleat.search.go-on", "{}")?);
        } else {
            self.again = true;
        }
        Ok(())
    }

    /// The tree with the page. The buttons of each page have their own numbers: Pleat
    /// may drop a tree that a job has drawn, so only the button says what the user saw.
    fn tree(&mut self) -> Node {
        let page = (self.searches, self.first);
        if self.pages.get(self.page) != Some(&page) {
            if self.pages.len() < panel::PAGES {
                self.page = self.pages.len();
                self.pages.push(page);
            } else {
                self.page = (self.page + 1) % panel::PAGES;
                self.pages[self.page] = page;
            }
        }
        let shown = (self.first, self.page);
        panel::draw(self.options, self.search.as_ref(), shown, &self.texts)
    }

    fn draw(&mut self, host: &Host) -> Result<(), Error> {
        let tree = self.tree();
        host.update_surface(self.panel, None, &tree)
    }

    /// Without a choice of the user, the folders if there are any.
    fn follow_folders(&mut self, host: &Host) -> Result<(), Error> {
        if !self.has_scope {
            self.options.in_folders = !host.roots()?.is_empty();
        }
        Ok(())
    }

    fn go_to(&mut self, first: usize) {
        self.first = first;
        self.texts.clear();
    }

    /// Begins the search that the panel asks for.
    fn begin(&mut self, host: &Host, action: &Action) -> Result<(), Error> {
        let text = action.texts.get(&panel::QUERY).cloned().unwrap_or_default();
        let query = Query {
            is_expression: self.options.is_expression,
            ignores_case: !self.options.matches_case,
            text,
        };
        self.go_to(0);
        self.searches += 1;
        self.search = if query.text.is_empty() {
            None
        } else {
            Some(self.search_for(host, query, action.document)?)
        };
        self.show(host)
    }

    fn search_for(
        &self,
        host: &Host,
        query: Query,
        document: Option<(u64, u64)>,
    ) -> Result<Search, Error> {
        let roots = if self.options.in_folders {
            host.roots()?
        } else {
            Vec::new()
        };
        Ok(match document {
            _ if !roots.is_empty() => Search::in_folders(query, &roots),
            Some(document) if !self.options.in_folders => Search::in_document(query, document),
            _ => {
                let mut search = Search::in_folders(query, &[]);
                let problem = if self.options.in_folders {
                    strings::NO_FOLDER
                } else {
                    strings::READ_ONLY
                };
                search.end(State::Failed(problem.to_owned()));
                search
            }
        })
    }

    /// Shows the text of a result.
    fn open(&mut self, host: &Host, action: &Action) -> Result<(), Error> {
        let number = usize::from(action.action.saturating_sub(panel::FIRST));
        let (page, index) = (number / PAGE, number % PAGE);
        // The panel may still show the page before, or another search.
        let (Some(search), Some(&(searches, first))) = (&self.search, self.pages.get(page)) else {
            return Ok(());
        };
        if searches != self.searches {
            return Ok(());
        }
        let Some((source, hit)) = search.results.get(first + index) else {
            return Ok(());
        };
        match source {
            Source::File { root, path } => {
                let place = TextPlace {
                    line: hit.line.into(),
                    column: hit.column.into(),
                    length: hit.length.into(),
                };
                host.open_document(root, &path, Some(place))
            }
            Source::Document => match action.document {
                Some((document, revision)) if search.document == action.document => {
                    let start = u64::from(hit.offset);
                    host.select(document, revision, start..start + u64::from(hit.length))
                }
                // Another text: the results are of no use.
                _ => self.begin(host, action),
            },
        }
    }

    /// Reads the lines of the results on the page.
    fn read_texts(&mut self, host: &Host) -> Result<(), Error> {
        let Some(search) = &self.search else {
            return Ok(());
        };
        while self.texts.len() < PAGE {
            let Some((source, hit)) = search.results.get(self.first + self.texts.len()) else {
                break;
            };
            let before = hit.column.min(BEFORE);
            let start = u64::from(hit.offset - before);
            let bytes = match source {
                Source::File { root, path } => host.read_file(root, &path, start, SHOWN),
                Source::Document => read_document(host, search.document, start),
            };
            let bytes = match bytes {
                Err(error) if error.status() == Status::Cancelled => return Err(error),
                bytes => bytes.unwrap_or_default(),
            };
            let text = shown(&bytes, before < hit.column);
            self.texts.push(text);
        }
        Ok(())
    }
}

/// A part of the document that begins near `start`, at a character.
fn read_document(host: &Host, document: Option<(u64, u64)>, start: u64) -> Result<Vec<u8>, Error> {
    let (document, revision) = document.unwrap_or_default();
    let read = |start| {
        let end = start + SHOWN;
        let text = host.read_text(Range {
            document,
            revision,
            start,
            end,
        });
        text.map(|text| text.text.into_bytes())
    };
    // A character has at most four bytes.
    (1..4).fold(read(start), |found, more| {
        found.or_else(|_| read(start + more))
    })
}

/// The first line of these bytes, as one short text. `is_cut` says whether the line
/// begins before them.
fn shown(bytes: &[u8], is_cut: bool) -> String {
    let end = bytes.iter().position(|byte| matches!(byte, b'\n' | b'\r'));
    let line = String::from_utf8_lossy(&bytes[..end.unwrap_or(bytes.len())]);
    // Half of a character at the ends.
    let line = line.trim_matches('\u{fffd}');
    let line = line.trim();
    let line = line.chars().map(|c| if c.is_control() { ' ' } else { c });
    let start = if is_cut { "\u{2026}" } else { "" };
    start.chars().chain(line).collect()
}

impl Plugin for Finder {
    fn activate(host: &Host) -> Result<Self, Error> {
        let view = View {
            title: strings::TITLE,
            styles: &panel::STYLES,
            document_bound: false,
        };
        let id = "pleat.search.results";
        let panel = host.register_panel_at(id, &view, Side::Left, Some("ctrl+shift+f"))?;
        host.subscribe(CHANGED)?;
        Ok(Self {
            panel,
            options: Options::default(),
            has_scope: false,
            search: None,
            first: 0,
            texts: Vec::new(),
            searches: 0,
            pages: Vec::new(),
            page: 0,
            job: None,
            again: false,
        })
    }

    fn render(&mut self, host: &Host, _: &Render) -> Result<Node, Error> {
        self.follow_folders(host)?;
        Ok(self.tree())
    }

    fn action(&mut self, host: &Host, action: &Action) -> Result<(), Error> {
        match (action.kind, action.action) {
            (ActionKind::Submit, _) => self.begin(host, action),
            (_, panel::PREVIOUS) => {
                self.go_to(self.first.saturating_sub(PAGE));
                self.show(host)
            }
            (_, panel::NEXT) => {
                // The user may press again before the panel shows the last page.
                let next = self.first + PAGE;
                let count = self
                    .search
                    .as_ref()
                    .map_or(0, |search| search.results.len());
                if next < count {
                    self.go_to(next);
                }
                self.show(host)
            }
            (_, choice @ (panel::SCOPE | panel::EXPRESSION | panel::CASE)) => {
                let options = &mut self.options;
                match choice {
                    panel::SCOPE => {
                        self.has_scope = true;
                        options.in_folders = !options.in_folders;
                    }
                    panel::EXPRESSION => options.is_expression = !options.is_expression,
                    _ => options.matches_case = !options.matches_case,
                }
                self.begin(host, action)
            }
            _ => self.open(host, action),
        }
    }

    fn event(&mut self, host: &Host, event: &Event) -> Result<(), Error> {
        if event.name != CHANGED {
            return Ok(());
        }
        self.follow_folders(host)?;
        if let Some(search) = &mut self.search
            && search.document.is_none()
            && !matches!(search.state, State::Failed(_))
        {
            // Also if it had ended.
            search.end(State::Old);
            search.state = State::Old;
        }
        self.show(host)
    }

    fn job(&mut self, host: &Host, _: &Job) -> Result<String, Error> {
        if let Some(search) = &mut self.search {
            let mut left = WORK;
            while search.runs() && left > 0 {
                left = left.saturating_sub(search.step(host)?);
                if host.is_cancelled() {
                    return Err(Error::new(Status::Cancelled, String::new()));
                }
            }
        }
        self.read_texts(host)?;
        self.draw(host)?;
        Ok("{}".to_owned())
    }

    fn job_finished(&mut self, host: &Host, job: &FinishedJob) -> Result<(), Error> {
        if self.job != Some(job.job) {
            return Ok(());
        }
        self.job = None;
        let again = std::mem::take(&mut self.again);
        if job.is_stopped {
            let mut has_more = again;
            if let Some(search) = &mut self.search {
                has_more |= search.runs();
                search.end(State::Stopped);
            }
            self.draw(host)?;
            // The job did not get to the lines of the results that it found.
            return if has_more { self.show(host) } else { Ok(()) };
        }
        match job.result {
            Ok(_) if again || self.search.as_ref().is_some_and(Search::runs) => self.show(host),
            Ok(_) => Ok(()),
            Err(Status::Cancelled) => self.show(host),
            Err(status) => {
                if let Some(search) = &mut self.search {
                    search.end(State::Failed(strings::failed(&format_args!("{status:?}"))));
                }
                self.draw(host)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn a_result_shows_one_line_without_what_cannot_be_seen() {
        for (bytes, is_cut, text) in [
            (&b"\t a\tb \nc"[..], false, "a b"),
            (b"a\r\n", true, "\u{2026}a"),
            (b"\xa9 b\xc3", true, "\u{2026}b"),
            (b"", false, ""),
        ] {
            assert_eq!(shown(bytes, is_cut), text);
        }
    }
}
