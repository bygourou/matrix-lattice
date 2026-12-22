//! Separators (W5.3a): 1 px rules in the `border_disabled` token, alone or with a label
//! between two rules.

use crate::theme::fonts::text;
use iced::widget::{column, container, row};
use iced::{Color, Element, Length};

use crate::theme::{self, Tokens};

/// Thickness of a rule, in logical pixels.
const THICKNESS: f32 = 1.0;

/// A horizontal rule, the full width of its parent.
pub fn horizontal<'a, M: 'a>() -> Element<'a, M> {
    let tokens = theme::active();
    column![rule(&tokens, Length::Fill, THICKNESS)]
        .width(Length::Fill)
        .into()
}

/// A vertical rule, the full height of its parent.
pub fn vertical<'a, M: 'a>() -> Element<'a, M> {
    let tokens = theme::active();
    row![rule(&tokens, THICKNESS, Length::Fill)]
        .height(Length::Fill)
        .into()
}

/// A rule, the label, and a rule: `——— label ———`. The label is `text_secondary` at the
/// extra-small body size.
pub fn with_label<'a, M: 'a>(label: impl Into<String>) -> Element<'a, M> {
    let tokens = theme::active();
    row![
        rule(&tokens, Length::Fill, THICKNESS),
        text(label.into())
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_secondary),
        rule(&tokens, Length::Fill, THICKNESS),
    ]
    .spacing(tokens.space.x2)
    .align_y(iced::Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// One rule of the given size, in the separator colour.
fn rule<'a, M: 'a>(
    tokens: &Tokens,
    width: impl Into<Length>,
    height: impl Into<Length>,
) -> Element<'a, M> {
    let colour: Color = tokens.colors.border_disabled;
    container(iced::widget::Space::new().width(width).height(height))
        .style(move |_| container::Style {
            background: Some(colour.into()),
            ..container::Style::default()
        })
        .into()
}
