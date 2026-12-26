use super::*;

#[test]
fn logout_forgets_the_staged_image_and_its_files() {
    let mut state = loaded(&[with_background(user(true), "/data/photo.jpg")]);
    assert_eq!(state.images.len(), 1);
    started(&mut state);
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    assert!(state.staged.is_some());
    state.reset();
    assert!(state.staged.is_none());
    assert!(state.images.is_empty());
    assert!(!state.image_busy());
}

#[test]
fn logout_forgets_the_list_and_stops_applying() {
    let mut state = loaded(&[user(true)]);
    assert!(state.is_applying());
    state.reset();
    assert!(!state.is_applying());
    assert!(state.themes.is_none());
}
