//! Key bindings of the composer (W5.6a, W5.6b). Enter sends, Ctrl/Cmd+Z undoes, Ctrl+Shift+Z and
//! Ctrl+Y redo, and Up in an empty composer asks to edit the last message. Ctrl/Cmd+V,
//! Ctrl+Shift+V and Shift+Insert paste the text through the editor, from iced's window clipboard
//! (the stock paste), then send a request so the app can look at the clipboard for an image or a
//! file. The composer does not read the OS clipboard itself. Ctrl/Cmd+B and Ctrl/Cmd+I wrap the
//! selection in bold and italics (the Markdown format bar). Enter with Shift or Alt (Shift+Enter
//! breaks the line) and every other key keep the stock binding of the editor. Only a focused
//! editor has bindings.
//!
//! Ctrl/Cmd+Enter submits in both modes, and it does what plain Enter does with an autocomplete
//! row open: it accepts the row (see [`autocomplete`]). With the Ctrl+Enter preference, plain Enter
//! breaks the line; otherwise plain Enter submits.

use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::text_editor::{Action, Binding, Edit, Status};

use super::editor::KeyPress;
use super::{FormatAction, Message};
use crate::widgets::autocomplete;

/// The binding of `press` for the autocomplete popup, which takes the keys `routing` gives it
/// (see [`autocomplete::Routing`]). Up, and Shift+Tab, move its choice up, Down moves it down,
/// Tab, Enter and Ctrl/Cmd+Enter accept it, Escape closes it. Only plain keys in a focused editor, and no key at
/// all during an IME preedit. `None` for every other key, and for the keys the popup does not
/// take: [`binding`] applies then.
pub(super) fn autocomplete(
    press: &KeyPress,
    routing: autocomplete::Routing,
) -> Option<Binding<Message>> {
    if routing == autocomplete::Routing::Closed
        || press.preedit
        || !matches!(press.status, Status::Focused { .. })
    {
        return None;
    }
    let key = match (&press.modified_key, press.modifiers) {
        (Key::Named(Named::Tab), modifiers) if modifiers == Modifiers::SHIFT => {
            autocomplete::Key::Up
        }
        // Ctrl/Cmd+Enter is the send key, so with a row open it accepts the row as Enter does:
        // it never submits past the popup.
        (Key::Named(Named::Enter), modifiers) if command_only(modifiers) => {
            autocomplete::Key::Accept
        }
        (_, modifiers) if !no_modifiers(modifiers) => return None,
        (Key::Named(Named::ArrowUp), _) => autocomplete::Key::Up,
        (Key::Named(Named::ArrowDown), _) => autocomplete::Key::Down,
        (Key::Named(Named::Tab | Named::Enter), _) => autocomplete::Key::Accept,
        (Key::Named(Named::Escape), _) => autocomplete::Key::Dismiss,
        _ => return None,
    };
    routing
        .takes(key)
        .then_some(Binding::Custom(Message::Autocomplete(key)))
}

/// The binding for `press`. `is_empty` says whether the composer has no text. `ctrl_enter` is the
/// Ctrl+Enter preference: plain Enter then breaks the line (see [`sends_on_enter`]).
pub(super) fn binding(
    press: KeyPress,
    is_empty: bool,
    ctrl_enter: bool,
) -> Option<Binding<Message>> {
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
            Some('b') if !modifiers.shift() => {
                return Some(Binding::Custom(Message::Format(FormatAction::Bold)));
            }
            Some('i') if !modifiers.shift() => {
                return Some(Binding::Custom(Message::Format(FormatAction::Italics)));
            }
            Some('e') if !modifiers.shift() => {
                return Some(Binding::Custom(Message::Format(FormatAction::Code)));
            }
            Some('v') => return Some(paste()),
            _ => {}
        }
    }

    match press.modified_key {
        Key::Named(Named::Enter) if sends_on_enter(modifiers, ctrl_enter) => {
            return Some(Binding::Custom(Message::Submit));
        }
        Key::Named(Named::ArrowUp) if is_empty && no_modifiers(modifiers) => {
            return Some(Binding::Custom(Message::EditLast));
        }
        Key::Named(Named::Insert) if modifiers == Modifiers::SHIFT => return Some(paste()),
        // Alt+Left/Right are the history keys there (Cmd+[ / Cmd+] on macOS, where Option+arrows
        // move by word): left to the app, the caret stays.
        Key::Named(Named::ArrowLeft | Named::ArrowRight)
            if !cfg!(target_os = "macos") && modifiers == Modifiers::ALT =>
        {
            return None;
        }
        _ => {}
    }

    Binding::from_key_press(press.into_stock())
}

/// Whether Enter with `modifiers` sends. Ctrl+Enter (Cmd on macOS) always sends. Plain Enter
/// sends unless `ctrl_enter` makes Ctrl+Enter the send key; then it breaks the line. Enter with
/// Shift or Alt never sends.
pub(super) fn sends_on_enter(modifiers: Modifiers, ctrl_enter: bool) -> bool {
    if command_only(modifiers) {
        return true;
    }
    !ctrl_enter && no_modifiers(modifiers)
}

/// Whether `modifiers` are Ctrl (Cmd on macOS) and nothing else but that.
/// The rich-mode list keys: Tab indents the list item at the caret and Shift+Tab unindents it,
/// when the model says they apply (`indent`, `unindent`; see [`State::rich_list_keys`]). Any other
/// key, or a Tab the model cannot use, is `None`: Tab then keeps moving the focus.
pub(super) fn rich_list(
    press: &KeyPress,
    indent: bool,
    unindent: bool,
) -> Option<Binding<Message>> {
    if !matches!(press.status, Status::Focused { .. }) {
        return None;
    }
    match press.modified_key {
        Key::Named(Named::Tab) if indent && no_modifiers(press.modifiers) => {
            Some(Binding::Custom(Message::Edit(Action::Edit(Edit::Indent))))
        }
        Key::Named(Named::Tab) if unindent && press.modifiers == Modifiers::SHIFT => {
            Some(Binding::Custom(Message::Edit(Action::Edit(Edit::Unindent))))
        }
        _ => None,
    }
}

fn command_only(modifiers: Modifiers) -> bool {
    modifiers.command() && !modifiers.alt() && !modifiers.shift()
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
        assert_eq!(binding(during, false, false), None);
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
        assert_eq!(
            binding(arrow, false, false),
            Some(Binding::Move(Motion::Left))
        );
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

    /// The command key of the platform: Cmd on macOS, Ctrl elsewhere.
    fn command_key() -> Modifiers {
        if cfg!(target_os = "macos") {
            Modifiers::LOGO
        } else {
            Modifiers::CTRL
        }
    }

    #[test]
    fn alt_arrows_are_left_to_the_history_keys_off_macos() {
        for (key, code) in [
            (Named::ArrowLeft, Code::ArrowLeft),
            (Named::ArrowRight, Code::ArrowRight),
        ] {
            let got = binding(
                press(Key::Named(key), code, Modifiers::ALT, FOCUSED),
                false,
                false,
            );
            if cfg!(target_os = "macos") {
                assert!(got.is_some(), "Option+arrows still move by word");
            } else {
                assert!(got.is_none());
            }
            let plain = binding(
                press(Key::Named(key), code, Modifiers::empty(), FOCUSED),
                false,
                false,
            );
            assert!(plain.is_some());
        }
    }

    #[test]
    fn enter_submits_by_default() {
        let got = binding(enter(Modifiers::empty()), false, false);
        assert_eq!(got, Some(Binding::Custom(Message::Submit)));
    }

    #[test]
    fn ctrl_enter_submits_when_ctrl_enter_mode() {
        let got = binding(enter(command_key()), false, true);
        assert_eq!(got, Some(Binding::Custom(Message::Submit)));
    }

    #[test]
    fn ctrl_enter_also_submits_when_enter_sends() {
        let got = binding(enter(command_key()), false, false);
        assert_eq!(got, Some(Binding::Custom(Message::Submit)));
    }

    #[test]
    fn ctrl_enter_accepts_the_open_row_and_never_submits_past_it() {
        let got = autocomplete(&enter(command_key()), autocomplete::Routing::Navigation);
        assert_eq!(
            got,
            Some(Binding::Custom(Message::Autocomplete(
                autocomplete::Key::Accept
            )))
        );
    }

    #[test]
    fn ctrl_enter_falls_through_to_send_without_rows() {
        let got = autocomplete(&enter(command_key()), autocomplete::Routing::EscapeOnly);
        assert_eq!(got, None);
        let got = autocomplete(&enter(command_key()), autocomplete::Routing::Closed);
        assert_eq!(got, None);
    }

    #[test]
    fn enter_adds_newline_when_ctrl_enter_mode() {
        let got = binding(enter(Modifiers::empty()), false, true);
        assert_eq!(got, Some(Binding::Enter));
    }

    #[test]
    fn shift_enter_breaks_the_line() {
        let got = binding(enter(Modifiers::SHIFT), false, false);
        assert_eq!(got, Some(Binding::Enter));
        let got = binding(enter(Modifiers::SHIFT), false, true);
        assert_eq!(got, Some(Binding::Enter));
    }

    #[test]
    fn enter_with_shift_or_alt_never_submits() {
        for modifiers in [
            Modifiers::SHIFT,
            Modifiers::ALT,
            Modifiers::CTRL | Modifiers::ALT,
        ] {
            for ctrl_enter in [false, true] {
                let got = binding(enter(modifiers), false, ctrl_enter);
                assert_ne!(
                    got,
                    Some(Binding::Custom(Message::Submit)),
                    "{modifiers:?} {ctrl_enter}"
                );
            }
        }
    }

    #[test]
    fn command_z_undoes_and_command_shift_z_redoes() {
        assert_eq!(
            binding(key_z(Modifiers::CTRL), false, false),
            Some(Binding::Custom(Message::Undo))
        );
        assert_eq!(
            binding(key_z(Modifiers::CTRL | Modifiers::SHIFT), false, false),
            Some(Binding::Custom(Message::Redo))
        );
    }

    #[test]
    fn z_without_command_or_with_alt_is_not_undo() {
        assert_ne!(
            binding(key_z(Modifiers::empty()), false, false),
            Some(Binding::Custom(Message::Undo))
        );
        assert_ne!(
            binding(key_z(Modifiers::CTRL | Modifiers::ALT), false, false),
            Some(Binding::Custom(Message::Undo))
        );
    }

    #[test]
    fn ctrl_y_redoes() {
        assert_eq!(
            binding(key_y(Modifiers::CTRL), false, false),
            Some(Binding::Custom(Message::Redo))
        );
    }

    fn key_b(modifiers: Modifiers) -> KeyPress {
        press(Key::Character("b".into()), Code::KeyB, modifiers, FOCUSED)
    }

    fn key_i(modifiers: Modifiers) -> KeyPress {
        press(Key::Character("i".into()), Code::KeyI, modifiers, FOCUSED)
    }

    #[test]
    fn command_b_and_command_i_format_the_selection() {
        assert_eq!(
            binding(key_b(Modifiers::CTRL), false, false),
            Some(Binding::Custom(Message::Format(FormatAction::Bold)))
        );
        assert_eq!(
            binding(key_i(Modifiers::CTRL), false, false),
            Some(Binding::Custom(Message::Format(FormatAction::Italics)))
        );
    }

    #[test]
    fn command_e_formats_inline_code() {
        let key_e = press(
            Key::Character("e".into()),
            Code::KeyE,
            Modifiers::CTRL,
            FOCUSED,
        );
        assert_eq!(
            binding(key_e, false, false),
            Some(Binding::Custom(Message::Format(FormatAction::Code)))
        );
    }

    #[test]
    fn tab_indents_and_shift_tab_unindents_only_where_the_model_allows() {
        let tab = press(
            Key::Named(Named::Tab),
            Code::Tab,
            Modifiers::empty(),
            FOCUSED,
        );
        let shift_tab = press(Key::Named(Named::Tab), Code::Tab, Modifiers::SHIFT, FOCUSED);
        assert_eq!(
            rich_list(&tab, true, true),
            Some(Binding::Custom(Message::Edit(Action::Edit(Edit::Indent))))
        );
        assert_eq!(
            rich_list(&shift_tab, true, true),
            Some(Binding::Custom(Message::Edit(Action::Edit(Edit::Unindent))))
        );
        assert_eq!(
            rich_list(&tab, false, true),
            None,
            "not in a list: Tab moves the focus"
        );
        assert_eq!(rich_list(&shift_tab, true, false), None);
    }

    #[test]
    fn shift_or_alt_with_b_and_i_is_not_a_format() {
        for press in [
            key_b(Modifiers::CTRL | Modifiers::SHIFT),
            key_i(Modifiers::CTRL | Modifiers::SHIFT),
            key_b(Modifiers::CTRL | Modifiers::ALT),
        ] {
            let got = binding(press.clone(), false, false);
            assert!(
                !matches!(got, Some(Binding::Custom(Message::Format(_)))),
                "{press:?} gave {got:?}"
            );
        }
    }

    #[test]
    fn plain_b_and_i_are_not_formats() {
        for plain in [key_b(Modifiers::empty()), key_i(Modifiers::empty())] {
            assert!(!matches!(
                binding(plain, false, false),
                Some(Binding::Custom(Message::Format(_)))
            ));
        }
    }

    #[test]
    fn ctrl_shift_y_is_not_redo() {
        assert_ne!(
            binding(key_y(Modifiers::CTRL | Modifiers::SHIFT), false, false),
            Some(Binding::Custom(Message::Redo))
        );
    }

    #[test]
    fn up_in_an_empty_composer_asks_to_edit_last() {
        assert_eq!(
            binding(up(Modifiers::empty()), true, false),
            Some(Binding::Custom(Message::EditLast))
        );
    }

    #[test]
    fn up_with_a_modifier_in_an_empty_composer_does_not_ask() {
        assert_ne!(
            binding(up(Modifiers::SHIFT), true, false),
            Some(Binding::Custom(Message::EditLast))
        );
    }

    #[test]
    fn up_in_a_filled_composer_moves_the_caret() {
        assert_eq!(
            binding(up(Modifiers::empty()), false, false),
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
        assert_eq!(binding(unfocused, false, false), None);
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
        assert_eq!(
            binding(key_v(Modifiers::CTRL), false, false),
            paste_then_request()
        );
    }

    /// The command key is Cmd (Logo) on macOS, Ctrl elsewhere.
    #[cfg(target_os = "macos")]
    #[test]
    fn cmd_v_pastes_on_macos() {
        assert_eq!(
            binding(key_v(Modifiers::LOGO), false, false),
            paste_then_request()
        );
    }

    #[test]
    fn shift_insert_pastes_and_asks_for_the_clipboard() {
        assert_eq!(
            binding(insert(Modifiers::SHIFT), false, false),
            paste_then_request()
        );
    }

    #[test]
    fn ctrl_shift_v_pastes_and_asks_for_the_clipboard() {
        assert_eq!(
            binding(key_v(Modifiers::CTRL | Modifiers::SHIFT), false, false),
            paste_then_request()
        );
    }

    #[test]
    fn other_paste_chords_keep_the_stock_binding() {
        assert_ne!(
            binding(key_v(Modifiers::empty()), false, false),
            paste_then_request()
        );
        assert_ne!(
            binding(insert(Modifiers::CTRL), false, false),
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
        assert_eq!(
            binding(left, false, false),
            Some(Binding::Move(Motion::Left))
        );
    }

    fn custom(key: autocomplete::Key) -> Option<Binding<Message>> {
        Some(Binding::Custom(Message::Autocomplete(key)))
    }

    fn tab(modifiers: Modifiers) -> KeyPress {
        press(Key::Named(Named::Tab), Code::Tab, modifiers, FOCUSED)
    }

    fn escape() -> KeyPress {
        press(
            Key::Named(Named::Escape),
            Code::Escape,
            Modifiers::empty(),
            FOCUSED,
        )
    }

    #[test]
    fn an_open_popup_with_rows_takes_up_down_tab_enter_and_escape() {
        let cases = [
            (Named::ArrowUp, autocomplete::Key::Up),
            (Named::ArrowDown, autocomplete::Key::Down),
            (Named::Tab, autocomplete::Key::Accept),
            (Named::Enter, autocomplete::Key::Accept),
            (Named::Escape, autocomplete::Key::Dismiss),
        ];
        for (named, key) in cases {
            let press = press(Key::Named(named), Code::Enter, Modifiers::empty(), FOCUSED);
            assert_eq!(
                autocomplete(&press, autocomplete::Routing::Navigation),
                custom(key),
                "{named:?}"
            );
        }
    }

    #[test]
    fn shift_tab_moves_the_choice_up() {
        assert_eq!(
            autocomplete(&tab(Modifiers::SHIFT), autocomplete::Routing::Navigation),
            custom(autocomplete::Key::Up)
        );
        assert_eq!(
            autocomplete(&tab(Modifiers::empty()), autocomplete::Routing::Navigation),
            custom(autocomplete::Key::Accept)
        );
    }

    #[test]
    fn a_popup_without_rows_takes_only_escape() {
        let routing = autocomplete::Routing::EscapeOnly;
        assert_eq!(
            autocomplete(&escape(), routing),
            custom(autocomplete::Key::Dismiss)
        );
        assert_eq!(autocomplete(&enter(Modifiers::empty()), routing), None);
        assert_eq!(autocomplete(&up(Modifiers::empty()), routing), None);
        assert_eq!(autocomplete(&tab(Modifiers::empty()), routing), None);
        assert_eq!(autocomplete(&tab(Modifiers::SHIFT), routing), None);
    }

    #[test]
    fn a_closed_popup_takes_no_key() {
        let routing = autocomplete::Routing::Closed;
        assert_eq!(autocomplete(&enter(Modifiers::empty()), routing), None);
        assert_eq!(autocomplete(&up(Modifiers::empty()), routing), None);
        assert_eq!(autocomplete(&escape(), routing), None);
    }

    #[test]
    fn the_popup_leaves_other_keys_and_modified_keys_alone() {
        let routing = autocomplete::Routing::Navigation;
        let letter = press(
            Key::Character("a".into()),
            Code::KeyA,
            Modifiers::empty(),
            FOCUSED,
        );
        assert_eq!(autocomplete(&letter, routing), None);
        assert_eq!(autocomplete(&up(Modifiers::SHIFT), routing), None);
        assert_eq!(autocomplete(&enter(Modifiers::SHIFT), routing), None);
        assert_eq!(autocomplete(&tab(Modifiers::CTRL), routing), None);
    }

    #[test]
    fn the_popup_takes_no_key_during_a_preedit() {
        let routing = autocomplete::Routing::Navigation;
        for key in [
            press(
                Key::Named(Named::ArrowUp),
                Code::ArrowUp,
                Modifiers::empty(),
                FOCUSED,
            ),
            press(
                Key::Named(Named::ArrowDown),
                Code::ArrowDown,
                Modifiers::empty(),
                FOCUSED,
            ),
            tab(Modifiers::empty()),
            tab(Modifiers::SHIFT),
            enter(Modifiers::empty()),
            escape(),
        ] {
            let mut during = key;
            during.preedit = true;
            assert_eq!(
                autocomplete(&during, routing),
                None,
                "{:?}",
                during.modified_key
            );
        }
    }

    #[test]
    fn the_popup_takes_no_key_in_an_unfocused_editor() {
        let unfocused = press(
            Key::Named(Named::Escape),
            Code::Escape,
            Modifiers::empty(),
            Status::Active,
        );
        assert_eq!(
            autocomplete(&unfocused, autocomplete::Routing::Navigation),
            None
        );
    }
}
