//! The Copy button (W11): a left press writes a text to the clipboard, then the button shows a
//! check icon and "Copied" for [`FEEDBACK`] before it goes back to the copy icon and "Copy".
//! The copy and the timing both live in the widget: the caller sends no message.
//!
//! The moment of the last copy is kept in the widget tree. The label is chosen at draw time
//! ([`label_at`]), and a redraw is requested at the deadline so that the label goes back on time
//! even when nothing else happens.

use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use iced::advanced::clipboard::{Clipboard, Kind};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Shell, Widget};
use iced::widget::row;
use iced::{
    Alignment, Border, Color, Element, Event, Length, Padding, Point, Rectangle, Size, Theme,
    mouse, window,
};

use super::icon::{self, Icon};
use crate::t;
use crate::theme::{self, Tokens};

type Renderer = iced::Renderer;

/// How long the "Copied" label stays after a copy.
pub const FEEDBACK: Duration = Duration::from_secs(2);

/// What the button shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    /// The copy icon and "Copy".
    Copy,
    /// The check icon and "Copied", for [`FEEDBACK`] after a copy.
    Copied,
}

/// The label at `now` of a button whose last copy was at `last_copy` (`None`: never copied).
pub fn label_at(last_copy: Option<Instant>, now: Instant) -> Label {
    match last_copy {
        Some(at) if now.saturating_duration_since(at) < FEEDBACK => Label::Copied,
        _ => Label::Copy,
    }
}

/// A Copy button that writes `text_to_copy` to the clipboard when pressed with the left button,
/// then shows "Copied" for [`FEEDBACK`]. It has a rounded hover background and a pointer over it.
pub fn copy_button<'a, M: 'a>(text_to_copy: String) -> Element<'a, M> {
    let tokens = theme::active();
    let copy = content(
        &tokens,
        Icon::Copy,
        &t!("w6-user-settings-copy"),
        tokens.colors.icon_primary,
    );
    let copied = content(
        &tokens,
        Icon::Check,
        &t!("w11-copied"),
        tokens.colors.text_success_primary,
    );
    Element::new(CopyButton {
        copy,
        copied,
        text_to_copy,
        padding: Padding::from([tokens.space.x1, tokens.space.x2]),
        radius: tokens.radius.md,
        hovered: tokens.colors.bg_action_tertiary_hovered,
    })
}

/// An icon and a label in a row, the label in the text colour of the active tokens.
fn content<'a, M: 'a>(
    tokens: &Tokens,
    glyph: Icon,
    label: &str,
    glyph_colour: Color,
) -> Element<'a, M> {
    row![
        icon::icon(glyph, 16.0, glyph_colour),
        text(label.to_owned())
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_action_primary),
    ]
    .spacing(tokens.space.x1)
    .align_y(Alignment::Center)
    .into()
}

/// The widget state: when the text was last copied.
#[derive(Debug, Default)]
struct State {
    last_copy: Option<Instant>,
}

/// The button. Its two children are the copy and the copied contents; both are laid out in the
/// same box, and only the one [`label_at`] picks is drawn.
struct CopyButton<'a, M> {
    copy: Element<'a, M>,
    copied: Element<'a, M>,
    text_to_copy: String,
    padding: Padding,
    radius: f32,
    hovered: Color,
}

/// `node` centred in a box of `width` by `height`.
fn centred(node: layout::Node, width: f32, height: f32) -> layout::Node {
    let size = node.size();
    node.move_to(Point::new(
        (width - size.width) / 2.0,
        (height - size.height) / 2.0,
    ))
}

impl<'a, M> Widget<M, Theme, Renderer> for CopyButton<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![
            Tree::new(self.copy.as_widget()),
            Tree::new(self.copied.as_widget()),
        ]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.copy.as_widget(), self.copied.as_widget()]);
    }

    /// Only the shown child is operated on, as in `draw`: the hidden label is not on screen.
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let (shown, index) = match label_at(state.last_copy, Instant::now()) {
            Label::Copy => (&mut self.copy, 0),
            Label::Copied => (&mut self.copied, 1),
        };
        shown.as_widget_mut().operate(
            &mut tree.children[index],
            layout.child(0).child(index),
            renderer,
            operation,
        );
    }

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
                let copy =
                    self.copy
                        .as_widget_mut()
                        .layout(&mut tree.children[0], renderer, limits);
                let copied =
                    self.copied
                        .as_widget_mut()
                        .layout(&mut tree.children[1], renderer, limits);
                let width = copy.size().width.max(copied.size().width);
                let height = copy.size().height.max(copied.size().height);
                layout::Node::with_children(
                    Size::new(width, height),
                    vec![centred(copy, width, height), centred(copied, width, height)],
                )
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
        let state = tree.state.downcast_ref::<State>();
        let (shown, index) = match label_at(state.last_copy, Instant::now()) {
            Label::Copy => (&self.copy, 0),
            Label::Copied => (&self.copied, 1),
        };
        shown.as_widget().draw(
            &tree.children[index],
            renderer,
            theme,
            style,
            layout.child(0).child(index),
            cursor,
            viewport,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                // A second copy moves the deadline: keep asking until the last one has passed.
                if let Some(at) = state.last_copy {
                    let deadline = at + FEEDBACK;
                    if *now < deadline {
                        shell.request_redraw_at(deadline);
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if !shell.is_event_captured() && cursor.is_over(layout.bounds()) =>
            {
                let now = Instant::now();
                clipboard.write(Kind::Standard, self.text_to_copy.clone());
                state.last_copy = Some(now);
                shell.request_redraw_at(now + FEEDBACK);
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Pointer;
        }
        mouse::Interaction::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_copied_shows_copy() {
        assert_eq!(label_at(None, Instant::now()), Label::Copy);
    }

    #[test]
    fn copied_for_two_seconds_then_copy_again() {
        let at = Instant::now();
        assert_eq!(label_at(Some(at), at), Label::Copied);
        assert_eq!(
            label_at(Some(at), at + Duration::from_millis(1999)),
            Label::Copied
        );
        assert_eq!(label_at(Some(at), at + FEEDBACK), Label::Copy);
    }

    #[test]
    fn click_switches_the_label_to_copied() {
        let mut sim = iced_test::simulator(copy_button::<()>("@alice:lattice.test".to_owned()));
        assert!(sim.find("Copy").is_ok(), "the button starts with Copy");
        sim.click("Copy").expect("the label is found");
        assert!(
            sim.find("Copied").is_ok(),
            "the label shows Copied after a copy"
        );
    }
}
