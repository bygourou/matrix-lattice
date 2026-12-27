//! The picture of the image editor, and the drawing on it (17.11): shows a [`Preview`], turns drags
//! into [`Mark`]s or a crop, and draws what the preview does not have yet.
//!
//! A drag stays in the widget until it ends, so drawing never waits for the preview nor for the
//! app: only then is [`Event::Drawn`] or [`Event::Cropped`] sent.
//!
//! Keyboard: Tab focuses the picture. Space sends [`Event::Place`], the arrows [`Event::Nudge`], and
//! Escape gives up the drag that runs.

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::image::Renderer as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, image, mouse};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::canvas::{self, LineCap, LineJoin, Path, Stroke};
use iced::{
    Border, Color, Element, Event as IcedEvent, Length, Point, Rectangle, Size, Theme, Vector,
    touch,
};

use super::accessible;
use super::focusable::draw_ring;
use crate::image_edit::codec::{Preview, far_enough};
use crate::image_edit::{Ink, Mark, Turn, arrow_lines, between};
use crate::theme;
use crate::theme::colour::{BLACK, WHITE};

type Renderer = iced::Renderer;

/// Room kept around the picture, in px: the grips of the crop go over its edges.
const MARGIN: f32 = 10.0;
/// The most a small picture is enlarged.
const MAX_ZOOM: f32 = 3.0;
/// The side of a grip of the crop, in px.
const GRIP: f32 = 11.0;
/// How near a side the pointer takes it, in px.
const REACH: f32 = 14.0;
/// A drag shorter than this is a click, in px: it draws nothing, but for the pen.
const CLICK: f32 = 3.0;
/// How far the pen goes before a new point is kept, in px.
const PEN_STEP: f32 = 1.5;
/// The most points of one stroke.
const MAX_POINTS: usize = 20_000;
/// The smallest crop, in px on screen.
const MIN_CROP: f32 = 16.0;
/// How dark what a crop leaves out is.
const DIM: f32 = 0.6;

/// What a drag draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    /// A solid box.
    Cover(Ink),
    /// An area to pixelate. The mark sent has no block size yet.
    Pixelate,
    /// A freehand line of this width, in pixels of the picture.
    Pen(f32, Ink),
    /// The outline of a rectangle.
    Outline(f32, Ink),
    /// An arrow.
    Arrow(f32, Ink),
    /// The crop: what is kept, in pixels of the picture, and the width over the height it must
    /// have, as shown.
    Crop(Rectangle, Option<f32>),
}

/// What the user did on the picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Ended a drag with a drawing tool.
    Drawn(Mark),
    /// Ended a drag of the crop: what is kept now.
    Cropped(Rectangle),
    /// Pressed Space.
    Place,
    /// Pressed an arrow key: a step across and down, as shown. The flag is the Shift key: change
    /// the size rather than the place.
    Nudge(Vector, bool),
}

/// Where the picture is on screen, and how a place goes from one to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    /// Where it is drawn.
    frame: Rectangle,
    /// The part of the picture shown.
    region: Rectangle,
    turn: Turn,
}

impl View {
    /// `region` turned by `turn`, as large as fits in `bounds`.
    fn fitted(bounds: Rectangle, region: Rectangle, turn: Turn) -> Self {
        let size = turn.size(region.size());
        let room = bounds.shrink(MARGIN);
        let zoom = (room.width / size.width.max(1.0))
            .min(room.height / size.height.max(1.0))
            .clamp(0.0, MAX_ZOOM);
        let size = Size::new(size.width * zoom, size.height * zoom);
        Self {
            frame: Rectangle {
                x: (bounds.center_x() - size.width / 2.0).round(),
                y: (bounds.center_y() - size.height / 2.0).round(),
                width: size.width,
                height: size.height,
            },
            region,
            turn,
        }
    }

    /// Pixels of the screen per pixel of the picture.
    fn zoom(&self) -> f32 {
        self.frame.width / self.turn.size(self.region.size()).width.max(1.0)
    }

    /// The place of the picture at `point` of the screen, kept inside the part shown.
    fn picture(&self, point: Point) -> Point {
        let zoom = self.zoom().max(f32::EPSILON);
        let size = self.turn.size(self.region.size());
        let at = Point::new(
            ((point.x - self.frame.x) / zoom).clamp(0.0, size.width),
            ((point.y - self.frame.y) / zoom).clamp(0.0, size.height),
        );
        let at = self.turn.undo(at, self.region.size());
        Point::new(self.region.x + at.x, self.region.y + at.y)
    }

    /// Where `point` of the picture is on the screen.
    fn screen(&self, point: Point) -> Point {
        let zoom = self.zoom();
        let at = Point::new(point.x - self.region.x, point.y - self.region.y);
        let at = self.turn.apply(at, self.region.size());
        Point::new(self.frame.x + at.x * zoom, self.frame.y + at.y * zoom)
    }

    fn screen_area(&self, area: Rectangle) -> Rectangle {
        between(self.screen(area.position()), self.screen(far(area)))
    }

    fn picture_area(&self, area: Rectangle) -> Rectangle {
        between(self.picture(area.position()), self.picture(far(area)))
    }
}

/// The corner opposite to the position.
fn far(area: Rectangle) -> Point {
    Point::new(area.x + area.width, area.y + area.height)
}

/// What a drag of the crop moves: a side for -1 (left, top) or 1 (right, bottom) on each axis. None
/// of them: all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Grip {
    across: i8,
    down: i8,
}

impl Grip {
    /// The eight grips of a crop.
    const ALL: [(i8, i8); 8] = [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ];

    /// The grip of `area` near `point`, `None` when it is away from its sides.
    fn at(area: Rectangle, point: Point) -> Option<Self> {
        let axis = |at: f32, start: f32, length: f32| {
            // Of a small crop, the nearest side.
            let (first, last) = ((at - start).abs(), (at - start - length).abs());
            if first.min(last) > REACH {
                0
            } else if first < last {
                -1
            } else {
                1
            }
        };
        if !area.expand(REACH).contains(point) {
            return None;
        }
        let grip = Self {
            across: axis(point.x, area.x, area.width),
            down: axis(point.y, area.y, area.height),
        };
        (grip != Self::default()).then_some(grip)
    }

    fn cursor(self) -> mouse::Interaction {
        match (self.across, self.down) {
            (0, 0) => mouse::Interaction::Grab,
            (0, _) => mouse::Interaction::ResizingVertically,
            (_, 0) => mouse::Interaction::ResizingHorizontally,
            (across, down) if across == down => mouse::Interaction::ResizingDiagonallyDown,
            _ => mouse::Interaction::ResizingDiagonallyUp,
        }
    }
}

/// `area` with the sides of `grip` moved to `to`, inside `limits`, at least [`MIN_CROP`] on each
/// side, and of the shape `ratio` (width over height) if there is one.
fn resized(
    area: Rectangle,
    grip: Grip,
    to: Point,
    limits: Rectangle,
    ratio: Option<f32>,
) -> Rectangle {
    // One axis: its new start and length, then the place that does not move and the room from it.
    let axis = |side: i8, start: f32, length: f32, to: f32, first: f32, last: f32| {
        let end = start + length;
        let least = MIN_CROP.min(last - first);
        match side {
            -1 => {
                let start = to.clamp(first, (end - least).max(first));
                (start, end - start)
            }
            1 => (start, to.clamp((start + least).min(last), last) - start),
            _ => (start, length),
        }
    };
    let (right, bottom) = (limits.x + limits.width, limits.y + limits.height);
    let (x, width) = axis(grip.across, area.x, area.width, to.x, limits.x, right);
    let (y, height) = axis(grip.down, area.y, area.height, to.y, limits.y, bottom);
    let free = Rectangle {
        x,
        y,
        width,
        height,
    };
    let Some(ratio) = ratio else {
        return free;
    };
    // The room on an axis: from the side that stays, or around the middle when none is moved.
    let room = |side: i8, start: f32, length: f32, first: f32, last: f32| match side {
        -1 => start + length - first,
        1 => last - start,
        _ => 2.0 * (start + length / 2.0 - first).min(last - start - length / 2.0),
    };
    let most = room(grip.across, area.x, area.width, limits.x, right)
        .min(room(grip.down, area.y, area.height, limits.y, bottom) * ratio);
    let wanted = match (grip.across, grip.down) {
        (0, _) => free.height * ratio,
        (_, 0) => free.width,
        _ => free.width.max(free.height * ratio),
    };
    let width = wanted.min(most);
    let height = width / ratio;
    let place = |side: i8, start: f32, length: f32, new: f32| match side {
        -1 => start + length - new,
        1 => start,
        _ => start + (length - new) / 2.0,
    };
    Rectangle {
        x: place(grip.across, area.x, area.width, width),
        y: place(grip.down, area.y, area.height, height),
        width,
        height,
    }
}

/// The largest area of shape `ratio` in the middle of `area`.
pub fn shaped(area: Rectangle, ratio: f32) -> Rectangle {
    let width = area.width.min(area.height * ratio);
    let height = width / ratio;
    Rectangle {
        x: area.x + (area.width - width) / 2.0,
        y: area.y + (area.height - height) / 2.0,
        width,
        height,
    }
}

/// The picture of `preview`. `missing` are the marks it does not have yet. `on_event` gets what the
/// user does.
pub fn surface<'a, M: 'a>(
    preview: &Preview,
    missing: Vec<Mark>,
    tool: Tool,
    label: &str,
    on_event: impl Fn(Event) -> M + 'a,
) -> Element<'a, M> {
    let tokens = theme::active();
    accessible::labelled(
        Element::new(Surface {
            handle: preview.handle.clone(),
            region: preview.region,
            turn: preview.turn,
            missing,
            tool,
            on_event: Box::new(on_event),
            ring: tokens.colors.border_focused,
            under: tokens.colors.bg_subtle_primary,
            blocks: tokens.colors.icon_disabled,
            radius: tokens.radius.md,
        }),
        label,
    )
}

struct Surface<'a, M> {
    handle: image::Handle,
    region: Rectangle,
    turn: Turn,
    missing: Vec<Mark>,
    tool: Tool,
    on_event: Box<dyn Fn(Event) -> M + 'a>,
    ring: Color,
    /// Shows through a transparent picture.
    under: Color,
    /// An area to pixelate, until the preview has it.
    blocks: Color,
    radius: f32,
}

/// The state across frames.
#[derive(Default)]
struct State {
    focused: bool,
    /// Whether the focus came from the keyboard: only then is it shown.
    ring: bool,
    drag: Option<Drag>,
    /// Where the last event put the pointer. The cursor iced gives is the one after all the events
    /// of a frame: on a slow frame, a press read from it starts the box too late.
    pointer: Option<Point>,
    /// What was shown when the drag started: it ends for nothing if that changes under it.
    dragged_on: Option<(Rectangle, Turn)>,
    /// The picture the renderer has, and what keeps it there.
    loaded: Option<(image::Id, Option<image::Allocation>)>,
}

/// A drag that runs, in pixels of the screen for the crop, of the picture for the rest: the window
/// can change under it.
enum Drag {
    /// From a corner to the other, or along an arrow.
    Line(Point, Point),
    /// A stroke of the pen.
    Stroke(Vec<Point>),
    /// The crop when it started, what is moved, where the pointer took it, and the crop now.
    Crop {
        start: Rectangle,
        grip: Grip,
        from: Point,
        now: Rectangle,
    },
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
        self.ring = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
        self.ring = false;
    }
}

impl<M> Surface<'_, M> {
    fn view(&self, bounds: Rectangle) -> View {
        View::fitted(bounds, self.region, self.turn)
    }

    /// The start of a drag at `point` of the screen.
    fn pressed(&self, view: &View, point: Point) -> Drag {
        match self.tool {
            Tool::Pen(..) => Drag::Stroke(vec![view.picture(point)]),
            Tool::Crop(area, _) => {
                let start = view.screen_area(area);
                let whole = start.width >= view.frame.width - 1.0
                    && start.height >= view.frame.height - 1.0;
                let grip = match Grip::at(start, point) {
                    Some(grip) => Some(grip),
                    // The whole picture has nowhere to go: the drag draws a crop.
                    None if start.contains(point) && !whole => Some(Grip::default()),
                    None => None,
                };
                match grip {
                    Some(grip) => Drag::Crop {
                        start,
                        grip,
                        from: point,
                        now: start,
                    },
                    None => {
                        let at = Point::new(
                            point.x.clamp(view.frame.x, view.frame.x + view.frame.width),
                            point
                                .y
                                .clamp(view.frame.y, view.frame.y + view.frame.height),
                        );
                        Drag::Crop {
                            start: Rectangle::new(at, Size::ZERO),
                            grip: Grip { across: 1, down: 1 },
                            from: at,
                            now: start,
                        }
                    }
                }
            }
            _ => {
                let at = view.picture(point);
                Drag::Line(at, at)
            }
        }
    }

    /// The pointer moved to `point` of the screen.
    fn dragged(&self, view: &View, drag: &mut Drag, point: Point) {
        match drag {
            Drag::Line(_, to) => *to = view.picture(point),
            Drag::Stroke(points) => {
                let at = view.picture(point);
                let least = PEN_STEP / view.zoom().max(f32::EPSILON);
                if points.len() < MAX_POINTS
                    && points
                        .last()
                        .is_none_or(|last| far_enough(*last, at, least))
                {
                    points.push(at);
                }
            }
            Drag::Crop {
                start,
                grip,
                from,
                now,
            } => {
                let Tool::Crop(_, ratio) = self.tool else {
                    return;
                };
                let limits = view.frame;
                if start.size() == Size::ZERO {
                    // A new crop: from where it started to the pointer, whichever way it goes.
                    if !far_enough(*from, point, CLICK) {
                        return;
                    }
                    let grip = Grip {
                        across: if point.x < from.x { -1 } else { 1 },
                        down: if point.y < from.y { -1 } else { 1 },
                    };
                    *now = resized(*start, grip, point, limits, ratio);
                } else if *grip == Grip::default() {
                    let place = |start: f32, length: f32, by: f32, first: f32, room: f32| {
                        (start + by).clamp(first, (first + room - length).max(first))
                    };
                    *now = Rectangle {
                        x: place(
                            start.x,
                            start.width,
                            point.x - from.x,
                            limits.x,
                            limits.width,
                        ),
                        y: place(
                            start.y,
                            start.height,
                            point.y - from.y,
                            limits.y,
                            limits.height,
                        ),
                        ..*start
                    };
                } else {
                    // From where the side was, not from where the pointer took it.
                    let side = |side: i8, start: f32, length: f32| match side {
                        -1 => start,
                        _ => start + length,
                    };
                    let to = Point::new(
                        side(grip.across, start.x, start.width) + point.x - from.x,
                        side(grip.down, start.y, start.height) + point.y - from.y,
                    );
                    *now = resized(*start, *grip, to, limits, ratio);
                }
            }
        }
    }

    /// What the drag gives when it ends.
    fn released(&self, view: &View, drag: Drag) -> Option<Event> {
        match drag {
            Drag::Crop { start, now, .. } => {
                (now != start).then(|| Event::Cropped(view.picture_area(now)))
            }
            Drag::Line(from, to)
                if !far_enough(from, to, CLICK / view.zoom().max(f32::EPSILON)) =>
            {
                None
            }
            drag => self.mark(&drag).map(Event::Drawn),
        }
    }

    /// What the drag draws so far.
    fn mark(&self, drag: &Drag) -> Option<Mark> {
        Some(match (drag, self.tool) {
            (Drag::Line(from, to), Tool::Cover(ink)) => Mark::Cover {
                area: between(*from, *to),
                ink,
            },
            (Drag::Line(from, to), Tool::Pixelate) => Mark::Pixelate {
                area: between(*from, *to),
                block: 0.0,
            },
            (Drag::Line(from, to), Tool::Outline(width, ink)) => Mark::Outline {
                area: between(*from, *to),
                width,
                ink,
            },
            (Drag::Line(from, to), Tool::Arrow(width, ink)) => Mark::Arrow {
                from: *from,
                to: *to,
                width,
                ink,
            },
            (Drag::Stroke(points), Tool::Pen(width, ink)) => Mark::Pen {
                points: points.clone(),
                width,
                ink,
            },
            _ => return None,
        })
    }

    /// Draws `mark` over the picture, as the preview will.
    fn draw_mark(&self, frame: &mut canvas::Frame, view: &View, origin: Vector, mark: &Mark) {
        let at = |point: Point| view.screen(point) - origin;
        let zoom = view.zoom();
        let stroke = |width: f32, ink: Ink| Stroke {
            width: (width * zoom).max(1.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default().with_color(ink.into())
        };
        match mark {
            Mark::Cover { area, ink } => {
                let area = view.screen_area(*area) - origin;
                frame.fill_rectangle(area.position(), area.size(), Color::from(*ink));
            }
            Mark::Pixelate { area, .. } => {
                let area = view.screen_area(*area) - origin;
                frame.fill_rectangle(area.position(), area.size(), self.blocks);
            }
            Mark::Pen { points, width, ink } => match points.as_slice() {
                [] => {}
                [dot] => {
                    let radius = (width * zoom / 2.0).max(0.5);
                    frame.fill(&Path::circle(at(*dot), radius), Color::from(*ink));
                }
                [first, rest @ ..] => {
                    let path = Path::new(|path| {
                        path.move_to(at(*first));
                        for point in rest {
                            path.line_to(at(*point));
                        }
                    });
                    frame.stroke(&path, stroke(*width, *ink));
                }
            },
            Mark::Outline { area, width, ink } => {
                let area = view.screen_area(*area) - origin;
                let path = Path::rectangle(area.position(), area.size());
                frame.stroke(&path, stroke(*width, *ink));
            }
            Mark::Arrow {
                from,
                to,
                width,
                ink,
            } => {
                for (a, b) in arrow_lines(*from, *to, *width) {
                    frame.stroke(&Path::line(at(a), at(b)), stroke(*width, *ink));
                }
            }
        }
    }

    /// Darkens what the crop leaves out, and draws its sides and its grips.
    fn draw_crop(&self, renderer: &mut Renderer, view: &View, area: Rectangle) {
        // On whole pixels: the four dark parts meet without a seam.
        let start = Point::new(area.x.round(), area.y.round());
        let end = Point::new(
            (area.x + area.width).round(),
            (area.y + area.height).round(),
        );
        let area = between(start, end);
        let mut fill = |bounds: Rectangle, colour: Color| {
            if bounds.width > 0.0 && bounds.height > 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds,
                        ..Quad::default()
                    },
                    colour,
                );
            }
        };
        let whole = view.frame;
        let dim = BLACK.scale_alpha(DIM);
        let (end, whole_end) = (far(area), far(whole));
        fill(
            Rectangle {
                height: area.y - whole.y,
                ..whole
            },
            dim,
        );
        fill(
            Rectangle {
                y: end.y,
                height: whole_end.y - end.y,
                ..whole
            },
            dim,
        );
        fill(
            Rectangle {
                width: area.x - whole.x,
                x: whole.x,
                ..area
            },
            dim,
        );
        fill(
            Rectangle {
                x: end.x,
                width: whole_end.x - end.x,
                ..area
            },
            dim,
        );
        // A light line in a dark one: seen on any picture.
        let line = |renderer: &mut Renderer, bounds: Rectangle, colour: Color| {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border {
                        color: colour,
                        width: 1.0,
                        ..Border::default()
                    },
                    ..Quad::default()
                },
                Color::TRANSPARENT,
            );
        };
        line(renderer, area.expand(1.0), BLACK);
        line(renderer, area, WHITE);
        for (across, down) in Grip::ALL {
            let centre = Point::new(
                area.center_x() + f32::from(across) * area.width / 2.0,
                area.center_y() + f32::from(down) * area.height / 2.0,
            );
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle {
                        x: centre.x - GRIP / 2.0,
                        y: centre.y - GRIP / 2.0,
                        width: GRIP,
                        height: GRIP,
                    },
                    border: Border {
                        color: BLACK,
                        width: 1.0,
                        radius: 2.0.into(),
                    },
                    ..Quad::default()
                },
                WHITE,
            );
        }
    }
}

impl<M> Widget<M, Theme, Renderer> for Surface<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        // The pixels are given to the renderer before they are drawn (a few milliseconds, once per
        // preview): loaded behind, as other pictures are, each change would blink.
        let state = tree.state.downcast_mut::<State>();
        let id = self.handle.id();
        if state.loaded.as_ref().is_none_or(|(old, _)| *old != id) {
            state.loaded = Some((id, renderer.load_image(&self.handle).ok()));
        }
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let state = tree.state.downcast_ref::<State>();
        let view = self.view(bounds);
        renderer.fill_quad(
            Quad {
                bounds: view.frame,
                ..Quad::default()
            },
            self.under,
        );
        renderer.draw_image(image::Image::new(self.handle.clone()), view.frame, clip);
        // Over the picture: a layer draws its images last.
        renderer.with_layer(clip, |renderer| {
            let drawn = state.drag.as_ref().and_then(|drag| self.mark(drag));
            if !self.missing.is_empty() || drawn.is_some() {
                let origin = Vector::new(view.frame.x, view.frame.y);
                // Cut to the picture, as the file is.
                let mut frame = canvas::Frame::new(renderer, view.frame.size());
                for mark in self.missing.iter().chain(&drawn) {
                    self.draw_mark(&mut frame, &view, origin, mark);
                }
                let geometry = frame.into_geometry();
                renderer.with_layer(view.frame, |renderer| {
                    renderer.with_translation(origin, |renderer| {
                        renderer.draw_geometry(geometry);
                    });
                });
            }
        });
        renderer.with_layer(clip, |renderer| {
            if let Tool::Crop(area, _) = self.tool {
                let area = match &state.drag {
                    Some(Drag::Crop { now, .. }) => *now,
                    _ => view.screen_area(area),
                };
                self.draw_crop(renderer, &view, area);
            }
            if state.ring && state.drag.is_none() {
                draw_ring(renderer, bounds, self.ring, self.radius);
            }
        });
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        operation.focusable(None, layout.bounds(), state);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &IcedEvent,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        if state.drag.is_some() && state.dragged_on != Some((self.region, self.turn)) {
            state.drag = None;
        }
        match event {
            IcedEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | IcedEvent::Touch(touch::Event::FingerPressed { .. }) => {
                if let IcedEvent::Touch(touch::Event::FingerPressed { position, .. }) = event {
                    state.pointer = Some(*position);
                }
                // The cursor says whether the pointer is on the picture and nothing is over it.
                let point = match (cursor.is_levitating(), state.pointer) {
                    (false, Some(point)) => bounds.contains(point).then_some(point),
                    _ => cursor.position_over(bounds),
                };
                match point {
                    Some(point) => {
                        state.focused = true;
                        state.ring = false;
                        state.drag = Some(self.pressed(&self.view(bounds), point));
                        state.dragged_on = Some((self.region, self.turn));
                        shell.request_redraw();
                        shell.capture_event();
                    }
                    None if state.focused => {
                        state.unfocus();
                        shell.request_redraw();
                    }
                    None => {}
                }
            }
            IcedEvent::Mouse(mouse::Event::CursorMoved { position })
            | IcedEvent::Touch(touch::Event::FingerMoved { position, .. }) => {
                let view = self.view(bounds);
                state.pointer = Some(*position);
                if let Some(drag) = &mut state.drag {
                    self.dragged(&view, drag, *position);
                    shell.request_redraw();
                    shell.capture_event();
                }
            }
            IcedEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | IcedEvent::Touch(
                touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. },
            ) => {
                if let Some(drag) = state.drag.take() {
                    if let Some(event) = self.released(&self.view(bounds), drag) {
                        shell.publish((self.on_event)(event));
                    }
                    shell.request_redraw();
                    shell.capture_event();
                }
            }
            IcedEvent::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) if state.drag.is_some() => {
                state.drag = None;
                shell.request_redraw();
                shell.capture_event();
            }
            IcedEvent::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if state.focused && state.drag.is_none() && !modifiers.command() =>
            {
                let event = match key {
                    Key::Named(Named::Space) => Event::Place,
                    Key::Named(Named::ArrowLeft) => {
                        Event::Nudge(Vector::new(-1.0, 0.0), modifiers.shift())
                    }
                    Key::Named(Named::ArrowRight) => {
                        Event::Nudge(Vector::new(1.0, 0.0), modifiers.shift())
                    }
                    Key::Named(Named::ArrowUp) => {
                        Event::Nudge(Vector::new(0.0, -1.0), modifiers.shift())
                    }
                    Key::Named(Named::ArrowDown) => {
                        Event::Nudge(Vector::new(0.0, 1.0), modifiers.shift())
                    }
                    _ => return,
                };
                shell.publish((self.on_event)(event));
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if let Some(Drag::Crop { grip, .. }) = &state.drag {
            return match grip.cursor() {
                mouse::Interaction::Grab => mouse::Interaction::Grabbing,
                cursor => cursor,
            };
        }
        let Some(point) = cursor.position_over(layout.bounds()) else {
            return mouse::Interaction::None;
        };
        if let Tool::Crop(area, _) = self.tool {
            let view = self.view(layout.bounds());
            if let Some(grip) = Grip::at(view.screen_area(area), point) {
                return grip.cursor();
            }
        }
        mouse::Interaction::Crosshair
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: Rectangle = Rectangle {
        x: 100.0,
        y: 50.0,
        width: 400.0,
        height: 200.0,
    };

    fn near(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
    }

    #[test]
    fn a_place_goes_to_the_screen_and_back_whatever_the_turn() {
        let window = Rectangle::with_size(Size::new(700.0, 500.0));
        for turn in [
            Turn::default(),
            Turn::default().right(),
            Turn::default().flipped_across(),
            Turn::default().left().flipped_down(),
        ] {
            let view = View::fitted(window, PICTURE, turn);
            assert!(window.contains(view.frame.position()) && window.contains(far(view.frame)));
            for point in [
                PICTURE.position(),
                Point::new(130.0, 210.0),
                far(PICTURE),
                PICTURE.center(),
            ] {
                let back = view.picture(view.screen(point));
                assert!(near(back, point), "{turn:?}: {point:?} {back:?}");
            }
            // Outside the picture is its edge.
            let out = view.picture(Point::new(-50.0, -50.0));
            assert!(PICTURE.expand(0.01).contains(out));
        }
    }

    /// All the events of a slow frame come together, with the last place of the pointer: the box
    /// still goes from where the button was pressed to where it was released.
    #[test]
    fn a_drag_in_one_frame_starts_where_the_button_was_pressed() {
        use iced::advanced::clipboard;
        use iced::advanced::renderer::Headless;
        use iced_test::runtime::user_interface::{Cache, UserInterface};

        let window = Size::new(700.0, 500.0);
        let surface: Element<'_, Event> = Element::new(Surface {
            handle: image::Handle::from_rgba(1, 1, vec![0; 4]),
            region: PICTURE,
            turn: Turn::default(),
            missing: Vec::new(),
            tool: Tool::Cover(Ink([0, 0, 0])),
            on_event: Box::new(|event| event),
            ring: BLACK,
            under: BLACK,
            blocks: BLACK,
            radius: 0.0,
        });
        let mut renderer = iced::futures::executor::block_on(Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut ui = UserInterface::build(surface, window, Cache::new(), &mut renderer);
        let view = View::fitted(Rectangle::with_size(window), PICTURE, Turn::default());
        let (from, to) = (Point::new(150.0, 80.0), Point::new(300.0, 120.0));
        let moved = |at: Point| {
            IcedEvent::Mouse(mouse::Event::CursorMoved {
                position: view.screen(at),
            })
        };
        let events = [
            moved(from),
            IcedEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            moved(to),
            IcedEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            // Already elsewhere when the frame is handled.
            moved(far(PICTURE)),
        ];
        let mut sent = Vec::new();
        let _ = ui.update(
            &events,
            mouse::Cursor::Available(view.screen(far(PICTURE))),
            &mut renderer,
            &mut clipboard::Null,
            &mut sent,
        );
        let [Event::Drawn(Mark::Cover { area, .. })] = sent.as_slice() else {
            panic!("expected one box, got {sent:?}");
        };
        assert!(
            near(area.position(), from) && near(far(*area), to),
            "{area:?}"
        );
    }

    #[test]
    fn a_small_picture_is_not_blown_up() {
        let window = Rectangle::with_size(Size::new(900.0, 900.0));
        let view = View::fitted(
            window,
            Rectangle::with_size(Size::new(20.0, 10.0)),
            Turn::default(),
        );
        assert_eq!(
            view.frame.size(),
            Size::new(20.0 * MAX_ZOOM, 10.0 * MAX_ZOOM)
        );
    }

    #[test]
    fn a_crop_stays_inside_and_keeps_its_shape() {
        let limits = Rectangle::with_size(Size::new(400.0, 300.0));
        let area = Rectangle {
            x: 100.0,
            y: 100.0,
            width: 160.0,
            height: 90.0,
        };
        let points = [
            Point::new(-900.0, -900.0),
            Point::new(900.0, 900.0),
            Point::new(180.0, 140.0),
            Point::new(30.0, 280.0),
        ];
        for (across, down) in Grip::ALL {
            for to in points {
                for ratio in [None, Some(1.0), Some(16.0 / 9.0), Some(0.5)] {
                    let area = ratio.map_or(area, |ratio| shaped(area, ratio));
                    let new = resized(area, Grip { across, down }, to, limits, ratio);
                    let inside = limits.expand(0.01);
                    assert!(
                        inside.contains(new.position()) && inside.contains(far(new)),
                        "{across} {down} {to:?} {ratio:?} {new:?}"
                    );
                    assert!(new.width > 5.0 && new.height > 5.0, "{new:?}");
                    if let Some(ratio) = ratio {
                        assert!((new.width / new.height - ratio).abs() < 0.01, "{new:?}");
                    }
                    // The side that is not taken stays.
                    if across == -1 {
                        assert!((far(new).x - far(area).x).abs() < 0.01);
                    }
                    if down == 1 {
                        assert!((new.y - area.y).abs() < 0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn the_grips_are_the_sides_and_the_corners() {
        let area = Rectangle::new(Point::new(100.0, 100.0), Size::new(200.0, 100.0));
        let grip = |x: f32, y: f32| Grip::at(area, Point::new(x, y)).map(|g| (g.across, g.down));
        assert_eq!(grip(95.0, 105.0), Some((-1, -1)));
        assert_eq!(grip(200.0, 205.0), Some((0, 1)));
        assert_eq!(grip(301.0, 150.0), Some((1, 0)));
        assert_eq!(grip(200.0, 150.0), None);
        assert_eq!(grip(400.0, 150.0), None);
    }
}
