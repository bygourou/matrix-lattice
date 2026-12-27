//! The reply or the edit a room tab keeps.

use super::*;

fn other() -> RoomId {
    RoomId::from("!other:example.org")
}

#[test]
fn a_new_message_is_only_a_draft() {
    let mut state = open();
    type_text(&mut state, "hello");
    assert!(state.park().is_none());
}

#[test]
fn an_edit_comes_back_with_its_text() {
    let mut state = open();
    let _ = state.edit(&event("$mine", "@em:example.org", "before", true));
    type_text(&mut state, " and after");
    let text = state.text();
    let parked = state.park().expect("an edit is kept");
    state.set_room(Some(other()));
    assert_eq!(state.text(), "");
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    state.unpark(parked);
    assert_eq!(state.text(), text);
    assert!(matches!(state.mode, Mode::Edit { .. }));
    // The draft of a new message in the room does not take its place.
    let draft = Some(new_message("draft"));
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), text);
}

#[test]
fn a_reply_comes_back_with_its_draft() {
    let mut state = open();
    let _ = state.reply_to(&event("$one", "@ann:example.org", "question", false));
    type_text(&mut state, "answer");
    let mode = state.mode.clone();
    let parked = state.park().expect("a reply is kept");
    state.set_room(Some(other()));
    let draft = saved_draft(&mut state);
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    state.unpark(parked);
    // Left again before the draft came: it is still kept.
    let parked = state.park().expect("still kept");
    state.unpark(parked);
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.mode, mode);
    assert_eq!(state.text(), "answer");
    assert_eq!(
        state.take_pending_reply(),
        None,
        "its message may not be loaded"
    );
}
