//! Tooltips (W5.3c): a short text shown beside a control while the pointer rests on it.
//!
//! - [`tooltip`] wraps a control; the text appears after [`DELAY`] of pointer rest and
//!   disappears as soon as the pointer leaves.
//! - The bubble is drawn with the active tokens ([`theme::active`], read once when the
//!   tooltip is built): the opaque canvas fill, `border_interactive_secondary` outline,
//!   `text_primary` text.
//!
//! Keyboard: a tooltip is pointer-only. iced 0.14 has no keyboard focus for a control, so
//! the text is not shown when the control is reached with Tab. Known gap, tracked in plan
//! W5 5.13. The control keeps its accessible label, which screen readers can use.

use std::time::Duration;

use crate::theme::fonts::text;
use iced::widget::{container, tooltip as tooltip_widget};
use iced::{Border, Element};

use crate::theme::{self, Tokens};
use crate::widgets::rich_text::emoji;

pub use iced::widget::tooltip::Position;

/// How long the pointer must rest on the control before the tooltip appears.
pub const DELAY: Duration = Duration::from_millis(500);

/// A control with a tooltip `text` at `position` beside it. The text is shown after
/// [`DELAY`] of pointer rest.
pub fn tooltip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: &str,
    position: Position,
) -> Element<'a, M> {
    let tokens = theme::active();
    let label = text(label.to_owned())
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_primary);
    bubble_tooltip(content, label, position)
}

/// [`tooltip`] whose text is user content (a space's name): its emoji are drawn in the emoji font.
pub fn user_tooltip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: &str,
    position: Position,
) -> Element<'a, M> {
    let tokens = theme::active();
    let label = emoji::text(label)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_primary);
    bubble_tooltip(content, label, position)
}

/// The tooltip of `content`, its bubble holding `label`.
fn bubble_tooltip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl Into<Element<'a, M>>,
    position: Position,
) -> Element<'a, M> {
    let tokens = theme::active();
    let gap = tokens.space.x1;
    let bubble = container(label)
        .padding([tokens.space.x1, tokens.space.x2])
        .style(move |_| bubble_style(&tokens));
    tooltip_widget(content, bubble, position)
        .gap(gap)
        .delay(DELAY)
        .into()
}

/// The surface of the bubble: opaque canvas fill, a 1 px outline, small rounded corners,
/// primary text.
pub fn bubble_style(tokens: &Tokens) -> container::Style {
    container::Style {
        background: Some(tokens.opaque_canvas().into()),
        text_color: Some(tokens.colors.text_primary),
        border: Border {
            color: tokens.colors.border_interactive_secondary,
            width: 1.0,
            radius: tokens.radius.sm.into(),
        },
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Tokens;

    #[test]
    fn bubble_uses_tokens_and_the_documented_delay() {
        let tokens = Tokens::default();
        let style = bubble_style(&tokens);
        assert_eq!(style.background, Some(tokens.opaque_canvas().into()));
        assert_eq!(style.text_color, Some(tokens.colors.text_primary));
        assert_eq!(
            style.border.color,
            tokens.colors.border_interactive_secondary
        );
        assert_eq!(style.border.radius, tokens.radius.sm.into());
        assert_eq!(DELAY, Duration::from_millis(500));
    }

    #[test]
    fn bubble_is_opaque_on_a_glass_canvas() {
        let mut tokens = Tokens::dark();
        tokens.colors.bg_canvas_default.a = 0.5;
        let style = bubble_style(&tokens);
        match style.background {
            Some(iced::Background::Color(colour)) => assert_eq!(colour.a, 1.0),
            other => panic!("expected a colour, got {other:?}"),
        }
    }
}
