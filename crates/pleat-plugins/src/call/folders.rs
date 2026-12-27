//! The requests that read the folders of the window (section 11.12).

use std::fmt::Write;
use std::io::ErrorKind;
use std::sync::Arc;

use pleat_files::folder::{EntryKind, Folder, Problem, RelativePath, read_part};
use pleat_plugin_api::{MAX_FOLDER_ENTRIES, Refusal, Status};
use pleat_strings::plugins as strings;

use super::messages::json_handle;
use super::{Answer, Call, FUEL_PER_ITEM, Purpose, fuel_for, utf8};
use crate::json::{self, Value};
use crate::manifest::{Fields, bad};
use crate::{Opening, Showing, TextPlace};

impl Call {
    pub(super) fn workspace_roots(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let input = json::parse(utf8(input)?)?;
        Fields::new(strings::reason::INPUT_OF_WORKSPACE_ROOTS, input).end()?;
        self.charge(self.roots.count() as u64 * FUEL_PER_ITEM)?;
        let roots = self.roots.of(self.plugin, &self.handles);
        let roots = roots.into_iter().map(|(handle, root)| {
            let name = root.path.file_name().unwrap_or(root.path.as_os_str());
            let name = json::string(&name.to_string_lossy());
            let path = root.path.to_str();
            let path = path.map_or_else(|| "null".to_owned(), json::string);
            let missing = root.folder.is_none();
            format!(r#"{{"root":"{handle:016x}","name":{name},"path":{path},"missing":{missing}}}"#)
        });
        let roots = roots.collect::<Vec<_>>().join(",");
        let result = format!(r#"{{"roots":[{roots}]}}"#);
        self.charge(fuel_for(result.len() as u64))?;
        if result.len() > self.message_limit {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::roots_too_long(&self.message_limit),
            ));
        }
        Ok(result.into_bytes())
    }

    pub(super) fn folder_read(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let input = json::parse(utf8(input)?)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_FOLDER_READ, input);
        let root = json_handle(&fields.string("root")?)?;
        let path = fields.string("path")?;
        let after = match fields.required("after")? {
            Value::Null => None,
            Value::String(after) => Some(after),
            _ => return Err(bad(strings::reason::AFTER_NO_NAME.to_owned())),
        };
        fields.end()?;
        let folder = self.folder(root)?;
        let path = relative(&path)?;
        let _reads = self.reading.begin()?;
        let mut stop = None;
        let listing = folder.list(&path, after.as_deref(), MAX_FOLDER_ENTRIES, || {
            stop = self
                .cancelled()
                .and_then(|()| self.charge(FUEL_PER_ITEM))
                .err();
            stop.is_some()
        });
        if let Some(stop) = stop {
            return Err(stop);
        }
        let listing = listing.map_err(refusal)?;
        let mut more = listing.more;
        let mut result = String::from(r#"{"entries":["#);
        // The rest of the object after them.
        let space = self.message_limit.saturating_sub(64);
        for (index, entry) in listing.entries.iter().enumerate() {
            let kind = match entry.kind {
                EntryKind::File => "file",
                EntryKind::Folder => "folder",
                EntryKind::Link => "link",
                EntryKind::Other => "other",
            };
            let (name, size) = (json::string(&entry.name), entry.size);
            let entry = format!(r#"{{"name":{name},"kind":"{kind}","size":{size}}}"#);
            if result.len() + 1 + entry.len() > space {
                if index == 0 {
                    // A plugin that asks on would get nowhere.
                    return Err(Refusal::new(
                        Status::LimitExceeded,
                        strings::reason::entry_too_long(&self.message_limit),
                    ));
                }
                more = true;
                break;
            }
            if index > 0 {
                result.push(',');
            }
            result += &entry;
        }
        let skipped = listing.skipped;
        let _ = write!(result, r#"],"skipped":{skipped}"#);
        let _ = write!(result, r#","more":{more}}}"#);
        self.charge(fuel_for(result.len() as u64))?;
        Ok(result.into_bytes())
    }

    pub(super) fn file_read(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let input = json::parse(utf8(input)?)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_FILE_READ, input);
        let root = json_handle(&fields.string("root")?)?;
        let path = relative(&fields.string("path")?)?;
        let (offset, length) = (fields.count("offset")?, fields.count("length")?);
        fields.end()?;
        self.charge(FUEL_PER_ITEM)?;
        let _reads = self.reading.begin()?;
        let mut file = self.folder(root)?.open_file(&path).map_err(refusal)?;
        let length = length.min(self.message_limit);
        let mut stop = None;
        let found = read_part(&mut file, offset as u64, length, |next| {
            stop = self
                .cancelled()
                .and_then(|()| self.charge(fuel_for(next as u64)))
                .err();
            stop.is_some()
        });
        match stop {
            Some(stop) => Err(stop),
            None => found.map_err(refusal),
        }
    }

    /// Checks that the user asked for the call, which shows nothing yet.
    pub(super) fn can_show(&self) -> Answer<()> {
        if self.purpose != Purpose::User {
            return Err(Refusal::new(
                Status::Denied,
                strings::reason::NOT_ASKED_BY_THE_USER.to_owned(),
            ));
        }
        if self.transaction.showing.is_some() {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::SHOWS_ALREADY.to_owned(),
            ));
        }
        Ok(())
    }

    pub(super) fn document_open(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        self.can_show()?;
        let invalid = |reason: &str| Err(Refusal::new(Status::InvalidArgument, reason.to_owned()));
        let input = json::parse(utf8(input)?)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_DOCUMENT_OPEN, input);
        let root = json_handle(&fields.string("root")?)?;
        let path = relative(&fields.string("path")?)?;
        let line = fields.count("line")?;
        let (column, length) = (fields.count("column")?, fields.count("length")?);
        fields.end()?;
        if line == 0 && (column, length) != (0, 0) {
            return invalid(strings::reason::PLACE_WITHOUT_LINE);
        }
        self.charge(FUEL_PER_ITEM)?;
        let folder = self.folder(root)?;
        let _reads = self.reading.begin()?;
        // Now, so nothing that takes its place later is shown.
        let file = folder.open_file(&path).map_err(refusal)?;
        self.transaction.showing = Some(Showing::File(Opening {
            path: path.under(folder.path()),
            file,
            place: line.checked_sub(1).map(|line| TextPlace {
                line,
                column,
                length,
            }),
        }));
        Ok(b"{}".to_vec())
    }

    /// The folder that the plugin knows by `root`.
    fn folder(&self, root: u64) -> Answer<Arc<Folder>> {
        let root = self.roots.find(self.plugin, root).ok_or_else(|| {
            Refusal::new(Status::StaleHandle, strings::reason::STALE_ROOT.to_owned())
        })?;
        root.folder.ok_or_else(|| {
            Refusal::new(
                Status::NotFound,
                strings::reason::folder_missing(&root.path.display()),
            )
        })
    }
}

fn relative(path: &str) -> Answer<RelativePath> {
    RelativePath::new(path).ok_or_else(|| {
        Refusal::new(
            Status::InvalidArgument,
            strings::reason::no_relative_path(&format_args!("{path:?}")),
        )
    })
}

fn refusal(problem: Problem) -> Refusal {
    let (status, reason) = match problem {
        Problem::Link => (Status::Denied, strings::reason::PATH_HAS_LINK.to_owned()),
        Problem::WrongKind => (
            Status::InvalidArgument,
            strings::reason::WRONG_KIND_OF_ENTRY.to_owned(),
        ),
        Problem::Stopped => (
            Status::Cancelled,
            strings::reason::CALL_CANCELLED.to_owned(),
        ),
        Problem::System(error) => {
            let status = match error.kind() {
                ErrorKind::NotFound | ErrorKind::InvalidFilename => Status::NotFound,
                _ => Status::Denied,
            };
            (status, error.to_string())
        }
    };
    Refusal::new(status, reason)
}
