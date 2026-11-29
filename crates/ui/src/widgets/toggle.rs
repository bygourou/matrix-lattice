//! Toggle switch (W5.3b): an on/off switch with its label. The label takes the width on the
//! left and the switch sits on the right edge, vertically centred with the label, as Element's
//! settings do. Without a handler the switch is disabled. Colours come from the tokens active
//! when the switch is built.
//!
//! Not keyboard reachable in iced 0.14: known gap, tracked in plan W5 5.13.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::row;
use iced::widget::toggler::{Status, Style, Toggler};
use iced::{Background, Color, Element, Length};

use crate::theme::{self, Tokens};

/// Width of the switch's border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// Gap between the track and the knob, as a ratio of the track height.
const PADDING_RATIO: f32 = 0.2;

/// An on/off switch with `label` on its left, the switch on the right edge. `on_toggle` gets the
/// new state; `None` disables the switch.
pub fn toggle<'a, M: Clone + 'a>(
    label: impl Into<String>,
    is_on: bool,
    on_toggle: Option<impl Fn(bool) -> M + 'a>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let size = tokens.font.size_root;
    let spacing = tokens.space.x2;
    let status = if on_toggle.is_some() {
        Status::Active { is_toggled: is_on }
    } else {
        Status::Disabled { is_toggled: is_on }
    };
    let label_colour = style_colours(&tokens, status)
        .text_color
        .unwrap_or(tokens.colors.text_primary);
    let style_tokens = tokens.clone();
    let switch = Toggler::new(is_on)
        .on_toggle_maybe(on_toggle)
        .style(move |_, status| style_colours(&style_tokens, status));
    row![
        text(label.into())
            .size(size)
            .color(label_colour)
            .width(Length::Fill),
        switch,
    ]
    .spacing(spacing)
    .align_y(Vertical::Center)
    .width(Length::Fill)
    .into()
}

/// The iced style of the switch in `status`: track, knob and label colours.
pub fn style_colours(tokens: &Tokens, status: Status) -> Style {
    let colours = &tokens.colors;
    let (is_on, hovered, disabled) = match status {
        Status::Active { is_toggled } => (is_toggled, false, false),
        Status::Hovered { is_toggled } => (is_toggled, true, false),
        Status::Disabled { is_toggled } => (is_toggled, false, true),
    };
    // Off: a grey outline and a grey knob, as Element's switch, so the track shows on the dark
    // theme too. On: the knob stays the canvas colour.
    let (track, border, knob, text) = match (is_on, disabled, hovered) {
        (true, true, _) => (
            colours.bg_action_primary_disabled,
            colours.bg_action_primary_disabled,
            colours.bg_canvas_default,
            colours.text_disabled,
        ),
        (true, false, true) => (
            colours.bg_action_primary_hovered,
            colours.bg_action_primary_hovered,
            colours.bg_canvas_default,
            colours.text_primary,
        ),
        (true, false, false) => (
            colours.bg_action_primary_rest,
            colours.bg_action_primary_rest,
            colours.bg_canvas_default,
            colours.text_primary,
        ),
        (false, true, _) => (
            colours.bg_canvas_disabled,
            colours.border_disabled,
            colours.bg_canvas_default,
            colours.text_disabled,
        ),
        (false, false, true) => (
            colours.bg_subtle_secondary,
            colours.border_interactive_hovered,
            colours.border_interactive_hovered,
            colours.text_primary,
        ),
        (false, false, false) => (
            colours.bg_subtle_secondary,
            colours.border_interactive_primary,
            colours.border_interactive_primary,
            colours.text_primary,
        ),
    };
    Style {
        background: Background::Color(track),
        background_border_width: BORDER_WIDTH,
        background_border_color: border,
        foreground: Background::Color(knob),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(text),
        // No radius: the track is a pill.
        border_radius: None,
        padding_ratio: PADDING_RATIO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_checked_differs_from_unchecked() {
        let tokens = Tokens::light();
        let on = style_colours(&tokens, Status::Active { is_toggled: true });
        let off = style_colours(&tokens, Status::Active { is_toggled: false });
        assert_eq!(
            on.background,
            Background::Color(tokens.colors.bg_action_primary_rest)
        );
        assert_ne!(on.background, off.background);
        assert_eq!(
            off.background_border_color,
            tokens.colors.border_interactive_primary
        );
        assert_eq!(
            off.foreground,
            Background::Color(tokens.colors.border_interactive_primary)
        );
    }

    #[test]
    fn toggle_disabled_uses_disabled_tokens() {
        let tokens = Tokens::light();
        let off = style_colours(&tokens, Status::Disabled { is_toggled: false });
        assert_eq!(
            off.background,
            Background::Color(tokens.colors.bg_canvas_disabled)
        );
        assert_eq!(off.background_border_color, tokens.colors.border_disabled);
        assert_eq!(off.text_color, Some(tokens.colors.text_disabled));
        let on = style_colours(&tokens, Status::Disabled { is_toggled: true });
        assert_eq!(
            on.background,
            Background::Color(tokens.colors.bg_action_primary_disabled)
        );
    }
}
