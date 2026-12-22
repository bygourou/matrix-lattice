use super::*;

#[test]
fn switching_a_theme_pushes_the_change_once() {
    let mut state = loaded(&[user(false)]);
    state.feature_changed(true);
    state.take_intents();
    state.update(Message::ToggleEnabled("user-a".to_owned(), true));
    assert_eq!(state.take_intents(), vec![Intent::ThemeChanged]);
    assert!(state.themes.is_some());
    let request = request_of(&last_command(&mut state));
    state.on_list(Some(request), &[user(true)]);
    assert!(state.take_intents().is_empty());
}

#[test]
fn a_rename_pushes_nothing() {
    let mut state = loaded(&[user(true)]);
    state.update(Message::RenameStart("user-a".to_owned()));
    state.update(Message::RenameInput("Other".to_owned()));
    state.update(Message::RenameSave);
    assert!(state.take_intents().is_empty());
}

#[test]
fn a_push_waits_while_a_change_is_in_flight() {
    let mut state = loaded(&[user(false)]);
    state.update(Message::ToggleEnabled("user-a".to_owned(), true));
    state.on_list(None, &[user(false)]);
    assert!(state.themed(light()) != light());
}

#[test]
fn an_older_answer_is_ignored() {
    let mut state = loaded(&[user(false)]);
    state.update(Message::ToggleEnabled("user-a".to_owned(), true));
    let first = request_of(&last_command(&mut state));
    state.update(Message::ToggleEnabled("user-a".to_owned(), false));
    state.take_outbox();
    state.on_list(Some(first), &[user(true)]);
    assert!(!state.is_applying());
}

#[test]
fn a_failed_change_queues_one_read_and_a_failed_read_stops() {
    let mut state = loaded(&[user(false)]);
    state.update(Message::ToggleEnabled("user-a".to_owned(), true));
    let failed = request_of(&last_command(&mut state));
    state.on_error(failed, &ErrorKind::Other(String::new()));
    let refetch = request_of(&last_command(&mut state));
    assert!(state.outbox.is_empty());
    state.on_error(refetch, &ErrorKind::Other(String::new()));
    assert!(state.outbox.is_empty());
    assert!(state.themes.is_none());
}

#[test]
fn a_failed_refetch_falls_back_to_the_base_and_pushes_the_change() {
    let mut state = loaded(&[user(false)]);
    state.update(Message::ToggleEnabled("user-a".to_owned(), true));
    state.take_intents();
    let failed = request_of(&last_command(&mut state));
    state.on_error(failed, &ErrorKind::Other(String::new()));
    let refetch = request_of(&last_command(&mut state));
    state.on_error(refetch, &ErrorKind::Other(String::new()));
    assert!(state.take_intents().contains(&Intent::ThemeChanged));
    assert_eq!(state.themed(light()), light());
}
