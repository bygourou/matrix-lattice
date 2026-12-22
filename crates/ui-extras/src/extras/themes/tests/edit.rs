use super::*;

#[test]
fn a_bundled_theme_has_no_editor() {
    let mut state = loaded(&[stored("bundled:oled", "OLED", true, true, "")]);
    state.update(Message::EditStart("bundled:oled".to_owned()));
    assert!(state.editing.is_none());
    state.update(Message::DeleteAsk("bundled:oled".to_owned()));
    assert!(state.confirm_delete.is_none());
    assert!(is_bundled_theme("bundled:oled"));
}

#[test]
fn delete_needs_a_second_confirm() {
    let mut state = loaded(&[user(false)]);
    state.update(Message::DeleteAsk("user-a".to_owned()));
    assert_eq!(state.themes.as_ref().map(Vec::len), Some(1));
    state.update(Message::DeleteConfirm);
    assert_eq!(state.themes.as_ref().map(Vec::len), Some(0));
}

#[test]
fn a_wrong_colour_is_not_saved() {
    let mut state = loaded(&[user(true)]);
    state.update(Message::EditStart("user-a".to_owned()));
    state.update(Message::TokenValue(0, "not a colour".to_owned()));
    state.update(Message::SaveEdit);
    assert!(state.editing.is_some());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn an_unknown_token_is_saved_and_flagged() {
    let mut state = loaded(&[user(true)]);
    state.update(Message::EditStart("user-a".to_owned()));
    state.update(Message::TokenName(0, "cpd-color-nope".to_owned()));
    assert!(state.editing.as_ref().is_some_and(|e| e.rows[0].ignored));
    state.update(Message::SaveEdit);
    assert!(matches!(
        last_command(&mut state),
        ExtrasCmd::UpdateThemeJson { .. }
    ));
}
