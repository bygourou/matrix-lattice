use super::*;

#[test]
fn a_picked_image_is_added_then_its_background_is_set() {
    let mut state = loaded(&[]);
    state.update(Message::BlurToggle(true));
    state.update(Message::PickImage);
    assert_eq!(
        state.take_intents(),
        vec![Intent::PickThemeImage { blurred: true }]
    );
    state.update(Message::ImageStarted);
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    let add = request_of(&last_command(&mut state));
    let added = stored("user-new", "Red", false, false, "{}");
    state.on_list(Some(add), std::slice::from_ref(&added));
    match last_command(&mut state) {
        ExtrasCmd::SetThemeBackground { id, image, .. } => {
            assert_eq!(id, "user-new");
            assert!(image.is_some());
        }
        other => panic!("a background was expected: {other:?}"),
    }
}

#[test]
fn a_failed_image_says_why_and_adds_nothing() {
    let mut state = loaded(&[]);
    started(&mut state);
    state.update(Message::ImagePrepared(Err(PrepareError::TooLarge)));
    assert_eq!(state.import.note, Some(ImportNote::ImageTooLarge));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn only_one_image_is_taken_at_a_time() {
    let mut state = loaded(&[]);
    state.update(Message::PickImage);
    assert_eq!(
        state.take_intents(),
        vec![Intent::PickThemeImage { blurred: false }]
    );
    state.update(Message::PickImage);
    assert!(state.take_intents().is_empty(), "a second pick is ignored");
    state.update(Message::ImageStarted);
    assert_eq!(state.image, ImageState::Preparing);
    state.update(Message::PickImage);
    assert!(state.take_intents().is_empty(), "a pick while preparing");
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    assert_eq!(state.image, ImageState::Idle);
    // The theme is being added: the import stays busy until it is saved.
    state.update(Message::PickImage);
    assert!(state.take_intents().is_empty(), "a pick while adding");
    assert!(state.image_busy());
}

#[test]
fn a_result_after_logout_is_dropped() {
    let mut state = loaded(&[]);
    started(&mut state);
    state.reset();
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    assert!(state.take_outbox().is_empty());
    assert!(state.staged.is_none());
    assert_eq!(state.import.note, None);
}

#[test]
fn a_result_without_a_started_image_is_dropped() {
    let mut state = loaded(&[]);
    state.update(Message::ImagePrepared(Err(PrepareError::Decode)));
    assert_eq!(state.import.note, None);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn a_result_while_picking_is_taken_when_its_start_was_lost() {
    let mut state = loaded(&[]);
    state.update(Message::PickImage);
    state.take_intents();
    // The ImageStarted message was lost: the prepared image is still added.
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    assert_eq!(state.image, ImageState::Idle);
    assert!(state.staged.is_some());
    assert!(matches!(
        last_command(&mut state),
        ExtrasCmd::AddTheme { .. }
    ));
}

#[test]
fn a_cancelled_dialog_frees_the_import() {
    let mut state = loaded(&[]);
    state.update(Message::PickImage);
    state.take_intents();
    state.update(Message::ImageCancelled);
    assert!(!state.image_busy());
    assert_eq!(state.import.note, Some(ImportNote::ImageCancelled));
    state.update(Message::PickImage);
    assert_eq!(
        state.take_intents(),
        vec![Intent::PickThemeImage { blurred: false }]
    );
}

#[test]
fn a_failed_add_clears_the_staged_background() {
    let mut state = loaded(&[]);
    started(&mut state);
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    let add = request_of(&last_command(&mut state));
    state.on_error(add, &ErrorKind::Other(String::new()));
    assert!(state.staged.is_none());
    assert!(!state.image_busy());
    assert!(state.background.is_none());
    assert_eq!(state.import.note, Some(ImportNote::ImageAddFailed));
}

#[test]
fn a_prepared_image_is_saved_then_the_import_is_idle() {
    let mut state = loaded(&[]);
    started(&mut state);
    state.update(Message::ImagePrepared(Ok(Box::new(prepared()))));
    assert!(state.image_busy());
    let add = request_of(&last_command(&mut state));
    let added = stored("user-new", "Red", false, false, "{}");
    state.on_list(Some(add), std::slice::from_ref(&added));
    assert!(state.image_busy(), "the background is still being saved");
    let background = request_of(&last_command(&mut state));
    let with_image = with_background(added, "/data/red.jpg");
    state.on_list(Some(background), std::slice::from_ref(&with_image));
    assert!(!state.image_busy());
    assert_eq!(state.import.note, None);
    assert_eq!(state.themes.as_ref().map(Vec::len), Some(1));
    // The button is enabled again: another image can be taken.
    state.update(Message::PickImage);
    assert!(
        state
            .take_intents()
            .contains(&Intent::PickThemeImage { blurred: false })
    );
}
