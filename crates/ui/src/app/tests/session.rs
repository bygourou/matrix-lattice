use super::*;

#[test]
fn new_app_starts_on_auth() {
    let app = App::new(None);
    assert_eq!(app.screen, Screen::Auth);
}

#[test]
fn send_without_core_does_not_panic() {
    let app = App::new(None);
    app.send(Command::Session(SessionCmd::Ping {
        request: RequestId::next(),
    }));
}

#[test]
fn core_stopped_sets_flag() {
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = app.update(Message::CoreStopped(AccountKey::FIRST));
    assert!(
        app.accounts
            .slots
            .get(&AccountKey::FIRST)
            .is_some_and(|slot| slot.core_stopped)
    );
}

#[tokio::test]
async fn lagged_events_do_not_end_the_stream() {
    let (handle, endpoint) = CoreHandle::channel();
    let mut stream = Box::pin(core_events(
        AccountKey::FIRST,
        handle,
        EarlyEvents::default(),
    ));
    // Overflow the broadcast before the stream is polled: its first recv lags.
    let request = RequestId::next();
    for _ in 0..EVENT_CAPACITY + 10 {
        let _ = endpoint
            .events
            .send(Event::Session(SessionEvt::Pong { request }));
    }

    let next = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
    assert!(matches!(next, Some(Message::Core(..))), "got {next:?}");
}

#[tokio::test]
async fn core_stopped_fires_once_when_endpoint_dropped() {
    let (handle, endpoint) = CoreHandle::channel();
    let mut stream = Box::pin(core_stopped(AccountKey::FIRST, handle));
    drop(endpoint);

    let first = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
    assert!(
        matches!(first, Some(Message::CoreStopped(_))),
        "got {first:?}"
    );
    let second = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
    assert!(second.is_none(), "stream must end after one message");
}

#[test]
fn presence_tick_in_shell_queues_set_presence() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    let _ = app.update(Message::PresenceTick);

    let commands = sent(&mut endpoint);
    assert!(commands.iter().any(|cmd| matches!(
        cmd,
        Command::Session(SessionCmd::SetPresence {
            state: PresenceState::Online,
            status_msg: None,
            ..
        })
    )));
}

/// The presence and status message of each SetPresence in `commands`, in order.
pub(super) fn set_presence(commands: &[Command]) -> Vec<(PresenceState, Option<String>)> {
    commands
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Session(SessionCmd::SetPresence {
                state, status_msg, ..
            }) => Some((*state, status_msg.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn forced_busy_then_away_resends_presence_each_time() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::StatusControl],
    }));
    // Enabling the feature queues an un-force intent; the app runs it in the flush of the
    // event, which these tests skip, so it would send the automatic presence on the first
    // update.
    let _ = app.extras.take_intents();
    let set = |mode| Message::Extras(screens::extras::Message::SetStatusMode(mode));

    let _ = app.update(set(StatusMode::Busy));
    assert_eq!(
        set_presence(&sent(&mut endpoint)),
        [(PresenceState::Unavailable, Some("Busy".to_owned()))]
    );

    let _ = app.update(set(StatusMode::Away));
    assert_eq!(
        set_presence(&sent(&mut endpoint)),
        [(PresenceState::Unavailable, None)]
    );
}

#[test]
fn forced_presence_stops_the_automatic_one() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::StatusControl],
    }));
    // Enabling the feature queues an un-force intent; the app runs it in the flush of the
    // event, which these tests skip, so it would send the automatic presence on the first
    // update.
    let _ = app.extras.take_intents();
    let _ = app.update(Message::Extras(screens::extras::Message::SetStatusMode(
        StatusMode::Offline,
    )));
    let _ = sent(&mut endpoint);

    // Without the force, the tick would send Online: the controller was reset to it.
    let _ = app.update(Message::PresenceTick);
    assert!(set_presence(&sent(&mut endpoint)).is_empty());
}

#[test]
fn logout_clears_the_forced_presence_and_sends_nothing() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::StatusControl],
    }));
    let _ = app.extras.take_intents();
    let _ = app.update(Message::Extras(screens::extras::Message::SetStatusMode(
        StatusMode::Busy,
    )));
    assert_eq!(
        set_presence(&sent(&mut endpoint)),
        [(PresenceState::Unavailable, Some("Busy".to_owned()))]
    );

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::StatusMode {
        request: None,
        mode: StatusMode::Automatic,
    })));
    assert!(set_presence(&sent(&mut endpoint)).is_empty());
}

/// A live share the core confirmed in `room`, lasting an hour.
pub(super) fn live_start(room: &str) -> screens::message_dialogs::share_location::LiveStart {
    screens::message_dialogs::share_location::LiveStart {
        request: RequestId::next(),
        room: RoomId::from(room),
        duration_ms: 3_600_000,
        first: crate::host::GeoPosition {
            latitude: 48.8566,
            longitude: 2.3522,
            accuracy_m: None,
        },
    }
}

#[test]
fn logout_clears_live_shares() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.live_shares.start(live_start("!a:x"), Instant::now());
    assert!(app.live_shares.is_active());

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));
    assert!(!app.live_shares.is_active());
    assert!(
        sent(&mut endpoint)
            .iter()
            .all(|cmd| !matches!(cmd, Command::Timeline(TimelineCmd::StopLiveLocation { .. })))
    );
}

#[test]
fn beacon_tick_only_while_sharing() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    let _ = app.update(Message::BeaconTick);
    assert!(
        sent(&mut endpoint)
            .iter()
            .all(|cmd| !matches!(cmd, Command::Timeline(TimelineCmd::SendBeacon { .. })))
    );

    app.live_shares.start(live_start("!a:x"), Instant::now());
    let _ = app.flush();
    sent(&mut endpoint);
    // The first ask of a fresh app is number 0.
    let _ = app.update(Message::BeaconTick);
    let _ = app.update(Message::BeaconPosition(0, Ok(host_position())));
    assert!(sends_beacon(&sent(&mut endpoint), "!a:x"));
}

/// The device position the host gives in the tests.
pub(super) fn host_position() -> crate::host::GeoPosition {
    crate::host::GeoPosition {
        latitude: 48.8566,
        longitude: 2.3522,
        accuracy_m: Some(5.0),
    }
}

/// Whether `commands` hold a beacon for `room`.
pub(super) fn sends_beacon(commands: &[Command], room: &str) -> bool {
    commands.iter().any(|cmd| {
        matches!(
            cmd,
            Command::Timeline(TimelineCmd::SendBeacon { room: sent_room, .. })
                if sent_room.as_str() == room
        )
    })
}

/// The request of the first beacon in `commands`.
pub(super) fn beacon_request(commands: &[Command]) -> Option<RequestId> {
    commands.iter().find_map(|cmd| match cmd {
        Command::Timeline(TimelineCmd::SendBeacon { request, .. }) => Some(*request),
        _ => None,
    })
}

#[test]
fn live_start_sends_the_first_beacon() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.message_dialogs
        .open_share_location(RoomId::from("!a:x"), None);
    app.message_dialogs
        .update(screens::message_dialogs::Message::ShareLocation(
            screens::message_dialogs::share_location::Message::ChoiceSelected(
                screens::message_dialogs::share_location::Choice::Live,
            ),
        ));
    let ask = app
        .message_dialogs
        .take_position_request()
        .expect("a position is asked");
    let _ = app.update(Message::SharePosition(ask, Ok(host_position())));
    let _ = app.update(Message::MessageDialogs(
        screens::message_dialogs::Message::ShareLocation(
            screens::message_dialogs::share_location::Message::Send,
        ),
    ));
    let request = sent(&mut endpoint)
        .iter()
        .find_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::StartLiveLocation { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("a StartLiveLocation");
    let _ = app.update(core_event(Event::Timeline(
        TimelineEvt::LiveLocationAnswer {
            request,
            result: Ok(()),
        },
    )));
    let commands = sent(&mut endpoint);
    assert!(matches!(
        commands.iter().find(|cmd| matches!(cmd, Command::Timeline(TimelineCmd::SendBeacon { .. }))),
        Some(Command::Timeline(TimelineCmd::SendBeacon { latitude, longitude, .. }))
            if *latitude == 48.8566 && *longitude == 2.3522
    ));
}

#[test]
fn position_after_logout_sends_nothing() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.live_shares.start(live_start("!a:x"), Instant::now());
    let _ = app.flush();
    sent(&mut endpoint);
    let _ = app.update(Message::BeaconTick);
    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));
    let _ = app.update(Message::BeaconPosition(0, Ok(host_position())));
    assert!(!sends_beacon(&sent(&mut endpoint), "!a:x"));
}

#[test]
fn stop_intent_sends_stop_live_location() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.live_shares.start(live_start("!a:x"), Instant::now());
    let _ = app.flush();
    sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::StopLiveLocation(RoomId::from(
        "!a:x",
    )));
    let _ = app.flush();
    let commands = sent(&mut endpoint);
    assert!(commands.iter().any(|cmd| matches!(
        cmd,
        Command::Timeline(TimelineCmd::StopLiveLocation { room, .. }) if room.as_str() == "!a:x"
    )));
    assert!(!app.live_shares.is_active());
}

#[test]
fn not_live_answer_ends_the_share_in_the_app() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.live_shares.start(live_start("!a:x"), Instant::now());
    let _ = app.flush();
    sent(&mut endpoint);
    let _ = app.update(Message::BeaconTick);
    let _ = app.update(Message::BeaconPosition(0, Ok(host_position())));
    let request = beacon_request(&sent(&mut endpoint)).expect("a SendBeacon");
    let _ = app.update(core_event(Event::Timeline(
        TimelineEvt::LiveLocationAnswer {
            request,
            result: Err(LiveLocationError::NotLive),
        },
    )));
    assert!(!app.live_shares.sharing(&RoomId::from("!a:x")));
}

#[test]
fn leaving_a_room_elsewhere_drops_its_share_without_a_stop() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        "!a:x",
        Membership::Joined,
    )])));
    app.live_shares.start(live_start("!a:x"), Instant::now());
    let _ = app.flush();
    sent(&mut endpoint);
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        "!a:x",
        Membership::Left,
    )])));
    assert!(!app.live_shares.sharing(&RoomId::from("!a:x")));
    assert!(
        sent(&mut endpoint)
            .iter()
            .all(|cmd| !matches!(cmd, Command::Timeline(TimelineCmd::StopLiveLocation { .. })))
    );
}

#[test]
fn automatic_gives_presence_back_to_the_idle_logic() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::StatusControl],
    }));
    // Enabling the feature queues an un-force intent; the app runs it in the flush of the
    // event, which these tests skip, so it would send the automatic presence on the first
    // update.
    let _ = app.extras.take_intents();
    let _ = app.update(Message::Extras(screens::extras::Message::SetStatusMode(
        StatusMode::Busy,
    )));
    let _ = sent(&mut endpoint);

    let _ = app.update(Message::Extras(screens::extras::Message::SetStatusMode(
        StatusMode::Automatic,
    )));
    assert_eq!(
        set_presence(&sent(&mut endpoint)),
        [(PresenceState::Online, None)]
    );
}
