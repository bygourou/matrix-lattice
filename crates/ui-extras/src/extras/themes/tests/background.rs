use super::*;

#[test]
fn a_lost_add_is_released_by_the_next_answer() {
    let mut state = loaded(&[]);
    started(&mut state);
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    let _add = request_of(&last_command(&mut state));
    // The answer never comes: the request is no longer awaited.
    state.pending.clear();
    state.on_list(None, &[]);
    assert!(state.staged.is_none());
    assert!(!state.image_busy());
    assert_eq!(state.import.note, Some(ImportNote::ImageAddFailed));
}

#[test]
fn a_lost_background_is_released_by_the_next_error() {
    let mut state = loaded(&[]);
    started(&mut state);
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    let add = request_of(&last_command(&mut state));
    let added = stored("user-new", "Red", false, false, "{}");
    state.on_list(Some(add), std::slice::from_ref(&added));
    let _background = request_of(&last_command(&mut state));
    state.pending.clear();
    state.on_error(RequestId::next(), &ErrorKind::Other(String::new()));
    assert!(state.background.is_none());
    assert!(!state.image_busy());
    assert_eq!(state.import.note, Some(ImportNote::ImageBackgroundFailed));
}

#[test]
fn a_background_that_is_not_saved_says_so() {
    let mut state = loaded(&[]);
    started(&mut state);
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    let add = request_of(&last_command(&mut state));
    let added = stored("user-new", "Red", false, false, "{}");
    state.on_list(Some(add), std::slice::from_ref(&added));
    let background = request_of(&last_command(&mut state));
    state.on_error(background, &ErrorKind::Other(String::new()));
    assert_eq!(state.import.note, Some(ImportNote::ImageBackgroundFailed));
    assert!(!state.image_busy());
    // The error queues one read of the list, as any failed change does.
    assert!(matches!(
        last_command(&mut state),
        ExtrasCmd::GetThemes { .. }
    ));
}

#[test]
fn a_saved_background_says_nothing() {
    let mut state = loaded(&[]);
    started(&mut state);
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    let add = request_of(&last_command(&mut state));
    let added = stored("user-new", "Red", false, false, "{}");
    state.on_list(Some(add), std::slice::from_ref(&added));
    let background = request_of(&last_command(&mut state));
    let with_image = with_background(added, "/data/red.jpg");
    state.on_list(Some(background), std::slice::from_ref(&with_image));
    assert_eq!(state.import.note, None);
    assert!(!state.image_busy());
}

#[test]
fn a_new_background_file_pushes_the_change() {
    let mut state = loaded(&[user(true)]);
    state.take_intents();
    state.on_list(None, &[with_background(user(true), "/data/photo.jpg")]);
    assert!(state.take_intents().contains(&Intent::ThemeChanged));
}

#[test]
fn the_last_enabled_background_wins() {
    const GRADIENT_JSON: &str = r##"{"id":"user-d","name":"Dusk","background":{"Gradient":{"from":"#111","to":"#222"}},"overrides":[{"token":"cpd-color-bg-canvas-default","value":"#333"}]}"##;
    let photo = with_background(user(true), "/data/photo.jpg");
    let dusk = stored("user-d", "Dusk", true, false, GRADIENT_JSON);
    let state = loaded(&[photo.clone(), dusk]);
    assert!(matches!(state.backdrop(), Some(Backdrop::Gradient(..))));
    let state = loaded(std::slice::from_ref(&photo));
    assert!(matches!(state.backdrop(), Some(Backdrop::Image(_))));
    let state = loaded(&[photo, stored("user-d", "Dusk", false, false, GRADIENT_JSON)]);
    assert!(matches!(state.backdrop(), Some(Backdrop::Image(_))));
}
