//! Input shield for full-window overlays: a transparent wrapper that captures mouse and touch
//! events its content did not take, so they do not reach the screen under the overlay.
//!
//! Layout, drawing and the widget tree are those of the content: the wrapper delegates every
//! widget method, so wrapping does not change where the content sits in the tree. The content
//! sees each event first (its buttons, scroll areas and canvas keep working); only the events it
//! leaves uncaptured are captured when the pointer is over the wrapper's bounds.
//!
//! [`withhold`] is the other way round: it keeps some events from its content.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::Operation;
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector};

/// `content` with a full-window input shield: mouse and touch events the content does not capture
/// are captured over `content`'s bounds, so a base kept live under an overlay never receives them.
pub fn shield<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Shield {
        content: content.into(),
        pointer: true,
        withheld: |_| false,
    })
}

/// `content` without the events `withheld` picks: they are captured and `content` does not see
/// them. For the shortcuts a text field would type (iced's fields type Ctrl and a digit).
pub fn withhold<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    withheld: fn(&Event) -> bool,
) -> Element<'a, M> {
    Element::new(Shield {
        content: content.into(),
        pointer: false,
        withheld,
    })
}

struct Shield<'a, M> {
    content: Element<'a, M>,
    /// Captures the mouse and touch events `content` leaves.
    pointer: bool,
    /// The events `content` does not see.
    withheld: fn(&Event) -> bool,
}

impl<M> Widget<M, Theme, iced::Renderer> for Shield<'_, M> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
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
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if (self.withheld)(event) {
            shell.capture_event();
            return;
        }
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        let pointer = match event {
            Event::Mouse(_) => cursor.is_over(layout.bounds()),
            Event::Touch(_) => true,
            _ => false,
        };
        if self.pointer && pointer && !shell.is_event_captured() {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self
            .content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer);
        if self.pointer
            && interaction == mouse::Interaction::None
            && cursor.is_over(layout.bounds())
        {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{self, Key};
    use iced::widget::text_input;

    use super::*;

    fn is_one(event: &Event) -> bool {
        matches!(
            event,
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Character(key), .. })
                if key == "1"
        )
    }

    #[test]
    fn a_withheld_key_is_not_typed() {
        let field = text_input("", "draft").on_input(|text| text);
        let mut sim = iced_test::simulator(withhold(field, is_one));
        sim.click("draft").expect("the field is drawn");
        assert_eq!(sim.typewrite("1"), iced::event::Status::Captured);
        sim.typewrite("2");
        let typed: Vec<String> = sim.into_messages().collect();
        assert_eq!(typed.len(), 1, "{typed:?}");
        assert!(
            typed[0].contains('2') && !typed[0].contains('1'),
            "{typed:?}"
        );
    }
}
