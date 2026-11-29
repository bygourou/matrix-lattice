//! Badges (W5.3a): a count in a pill, or a plain dot, in one of three kinds. The colours come
//! from the active tokens. The shapes follow Element's NotificationDecoration: a counter is a
//! pill of 20 px high (a 20 px circle for one character, wider with the 6 px side padding
//! for more), a dot is 8 px.

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Space, container};
use iced::{Background, Border, Color, Element, Length};

use crate::theme::{self, Tokens, fonts};

/// Largest count written as a number; above it the badge reads `999+`.
const CAP: u32 = 999;

/// Side of a dot, in logical pixels.
const DOT: f32 = 8.0;

/// Height of a counter, and its minimum width, in logical pixels.
const COUNTER: f32 = 20.0;

/// What the badge means, which sets its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Grey: unread activity that is not a notification.
    Neutral,
    /// Green: a notification.
    Highlight,
    /// Red: a mention of the user.
    Mention,
}

/// The text of a badge for `count`: `None` for 0 (nothing is shown), the number up to 999,
/// then `999+`.
pub fn badge_label(count: u32) -> Option<String> {
    match count {
        0 => None,
        1..=CAP => Some(count.to_string()),
        _ => Some(format!("{CAP}+")),
    }
}

/// The count of `kind` in a pill. A count of 0 gives an empty element of zero size.
pub fn badge<'a, M: 'a>(count: u32, kind: Kind) -> Element<'a, M> {
    pill(count, kind).unwrap_or_else(empty)
}

/// The width of a counter showing `label`: at least [`COUNTER`] (a one-digit count is a round
/// pill of that width), else the width of its text and padding.
fn counter_width(label: &str) -> Length {
    if label.chars().count() == 1 {
        Length::Fixed(COUNTER)
    } else {
        Length::Shrink
    }
}

/// The pill of `count`, or `None` for 0: the branch that decides whether a badge has any
/// element at all.
fn pill<'a, M: 'a>(count: u32, kind: Kind) -> Option<Element<'a, M>> {
    let label = badge_label(count)?;
    let width = counter_width(&label);
    let tokens = theme::active();
    let (background, foreground) = colours(&tokens, kind);
    let radius = tokens.radius.full;
    Some(
        container(
            text(label)
                .size(tokens.font.size_body_xs)
                .font(fonts::weight(tokens.font.weight_semibold))
                .color(foreground),
        )
        .height(COUNTER)
        .width(width)
        .padding([0.0, tokens.space.x1_5])
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(background)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into(),
    )
}

/// A small dot of `kind`, for activity without a count.
pub fn dot<'a, M: 'a>(kind: Kind) -> Element<'a, M> {
    let tokens = theme::active();
    let (background, _) = colours(&tokens, kind);
    colour_dot(background, &tokens)
}

/// The dot of a room flagged unread without a count: 8 px, in the accent icon colour, as
/// Element's room list shows it.
pub fn unread_dot<'a, M: 'a>() -> Element<'a, M> {
    let tokens = theme::active();
    colour_dot(tokens.colors.icon_accent_primary, &tokens)
}

/// A dot filled with `background`.
fn colour_dot<'a, M: 'a>(background: Color, tokens: &Tokens) -> Element<'a, M> {
    let radius = tokens.radius.full;
    container(Space::new().width(DOT).height(DOT))
        .style(move |_| container::Style {
            background: Some(Background::Color(background)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Background and text colour of `kind`.
fn colours(tokens: &Tokens, kind: Kind) -> (Color, Color) {
    let colors = &tokens.colors;
    match kind {
        Kind::Neutral => (colors.bg_subtle_tertiary, colors.text_primary),
        Kind::Highlight => (colors.bg_success_rest, colors.text_on_solid_primary),
        Kind::Mention => (colors.bg_critical_primary, colors.text_on_solid_primary),
    }
}

/// Nothing: an element of zero size.
fn empty<'a, M: 'a>() -> Element<'a, M> {
    Space::new().width(0).height(0).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_text_caps_at_999_plus() {
        assert_eq!(badge_label(1).as_deref(), Some("1"));
        assert_eq!(badge_label(99).as_deref(), Some("99"));
        assert_eq!(badge_label(999).as_deref(), Some("999"));
        assert_eq!(badge_label(1000).as_deref(), Some("999+"));
        assert_eq!(badge_label(u32::MAX).as_deref(), Some("999+"));
    }

    #[test]
    fn one_character_counter_is_a_circle() {
        assert_eq!(counter_width("7"), Length::Fixed(COUNTER));
        assert_eq!(counter_width("42"), Length::Shrink);
        assert_eq!(counter_width("999+"), Length::Shrink);
    }

    #[test]
    fn badge_has_an_element_only_for_a_count_above_zero() {
        assert!(pill::<()>(0, Kind::Neutral).is_none());
        assert!(pill::<()>(1, Kind::Neutral).is_some());
        assert!(pill::<()>(1000, Kind::Mention).is_some());
    }
}
