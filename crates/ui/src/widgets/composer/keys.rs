//! Key bindings of the composer (W5.6a, W5.6b). Enter sends, Ctrl/Cmd+Z undoes, Ctrl+Shift+Z and
//! Ctrl+Y redo, and Up in an empty composer asks to edit the last message. Ctrl/Cmd+V,
//! Ctrl+Shift+V and Shift+Insert paste the text through the editor, from iced's window clipboard
//! (the stock paste), then send a request so the app can look at the clipboard for an image or a
//! file. The composer does not read the OS clipboard itself. Enter with any modifier (Shift+Enter
//! breaks the line) and every other key keep the stock binding of the editor. Only a focused
//! editor has bindings.

use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::text_editor::{Binding, Status};

use super::Message;
use super::editor::KeyPress;

/// The binding for `press`. `is_empty` says whether the composer has no text.
pub(super) fn binding(press: KeyPress, is_empty: bool) -> Option<Binding<Message>> {
    if !matches!(press.status, Status::Focused { .. }) {
        return None;
    }
    if enter_is_for_ime(press.preedit, &press.modified_key) {
        // Enter confirms the IME composition: it must neither send nor break the line.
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
            Some('v') => return Some(paste()),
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
        Key::Named(Named::Insert) if modifiers == Modifiers::SHIFT => return Some(paste()),
        _ => {}
    }

    Binding::from_key_press(press.into_stock())
}

/// Whether Enter belongs to the IME: while a preedit is open, Enter commits the composition, so
/// the composer must not send or break the line on it.
pub(super) fn enter_is_for_ime(preedit: bool, key: &Key) -> bool {
    preedit && matches!(key, Key::Named(Named::Enter))
}

/// The stock paste of the text from iced's window clipboard, then a request for the clipboard's
/// image or file. The text paste comes first, so the text is applied before the app's answer
/// comes back.
fn paste() -> Binding<Message> {
    Binding::Sequence(vec![
        Binding::Paste,
        Binding::Custom(Message::PasteRequested),
    ])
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
            preedit: false,
        }
    }

    #[test]
    fn enter_during_a_preedit_is_left_to_the_ime() {
        let mut during = enter(Modifiers::empty());
        during.preedit = true;
        assert_eq!(binding(during, false), None);
    }

    #[test]
    fn the_ime_guard_only_takes_enter_while_a_preedit_is_open() {
        let enter_key = Key::Named(Named::Enter);
        assert!(enter_is_for_ime(true, &enter_key));
        assert!(!enter_is_for_ime(false, &enter_key));
        assert!(!enter_is_for_ime(true, &Key::Named(Named::Escape)));
        assert!(!enter_is_for_ime(true, &Key::Character("a".into())));
    }

    #[test]
    fn keys_other_than_enter_keep_working_during_a_preedit() {
        let mut arrow = press(
            Key::Named(Named::ArrowLeft),
            Code::ArrowLeft,
            Modifiers::empty(),
            FOCUSED,
        );
        arrow.preedit = true;
        assert_eq!(binding(arrow, false), Some(Binding::Move(Motion::Left)));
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

    fn key_v(modifiers: Modifiers) -> KeyPress {
        press(Key::Character("v".into()), Code::KeyV, modifiers, FOCUSED)
    }

    fn insert(modifiers: Modifiers) -> KeyPress {
        press(Key::Named(Named::Insert), Code::Insert, modifiers, FOCUSED)
    }

    fn paste_then_request() -> Option<Binding<Message>> {
        Some(Binding::Sequence(vec![
            Binding::Paste,
            Binding::Custom(Message::PasteRequested),
        ]))
    }

    #[test]
    fn command_v_pastes_and_asks_for_the_clipboard() {
        assert_eq!(binding(key_v(Modifiers::CTRL), false), paste_then_request());
    }

    /// The command key is Cmd (Logo) on macOS, Ctrl elsewhere.
    #[cfg(target_os = "macos")]
    #[test]
    fn cmd_v_pastes_on_macos() {
        assert_eq!(binding(key_v(Modifiers::LOGO), false), paste_then_request());
    }

    #[test]
    fn shift_insert_pastes_and_asks_for_the_clipboard() {
        assert_eq!(
            binding(insert(Modifiers::SHIFT), false),
            paste_then_request()
        );
    }

    #[test]
    fn ctrl_shift_v_pastes_and_asks_for_the_clipboard() {
        assert_eq!(
            binding(key_v(Modifiers::CTRL | Modifiers::SHIFT), false),
            paste_then_request()
        );
    }

    #[test]
    fn other_paste_chords_keep_the_stock_binding() {
        assert_ne!(
            binding(key_v(Modifiers::empty()), false),
            paste_then_request()
        );
        assert_ne!(
            binding(insert(Modifiers::CTRL), false),
            paste_then_request()
        );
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
