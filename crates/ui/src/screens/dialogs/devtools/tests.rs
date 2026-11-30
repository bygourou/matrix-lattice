use lattice_core::api::{Area, ErrorKind, Event, RoomId};
use serde_json::{Value, json};

use super::*;

const ROOM: &str = "!dev:lattice.test";

/// The dialog open on the dev room.
fn opened() -> State {
    let mut state = State::default();
    state.open(RoomId::from(ROOM), "Dev room".to_owned());
    state
}

/// A state event of `event_type` and `state_key`, with the content `{"name": "Design"}`.
fn state_event(event_type: &str, state_key: &str) -> StateEventSource {
    let json = json!({
        "type": event_type,
        "state_key": state_key,
        "content": {"name": "Design"},
    });
    StateEventSource {
        event_type: event_type.to_owned(),
        state_key: state_key.to_owned(),
        json: json.to_string(),
    }
}

/// The request of a command the dialog queues.
fn request_of(command: &Command) -> RequestId {
    match command {
        Command::Rooms(
            RoomsCmd::GetRoomState { request, .. }
            | RoomsCmd::SendCustomEvent { request, .. }
            | RoomsCmd::GetAccountData { request, .. }
            | RoomsCmd::GetAccountDataEntry { request, .. }
            | RoomsCmd::SetAccountData { request, .. },
        ) => *request,
        other => panic!("unexpected command {other:?}"),
    }
}

/// The request of the single command in `state`'s outbox.
fn asked(state: &mut State) -> RequestId {
    let commands = state.take_outbox();
    match commands.as_slice() {
        [command] => request_of(command),
        _ => panic!("one command expected: {commands:?}"),
    }
}

/// The room state answer with `events`, to the request `request`.
fn room_state(request: RequestId, events: Vec<StateEventSource>) -> Event {
    Event::Rooms(RoomsEvt::RoomState {
        request,
        room: RoomId::from(ROOM),
        events,
    })
}

#[test]
fn state_answer_groups_types() {
    let mut state = opened();
    state.update(Message::ExploreRoomState);
    let request = asked(&mut state);
    state.on_event(&room_state(
        request,
        vec![
            state_event("m.room.name", ""),
            state_event("m.room.member", "@a:lattice.test"),
            state_event("m.room.member", "@b:lattice.test"),
        ],
    ));

    let Screen::RoomState(Load::Ready(room)) = &state.screen else {
        panic!("the types are listed: {:?}", state.screen);
    };
    assert_eq!(
        room.types,
        vec![
            ("m.room.member".to_owned(), 2),
            ("m.room.name".to_owned(), 1)
        ]
    );
    assert_eq!(room.events.len(), 3);
}

#[test]
fn single_key_type_opens_event() {
    let mut state = opened();
    state.update(Message::ExploreRoomState);
    let request = asked(&mut state);
    state.on_event(&room_state(request, vec![state_event("m.room.name", "")]));

    state.update(Message::PickType("m.room.name".to_owned()));

    let Screen::Json { origin, json } = &state.screen else {
        panic!("the event is shown: {:?}", state.screen);
    };
    assert_eq!(
        origin,
        &Origin::State {
            event_type: "m.room.name".to_owned(),
            state_key: String::new(),
        }
    );
    assert!(json.contains("m.room.name"), "{json}");
}

#[test]
fn late_answer_is_ignored() {
    let mut state = opened();
    state.update(Message::ExploreRoomState);
    let request = asked(&mut state);
    state.update(Message::Back);

    state.on_event(&room_state(request, vec![state_event("m.room.name", "")]));

    assert!(matches!(state.screen, Screen::Home), "{:?}", state.screen);
    assert!(state.is_open());
}

#[test]
fn edit_prefills_send_form() {
    let mut state = opened();
    state.update(Message::ExploreRoomState);
    let request = asked(&mut state);
    state.on_event(&room_state(
        request,
        vec![state_event("m.room.member", "@alice:lattice.test")],
    ));
    state.update(Message::PickType("m.room.member".to_owned()));

    state.update(Message::EditJson);

    let Screen::Form(form) = &state.screen else {
        panic!("the form is shown: {:?}", state.screen);
    };
    assert_eq!(form.target, Target::State);
    assert_eq!(form.event_type, "m.room.member");
    assert_eq!(form.state_key, "@alice:lattice.test");
    let content: Value = serde_json::from_str(&form.content.text()).expect("JSON content");
    assert_eq!(content, json!({"name": "Design"}));
}

#[test]
fn send_error_keeps_form() {
    let mut state = opened();
    state.update(Message::OpenTimelineForm);
    state.update(Message::FormTypeChanged("m.test".to_owned()));
    state.update(Message::Send);
    let request = asked(&mut state);

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Other("bad content".to_owned()),
    });

    let Screen::Form(form) = &state.screen else {
        panic!("the form is kept: {:?}", state.screen);
    };
    assert_eq!(form.event_type, "m.test");
    assert_eq!(
        form.phase,
        Phase::Failed(ErrorKind::Other("bad content".to_owned()))
    );
}

#[test]
fn lookup_absent_shows_message() {
    let mut state = opened();
    state.update(Message::ExploreAccountData(Scope::Room));
    let request = asked(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::AccountData {
        request,
        room: Some(RoomId::from(ROOM)),
        entries: Vec::new(),
    }));
    state.update(Message::LookupTypeChanged("m.fully_read".to_owned()));
    state.update(Message::LookUp);
    let request = asked(&mut state);

    state.on_event(&Event::Rooms(RoomsEvt::AccountDataEntry {
        request,
        room: Some(RoomId::from(ROOM)),
        event_type: "m.fully_read".to_owned(),
        json: None,
    }));

    let Screen::AccountData { lookup, .. } = &state.screen else {
        panic!("the list stays: {:?}", state.screen);
    };
    assert_eq!(lookup, &Lookup::Absent);
}

/// A key press of Escape, as the window reports it.
fn escape_press() -> iced::Event {
    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(Named::Escape),
        modified_key: Key::Named(Named::Escape),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

#[test]
fn stale_answer_for_other_request_ignored() {
    let mut state = opened();
    state.update(Message::ExploreRoomState);
    let stale = asked(&mut state);
    state.update(Message::Back);
    state.update(Message::ExploreRoomState);
    let current = asked(&mut state);

    state.on_event(&room_state(stale, vec![state_event("m.room.name", "")]));
    assert!(
        matches!(state.screen, Screen::RoomState(Load::Loading)),
        "{:?}",
        state.screen
    );

    state.on_event(&room_state(current, vec![state_event("m.room.name", "")]));
    assert!(
        matches!(state.screen, Screen::RoomState(Load::Ready(_))),
        "{:?}",
        state.screen
    );
}

#[test]
fn error_for_other_request_ignored() {
    let mut state = opened();
    state.update(Message::ExploreRoomState);
    let request = asked(&mut state);

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(RequestId::next()),
        kind: ErrorKind::Network,
    });
    assert!(
        matches!(state.screen, Screen::RoomState(Load::Loading)),
        "{:?}",
        state.screen
    );

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(
        matches!(
            state.screen,
            Screen::RoomState(Load::Failed(ErrorKind::Network))
        ),
        "{:?}",
        state.screen
    );
}

#[test]
fn send_success_shows_event_id() {
    let mut state = opened();
    state.update(Message::OpenTimelineForm);
    state.update(Message::FormTypeChanged("m.test".to_owned()));
    state.update(Message::Send);
    let request = asked(&mut state);
    let event_id = EventId::from("$sent:lattice.test");

    state.on_event(&Event::Rooms(RoomsEvt::CustomEventSent {
        request,
        event_id: event_id.clone(),
    }));

    let Screen::Form(form) = &state.screen else {
        panic!("the form is kept: {:?}", state.screen);
    };
    assert_eq!(form.phase, Phase::Sent(Sent::Event(event_id)));
}

#[test]
fn account_save_shows_saved() {
    let mut state = opened();
    state.update(Message::OpenAccountForm(Scope::Global));
    state.update(Message::FormTypeChanged("m.test".to_owned()));
    state.update(Message::Send);
    let request = asked(&mut state);

    state.on_event(&Event::Rooms(RoomsEvt::AccountDataSet { request }));

    let Screen::Form(form) = &state.screen else {
        panic!("the form is kept: {:?}", state.screen);
    };
    assert_eq!(form.phase, Phase::Sent(Sent::Saved));
}

#[test]
fn send_failed_shows_error() {
    let mut state = opened();
    state.update(Message::OpenTimelineForm);
    state.update(Message::FormTypeChanged("m.test".to_owned()));
    state.update(Message::Send);
    let _ = asked(&mut state);

    state.send_failed();

    let Screen::Form(form) = &state.screen else {
        panic!("the form is kept: {:?}", state.screen);
    };
    assert_eq!(form.phase, Phase::Failed(ErrorKind::Network));
}

#[test]
fn edit_after_refused_send_resets_phase() {
    let mut state = opened();
    state.update(Message::OpenTimelineForm);
    state.update(Message::FormTypeChanged("m.test".to_owned()));
    state.update(Message::Send);
    let request = asked(&mut state);
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    state.update(Message::FormTypeChanged("m.other".to_owned()));

    let Screen::Form(form) = &state.screen else {
        panic!("the form is kept: {:?}", state.screen);
    };
    assert_eq!(form.phase, Phase::Idle);
    assert_eq!(form.event_type, "m.other");
}

#[test]
fn back_walk_reaches_home() {
    let mut state = opened();
    state.update(Message::ExploreRoomState);
    let request = asked(&mut state);
    state.on_event(&room_state(
        request,
        vec![
            state_event("m.room.member", "@a:lattice.test"),
            state_event("m.room.member", "@b:lattice.test"),
        ],
    ));
    state.update(Message::PickType("m.room.member".to_owned()));
    state.update(Message::PickKey("@a:lattice.test".to_owned()));
    assert!(
        matches!(state.screen, Screen::Json { .. }),
        "{:?}",
        state.screen
    );

    state.update(Message::Back);
    assert!(
        matches!(state.screen, Screen::StateKeys { .. }),
        "{:?}",
        state.screen
    );
    state.update(Message::Back);
    assert!(
        matches!(state.screen, Screen::RoomState(Load::Ready(_))),
        "{:?}",
        state.screen
    );
    state.update(Message::Back);
    assert!(matches!(state.screen, Screen::Home), "{:?}", state.screen);
    assert!(state.is_open());

    state.update(Message::Back);
    assert!(!state.is_open());
    assert_eq!(state.take_outcome(), Some(Outcome::Closed));
}

#[test]
fn back_while_loading_does_not_stick() {
    let mut state = opened();
    state.update(Message::ExploreRoomState);
    let first = asked(&mut state);

    // Navigation waits for the answer: the form is not opened over the loading level.
    state.update(Message::OpenAccountForm(Scope::Global));
    assert!(state.take_outbox().is_empty());
    assert!(
        matches!(state.screen, Screen::RoomState(Load::Loading)),
        "{:?}",
        state.screen
    );

    state.update(Message::Back);
    assert!(matches!(state.screen, Screen::Home), "{:?}", state.screen);

    // The late answer is ignored, and a new request is answered as usual.
    state.update(Message::ExploreRoomState);
    let second = asked(&mut state);
    state.on_event(&room_state(first, vec![state_event("m.room.name", "")]));
    assert!(
        matches!(state.screen, Screen::RoomState(Load::Loading)),
        "{:?}",
        state.screen
    );
    state.on_event(&room_state(second, vec![state_event("m.room.name", "")]));
    assert!(
        matches!(state.screen, Screen::RoomState(Load::Ready(_))),
        "{:?}",
        state.screen
    );
}

#[test]
fn escape_in_captured_field_does_nothing() {
    let window = iced::window::Id::unique();

    assert!(
        key_message(escape_press(), iced::event::Status::Captured, window).is_none(),
        "a captured Escape is left to the widget"
    );
    assert!(matches!(
        key_message(escape_press(), iced::event::Status::Ignored, window),
        Some(Message::Back)
    ));
}
