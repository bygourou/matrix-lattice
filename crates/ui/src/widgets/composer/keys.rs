//! Key bindings of the composer (W5.6a). Enter sends, Ctrl/Cmd+Z undoes, Ctrl+Shift+Z and
//! Ctrl+Y redo, and Up in an empty composer asks to edit the last message. Enter with any
//! modifier (Shift+Enter breaks the line) and every other key keep the stock binding of the
//! editor. Only a focused editor has bindings.

use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::text_editor::{Binding, KeyPress, Status};

use super::Message;

/// The binding for `press`. `is_empty` says whether the composer has no text.
pub(super) fn binding(press: KeyPress, is_empty: bool) -> Option<Binding<Message>> {
    if !matches!(press.status, Status::Focused { .. }) {
        return None;
    }
    let modifiers = press.modifiers;

    if modifiers.command() && !modifiers.alt() {
        let letter = press
            .key
            .to_latin(press.physical_key)
            .map(|c| c.to_ascii_lowercase());
        match letter {
            Some('z') if modifiers.shift() => return Some(Binding::Custom(Message::Redo)),
            Some('z') => return Some(Binding::Custom(Message::Undo)),
            Some('y') if !modifiers.shift() => return Some(Binding::Custom(Message::Redo)),
            _ => {}
        }
    }

    match press.modified_key {
        Key::Named(Named::Enter) if no_modifiers(modifiers) => {
            return Some(Binding::Custom(Message::Submit));
        }
        Key::Named(Named::ArrowUp) if is_empty && no_modifiers(modifiers) => {
            return Some(Binding::Custom(Message::EditLast));
        }
        _ => {}
    }

    Binding::from_key_press(press)
}

fn no_modifiers(modifiers: Modifiers) -> bool {
    modifiers.is_empty()
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::{Code, Physical};
    use iced::widget::text_editor::Motion;

    use super::*;

    fn press(key: Key, code: Code, modifiers: Modifiers, status: Status) -> KeyPress {
        KeyPress {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Code(code),
            modifiers,
            text: None,
            status,
        }
    }

    const FOCUSED: Status = Status::Focused { is_hovered: false };

    fn key_z(modifiers: Modifiers) -> KeyPress {
        press(Key::Character("z".into()), Code::KeyZ, modifiers, FOCUSED)
    }

    fn key_y(modifiers: Modifiers) -> KeyPress {
        press(Key::Character("y".into()), Code::KeyY, modifiers, FOCUSED)
    }

    fn enter(modifiers: Modifiers) -> KeyPress {
        press(Key::Named(Named::Enter), Code::Enter, modifiers, FOCUSED)
    }

    fn up(modifiers: Modifiers) -> KeyPress {
        press(
            Key::Named(Named::ArrowUp),
            Code::ArrowUp,
            modifiers,
            FOCUSED,
        )
    }

    #[test]
    fn enter_submits() {
        let got = binding(enter(Modifiers::empty()), false);
        assert_eq!(got, Some(Binding::Custom(Message::Submit)));
    }

    #[test]
    fn shift_enter_breaks_the_line() {
        let got = binding(enter(Modifiers::SHIFT), false);
        assert_eq!(got, Some(Binding::Enter));
    }

    #[test]
    fn enter_with_a_modifier_never_submits() {
        for modifiers in [Modifiers::CTRL, Modifiers::ALT, Modifiers::LOGO] {
            let got = binding(enter(modifiers), false);
            assert_ne!(got, Some(Binding::Custom(Message::Submit)), "{modifiers:?}");
        }
    }

    #[test]
    fn command_z_undoes_and_command_shift_z_redoes() {
        assert_eq!(
            binding(key_z(Modifiers::CTRL), false),
            Some(Binding::Custom(Message::Undo))
        );
        assert_eq!(
            binding(key_z(Modifiers::CTRL | Modifiers::SHIFT), false),
            Some(Binding::Custom(Message::Redo))
        );
    }

    #[test]
    fn z_without_command_or_with_alt_is_not_undo() {
        assert_ne!(
            binding(key_z(Modifiers::empty()), false),
            Some(Binding::Custom(Message::Undo))
        );
        assert_ne!(
            binding(key_z(Modifiers::CTRL | Modifiers::ALT), false),
            Some(Binding::Custom(Message::Undo))
        );
    }

    #[test]
    fn ctrl_y_redoes() {
        assert_eq!(
            binding(key_y(Modifiers::CTRL), false),
            Some(Binding::Custom(Message::Redo))
        );
    }

    #[test]
    fn ctrl_shift_y_is_not_redo() {
        assert_ne!(
            binding(key_y(Modifiers::CTRL | Modifiers::SHIFT), false),
            Some(Binding::Custom(Message::Redo))
        );
    }

    #[test]
    fn up_in_an_empty_composer_asks_to_edit_last() {
        assert_eq!(
            binding(up(Modifiers::empty()), true),
            Some(Binding::Custom(Message::EditLast))
        );
    }

    #[test]
    fn up_with_a_modifier_in_an_empty_composer_does_not_ask() {
        assert_ne!(
            binding(up(Modifiers::SHIFT), true),
            Some(Binding::Custom(Message::EditLast))
        );
    }

    #[test]
    fn up_in_a_filled_composer_moves_the_caret() {
        assert_eq!(
            binding(up(Modifiers::empty()), false),
            Some(Binding::Move(Motion::Up))
        );
    }

    #[test]
    fn unfocused_keys_have_no_binding() {
        let unfocused = press(
            Key::Named(Named::Enter),
            Code::Enter,
            Modifiers::empty(),
            Status::Active,
        );
        assert_eq!(binding(unfocused, false), None);
    }

    #[test]
    fn other_keys_keep_the_stock_binding() {
        let left = press(
            Key::Named(Named::ArrowLeft),
            Code::ArrowLeft,
            Modifiers::empty(),
            FOCUSED,
        );
        assert_eq!(binding(left, false), Some(Binding::Move(Motion::Left)));
    }
}
