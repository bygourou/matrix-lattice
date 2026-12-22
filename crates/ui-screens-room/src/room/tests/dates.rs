use super::*;

/// The room of the date tests.
pub(super) const DATE_ROOM: &str = "!design:lattice.test";

/// The ms since the epoch of `at`, a UTC time.
pub(super) fn utc_ms(year: i32, month: u32, day: u32, hour: u32) -> u64 {
    let at = Utc.with_ymd_and_hms(year, month, day, hour, 0, 0).unwrap();
    u64::try_from(at.timestamp_millis()).unwrap()
}

/// The date searches of `outbox`: the request, the room and the timestamp of each.
pub(super) fn search_requests(outbox: &[Command]) -> Vec<(RequestId, RoomId, u64)> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Timeline(TimelineCmd::FindEventAt {
                request,
                room,
                timestamp_ms,
            }) => Some((*request, room.clone(), *timestamp_ms)),
            _ => None,
        })
        .collect()
}

/// The core's answer to a date search: `event` found, or none.
pub(super) fn event_at(request: RequestId, room: &str, event: Option<&str>) -> Event {
    Event::Timeline(TimelineEvt::EventAt {
        request,
        room: RoomId::from(room),
        event: event.map(EventId::from),
    })
}

/// A room open and joined, with its outbox taken, and a search for `choice` at 2026-03-31
/// 12:00 UTC sent. Returns the state and the request of the search.
pub(super) fn searching(choice: jump::Choice) -> (State, RequestId) {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    let _ = state.jump_by_choice(choice, utc_ms(2026, 3, 31, 12), &Utc);
    let requests = search_requests(&state.take_outbox());
    let request = requests.first().map(|(request, _, _)| *request);
    (state, request.unwrap())
}

#[test]
fn last_week_asks_for_the_local_midnight_seven_days_back() {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    // 2026-03-31 12:00 UTC: seven days before is 2026-03-24.
    let _ = state.jump_by_choice(jump::Choice::LastWeek, utc_ms(2026, 3, 31, 12), &Utc);
    let searches = search_requests(&state.take_outbox());
    assert_eq!(searches.len(), 1, "{searches:?}");
    assert_eq!(searches[0].1.as_str(), DATE_ROOM);
    assert_eq!(searches[0].2, utc_ms(2026, 3, 24, 0));
}

#[test]
fn last_month_clamps_and_beginning_asks_for_zero() {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    // 2026-03-31 minus one month is 2026-02-28.
    let _ = state.jump_by_choice(jump::Choice::LastMonth, utc_ms(2026, 3, 31, 12), &Utc);
    let _ = state.jump_by_choice(jump::Choice::Beginning, utc_ms(2026, 3, 31, 12), &Utc);
    let searches = search_requests(&state.take_outbox());
    let stamps: Vec<u64> = searches.iter().map(|(_, _, ts)| *ts).collect();
    assert_eq!(stamps, [utc_ms(2026, 2, 28, 0), 0]);
}

#[test]
fn found_event_is_focused() {
    let (mut state, request) = searching(jump::Choice::Beginning);
    let _ = state.on_event(&event_at(request, DATE_ROOM, Some("$found")));
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2.as_ref(), Some(&EventId::from("$found")));
    assert!(state.date_search.is_none());
}

#[test]
fn answer_of_another_request_is_ignored() {
    let (mut state, _) = searching(jump::Choice::Beginning);
    let _ = state.on_event(&event_at(RequestId::next(), DATE_ROOM, Some("$found")));
    assert!(state.take_outbox().is_empty());
    assert!(state.take_intents().is_empty());
    assert!(state.date_search.is_some());
}

#[test]
fn no_event_after_the_day_shows_a_notice() {
    let (mut state, request) = searching(jump::Choice::LastWeek);
    let _ = state.on_event(&event_at(request, DATE_ROOM, None));
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::NoMessages(Some(
            "2026-03-24".to_owned()
        )))]
    );
    assert!(state.date_search.is_none());
}

#[test]
fn failed_search_shows_a_notice() {
    let (mut state, request) = searching(jump::Choice::LastWeek);
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::Failed)]
    );
    assert!(state.date_search.is_none());
}

#[test]
fn invalid_or_future_date_is_refused_and_kept_in_the_dialog() {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
    let _ = state.update(Message::Date(jump::Message::Input("2026-02-30".to_owned())));
    let _ = state.update(Message::Date(jump::Message::Submit));
    assert_eq!(
        state.date_entry,
        Some(jump::Entry {
            text: "2026-02-30".to_owned(),
            error: Some(jump::DateError::Invalid),
        })
    );
    let _ = state.update(Message::Date(jump::Message::Input("2999-01-01".to_owned())));
    let _ = state.update(Message::Date(jump::Message::Submit));
    assert_eq!(
        state.date_entry.as_ref().and_then(|entry| entry.error),
        Some(jump::DateError::Future)
    );
    assert!(search_requests(&state.take_outbox()).is_empty());
}

#[test]
fn valid_date_closes_the_dialog_and_searches_from_its_midnight() {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
    let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
    assert!(state.date_entry.is_some());
    let _ = state.update(Message::Date(jump::Message::Input("2026-03-01".to_owned())));
    let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
    assert!(state.date_entry.is_none());
    let searches = search_requests(&state.take_outbox());
    assert_eq!(searches.len(), 1, "{searches:?}");
    assert_eq!(searches[0].2, utc_ms(2026, 3, 1, 0));
}

#[test]
fn opening_another_room_drops_the_search() {
    let (mut state, request) = searching(jump::Choice::LastWeek);
    state.open(joined("!other:lattice.test"));
    assert!(state.date_search.is_none());
    let _ = state.on_event(&event_at(request, DATE_ROOM, Some("$found")));
    assert!(focus_requests(&state.take_outbox()).is_empty());
    assert!(state.take_intents().is_empty());
}

#[test]
fn beginning_with_no_event_shows_a_notice_without_a_day() {
    let (mut state, request) = searching(jump::Choice::Beginning);
    let _ = state.on_event(&event_at(request, DATE_ROOM, None));
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::NoMessages(None))]
    );
}

#[test]
fn second_jump_while_pending_drops_the_first_answer() {
    let (mut state, first) = searching(jump::Choice::LastWeek);
    let _ = state.jump_by_choice(jump::Choice::Beginning, utc_ms(2026, 3, 31, 12), &Utc);
    let searches = search_requests(&state.take_outbox());
    assert_eq!(searches.len(), 1, "{searches:?}");
    let second = searches[0].0;
    let _ = state.on_event(&event_at(first, DATE_ROOM, Some("$old")));
    assert!(focus_requests(&state.take_outbox()).is_empty());
    assert!(state.take_intents().is_empty());
    let _ = state.on_event(&event_at(second, DATE_ROOM, Some("$new")));
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2.as_ref(), Some(&EventId::from("$new")));
}

#[test]
fn answer_of_another_room_is_ignored() {
    let (mut state, request) = searching(jump::Choice::LastWeek);
    let _ = state.on_event(&event_at(request, "!other:lattice.test", Some("$found")));
    assert!(focus_requests(&state.take_outbox()).is_empty());
    assert!(state.take_intents().is_empty());
    assert!(state.date_search.is_some());
}

#[test]
fn error_of_another_request_does_not_end_the_search() {
    let (mut state, request) = searching(jump::Choice::LastWeek);
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(RequestId::next()),
        kind: ErrorKind::Network,
    });
    assert!(state.take_intents().is_empty());
    assert!(
        state
            .date_search
            .as_ref()
            .is_some_and(|search| search.request == request)
    );
}

#[test]
fn dismiss_clears_the_date_entry_and_asks_nothing() {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
    let _ = state.update(Message::Date(jump::Message::Input("2026-03-01".to_owned())));
    assert!(state.date_entry.is_some());
    let _ = state.update(Message::Date(jump::Message::Dismiss));
    assert!(state.date_entry.is_none());
    assert!(search_requests(&state.take_outbox()).is_empty());
    assert!(state.take_intents().is_empty());
    assert!(state.date_search.is_none());
}

#[test]
fn date_before_1970_searches_from_the_start_of_the_room() {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
    let _ = state.update(Message::Date(jump::Message::Input("1969-12-31".to_owned())));
    let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
    assert!(state.date_entry.is_none());
    let searches = search_requests(&state.take_outbox());
    assert_eq!(searches.len(), 1, "{searches:?}");
    assert_eq!(searches[0].2, 0);
    assert_eq!(
        state.date_search.as_ref().and_then(|s| s.day.clone()),
        Some("1969-12-31".to_owned())
    );
}

#[test]
fn leap_day_is_accepted_and_the_day_after_a_non_leap_february_is_refused() {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
    let _ = state.update(Message::Date(jump::Message::Input("2026-02-29".to_owned())));
    let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
    assert_eq!(
        state.date_entry.as_ref().and_then(|entry| entry.error),
        Some(jump::DateError::Invalid)
    );
    let _ = state.update(Message::Date(jump::Message::Input("2024-02-29".to_owned())));
    let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
    assert!(state.date_entry.is_none());
    let searches = search_requests(&state.take_outbox());
    assert_eq!(searches.len(), 1, "{searches:?}");
    assert_eq!(searches[0].2, utc_ms(2024, 2, 29, 0));
}

#[test]
fn submit_without_a_joined_room_keeps_the_dialog_and_notices() {
    let mut state = State::default();
    let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
    let _ = state.update(Message::Date(jump::Message::Input("2026-03-01".to_owned())));
    let _ = state.submit_date(utc_ms(2026, 3, 31, 12), &Utc);
    assert!(state.date_entry.is_some());
    assert!(search_requests(&state.take_outbox()).is_empty());
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::Failed)]
    );
}

#[test]
fn update_submit_searches_from_the_local_midnight() {
    // The clock and the zone of `update` are the machine's: the expected midnight is the
    // local one, whatever the zone.
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
    let _ = state.update(Message::Date(jump::Message::Input("2024-02-29".to_owned())));
    let _ = state.update(Message::Date(jump::Message::Submit));
    assert!(state.date_entry.is_none());
    let day = chrono::NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
    let expected = jump::day_ms(day, &local_zone()).unwrap();
    let searches = search_requests(&state.take_outbox());
    assert_eq!(searches.len(), 1, "{searches:?}");
    assert_eq!(searches[0].2, expected);
}

#[test]
fn update_submit_keeps_a_day_that_does_not_exist_in_the_dialog() {
    let mut state = State::default();
    state.open(joined(DATE_ROOM));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Jump(jump::Choice::Date)));
    let _ = state.update(Message::Date(jump::Message::Input("2026-02-29".to_owned())));
    let _ = state.update(Message::Date(jump::Message::Submit));
    assert_eq!(
        state.date_entry.as_ref().and_then(|entry| entry.error),
        Some(jump::DateError::Invalid)
    );
    assert!(search_requests(&state.take_outbox()).is_empty());
}
