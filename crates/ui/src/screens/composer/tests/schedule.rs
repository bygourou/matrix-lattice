use super::*;

/// The composer open on the room with `text` typed.
fn typed(text: &str) -> State {
    let mut state = open();
    type_text(&mut state, text);
    state
}

#[test]
fn schedule_menu_entry_asks_for_the_typed_text_in_the_room() {
    let mut state = typed("lunch at noon?");
    let _ = state.update(Message::ToggleScheduleMenu);
    let _ = state.update(Message::ScheduleMessage);

    let intents = state.take_intents();

    assert!(matches!(
        intents.as_slice(),
        [Intent::Schedule { room: sent_room, body, .. }]
            if *sent_room == room() && body == "lunch at noon?"
    ));
}

#[test]
fn picking_the_entry_closes_the_menu() {
    let mut state = typed("later");
    let _ = state.update(Message::ToggleScheduleMenu);
    assert!(state.schedule_open);

    let _ = state.update(Message::ScheduleMessage);

    assert!(!state.schedule_open);
}

#[test]
fn schedule_menu_does_not_open_in_a_thread() {
    let mut state = typed("in a thread");
    state.set_thread(Some(room()), Some(EventId::from("$root:example.org")));

    let _ = state.update(Message::ToggleScheduleMenu);

    assert!(!state.schedule_open);
}

#[test]
fn nothing_is_scheduled_from_a_blank_composer() {
    let mut state = open();
    let _ = state.update(Message::ToggleScheduleMenu);
    let _ = state.update(Message::ScheduleMessage);

    assert!(
        state
            .take_intents()
            .iter()
            .all(|intent| !matches!(intent, Intent::Schedule { .. }))
    );
}

#[test]
fn banner_asks_for_the_room_scheduled_messages() {
    let mut state = open();
    state.set_scheduled(2);

    let _ = state.update(Message::OpenScheduled);

    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::OpenScheduled(sent_room)] if *sent_room == room()
    ));
}
