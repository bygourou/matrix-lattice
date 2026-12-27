//! The changes to the picture open: the tools, the undo steps, and the preview that follows them.

use std::sync::Arc;

use iced::{Point, Rectangle, Size, Task, Vector};

use super::Message;
use crate::image_edit::codec::{self, Opened, Preview, Refusal};
use crate::image_edit::{Edit, Mark};
use crate::theme::ink::{INKS, PEN};
use crate::widgets::composer::Attachment;
use crate::widgets::image_surface::{self, Tool};

/// The most undo steps kept. The marks are shared: a step is small.
const MAX_UNDO: usize = 500;
/// How far an arrow key moves a mark, in part of the longest side shown.
const NUDGE: f32 = 0.01;

/// The tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    /// A solid box that hides.
    Cover,
    /// Large squares that hide less well.
    Pixelate,
    /// The crop, and the turns.
    Crop,
    /// A freehand line.
    Pen,
    /// The outline of a rectangle.
    Outline,
    /// An arrow.
    Arrow,
}

impl ToolKind {
    /// Every tool, in the order of the bar.
    pub const ALL: [Self; 6] = [
        Self::Cover,
        Self::Pixelate,
        Self::Crop,
        Self::Pen,
        Self::Outline,
        Self::Arrow,
    ];

    /// The key that chooses it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Cover => "h",
            Self::Pixelate => "x",
            Self::Crop => "c",
            Self::Pen => "d",
            Self::Outline => "r",
            Self::Arrow => "a",
        }
    }
}

/// How thick the lines are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thickness {
    /// For small details.
    Thin,
    /// The one a picture opens with.
    Medium,
    /// Seen on a small copy too.
    Thick,
}

impl Thickness {
    /// Every one, the thinnest first.
    pub const ALL: [Self; 3] = [Self::Thin, Self::Medium, Self::Thick];

    /// In pixels of a picture of `size`: the same on screen whatever the size.
    fn width(self, size: Size<u32>) -> f32 {
        let share = match self {
            Self::Thin => 0.0025,
            Self::Medium => 0.005,
            Self::Thick => 0.011,
        };
        (size.width.max(size.height) as f32 * share).max(2.0)
    }
}

/// The shape of the crop, as shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ratio {
    /// Any.
    Free,
    /// The width over the height.
    Of(u8, u8),
}

impl Ratio {
    /// The ones offered.
    pub const ALL: [Self; 5] = [
        Self::Free,
        Self::Of(1, 1),
        Self::Of(4, 3),
        Self::Of(3, 2),
        Self::Of(16, 9),
    ];

    fn value(self) -> Option<f32> {
        match self {
            Self::Free => None,
            Self::Of(across, down) => Some(f32::from(across) / f32::from(down)),
        }
    }
}

/// A preview, and what it is of.
#[derive(Clone, Debug)]
pub struct Made {
    preview: Preview,
    edit: Edit,
    /// Whether it leaves the crop out, for the crop tool.
    whole: bool,
}

/// The picture shown, with the changes made to it.
#[derive(Debug)]
pub(super) struct Editor {
    opened: Opened,
    /// The changes the picture had when it opened.
    first: Edit,
    edit: Edit,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    pub(super) tool: ToolKind,
    /// The colours of the box and of the lines, as places in [`INKS`].
    cover_ink: usize,
    line_ink: usize,
    pub(super) thickness: Thickness,
    pub(super) ratio: Ratio,
    /// The preview on screen.
    shown: Made,
    /// Whether a preview is being made.
    busy: bool,
    /// Whether the last change was made with an arrow key: the next one is the same undo step.
    nudging: bool,
    /// Whether the user is asked about losing the changes.
    asking: bool,
}

impl Editor {
    pub(super) fn new(opened: Opened, preview: Preview, edit: Edit, pixelate: bool) -> Self {
        Self {
            opened,
            first: edit.clone(),
            edit: edit.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
            tool: if pixelate {
                ToolKind::Pixelate
            } else {
                ToolKind::Cover
            },
            cover_ink: 0,
            line_ink: PEN,
            thickness: Thickness::Medium,
            ratio: Ratio::Free,
            shown: Made {
                preview,
                edit,
                whole: false,
            },
            busy: false,
            nudging: false,
            asking: false,
        }
    }

    pub(super) fn edit(&self) -> &Edit {
        &self.edit
    }

    pub(super) fn is_changed(&self) -> bool {
        self.edit != self.first
    }

    pub(super) fn is_asking(&self) -> bool {
        self.asking
    }

    pub(super) fn ask(&mut self, asking: bool) {
        self.asking = asking;
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The size of what is sent, as turned.
    pub(super) fn size(&self) -> Size {
        self.edit.turn.size(self.kept().size())
    }

    /// The colour of the tool, as a place in [`INKS`]. `None` for a tool without one.
    pub(super) fn ink(&self) -> Option<usize> {
        match self.tool {
            ToolKind::Cover => Some(self.cover_ink),
            ToolKind::Pen | ToolKind::Outline | ToolKind::Arrow => Some(self.line_ink),
            ToolKind::Pixelate | ToolKind::Crop => None,
        }
    }

    pub(super) fn preview(&self) -> &Preview {
        &self.shown.preview
    }

    /// The marks the preview does not have yet.
    pub(super) fn missing(&self) -> Vec<Mark> {
        let had = &self.shown.edit.marks;
        // Fewer or other marks, after an undo: the preview that comes tells.
        let same = self.edit.marks.len() > had.len()
            && had
                .iter()
                .zip(&self.edit.marks)
                .all(|(a, b)| Arc::ptr_eq(a, b));
        if !same {
            return Vec::new();
        }
        self.edit.marks[had.len()..]
            .iter()
            .map(|mark| mark.as_ref().clone())
            .collect()
    }

    /// What a drag on the picture does.
    pub(super) fn surface_tool(&self) -> Tool {
        let width = self.thickness.width(self.opened.size);
        let ink = INKS[self.ink().unwrap_or_default()].1;
        match self.tool {
            ToolKind::Cover => Tool::Cover(ink),
            ToolKind::Pixelate => Tool::Pixelate,
            ToolKind::Crop => Tool::Crop(self.kept(), self.ratio.value()),
            ToolKind::Pen => Tool::Pen(width, ink),
            ToolKind::Outline => Tool::Outline(width, ink),
            ToolKind::Arrow => Tool::Arrow(width, ink),
        }
    }

    /// The part of the picture that is kept.
    fn kept(&self) -> Rectangle {
        self.edit.crop.unwrap_or_else(|| self.opened.bounds())
    }

    pub(super) fn update(&mut self, message: Message) {
        // Any act goes on with the picture: the question is answered.
        self.asking = false;
        match message {
            Message::Surface(event) => self.on_surface(event),
            Message::Tool(tool) => {
                self.tool = tool;
                self.nudging = false;
            }
            Message::Ink(ink) if ink < INKS.len() => match self.tool {
                ToolKind::Cover => self.cover_ink = ink,
                _ => self.line_ink = ink,
            },
            Message::Thickness(thickness) => self.thickness = thickness,
            Message::Ratio(ratio) => {
                self.ratio = ratio;
                if let Some(ratio) = ratio.value() {
                    let ratio = if self.edit.turn.is_sideways() {
                        1.0 / ratio
                    } else {
                        ratio
                    };
                    self.crop(image_surface::shaped(self.opened.bounds(), ratio));
                }
            }
            Message::KeepAll => {
                self.ratio = Ratio::Free;
                self.crop(self.opened.bounds());
            }
            Message::RotateLeft => self.turn(self.edit.turn.left()),
            Message::RotateRight => self.turn(self.edit.turn.right()),
            Message::FlipAcross => self.turn(self.edit.turn.flipped_across()),
            Message::FlipDown => self.turn(self.edit.turn.flipped_down()),
            Message::Undo => {
                if let Some(edit) = self.undo.pop() {
                    self.redo.push(std::mem::replace(&mut self.edit, edit));
                    self.nudging = false;
                }
            }
            Message::Redo => {
                if let Some(edit) = self.redo.pop() {
                    self.undo.push(std::mem::replace(&mut self.edit, edit));
                    self.nudging = false;
                }
            }
            Message::Reset => {
                self.ratio = Ratio::Free;
                self.change(Edit::default());
            }
            _ => {}
        }
    }

    fn on_surface(&mut self, event: image_surface::Event) {
        match event {
            image_surface::Event::Drawn(mark) => self.draw(mark),
            image_surface::Event::Cropped(area) => self.crop(area),
            image_surface::Event::Place => self.place(),
            image_surface::Event::Nudge(step, grow) => self.nudge(step, grow),
        }
    }

    /// Makes `edit` the current one, as an undo step.
    fn change(&mut self, edit: Edit) {
        self.nudging = false;
        if edit == self.edit {
            return;
        }
        if self.undo.len() >= MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(std::mem::replace(&mut self.edit, edit));
        self.redo.clear();
    }

    fn draw(&mut self, mark: Mark) {
        let mut edit = self.edit.clone();
        edit.marks.push(Arc::new(self.fitted(mark)));
        self.change(edit);
    }

    /// `mark` with what hides on whole pixels of the preview, and its squares sized.
    fn fitted(&self, mut mark: Mark) -> Mark {
        match &mut mark {
            Mark::Cover { area, .. } => *area = self.opened.snapped_out(*area),
            Mark::Pixelate { area, block } => {
                *area = self.opened.snapped_out(*area);
                *block = codec::block_for(*area, self.opened.size);
            }
            Mark::Pen { .. } | Mark::Outline { .. } | Mark::Arrow { .. } => {}
        }
        mark
    }

    /// What is kept when `area` is: `None` for the whole picture.
    fn cropped(&self, area: Rectangle) -> Option<Rectangle> {
        let area = self.opened.snapped_in(area);
        let whole = self.opened.bounds();
        let all = area.width >= whole.width - 0.5 && area.height >= whole.height - 0.5;
        (!all).then_some(area)
    }

    fn crop(&mut self, area: Rectangle) {
        self.change(Edit {
            crop: self.cropped(area),
            ..self.edit.clone()
        });
    }

    fn turn(&mut self, turn: crate::image_edit::Turn) {
        // A shape is one of what is shown: a turned crop has another.
        if turn.is_sideways() != self.edit.turn.is_sideways() {
            self.ratio = Ratio::Free;
        }
        self.change(Edit {
            turn,
            ..self.edit.clone()
        });
    }

    /// Adds a mark of the tool in the middle, for the keyboard. The pen has none.
    fn place(&mut self) {
        let kept = self.kept();
        let middle = kept.center();
        let (width, height) = (kept.width / 4.0, kept.height / 8.0);
        let area = Rectangle {
            x: middle.x - width / 2.0,
            y: middle.y - height / 2.0,
            width,
            height,
        };
        let mark = match self.surface_tool() {
            Tool::Cover(ink) => Mark::Cover { area, ink },
            Tool::Pixelate => Mark::Pixelate { area, block: 0.0 },
            Tool::Outline(width, ink) => Mark::Outline { area, width, ink },
            Tool::Arrow(thickness, ink) => Mark::Arrow {
                from: Point::new(middle.x - width, middle.y),
                to: middle,
                width: thickness,
                ink,
            },
            Tool::Pen(..) | Tool::Crop(..) => return,
        };
        self.draw(mark);
    }

    /// Moves the last mark, or the crop with its tool, by a step across and down as shown; or
    /// moves its far corner, to change its size. The steps that follow are one undo step.
    fn nudge(&mut self, step: Vector, grow: bool) {
        let kept = self.kept();
        // Whole pixels of the preview: what hides stays on them.
        let pixel = self.opened.pixel();
        let by = (kept.width.max(kept.height) * NUDGE / pixel.width)
            .round()
            .max(1.0);
        let size = kept.size();
        let turn = self.edit.turn;
        let (start, end) = (
            turn.undo(Point::ORIGIN, size),
            turn.undo(Point::ORIGIN + step, size),
        );
        let step = Vector::new(
            (end.x - start.x) * by * pixel.width,
            (end.y - start.y) * by * pixel.height,
        );
        // The corner that moves is the right and bottom one as shown.
        let right_moves = turn.undo(Point::new(1.0, 1.0), Size::new(1.0, 1.0));
        let corner = (right_moves.x > 0.5, right_moves.y > 0.5);
        let whole = self.opened.bounds();
        let changed = |area: Rectangle| {
            let moved = if grow {
                resized(area, step, corner, pixel)
            } else {
                area + step
            };
            kept_near(moved, whole, grow)
        };
        let mut edit = self.edit.clone();
        if self.tool == ToolKind::Crop {
            self.ratio = Ratio::Free;
            edit.crop = self.cropped(changed(kept));
        } else {
            let Some(last) = edit.marks.last_mut() else {
                return;
            };
            let mut mark = last.as_ref().clone();
            match &mut mark {
                Mark::Cover { area, .. }
                | Mark::Pixelate { area, .. }
                | Mark::Outline { area, .. } => *area = changed(*area),
                Mark::Pen { points, .. } if !grow => {
                    for point in points {
                        *point += step;
                    }
                }
                Mark::Pen { .. } => return,
                Mark::Arrow { from, to, .. } => {
                    *to += step;
                    if !grow {
                        *from += step;
                    }
                }
            }
            *last = Arc::new(self.fitted(mark));
        }
        if edit == self.edit {
            return;
        }
        if self.nudging {
            self.edit = edit;
        } else {
            self.change(edit);
        }
        self.nudging = true;
    }

    /// What the preview must show now.
    fn wants_whole(&self) -> bool {
        self.tool == ToolKind::Crop
    }

    fn is_shown(&self) -> bool {
        self.shown.whole == self.wants_whole() && self.shown.edit == self.edit
    }

    /// Starts the preview of what changed, on the blocking pool. One at a time: the changes made
    /// meanwhile are in the next one.
    pub(super) fn refresh(&mut self, number: u64, original: &Attachment) -> Task<Message> {
        if self.busy || self.is_shown() {
            return Task::none();
        }
        self.busy = true;
        let (opened, original) = (self.opened.clone(), original.clone());
        let (edit, whole) = (self.edit.clone(), self.wants_whole());
        Task::perform(
            async move {
                let job =
                    tokio::task::spawn_blocking(move || make(&opened, &original, edit, whole));
                job.await.unwrap_or(Err(Refusal::Damaged))
            },
            move |result| Message::Previewed(number, result.map(Box::new)),
        )
    }

    /// A preview was made: it is shown.
    pub(super) fn previewed(&mut self, made: Made) {
        self.shown = made;
        self.busy = false;
    }

    /// Makes and shows the preview at once.
    pub(super) fn settle(&mut self, original: &Attachment) {
        if !self.is_shown()
            && let Ok(made) = make(
                &self.opened,
                original,
                self.edit.clone(),
                self.wants_whole(),
            )
        {
            self.shown = made;
            self.busy = false;
        }
    }
}

fn make(opened: &Opened, original: &Attachment, edit: Edit, whole: bool) -> Result<Made, Refusal> {
    let preview = codec::preview(opened, &original.data, &edit, whole)?;
    Ok(Made {
        preview,
        edit,
        whole,
    })
}

/// `area` with a corner moved by `step`: the right and the bottom one where `corner` says so. At
/// least one pixel is left.
fn resized(area: Rectangle, step: Vector, corner: (bool, bool), pixel: Size) -> Rectangle {
    let axis = |start: f32, length: f32, step: f32, far: bool, least: f32| {
        if far {
            (start, (length + step).max(least))
        } else {
            let new = (length - step).max(least);
            (start + length - new, new)
        }
    };
    let (x, width) = axis(area.x, area.width, step.x, corner.0, pixel.width);
    let (y, height) = axis(area.y, area.height, step.y, corner.1, pixel.height);
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

/// `area` kept on the picture: cut when its size changes, pushed back when it moves.
fn kept_near(area: Rectangle, whole: Rectangle, cut: bool) -> Rectangle {
    if cut {
        return area.intersection(&whole).unwrap_or(area);
    }
    Rectangle {
        x: area.x.clamp(0.0, (whole.width - area.width).max(0.0)),
        y: area.y.clamp(0.0, (whole.height - area.height).max(0.0)),
        ..area
    }
}
