//! Drawing marks into pixels. The preview and the picture sent both go through [`paint`]: only the
//! scale differs.

use iced::{Point, Rectangle};
use image::DynamicImage;

use super::{Ink, Mark, arrow_lines};

/// A place this near the edge of a pixel is on the edge: the scales are not exact numbers.
const TOLERANCE: f32 = 0.02;

/// How the pixels of an image relate to the upright picture: `pixel = place * scale - origin`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// Pixels of the image per pixel of the picture, across and down.
    pub scale: (f32, f32),
    /// The first pixel of the image, in pixels of the uncropped image.
    pub origin: (u32, u32),
}

/// What a box does with a pixel it covers in part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edges {
    /// Hides it: for the picture sent.
    Hidden,
    /// Leaves it: for a preview, which must never show as hidden what is not.
    Shown,
}

/// The whole pixels from `start` to `end`, both in pixels, cut to `0..limit`.
fn span(start: f32, end: f32, limit: usize, edges: Edges) -> std::ops::Range<usize> {
    let (from, to) = match edges {
        Edges::Hidden => (
            (start + TOLERANCE).floor(),
            // A box of any size hides at least the pixel it is on.
            (end - TOLERANCE).ceil(),
        ),
        Edges::Shown => ((start - TOLERANCE).ceil(), (end + TOLERANCE).floor()),
    };
    // The casts saturate: a place outside the picture is its edge.
    let from = (from.max(0.0) as usize).min(limit);
    let to = (to.max(0.0) as usize).min(limit);
    from..to.max(from)
}

/// The pixels of `area` that are wholly inside it: what a crop keeps. At least one pixel.
pub fn kept(area: Rectangle, scale: (f32, f32), size: (u32, u32)) -> (u32, u32, u32, u32) {
    let axis = |start: f32, length: f32, scale: f32, limit: u32| {
        let span = span(
            start * scale,
            (start + length) * scale,
            limit as usize,
            Edges::Shown,
        );
        let from = u32::try_from(span.start)
            .unwrap_or(limit)
            .min(limit.saturating_sub(1));
        let length = u32::try_from(span.len())
            .unwrap_or(1)
            .clamp(1, limit - from);
        (from, length)
    };
    let (x, width) = axis(area.x, area.width, scale.0, size.0.max(1));
    let (y, height) = axis(area.y, area.height, scale.1, size.1.max(1));
    (x, y, width, height)
}

/// Draws `marks` in order into `image`, which is 8-bit RGB or RGBA (any other is left as it is, see
/// `codec::decode`, which only gives these two).
pub fn paint<'a>(
    image: &mut DynamicImage,
    grid: Grid,
    marks: impl Iterator<Item = &'a Mark>,
    edges: Edges,
) {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let (data, channels): (&mut [u8], usize) = match image {
        DynamicImage::ImageRgb8(buffer) => (buffer, 3),
        DynamicImage::ImageRgba8(buffer) => (buffer, 4),
        _ => return,
    };
    let mut pixels = Pixels {
        data,
        width,
        height,
        channels,
    };
    for mark in marks {
        pixels.mark(grid, mark, edges);
    }
}

/// The pixels of an image, 3 or 4 bytes each.
struct Pixels<'a> {
    data: &'a mut [u8],
    width: usize,
    height: usize,
    channels: usize,
}

impl Grid {
    fn place(&self, point: Point) -> Point {
        Point::new(
            point.x * self.scale.0 - self.origin.0 as f32,
            point.y * self.scale.1 - self.origin.1 as f32,
        )
    }

    /// A length: the two scales differ by a rounding only.
    fn length(&self, length: f32) -> f32 {
        length * (self.scale.0 + self.scale.1) / 2.0
    }
}

impl Pixels<'_> {
    fn mark(&mut self, grid: Grid, mark: &Mark, edges: Edges) {
        match mark {
            Mark::Cover { area, ink } => {
                let (columns, rows) = self.area(grid, *area, edges);
                for y in rows {
                    self.fill(y, columns.clone(), ink.0, 255);
                }
            }
            Mark::Pixelate { area, block } => {
                let (columns, rows) = self.area(grid, *area, edges);
                // The squares start at the corner of the area, not of what the crop leaves of it.
                let start = grid.place(area.position());
                self.pixelate(columns, rows, start, grid.length(*block).max(1.0));
            }
            Mark::Pen { points, width, ink } => {
                let points: Vec<Point> = points.iter().map(|point| grid.place(*point)).collect();
                let lines: Vec<(Point, Point)> = match points.as_slice() {
                    // A click is a dot.
                    [dot] => vec![(*dot, *dot)],
                    _ => points.windows(2).map(|pair| (pair[0], pair[1])).collect(),
                };
                self.lines(&lines, grid.length(*width), *ink);
            }
            Mark::Outline { area, width, ink } => {
                let from = grid.place(area.position());
                let to = grid.place(Point::new(area.x + area.width, area.y + area.height));
                let (right, left) = (Point::new(to.x, from.y), Point::new(from.x, to.y));
                let lines = [(from, right), (right, to), (to, left), (left, from)];
                self.lines(&lines, grid.length(*width), *ink);
            }
            Mark::Arrow {
                from,
                to,
                width,
                ink,
            } => {
                let width = grid.length(*width);
                let lines = arrow_lines(grid.place(*from), grid.place(*to), width);
                self.lines(&lines, width, *ink);
            }
        }
    }

    /// The columns and the rows of `area`.
    fn area(
        &self,
        grid: Grid,
        area: Rectangle,
        edges: Edges,
    ) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let from = grid.place(area.position());
        let to = grid.place(Point::new(area.x + area.width, area.y + area.height));
        (
            span(from.x, to.x, self.width, edges),
            span(from.y, to.y, self.height, edges),
        )
    }

    /// The bytes of a run of pixels of row `y`.
    fn row(&mut self, y: usize, columns: std::ops::Range<usize>) -> &mut [u8] {
        let start = y * self.width;
        &mut self.data
            [(start + columns.start) * self.channels..(start + columns.end) * self.channels]
    }

    /// Replaces a run of pixels.
    fn fill(&mut self, y: usize, columns: std::ops::Range<usize>, [r, g, b]: [u8; 3], alpha: u8) {
        let channels = self.channels;
        let colour = [r, g, b, alpha];
        for pixel in self.row(y, columns).chunks_exact_mut(channels) {
            pixel.copy_from_slice(&colour[..channels]);
        }
    }

    /// Replaces the area by squares of side `block`, counted from `start`, each of the average of
    /// the pixels it covers inside the area.
    fn pixelate(
        &mut self,
        columns: std::ops::Range<usize>,
        rows: std::ops::Range<usize>,
        start: Point,
        block: f32,
    ) {
        let across = cuts(columns, start.x, block);
        for rows in cuts(rows, start.y, block) {
            for columns in &across {
                let ([r, g, b], alpha) = self.average(columns.clone(), rows.clone());
                for y in rows.clone() {
                    self.fill(y, columns.clone(), [r, g, b], alpha);
                }
            }
        }
    }

    /// The average colour of an area, by how opaque each pixel is, and its average opacity.
    fn average(
        &mut self,
        columns: std::ops::Range<usize>,
        rows: std::ops::Range<usize>,
    ) -> ([u8; 3], u8) {
        let channels = self.channels;
        let mut sum = [0u64; 3];
        let (mut weight, mut count) = (0u64, 0u64);
        for y in rows {
            for pixel in self.row(y, columns.clone()).chunks_exact(channels) {
                let alpha = pixel.get(3).map_or(255, |alpha| u64::from(*alpha));
                for (sum, value) in sum.iter_mut().zip(pixel) {
                    *sum += u64::from(*value) * alpha;
                }
                weight += alpha;
                count += 1;
            }
        }
        // Averages of bytes: they fit.
        let share = |sum: u64, of: u64| u8::try_from((sum + of / 2) / of.max(1)).unwrap_or(255);
        (sum.map(|sum| share(sum, weight)), share(weight, count))
    }

    /// Draws lines of `width` with round ends, as one stroke: where they meet, the smooth edge is
    /// not drawn twice.
    fn lines(&mut self, lines: &[(Point, Point)], width: f32, ink: Ink) {
        // A thinner line would fade away.
        let radius = (width / 2.0).max(0.5);
        let reach = radius + 1.0;
        let (mut from, mut to) = (
            Point::new(f32::INFINITY, f32::INFINITY),
            Point::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
        );
        for point in lines.iter().flat_map(|(a, b)| [a, b]) {
            from = Point::new(from.x.min(point.x), from.y.min(point.y));
            to = Point::new(to.x.max(point.x), to.y.max(point.y));
        }
        let columns = span(from.x - reach, to.x + reach, self.width, Edges::Hidden);
        let rows = span(from.y - reach, to.y + reach, self.height, Edges::Hidden);
        if columns.is_empty() || rows.is_empty() {
            return;
        }
        // How much of each pixel the stroke covers.
        let mut cover = vec![0u8; columns.len() * rows.len()];
        for (a, b) in lines {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length2 = dx * dx + dy * dy;
            let top = span(
                a.y.min(b.y) - reach,
                a.y.max(b.y) + reach,
                self.height,
                Edges::Hidden,
            );
            for y in top {
                let centre = y as f32 + 0.5;
                // The part of the row the line can touch: a long slanted line has a small one.
                let (mut left, mut right) = (a.x.min(b.x) - reach, a.x.max(b.x) + reach);
                if dy.abs() > 0.5 {
                    let middle = a.x + (centre - a.y) * dx / dy;
                    let half = reach * length2.sqrt() / dy.abs();
                    left = left.max(middle - half);
                    right = right.min(middle + half);
                }
                let part = span(left, right, self.width, Edges::Hidden);
                let row = (y - rows.start) * columns.len();
                for x in part {
                    let at = Point::new(x as f32 + 0.5, centre);
                    let along = if length2 > 0.0 {
                        (((at.x - a.x) * dx + (at.y - a.y) * dy) / length2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let away = (at.x - a.x - along * dx).hypot(at.y - a.y - along * dy);
                    let value = ((radius + 0.5 - away).clamp(0.0, 1.0) * 255.0).round() as u8;
                    let cell = &mut cover[row + x - columns.start];
                    *cell = (*cell).max(value);
                }
            }
        }
        let channels = self.channels;
        for (y, cover) in rows.zip(cover.chunks_exact(columns.len())) {
            let pixels = self.row(y, columns.clone()).chunks_exact_mut(channels);
            for (pixel, cover) in pixels.zip(cover) {
                blend(pixel, ink.0, *cover);
            }
        }
    }
}

/// The squares of side `block` counted from `start`, as runs of `range`.
fn cuts(range: std::ops::Range<usize>, start: f32, block: f32) -> Vec<std::ops::Range<usize>> {
    let mut cuts = Vec::new();
    let mut from = range.start;
    let mut index = ((from as f32 + TOLERANCE - start) / block).floor().max(0.0);
    while from < range.end {
        index += 1.0;
        let edge = (start + index * block).round().max(0.0) as usize;
        let to = edge.clamp(from, range.end);
        if to > from {
            cuts.push(from..to);
        }
        from = to;
    }
    cuts
}

/// Lays `ink` over `pixel`, covering it by `cover` out of 255.
fn blend(pixel: &mut [u8], ink: [u8; 3], cover: u8) {
    if cover == 0 {
        return;
    }
    let over = f32::from(cover) / 255.0;
    let under = pixel.get(3).map_or(1.0, |alpha| f32::from(*alpha) / 255.0) * (1.0 - over);
    let alpha = over + under;
    for (value, ink) in pixel.iter_mut().zip(ink) {
        *value = ((f32::from(ink) * over + f32::from(*value) * under) / alpha).round() as u8;
    }
    if let Some(value) = pixel.get_mut(3) {
        *value = (alpha * 255.0).round() as u8;
    }
}
