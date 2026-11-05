//! Radio group (W5.3b): one choice among labelled options, listed vertically. Colours come
//! from the tokens active when the group is built.
//!
//! iced 0.14 has no disabled radio button: every option always sends its choice.
//!
//! Not keyboard reachable in iced 0.14: known gap, tracked in plan W5 5.13.

use iced::widget::column;
use iced::widget::radio::{Radio, Status, Style};
use iced::{Background, Color, Element};

use crate::theme::{self, Tokens};

/// Width of the outline of a radio button, in px.
const BORDER_WIDTH: f32 = 1.0;

/// One radio button per option, in order; the one equal to `selected` is marked. Choosing an
/// option sends `on_select` with its value.
pub fn radio_group<'a, M, V>(
    options: &[(V, &str)],
    selected: Option<V>,
    on_select: impl Fn(V) -> M + 'a,
) -> Element<'a, M>
where
    M: Clone + 'a,
    V: Eq + Copy + 'a,
{
    let tokens = theme::active();
    let spacing = tokens.space.x2;
    let size = tokens.font.size_root;
    let items: Vec<Element<'a, M>> = options
        .iter()
        .map(|&(value, label)| {
            let style_tokens = tokens.clone();
            // iced marks the option whose value equals `selected`.
            Radio::new(label, value, selected, &on_select)
                .text_size(size)
                .spacing(spacing)
                .style(move |_, status| style_colours(&style_tokens, status))
                .into()
        })
        .collect();
    column(items).spacing(spacing).into()
}

/// The iced style of a radio button in `status`: the dot shows only when selected, and the
/// outline is stronger under the pointer.
pub fn style_colours(tokens: &Tokens, status: Status) -> Style {
    let colours = &tokens.colors;
    let (is_selected, hovered) = match status {
        Status::Active { is_selected } => (is_selected, false),
        Status::Hovered { is_selected } => (is_selected, true),
    };
    let dot = if is_selected {
        colours.bg_action_primary_rest
    } else {
        Color::TRANSPARENT
    };
    Style {
        background: Background::Color(colours.bg_canvas_default),
        dot_color: dot,
        border_width: BORDER_WIDTH,
        border_color: if hovered {
            colours.border_interactive_hovered
        } else {
            colours.border_interactive_secondary
        },
        text_color: Some(colours.text_primary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radio_selected_dot_differs_from_unselected() {
        let tokens = Tokens::light();
        let selected = style_colours(&tokens, Status::Active { is_selected: true });
        let unselected = style_colours(&tokens, Status::Active { is_selected: false });
        assert_eq!(selected.dot_color, tokens.colors.bg_action_primary_rest);
        assert_eq!(unselected.dot_color, Color::TRANSPARENT);
    }

    #[test]
    fn radio_hovered_outline_differs_from_rest() {
        let tokens = Tokens::light();
        let rest = style_colours(&tokens, Status::Active { is_selected: false });
        let hovered = style_colours(&tokens, Status::Hovered { is_selected: false });
        assert_ne!(rest.border_color, hovered.border_color);
        assert_eq!(
            hovered.border_color,
            tokens.colors.border_interactive_hovered
        );
    }
}
