use super::*;

/// A left click on a [`Mark`] that did not drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkClick {
    /// The source of the clicked mark.
    pub source: &'static str,
    /// The id of the clicked mark.
    pub id: u64,
    /// The rectangle of the clicked segment, in window coordinates.
    pub anchor: Rectangle,
}

/// The rectangles of the marks on the visible lines, relative to the top left of the text. Each
/// entry is the index of its mark and the rectangle of one of its segments.
pub(super) fn mark_segments(
    buffer: &cosmic_text::Buffer,
    marks: &[Mark],
) -> Vec<(usize, Rectangle)> {
    // Line starts in the document: the composer keeps one `\n` per line break.
    let mut starts = Vec::with_capacity(buffer.lines.len());
    let mut at = 0;
    for line in &buffer.lines {
        starts.push(at);
        at += line.text().len() + 1;
    }

    let mut segments = Vec::new();
    for run in buffer.layout_runs() {
        let Some(line) = buffer.lines.get(run.line_i) else {
            continue;
        };
        let start = starts[run.line_i];
        let end = start + line.text().len();

        for (index, mark) in marks.iter().enumerate() {
            let from = mark.range.start.max(start);
            let to = mark.range.end.min(end);
            if from >= to {
                continue;
            }
            let (lo, hi) = (from - start, to - start);

            let mut span: Option<(f32, f32)> = None;
            for glyph in run.glyphs {
                if glyph.start < hi && glyph.end > lo {
                    let (left, right) = (glyph.x, glyph.x + glyph.w);
                    span = Some(match span {
                        None => (left, right),
                        Some((a, b)) => (a.min(left), b.max(right)),
                    });
                }
            }
            if let Some((left, right)) = span.filter(|(a, b)| b > a) {
                segments.push((
                    index,
                    Rectangle::new(
                        Point::new(left, run.line_top),
                        Size::new(right - left, run.line_height),
                    ),
                ));
            }
        }
    }
    segments
}

/// A filled rectangle that paints part of a mark: its bounds, the radius of its corners and its
/// colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MarkQuad {
    pub(super) bounds: Rectangle,
    pub(super) radius: f32,
    pub(super) color: Color,
}

/// The quads that paint one segment of `mark` at `rect`, in the order they are drawn. A chip is
/// the segment itself; an underline and a squiggle sit along its bottom edge.
pub(super) fn mark_quads(mark: &Mark, rect: Rectangle) -> Vec<MarkQuad> {
    let bottom = rect.y + rect.height - UNDERLINE_THICKNESS;

    match mark.shape {
        MarkShape::Chip { fill, radius } => vec![MarkQuad {
            bounds: rect,
            radius,
            color: fill,
        }],
        MarkShape::Underline => vec![MarkQuad {
            bounds: Rectangle::new(
                Point::new(rect.x, bottom),
                Size::new(rect.width, UNDERLINE_THICKNESS),
            ),
            radius: 0.0,
            color: mark.color,
        }],
        MarkShape::Strike => vec![MarkQuad {
            bounds: Rectangle::new(
                Point::new(rect.x, rect.y + (rect.height - UNDERLINE_THICKNESS) / 2.0),
                Size::new(rect.width, UNDERLINE_THICKNESS),
            ),
            radius: 0.0,
            color: mark.color,
        }],
        MarkShape::Squiggle => {
            // At most SQUIGGLE_MAX_SEGMENTS quads per segment: a very long segment gets a coarser
            // zigzag rather than one quad per SQUIGGLE_STEP. Each segment is one visible line of
            // one mark.
            let end = rect.x + rect.width;
            let step = (rect.width / SQUIGGLE_MAX_SEGMENTS).max(SQUIGGLE_STEP);
            let mut quads = Vec::new();
            let mut x = rect.x;
            let mut odd = false;
            while x < end {
                let width = step.min(end - x);
                let y = if odd {
                    bottom - SQUIGGLE_HEIGHT
                } else {
                    bottom
                };
                quads.push(MarkQuad {
                    bounds: Rectangle::new(Point::new(x, y), Size::new(width, UNDERLINE_THICKNESS)),
                    radius: 0.0,
                    color: mark.color,
                });
                x += step;
                odd = !odd;
            }
            quads
        }
    }
}

/// Paints one segment of a mark (see [`mark_quads`]).
pub(super) fn paint_mark(renderer: &mut iced::Renderer, mark: &Mark, rect: Rectangle) {
    for quad in mark_quads(mark, rect) {
        renderer.fill_quad(
            Quad {
                bounds: quad.bounds,
                border: Border {
                    radius: quad.radius.into(),
                    ..Border::default()
                },
                ..Quad::default()
            },
            quad.color,
        );
    }
}
