//! Draws the visible lines, the selection and the caret.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ContentMask, ElementId, ElementInputHandler, Entity, GlobalElementId, Hsla,
    LayoutId, PaintQuad, Pixels, Point, Rgba, ShapedLine, Style, TextRun, Window, fill, point,
    prelude::*, px, relative, size,
};
use pleat_config::Token;
use pleat_kernel::Selection;

use super::Editor;
use crate::caret::{LineGeometry, shaping_text};
use crate::log;
use crate::theme::color;

/// The lines laid out in the last frame.
pub struct Layout {
    pub bounds: Bounds<Pixels>,
    pub line_height: Pixels,
    pub lines: Vec<LaidOutLine>,
    /// Where the caret was drawn, if its line was laid out.
    pub caret: Option<Bounds<Pixels>>,
    /// How many pieces of the selection were drawn.
    pub selection_pieces: usize,
    /// How many pieces of the composed input method text's underline were
    /// drawn.
    pub marked_pieces: usize,
}

pub struct LaidOutLine {
    /// The line number, counted from 0.
    pub line: usize,
    /// Whether paint drew the line; false until then and after an error.
    pub painted: bool,
    /// The byte range of the line without its line break.
    pub range: Range<usize>,
    /// The parts with a color of their own, from the line's start.
    pub colors: Vec<(Range<usize>, Rgba)>,
    shaped: ShapedLine,
    /// The bytes that [`shaping_text`] put before the text.
    prefix: usize,
    /// Where each offset of the line is drawn, relative to `origin`.
    pub geometry: LineGeometry,
    pub origin: Point<Pixels>,
}

/// Paints the visible lines, the selection and the caret, and receives
/// platform text input.
pub struct TextElement {
    pub editor: Entity<Editor>,
}

pub struct Prepainted {
    layout: Layout,
    selection: Vec<PaintQuad>,
    /// The underline of the composed input method text.
    marked: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
    /// The sideways scroll this frame used.
    scroll_x: Pixels,
    /// How long it took so far.
    took: Duration,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let begin = Instant::now();
        let editor = self.editor.read(cx);
        let buffer = &editor.buffer;
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let rows = floor_to_line(f32::from(bounds.size.height) / f32::from(line_height)) + 2;
        let top = editor.top_line();
        let offset_y = line_height * (editor.scroll_lines - line_to_f32(top));
        let selection = buffer.selection();
        let caret_line = buffer.line_of(selection.head()).ok();

        // Shape the visible lines first: the sideways scroll depends on the
        // caret's position and the line widths.
        let lines = top..buffer.line_count().min(top + rows);
        let shaped_lines = shape_lines(editor, lines, &style, font_size, window, cx);
        let caret_width = px(2.);
        let view_width = bounds.size.width - caret_width;
        let caret_x = shaped_lines
            .iter()
            .find(|row| caret_line == Some(row.line))
            .map(|row| row.caret_x(selection.head(), view_width));
        let widest = shaped_lines
            .iter()
            .map(|row| row.shaped.width)
            .fold(px(0.), Pixels::max);
        let scroll_x = horizontal_scroll(
            editor.scroll_x,
            editor.follow_caret_x.then_some(caret_x).flatten(),
            widest + caret_width,
            view_width,
        );

        let mut lines = Vec::new();
        let mut selection_quads = Vec::new();
        let mut marked_quads = Vec::new();
        let mut caret = None;
        for (row, mut line) in shaped_lines.into_iter().enumerate() {
            let origin = point(
                bounds.left() - scroll_x + alignment(view_width, &line.geometry),
                bounds.top() + line_height * line_to_f32(row) - offset_y,
            );
            line.origin = origin;
            let selected = selection_on_line(
                &line.geometry,
                line.shaped.width,
                &line.range,
                selection,
                origin,
                line_height,
                font_size,
            );
            let ground = color(Token::Selection, cx);
            selection_quads.extend(selected.into_iter().map(|bounds| fill(bounds, ground)));
            if let Some(marked) = &editor.marked_range {
                marked_quads.extend(marked_quads_for_line(
                    &line.geometry,
                    &line.range,
                    marked,
                    origin,
                    line_height,
                    color(Token::Text, cx),
                ));
            }
            if caret_line == Some(line.line) {
                let x = line.geometry.caret_x(selection.head() - line.range.start);
                let place = point(origin.x + x, origin.y);
                let bounds = Bounds::new(place, size(caret_width, line_height));
                caret = Some(fill(bounds, color(Token::Accent, cx)));
            }
            lines.push(line);
        }
        Prepainted {
            layout: Layout {
                bounds,
                line_height,
                lines,
                // Set in paint, only when they are painted.
                caret: None,
                selection_pieces: 0,
                marked_pieces: 0,
            },
            selection: selection_quads,
            marked: marked_quads,
            caret,
            scroll_x,
            took: begin.elapsed(),
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        prepainted: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let begin = Instant::now();
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        let mut layout = std::mem::replace(
            &mut prepainted.layout,
            Layout {
                bounds,
                line_height: px(0.),
                lines: Vec::new(),
                caret: None,
                selection_pieces: 0,
                marked_pieces: 0,
            },
        );
        let plain = window.text_style().color;
        layout.caret = window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in prepainted.selection.drain(..) {
                window.paint_quad(quad);
                layout.selection_pieces += 1;
            }
            for line in &mut layout.lines {
                line.painted = true;
                if let Err(error) = line.paint(layout.line_height, plain, window) {
                    line.painted = false;
                    eprintln!("pleat: cannot paint a line: {error:#}");
                    log::warning("cannot paint a line", &[]);
                }
            }
            for quad in prepainted.marked.drain(..) {
                window.paint_quad(quad);
                layout.marked_pieces += 1;
            }
            let caret = prepainted
                .caret
                .take()
                .filter(|_| focus_handle.is_focused(window))?;
            let painted = caret.bounds;
            window.paint_quad(caret);
            Some(painted)
        });
        let scroll_x = prepainted.scroll_x;
        let took = prepainted.took + begin.elapsed();
        self.editor.update(cx, |editor, cx| {
            editor.tools.update(cx, |tools, _| {
                if let Some(profile) = &mut tools.profile {
                    profile.painted(took);
                }
            });
            editor.note_frame(window);
            editor.layout = Some(layout);
            editor.scroll_x = scroll_x;
            editor.follow_caret_x = false;
            editor.complete_colors(window, cx);
        });
    }
}

impl LaidOutLine {
    /// Where the caret at `head` is in a view of this width.
    fn caret_x(&self, head: usize, view_width: Pixels) -> Pixels {
        alignment(view_width, &self.geometry) + self.geometry.caret_x(head - self.range.start)
    }

    /// Paints the glyphs, each in its own color. GPUI gives the glyphs of a run
    /// the colors in the order of the text, so in a right-to-left run all of
    /// them would get the last one.
    fn paint(&self, line_height: Pixels, plain: Hsla, window: &mut Window) -> gpui::Result<()> {
        let line = &self.shaped;
        let above = (line_height - line.ascent - line.descent) / 2.;
        let baseline = point(px(0.), above + line.ascent);
        let seen = window.content_mask().bounds;
        window.paint_layer(|window| {
            for run in &line.runs {
                let size = window
                    .text_system()
                    .bounding_box(run.font_id, line.font_size)
                    .size;
                for glyph in &run.glyphs {
                    let origin = self.origin + point(glyph.position.x, px(0.));
                    if !(Bounds { origin, size }).intersects(&seen) {
                        continue;
                    }
                    let origin = origin + baseline + point(px(0.), glyph.position.y);
                    if glyph.is_emoji {
                        window.paint_emoji(origin, run.font_id, glyph.id, line.font_size)?;
                    } else {
                        let index = glyph.index.checked_sub(self.prefix);
                        let color = index.and_then(|index| color_at(&self.colors, index));
                        let color = color.map_or(plain, Into::into);
                        window.paint_glyph(origin, run.font_id, glyph.id, line.font_size, color)?;
                    }
                }
            }
            Ok(())
        })
    }
}

/// The color at the byte `index` of a line, of `colors` in their order. `None`
/// for a part without one.
fn color_at(colors: &[(Range<usize>, Rgba)], index: usize) -> Option<Rgba> {
    let next = colors.partition_point(|(part, _)| part.end <= index);
    let (part, color) = colors.get(next)?;
    part.contains(&index).then_some(*color)
}

/// Shapes these `lines` of the text, with the colors that it has.
fn shape_lines(
    editor: &Editor,
    lines: Range<usize>,
    style: &gpui::TextStyle,
    font_size: Pixels,
    window: &Window,
    cx: &App,
) -> Vec<LaidOutLine> {
    let shape = |line| {
        let range = editor.buffer.line_range(line)?;
        let text = editor.buffer.slice(range.clone()).unwrap_or_default();
        let colors = editor.colors_of(range.clone(), cx);
        let (shaped, prefix, geometry) = shape_line(&text, style, font_size, window);
        Some(LaidOutLine {
            line,
            painted: false,
            // The frame gives it a place.
            origin: Point::default(),
            range,
            colors,
            shaped,
            prefix,
            geometry,
        })
    };
    lines.map_while(shape).collect()
}

/// Shapes one line's `text`, a right-to-left line inside an embedding
/// ([`shaping_text`]), and maps its glyphs back to `text`, which begins after
/// the returned number of bytes.
fn shape_line(
    text: &str,
    style: &gpui::TextStyle,
    font_size: Pixels,
    window: &Window,
) -> (ShapedLine, usize, LineGeometry) {
    let (shaping, prefix) = shaping_text(text);
    let runs = [text_run(shaping.len(), style)];
    let shaped = window
        .text_system()
        .shape_line(shaping.into(), font_size, &runs, None);
    let glyphs = shaped.runs.iter().flat_map(|run| {
        run.glyphs.iter().map(|glyph| {
            let index = glyph
                .index
                .checked_sub(prefix)
                .filter(|&index| index < text.len());
            (index, glyph.position.x)
        })
    });
    let geometry = LineGeometry::new(text, glyphs, shaped.width);
    (shaped, prefix, geometry)
}

/// The boxes that show the part of `selection` on one line, whose text
/// spans `range` and starts at `origin`.
fn selection_on_line(
    geometry: &LineGeometry,
    width: Pixels,
    range: &Range<usize>,
    selection: Selection,
    origin: Point<Pixels>,
    line_height: Pixels,
    font_size: Pixels,
) -> Vec<Bounds<Pixels>> {
    let start = selection.start().max(range.start);
    let end = selection.end().min(range.end);
    if selection.is_empty() || start > end || selection.start() > range.end {
        return Vec::new();
    }
    let mut pieces = geometry.selection_pieces(start - range.start..end - range.start);
    if selection.end() > range.end {
        // The selection covers the line break: show a space after the line's
        // trailing end, on the left of a right-to-left paragraph.
        if geometry.right_to_left() {
            let start = geometry.extent().start;
            pieces.push(start - font_size / 2.0..start);
        } else {
            pieces.push(width..width + font_size / 2.);
        }
    }
    pieces
        .into_iter()
        .map(|piece| {
            Bounds::from_corners(
                point(origin.x + piece.start, origin.y),
                point(origin.x + piece.end, origin.y + line_height),
            )
        })
        .collect()
}

/// The underline of the composed text `marked` on one line, whose text spans
/// `range` and starts at `origin`: one quad for each visual piece.
fn marked_quads_for_line(
    geometry: &LineGeometry,
    range: &Range<usize>,
    marked: &Range<usize>,
    origin: Point<Pixels>,
    line_height: Pixels,
    line_color: Rgba,
) -> Vec<PaintQuad> {
    let start = marked.start.max(range.start);
    let end = marked.end.min(range.end);
    if start >= end {
        return Vec::new();
    }
    let thickness = px(1.);
    geometry
        .selection_pieces(start - range.start..end - range.start)
        .into_iter()
        .map(|piece| {
            fill(
                Bounds::from_corners(
                    point(
                        origin.x + piece.start,
                        origin.y + line_height - thickness * 3.,
                    ),
                    point(
                        origin.x + piece.end,
                        origin.y + line_height - thickness * 2.,
                    ),
                ),
                line_color,
            )
        })
        .collect()
}

/// How far right a line starts: a right-to-left line with its text at the
/// right edge of the view, or at the left when it is wider than the view.
/// The text's own extent counts, not the shaped width, which includes the
/// directional controls around it ([`shaping_text`]).
fn alignment(view_width: Pixels, geometry: &LineGeometry) -> Pixels {
    if geometry.right_to_left() {
        let extent = geometry.extent();
        (view_width - extent.end).max(-extent.start)
    } else {
        px(0.)
    }
}

/// One run in the view's font for `len` bytes of shaped text. The
/// composed input method text gets its underline from the caret model, not
/// from a run: GPUI draws run decorations in byte order, which bidi
/// reordering breaks.
fn text_run(len: usize, style: &gpui::TextStyle) -> TextRun {
    TextRun {
        len,
        font: style.font(),
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// The sideways scroll of a frame: `current`, moved the least distance that
/// shows the caret at `caret_x` when it follows the caret, and kept between 0
/// and the end of the widest line.
fn horizontal_scroll(
    current: Pixels,
    caret_x: Option<Pixels>,
    content_width: Pixels,
    view_width: Pixels,
) -> Pixels {
    let mut scroll = current;
    if let Some(x) = caret_x {
        if x < scroll {
            scroll = x;
        } else if x > scroll + view_width {
            scroll = x - view_width;
        }
    }
    scroll.min(content_width - view_width).max(px(0.))
}

/// The whole lines in `lines`, for a non-negative, finite line position.
pub fn floor_to_line(lines: f32) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0 and below the line count, which fits in f32 for any text that fits in memory"
    )]
    let line = lines.max(0.).floor() as usize;
    line
}

pub fn line_to_f32(line: usize) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "line numbers up to 2^24 are exact; beyond that a scroll position off by a line is harmless"
    )]
    let line = line as f32;
    line
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::{color_at, horizontal_scroll};

    #[test]
    fn each_glyph_has_its_own_color_in_any_order() {
        let (red, blue) = (gpui::rgb(0x00ff_0000), gpui::rgb(0x0000_00ff));
        // Three letters of two bytes, of which the first two have a color.
        let colors = [(0..2, red), (2..4, blue)];
        let of = |indices: [usize; 3]| indices.map(|index| color_at(&colors, index));
        assert_eq!(of([0, 2, 4]), [Some(red), Some(blue), None]);
        // As a right-to-left run has them.
        assert_eq!(of([4, 2, 0]), [None, Some(blue), Some(red)]);
        // A part that an edit moved to the middle of the first letter.
        assert_eq!(color_at(&[(1..4, red)], 0), None);
        assert_eq!(color_at(&[(1..4, red)], 2), Some(red));
        assert_eq!(color_at(&[], 0), None);
    }

    #[test]
    fn sideways_scroll_follows_the_caret_by_the_least_distance() {
        // A 1000 px line in a 300 px view.
        let (content, view) = (px(1000.), px(300.));
        assert_eq!(
            horizontal_scroll(px(0.), Some(px(950.)), content, view),
            px(650.)
        );
        assert_eq!(
            horizontal_scroll(px(650.), Some(px(700.)), content, view),
            px(650.)
        );
        assert_eq!(
            horizontal_scroll(px(650.), Some(px(100.)), content, view),
            px(100.)
        );
        assert_eq!(
            horizontal_scroll(px(650.), Some(px(0.)), content, view),
            px(0.)
        );
    }

    #[test]
    fn sideways_scroll_stays_between_zero_and_the_widest_line() {
        let (content, view) = (px(1000.), px(300.));
        assert_eq!(horizontal_scroll(px(5000.), None, content, view), px(700.));
        assert_eq!(horizontal_scroll(px(-20.), None, content, view), px(0.));
        // Text narrower than the view never scrolls.
        assert_eq!(horizontal_scroll(px(50.), None, px(200.), view), px(0.));
    }
}
