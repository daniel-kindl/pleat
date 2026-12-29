//! What a renderer answers about the parts of a document (section 11.15).

use pleat_kernel::TextStorage;
use pleat_plugin_api::{
    MAX_PART_LENGTH, MAX_PART_NAME_LENGTH, MAX_PART_NAMES, MAX_PART_STATE, MAX_PARTS, Refusal,
    Status,
};
use pleat_strings::plugins as strings;

use super::{Answer, Call, FUEL_PER_ITEM, utf8};
use crate::json::{self, Value};
use crate::manifest::{Fields, bad, strings};
use crate::parts::{Part, PartAnswer};

impl Call {
    /// Stages the output of an `outline` invocation, if its parts can be ones of
    /// the document.
    pub(super) fn outline_output(&mut self, output: &[u8]) -> Answer<()> {
        let object = json::parse(utf8(output)?)?;
        let mut fields = Fields::new(strings::reason::ANSWER_OF_OUTLINE, object);
        let parts = fields.required("parts")?;
        fields.end()?;
        let Value::Array(parts) = parts else {
            return Err(bad(strings::reason::no_array(&"parts")));
        };
        if parts.is_empty() {
            return Err(invalid(strings::reason::NO_PARTS.to_owned()));
        }
        if parts.len() > MAX_PARTS {
            return Err(too_much(strings::reason::too_many_parts(&MAX_PARTS)));
        }
        self.charge(parts.len() as u64 * FUEL_PER_ITEM)?;
        let mut read = Vec::with_capacity(parts.len());
        for (index, value) in parts.into_iter().enumerate() {
            let part = part(index, value)?;
            self.charge((part.defines.len() + part.uses.len()) as u64 * FUEL_PER_ITEM)?;
            read.push(part);
        }
        self.check_places(&read)?;
        self.transaction.answer = Some(PartAnswer::Outline(read));
        Ok(())
    }

    /// Checks that the parts follow each other in the text and stop where Pleat
    /// knows how it goes on.
    fn check_places(&self, parts: &[Part]) -> Answer<()> {
        let asked = self.transaction.outline.as_ref();
        let document = self.transaction.document.as_ref();
        let (Some(asked), Some(document)) = (asked, document) else {
            unreachable!("an outline is about a document");
        };
        let text = &document.text;
        let mut ends = asked.ends.iter().peekable();
        let mut start = asked.start.offset;
        for (index, part) in parts.iter().enumerate() {
            let end = start + part.length;
            if (part.length == 0 && text.len() > 0)
                || end > text.len()
                || !text.is_char_boundary(end)
                || (index > 0 && start == text.len())
            {
                return Err(invalid(strings::reason::misplaced_part(&index)));
            }
            // What is added at the end belongs to the last part.
            if part.seen < part.length || (end == text.len() && part.seen == part.length) {
                return Err(invalid(strings::reason::saw_too_little(&index)));
            }
            while ends.next_if(|known| known.offset < end).is_some() {}
            let is_known = ends
                .peek()
                .is_some_and(|known| known.offset == end && known.state == part.state);
            if is_known && index + 1 < parts.len() {
                return Err(invalid(strings::reason::goes_past_a_part(&index)));
            }
            start = end;
        }
        Ok(())
    }
}

/// Reads the part `index` of an answer.
fn part(index: usize, value: Value) -> Answer<Part> {
    let Value::Object(object) = value else {
        return Err(bad(strings::reason::PART_NO_OBJECT.to_owned()));
    };
    let mut fields = Fields::new(strings::reason::A_PART, object);
    let (length, seen) = (fields.count("length")?, fields.count("seen")?);
    let state = match fields.required("state")? {
        Value::Null => None,
        Value::String(state) => Some(state),
        _ => return Err(bad(strings::reason::STATE_NO_TEXT.to_owned())),
    };
    let (defines, uses) = (fields.required("defines")?, fields.required("uses")?);
    fields.end()?;
    let no_object = || bad(strings::reason::names_no_object(&index));
    let Value::Object(defines) = defines else {
        return Err(no_object());
    };
    let uses = strings("uses", uses)?;
    if length > MAX_PART_LENGTH {
        return Err(too_much(strings::reason::part_too_long(
            &index,
            &MAX_PART_LENGTH,
        )));
    }
    if state.as_ref().map_or(0, String::len) > MAX_PART_STATE {
        return Err(too_much(strings::reason::part_state_too_long(
            &index,
            &MAX_PART_STATE,
        )));
    }
    if defines.len().max(uses.len()) > MAX_PART_NAMES {
        return Err(too_much(strings::reason::too_many_part_names(
            &index,
            &MAX_PART_NAMES,
        )));
    }
    let defines = defines.into_iter().map(|(name, value)| match value {
        Value::String(value) => Ok((name, value)),
        _ => Err(no_object()),
    });
    let defines = defines.collect::<Answer<Vec<_>>>()?;
    let names = defines.iter().flat_map(|(name, value)| [name, value]);
    if names
        .chain(&uses)
        .any(|text| text.len() > MAX_PART_NAME_LENGTH)
    {
        return Err(too_much(strings::reason::part_name_too_long(
            &index,
            &MAX_PART_NAME_LENGTH,
        )));
    }
    Ok(Part {
        length,
        seen,
        state,
        defines,
        uses,
    })
}

fn invalid(reason: String) -> Refusal {
    Refusal::new(Status::InvalidArgument, reason)
}

fn too_much(reason: String) -> Refusal {
    Refusal::new(Status::LimitExceeded, reason)
}
