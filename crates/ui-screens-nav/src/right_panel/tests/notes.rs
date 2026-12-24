use core_api::extras::{NoteText, USER_NOTE_MAX_CHARS, UserNote};

use super::*;

fn noted_panel() -> State {
    let mut state = panel(sample());
    state.set_user_notes_on(true);
    state.on_event(&Event::Extras(ExtrasEvt::UserNotes {
        request: None,
        notes: vec![UserNote {
            user: UserId::from("@carol:lattice.test"),
            note: NoteText("Met at the conference".to_owned()),
        }],
    }));
    state
}

#[test]
fn opening_a_member_loads_their_note() {
    let mut state = noted_panel();
    assert!(state.shows_note_icon(&UserId::from("@carol:lattice.test")));
    assert!(!state.shows_note_icon(&UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));
    assert_eq!(state.note_draft.text(), "Met at the conference");
}

#[test]
fn note_edit_is_saved_after_the_debounce() {
    let mut state = noted_panel();
    let carol = UserId::from("@carol:lattice.test");
    let _ = state.update(Message::OpenMember(carol.clone()));
    let _ = state.take_outbox();
    let _ = state.update(Message::NoteEdit(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Insert('!'),
    )));
    assert!(state.note_dirty);
    state.note_due = Some(Instant::now() - Duration::from_millis(1));
    let _ = state.update(Message::NoteTick);
    match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetUserNote { user, note, .. })] => {
            assert_eq!(user, &carol);
            assert!(note.0.contains('!'));
        }
        other => panic!("expected SetUserNote, got {other:?}"),
    }
}

#[test]
fn too_long_note_is_not_sent() {
    let mut state = noted_panel();
    let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));
    let _ = state.take_outbox();
    let long = "x".repeat(USER_NOTE_MAX_CHARS + 1);
    state.note_draft = iced::widget::text_editor::Content::with_text(&long);
    let _ = state.update(Message::NoteEdit(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Insert('y'),
    )));
    state.note_due = Some(Instant::now() - Duration::from_millis(1));
    let _ = state.update(Message::NoteTick);
    assert!(state.note_too_long);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn leaving_the_member_flushes_a_pending_note() {
    let mut state = noted_panel();
    let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));
    let _ = state.take_outbox();
    let _ = state.update(Message::NoteEdit(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Insert('!'),
    )));
    let _ = state.update(Message::Back);
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Extras(ExtrasCmd::SetUserNote { .. })]
    ));
}

#[test]
fn reset_for_account_flushes_the_pending_note() {
    let mut state = noted_panel();
    let carol = UserId::from("@carol:lattice.test");
    let _ = state.update(Message::OpenMember(carol.clone()));
    let _ = state.take_outbox();
    let _ = state.update(Message::NoteEdit(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Insert('!'),
    )));
    let commands = state.reset_for_account();
    match commands.as_slice() {
        [Command::Extras(ExtrasCmd::SetUserNote { user, .. })] => assert_eq!(user, &carol),
        other => panic!("expected SetUserNote on reset, got {other:?}"),
    }
    assert!(state.note_user.is_none());
    assert!(state.note_draft.text().is_empty());
}

#[test]
fn flush_pending_note_returns_the_command_for_app_exit() {
    let mut state = noted_panel();
    let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));
    let _ = state.take_outbox();
    let _ = state.update(Message::NoteEdit(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Insert('!'),
    )));
    let commands = state.flush_pending_note();
    assert!(matches!(
        commands.as_slice(),
        [Command::Extras(ExtrasCmd::SetUserNote { .. })]
    ));
}

#[test]
fn too_large_note_error_is_flagged() {
    let mut state = noted_panel();
    let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));
    let _ = state.take_outbox();
    let _ = state.update(Message::NoteEdit(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Insert('!'),
    )));
    state.note_due = Some(Instant::now() - Duration::from_millis(1));
    let _ = state.update(Message::NoteTick);
    let request = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetUserNote { request, .. })] => *request,
        other => panic!("expected SetUserNote, got {other:?}"),
    };
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: ErrorKind::Other(USER_NOTES_TOO_LARGE.to_owned()),
    });
    assert!(state.note_error);
    assert!(state.note_error_too_large);
    assert!(state.note_dirty);
}
