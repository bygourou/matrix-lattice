//! Buttons (W5.3a): the Compound variants, styled from the active tokens ([`theme::active`],
//! read once when the button is built).
//!
//! - [`primary`], [`secondary`], [`tertiary`], [`destructive_primary`],
//!   [`destructive_secondary`]: filled or outlined buttons, at [`Size::Medium`].
//! - [`sized`] takes the [`Kind`] and the [`Size`] explicitly (the other functions are
//!   shortcuts for it).
//! - [`wide`]: as [`sized`], but it fills the width of its parent, the label centred.
//! - [`link`]: an inline text link, no background.
//! - [`content`]: any content as a button, transparent at rest (reply quotes, rows, tiles).
//! - [`labelled`]: any button above with an accessible label (D27). No tooltip: a text button
//!   shows its own text.
//!
//! The label is already translated by the caller. A button without a message is disabled:
//! it is drawn with the `*_disabled` tokens and sends nothing.
//!
//! Focus ring: not available for buttons in iced 0.14, so a keyboard-focused button is not
//! drawn differently. Not faked here.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::button::{self, Status};
use iced::widget::text::Wrapping;
use iced::widget::{Button, button as button_widget, container};
use iced::{Border, Color, Element, Length};

use super::accessible;
use crate::theme::{self, Tokens};
use crate::widgets::rich_text::emoji;

/// Height of a large button (px).
pub const LARGE: f32 = 48.0;
/// Height of a medium button (px).
pub const MEDIUM: f32 = 40.0;
/// Height of a small button (px).
pub const SMALL: f32 = 32.0;

/// Height of a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// 48 px high.
    Large,
    /// 40 px high.
    Medium,
    /// 32 px high.
    Small,
}

impl Size {
    /// The height in pixels.
    pub fn height(self) -> f32 {
        match self {
            Size::Large => LARGE,
            Size::Medium => MEDIUM,
            Size::Small => SMALL,
        }
    }

    /// The label size in pixels, from the active type scale.
    fn label_size(self, tokens: &Tokens) -> f32 {
        match self {
            Size::Large => tokens.font.size_body_lg,
            Size::Medium => tokens.font.size_body_md,
            Size::Small => tokens.font.size_body_sm,
        }
    }
}

/// The variant of a filled or outlined button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The main action of a view.
    Primary,
    /// A secondary action, outlined.
    Secondary,
    /// A low-emphasis action, no outline.
    Tertiary,
    /// A destructive action (delete, leave), filled.
    DestructivePrimary,
    /// A destructive action, outlined.
    DestructiveSecondary,
}

/// A primary button at [`Size::Medium`]. `None` disables it.
pub fn primary<'a, M: Clone + 'a>(label: &str, on_press: Option<M>) -> Button<'a, M> {
    sized(Kind::Primary, label, on_press, Size::Medium)
}

/// A secondary button at [`Size::Medium`]. `None` disables it.
pub fn secondary<'a, M: Clone + 'a>(label: &str, on_press: Option<M>) -> Button<'a, M> {
    sized(Kind::Secondary, label, on_press, Size::Medium)
}

/// A secondary button at [`Size::Medium`] whose label is user content (a poll answer): its emoji
/// are drawn in the emoji font.
pub fn user_secondary<'a, M: Clone + 'a>(label: &str, on_press: Option<M>) -> Button<'a, M> {
    let tokens = theme::active();
    let size = Size::Medium;
    let label = emoji::text(label)
        .size(size.label_size(&tokens))
        .wrapping(Wrapping::None);
    framed(Kind::Secondary, label, on_press, size, false)
}

/// A tertiary button at [`Size::Medium`]. `None` disables it.
pub fn tertiary<'a, M: Clone + 'a>(label: &str, on_press: Option<M>) -> Button<'a, M> {
    sized(Kind::Tertiary, label, on_press, Size::Medium)
}

/// A destructive primary button at [`Size::Medium`]. `None` disables it.
pub fn destructive_primary<'a, M: Clone + 'a>(label: &str, on_press: Option<M>) -> Button<'a, M> {
    sized(Kind::DestructivePrimary, label, on_press, Size::Medium)
}

/// A destructive secondary button at [`Size::Medium`]. `None` disables it.
pub fn destructive_secondary<'a, M: Clone + 'a>(label: &str, on_press: Option<M>) -> Button<'a, M> {
    sized(Kind::DestructiveSecondary, label, on_press, Size::Medium)
}

/// A button of `kind` at `size`. `None` disables it.
pub fn sized<'a, M: Clone + 'a>(
    kind: Kind,
    label: &str,
    on_press: Option<M>,
    size: Size,
) -> Button<'a, M> {
    build(kind, label, on_press, size, false)
}

/// A button of `kind` at `size` that fills the width of its parent, its label centred in it
/// (a form's full-width action). `None` disables it. [`sized`] keeps its own width: a button
/// that fills would stretch every button of a row.
pub fn wide<'a, M: Clone + 'a>(
    kind: Kind,
    label: &str,
    on_press: Option<M>,
    size: Size,
) -> Button<'a, M> {
    build(kind, label, on_press, size, true)
}

/// A button of `kind` at `size` around any `content`, with the look of [`sized`]: the same
/// height, padding, radius, fill and outline in every status. The content is centred vertically.
/// `None` disables it.
pub fn sized_content<'a, M: Clone + 'a>(
    kind: Kind,
    content: impl Into<Element<'a, M>>,
    on_press: Option<M>,
    size: Size,
) -> Button<'a, M> {
    framed(kind, content, on_press, size, false)
}

/// The button of [`sized`] (`wide` false) or of [`wide`] (`wide` true), around its label.
fn build<'a, M: Clone + 'a>(
    kind: Kind,
    label: &str,
    on_press: Option<M>,
    size: Size,
    wide: bool,
) -> Button<'a, M> {
    let tokens = theme::active();
    let label = text(label.to_owned())
        .size(size.label_size(&tokens))
        .wrapping(Wrapping::None);
    framed(kind, label, on_press, size, wide)
}

/// A button of `kind` at `size` around `content`, centred vertically (and horizontally when
/// `wide`, the button then filling its parent's width).
fn framed<'a, M: Clone + 'a>(
    kind: Kind,
    content: impl Into<Element<'a, M>>,
    on_press: Option<M>,
    size: Size,
    wide: bool,
) -> Button<'a, M> {
    let tokens = theme::active();
    let enabled = is_enabled(&on_press);
    let mut content = container(content)
        .height(Length::Fill)
        .align_y(Vertical::Center);
    let width = if wide {
        content = content.center_x(Length::Fill);
        Length::Fill
    } else {
        Length::Shrink
    };
    button_widget(content)
        .width(width)
        .height(size.height())
        .padding([0.0, tokens.space.x4])
        .on_press_maybe(on_press)
        .style(move |_, status| {
            let status = effective(enabled, status);
            let (background, ink) = status_colours(&tokens, kind, status);
            let (width, colour) = outline(&tokens, kind, status);
            button::Style {
                background: Some(background.into()),
                text_color: ink,
                border: Border {
                    color: colour,
                    width,
                    radius: tokens.radius.md.into(),
                },
                ..button::Style::default()
            }
        })
}

/// An inline text link. `None` disables it. No background, no outline.
pub fn link<'a, M: Clone + 'a>(label: &str, on_press: Option<M>) -> Button<'a, M> {
    let tokens = theme::active();
    let label = text(label.to_owned()).size(tokens.font.size_body_md);
    link_button(label, on_press)
}

/// [`link`] whose label is user content (a link preview's title): its emoji are drawn in the emoji
/// font.
pub fn user_link<'a, M: Clone + 'a>(label: &str, on_press: Option<M>) -> Button<'a, M> {
    let tokens = theme::active();
    let label = emoji::text(label).size(tokens.font.size_body_md);
    link_button(label, on_press)
}

/// The inline link around `label`.
fn link_button<'a, M: Clone + 'a>(
    label: impl Into<Element<'a, M>>,
    on_press: Option<M>,
) -> Button<'a, M> {
    let tokens = theme::active();
    let enabled = is_enabled(&on_press);
    button_widget(label)
        .padding(0.0)
        .on_press_maybe(on_press)
        .style(move |_, status| {
            let status = effective(enabled, status);
            button::Style {
                background: None,
                text_color: link_colour(&tokens, status),
                ..button::Style::default()
            }
        })
}

/// `button` with the accessible name `label` (D27). The label is not drawn.
pub fn labelled<'a, M: Clone + 'a>(button: Button<'a, M>, label: &str) -> Element<'a, M> {
    accessible::labelled(button, label)
}

/// A button around any content (an avatar and a name, a quoted reply, a list row, a tile), with
/// no look of its own: transparent at rest, the subtle fill on hover, a darker one when pressed,
/// the radius of the medium tokens, small padding, no border. `None` disables it: it then has no
/// hover and sends nothing. The text colour of the content is the button's `text_primary`, or
/// `text_disabled` when disabled, for the text that does not set its own colour.
///
/// Use it where a whole block must be clickable and a button look would be wrong: the reply quote
/// of a message, a room or member row, a tile.
pub fn content<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    on_press: Option<M>,
) -> Button<'a, M> {
    let tokens = theme::active();
    let enabled = is_enabled(&on_press);
    let hovered = tokens.colors.bg_subtle_secondary;
    let pressed = content_pressed(&tokens);
    let ink = tokens.colors.text_primary;
    let disabled_ink = tokens.colors.text_disabled;
    let radius = tokens.radius.md;
    button_widget(content.into())
        .padding([tokens.space.x1, tokens.space.x2])
        .on_press_maybe(on_press)
        .style(move |_, status| {
            let status = effective(enabled, status);
            let (background, text_color) = match status {
                Status::Hovered => (Some(hovered), ink),
                Status::Pressed => (Some(pressed), ink),
                Status::Active => (None, ink),
                Status::Disabled => (None, disabled_ink),
            };
            button::Style {
                background: background.map(Into::into),
                text_color,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
}

/// The pressed fill of a [`content`] button: the darker of the two subtle surfaces. Compound's
/// light `bg_subtle_tertiary` is lighter than its `bg_subtle_secondary` (the hover fill), so
/// only the primary one is darker there; in the dark theme it is the tertiary one.
fn content_pressed(tokens: &Tokens) -> Color {
    let c = &tokens.colors;
    let brightness = |colour: Color| colour.r + colour.g + colour.b;
    if brightness(c.bg_subtle_primary) <= brightness(c.bg_subtle_tertiary) {
        c.bg_subtle_primary
    } else {
        c.bg_subtle_tertiary
    }
}

/// Whether a button with this message can be pressed.
fn is_enabled<M>(on_press: &Option<M>) -> bool {
    on_press.is_some()
}

/// The status to draw: a button without a message is always disabled.
fn effective(enabled: bool, status: Status) -> Status {
    if enabled { status } else { Status::Disabled }
}

/// The background and text colours of a button of `kind` in `status`.
///
/// Disabled: every kind except the text button (tertiary) keeps a box in `bg_canvas_disabled`, so a
/// disabled outlined button reads as disabled next to an enabled one. The tertiary kind has a
/// transparent background. Every disabled kind uses `text_disabled`.
/// Compound has no hovered or pressed token for some variants: the destructive primary and
/// tertiary pressed states reuse the nearest token.
pub fn status_colours(tokens: &Tokens, kind: Kind, status: Status) -> (Color, Color) {
    let c = &tokens.colors;
    let disabled = Status::Disabled;
    if status == disabled {
        let background = match kind {
            Kind::Tertiary => c.transparent,
            _ => c.bg_canvas_disabled,
        };
        return (background, c.text_disabled);
    }
    match kind {
        Kind::Primary => (
            match status {
                Status::Hovered => c.bg_action_primary_hovered,
                Status::Pressed => c.bg_action_primary_pressed,
                _ => c.bg_action_primary_rest,
            },
            c.text_on_solid_primary,
        ),
        Kind::Secondary => (
            match status {
                Status::Hovered => c.bg_action_secondary_hovered,
                Status::Pressed => c.bg_action_secondary_pressed,
                _ => c.bg_action_secondary_rest,
            },
            c.text_primary,
        ),
        Kind::Tertiary => (
            match status {
                Status::Hovered => c.bg_action_tertiary_hovered,
                Status::Pressed => c.bg_action_tertiary_selected,
                _ => c.bg_action_tertiary_rest,
            },
            c.text_action_primary,
        ),
        Kind::DestructivePrimary => (
            match status {
                Status::Hovered | Status::Pressed => c.bg_critical_hovered,
                _ => c.bg_critical_primary,
            },
            c.text_on_solid_primary,
        ),
        Kind::DestructiveSecondary => (
            match status {
                Status::Hovered => c.bg_critical_subtle,
                Status::Pressed => c.bg_critical_subtle_hovered,
                _ => c.transparent,
            },
            c.text_critical_primary,
        ),
    }
}

/// The outline width and colour of a button. Only the outlined kinds have one.
fn outline(tokens: &Tokens, kind: Kind, status: Status) -> (f32, Color) {
    let c = &tokens.colors;
    let disabled = status == Status::Disabled;
    match kind {
        Kind::Secondary if disabled => (1.0, c.border_disabled),
        Kind::Secondary => (1.0, c.border_interactive_secondary),
        Kind::DestructiveSecondary if disabled => (1.0, c.border_disabled),
        Kind::DestructiveSecondary => (1.0, c.border_critical_primary),
        _ => (0.0, c.transparent),
    }
}

/// The text colour of a link in `status`.
fn link_colour(tokens: &Tokens, status: Status) -> Color {
    let c = &tokens.colors;
    match status {
        Status::Disabled => c.text_disabled,
        Status::Hovered | Status::Pressed => c.text_action_primary,
        Status::Active => c.text_action_accent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 5] = [
        Kind::Primary,
        Kind::Secondary,
        Kind::Tertiary,
        Kind::DestructivePrimary,
        Kind::DestructiveSecondary,
    ];
    #[test]
    fn status_colours_per_kind_and_status() {
        let tokens = Tokens::light();
        let c = &tokens.colors;
        let table = [
            (
                Kind::Primary,
                Status::Active,
                c.bg_action_primary_rest,
                c.text_on_solid_primary,
            ),
            (
                Kind::Primary,
                Status::Hovered,
                c.bg_action_primary_hovered,
                c.text_on_solid_primary,
            ),
            (
                Kind::Primary,
                Status::Pressed,
                c.bg_action_primary_pressed,
                c.text_on_solid_primary,
            ),
            (
                Kind::Primary,
                Status::Disabled,
                c.bg_canvas_disabled,
                c.text_disabled,
            ),
            (
                Kind::Secondary,
                Status::Active,
                c.bg_action_secondary_rest,
                c.text_primary,
            ),
            (
                Kind::Secondary,
                Status::Hovered,
                c.bg_action_secondary_hovered,
                c.text_primary,
            ),
            (
                Kind::Secondary,
                Status::Pressed,
                c.bg_action_secondary_pressed,
                c.text_primary,
            ),
            (
                Kind::Secondary,
                Status::Disabled,
                c.bg_canvas_disabled,
                c.text_disabled,
            ),
            (
                Kind::Tertiary,
                Status::Active,
                c.bg_action_tertiary_rest,
                c.text_action_primary,
            ),
            (
                Kind::Tertiary,
                Status::Hovered,
                c.bg_action_tertiary_hovered,
                c.text_action_primary,
            ),
            (
                Kind::Tertiary,
                Status::Pressed,
                c.bg_action_tertiary_selected,
                c.text_action_primary,
            ),
            (
                Kind::Tertiary,
                Status::Disabled,
                c.transparent,
                c.text_disabled,
            ),
            (
                Kind::DestructivePrimary,
                Status::Active,
                c.bg_critical_primary,
                c.text_on_solid_primary,
            ),
            (
                Kind::DestructivePrimary,
                Status::Hovered,
                c.bg_critical_hovered,
                c.text_on_solid_primary,
            ),
            (
                Kind::DestructivePrimary,
                Status::Pressed,
                c.bg_critical_hovered,
                c.text_on_solid_primary,
            ),
            (
                Kind::DestructivePrimary,
                Status::Disabled,
                c.bg_canvas_disabled,
                c.text_disabled,
            ),
            (
                Kind::DestructiveSecondary,
                Status::Active,
                c.transparent,
                c.text_critical_primary,
            ),
            (
                Kind::DestructiveSecondary,
                Status::Hovered,
                c.bg_critical_subtle,
                c.text_critical_primary,
            ),
            (
                Kind::DestructiveSecondary,
                Status::Pressed,
                c.bg_critical_subtle_hovered,
                c.text_critical_primary,
            ),
            (
                Kind::DestructiveSecondary,
                Status::Disabled,
                c.bg_canvas_disabled,
                c.text_disabled,
            ),
        ];
        for (kind, status, background, text) in table {
            assert_eq!(
                status_colours(&tokens, kind, status),
                (background, text),
                "{kind:?} {status:?}"
            );
        }
    }

    #[test]
    fn disabled_fills_every_kind_but_tertiary() {
        for tokens in [Tokens::light(), Tokens::dark()] {
            let c = &tokens.colors;
            for kind in KINDS {
                let boxed = !matches!(kind, Kind::Tertiary);
                let (background, text) = status_colours(&tokens, kind, Status::Disabled);
                let expected = if boxed {
                    c.bg_canvas_disabled
                } else {
                    c.transparent
                };
                assert_eq!(background, expected, "{kind:?}");
                assert_eq!(text, c.text_disabled, "{kind:?}");
            }
        }
    }

    #[test]
    fn outline_per_kind_and_status() {
        let tokens = Tokens::light();
        let c = &tokens.colors;
        let table = [
            (Kind::Primary, Status::Active, (0.0, c.transparent)),
            (Kind::Primary, Status::Disabled, (0.0, c.transparent)),
            (
                Kind::Secondary,
                Status::Active,
                (1.0, c.border_interactive_secondary),
            ),
            (
                Kind::Secondary,
                Status::Hovered,
                (1.0, c.border_interactive_secondary),
            ),
            (Kind::Secondary, Status::Disabled, (1.0, c.border_disabled)),
            (Kind::Tertiary, Status::Active, (0.0, c.transparent)),
            (Kind::Tertiary, Status::Disabled, (0.0, c.transparent)),
            (
                Kind::DestructivePrimary,
                Status::Active,
                (0.0, c.transparent),
            ),
            (
                Kind::DestructiveSecondary,
                Status::Active,
                (1.0, c.border_critical_primary),
            ),
            (
                Kind::DestructiveSecondary,
                Status::Disabled,
                (1.0, c.border_disabled),
            ),
        ];
        for (kind, status, expected) in table {
            assert_eq!(
                outline(&tokens, kind, status),
                expected,
                "{kind:?} {status:?}"
            );
        }
    }

    #[test]
    fn content_pressed_is_darker_than_hover_in_both_themes() {
        for tokens in [Tokens::light(), Tokens::dark()] {
            let hovered = tokens.colors.bg_subtle_secondary;
            let pressed = content_pressed(&tokens);
            let sum = |c: Color| c.r + c.g + c.b;
            assert!(sum(pressed) < sum(hovered), "{pressed:?} vs {hovered:?}");
        }
    }

    #[test]
    fn link_colour_per_status() {
        let tokens = Tokens::light();
        let c = &tokens.colors;
        assert_eq!(link_colour(&tokens, Status::Active), c.text_action_accent);
        assert_eq!(link_colour(&tokens, Status::Hovered), c.text_action_primary);
        assert_eq!(link_colour(&tokens, Status::Pressed), c.text_action_primary);
        assert_eq!(link_colour(&tokens, Status::Disabled), c.text_disabled);
    }

    #[test]
    fn wide_button_fills_width() {
        use iced::advanced::Widget;

        let full: Button<'_, ()> = wide(Kind::Primary, "Continue", Some(()), Size::Medium);
        assert_eq!(Widget::size(&full).width, Length::Fill);
        let shrunk: Button<'_, ()> = sized(Kind::Primary, "Continue", Some(()), Size::Medium);
        assert_eq!(Widget::size(&shrunk).width, Length::Shrink);
    }
}
