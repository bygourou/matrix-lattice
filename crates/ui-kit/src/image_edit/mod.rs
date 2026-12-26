//! Editing a picture before it is sent (17.11): what an [`Edit`] is, how it is drawn into the
//! pixels ([`raster`]), and the reading and writing of the files ([`codec`]).
//!
//! An edit is plain data over the *upright* picture (its Exif orientation applied): marks drawn on
//! it, one after the other, then a crop, then a quarter turn and a mirror. The three do not depend
//! on each other, so each can be changed later without moving the others.
//!
//! The preview and the file sent are made by the same code: [`codec::preview`] runs it on a smaller
//! copy, [`codec::render`] on the whole picture. All of it takes time: run it on the blocking pool.
//!
//! What is hidden is gone from the file: a box replaces the pixels before the picture is encoded
//! again, and the metadata of the original (Exif, its thumbnail, GPS, comments) is never written.

use std::fmt;
use std::sync::Arc;

use iced::{Point, Rectangle, Size};

pub mod codec;
pub mod raster;

#[cfg(test)]
mod tests;

/// A colour drawn with: opaque, so a box never lets the picture through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ink(pub [u8; 3]);

impl From<Ink> for iced::Color {
    fn from(Ink([r, g, b]): Ink) -> Self {
        crate::theme::ink::opaque(r, g, b)
    }
}

/// Something drawn on the picture. Lengths and places are in pixels of the upright picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// A solid box: the pixels under it are replaced.
    Cover {
        /// Where.
        area: Rectangle,
        /// Its colour.
        ink: Ink,
    },
    /// The area as large squares of its average colours.
    Pixelate {
        /// Where.
        area: Rectangle,
        /// The side of a square.
        block: f32,
    },
    /// A freehand line.
    Pen {
        /// Where the pen went.
        points: Vec<Point>,
        /// How thick.
        width: f32,
        /// Its colour.
        ink: Ink,
    },
    /// The outline of a rectangle.
    Outline {
        /// Where.
        area: Rectangle,
        /// How thick.
        width: f32,
        /// Its colour.
        ink: Ink,
    },
    /// An arrow.
    Arrow {
        /// Where it starts.
        from: Point,
        /// Where its head is.
        to: Point,
        /// How thick.
        width: f32,
        /// Its colour.
        ink: Ink,
    },
}

/// The lines of an arrow: its shaft, then the two sides of its head.
pub fn arrow_lines(from: Point, to: Point, width: f32) -> [(Point, Point); 3] {
    /// The angle between the shaft and a side of the head, in radians.
    const SPREAD: f32 = 0.5;
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx.hypot(dy);
    let head = (width * 4.5).min(length);
    let angle = dy.atan2(dx);
    let side = |turn: f32| {
        let angle = angle + turn;
        Point::new(to.x - head * angle.cos(), to.y - head * angle.sin())
    };
    [(from, to), (to, side(SPREAD)), (to, side(-SPREAD))]
}

/// How the picture is turned: mirrored left to right first, then turned clockwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    /// Quarter turns clockwise, 0 to 3.
    pub quarters: u8,
    /// Whether it is mirrored left to right, before the turn.
    pub mirrored: bool,
}

impl Turn {
    /// Turned a quarter more, clockwise.
    #[must_use]
    pub fn right(self) -> Self {
        Self {
            quarters: (self.quarters + 1) % 4,
            ..self
        }
    }

    /// Turned a quarter more, anticlockwise.
    #[must_use]
    pub fn left(self) -> Self {
        Self {
            quarters: (self.quarters + 3) % 4,
            ..self
        }
    }

    /// What is shown, mirrored left to right.
    #[must_use]
    pub fn flipped_across(self) -> Self {
        Self {
            quarters: (4 - self.quarters) % 4,
            mirrored: !self.mirrored,
        }
    }

    /// What is shown, mirrored top to bottom.
    #[must_use]
    pub fn flipped_down(self) -> Self {
        self.flipped_across().right().right()
    }

    /// Whether the width and the height change places.
    pub fn is_sideways(self) -> bool {
        self.quarters % 2 == 1
    }

    /// The size a picture of `size` has once turned.
    pub fn size(self, size: Size) -> Size {
        if self.is_sideways() {
            Size::new(size.height, size.width)
        } else {
            size
        }
    }

    /// Where `point` of a picture of `size` is once turned.
    pub fn apply(self, point: Point, size: Size) -> Point {
        let (mut at, mut size) = (point, size);
        if self.mirrored {
            at.x = size.width - at.x;
        }
        for _ in 0..self.quarters % 4 {
            at = Point::new(size.height - at.y, at.x);
            size = Size::new(size.height, size.width);
        }
        at
    }

    /// Where `point` of the turned picture was, in the picture of `size`: undoes [`Turn::apply`].
    pub fn undo(self, point: Point, size: Size) -> Point {
        let (mut at, mut turned) = (point, self.size(size));
        for _ in 0..self.quarters % 4 {
            at = Point::new(at.y, turned.width - at.x);
            turned = Size::new(turned.height, turned.width);
        }
        if self.mirrored {
            at.x = size.width - at.x;
        }
        at
    }
}

/// What the user did to a picture. Empty: the picture is sent as it is.
#[derive(Clone, Default, PartialEq)]
pub struct Edit {
    /// What is kept, in pixels of the upright picture. `None`: everything.
    pub crop: Option<Rectangle>,
    /// How it is turned.
    pub turn: Turn,
    /// What is drawn on it, the oldest first. Shared: an undo step copies the list only.
    pub marks: Vec<Arc<Mark>>,
}

impl Edit {
    /// Whether nothing was changed.
    pub fn is_empty(&self) -> bool {
        self.crop.is_none() && self.turn == Turn::default() && self.marks.is_empty()
    }
}

// What was drawn may be handwriting: only counted.
impl fmt::Debug for Edit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Edit")
            .field("cropped", &self.crop.is_some())
            .field("turn", &self.turn)
            .field("marks", &self.marks.len())
            .finish()
    }
}

/// The rectangle with `a` and `b` as opposite corners.
pub fn between(a: Point, b: Point) -> Rectangle {
    Rectangle {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        width: (a.x - b.x).abs(),
        height: (a.y - b.y).abs(),
    }
}
