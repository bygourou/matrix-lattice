use lattice_core::api::timeline::LiveLocationError;
use lattice_core::api::{Area, ErrorKind};

use super::*;

fn room() -> RoomId {
    RoomId::from("!room:example.org")
}

fn open() -> State {
    let mut state = State::default();
    state.open(room(), None);
    state
}

/// The position the host gives in the tests.
fn here() -> GeoPosition {
    GeoPosition {
        latitude: 48.8566,
        longitude: 2.3522,
        accuracy_m: Some(12.0),
    }
}

/// The send command of the outbox: its request, coordinates and description.
fn send_of(state: &mut State) -> (RequestId, f64, f64, Option<String>) {
    let commands = state.take_outbox();
    assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
    match &commands[0] {
        Command::Timeline(TimelineCmd::SendLocation {
            request,
            latitude,
            longitude,
            description,
            ..
        }) => (*request, *latitude, *longitude, description.clone()),
        other => panic!("unexpected command {other:?}"),
    }
}

/// The live share command of the outbox: its request and duration.
fn live_of(state: &mut State) -> (RequestId, u64) {
    let commands = state.take_outbox();
    match &commands[..] {
        [
            Command::Timeline(TimelineCmd::StartLiveLocation {
                request,
                duration_ms,
                ..
            }),
        ] => (*request, *duration_ms),
        other => panic!("unexpected commands {other:?}"),
    }
}

fn fill(state: &mut State, place: &str, description: &str) {
    state.update(Message::PlaceChanged(place.to_owned()));
    state.update(Message::DescriptionChanged(description.to_owned()));
}

/// Chooses the own way, then answers the position ask with `answer`.
fn locate(state: &mut State, answer: Result<GeoPosition, PositionError>) {
    state.update(Message::ChoiceSelected(Choice::Own));
    let ask = state.take_position_request().expect("a position is asked");
    state.on_position(ask, answer);
}

/// Chooses the live way, then answers the position ask with `answer`.
fn locate_live(state: &mut State, answer: Result<GeoPosition, PositionError>) {
    state.update(Message::ChoiceSelected(Choice::Live));
    let ask = state.take_position_request().expect("a position is asked");
    state.on_position(ask, answer);
}

/// The core confirms (or refuses) the live share `request`.
fn live_answer(state: &mut State, request: RequestId, result: Result<(), LiveLocationError>) {
    state.on_event(&Event::Timeline(TimelineEvt::LiveLocationAnswer {
        request,
        result,
    }));
}

#[test]
fn place_reads_lat_lon_and_geo_uri() {
    let paris = Some(Coordinates {
        latitude: 48.8566,
        longitude: 2.3522,
    });
    assert_eq!(parse_place("48.8566, 2.3522"), paris);
    assert_eq!(parse_place("  48.8566,2.3522 "), paris);
    assert_eq!(parse_place("geo:48.8566,2.3522"), paris);
    assert_eq!(parse_place("GEO:48.8566,2.3522;u=20"), paris);
}

#[test]
fn place_reads_openstreetmap_links() {
    let paris = Some(Coordinates {
        latitude: 48.8566,
        longitude: 2.3522,
    });
    assert_eq!(
        parse_place(
            "https://www.openstreetmap.org/?mlat=48.8566&mlon=2.3522#map=17/48.8566/2.3522"
        ),
        paris
    );
    assert_eq!(
        parse_place("https://www.openstreetmap.org/#map=17/48.8566/2.3522"),
        paris
    );
}

fn with_map() -> State {
    let mut state = State::default();
    state.set_map_tiles(Some(MapTiles {
        url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
        attribution: "© Example".to_owned(),
    }));
    state.open(room(), None);
    state
}

/// The tile fetches in `commands`.
fn tile_fetches(commands: &[Command]) -> usize {
    commands
        .iter()
        .filter(|command| matches!(command, Command::Media(_)))
        .count()
}

/// A click on the map at `point`.
fn click_map(state: &mut State, point: iced::Point) {
    use location_picker::Msg;
    state.update(Message::Map(Msg::Moved(point)));
    state.update(Message::Map(Msg::Pressed));
    state.update(Message::Map(Msg::Released));
}

#[test]
fn map_dialog_asks_its_tiles_on_open() {
    let mut state = with_map();
    assert!(tile_fetches(&state.take_outbox()) > 0);
}

#[test]
fn no_map_without_a_tile_server_and_no_tile_request() {
    let mut state = open();
    assert!(state.take_outbox().is_empty());
    state.update(Message::Map(location_picker::Msg::Zoom(1)));
    state.update(Message::PlaceChanged("48.8566, 2.3522".to_owned()));
    assert!(state.take_outbox().is_empty());
    assert!(state.picker.view(None).is_none());
}

#[test]
fn click_on_the_map_fills_the_place_and_sends_it_at_full_precision() {
    let mut state = with_map();
    state.take_outbox();
    click_map(&mut state, iced::Point::new(100.3, 77.7));
    let (latitude, longitude) = {
        let place = parse_place(&state.place).expect("the click is a place");
        (place.latitude, place.longitude)
    };
    assert!(state.place.split(',').all(|part| part.trim().len() > 8));
    state.update(Message::Send);
    let commands = state.take_outbox();
    let sent = commands
        .iter()
        .find_map(|command| match command {
            Command::Timeline(TimelineCmd::SendLocation {
                latitude,
                longitude,
                ..
            }) => Some((*latitude, *longitude)),
            _ => None,
        })
        .expect("a location is sent");
    assert_eq!(sent, (latitude, longitude), "the click is not rounded");
}

#[test]
fn second_click_moves_the_pin() {
    let mut state = with_map();
    click_map(&mut state, iced::Point::new(50.0, 50.0));
    let first = state.place.clone();
    click_map(&mut state, iced::Point::new(200.0, 150.0));
    assert_ne!(state.place, first);
}

#[test]
fn dragging_the_map_does_not_drop_the_pin() {
    use location_picker::Msg;
    let mut state = with_map();
    state.update(Message::Map(Msg::Moved(iced::Point::new(100.0, 100.0))));
    state.update(Message::Map(Msg::Pressed));
    state.update(Message::Map(Msg::Moved(iced::Point::new(160.0, 130.0))));
    state.update(Message::Map(Msg::Released));
    assert!(state.place.is_empty());
}

#[test]
fn typed_place_moves_the_map_and_asks_the_tiles_there() {
    let mut state = with_map();
    state.take_outbox();
    state.update(Message::PlaceChanged("48.8566, 2.3522".to_owned()));
    assert!(tile_fetches(&state.take_outbox()) > 0);
}

#[test]
fn click_is_ignored_while_the_send_is_awaited() {
    let mut state = with_map();
    state.update(Message::PlaceChanged("1, 2".to_owned()));
    state.update(Message::Send);
    click_map(&mut state, iced::Point::new(10.0, 10.0));
    assert_eq!(state.place, "1, 2");
}

#[test]
fn place_reads_google_maps_links() {
    let paris = Some(Coordinates {
        latitude: 48.8566,
        longitude: 2.3522,
    });
    assert_eq!(
        parse_place("https://www.google.com/maps/@48.8566,2.3522,15z"),
        paris
    );
    assert_eq!(
        parse_place("https://maps.google.com/?q=48.8566,2.3522"),
        paris
    );
}

#[test]
fn place_refuses_what_is_not_a_place() {
    for input in [
        "",
        "Paris",
        "48.8566",
        "91, 0",
        "0, 181",
        "a, b",
        "https://example.org/?q=48.8566,2.3522",
        "https://www.google.com/maps/search/cafe",
        "https://www.openstreetmap.org/#map=17/x/y",
    ] {
        assert_eq!(parse_place(input), None, "{input}");
    }
}

#[test]
fn share_queues_the_place_with_its_description() {
    let mut state = open();
    fill(&mut state, "48.8566, 2.3522", "  Cafe  ");
    state.update(Message::Send);
    let (_, latitude, longitude, description) = send_of(&mut state);
    assert_eq!((latitude, longitude), (48.8566, 2.3522));
    assert_eq!(description, Some("Cafe".to_owned()));
}

#[test]
fn blank_description_is_sent_as_none() {
    let mut state = open();
    fill(&mut state, "geo:-33.5,151.25", "   ");
    state.update(Message::Send);
    let (_, _, _, description) = send_of(&mut state);
    assert_eq!(description, None);
}

#[test]
fn share_in_a_thread_sends_the_thread() {
    let mut state = State::default();
    state.open(room(), Some(EventId::from("$root")));
    fill(&mut state, "1, 2", "");
    state.update(Message::Send);
    let commands = state.take_outbox();
    match &commands[..] {
        [Command::Timeline(TimelineCmd::SendLocation { thread, .. })] => {
            assert_eq!(thread, &Some(EventId::from("$root")));
        }
        other => panic!("unexpected commands {other:?}"),
    }
}

#[test]
fn unreadable_place_is_refused_until_edited() {
    let mut state = open();
    fill(&mut state, "Paris", "");
    state.update(Message::Send);
    assert!(state.take_outbox().is_empty());
    assert!(state.invalid);

    state.update(Message::PlaceChanged("1, 2".to_owned()));
    assert!(!state.invalid, "an edit clears the error");
    state.update(Message::Send);
    assert_eq!(state.take_outbox().len(), 1);
}

#[test]
fn queued_closes_the_dialog() {
    let mut state = open();
    fill(&mut state, "1, 2", "");
    state.update(Message::Send);
    let (request, _, _, _) = send_of(&mut state);
    state.on_event(&Event::Timeline(TimelineEvt::Queued {
        request,
        room: room(),
    }));
    assert!(state.is_done());
}

#[test]
fn error_keeps_the_form_for_a_retry() {
    let mut state = open();
    fill(&mut state, "1, 2", "Cafe");
    state.update(Message::Send);
    let (request, _, _, _) = send_of(&mut state);
    state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(!state.is_done());
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.place, "1, 2");
    state.update(Message::Send);
    let (_, latitude, _, description) = send_of(&mut state);
    assert_eq!(latitude, 1.0);
    assert_eq!(description, Some("Cafe".to_owned()));
}

#[test]
fn a_second_send_while_sending_is_ignored() {
    let mut state = open();
    fill(&mut state, "1, 2", "");
    state.update(Message::Send);
    state.update(Message::Send);
    assert_eq!(state.take_outbox().len(), 1);
}

#[test]
fn own_location_requests_position_once() {
    let mut state = open();
    state.update(Message::ChoiceSelected(Choice::Own));
    let ask = state.take_position_request().expect("a position is asked");
    assert_eq!(state.position, PositionState::Locating);

    state.update(Message::ChoiceSelected(Choice::Own));
    assert_eq!(
        state.take_position_request(),
        None,
        "already waiting for the host"
    );

    state.on_position(ask, Ok(here()));
    assert_eq!(state.position, PositionState::Found(here()));
    state.update(Message::ChoiceSelected(Choice::Own));
    assert_eq!(
        state.take_position_request(),
        None,
        "a found position is kept"
    );
}

#[test]
fn stale_position_ignored_after_switch_to_pin() {
    let mut state = open();
    state.update(Message::ChoiceSelected(Choice::Own));
    let first = state.take_position_request().expect("asked");
    state.update(Message::ChoiceSelected(Choice::Pin));

    state.on_position(first, Ok(here()));
    assert_eq!(state.position, PositionState::Idle);

    // Back to the own way: a new ask, and only its answer is applied.
    state.update(Message::ChoiceSelected(Choice::Own));
    let second = state.take_position_request().expect("asked again");
    let other = GeoPosition {
        latitude: 1.0,
        longitude: 2.0,
        accuracy_m: None,
    };
    state.on_position(first, Ok(here()));
    assert_eq!(state.position, PositionState::Locating);
    state.on_position(second, Ok(other));
    assert_eq!(state.position, PositionState::Found(other));
}

#[test]
fn out_of_order_answers_apply_latest_only() {
    let mut state = open();
    state.update(Message::ChoiceSelected(Choice::Own));
    let first = state.take_position_request().expect("asked");
    state.update(Message::ChoiceSelected(Choice::Pin));
    state.update(Message::ChoiceSelected(Choice::Own));
    let second = state.take_position_request().expect("asked again");

    state.on_position(second, Ok(here()));
    assert_eq!(state.position, PositionState::Found(here()));

    let older = GeoPosition {
        latitude: 1.0,
        longitude: 2.0,
        accuracy_m: None,
    };
    state.on_position(first, Ok(older));
    assert_eq!(
        state.position,
        PositionState::Found(here()),
        "the older answer does not replace the latest"
    );
}

#[test]
fn reopen_then_new_answer_applies() {
    let mut state = open();
    state.update(Message::ChoiceSelected(Choice::Own));
    let before_close = state.take_position_request().expect("asked");
    state.close();
    state.open(room(), None);
    state.update(Message::ChoiceSelected(Choice::Own));
    let after_reopen = state.take_position_request().expect("asked again");

    let other = GeoPosition {
        latitude: 1.0,
        longitude: 2.0,
        accuracy_m: None,
    };
    state.on_position(before_close, Ok(other));
    assert_eq!(state.position, PositionState::Locating);
    state.on_position(after_reopen, Ok(here()));
    assert_eq!(state.position, PositionState::Found(here()));
}

#[test]
fn denied_position_shows_message() {
    let mut state = open();
    locate(&mut state, Err(PositionError::Denied));
    assert_eq!(state.position, PositionState::Failed(PositionError::Denied));
    // The view shows the message of the error, and offers a retry for it.
    let message = position_error_text(PositionError::Denied);
    assert!(
        message.contains("was denied permission to fetch your location"),
        "{message}"
    );
    assert!(offers_retry(PositionError::Denied));
    assert!(!offers_retry(PositionError::Unsupported));
}

#[test]
fn no_position_says_why_and_offers_no_retry() {
    let mut state = open();
    locate(&mut state, Err(PositionError::Unsupported));
    assert!(!state.can_share());
    assert_eq!(
        position_status_text(state.position),
        Some(t!("w10-location-not-available"))
    );
    state.update(Message::FindMyLocation);
    assert!(state.take_position_request().is_none(), "no retry asked");
}

#[test]
fn unavailable_position_says_why_and_retries() {
    let mut state = open();
    locate_live(&mut state, Err(PositionError::Unavailable));
    assert!(!state.can_share());
    assert_eq!(
        position_status_text(state.position),
        Some(t!("w10-location-failed"))
    );
    assert!(offers_retry(PositionError::Unavailable));
    state.update(Message::FindMyLocation);
    assert_eq!(state.position, PositionState::Locating);
    assert_eq!(
        position_status_text(state.position),
        Some(t!("w10-location-locating"))
    );
}

#[test]
fn status_clears_once_position_is_found() {
    let mut state = open();
    locate(&mut state, Err(PositionError::Timeout));
    assert!(position_status_text(state.position).is_some());
    state.update(Message::FindMyLocation);
    let ask = state.take_position_request().expect("a position is asked");
    state.on_position(ask, Ok(here()));
    assert!(state.can_share());
    assert_eq!(position_status_text(state.position), None);
}

#[test]
fn own_share_sends_location() {
    let mut state = open();
    state.update(Message::ChoiceSelected(Choice::Own));
    state.update(Message::Send);
    assert!(
        state.take_outbox().is_empty(),
        "nothing is sent before a position"
    );

    let ask = state.take_position_request().expect("asked");
    state.on_position(ask, Ok(here()));
    state.update(Message::DescriptionChanged("Here".to_owned()));
    state.update(Message::Send);
    let (_, latitude, longitude, description) = send_of(&mut state);
    assert_eq!((latitude, longitude), (48.8566, 2.3522));
    assert_eq!(description, Some("Here".to_owned()));
}

#[test]
fn share_disabled_while_locating_own() {
    let mut state = open();
    state.update(Message::ChoiceSelected(Choice::Own));
    assert!(!state.can_share(), "no share while the position is awaited");
    state.update(Message::Send);
    assert!(state.take_outbox().is_empty());

    let ask = state.take_position_request().expect("asked");
    state.on_position(ask, Ok(here()));
    assert!(state.can_share());
}

#[test]
fn share_disabled_while_locating_live() {
    let mut state = open();
    state.update(Message::ChoiceSelected(Choice::Live));
    assert!(!state.can_share(), "no share while the position is awaited");
    state.update(Message::Send);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn live_share_starts_with_duration() {
    assert_eq!(LiveDuration::default().millis(), 15 * 60_000);

    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::DurationSelected(LiveDuration::Hour1));
    state.update(Message::Send);
    let (request, duration_ms) = live_of(&mut state);
    assert_eq!(duration_ms, 60 * 60_000);
    assert_eq!(
        state.take_live_start(),
        None,
        "not before the core confirms"
    );

    live_answer(&mut state, request, Ok(()));
    let start = state
        .take_live_start()
        .expect("the live share is confirmed");
    assert_eq!(start.request, request);
    assert_eq!(start.duration_ms, 60 * 60_000);
    assert_eq!(start.first, here());
    assert_eq!(state.take_live_start(), None, "taken once");
}

#[test]
fn live_choice_hidden_in_thread() {
    let mut state = State::default();
    state.open(room(), Some(EventId::from("$root")));
    assert!(!state.offers_live());
    state.update(Message::ChoiceSelected(Choice::Live));
    assert_eq!(state.choice, Choice::Pin);
    assert_eq!(state.take_position_request(), None);
}

#[test]
fn live_error_keeps_dialog_open() {
    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::Send);
    let (request, _) = live_of(&mut state);
    live_answer(
        &mut state,
        request,
        Err(LiveLocationError::Failed("network".to_owned())),
    );
    assert!(!state.is_done());
    assert_eq!(state.phase, Phase::Failed);
}

#[test]
fn live_ok_closes() {
    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::Send);
    let (request, _) = live_of(&mut state);
    live_answer(&mut state, request, Ok(()));
    assert!(state.is_done());
}

#[test]
fn err_answer_starts_no_beacon() {
    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::Send);
    let (request, _) = live_of(&mut state);
    live_answer(&mut state, request, Err(LiveLocationError::NotLive));
    assert_eq!(state.take_live_start(), None);
    assert!(state.awaiting_live.is_none());
}

#[test]
fn ok_answer_yields_one_start() {
    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::Send);
    let (request, _) = live_of(&mut state);
    live_answer(&mut state, request, Ok(()));
    assert!(state.take_live_start().is_some());
    assert!(state.take_live_start().is_none());
}

#[test]
fn double_share_sends_once() {
    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::Send);
    assert_eq!(state.take_outbox().len(), 1);

    // The second press sends nothing while the first share is awaited.
    state.update(Message::Send);
    assert!(state.take_outbox().is_empty());
    // Reopening the dialog does not lift the lock: the share is still awaited.
    state.close();
    state.open(room(), None);
    state.update(Message::Send);
    assert!(state.take_outbox().is_empty());
    assert!(!state.can_share());
}

#[test]
fn live_share_survives_close() {
    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::Send);
    let (request, _) = live_of(&mut state);
    state.close();
    live_answer(&mut state, request, Ok(()));
    assert!(
        state.take_live_start().is_some(),
        "the confirmed share is kept"
    );
}

#[test]
fn cancel_disabled_while_sending() {
    let mut state = open();
    fill(&mut state, "1, 2", "");
    assert!(state.can_cancel());
    state.update(Message::Send);
    assert!(!state.can_cancel(), "a send is awaited");
    let (request, _, _, _) = send_of(&mut state);
    state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.can_cancel(), "the outcome is known");
}

#[test]
fn cancel_disabled_while_live_share_awaited() {
    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::Send);
    assert!(!state.can_cancel(), "the live share is awaited");
    let (request, _) = live_of(&mut state);
    live_answer(&mut state, request, Ok(()));
    assert!(state.is_done());
}

#[test]
fn duration_change_ignored_while_sending() {
    let mut state = open();
    locate_live(&mut state, Ok(here()));
    state.update(Message::Send);
    let _ = live_of(&mut state);
    state.update(Message::DurationSelected(LiveDuration::Hours8));
    assert_eq!(state.duration, LiveDuration::Minutes15);
}

#[test]
fn closing_while_waiting_drops_the_answer() {
    let mut state = open();
    state.update(Message::ChoiceSelected(Choice::Own));
    let ask = state.take_position_request().expect("asked");
    state.close();
    state.open(room(), None);
    state.on_position(ask, Ok(here()));
    assert_eq!(state.position, PositionState::Idle);
}

#[test]
fn position_debug_does_not_show_coordinates() {
    let found = format!("{:?}", PositionState::Found(here()));
    assert!(!found.contains("48.8566"), "{found}");
    let start = format!(
        "{:?}",
        LiveStart {
            request: RequestId::next(),
            room: room(),
            duration_ms: 1,
            first: here(),
        }
    );
    assert!(!start.contains("48.8566"), "{start}");
}

#[test]
fn the_three_ways_stack_when_they_do_not_fit_a_narrow_dialog() {
    let tokens = theme::active();
    let labels = ["Drop a Pin", "My current location", "My live location"];
    // A narrow dialog (a 700 px window) leaves too little for three ways in a row.
    assert!(!choices_fit_row(&labels, 400.0, &tokens));
    assert!(choices_fit_row(&labels, 900.0, &tokens));
}
