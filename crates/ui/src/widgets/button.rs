//! Buttons (W5.3a): the Compound variants, styled from the active tokens ([`theme::active`],
//! read once when the button is built).
//!
//! - [`primary`], [`secondary`], [`tertiary`], [`destructive_primary`],
//!   [`destructive_secondary`]: filled or outlined buttons, at [`Size::Medium`].
//! - [`sized`] takes the [`Kind`] and the [`Size`] explicitly (the other functions are
//!   shortcuts for it).
//! - [`link`]: an inline text link, no background.
//!
//! The label is already translated by the caller. A button without a message is disabled:
//! it is drawn with the `*_disabled` tokens and sends nothing.
//!
//! Focus ring: not available for buttons in iced 0.14, so a keyboard-focused button is not
//! drawn differently. Not faked here.

use iced::alignment::Vertical;
use iced::widget::button::{self, Status};
use iced::widget::{Button, button as button_widget, container, text};
use iced::{Border, Color, Length};

use crate::theme::{self, Tokens};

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
    let tokens = theme::active();
    let enabled = is_enabled(&on_press);
    let content = container(text(label.to_owned()).size(size.label_size(&tokens)))
        .height(Length::Fill)
        .align_y(Vertical::Center);
    button_widget(content)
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
    let enabled = is_enabled(&on_press);
    let label = text(label.to_owned()).size(tokens.font.size_body_md);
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
/// Disabled: the filled kinds (primary, destructive primary) keep a filled box in
/// `bg_canvas_disabled`; the outlined and text kinds (secondary, tertiary, destructive
/// secondary) have a transparent background. Every disabled kind uses `text_disabled`.
/// Compound has no hovered or pressed token for some variants: the destructive primary and
/// tertiary pressed states reuse the nearest token.
pub fn status_colours(tokens: &Tokens, kind: Kind, status: Status) -> (Color, Color) {
    let c = &tokens.colors;
    let disabled = Status::Disabled;
    if status == disabled {
        let background = match kind {
            Kind::Primary | Kind::DestructivePrimary => c.bg_canvas_disabled,
            _ => c.transparent,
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
                Status::Hovered | Status::Pressed => c.bg_critical_subtle_hovered,
                _ => c.bg_critical_subtle,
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
                c.transparent,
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
                c.bg_critical_subtle,
                c.text_critical_primary,
            ),
            (
                Kind::DestructiveSecondary,
                Status::Hovered,
                c.bg_critical_subtle_hovered,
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
                c.transparent,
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
    fn disabled_fills_only_the_filled_kinds() {
        for tokens in [Tokens::light(), Tokens::dark()] {
            let c = &tokens.colors;
            for kind in KINDS {
                let filled = matches!(kind, Kind::Primary | Kind::DestructivePrimary);
                let (background, text) = status_colours(&tokens, kind, Status::Disabled);
                let expected = if filled {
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
    fn link_colour_per_status() {
        let tokens = Tokens::light();
        let c = &tokens.colors;
        assert_eq!(link_colour(&tokens, Status::Active), c.text_action_accent);
        assert_eq!(link_colour(&tokens, Status::Hovered), c.text_action_primary);
        assert_eq!(link_colour(&tokens, Status::Pressed), c.text_action_primary);
        assert_eq!(link_colour(&tokens, Status::Disabled), c.text_disabled);
    }
}
