//! Where the caret and the selection are drawn on a shaped line.
//!
//! GPUI's `x_for_index` and `closest_index_for_x` assume that glyphs run left
//! to right in byte order. Bidirectional text breaks that: inside a
//! right-to-left run every offset would land on the run's left edge. This
//! module maps logical offsets to visual positions from the shaped glyphs
//! themselves.
//!
//! The caret model (checklist item 5): arrow keys move logically, one
//! grapheme at a time. The caret at an offset is drawn at the leading edge of
//! the grapheme that starts there: its left edge when that grapheme is
//! left-to-right, its right edge when it is right-to-left. At the end of the
//! line it is drawn at the trailing edge of the last grapheme. So at a
//! direction boundary the caret sits next to the text that typing inserts
//! after.
//!
//! A line's paragraph direction comes from its first strong character
//! (Unicode Bidirectional Algorithm P2 and P3). The platform shapers differ
//! here: cosmic-text on Linux follows P2 and P3, DirectWrite on Windows lays
//! every paragraph out left to right. So a right-to-left line is shaped
//! inside a right-to-left embedding ([`shaping_text`]), which gives the same
//! visual order on both, and the view aligns it to the right. Not an isolate:
//! GPUI's DirectWrite path ignores U+2067 and U+2069.

use std::ops::Range;

use gpui::{Pixels, px};
use unicode_bidi::{Direction, Level, ParagraphBidiInfo, get_base_direction};
use unicode_segmentation::UnicodeSegmentation;

/// Starts a right-to-left embedding (U+202B RIGHT-TO-LEFT EMBEDDING).
const EMBEDDING_START: char = '\u{202b}';
/// Ends it (U+202C POP DIRECTIONAL FORMATTING).
const EMBEDDING_END: char = '\u{202c}';

/// The text to shape for a line, and how many bytes precede the line's own
/// text in it: a right-to-left line inside a right-to-left embedding, any
/// other line as it is.
pub fn shaping_text(text: &str) -> (String, usize) {
    if get_base_direction(text) == Direction::Rtl {
        (
            format!("{EMBEDDING_START}{text}{EMBEDDING_END}"),
            EMBEDDING_START.len_utf8(),
        )
    } else {
        (text.to_owned(), 0)
    }
}

/// One grapheme of a line, where it was drawn.
#[derive(Clone, Debug, PartialEq)]
struct Grapheme {
    bytes: Range<usize>,
    left: Pixels,
    right: Pixels,
    right_to_left: bool,
}

/// The visual geometry of one shaped line.
#[derive(Clone, Debug, Default)]
pub struct LineGeometry {
    /// In logical order.
    graphemes: Vec<Grapheme>,
    width: Pixels,
    right_to_left: bool,
}

impl LineGeometry {
    /// The geometry of `text`, from its glyphs in any order: each glyph's
    /// byte index in `text` (the start of its shaping cluster), or `None` for
    /// a glyph of text around it, such as a directional control, and its x
    /// position. The shaper laid `text` out with the paragraph direction of
    /// its first strong character, as [`shaping_text`] arranges.
    pub fn new(
        text: &str,
        glyphs: impl IntoIterator<Item = (Option<usize>, Pixels)>,
        width: Pixels,
    ) -> Self {
        // Sorted by byte index; each line costs O(n log n) per frame.
        let bidi = ParagraphBidiInfo::new(text, None);
        let right_to_left = bidi.paragraph_level.is_rtl();
        let rtl_at = |offset: usize| bidi.levels.get(offset).is_some_and(Level::is_rtl);
        let visual = visual_ranks(&bidi);
        let clusters = shaping_clusters(glyphs, width, |index| {
            visual.get(index).copied().unwrap_or(usize::MAX)
        });
        let bounds: Vec<Range<usize>> = text
            .grapheme_indices(true)
            .map(|(start, grapheme)| start..start + grapheme.len())
            .collect();
        // Whether a glyph cluster starts inside the grapheme.
        let has_cluster = |range: &Range<usize>| {
            let first = clusters.partition_point(|cluster| cluster.index < range.start);
            clusters
                .get(first)
                .is_some_and(|cluster| cluster.index < range.end)
        };

        let mut graphemes: Vec<Grapheme> = Vec::with_capacity(bounds.len());
        let mut index = 0;
        while index < bounds.len() {
            let bytes = bounds[index].clone();
            let first = clusters.partition_point(|cluster| cluster.index < bytes.start);
            let inside = clusters[first..]
                .iter()
                .take_while(|cluster| cluster.index < bytes.end);
            let edges = inside.fold(None, |edges: Option<(Pixels, Pixels)>, cluster| {
                Some(
                    edges.map_or((cluster.left, cluster.right), |(left, right)| {
                        (left.min(cluster.left), right.max(cluster.right))
                    }),
                )
            });
            if let Some((left, right)) = edges {
                graphemes.push(Grapheme {
                    right_to_left: rtl_at(bytes.start),
                    bytes,
                    left,
                    right,
                });
                index += 1;
                continue;
            }
            // No glyph starts in this grapheme: it shares a cluster with the
            // graphemes before it, as in a ligature. Split that cluster
            // evenly between all the graphemes it covers.
            let Some(cluster) = first.checked_sub(1).map(|before| &clusters[before]) else {
                graphemes.push(Grapheme {
                    right_to_left: rtl_at(bytes.start),
                    bytes,
                    left: px(0.),
                    right: px(0.),
                });
                index += 1;
                continue;
            };
            let shared_from = graphemes
                .iter()
                .rposition(|grapheme| grapheme.bytes.start <= cluster.index)
                .unwrap_or(0);
            let end = bounds[index..]
                .iter()
                .position(has_cluster)
                .map_or(bounds.len(), |found| index + found);
            let shared: Vec<Range<usize>> = graphemes
                .drain(shared_from..)
                .map(|grapheme| grapheme.bytes)
                .chain(bounds[index..end].iter().cloned())
                .collect();
            let count = shared.len();
            let step = (cluster.right - cluster.left) / count_to_f32(count);
            for (position, bytes) in shared.into_iter().enumerate() {
                let rtl = rtl_at(bytes.start);
                // Logical position `position` counted from the cluster's
                // leading side.
                let slot = if rtl { count - 1 - position } else { position };
                let left = cluster.left + step * count_to_f32(slot);
                graphemes.push(Grapheme {
                    bytes,
                    left,
                    right: left + step,
                    right_to_left: rtl,
                });
            }
            index = end;
        }
        Self {
            graphemes,
            width,
            right_to_left,
        }
    }

    /// From the left edge of the leftmost grapheme to the right edge of the
    /// rightmost one; empty at 0 for an empty line.
    pub fn extent(&self) -> Range<Pixels> {
        let left = self
            .graphemes
            .iter()
            .map(|grapheme| grapheme.left)
            .reduce(Pixels::min);
        let right = self
            .graphemes
            .iter()
            .map(|grapheme| grapheme.right)
            .reduce(Pixels::max);
        left.unwrap_or_default()..right.unwrap_or_default()
    }

    /// Whether the paragraph runs right to left.
    pub fn right_to_left(&self) -> bool {
        self.right_to_left
    }

    /// The caret's x for the logical byte `offset` of the line.
    pub fn caret_x(&self, offset: usize) -> Pixels {
        let index = self
            .graphemes
            .partition_point(|grapheme| grapheme.bytes.start < offset);
        if let Some(grapheme) = self.graphemes.get(index) {
            return grapheme.leading_edge();
        }
        self.end_x()
    }

    /// The logical offset whose caret is drawn closest to `x`.
    pub fn offset_for_x(&self, x: Pixels) -> usize {
        let end = self
            .graphemes
            .last()
            .map_or(0, |grapheme| grapheme.bytes.end);
        self.graphemes
            .iter()
            .map(|grapheme| (grapheme.bytes.start, grapheme.leading_edge()))
            .chain(std::iter::once((end, self.end_x())))
            .min_by(|(_, a), (_, b)| {
                (*a - x)
                    .abs()
                    .partial_cmp(&(*b - x).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map_or(0, |(offset, _)| offset)
    }

    /// The caret's x at the end of the line.
    fn end_x(&self) -> Pixels {
        self.graphemes.last().map_or_else(
            || {
                if self.right_to_left {
                    self.width
                } else {
                    px(0.)
                }
            },
            Grapheme::trailing_edge,
        )
    }

    /// The horizontal pieces, left to right, that show the selected logical
    /// `range` of the line. A range across a direction boundary can show as
    /// several pieces. A grapheme that the range covers only in part, as
    /// when an input method composes a combining mark, shows whole.
    pub fn selection_pieces(&self, range: Range<usize>) -> Vec<Range<Pixels>> {
        if range.is_empty() {
            return Vec::new();
        }
        let mut spans: Vec<Range<Pixels>> = self
            .graphemes
            .iter()
            .filter(|grapheme| grapheme.bytes.start < range.end && grapheme.bytes.end > range.start)
            .map(|grapheme| grapheme.left..grapheme.right)
            .collect();
        spans.sort_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut pieces: Vec<Range<Pixels>> = Vec::new();
        for span in spans {
            match pieces.last_mut() {
                Some(last) if span.start <= last.end + px(0.5) => {
                    last.end = last.end.max(span.end);
                }
                _ => pieces.push(span),
            }
        }
        pieces
    }
}

impl Grapheme {
    fn leading_edge(&self) -> Pixels {
        if self.right_to_left {
            self.right
        } else {
            self.left
        }
    }

    fn trailing_edge(&self) -> Pixels {
        if self.right_to_left {
            self.left
        } else {
            self.right
        }
    }
}

/// A shaping cluster: the glyphs that share one byte index.
#[derive(Debug)]
struct Cluster {
    index: usize,
    left: Pixels,
    right: Pixels,
}

/// The clusters of the glyphs of the line's text, sorted by byte index, each
/// from its leftmost glyph to the next glyph to its right, or to the end of
/// the line. Glyphs without an index bound their neighbours but form no
/// cluster.
fn shaping_clusters(
    glyphs: impl IntoIterator<Item = (Option<usize>, Pixels)>,
    width: Pixels,
    visual_rank: impl Fn(usize) -> usize,
) -> Vec<Cluster> {
    let mut outside = Vec::new();
    let mut inside = Vec::new();
    for (index, x) in glyphs {
        match index {
            Some(index) => inside.push((index, x)),
            None => outside.push(x),
        }
    }
    inside.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    // The first glyph of each index is its leftmost.
    inside.dedup_by_key(|glyph| glyph.0);
    let mut clusters: Vec<Cluster> = inside
        .into_iter()
        .map(|(index, left)| Cluster {
            index,
            left,
            right: width,
        })
        .collect();
    // Every left edge, in visual order: a cluster ends where the next one,
    // or the next glyph outside the text, starts.
    let mut edges: Vec<(Pixels, Option<usize>)> = clusters
        .iter()
        .enumerate()
        .map(|(position, cluster)| (cluster.left, Some(position)))
        .chain(outside.into_iter().map(|x| (x, None)))
        .collect();
    // Clusters that start at the same x, such as a zero-width character and
    // the letter after it, follow in visual order, across bidi runs too.
    // Only the last one keeps the width. Glyphs outside the text go last.
    let rank = |edge: &(Pixels, Option<usize>)| {
        edge.1
            .map_or(usize::MAX, |position| visual_rank(clusters[position].index))
    };
    edges.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| rank(a).cmp(&rank(b)))
    });
    for (at, &(left, cluster)) in edges.iter().enumerate() {
        let Some(position) = cluster else {
            continue;
        };
        // A zero-width glyph outside the text, such as a directional
        // control, can sit at the cluster's own left edge: it does not end
        // the cluster.
        if let Some(&(right, _)) = edges[at + 1..]
            .iter()
            .find(|&&(x, next)| next.is_some() || x > left)
        {
            clusters[position].right = right;
        }
    }
    clusters
}

/// The visual position of each byte of the paragraph, left to right: bidi
/// runs in display order, a right-to-left run's bytes reversed.
fn visual_ranks(bidi: &ParagraphBidiInfo<'_>) -> Vec<usize> {
    let mut ranks = vec![0; bidi.text.len()];
    if bidi.text.is_empty() {
        return ranks;
    }
    let (levels, runs) = bidi.visual_runs(0..bidi.text.len());
    let mut next = 0;
    for run in runs {
        let right_to_left = levels.get(run.start).is_some_and(Level::is_rtl);
        let mut place = |byte: usize| {
            ranks[byte] = next;
            next += 1;
        };
        if right_to_left {
            run.rev().for_each(&mut place);
        } else {
            run.for_each(&mut place);
        }
    }
    ranks
}

fn count_to_f32(count: usize) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a cluster covers a handful of graphemes"
    )]
    let count = count as f32;
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(line: &LineGeometry) -> Vec<usize> {
        line.graphemes
            .iter()
            .map(|grapheme| grapheme.bytes.start)
            .collect()
    }

    fn glyphs(list: &[(usize, f32)]) -> Vec<(Option<usize>, Pixels)> {
        list.iter()
            .map(|&(index, x)| (Some(index), px(x)))
            .collect()
    }

    /// `abc مرحبا def` as cosmic-text shaped it on Linux: the Arabic word is
    /// drawn right to left, the beh as a base and a mark.
    fn arabic_inside_latin() -> LineGeometry {
        LineGeometry::new(
            "abc مرحبا def",
            glyphs(&[
                (0, 0.0),
                (1, 8.4),
                (2, 17.6),
                (3, 26.2),
                (12, 30.4),
                (10, 36.2),
                (10, 34.8),
                (8, 39.9),
                (6, 48.1),
                (4, 54.1),
                (14, 62.0),
                (15, 66.2),
                (16, 75.4),
                (17, 84.1),
            ]),
            px(89.7),
        )
    }

    #[test]
    fn caret_moves_right_to_left_inside_a_right_to_left_word() {
        let line = arabic_inside_latin();
        let xs: Vec<f32> = [3, 4, 6, 8, 10, 12, 14, 15]
            .iter()
            .map(|&offset| f32::from(line.caret_x(offset)))
            .collect();
        // Before the space, then the Arabic word's right edge, then leftwards
        // through it, then after the word at the space before `def`.
        assert_eq!(xs, [26.2, 62.0, 54.1, 48.1, 39.9, 34.8, 62.0, 66.2]);
    }

    #[test]
    fn caret_at_the_end_of_a_line_follows_its_last_grapheme() {
        let line = arabic_inside_latin();
        assert_eq!(line.caret_x(18), px(89.7));
        let empty = LineGeometry::new("", [], px(0.));
        assert_eq!(empty.caret_x(0), px(0.));
    }

    #[test]
    fn a_right_to_left_paragraph_starts_at_the_right() {
        // `مرحبا abc` on Linux: an Arabic paragraph with `abc` on its left.
        let line = LineGeometry::new(
            "مرحبا abc",
            glyphs(&[
                (0, 54.1),
                (2, 48.1),
                (4, 39.9),
                (6, 34.8),
                (6, 36.2),
                (8, 30.4),
                (10, 26.2),
                (13, 17.6),
                (12, 8.4),
                (11, 0.0),
            ]),
            px(62.0),
        );
        assert!(line.right_to_left());
        let xs: Vec<f32> = [0, 2, 10, 11, 12, 14]
            .iter()
            .map(|&offset| f32::from(line.caret_x(offset)))
            .collect();
        assert_eq!(xs, [62.0, 54.1, 30.4, 0.0, 8.4, 26.2]);
    }

    #[test]
    fn glyphs_outside_the_text_bound_it_but_hold_no_offset() {
        // `مرحبا` inside an embedding whose controls a shaper drew 10 px
        // wide each, at both ends.
        let mut list = glyphs(&[(0, 50.0), (2, 40.0), (4, 30.0), (6, 20.0), (8, 10.0)]);
        list.extend([(None, px(0.)), (None, px(60.))]);
        let line = LineGeometry::new("مرحبا", list, px(70.));
        assert_eq!(line.caret_x(0), px(60.));
        assert_eq!(line.caret_x(10), px(10.));
        assert_eq!(line.extent(), px(10.)..px(60.));
        assert_eq!(line.offset_for_x(px(69.)), 0);
    }

    #[test]
    fn a_zero_width_control_at_a_cluster_edge_does_not_end_it() {
        // `مرحبا abc` inside an embedding as cosmic-text shaped it: the
        // closing control (shaped index 17) has no width and sits at the left
        // edge of the space (13), the opening one (0) at the right end.
        let shaped = [
            (0, 66.4),
            (3, 58.4),
            (5, 50.1),
            (7, 40.8),
            (9, 36.3),
            (11, 31.7),
            (13, 27.0),
            (17, 27.0),
            (16, 18.7),
            (15, 9.2),
            (14, 0.0),
        ];
        let text = "مرحبا abc";
        let list = shaped.iter().map(|&(index, x): &(usize, f32)| {
            let index = index.checked_sub(3).filter(|&index| index < text.len());
            (index, px(x))
        });
        let line = LineGeometry::new(text, list, px(66.4));
        // The space after the Arabic word: its right edge, at the word.
        assert_eq!(line.caret_x(10), px(31.7));
        // The end of the line, after `c`: the space's left edge.
        assert_eq!(line.caret_x(14), px(27.0));
        assert_eq!(line.caret_x(0), px(66.4));
        assert_eq!(line.extent(), px(0.)..px(66.4));
    }

    #[test]
    fn a_zero_width_character_keeps_no_width_in_either_direction() {
        // `א`, U+200B ZERO WIDTH SPACE, `ב`: right to left, so `ב` is drawn
        // at the left, the zero-width space and `א` both start at x 10.
        let rtl = LineGeometry::new(
            "א\u{200b}ב",
            glyphs(&[(5, 0.0), (2, 10.0), (0, 10.0)]),
            px(20.),
        );
        assert_eq!(rtl.caret_x(0), px(20.));
        assert_eq!(rtl.caret_x(2), px(10.));
        assert_eq!(rtl.caret_x(5), px(10.));
        assert_eq!(rtl.selection_pieces(0..2), [px(10.)..px(20.)]);
        assert_eq!(rtl.selection_pieces(2..5), [px(10.)..px(10.)]);
        // `a`, U+200B, `b`: left to right.
        let ltr = LineGeometry::new(
            "a\u{200b}b",
            glyphs(&[(0, 0.0), (1, 10.0), (4, 10.0)]),
            px(20.),
        );
        assert_eq!(ltr.caret_x(1), px(10.));
        assert_eq!(ltr.caret_x(4), px(10.));
        assert_eq!(ltr.selection_pieces(4..5), [px(10.)..px(20.)]);
    }

    #[test]
    fn a_zero_width_character_before_a_right_to_left_run_keeps_no_width() {
        // `a`, U+200E LEFT-TO-RIGHT MARK, `אב`: the mark ends the
        // left-to-right run and starts at x 10, as `ב` does, drawn left of `א`.
        let line = LineGeometry::new(
            "a\u{200e}אב",
            glyphs(&[(0, 0.0), (1, 10.0), (4, 20.0), (6, 10.0)]),
            px(30.),
        );
        assert_eq!(line.selection_pieces(1..4), [px(10.)..px(10.)]);
        assert_eq!(line.selection_pieces(6..8), [px(10.)..px(20.)]);
        assert_eq!(line.caret_x(6), px(20.));
    }

    #[test]
    fn only_a_right_to_left_line_is_shaped_inside_an_embedding() {
        assert_eq!(
            shaping_text("مرحبا abc"),
            ("\u{202b}مرحبا abc\u{202c}".to_owned(), 3)
        );
        assert_eq!(shaping_text("abc مرحبا"), ("abc مرحبا".to_owned(), 0));
        assert_eq!(shaping_text("123 "), ("123 ".to_owned(), 0));
        assert!(!LineGeometry::new("abc مرحبا", [], px(0.)).right_to_left());
    }

    #[test]
    fn a_composed_combining_mark_shows_its_whole_grapheme() {
        // An input method composes U+0301 after `e`: bytes 1..3 of the
        // grapheme 0..3.
        let line = LineGeometry::new("e\u{301}x", glyphs(&[(0, 0.0), (3, 8.4)]), px(16.6));
        assert_eq!(line.selection_pieces(1..3), [px(0.)..px(8.4)]);
        assert_eq!(line.selection_pieces(3..3), []);
        assert_eq!(line.selection_pieces(1..1), []);
    }

    #[test]
    fn one_step_crosses_a_combining_mark_and_a_zwj_emoji() {
        let accent = LineGeometry::new("e\u{301}x", glyphs(&[(0, 0.0), (3, 8.4)]), px(16.6));
        assert_eq!(starts(&accent), [0, 3]);
        assert_eq!(accent.caret_x(3), px(8.4));
        let emoji = LineGeometry::new("👩\u{200d}💻x", glyphs(&[(0, 0.0), (11, 18.7)]), px(26.9));
        assert_eq!(starts(&emoji), [0, 11]);
        assert_eq!(emoji.caret_x(11), px(18.7));
    }

    #[test]
    fn a_grapheme_drawn_as_several_glyphs_spans_all_of_them() {
        // An emoji sequence that a font without the ZWJ glyph draws as two.
        let line = LineGeometry::new(
            "👩\u{200d}💻x",
            glyphs(&[(0, 0.0), (7, 10.0), (11, 20.0)]),
            px(28.0),
        );
        assert_eq!(line.caret_x(11), px(20.));
        assert_eq!(line.selection_pieces(0..11), [px(0.)..px(20.)]);
    }

    #[test]
    fn graphemes_inside_a_ligature_split_it_evenly() {
        // `ffi` drawn as one ligature glyph, then `x`.
        let ligature = LineGeometry::new("ffix", glyphs(&[(0, 0.0), (3, 30.0)]), px(40.0));
        let xs: Vec<f32> = (0..=4)
            .map(|offset| f32::from(ligature.caret_x(offset)))
            .collect();
        assert_eq!(xs, [0.0, 10.0, 20.0, 30.0, 40.0]);
    }

    #[test]
    fn a_right_to_left_ligature_splits_from_its_right_edge() {
        // Lam-alef drawn as one glyph from x 10 to 30, after `a`.
        let line = LineGeometry::new("aلا", glyphs(&[(0, 0.0), (1, 10.0)]), px(30.0));
        assert_eq!(line.caret_x(1), px(30.));
        assert_eq!(line.caret_x(3), px(20.));
        assert_eq!(line.caret_x(5), px(10.));
    }

    #[test]
    fn a_click_finds_the_offset_whose_caret_is_closest() {
        let line = arabic_inside_latin();
        assert_eq!(line.offset_for_x(px(0.)), 0);
        assert_eq!(line.offset_for_x(px(40.)), 10);
        assert_eq!(line.offset_for_x(px(55.)), 6);
        assert_eq!(line.offset_for_x(px(200.)), 18);
    }

    #[test]
    fn a_selection_across_a_direction_boundary_shows_two_pieces() {
        let line = arabic_inside_latin();
        // `c مر`: `c` and the space on the left, the first two Arabic letters
        // at the right end of the Arabic word.
        assert_eq!(
            line.selection_pieces(2..8),
            [px(17.6)..px(30.4), px(48.1)..px(62.0)]
        );
        assert_eq!(line.selection_pieces(0..18), [px(0.)..px(89.7)]);
    }
}
