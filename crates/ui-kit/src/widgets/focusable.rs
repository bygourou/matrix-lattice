//! A control the Tab key reaches: iced 0.14 gives buttons no focus (D24), so a view that must work
//! without a mouse wraps them. Tab focuses the control, Enter and Space press it, and a ring shows
//! where the focus is.
//!
//! [`focusable`] keeps the look and the clicks of its content; `label` is its accessible name.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay};
use iced::keyboard::{self, Key, key::Named};
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Theme, Vector, touch};

use super::accessible;
use crate::theme;

type Renderer = iced::Renderer;

/// Width of the focus ring, in px.
pub(super) const RING: f32 = 2.0;

/// `content` (a button that sends `on_press` itself when clicked) reached by the Tab key. `None`
/// takes it out of the Tab order, as a disabled control.
pub fn focusable<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    label: &str,
    on_press: Option<M>,
) -> Element<'a, M> {
    let tokens = theme::active();
    accessible::labelled(
        Element::new(Control {
            content: content.into(),
            on_press,
            ring: tokens.colors.border_focused,
            radius: tokens.radius.md,
        }),
        label,
    )
}

/// Whether a control has the keyboard focus.
#[derive(Debug, Default)]
pub(super) struct Focus {
    pub(super) focused: bool,
}

impl Focusable for Focus {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

/// Draws the focus ring just inside `bounds`.
pub(super) fn draw_ring(renderer: &mut Renderer, bounds: Rectangle, colour: Color, radius: f32) {
    renderer.fill_quad(
        Quad {
            bounds,
            border: Border {
                color: colour,
                width: RING,
                radius: radius.into(),
            },
            ..Quad::default()
        },
        Color::TRANSPARENT,
    );
}

struct Control<'a, M> {
    content: Element<'a, M>,
    on_press: Option<M>,
    ring: Color,
    radius: f32,
}

impl<M: Clone> Widget<M, Theme, Renderer> for Control<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Focus>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Focus::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if tree.state.downcast_ref::<Focus>().focused {
            let bounds = layout.bounds();
            // Its own layer: over the content, whatever it draws.
            renderer.with_layer(bounds, |renderer| {
                draw_ring(renderer, bounds, self.ring, self.radius);
            });
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.on_press.is_some() {
            operation.focusable(None, layout.bounds(), tree.state.downcast_mut::<Focus>());
        }
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let focus = tree.state.downcast_mut::<Focus>();
        match event {
            // A click takes the focus away from every control, this one included: the ring is for
            // the keyboard.
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if focus.focused =>
            {
                focus.focused = false;
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter | Named::Space),
                ..
            }) if focus.focused && !shell.is_event_captured() => {
                if let Some(message) = &self.on_press {
                    shell.publish(message.clone());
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
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
