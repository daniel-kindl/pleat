//! The document as a call sees it, and the requests that read and edit it
//! (section 8.5).

use std::collections::HashSet;
use std::ops::Range as ByteRange;

use pleat_kernel::{Buffer, EditError, RopeStorage, TextStorage};
use pleat_plugin_api::{
    Edit, EditResult, Highlight, HighlightSpan, Items, Range, Record, Refusal, Status, TextChunk,
    edit_text_size, read_items, write_batch,
};
use pleat_strings::plugins as strings;

use super::messages::json_handle;
use super::{Answer, Call, FUEL_PER_ITEM, fuel_for, item, utf8};
use crate::manifest::Fields;
use crate::{Showing, StyledRange, json};

/// The size of a batch without items.
const BATCH_SIZE: usize = 24;

/// The active document as one call sees it: a snapshot with the staged edits.
#[derive(Debug)]
pub struct Document {
    /// The plugin's handle, if it received one.
    pub(super) handle: Option<u64>,
    /// The buffer's revision when the call began.
    base: u64,
    pub(super) text: RopeStorage,
    /// The staged replacements, each in the text after the ones before it.
    pub(super) staged: Vec<(ByteRange<usize>, String)>,
}

impl Document {
    pub fn new(handle: impl Into<Option<u64>>, buffer: &Buffer) -> Self {
        Self {
            handle: handle.into(),
            base: buffer.revision(),
            text: buffer.storage().clone(),
            staged: Vec::new(),
        }
    }

    /// The revision the call sees. The ABI's revisions are never 0 and the
    /// buffer's start there, so they are one higher. All staged edits
    /// together become one new revision.
    pub fn revision(&self) -> u64 {
        self.base + 1 + u64::from(!self.staged.is_empty())
    }

    /// Whether the buffer still has the text that the call began with.
    pub fn is_current(&self, buffer: &Buffer) -> bool {
        buffer.revision() == self.base
    }

    pub const fn is_edited(&self) -> bool {
        !self.staged.is_empty()
    }

    /// Applies the staged edits to the buffer as one undo step, unless the
    /// buffer changed since the call began.
    pub fn commit(self, buffer: &mut Buffer) -> Result<(), Refusal> {
        if buffer.revision() != self.base {
            return Err(Refusal::new(
                Status::StaleRevision,
                strings::reason::DOCUMENT_CHANGED.to_owned(),
            ));
        }
        buffer
            .replace_all(self.staged)
            .map_err(|error| Refusal::new(Status::Internal, error.to_string()))
    }

    /// Checks the handle and the revision of a request.
    pub(super) fn check(&self, handle: u64, revision: u64) -> Result<(), Refusal> {
        if Some(handle) != self.handle {
            return Err(stale_document());
        }
        if revision != self.revision() {
            return Err(Refusal::new(
                Status::StaleRevision,
                strings::reason::other_revision(&revision, &self.revision()),
            ));
        }
        Ok(())
    }

    /// `offset` if it is a character boundary of the text.
    fn boundary(&self, offset: u64) -> Result<usize, Refusal> {
        let invalid = |error: &EditError| Refusal::new(Status::InvalidArgument, error.to_string());
        let len = self.text.len();
        let offset = usize::try_from(offset).unwrap_or(usize::MAX);
        if offset > len {
            return Err(invalid(&EditError::OutOfBounds { offset, len }));
        }
        if !self.text.is_char_boundary(offset) {
            return Err(invalid(&EditError::NotCharBoundary { offset }));
        }
        Ok(offset)
    }

    /// What `range` holds of the text, at most `room` bytes.
    fn clamp(&self, range: &Range, room: usize) -> Result<ByteRange<usize>, Refusal> {
        let start = self.boundary(range.start)?;
        let end = usize::try_from(range.end).unwrap_or(usize::MAX);
        let mut end = end.min(self.text.len()).min(start.saturating_add(room));
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        Ok(start..end)
    }

    /// The chunk with the text at `place`.
    fn read(&self, place: ByteRange<usize>) -> Vec<u8> {
        let chunk = TextChunk {
            document: self.handle.unwrap_or(0),
            revision: self.revision(),
            start: place.start as u64,
            length: self.text.len() as u64,
            text: &self.text.slice(place),
        };
        chunk.write()
    }

    /// The replacements of `edit`, from the last to the first, so each is
    /// right in the text after the ones before it.
    fn replacements(&self, edit: &Edit) -> Result<Vec<(ByteRange<usize>, String)>, Refusal> {
        self.check(edit.document, edit.base_revision)?;
        let entries = edit.replacements.iter().rev();
        entries
            .map(|entry| {
                let range = self.boundary(entry.start)?..self.boundary(entry.end)?;
                Ok((range, entry.text.to_owned()))
            })
            .collect()
    }

    /// Stages checked replacements. One that keeps the text as it was stages
    /// nothing, as in the buffer, so the revision is the one after a commit.
    fn stage(&mut self, replacements: Vec<(ByteRange<usize>, String)>) -> EditResult {
        for (range, text) in replacements {
            // The length first: a copy of a long range would cost no fuel.
            if range.len() != text.len() || self.text.slice(range.clone()) != text {
                self.text.splice(range.clone(), &text);
                self.staged.push((range, text));
            }
        }
        EditResult {
            document: self.handle.unwrap_or(0),
            revision: self.revision(),
        }
    }
}

pub fn stale_document() -> Refusal {
    Refusal::new(
        Status::StaleHandle,
        strings::reason::STALE_DOCUMENT.to_owned(),
    )
}

impl Call {
    pub(super) fn text_read(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let Items { items, batch } = read_items::<Range>(input)?;
        self.charge(items.len() as u64 * FUEL_PER_ITEM)?;
        let in_batch = |index| move |refusal: Refusal| item(batch, index, refusal);
        let document = self.transaction.document.as_ref();
        for (index, range) in items.iter().enumerate() {
            let document = document.ok_or_else(stale_document);
            document
                .and_then(|document| {
                    // Revision 0 asks for the one the call sees.
                    let revision = match range.revision {
                        0 => document.revision(),
                        revision => revision,
                    };
                    document.check(range.document, revision)
                })
                .map_err(in_batch(index))?;
        }
        let document = document.ok_or_else(stale_document)?;
        // Every item gets its fixed part; the text shares the rest in order.
        let fixed = if batch { BATCH_SIZE } else { 0 } + items.len() * TextChunk::EMPTY_SIZE;
        // In a batch every item is a multiple of 8, so the room is one too and
        // the padding always fits.
        let limit = if batch {
            self.message_limit / 8 * 8
        } else {
            self.message_limit
        };
        let mut room = limit.checked_sub(fixed).ok_or_else(|| {
            Refusal::new(
                Status::LimitExceeded,
                strings::reason::no_room_for_text(&self.message_limit),
            )
        })?;
        let mut places = Vec::new();
        for (index, range) in items.iter().enumerate() {
            let place = document.clamp(range, room).map_err(in_batch(index))?;
            // The padding of an item counts too.
            room = room.saturating_sub(place.len().next_multiple_of(8));
            places.push(place);
        }
        // Nothing is read before all ranges are right and the result is paid
        // for.
        self.charge(fuel_for((limit - room) as u64))?;
        let document = self.transaction.document.as_ref();
        let document = document.ok_or_else(stale_document)?;
        let chunks = places.into_iter().map(|place| document.read(place));
        Ok(answer_items(batch, TextChunk::MAGIC, chunks.collect()))
    }

    pub(super) fn document_select(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        self.can_show()?;
        let input = json::parse(utf8(input)?)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_DOCUMENT_SELECT, input);
        let handle = json_handle(&fields.string("document")?)?;
        let revision = fields.count("revision")? as u64;
        let (start, end) = (fields.count("start")? as u64, fields.count("end")? as u64);
        fields.end()?;
        self.charge(FUEL_PER_ITEM)?;
        let document = self.transaction.document.as_ref();
        let document = document.ok_or_else(stale_document)?;
        document.check(handle, revision)?;
        let range = document.boundary(start)?..document.boundary(end)?;
        if range.start > range.end {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::RANGE_BACKWARD.to_owned(),
            ));
        }
        self.transaction.showing = Some(Showing::Range(range));
        self.transaction.selected_at = Some(revision);
        Ok(b"{}".to_vec())
    }

    pub(super) fn edit(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        // Texts may overlap, so they can be far longer than the input, which
        // is paid for.
        let more = edit_text_size(input).saturating_sub(input.len() as u64);
        self.charge(fuel_for(more))?;
        let Items { items, batch } = read_items::<Edit>(input)?;
        let replacements = items.iter().map(|edit| edit.replacements.len() as u64);
        self.charge(replacements.sum::<u64>() * FUEL_PER_ITEM)?;
        let mut documents = HashSet::new();
        for (index, edit) in items.iter().enumerate() {
            if !documents.insert(edit.document) {
                let twice = strings::reason::DOCUMENT_TWICE.to_owned();
                return Err(Refusal::new(Status::InvalidArgument, twice).in_item(index));
            }
        }
        // All items are checked before the first one is staged.
        let document = self.transaction.document.as_mut();
        let document = document.ok_or_else(|| item(batch, 0, stale_document()))?;
        let mut checked = Vec::new();
        for (index, edit) in items.iter().enumerate() {
            let replacements = document.replacements(edit);
            checked.push(replacements.map_err(|refusal| item(batch, index, refusal))?);
        }
        let results = checked
            .into_iter()
            .map(|replacements| document.stage(replacements).write());
        Ok(answer_items(batch, EditResult::MAGIC, results.collect()))
    }

    /// Stages `output`, the edit that a transform wrote, like the input of an
    /// `edit` request (section 8.6).
    pub(super) fn edit_output(&mut self, output: &[u8]) -> Answer<()> {
        // Not a batch, which a request may be.
        if !output.starts_with(&Edit::MAGIC) {
            return Edit::read(output).map(drop);
        }
        self.edit(output).map(drop)
    }

    /// Stages the spans that a highlighter wrote, for the text that it
    /// received.
    pub(super) fn highlight_output(&mut self, output: &[u8]) -> Answer<()> {
        let highlight = Highlight::read(output)?;
        self.charge(highlight.spans.len() as u64 * FUEL_PER_ITEM)?;
        let asked = self.transaction.highlighting.as_ref();
        let styles = asked.map_or(0, |asked| asked.styles);
        let mut known = Vec::new();
        for (index, &HighlightSpan { style, .. }) in highlight.spans.iter().enumerate() {
            let style = usize::try_from(style).unwrap_or(usize::MAX);
            if style >= styles {
                return Err(Refusal::new(
                    Status::InvalidArgument,
                    strings::reason::unknown_span_style(&index, &style, &styles),
                ));
            }
            known.push(style);
        }
        let document = self.transaction.document.as_ref();
        let document = document.ok_or_else(stale_document)?;
        document.check(highlight.document, highlight.revision)?;
        if !document.staged.is_empty() {
            return Err(Refusal::new(
                Status::StaleRevision,
                strings::reason::HIGHLIGHTER_EDITED.to_owned(),
            ));
        }
        let spans = highlight.spans.iter().zip(known).map(|(span, style)| {
            Ok(StyledRange {
                range: document.boundary(span.start)?..document.boundary(span.end)?,
                style,
            })
        });
        self.transaction.found.spans = spans.collect::<Answer<_>>()?;
        self.transaction.check_steps()
    }
}

/// The result of a request that takes one record or a batch.
fn answer_items(batch: bool, magic: [u8; 4], items: Vec<Vec<u8>>) -> Vec<u8> {
    if batch {
        write_batch(magic, &items)
    } else {
        items.into_iter().next().unwrap_or_default()
    }
}
