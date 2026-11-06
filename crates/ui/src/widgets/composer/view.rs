//! Composer view (W5.6a). The editor is one line high when empty and grows with its text up to
//! [`MAX_LINES`] lines, then scrolls. Colours, spacing and sizes come from the tokens passed
//! in; the border and the background follow the editor's state, as in the text field.
//!
//! Gap: the editor has no accessible label. The placeholder is drawn text, not a label for
//! assistive technology; that is 5.13.

use std::sync::Arc;

use iced::advanced::text::LineHeight;
use iced::widget::text_editor::{self, Status};
use iced::widget::text_input;
use iced::{Border, Element, Padding, Pixels};

use super::{Message, State, editor_id, keys};
use crate::t;
use crate::theme::{Tokens, fonts};
use crate::widgets::text_field::border_and_background;

/// Lines shown before the composer scrolls.
const MAX_LINES: f32 = 8.0;

/// Width of the border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// Opacity of the selection highlight over the composer.
const SELECTION_ALPHA: f32 = 0.3;

/// Renders the composer with `tokens`.
pub fn view(state: &State, tokens: Arc<Tokens>) -> Element<'_, Message> {
    let size = tokens.font.size_root;
    let line = LineHeight::default().to_absolute(Pixels(size)).0;
    let padding = Padding::from([tokens.space.x2, tokens.space.x3]);
    let placeholder = t!("w5-composer-placeholder");
    let is_empty = state.is_empty();

    // iced adds the vertical padding to the height it gets from these bounds, so they bound
    // the text alone: one line at least, MAX_LINES at most.
    let editor = iced::widget::text_editor(state.content())
        .id(editor_id())
        .placeholder(placeholder)
        .font(fonts::SANS)
        .size(size)
        .padding(padding)
        .min_height(line)
        .max_height(line * MAX_LINES)
        .key_binding(move |press| keys::binding(press, is_empty))
        .style(move |_, status| style(&tokens, status));
    let editor = if state.is_enabled() {
        editor.on_action(Message::Edit)
    } else {
        editor
    };
    editor.into()
}

/// The editor's look for `status`. Its border and background are those of the text field.
fn style(tokens: &Tokens, status: Status) -> text_editor::Style {
    let colours = &tokens.colors;
    let (input_status, disabled) = match status {
        Status::Active => (text_input::Status::Active, false),
        Status::Hovered => (text_input::Status::Hovered, false),
        Status::Focused { is_hovered } => (text_input::Status::Focused { is_hovered }, false),
        Status::Disabled => (text_input::Status::Disabled, true),
    };
    let (border, background) = border_and_background(tokens, input_status, false);
    let value = if disabled {
        colours.text_disabled
    } else {
        colours.text_primary
    };
    text_editor::Style {
        background: background.into(),
        border: Border {
            color: border,
            width: BORDER_WIDTH,
            radius: tokens.radius.sm.into(),
        },
        placeholder: colours.text_secondary,
        value,
        selection: colours.bg_action_primary_rest.scale_alpha(SELECTION_ALPHA),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_text_is_dimmed() {
        let tokens = Tokens::light();
        let disabled = style(&tokens, Status::Disabled);
        assert_eq!(disabled.value, tokens.colors.text_disabled);
        assert_eq!(disabled.border.color, tokens.colors.border_disabled);
    }

    #[test]
    fn focused_uses_the_primary_text_colour() {
        let tokens = Tokens::dark();
        let focused = style(&tokens, Status::Focused { is_hovered: false });
        assert_eq!(focused.value, tokens.colors.text_primary);
        assert_eq!(
            focused.border.color,
            tokens.colors.border_interactive_primary
        );
    }
}
