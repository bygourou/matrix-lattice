//! An error message in a dialog: the text is selectable with the mouse (drag, double click,
//! Ctrl+C), and a Copy button beside it copies the whole message. The copy happens inside the
//! widget, so the caller sends no message.

use iced::advanced::clipboard::{Clipboard, Kind};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Shell, Widget};
use iced::widget::row;
use iced::{Alignment, Border, Color, Element, Event, Length, Rectangle, Size, Theme, mouse};

use super::accessible;
use super::icon::{self, Icon};
use super::rich_text::plain_selectable;
use super::tooltip::{self, Position};
use crate::t;
use crate::theme;

type Renderer = iced::Renderer;

/// An error message: `message` as selectable text in the critical colour, with a Copy button
/// beside it that copies the whole message to the clipboard.
pub fn error_text<'a, M: 'a>(message: impl Into<String>) -> Element<'a, M> {
    let message = message.into();
    let tokens = theme::active();
    let copy = CopyButton {
        content: icon::icon(Icon::Copy, 16.0, tokens.colors.icon_primary),
        message: message.clone(),
        padding: tokens.space.x1,
        radius: tokens.radius.md,
        hovered: tokens.colors.bg_action_secondary_hovered,
    };
    let label = t!("w11-error-copy");
    let copy = tooltip::tooltip(
        accessible::labelled(Element::new(copy), &label),
        &label,
        Position::Top,
    );
    row![
        plain_selectable(&message, tokens.colors.text_critical_primary),
        copy,
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center)
    .into()
}

/// A glyph that copies `message` to the clipboard on a left press. It has a rounded hover
/// background, and the pointer is a hand over it. `content` is laid out with `padding` around it.
struct CopyButton<'a, M> {
    content: Element<'a, M>,
    message: String,
    padding: f32,
    radius: f32,
    hovered: Color,
}

impl<'a, M> Widget<M, Theme, Renderer> for CopyButton<'a, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::padded(
            limits,
            Length::Shrink,
            Length::Shrink,
            self.padding,
            |limits| {
                self.content
                    .as_widget_mut()
                    .layout(&mut tree.children[0], renderer, limits)
            },
        )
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
        let bounds = layout.bounds();
        if cursor.is_over(bounds) {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border {
                        radius: self.radius.into(),
                        ..Border::default()
                    },
                    ..Quad::default()
                },
                self.hovered,
            );
        }
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout.child(0),
            cursor,
            viewport,
        );
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            operation,
        );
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
            layout.child(0),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if shell.is_event_captured() {
            return;
        }
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && cursor.is_over(layout.bounds())
        {
            clipboard.write(Kind::Standard, self.message.clone());
            shell.capture_event();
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
        if cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Pointer;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout.child(0),
            cursor,
            viewport,
            renderer,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_builds() {
        let _ = error_text::<()>("boom");
    }
}
