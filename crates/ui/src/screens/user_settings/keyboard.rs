//! User settings tab "Keyboard" (6.12a): the shortcuts of the app, as a two-column list. Pure
//! view, no state.

use iced::widget::{column, row, text};
use iced::{Color, Element, Length};

use super::heading;
use crate::t;
use crate::theme::{self, Tokens};

/// Renders the list of the shortcuts: the action, then its keys.
pub fn view<'a, M: 'a>() -> Element<'a, M> {
    let tokens = theme::active();
    let mut items: Vec<Element<'a, M>> = vec![
        heading(&tokens, t!("w6-user-settings-keyboard-title")),
        entry(
            &tokens,
            t!("w6-user-settings-keyboard-action"),
            t!("w6-user-settings-keyboard-keys"),
            tokens.colors.text_secondary,
        ),
    ];
    let shortcuts = [
        (
            t!("w6-user-settings-keyboard-quick-switcher"),
            t!("w6-user-settings-keys-quick-switcher"),
        ),
        (
            t!("w6-user-settings-keyboard-previous-room"),
            t!("w6-user-settings-keys-previous-room"),
        ),
        (
            t!("w6-user-settings-keyboard-next-room"),
            t!("w6-user-settings-keys-next-room"),
        ),
        (
            t!("w6-user-settings-keyboard-close-dialog"),
            t!("w6-user-settings-keys-escape"),
        ),
    ];
    for (action, keys) in shortcuts {
        items.push(entry(&tokens, action, keys, tokens.colors.text_primary));
    }
    column(items).spacing(tokens.space.x3).into()
}

/// One row of the list: the action on the left (wider), the keys on the right.
fn entry<'a, M: 'a>(tokens: &Tokens, action: String, keys: String, color: Color) -> Element<'a, M> {
    row![
        text(action)
            .size(tokens.font.size_root)
            .color(color)
            .width(Length::FillPortion(2)),
        text(keys)
            .size(tokens.font.size_root)
            .color(color)
            .width(Length::FillPortion(1)),
    ]
    .spacing(tokens.space.x4)
    .into()
}
