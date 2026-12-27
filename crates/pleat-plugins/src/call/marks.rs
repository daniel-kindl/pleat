//! How a highlighter goes through a long text in steps (section 11.10): the
//! marks from which it can go on.

use pleat_kernel::TextStorage;
use pleat_plugin_api::{MAX_MARK_STATE, MAX_MARKS, Refusal, Status};
use pleat_strings::plugins as strings;

use super::{Answer, Call, FUEL_PER_ITEM, Transaction, utf8};
use crate::json::{self, Value};
use crate::manifest::{Fields, bad};

/// A place in a text from which a highlighter can go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// The first byte that the highlighter did not go over.
    pub offset: usize,
    /// How much of the text, from its beginning, says what is here. It can be
    /// more than the text has: then its end does too.
    pub seen: usize,
    /// What the highlighter wrote down about the text before it.
    pub state: String,
}

/// What the highlighter that runs was asked.
#[derive(Debug)]
pub struct Highlighting {
    /// The index of its plugin. The plugin of a service that it calls is
    /// another one.
    pub plugin: usize,
    /// How many styles it has.
    pub styles: usize,
    /// The first byte of the part.
    pub start: usize,
    /// Where it can go on, if not at the beginning of the text.
    pub resumed: Option<Mark>,
    /// It has kept its marks.
    pub has_kept: bool,
}

impl Highlighting {
    fn resumed_at(&self) -> usize {
        self.resumed.as_ref().map_or(0, |mark| mark.offset)
    }
}

impl Transaction {
    /// Checks that a highlighter that wants to go on gave no colors yet and came
    /// nearer to its part: otherwise the questions would have no end.
    pub(super) fn check_steps(&self) -> Answer<()> {
        let Some(asked) = self.highlighting.as_ref().filter(|_| self.found.again) else {
            return Ok(());
        };
        let is_nearer =
            |mark: &Mark| asked.resumed_at() < mark.offset && mark.offset <= asked.start;
        if self.found.spans.is_empty() && self.found.marks.iter().any(is_nearer) {
            return Ok(());
        }
        Err(Refusal::new(
            Status::InvalidArgument,
            strings::reason::GOES_NOT_ON.to_owned(),
        ))
    }
}

impl Call {
    /// What the highlighter of this call was asked.
    fn highlighting(&mut self) -> Answer<&mut Highlighting> {
        let plugin = self.plugin;
        let asked = self.transaction.highlighting.as_mut();
        asked.filter(|asked| asked.plugin == plugin).ok_or_else(|| {
            Refusal::new(
                Status::Unsupported,
                strings::reason::NO_HIGHLIGHTER.to_owned(),
            )
        })
    }

    pub(super) fn highlight_resume(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let asked = self.highlighting()?;
        let object = json::parse(utf8(input)?)?;
        Fields::new(strings::reason::INPUT_OF_HIGHLIGHT_RESUME, object).end()?;
        let state = asked.resumed.as_ref().map(|mark| json::string(&mark.state));
        let state = state.as_deref().unwrap_or("null");
        let offset = asked.resumed_at();
        Ok(format!(r#"{{"offset":{offset},"state":{state}}}"#).into_bytes())
    }

    pub(super) fn highlight_keep(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        if self.highlighting()?.has_kept {
            return Err(Refusal::new(
                Status::InvalidArgument,
                strings::reason::KEEPS_TWICE.to_owned(),
            ));
        }
        let object = json::parse(utf8(input)?)?;
        let mut fields = Fields::new(strings::reason::INPUT_OF_HIGHLIGHT_KEEP, object);
        let (marks, again) = (fields.required("marks")?, fields.required("again")?);
        fields.end()?;
        let Value::Bool(again) = again else {
            return Err(bad(strings::reason::AGAIN_NO_BOOLEAN.to_owned()));
        };
        let Value::Array(marks) = marks else {
            return Err(bad(strings::reason::no_array(&"marks")));
        };
        if marks.len() > MAX_MARKS {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::too_many_marks(&MAX_MARKS),
            ));
        }
        self.charge(marks.len() as u64 * FUEL_PER_ITEM)?;
        let marks = marks.into_iter().map(mark).collect::<Answer<Vec<_>>>()?;
        let document = self.transaction.document.as_ref();
        let mut before = None;
        for (index, mark) in marks.iter().enumerate() {
            let is_place = document.is_some_and(|document| {
                mark.offset <= document.text.len() && document.text.is_char_boundary(mark.offset)
            });
            if !is_place || before >= Some(mark.offset) || mark.seen < mark.offset {
                return Err(Refusal::new(
                    Status::InvalidArgument,
                    strings::reason::misplaced_mark(&index),
                ));
            }
            before = Some(mark.offset);
        }
        self.highlighting()?.has_kept = true;
        self.transaction.found.marks = marks;
        self.transaction.found.again = again;
        Ok(b"{}".to_vec())
    }
}

fn mark(value: Value) -> Answer<Mark> {
    let Value::Object(object) = value else {
        return Err(bad(strings::reason::MARK_NO_OBJECT.to_owned()));
    };
    let mut fields = Fields::new(strings::reason::A_MARK, object);
    let mut place = |key: &str| match fields.required(key)? {
        Value::Integer(place) => usize::try_from(place)
            .map_err(|_| Refusal::new(Status::InvalidArgument, strings::reason::negative(&key))),
        _ => Err(bad(strings::reason::no_integer(&key))),
    };
    let (offset, seen) = (place("offset")?, place("seen")?);
    let state = fields.string("state")?;
    fields.end()?;
    if state.len() > MAX_MARK_STATE {
        return Err(Refusal::new(
            Status::LimitExceeded,
            strings::reason::state_too_long(&MAX_MARK_STATE),
        ));
    }
    Ok(Mark {
        offset,
        seen,
        state,
    })
}
