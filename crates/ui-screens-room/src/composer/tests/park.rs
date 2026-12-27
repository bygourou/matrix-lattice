//! The reply or the edit a room tab keeps.

use super::*;

fn other() -> RoomId {
    RoomId::from("!other:example.org")
}

#[test]
fn a_new_message_is_only_a_draft() {
    let mut state = open();
    type_text(&mut state, "hello");
    assert!(state.park(usize::MAX).is_none());
}

#[test]
fn an_edit_comes_back_with_its_text() {
    let mut state = open();
    let _ = state.edit(&event("$mine", "@em:example.org", "before", true));
    type_text(&mut state, " and after");
    let text = state.text();
    let parked = state.park(usize::MAX).expect("an edit is kept");
    state.set_room(Some(other()));
    assert_eq!(state.text(), "");
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.unpark(parked);
    assert_eq!(state.text(), text);
    assert!(matches!(state.mode, Mode::Edit { .. }));
    // The draft of a new message in the room does not take its place.
    let draft = Some(new_message("draft"));
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), text);
    // It comes once the edit is over.
    let _ = state.update(Message::CancelMode);
    let request = load_request(&mut state);
    let draft = Some(new_message("draft"));
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), "draft");
}

#[test]
fn the_files_of_an_edit_come_back_with_it() {
    let mut state = open();
    let _ = state.edit(&event("$mine", "@em:example.org", "before", true));
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1, 2]));
    let parked = state.park(usize::MAX).expect("an edit is kept");
    state.set_room(Some(other()));
    state.set_room(Some(room()));
    let _ = state.unpark(parked);
    assert_eq!(state.editor.attachments().len(), 1);
    // The edit cancelled, the draft joins the file.
    let _ = state.update(Message::CancelMode);
    let request = load_request(&mut state);
    let draft = Some(new_message("draft"));
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), "draft");
    assert_eq!(state.editor.attachments().len(), 1);
}

#[test]
fn a_reply_comes_back_with_its_draft() {
    let mut state = open();
    let _ = state.reply_to(&event("$one", "@ann:example.org", "question", false));
    type_text(&mut state, "answer");
    let mode = state.mode.clone();
    let parked = state.park(usize::MAX).expect("a reply is kept");
    state.set_room(Some(other()));
    let draft = saved_draft(&mut state);
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.unpark(parked);
    // Left again before the draft came: it is still kept.
    let parked = state.park(usize::MAX).expect("still kept");
    let _ = state.unpark(parked);
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.mode, mode);
    assert_eq!(state.text(), "answer");
    assert_eq!(
        state.take_pending_reply(),
        None,
        "its message may not be loaded"
    );
}

#[test]
fn the_files_come_back_once_with_the_text() {
    let mut state = open();
    type_text(&mut state, "see");
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1, 2]));
    let parked = state.park(2).expect("files are kept");
    assert_eq!(parked.bytes(), 2);
    state.set_room(Some(other()));
    let draft = saved_draft(&mut state);
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.unpark(parked);
    assert_eq!(state.editor.attachments().len(), 1, "before the draft");
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), "see");
    assert_eq!(state.editor.attachments().len(), 1, "the draft adds none");
}

#[test]
fn files_over_the_limit_are_left_to_the_draft() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1, 2]));
    assert!(state.park(1).is_none());
    state.set_room(Some(other()));
    let draft = saved_draft(&mut state).expect("a draft");
    assert_eq!(draft.attachments.len(), 1);
}

#[test]
fn a_draft_that_comes_after_the_send_does_not_come_back() {
    let mut state = open();
    let _ = state.reply_to(&event("$one", "@ann:example.org", "question", false));
    type_text(&mut state, "answer");
    let _ = state.add_attachment(Attachment::new("a.txt", "text/plain", vec![1, 2]));
    let parked = state.park(usize::MAX).expect("kept");
    state.set_room(Some(other()));
    let draft = saved_draft(&mut state);
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.unpark(parked);
    send(&mut state);
    let _ = state.take_outbox();
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), "");
    assert_eq!(state.mode, Mode::Normal);
    assert_eq!(state.take_pending_reply(), None);
    assert!(state.editor.attachments().is_empty());
    assert!(!state.text_edited);
    assert!(drafts(&mut state).is_empty(), "nothing is saved again");
}

#[test]
fn a_draft_that_comes_after_a_quote_does_not_replace_it() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.quote("> a\n\n");
    let draft = Some(new_message("stored"));
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), "> a\n\n");
    assert_eq!(state.draft_request, None);
}

#[test]
fn files_too_big_for_the_draft_left_before_it_loads_are_told() {
    const BIG: usize = 21 * 1024 * 1024;
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("a.bin", "text/plain", vec![0; BIG]));
    let parked = state.park(usize::MAX).expect("files are kept");
    state.set_room(Some(other()));
    assert_eq!(
        too_big_notices(&state.take_intents()),
        0,
        "the tab has them"
    );
    state.set_room(Some(room()));
    let _ = state.unpark(parked);
    let _ = state.take_outbox();
    state.set_room(Some(other()));
    assert_eq!(too_big_notices(&state.take_intents()), 1);
    assert!(
        matches!(
            drafts(&mut state).as_slice(),
            [TimelineCmd::LoadDraft { .. }]
        ),
        "the stored text stays"
    );
}

fn not_kept(state: &mut State) -> usize {
    let notice = t!("w11-composer-not-kept");
    state
        .take_intents()
        .iter()
        .filter(|intent| matches!(intent, Intent::Notify(text) if *text == notice))
        .count()
}

#[test]
fn an_edit_left_for_good_is_told_when_it_was_changed() {
    let mut state = open();
    let mine = event("$mine", "@em:example.org", "before", true);
    let _ = state.edit(&mine);
    assert!(!state.park(usize::MAX).expect("kept").loses_work());
    state.leaves_parked = false;
    state.set_room(Some(other()));
    assert_eq!(not_kept(&mut state), 0, "nothing was changed");

    let _ = state.edit(&mine);
    type_text(&mut state, "!");
    state.set_room(Some(room()));
    assert_eq!(not_kept(&mut state), 1);

    let _ = state.edit(&mine);
    type_text(&mut state, "!");
    assert!(state.park(usize::MAX).expect("kept").loses_work());
    state.set_room(Some(other()));
    assert_eq!(not_kept(&mut state), 0, "the tab has it");
}
