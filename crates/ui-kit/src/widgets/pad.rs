//! The areas a value is dragged on: the saturation and brightness square and the hue bar of the
//! colour picker ([`super::colour_picker`]), and a plain [`slider`].
//!
//! A drag is told at most once per frame: the moves of the pointer between two frames are kept and
//! only the last one is sent when the next frame is drawn. A handler may then do real work (rebuild
//! the theme of the app) without the pointer running ahead of it.
//!
//! Keyboard: Tab focuses the area, the arrows move by a hundredth (a tenth with Shift), Home and End
//! go to the ends.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse};
use iced::gradient::Linear;
use iced::keyboard::{self, Key, key::Named};
use iced::{
    Background, Border, Color, Element, Event, Gradient, Length, Point, Rectangle, Size, Theme,
    touch, window,
};

use super::accessible;
use super::focusable::{Focus, draw_ring};
use crate::theme;
use crate::theme::colour::{BLACK, Hsv, WHITE};

type Renderer = iced::Renderer;

/// How far an arrow key moves the value.
const STEP: f32 = 0.01;
/// How far it moves with Shift.
const BIG_STEP: f32 = 0.1;
/// How many columns draw the square. Each is an exact gradient, so the colour under the handle is
/// the one chosen.
const COLUMNS: u16 = 48;
/// The most colours iced's gradients take.
const STOPS: u8 = 8;
/// Diameter of the handle, in px.
const HANDLE: f32 = 18.0;
/// Height of the track of a slider, in px.
const TRACK: f32 = 4.0;

/// What an area shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Face {
    /// Saturation to the right, brightness upward, at a hue.
    Square {
        /// The hue, in degrees.
        hue: f32,
    },
    /// Every hue, from left to right.
    Hues,
    /// A track filled up to the value.
    Track,
}

/// A position on an area: each axis from 0 to 1, from the left and from the bottom.
pub(super) type Position = (f32, f32);

/// An area showing `face` with its handle at `at`. `on_move` gets the new position, at most once per
/// frame; `on_done` is sent when a drag or a key press ends.
pub(super) fn pad<'a, M: Clone + 'a>(
    face: Face,
    at: Position,
    label: &str,
    height: f32,
    on_move: impl Fn(Position) -> M + 'a,
    on_done: M,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    accessible::labelled(
        Element::new(Pad {
            face,
            at,
            height,
            on_move: Box::new(on_move),
            on_done,
            look: Look {
                ring: colours.border_focused,
                line: colours.border_interactive_secondary,
                track: colours.bg_subtle_primary,
                fill: colours.bg_action_primary_rest,
                knob: colours.bg_canvas_default,
                radius: tokens.radius.sm,
            },
        }),
        label,
    )
}

/// A slider over `range`, at `value`. `on_change` gets the new value, at most once per frame;
/// `on_done` is sent when a drag or a key press ends.
pub fn slider<'a, M: Clone + 'a>(
    label: &str,
    range: std::ops::RangeInclusive<u8>,
    value: u8,
    on_change: impl Fn(u8) -> M + 'a,
    on_done: M,
) -> Element<'a, M> {
    let (start, end) = (f32::from(*range.start()), f32::from(*range.end()));
    let span = (end - start).max(1.0);
    let at = ((f32::from(value) - start) / span).clamp(0.0, 1.0);
    pad(
        Face::Track,
        (at, 0.5),
        &format!("{label}: {value}"),
        HANDLE + 6.0,
        // In range: the position is between 0 and 1.
        move |(x, _)| on_change((start + x * span).round() as u8),
        on_done,
    )
}

/// The colours of the control itself.
struct Look {
    ring: Color,
    line: Color,
    track: Color,
    fill: Color,
    knob: Color,
    radius: f32,
}

struct Pad<'a, M> {
    face: Face,
    at: Position,
    height: f32,
    on_move: Box<dyn Fn(Position) -> M + 'a>,
    on_done: M,
    look: Look,
}

/// The state of an area across frames.
#[derive(Default)]
struct State {
    focus: Focus,
    /// Where the handle is while it is dragged: it stays under the pointer.
    dragged: Option<Position>,
    /// The last move, not told yet.
    pending: Option<Position>,
}

impl<M> Pad<'_, M> {
    /// Whether the area has a vertical axis.
    fn is_plane(&self) -> bool {
        matches!(self.face, Face::Square { .. })
    }

    /// The part of `bounds` the handle's centre moves in: a track keeps its knob inside.
    fn field(&self, bounds: Rectangle) -> Rectangle {
        match self.face {
            Face::Square { .. } => bounds,
            Face::Hues | Face::Track => Rectangle {
                x: bounds.x + HANDLE / 2.0,
                width: (bounds.width - HANDLE).max(1.0),
                ..bounds
            },
        }
    }

    /// The position of `point` on the area, kept inside.
    fn position(&self, bounds: Rectangle, point: Point) -> Position {
        let field = self.field(bounds);
        let x = ((point.x - field.x) / field.width.max(1.0)).clamp(0.0, 1.0);
        let y = 1.0 - ((point.y - field.y) / field.height.max(1.0)).clamp(0.0, 1.0);
        (x, if self.is_plane() { y } else { self.at.1 })
    }

    /// The position after `key`, `None` when the key does nothing here.
    fn moved_by(&self, key: Named, step: f32) -> Option<Position> {
        let (x, y) = self.at;
        let plane = self.is_plane();
        let (x, y) = match key {
            Named::ArrowLeft => (x - step, y),
            Named::ArrowRight => (x + step, y),
            Named::ArrowUp if plane => (x, y + step),
            Named::ArrowDown if plane => (x, y - step),
            Named::ArrowUp => (x + step, y),
            Named::ArrowDown => (x - step, y),
            Named::Home => (0.0, y),
            Named::End => (1.0, y),
            _ => return None,
        };
        Some((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
    }

    fn draw_face(&self, renderer: &mut Renderer, bounds: Rectangle, at: Position) {
        match self.face {
            Face::Square { hue } => {
                let width = bounds.width / f32::from(COLUMNS);
                for column in 0..COLUMNS {
                    let s = (f32::from(column) + 0.5) / f32::from(COLUMNS);
                    let mut shade = Linear::new(std::f32::consts::PI);
                    for stop in 0..STOPS {
                        let down = f32::from(stop) / f32::from(STOPS - 1);
                        let v = 1.0 - down;
                        shade = shade.add_stop(down, Hsv { h: hue, s, v }.colour());
                    }
                    let left = bounds.x + f32::from(column) * width;
                    renderer.fill_quad(
                        Quad {
                            bounds: Rectangle {
                                x: left,
                                // Over the next column, so no gap shows between two of them.
                                width: (width + 1.0).min(bounds.x + bounds.width - left),
                                ..bounds
                            },
                            ..Quad::default()
                        },
                        Background::Gradient(Gradient::Linear(shade)),
                    );
                }
                self.draw_line(renderer, bounds);
            }
            Face::Hues => {
                let mut rainbow = Linear::new(std::f32::consts::FRAC_PI_2);
                for stop in 0..STOPS {
                    let along = f32::from(stop) / f32::from(STOPS - 1);
                    let hue = Hsv {
                        h: along * 360.0,
                        s: 1.0,
                        v: 1.0,
                    };
                    rainbow = rainbow.add_stop(along, hue.colour());
                }
                renderer.fill_quad(
                    Quad {
                        bounds,
                        border: Border {
                            radius: (bounds.height / 2.0).into(),
                            ..Border::default()
                        },
                        ..Quad::default()
                    },
                    Background::Gradient(Gradient::Linear(rainbow)),
                );
            }
            Face::Track => {
                let y = bounds.y + (bounds.height - TRACK) / 2.0;
                let rail = |width: f32| Quad {
                    bounds: Rectangle {
                        y,
                        width,
                        height: TRACK,
                        ..bounds
                    },
                    border: Border {
                        color: self.look.line,
                        width: 0.5,
                        radius: (TRACK / 2.0).into(),
                    },
                    ..Quad::default()
                };
                renderer.fill_quad(rail(bounds.width), self.look.track);
                let field = self.field(bounds);
                let to = field.x + at.0 * field.width - bounds.x;
                renderer.fill_quad(rail(to), self.look.fill);
            }
        }
    }

    /// The thin outline of the square: its white corner must show on a white panel.
    fn draw_line(&self, renderer: &mut Renderer, bounds: Rectangle) {
        renderer.fill_quad(
            Quad {
                bounds,
                border: Border {
                    color: self.look.line,
                    width: 1.0,
                    ..Border::default()
                },
                ..Quad::default()
            },
            Color::TRANSPARENT,
        );
    }

    /// The handle: a disc of the colour under it in a white and a dark ring, seen on any colour, or
    /// the knob of a slider.
    fn draw_handle(&self, renderer: &mut Renderer, bounds: Rectangle, (x, y): Position) {
        let field = self.field(bounds);
        let (fill, inner, outer) = match self.face {
            Face::Square { hue } => (Hsv { h: hue, s: x, v: y }.colour(), WHITE, BLACK),
            Face::Hues => {
                let hue = Hsv {
                    h: x * 360.0,
                    s: 1.0,
                    v: 1.0,
                };
                (hue.colour(), WHITE, BLACK)
            }
            Face::Track => (self.look.knob, self.look.fill, self.look.fill),
        };
        let centre = Point::new(
            field.x + x * field.width,
            if self.is_plane() {
                field.y + (1.0 - y) * field.height
            } else {
                field.center_y()
            },
        );
        let disc = |diameter: f32, colour: Color, width: f32| Quad {
            bounds: Rectangle {
                x: centre.x - diameter / 2.0,
                y: centre.y - diameter / 2.0,
                width: diameter,
                height: diameter,
            },
            border: Border {
                color: colour,
                width,
                radius: (diameter / 2.0).into(),
            },
            ..Quad::default()
        };
        renderer.fill_quad(disc(HANDLE, outer, 1.0), outer);
        renderer.fill_quad(disc(HANDLE - 2.0, inner, 2.0), fill);
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Pad<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, self.height)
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
        if bounds.intersection(viewport).is_none() {
            return;
        }
        let state = tree.state.downcast_ref::<State>();
        let at = state.dragged.unwrap_or(self.at);
        self.draw_face(renderer, bounds, at);
        // Its own layer, so the handle is over the gradients and is not cut at the edges.
        let around = bounds.expand(HANDLE);
        if let Some(clip) = around.intersection(viewport) {
            renderer.with_layer(clip, |renderer| {
                self.draw_handle(renderer, bounds, at);
                if state.focus.focused && state.dragged.is_none() {
                    draw_ring(
                        renderer,
                        bounds.expand(3.0),
                        self.look.ring,
                        self.look.radius + 3.0,
                    );
                }
            });
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        operation.focusable(None, layout.bounds(), &mut state.focus);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                match cursor.position_over(bounds) {
                    Some(point) => {
                        let at = self.position(bounds, point);
                        state.dragged = Some(at);
                        state.pending = Some(at);
                        // The arrows go on from where the mouse left; the ring waits for them.
                        state.focus.focus();
                        shell.request_redraw();
                        shell.capture_event();
                    }
                    None if state.focus.is_focused() => {
                        state.focus.unfocus();
                        shell.request_redraw();
                    }
                    None => {}
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position })
            | Event::Touch(touch::Event::FingerMoved { position, .. })
                if state.dragged.is_some() =>
            {
                // Inside a scroll area the cursor is given in the content's coordinates, not the
                // event.
                let point = cursor.land().position().unwrap_or(*position);
                let at = self.position(bounds, point);
                state.dragged = Some(at);
                state.pending = Some(at);
                shell.request_redraw();
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
                if state.dragged.is_some() =>
            {
                state.dragged = None;
                if let Some(at) = state.pending.take() {
                    shell.publish((self.on_move)(at));
                }
                shell.publish(self.on_done.clone());
                shell.capture_event();
            }
            Event::Window(window::Event::RedrawRequested(_)) => {
                if let Some(at) = state.pending.take() {
                    shell.publish((self.on_move)(at));
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key),
                modifiers,
                ..
            }) if state.focus.is_focused() => {
                let step = if modifiers.shift() { BIG_STEP } else { STEP };
                if let Some(at) = self.moved_by(*key, step) {
                    shell.publish((self.on_move)(at));
                    shell.publish(self.on_done.clone());
                    shell.capture_event();
                }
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
        let dragged = tree.state.downcast_ref::<State>().dragged.is_some();
        if dragged || cursor.is_over(layout.bounds()) {
            if self.is_plane() {
                mouse::Interaction::Crosshair
            } else {
                mouse::Interaction::Pointer
            }
        } else {
            mouse::Interaction::None
        }
    }
}

#[cfg(test)]
mod tests;
