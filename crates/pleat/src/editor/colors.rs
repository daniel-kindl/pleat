//! The colors of the text from the highlighters of plugins (plan increment
//! 12k, spec R-035).
//!
//! After a frame that shows text without its colors, the view asks the
//! highlighter for the visible lines, on the pool of the windows. Until the
//! answer the old colors stay and move with the edits.
//!
//! A highlighter need not reach the lines in one call: it leaves marks in the
//! text and is asked again. A long part is asked for in pieces.

use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use gpui::{App, Context, Rgba, SharedString, Window};
use pleat_plugins::{Highlighted, Highlighter, PluginError, StyledRange, Trigger};

use super::Editor;
use super::color_marks::{Marks, SPACING};
use crate::theme;

/// The document and the revision of a text, as [`Editor::content_key`].
type TextKey = (u64, u64);

/// A part of the text and the theme token of its color.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Span {
    range: Range<usize>,
    token: SharedString,
}

/// A highlighter for a document. After Save As a document can have another one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Subject {
    /// The host that runs it, as in [`Offer`].
    host: u64,
    highlighter: String,
    document: u64,
}

/// What a highlighter was asked and has not answered.
struct Asked {
    tag: u64,
    of: Subject,
    text: TextKey,
    range: Range<usize>,
    /// The part that is needed: the answer can end before it does.
    whole: Range<usize>,
    /// The tokens of its styles.
    tokens: Rc<[SharedString]>,
}

/// A question whose colors are of no use any more.
#[derive(Debug, PartialEq, Eq)]
struct Cancelled {
    tag: u64,
    of: Subject,
}

/// The language of a document, which the plugins of the window decide.
struct Known {
    /// The name of the file; none for an untitled document.
    name: Option<String>,
    /// What the plugins had then.
    offer: Offer,
    /// The plugins for the language were started. Else the highlighter is one of
    /// those that run, since the document was not shown.
    is_learned: bool,
    language: Option<String>,
    /// The highlighter for the language, and the tokens of its styles.
    highlighter: Option<(String, Rc<[SharedString]>)>,
}

/// Says that the plugins of a window may know other languages than before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Offer {
    /// Counts the hosts of the window.
    pub host: u64,
    /// Counts the changes of their configuration.
    pub configuration: u64,
    pub file_types: usize,
    pub highlighters: usize,
}

/// The colors of one document.
#[derive(Default)]
pub(super) struct Colors {
    known: Option<Known>,
    /// The host that the marks and the question are of, and its configuration.
    host: Option<(u64, u64)>,
    /// The text that `spans` fits, once there is one.
    text: Option<TextKey>,
    len: usize,
    /// Sorted, and no two overlap.
    spans: Vec<Span>,
    /// The part of the text whose colors are not a guess.
    covered: Option<Range<usize>>,
    /// It ends before the part that is needed.
    is_cut: bool,
    /// Where the highlighter can go on in the text.
    marks: Marks,
    /// The text changed since the last answer.
    is_edited: bool,
    asked: Option<Asked>,
    /// The cancelled questions that did not end yet. One can still stop its
    /// plugin.
    cancelled: Vec<Cancelled>,
    /// The last part that a highlighter was asked for, for the smoke driver.
    last_range: Range<usize>,
    /// The plugin of the highlighter runs something else.
    waits: bool,
    /// The highlighter failed for this text.
    refused: Option<TextKey>,
    /// The highlighters that failed so that their plugin stopped. They are not
    /// tried again.
    given_up: Vec<Subject>,
}

fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

impl Colors {
    /// The highlighter for `document`, if its language has one.
    fn subject(&self, document: u64) -> Option<Subject> {
        let known = self.known.as_ref()?;
        let (highlighter, _) = known.highlighter.as_ref()?;
        Some(Subject {
            host: known.offer.host,
            highlighter: highlighter.clone(),
            document,
        })
    }

    /// Whether the plugins are not those that the colors are of.
    fn is_behind(&self, offer: Offer) -> bool {
        let known = self.known.as_ref();
        self.host != Some((offer.host, offer.configuration))
            || known.is_some_and(|known| known.offer != offer)
    }

    /// Follows the host that runs now: the plugins of another one, or with other
    /// settings, did not leave the marks and may give other colors. The old ones stay
    /// until then. Returns the tag of a question that is of no use any more.
    fn follow_host(&mut self, offer: Offer) -> Option<u64> {
        let new = (offer.host, offer.configuration);
        let old = self.host.replace(new);
        if old == Some(new) {
            return None;
        }
        self.marks = Marks::default();
        self.covered = None;
        self.is_cut = false;
        self.refused = None;
        self.waits = false;
        if old.is_some_and(|(host, _)| host == offer.host) {
            return self.cancel();
        }
        // Its answer never comes.
        self.asked = None;
        None
    }

    /// Follows the highlighters that run now, for a document that is not shown: only
    /// the shown one may start a plugin. `choose` finds the one for a language.
    /// Returns whether it is another one than before.
    fn follow_offer(
        &mut self,
        offer: Offer,
        choose: impl FnOnce(&str) -> Option<(String, Rc<[SharedString]>)>,
    ) -> bool {
        let Some(known) = self.known.as_mut().filter(|known| known.offer != offer) else {
            return false;
        };
        let highlighter = known.language.as_deref().and_then(choose);
        let is_same = known.highlighter == highlighter;
        known.offer = offer;
        known.highlighter = highlighter;
        known.is_learned = false;
        if !is_same {
            self.clear();
        }
        !is_same
    }

    /// Follows the text to `text` with `len` bytes, whose caret is at `caret`.
    fn follow(&mut self, text: TextKey, len: usize, caret: usize) {
        if self.text == Some(text) {
            return;
        }
        if self.text.is_some_and(|old| old.0 == text.0) {
            self.move_spans(len, caret);
            self.is_edited = true;
        } else {
            self.spans.clear();
            self.marks = Marks::default();
            self.is_edited = false;
        }
        self.covered = None;
        self.is_cut = false;
        self.text = Some(text);
        self.len = len;
    }

    /// Moves the colors with an edit that ended at the caret, as typing does.
    /// After another edit the guess is wrong until the next answer.
    fn move_spans(&mut self, len: usize, caret: usize) {
        let inserted = len.saturating_sub(self.len);
        let deleted = self.len.saturating_sub(len);
        let start = caret.saturating_sub(inserted);
        let end = start + deleted;
        let moved = |offset: usize| {
            if offset >= end {
                offset - deleted + inserted
            } else {
                offset.min(start)
            }
        };
        for span in &mut self.spans {
            // Text at its start is not in it, text at its end is.
            let Range { start, end } = span.range;
            span.range = moved(start).min(len)..moved(end).min(len);
        }
        self.spans.retain(|span| !span.range.is_empty());
    }

    /// The part to ask for, if the frame that shows `visible` lacks colors.
    /// `around` has more lines, for a scroll.
    fn wanted(&self, visible: Range<usize>, around: Range<usize>) -> Option<Range<usize>> {
        let asked = self.asked.as_ref();
        let asked = asked.filter(|asked| self.text == Some(asked.text));
        let asked = asked.map(|asked| self.joined(&asked.range));
        let mut known = self.covered.iter().chain(&asked);
        let has_all = known.any(|known| contains(known, &visible));
        if has_all || self.waits || (self.refused.is_some() && self.refused == self.text) {
            None
        } else if self.is_edited {
            Some(visible)
        } else {
            Some(around)
        }
    }

    /// What is known with the colors of `range`: also what is before it, if
    /// that was cut there.
    fn joined(&self, range: &Range<usize>) -> Range<usize> {
        let before = self.covered.as_ref().filter(|_| self.is_cut);
        let before = before.filter(|before| before.end == range.start);
        before.map_or(range.start, |before| before.start)..range.end
    }

    /// What to ask for next to get the colors of `whole`.
    fn rest_of(&self, whole: &Range<usize>) -> Range<usize> {
        let known = self.covered.as_ref().filter(|_| self.is_cut);
        let known = known.filter(|known| (known.start..known.end).contains(&whole.start));
        known.map_or(whole.start, |known| known.end)..whole.end
    }

    /// Takes the answer to what was `asked`, which is about `new`, unless the
    /// text is another one. Returns whether there are new colors.
    fn show(&mut self, asked: &Asked, new: Range<usize>, answer: &[StyledRange]) -> bool {
        if self.text != Some(asked.text) {
            return false;
        }
        let mut covered = self.joined(&new);
        // What was scrolled away.
        covered.start = covered.start.max(asked.whole.start.min(new.start));
        // What a short scroll shows until the next answer.
        let more = new.len();
        let near = covered.start.saturating_sub(more)..new.end.saturating_add(more);
        let part = |span: &Span, of: Range<usize>| {
            let range = span.range.start.max(of.start)..span.range.end.min(of.end);
            let token = span.token.clone();
            (!range.is_empty()).then_some(Span { range, token })
        };
        let before = self.spans.iter();
        let before = before.filter_map(|span| part(span, near.start..new.start));
        let after = self.spans.iter();
        let after = after.filter_map(|span| part(span, new.end..near.end));
        let answer = answer.iter().filter_map(|styled| {
            let token = asked.tokens.get(styled.style)?.clone();
            let range = styled.range.clone();
            part(&Span { range, token }, new.clone())
        });
        self.spans = before.chain(answer).chain(after).collect();
        self.covered = Some(covered);
        self.is_cut = new.end < asked.whole.end;
        self.is_edited &= self.is_cut;
        true
    }

    /// The colors of the part `range` of the text `text`, from its start.
    fn within(
        &self,
        text: TextKey,
        range: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, &SharedString)> {
        let first = self.spans.partition_point(|s| s.range.end <= range.start);
        let spans = if self.text == Some(text) {
            &self.spans[first..]
        } else {
            &[]
        };
        let spans = spans.iter();
        let spans = spans.take_while(move |span| span.range.start < range.end);
        spans.map(move |span| {
            let start = span.range.start.max(range.start) - range.start;
            (
                start..span.range.end.min(range.end) - range.start,
                &span.token,
            )
        })
    }

    /// Forgets what the highlighter was asked, and returns the tag of it.
    fn cancel(&mut self) -> Option<u64> {
        let Asked { tag, of, .. } = self.asked.take()?;
        self.cancelled.retain(|old| old.of.host == of.host);
        self.cancelled.push(Cancelled { tag, of });
        Some(tag)
    }

    /// Does not ask this highlighter again.
    fn give_up(&mut self, of: Subject) {
        self.given_up.retain(|old| old.host == of.host);
        if !self.given_up.contains(&of) {
            self.given_up.push(of);
        }
    }

    /// Follows the ends of cancelled questions. Their colors are of no use, but
    /// one that stopped the plugin counts as any other.
    fn end_cancelled(&mut self, answers: &[Highlighted]) {
        for answer in answers {
            let place = self.cancelled.iter().position(|old| old.tag == answer.tag);
            let Some(old) = place.map(|place| self.cancelled.swap_remove(place)) else {
                continue;
            };
            if matches!(&answer.result, Some(Err(error)) if error.stopped_plugin()) {
                self.give_up(old.of);
            }
        }
    }

    /// Forgets all but the language and what went wrong.
    fn clear(&mut self) {
        self.cancel();
        *self = Self {
            known: self.known.take(),
            host: self.host,
            given_up: std::mem::take(&mut self.given_up),
            cancelled: std::mem::take(&mut self.cancelled),
            ..Self::default()
        };
    }
}

/// The highlighter for `language`: of several, the one with the lowest
/// identifier.
fn choose<'a>(all: &[&'a Highlighter], language: &str) -> Option<&'a Highlighter> {
    let all = all.iter().copied();
    let knows = |h: &&Highlighter| h.languages.iter().any(|known| known == language);
    all.filter(knows).min_by(|a, b| a.id.cmp(&b.id))
}

/// The identifier of the highlighter for `language`, and the tokens of its styles.
fn chosen(all: &[&Highlighter], language: &str) -> Option<(String, Rc<[SharedString]>)> {
    let chosen = choose(all, language)?;
    let tokens = chosen.styles.iter().map(SharedString::from).collect();
    Some((chosen.id.clone(), tokens))
}

impl Editor {
    /// The language of the document, if a plugin of the window knows one.
    pub(super) fn language(&self) -> Option<&str> {
        self.colors.known.as_ref()?.language.as_deref()
    }

    /// The colors of the line at `range`, from its start.
    pub(super) fn colors_of(&self, range: Range<usize>, cx: &App) -> Vec<(Range<usize>, Rgba)> {
        let parts = self.colors.within(self.content_key(), range);
        // A theme need not have a token of a plugin.
        let parts = parts.filter_map(|(part, token)| Some((part, theme::named(token, cx)?)));
        parts.collect()
    }

    /// Moves the colors with an edit.
    pub(super) fn move_colors(&mut self) {
        let caret = self.buffer.selection().head();
        let (text, len) = (self.content_key(), self.buffer.len());
        if let Some(first) = self.buffer.take_first_change() {
            self.colors.marks.follow_change(first);
        }
        self.colors.follow(text, len, caret);
    }

    /// After a frame: asks for the colors that it lacks, once it is over.
    pub(super) fn complete_colors(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(offer) = self.tools.read(cx).offer() else {
            return;
        };
        // A pane beside the shown one follows other plugins too.
        if self.colors.is_behind(offer)
            || self.must_learn(offer, cx)
            || self.wanted_colors().is_some()
        {
            cx.defer_in(window, Self::ask_for_colors);
        }
    }

    /// Whether the language is not known, or may be another one now. Only the
    /// shown document finds it out: a plugin that starts may edit that one.
    fn must_learn(&self, offer: Offer, cx: &Context<Self>) -> bool {
        let known = self.colors.known.as_ref();
        self.tools.read(cx).shows(cx.entity_id())
            && known.is_none_or(|known| {
                !known.is_learned || known.offer != offer || known.name != self.file_name()
            })
    }

    fn file_name(&self) -> Option<String> {
        let name = self.path().and_then(Path::file_name)?;
        Some(name.to_string_lossy().into_owned())
    }

    /// The part to ask for, if the last frame lacks colors.
    fn wanted_colors(&self) -> Option<Range<usize>> {
        let subject = self.colors.subject(self.content_key().0)?;
        if self.colors.given_up.contains(&subject) {
            return None;
        }
        let (first, last) = self.visible_lines()?;
        let more = last - first + 1;
        let around = first.saturating_sub(more)..=last.saturating_add(more);
        let end = (*around.end()).min(self.buffer.line_count().saturating_sub(1));
        let part = |first, last| {
            let (first, last) = (
                self.buffer.line_range(first)?,
                self.buffer.line_range(last)?,
            );
            Some(first.start..last.end)
        };
        let (visible, around) = (part(first, last)?, part(*around.start(), end)?);
        self.colors.wanted(visible, around)
    }

    /// The first and the last line of the last frame, if it showed the text as
    /// it is now.
    fn visible_lines(&self) -> Option<(usize, usize)> {
        if self.has_preview() {
            return None;
        }
        let lines = &self.layout.as_ref()?.lines;
        let is_current = self.painted_content.0 == self.content_key();
        let (first, last) = (lines.first()?, lines.last()?);
        is_current.then_some((first.line, last.line))
    }

    /// Finds the language out, unless it is known.
    pub(super) fn learn_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offer = self.tools.read(cx).offer();
        if offer.is_some_and(|offer| self.must_learn(offer, cx)) {
            self.learn_language(window, cx);
        }
    }

    fn ask_for_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.learn_if_needed(window, cx);
        if let Some(offer) = self.tools.read(cx).offer() {
            let old = self.colors.follow_host(offer);
            let chosen = |language: &str| {
                let host = self.tools.read(cx).plugins.as_ref()?;
                chosen(&host.highlighters(), language)
            };
            if self.colors.follow_offer(offer, chosen) {
                cx.notify();
            }
            if let Some(old) = old {
                let tools = &self.tools;
                tools.update(cx, |tools, _| tools.cancel_highlight(old));
            }
        }
        self.move_colors();
        let Some(whole) = self.wanted_colors() else {
            return;
        };
        let range = self.colors.rest_of(&whole);
        let text = self.content_key();
        let Some(of) = self.colors.subject(text.0) else {
            return;
        };
        let old = self.colors.cancel();
        let Some(Known {
            language: Some(language),
            highlighter: Some((highlighter, tokens)),
            ..
        }) = &self.colors.known
        else {
            return;
        };
        let id = cx.entity_id();
        let is_read_only = self.is_read_only();
        let started = self.tools.update(cx, |tools, cx| {
            let asked = (highlighter.as_str(), language.as_str());
            let is_open = tools.shows(id) && !is_read_only;
            if let Some(old) = old {
                tools.cancel_highlight(old);
            }
            let mark = self.colors.marks.before(range.start).cloned();
            tools.start_highlight(asked, range.clone(), is_open, mark, &self.buffer, cx)
        });
        match started {
            Ok(tag) => {
                self.colors.last_range = range.clone();
                self.colors.asked = Some(Asked {
                    tag,
                    of,
                    text,
                    range,
                    whole,
                    tokens: Rc::clone(tokens),
                });
            }
            // What runs ends with a `JobEnded`.
            Err(PluginError::Busy) => self.colors.waits = true,
            Err(error) => self.give_up(&error, text, of),
        }
    }

    /// Finds the language and the highlighter of the document. That starts the
    /// plugins for them.
    fn learn_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.file_name();
        let mut language = None;
        let mut highlighter = None;
        if let Some(name) = &name {
            self.in_host_or_say(
                |host, buffer| {
                    language = host.language_of(name, buffer);
                    if let Some(language) = &language {
                        host.trigger(Trigger::Language(language), buffer);
                        highlighter = chosen(&host.highlighters(), language);
                    }
                },
                window,
                cx,
            );
        }
        // The plugins that started have more to offer.
        let Some(offer) = self.tools.read(cx).offer() else {
            return;
        };
        let known = Known {
            name,
            offer,
            is_learned: true,
            language,
            highlighter,
        };
        let old = self.colors.known.replace(known);
        let known = self.colors.known.as_ref();
        let is_same = old.as_ref().zip(known).is_some_and(|(old, known)| {
            old.offer.host == known.offer.host
                && old.language == known.language
                && old.highlighter == known.highlighter
        });
        if !is_same {
            self.colors.clear();
            cx.notify();
        }
    }

    fn give_up(&mut self, error: &PluginError, text: TextKey, of: Subject) {
        if error.stopped_plugin() {
            // Each try would start the plugin anew, until it is disabled.
            self.colors.give_up(of);
        } else {
            self.colors.refused = Some(text);
        }
    }

    /// Takes the answers of highlighters that are for this document. The
    /// plugins may be free now.
    pub(super) fn take_colors(&mut self, answers: &[Highlighted], cx: &mut Context<Self>) {
        self.colors.waits = false;
        self.colors.end_cancelled(answers);
        let asked = &mut self.colors.asked;
        let is_own = |tag| asked.as_ref().is_some_and(|asked| asked.tag == tag);
        let Some(answer) = answers.iter().find(|answer| is_own(answer.tag)) else {
            return;
        };
        let Some(asked) = asked.take() else {
            return;
        };
        match &answer.result {
            None => {}
            Some(Ok(found)) => {
                if self.colors.text == Some(asked.text) {
                    let start = found.range.start;
                    self.colors.marks.add(&found.marks, start, SPACING);
                }
                // Then it is asked again.
                let has_colors = !found.again;
                if has_colors && self.colors.show(&asked, found.range.clone(), &found.spans) {
                    cx.notify();
                }
            }
            Some(Err(error)) => self.give_up(error, asked.text, asked.of),
        }
    }

    /// The color of `text` where the last frame first shows it, for the smoke
    /// driver. `None` if it is not there or has several colors.
    pub fn painted_color(&self, text: &str, cx: &App) -> Option<Rgba> {
        let layout = self.layout.as_ref().filter(|_| !self.has_preview())?;
        let shown = layout.lines.iter().find_map(|line| {
            let whole = self.buffer.slice(line.range.clone()).ok()?;
            let start = whole.find(text)?;
            Some((line, start..start + text.len()))
        });
        let (line, part) = shown.filter(|(line, _)| line.painted)?;
        let touches = |colored: &Range<usize>| colored.start < part.end && part.start < colored.end;
        match line.colors.iter().find(|(colored, _)| touches(colored)) {
            None => Some(theme::color(pleat_config::Token::Text, cx)),
            Some((colored, color)) => contains(colored, &part).then_some(*color),
        }
    }

    /// How many lines the highlighter was last asked for, how many of them the
    /// last frame shows, and how many fit in the view, for the smoke driver.
    pub fn colored_lines(&self) -> Option<(usize, usize, usize)> {
        let (first, last) = self.visible_lines()?;
        let Range { start, end } = self.colors.last_range;
        let start = self.buffer.line_of(start).ok()?;
        let end = self.buffer.line_of(end).ok()?;
        let shown = (first.max(start)..=last.min(end)).count();
        let rows = usize::try_from(self.page_rows()).ok()?;
        Some((end - start + 1, shown, rows))
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use gpui::SharedString;
    use pleat_kernel::Buffer;
    use pleat_plugins::{Highlighted, Highlights, Mark, PluginError, StyledRange};

    use super::{Asked, Colors, Known, Offer, Subject, contains};

    /// Styles each digit with 0, and each string between two `"` with 1, over
    /// the ends of the lines.
    fn highlight(text: &str) -> Vec<StyledRange> {
        let mut spans = Vec::new();
        let mut string = None;
        for (at, char) in text.char_indices() {
            match (char, string) {
                ('"', None) => string = Some(at),
                ('"', Some(start)) => {
                    spans.push((start..at + 1, 1));
                    string = None;
                }
                (char, None) if char.is_ascii_digit() => spans.push((at..at + 1, 0)),
                _ => {}
            }
        }
        spans.extend(string.map(|start| (start..text.len(), 1)));
        let spans = spans.into_iter();
        let spans = spans.map(|(range, style)| StyledRange { range, style });
        spans.collect()
    }

    fn subject(host: u64, highlighter: &str) -> Subject {
        Subject {
            host,
            highlighter: highlighter.to_owned(),
            document: 1,
        }
    }

    fn offer(host: u64, configuration: u64) -> Offer {
        Offer {
            host,
            configuration,
            file_types: 1,
            highlighters: 2,
        }
    }

    /// What is known of a document with this highlighter.
    fn known(host: u64, highlighter: &str) -> Known {
        Known {
            name: None,
            offer: offer(host, 0),
            is_learned: true,
            language: Some("a language".to_owned()),
            highlighter: Some((highlighter.to_owned(), [].into())),
        }
    }

    fn asked(colors: &Colors, range: Range<usize>) -> Asked {
        Asked {
            tag: 0,
            of: subject(5, "first"),
            text: colors.text.unwrap_or_default(),
            whole: range.clone(),
            range,
            tokens: ["digit".into(), "string".into()].into(),
        }
    }

    /// The parts of the answer in `range`, as the highlighter gives them.
    fn answer(text: &str, range: &Range<usize>) -> Vec<StyledRange> {
        let mut spans = highlight(text);
        for span in &mut spans {
            span.range = span.range.start.max(range.start)..span.range.end.min(range.end);
        }
        spans.retain(|span| !span.range.is_empty());
        spans
    }

    fn shown(colors: &Colors, range: Range<usize>) -> Vec<(Range<usize>, SharedString)> {
        let parts = colors.within(colors.text.unwrap_or_default(), range);
        parts.map(|(part, token)| (part, token.clone())).collect()
    }

    /// The same, however a color was cut.
    fn merged(colors: &Colors, range: Range<usize>) -> Vec<(Range<usize>, SharedString)> {
        let mut parts: Vec<(Range<usize>, SharedString)> = Vec::new();
        for (part, token) in shown(colors, range) {
            match parts.last_mut() {
                Some((last, same)) if last.end == part.start && *same == token => {
                    last.end = part.end;
                }
                _ => parts.push((part, token)),
            }
        }
        parts
    }

    fn colors_of(text: &str) -> Colors {
        let mut colors = Colors::default();
        colors.follow((1, 0), text.len(), 0);
        let all = 0..text.len();
        assert!(colors.show(
            &asked(&colors, all.clone()),
            all.clone(),
            &answer(text, &all)
        ));
        colors
    }

    /// AC-035: what the visible part gets after each edit is what a highlight
    /// of the whole text gives.
    #[test]
    fn the_visible_part_has_the_colors_of_the_whole_text() {
        let mut state = 7_usize;
        let mut random = |below: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) % 2_147_483_648;
            (state / 65_536) % below
        };
        let mut text = "a 1\n\"b 2\n3\" c\n".repeat(20);
        let mut colors = Colors::default();
        colors.follow((1, 0), text.len(), 0);
        let (mut revision, mut compared) = (0, 0);
        while compared < 2000 {
            revision += 1;
            let at = random(text.len() + 1);
            // Each edit changes the text.
            let caret = if at < text.len() && random(3) == 0 {
                let end = (at + 1 + random(8)).min(text.len());
                text.replace_range(at..end, "");
                at
            } else {
                let new = ["\"", "4", "x\n", "5\"6"][random(4)];
                text.insert_str(at, new);
                at + new.len()
            };
            colors.follow((1, revision), text.len(), caret);
            // The guess is in order and in the text.
            let mut end = 0;
            for span in &colors.spans {
                assert!(end <= span.range.start && span.range.start < span.range.end);
                end = span.range.end;
            }
            assert!(end <= text.len());
            // Some answers come after the next edit.
            if random(4) == 0 {
                continue;
            }
            compared += 1;
            // It shows an edit, then scrolls.
            for _ in 0..2 {
                let start = random(text.len() + 1);
                let visible = start..(start + 40).min(text.len());
                let around = start.saturating_sub(40)..(start + 80).min(text.len());
                if let Some(range) = colors.wanted(visible.clone(), around) {
                    let answer = answer(&text, &range);
                    let asked = asked(&colors, range.clone());
                    assert!(colors.show(&asked, range, &answer));
                }
                let whole = colors_of(&text);
                assert_eq!(shown(&colors, visible.clone()), shown(&whole, visible));
            }
        }
    }

    /// What the highlighter answers that goes on from `mark`: it reads at most 64
    /// bytes in a call, leaves a mark after each 8, and its state says whether a
    /// string is open.
    fn step(text: &str, mark: Option<&Mark>, part: &Range<usize>) -> Highlights {
        let begin = mark.map_or(0, |mark| mark.offset);
        let mut is_open = mark.is_some_and(|mark| mark.state == "open");
        let mut found = Highlights {
            range: part.start..part.end.min(part.start + 24),
            ..Highlights::default()
        };
        let mut string = begin;
        let bytes = text.bytes().enumerate();
        for (at, byte) in bytes.take(found.range.end).skip(begin) {
            if at == begin + 64 && at <= part.start {
                found.again = true;
                found.spans.clear();
                return found;
            }
            let style = |range| StyledRange {
                range,
                style: usize::from(is_open || byte == b'"'),
            };
            match byte {
                b'"' if is_open => {
                    found.spans.push(style(string..at + 1));
                    is_open = false;
                }
                b'"' => (string, is_open) = (at, true),
                b'0'..=b'9' if !is_open => found.spans.push(style(at..at + 1)),
                _ => {}
            }
            let offset = at + 1;
            if offset % 8 == 0 && offset > begin {
                found.marks.push(Mark {
                    offset,
                    seen: offset,
                    state: if is_open { "open" } else { "" }.to_owned(),
                });
            }
        }
        if is_open && string < found.range.end {
            let range = string..found.range.end;
            found.spans.push(StyledRange { range, style: 1 });
        }
        found.spans.retain(|span| span.range.end > part.start);
        found
    }

    /// AC-035, of a highlighter that goes on from marks: after any edit, the
    /// colors are those of the whole text, although it never reads all of it.
    #[test]
    fn marks_that_an_edit_left_give_the_colors_of_the_whole_text() {
        let mut state = 7_usize;
        let mut random = |below: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) % 2_147_483_648;
            (state / 65_536) % below
        };
        let mut buffer = Buffer::from_text(&"a 1\n\"b 2\n3\" c\n".repeat(60));
        let mut colors = Colors::default();
        let (mut resumed, mut compared) = (0, 0);
        while compared < 2_000 {
            let before = buffer.revision();
            let len = buffer.len();
            let place = |random: &mut dyn FnMut(usize) -> usize| {
                let start = random(len + 1);
                // Less than what comes in: the text must not run out.
                start..(start + random(3)).min(len)
            };
            let new = ["\"", "4", "x\n", "5\"6", ""][random(5)].to_owned();
            match random(6) {
                0 => drop(buffer.undo()),
                1 => drop(buffer.redo()),
                2 => {
                    let mut two = [place(&mut random), place(&mut random)];
                    two.sort_by_key(|range| std::cmp::Reverse(range.start));
                    two[1].end = two[1].end.min(two[0].start);
                    let changed = buffer.replace_all(two.map(|range| (range, new.clone())));
                    assert_eq!(changed, Ok(()));
                }
                _ => assert_eq!(buffer.replace(place(&mut random), &new), Ok(())),
            }
            if let Some(first) = buffer.take_first_change() {
                colors.marks.follow_change(first);
            }
            let caret = buffer.selection().head();
            colors.follow((1, buffer.revision()), buffer.len(), caret);
            // Some edits have no answer.
            if random(3) == 0 {
                continue;
            }
            let text = buffer.text();
            let whole = colors_of(&text);
            for _ in 0..2 {
                let start = random(text.len() + 1);
                let visible = start..(start + 40).min(text.len());
                let around = start.saturating_sub(40)..(start + 80).min(text.len());
                let mut calls = 0;
                while let Some(whole) = colors.wanted(visible.clone(), around.clone()) {
                    let range = colors.rest_of(&whole);
                    let mark = colors.marks.before(range.start);
                    resumed += usize::from(mark.is_some());
                    let found = step(&text, mark, &range);
                    colors.marks.add(&found.marks, range.start, 32);
                    let asked = Asked {
                        whole,
                        ..asked(&colors, range)
                    };
                    if !found.again {
                        assert!(colors.show(&asked, found.range.clone(), &found.spans));
                    }
                    calls += 1;
                    assert!(calls < 60, "it does not end");
                }
                assert_eq!(merged(&colors, visible.clone()), merged(&whole, visible));
            }
            // An undo may have had nothing to do.
            compared += usize::from(buffer.revision() != before);
        }
        assert!(resumed > 2_000, "{resumed}");
    }

    /// The marks are in the state of the plugin that left them, with the settings that
    /// it had, and only the shown pane learns its language again.
    #[test]
    fn another_host_or_configuration_begins_without_marks() {
        for (new, cancelled) in [(offer(6, 0), None), (offer(5, 1), Some(0))] {
            let mut colors = colors_of("a 1");
            assert_eq!(colors.follow_host(offer(5, 0)), None);
            let mark = Mark {
                offset: 1,
                seen: 1,
                state: "open".to_owned(),
            };
            colors.marks.add(&[mark], 2, 1);
            colors.covered = Some(0..3);
            colors.asked = Some(asked(&colors, 0..3));
            colors.waits = true;
            colors.refused = colors.text;
            assert_eq!(colors.follow_host(offer(5, 0)), None);
            assert!(colors.marks.before(2).is_some());
            assert_eq!(colors.wanted(0..3, 0..3), None);
            // The answer never comes, or is not taken.
            assert_eq!(colors.follow_host(new), cancelled);
            assert!(colors.marks.before(3).is_none());
            assert_eq!(colors.wanted(0..3, 0..3), Some(0..3));
            // Until the next answer, the old colors are a good guess.
            assert_eq!(shown(&colors, 0..3).len(), 1);
        }
    }

    /// A pane beside the shown one loses the colors of a highlighter that is gone, and
    /// gets those of another one.
    #[test]
    fn a_pane_that_is_not_shown_follows_the_highlighters() {
        let mut colors = colors_of("a 1");
        colors.known = Some(known(5, "first"));
        assert!(!colors.follow_offer(offer(5, 0), |_| panic!("the same offer")));
        let first = |_: &str| Some(("first".to_owned(), [].into()));
        assert!(colors.is_behind(offer(6, 0)));
        assert!(!colors.follow_offer(offer(6, 0), first));
        assert_eq!(shown(&colors, 0..3).len(), 1);
        assert_eq!(colors.subject(1), Some(subject(6, "first")));
        assert!(colors.follow_offer(offer(7, 0), |_| None));
        assert_eq!(shown(&colors, 0..3), []);
        assert_eq!(colors.subject(1), None);
        assert!(colors.follow_offer(offer(7, 1), first));
        assert_eq!(colors.subject(1), Some(subject(7, "first")));
        // Shown again, it starts the plugins for its language.
        assert!(colors.known.is_some_and(|known| !known.is_learned));
    }

    #[test]
    fn a_part_that_is_cut_goes_on_where_it_ended() {
        let mut colors = Colors::default();
        colors.follow((1, 0), 99, 0);
        colors.follow((1, 1), 100, 0);
        let whole = 10..90;
        let ask = |colors: &Colors, whole: &Range<usize>| Asked {
            whole: whole.clone(),
            ..asked(colors, colors.rest_of(whole))
        };
        let styled = |range| [StyledRange { range, style: 0 }];
        for (range, end) in [(10..90, 40), (40..90, 70), (70..90, 90)] {
            assert_eq!(colors.wanted(whole.clone(), 0..100), Some(whole.clone()));
            let asked = ask(&colors, &whole);
            assert_eq!(asked.range, range);
            colors.asked = Some(asked);
            assert_eq!(colors.wanted(whole.clone(), 0..100), None);
            let asked = colors.asked.take().unwrap_or_else(|| panic!("asked"));
            let part = range.start..end;
            assert!(colors.show(&asked, part.clone(), &styled(part)));
        }
        assert_eq!(colors.wanted(whole.clone(), 0..100), None);
        let spans = colors.spans.iter().map(|span| span.range.clone());
        assert_eq!(spans.collect::<Vec<_>>(), [10..40, 40..70, 70..90]);
        // Another part begins anew.
        assert_eq!(colors.wanted(0..20, 0..100), Some(0..100));
        assert_eq!(colors.rest_of(&(0..100)), 0..100);
    }

    #[test]
    fn an_edit_asks_for_the_visible_part_and_a_scroll_for_more() {
        let text = "1 2 3 4 5 6 7 8 9";
        let mut colors = Colors::default();
        colors.follow((1, 0), text.len(), 0);
        assert_eq!(colors.wanted(4..6, 2..8), Some(2..8));
        colors.asked = Some(asked(&colors, 2..8));
        assert_eq!(colors.wanted(4..6, 2..8), None);
        let asked = colors.asked.take().map(|asked| asked.range);
        assert_eq!(asked, Some(2..8));
        colors.show(&self::asked(&colors, 2..8), 2..8, &[]);
        assert_eq!(colors.wanted(2..4, 0..6), None);
        assert_eq!(colors.wanted(1..4, 0..6), Some(0..6));
        colors.follow((1, 1), text.len() + 1, 5);
        assert_eq!(colors.wanted(4..6, 2..8), Some(4..6));
        // An answer for the older text.
        let mut old = self::asked(&colors, 2..8);
        old.text = (1, 0);
        assert!(!colors.show(&old, 2..8, &[]));
        colors.asked = Some(old);
        assert_eq!(colors.wanted(4..6, 2..8), Some(4..6));
        // Another text may do.
        colors.refused = Some((1, 1));
        assert_eq!(colors.wanted(4..6, 2..8), None);
        colors.follow((1, 2), text.len(), 5);
        assert_eq!(colors.wanted(4..6, 2..8), Some(4..6));
        colors.waits = true;
        assert_eq!(colors.wanted(4..6, 2..8), None);
    }

    #[test]
    fn a_cancelled_question_that_stops_the_plugin_counts() {
        let trap = || Some(Err(PluginError::Trap("out of fuel".to_owned())));
        let refused = || Some(Err(PluginError::ViewClosed));
        let first = subject(5, "first");
        for (end, given_up) in [(trap(), vec![first]), (refused(), vec![]), (None, vec![])] {
            let mut colors = Colors::default();
            colors.follow((1, 0), 9, 0);
            colors.asked = Some(asked(&colors, 0..9));
            colors.follow((1, 1), 10, 1);
            assert_eq!(colors.cancel(), Some(0));
            // Nothing else is asked while the plugin is busy with it.
            assert!(colors.asked.is_none());
            let answer = |tag, result| Highlighted {
                tag,
                revision: 0,
                result,
            };
            colors.end_cancelled(&[answer(9, trap()), answer(0, end)]);
            assert_eq!(colors.given_up, given_up);
            assert_eq!(colors.cancelled, []);
        }
        // Those of an old host never end.
        let mut colors = Colors::default();
        for host in [5, 5, 6] {
            colors.asked = Some(Asked {
                of: subject(host, "first"),
                ..asked(&colors, 0..9)
            });
            colors.cancel();
        }
        assert_eq!(colors.cancelled.len(), 1);
    }

    /// After Save As, a document can have another highlighter.
    #[test]
    fn a_highlighter_that_stopped_its_plugin_is_given_up_alone() {
        let is_given_up = |colors: &Colors| {
            let now = colors.subject(1);
            now.is_some_and(|now| colors.given_up.contains(&now))
        };
        let mut colors = Colors {
            known: Some(known(5, "first")),
            ..Colors::default()
        };
        colors.asked = Some(asked(&colors, 0..9));
        // The document has the other one before the first one fails.
        colors.known = Some(known(5, "second"));
        colors.clear();
        let trap = Highlighted {
            tag: 0,
            revision: 0,
            result: Some(Err(PluginError::Trap("out of fuel".to_owned()))),
        };
        colors.end_cancelled(&[trap]);
        assert!(!is_given_up(&colors));
        colors.known = Some(known(5, "first"));
        colors.clear();
        assert!(is_given_up(&colors));
        // Both fail: neither is tried again.
        colors.give_up(subject(5, "second"));
        assert!(is_given_up(&colors));
        colors.known = Some(known(5, "second"));
        assert!(is_given_up(&colors));
        // The plugins started anew.
        colors.known = Some(known(6, "second"));
        assert!(!is_given_up(&colors));
    }

    #[test]
    fn colors_move_with_the_text_until_the_next_answer() {
        let spans = |colors: &Colors| {
            let spans = colors.spans.iter();
            spans.map(|span| span.range.clone()).collect::<Vec<_>>()
        };
        let mut colors = colors_of("1 \"ab\" 2");
        assert_eq!(spans(&colors), [0..1, 2..6, 7..8]);
        // In the string, and a word at its start.
        colors.follow((1, 1), 9, 4);
        assert_eq!(spans(&colors), [0..1, 2..7, 8..9]);
        colors.follow((1, 2), 11, 4);
        assert_eq!(spans(&colors), [0..1, 4..9, 10..11]);
        // The part from the first digit into the string goes.
        colors.follow((1, 3), 5, 0);
        assert_eq!(spans(&colors), [0..3, 4..5]);
        // Another document.
        colors.follow((2, 0), 11, 0);
        assert_eq!(colors.spans, []);
    }

    #[test]
    fn the_first_text_is_no_edit() {
        for text in [(0, 0), (0, 3)] {
            let mut colors = Colors::default();
            colors.follow(text, 9, 0);
            assert_eq!(colors.wanted(2..4, 0..9), Some(0..9));
            assert!(colors.show(&asked(&colors, 0..9), 0..9, &answer("1 2", &(0..3))));
            // One letter before the second digit.
            colors.follow((0, 4), 10, 2);
            let second = colors.spans.last().map(|span| span.range.clone());
            assert_eq!(second, Some(3..4));
        }
    }

    #[test]
    fn a_part_contains_itself() {
        assert!(contains(&(0..0), &(0..0)));
        assert!(contains(&(1..3), &(1..3)));
        assert!(!contains(&(1..3), &(1..4)));
        assert!(!contains(&(1..3), &(0..3)));
    }
}
