//! Checkbox (W5.3b): a box with its label. Without a handler the box is disabled. Colours
//! come from the tokens active when the checkbox is built.
//!
//! Not keyboard reachable in iced 0.14: known gap, tracked in plan W5 5.13.

use iced::widget::checkbox::{Checkbox, Status, Style};
use iced::{Background, Border, Element};

use crate::theme::{self, Tokens};

/// Width of the box's border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// A checkbox with `label` next to it, checked or not. `on_toggle` gets the new state; `None`
/// disables the checkbox.
pub fn checkbox<'a, M: Clone + 'a>(
    label: impl Into<String>,
    checked: bool,
    on_toggle: Option<impl Fn(bool) -> M + 'a>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let size = tokens.font.size_root;
    let spacing = tokens.space.x2;
    let style_tokens = tokens.clone();
    Checkbox::new(checked)
        .label(label.into())
        .text_size(size)
        .font(theme::fonts::text_font())
        .spacing(spacing)
        .on_toggle_maybe(on_toggle)
        .style(move |_, status| style_colours(&style_tokens, status))
        .into()
}

/// The iced style of the box in `status`: filled when checked, outlined when not.
pub fn style_colours(tokens: &Tokens, status: Status) -> Style {
    let colours = &tokens.colors;
    let (checked, hovered, disabled) = match status {
        Status::Active { is_checked } => (is_checked, false, false),
        Status::Hovered { is_checked } => (is_checked, true, false),
        Status::Disabled { is_checked } => (is_checked, false, true),
    };
    let (background, border, icon, text) = match (checked, disabled, hovered) {
        (true, true, _) => (
            colours.bg_action_primary_disabled,
            colours.bg_action_primary_disabled,
            colours.text_on_solid_primary,
            colours.text_disabled,
        ),
        (true, false, true) => (
            colours.bg_action_primary_hovered,
            colours.bg_action_primary_hovered,
            colours.text_on_solid_primary,
            colours.text_primary,
        ),
        (true, false, false) => (
            colours.bg_action_primary_rest,
            colours.bg_action_primary_rest,
            colours.text_on_solid_primary,
            colours.text_primary,
        ),
        (false, true, _) => (
            colours.bg_canvas_disabled,
            colours.border_disabled,
            colours.text_disabled,
            colours.text_disabled,
        ),
        (false, false, true) => (
            colours.bg_canvas_default,
            colours.border_interactive_hovered,
            colours.text_primary,
            colours.text_primary,
        ),
        // The unchecked box needs a 3:1 border against the canvas (as the radio and toggle use).
        (false, false, false) => (
            colours.bg_canvas_default,
            colours.border_interactive_primary,
            colours.text_primary,
            colours.text_primary,
        ),
    };
    Style {
        background: Background::Color(background),
        icon_color: icon,
        border: Border {
            color: border,
            width: BORDER_WIDTH,
            radius: tokens.radius.sm.into(),
        },
        text_color: Some(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkbox_checked_differs_from_unchecked() {
        let tokens = Tokens::light();
        let checked = style_colours(&tokens, Status::Active { is_checked: true });
        let unchecked = style_colours(&tokens, Status::Active { is_checked: false });
        assert_eq!(
            checked.background,
            Background::Color(tokens.colors.bg_action_primary_rest)
        );
        assert_ne!(checked.background, unchecked.background);
        assert_eq!(
            unchecked.border.color,
            tokens.colors.border_interactive_primary
        );
    }

    #[test]
    fn checkbox_disabled_uses_disabled_tokens() {
        let tokens = Tokens::light();
        let unchecked = style_colours(&tokens, Status::Disabled { is_checked: false });
        assert_eq!(
            unchecked.background,
            Background::Color(tokens.colors.bg_canvas_disabled)
        );
        assert_eq!(unchecked.border.color, tokens.colors.border_disabled);
        let checked = style_colours(&tokens, Status::Disabled { is_checked: true });
        assert_eq!(
            checked.background,
            Background::Color(tokens.colors.bg_action_primary_disabled)
        );
    }
}
