//! Dropdown (W5.3b): a field that opens a list of options. Colours come from the tokens
//! active when the dropdown is built.
//!
//! iced 0.14 has no disabled pick list: the dropdown always opens.
//!
//! Not keyboard reachable in iced 0.14: known gap, tracked in plan W5 5.13.

use iced::overlay::menu;
use iced::widget::pick_list::{PickList, Status, Style};
use iced::{Background, Border, Element, Shadow};

use crate::theme::{self, Tokens};

/// Width of the field's and the menu's border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// A dropdown over `options`, showing `selected` or `placeholder` when nothing is selected.
/// Choosing an option sends `on_select` with it.
pub fn dropdown<'a, M, T>(
    options: Vec<T>,
    selected: Option<T>,
    placeholder: &str,
    on_select: impl Fn(T) -> M + 'a,
) -> Element<'a, M>
where
    M: Clone + 'a,
    T: ToString + PartialEq + Clone + 'a,
{
    let tokens = theme::active();
    let size = tokens.font.size_root;
    let padding = [tokens.space.x2, tokens.space.x3];
    let style_tokens = tokens.clone();
    let menu_tokens = tokens.clone();
    PickList::new(options, selected, on_select)
        .placeholder(placeholder.to_owned())
        .text_size(size)
        .padding(padding)
        .style(move |_, status| style_colours(&style_tokens, status))
        .menu_style(move |_| menu_colours(&menu_tokens))
        .into()
}

/// The iced style of the field in `status`: the border changes with the pointer and while
/// the list is open.
pub fn style_colours(tokens: &Tokens, status: Status) -> Style {
    let colours = &tokens.colors;
    let border = match status {
        Status::Active => colours.border_interactive_secondary,
        Status::Hovered => colours.border_interactive_hovered,
        Status::Opened { .. } => colours.border_interactive_primary,
    };
    Style {
        text_color: colours.text_primary,
        placeholder_color: colours.text_secondary,
        handle_color: colours.text_secondary,
        background: Background::Color(colours.bg_canvas_default),
        border: Border {
            color: border,
            width: BORDER_WIDTH,
            radius: tokens.radius.sm.into(),
        },
    }
}

/// The iced style of the open list: the option under the pointer is shaded.
fn menu_colours(tokens: &Tokens) -> menu::Style {
    let colours = &tokens.colors;
    menu::Style {
        background: Background::Color(colours.bg_canvas_default),
        border: Border {
            color: colours.border_interactive_secondary,
            width: BORDER_WIDTH,
            radius: tokens.radius.sm.into(),
        },
        text_color: colours.text_primary,
        selected_text_color: colours.text_primary,
        selected_background: Background::Color(colours.bg_subtle_secondary),
        shadow: Shadow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropdown_opened_differs_from_closed() {
        let tokens = Tokens::light();
        let closed = style_colours(&tokens, Status::Active);
        let opened = style_colours(&tokens, Status::Opened { is_hovered: false });
        assert_eq!(
            closed.border.color,
            tokens.colors.border_interactive_secondary
        );
        assert_eq!(
            opened.border.color,
            tokens.colors.border_interactive_primary
        );
        assert_ne!(closed.border.color, opened.border.color);
    }

    #[test]
    fn dropdown_hovered_uses_hovered_border() {
        let tokens = Tokens::light();
        let hovered = style_colours(&tokens, Status::Hovered);
        assert_eq!(
            hovered.border.color,
            tokens.colors.border_interactive_hovered
        );
        assert_eq!(hovered.text_color, tokens.colors.text_primary);
    }
}
