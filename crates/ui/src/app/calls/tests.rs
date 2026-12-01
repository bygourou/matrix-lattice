use super::*;
use crate::host::{HostPlayback, PlaybackProgress};
use lattice_core::api::calls::{CallMemberVm, RoomCallVm};
use lattice_core::api::{Area, DeviceId, ErrorKind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A screen of `room` with its join asked, and the request of that join.
fn pending_join(room: &RoomId) -> (CallScreen, RequestId) {
    let mut screen = CallScreen::new(room.clone());
    let _ = screen.update(CallMessage::Join(CallIntent::Audio));
    let request = match screen.take_outbox().as_slice() {
        [Command::Calls(CallsCmd::Join { request, .. })] => *request,
        other => panic!("expected one join, got {other:?}"),
    };
    (screen, request)
}

fn network_error(request: RequestId) -> Event {
    Event::Error {
        area: Area::Calls,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

#[test]
fn error_routed_reaches_the_screen_with_the_pending_join() {
    let a = room("!a:example.org");
    let (screen, request) = pending_join(&a);
    let mut screens = BTreeMap::new();
    screens.insert(a.clone(), screen);
    assert!(screens[&a].holds_call());

    // The error goes to every screen; the one with the join clears it.
    let cmds = route_event(&mut screens, &network_error(request));
    assert!(cmds.is_empty());
    assert!(!screens[&a].holds_call());
}

#[test]
fn error_of_another_request_keeps_the_pending_join() {
    let a = room("!a:example.org");
    let (screen, request) = pending_join(&a);
    let mut screens = BTreeMap::new();
    screens.insert(a.clone(), screen);

    let other = RequestId(request.0.wrapping_add(1));
    let _ = route_event(&mut screens, &network_error(other));
    assert!(screens[&a].holds_call());
}

fn room(id: &str) -> RoomId {
    RoomId::from(id)
}

fn watch(room: &RoomId) -> Command {
    Command::Calls(CallsCmd::WatchRoom { room: room.clone() })
}

fn unwatch(room: &RoomId) -> Command {
    Command::Calls(CallsCmd::UnwatchRoom { room: room.clone() })
}

/// The screen of `room` in a call: the join is asked, then answered.
fn in_call(room: &RoomId) -> CallScreen {
    let mut screen = CallScreen::new(room.clone());
    let _ = screen.update(CallMessage::Join(CallIntent::Audio));
    let request = match screen.take_outbox().as_slice() {
        [Command::Calls(CallsCmd::Join { request, .. })] => *request,
        other => panic!("expected one join, got {other:?}"),
    };
    screen.on_event(&Event::Calls(CallsEvt::Joined {
        request,
        room: room.clone(),
    }));
    assert!(screen.in_call());
    screen
}

#[test]
fn switch_room_watches_new_and_unwatches_previous() {
    let (a, b) = (room("!a:example.org"), room("!b:example.org"));
    let mut screens = BTreeMap::new();

    assert_eq!(switch_room(&mut screens, None, Some(&a)), vec![watch(&a)]);
    assert!(screens.contains_key(&a));

    assert_eq!(
        switch_room(&mut screens, Some(&a), Some(&b)),
        vec![unwatch(&a), watch(&b)]
    );
    assert!(!screens.contains_key(&a));
    assert!(screens.contains_key(&b));

    assert_eq!(switch_room(&mut screens, Some(&b), None), vec![unwatch(&b)]);
    assert!(screens.is_empty());
}

#[test]
fn switch_room_keeps_screen_in_call() {
    let (a, b) = (room("!a:example.org"), room("!b:example.org"));
    let mut screens = BTreeMap::new();
    screens.insert(a.clone(), in_call(&a));

    assert_eq!(
        switch_room(&mut screens, Some(&a), Some(&b)),
        vec![watch(&b)]
    );
    assert!(screens[&a].in_call());
    assert!(screens.contains_key(&b));

    // Back to the room in the call: its screen is kept, the other one is dropped.
    assert_eq!(
        switch_room(&mut screens, Some(&b), Some(&a)),
        vec![unwatch(&b)]
    );
    assert!(screens[&a].in_call());
    assert!(!screens.contains_key(&b));
}

#[test]
fn left_event_removes_unselected_screen() {
    let (a, b) = (room("!a:example.org"), room("!b:example.org"));
    let left = Event::Calls(CallsEvt::Left {
        request: None,
        room: a.clone(),
    });

    // The open room is b: the call of a ends, and a is dropped with its unwatch.
    let mut screens = BTreeMap::new();
    screens.insert(a.clone(), in_call(&a));
    if let Some(screen) = screens.get_mut(&a) {
        screen.on_event(&left);
    }
    assert_eq!(drop_ended(&mut screens, Some(&b), &a), vec![unwatch(&a)]);
    assert!(!screens.contains_key(&a));

    // The open room is a: its screen stays, the call ended under the user.
    let mut screens = BTreeMap::new();
    screens.insert(a.clone(), in_call(&a));
    if let Some(screen) = screens.get_mut(&a) {
        screen.on_event(&left);
    }
    assert!(drop_ended(&mut screens, Some(&a), &a).is_empty());
    assert!(screens.contains_key(&a));
}

/// A joined room, as the room list holds it.
fn joined(id: &str) -> RoomSummary {
    RoomSummary {
        id: room(id),
        name: "Design review".to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        topic: None,
        is_dm: false,
        is_encrypted: false,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: Membership::Joined,
    }
}

/// The commands the app queued for the core so far.
fn drain(endpoint: &mut lattice_core::api::CoreEndpoint) -> Vec<Command> {
    std::iter::from_fn(|| endpoint.commands.try_recv().ok()).collect()
}

fn join_intents(commands: &[Command]) -> Vec<CallIntent> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Calls(CallsCmd::Join { intent, .. }) => Some(intent.clone()),
            _ => None,
        })
        .collect()
}

/// An app on the shell with the joined room `id` open, and its call screen made.
fn app_in_room(id: &str) -> (App, lattice_core::api::CoreEndpoint) {
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![joined(id)]));
    app.room.open(joined(id));
    app.sync_call_screens();
    (app, endpoint)
}

#[test]
fn start_call_opens_lobby() {
    let (mut app, mut endpoint) = app_in_room("!design:lattice.test");
    // The watch of the room is queued by the sync; only the lobby is looked at here.
    let _ = drain(&mut endpoint);

    let _ = app.start_call(CallIntent::Audio);
    let commands = drain(&mut endpoint);
    // The lobby lists the devices; no join goes out before the user presses Join.
    assert!(join_intents(&commands).is_empty());
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::Calls(CallsCmd::ListAudioDevices { .. })))
    );
    assert!(app.call_screens[&room("!design:lattice.test")].in_lobby());
}

#[test]
fn start_call_ignored_while_in_a_call() {
    let (mut app, mut endpoint) = app_in_room("!design:lattice.test");
    let _ = drain(&mut endpoint);

    let _ = app.call_view_message(
        room("!design:lattice.test"),
        CallMessage::Join(CallIntent::Audio),
    );
    assert_eq!(join_intents(&drain(&mut endpoint)), [CallIntent::Audio]);
    // The join is pending: a press on the call button opens no lobby.
    let _ = app.start_call(CallIntent::Video);
    assert!(drain(&mut endpoint).is_empty());
}

#[test]
fn switching_room_cancels_lobby_preview() {
    let (a, b) = (room("!a:example.org"), room("!b:example.org"));
    let mut lobby = CallScreen::new(a.clone());
    let _ = lobby.update(CallMessage::OpenLobby(CallIntent::Video));
    let _ = lobby.take_outbox();
    let mut screens = BTreeMap::new();
    screens.insert(a.clone(), lobby);

    // The camera of the lobby is turned off before the room is unwatched.
    let cmds = switch_room(&mut screens, Some(&a), Some(&b));
    assert!(matches!(
        cmds.as_slice(),
        [
            Command::Calls(CallsCmd::SetCameraOn { room, on: false, .. }),
            Command::Calls(CallsCmd::UnwatchRoom { .. }),
            Command::Calls(CallsCmd::WatchRoom { .. }),
        ] if *room == a
    ));
    assert!(!screens.contains_key(&a));
}

#[test]
fn late_preview_without_lobby_turns_camera_off() {
    let design = room("!design:lattice.test");
    let (mut app, mut endpoint) = app_in_room("!design:lattice.test");
    let _ = drain(&mut endpoint);

    // The lobby of a video call starts its preview.
    let _ = app.start_call(CallIntent::Video);
    let preview = drain(&mut endpoint)
        .iter()
        .find_map(|command| match command {
            Command::Calls(CallsCmd::SetCameraOn {
                request, on: true, ..
            }) => Some(*request),
            _ => None,
        })
        .expect("the lobby starts its preview");

    // The preview answer of the lobby's current request is not stray.
    let _ = app.calls_event(&Event::Calls(CallsEvt::CameraPreview {
        request: preview,
        room: design.clone(),
        on: true,
    }));
    assert!(drain(&mut endpoint).is_empty());

    // The lobby is cancelled, then the "on" answer of an older request comes late: it is turned
    // off again.
    let _ = app.call_view_message(design.clone(), CallMessage::CancelLobby);
    let _ = drain(&mut endpoint);
    let _ = app.calls_event(&Event::Calls(CallsEvt::CameraPreview {
        request: preview,
        room: design.clone(),
        on: true,
    }));
    let commands = drain(&mut endpoint);
    assert!(matches!(
        commands.as_slice(),
        [Command::Calls(CallsCmd::SetCameraOn { room, on: false, .. })] if *room == design
    ));
}

/// A runtime for the tests of the ringtone, whose playback runs on a blocking job.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
}

fn ring_event(room: &RoomId, notification: &EventId, ring: bool) -> Event {
    Event::Calls(CallsEvt::Ringing {
        room: room.clone(),
        notification: notification.clone(),
        sender: UserId::from("@alice:example.org"),
        intent: CallIntent::Video,
        ring,
        expires_at_ms: u64::MAX,
    })
}

fn incoming_call(room: &RoomId, notification: &EventId) -> IncomingCall {
    IncomingCall {
        room: room.clone(),
        room_name: "Alice".to_owned(),
        notification: notification.clone(),
        intent: CallIntent::Video,
        ring: true,
    }
}

/// A direct message of two joined members, as the room list holds it.
fn dm_room(id: &str) -> RoomSummary {
    RoomSummary {
        is_dm: true,
        member_count: 2,
        ..joined(id)
    }
}

/// An app on the shell with the direct message `id` open, and its call screen made.
fn app_in_dm(id: &str) -> (App, lattice_core::api::CoreEndpoint) {
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![dm_room(id)]));
    app.room.open(dm_room(id));
    app.sync_call_screens();
    (app, endpoint)
}

/// A 1:1 call event of `room` in `state`, from the peer or as the answer of `request`.
fn legacy(room: &RoomId, state: LegacyCallState, request: Option<RequestId>) -> Event {
    Event::Calls(CallsEvt::LegacyCall {
        request,
        room: room.clone(),
        call: Some(LegacyCallVm {
            call_id: "call-1".to_owned(),
            peer: UserId::from("@alice:example.org"),
            video: false,
            outgoing: false,
            state,
        }),
    })
}

#[test]
fn dm_call_button_places_a_legacy_call() {
    let (mut app, mut endpoint) = app_in_dm("!dm:lattice.test");
    let _ = drain(&mut endpoint);

    let _ = app.start_call(CallIntent::Video);
    let commands = drain(&mut endpoint);
    assert!(commands.iter().any(|command| matches!(
        command,
        Command::Calls(CallsCmd::PlaceLegacyCall { video: true, .. })
    )));
    assert!(!app.call_screens[&room("!dm:lattice.test")].in_lobby());
}

#[test]
fn dm_of_three_members_starts_a_group_call() {
    let dm = room("!dm:lattice.test");
    let (mut app, mut endpoint) = app_in_dm("!dm:lattice.test");
    app.room.open(RoomSummary {
        member_count: 3,
        ..dm_room("!dm:lattice.test")
    });
    let _ = drain(&mut endpoint);

    let _ = app.start_call(CallIntent::Video);
    let commands = drain(&mut endpoint);
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, Command::Calls(CallsCmd::PlaceLegacyCall { .. })))
    );
    assert!(app.call_screens[&dm].in_lobby());
}

#[test]
fn dm_with_a_group_call_running_keeps_the_group_call() {
    let dm = room("!dm:lattice.test");
    let (mut app, mut endpoint) = app_in_dm("!dm:lattice.test");
    let _ = app.calls_event(&Event::Calls(CallsEvt::RoomCall {
        room: dm.clone(),
        call: Some(RoomCallVm {
            members: vec![CallMemberVm {
                user: UserId::from("@alice:example.org"),
                device: DeviceId::from("PHONE"),
                joined_at_ms: None,
            }],
            intent: None,
            joined_by_me: false,
        }),
    }));
    let _ = drain(&mut endpoint);

    let _ = app.start_call(CallIntent::Audio);
    let commands = drain(&mut endpoint);
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, Command::Calls(CallsCmd::PlaceLegacyCall { .. })))
    );
    assert!(app.call_screens[&dm].in_lobby());
}

#[test]
fn legacy_ring_answer_connects_then_hangup_ends_the_call() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let (mut app, mut endpoint) = app_in_room("!design:lattice.test");
    let _ = drain(&mut endpoint);
    let next = app.next_toast_id;

    let _ = app.calls_event(&legacy(&dm, LegacyCallState::Ringing, None));
    assert_eq!(app.next_toast_id, next.wrapping_add(1));
    assert!(app.call_screens[&dm].legacy_live());

    let _ = app.incoming_action(IncomingAction::LegacyAnswer(dm.clone()));
    assert!(app.legacy_ring.is_none());
    assert!(drain(&mut endpoint).iter().any(|command| matches!(
        command,
        Command::Calls(CallsCmd::AnswerLegacyCall { room, .. }) if *room == dm
    )));

    let _ = app.calls_event(&legacy(&dm, LegacyCallState::Connected, None));
    assert!(app.call_screens[&dm].in_call());

    let _ = app.call_view_message(dm.clone(), CallMessage::Leave);
    assert!(drain(&mut endpoint).iter().any(|command| matches!(
        command,
        Command::Calls(CallsCmd::HangupLegacyCall { room, .. }) if *room == dm
    )));

    let _ = app.calls_event(&legacy(
        &dm,
        LegacyCallState::Ended(LegacyEndReason::Hangup),
        None,
    ));
    // The room is not open: its screen goes with the call.
    assert!(!app.call_screens.contains_key(&dm));
}

#[test]
fn legacy_ring_reject_sends_reject_and_dismisses_the_toast() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let (mut app, mut endpoint) = app_in_room("!design:lattice.test");
    let _ = drain(&mut endpoint);

    let _ = app.calls_event(&legacy(&dm, LegacyCallState::Ringing, None));
    let _ = app.incoming_action(IncomingAction::LegacyReject(dm.clone()));
    assert!(app.legacy_ring.is_none());
    assert!(drain(&mut endpoint).iter().any(|command| matches!(
        command,
        Command::Calls(CallsCmd::RejectLegacyCall { room, .. }) if *room == dm
    )));
}

#[test]
fn legacy_ring_answered_elsewhere_dismisses_the_toast() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let (mut app, _endpoint) = app_in_room("!design:lattice.test");

    let _ = app.calls_event(&legacy(&dm, LegacyCallState::Ringing, None));
    assert!(app.legacy_ring.is_some());
    let _ = app.calls_event(&legacy(
        &dm,
        LegacyCallState::Ended(LegacyEndReason::AnsweredElsewhere),
        None,
    ));
    assert!(app.legacy_ring.is_none());
    assert!(!app.call_screens.contains_key(&dm));
}

#[test]
fn ringing_shows_sticky_toast_with_join_and_decline() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let notification = EventId::from("$ring:example.org");
    let (mut app, _endpoint) = app_in_room("!design:lattice.test");
    let next = app.next_toast_id;

    let _ = app.calls_event(&ring_event(&dm, &notification, true));
    // One toast is pushed, and the ring it shows is remembered with it.
    assert_eq!(app.next_toast_id, next.wrapping_add(1));
    assert_eq!(app.incoming[&notification].toast, next);
}

#[test]
fn ringing_twice_shows_one_toast() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let notification = EventId::from("$ring:example.org");
    let (mut app, _endpoint) = app_in_room("!design:lattice.test");
    let next = app.next_toast_id;

    let _ = app.calls_event(&ring_event(&dm, &notification, true));
    let _ = app.calls_event(&ring_event(&dm, &notification, true));
    assert_eq!(app.next_toast_id, next.wrapping_add(1));
    assert_eq!(app.incoming.len(), 1);
}

#[test]
fn ringing_ended_dismisses_toast() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let notification = EventId::from("$ring:example.org");
    let (mut app, _endpoint) = app_in_room("!design:lattice.test");

    let _ = app.calls_event(&ring_event(&dm, &notification, true));
    let _ = app.calls_event(&Event::Calls(CallsEvt::RingingEnded {
        room: dm.clone(),
        notification: notification.clone(),
    }));
    assert!(app.incoming.is_empty());
}

#[test]
fn decline_sends_decline_command_and_dismisses_toast() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let notification = EventId::from("$ring:example.org");
    let (mut app, mut endpoint) = app_in_room("!design:lattice.test");
    let _ = drain(&mut endpoint);

    let _ = app.calls_event(&ring_event(&dm, &notification, true));
    let _ = app.incoming_action(IncomingAction::Decline(incoming_call(&dm, &notification)));
    let commands = drain(&mut endpoint);
    let declined = commands.iter().any(|command| {
        matches!(
            command,
            Command::Calls(CallsCmd::Decline { room, notification: n, .. })
                if *room == dm && *n == notification
        )
    });
    assert!(declined);
    assert!(app.incoming.is_empty());
    assert_eq!(app.pending_declines.len(), 1);
}

/// A ringtone that records its stop in `stopped`.
struct FakePlayer(Arc<AtomicBool>);

impl HostPlayback for FakePlayer {
    fn progress(&self) -> PlaybackProgress {
        PlaybackProgress {
            position_ms: 0,
            duration_ms: 0,
            playing: false,
            finished: false,
        }
    }

    fn pause(&self) {}

    fn resume(&self) {}

    fn seek(&self, _position_ms: u64) {}

    fn stop(self: Box<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn fake_player(stopped: &Arc<AtomicBool>) -> Shared<dyn HostPlayback> {
    Shared::new(Box::new(FakePlayer(stopped.clone())) as Box<dyn HostPlayback>)
}

/// Waits until `flag` is set: the stop of a player runs on a blocking job.
fn wait_for(flag: &AtomicBool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !flag.load(Ordering::SeqCst) {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

#[test]
fn second_ring_does_not_start_second_ringtone() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let (first, second) = (
        EventId::from("$ring-1:example.org"),
        EventId::from("$ring-2:example.org"),
    );
    let (mut app, _endpoint) = app_in_room("!design:lattice.test");

    let _ = app.calls_event(&ring_event(&dm, &first, true));
    let _ = app.calls_event(&ring_event(&dm, &second, true));
    // The first ring starts its ringtone; the second one shows its toast only.
    assert!(app.incoming[&first].starting);
    assert!(!app.incoming[&second].starting);
    assert!(app.incoming[&second].ringtone.is_none());
}

#[test]
fn late_ringtone_after_ring_ended_is_stopped() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let notification = EventId::from("$ring:example.org");
    let stopped = Arc::new(AtomicBool::new(false));
    let (mut app, _endpoint) = app_in_room("!design:lattice.test");

    let _ = app.calls_event(&ring_event(&dm, &notification, true));
    let _ = app.calls_event(&Event::Calls(CallsEvt::RingingEnded {
        room: dm.clone(),
        notification: notification.clone(),
    }));
    assert!(app.incoming.is_empty());

    // The ringtone answers after the ring is over: it is stopped at once.
    let _ = app.incoming_action(IncomingAction::RingtoneStarted(
        notification,
        Ok(fake_player(&stopped)),
    ));
    assert!(wait_for(&stopped));
}

#[test]
fn clear_incoming_on_logout_stops_ringtones() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let design = room("!design:lattice.test");
    let notification = EventId::from("$ring:example.org");
    let stopped = Arc::new(AtomicBool::new(false));
    let (mut app, _endpoint) = app_in_room("!design:lattice.test");

    app.incoming.insert(
        notification,
        IncomingRing {
            account: AccountKey::FIRST,
            toast: 0,
            ringtone: Some(fake_player(&stopped)),
            starting: false,
            silenced: false,
        },
    );
    app.pending_declines.insert(RequestId::next());
    app.pending_lobby = Some((design, CallIntent::Audio));

    app.clear_incoming();
    assert!(wait_for(&stopped));
    assert!(app.incoming.is_empty());
    assert!(app.pending_declines.is_empty());
    assert!(app.pending_lobby.is_none());
}

#[test]
fn join_opens_lobby_once_room_screen_appears() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let design = room("!design:lattice.test");
    let notification = EventId::from("$ring:example.org");
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    let _ = app
        .room_list
        .on_diff(ListDiff::Reset(vec![joined("!design:lattice.test")]));

    // The join comes from a toast of a room that is not open: no screen yet, the lobby waits.
    let _ = app.incoming_action(IncomingAction::Join(incoming_call(&design, &notification)));
    assert!(!app.call_screens.contains_key(&design));
    assert!(app.pending_lobby.is_some());
    // Nothing opens while the room is not the open one.
    let _ = app.open_pending_lobby();
    assert!(app.pending_lobby.is_some());

    // The room opens: its screen comes, and the lobby opens once, then the wait is over.
    app.room.open(joined("!design:lattice.test"));
    app.sync_call_screens();
    let _ = app.open_pending_lobby();
    assert!(app.call_screens[&design].in_lobby());
    assert!(app.pending_lobby.is_none());
}

#[test]
fn decline_error_shows_error_toast() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let dm = room("!dm:example.org");
    let notification = EventId::from("$ring:example.org");
    let (mut app, mut endpoint) = app_in_room("!design:lattice.test");
    let _ = drain(&mut endpoint);

    let _ = app.incoming_action(IncomingAction::Decline(incoming_call(&dm, &notification)));
    let request = match drain(&mut endpoint).as_slice() {
        [Command::Calls(CallsCmd::Decline { request, .. })] => *request,
        other => panic!("expected one decline, got {other:?}"),
    };
    let toasts = app.next_toast_id;
    let _ = app.calls_event(&network_error(request));
    // The decline failed: its request is no longer pending, and the error is shown once.
    assert!(app.pending_declines.is_empty());
    assert_eq!(app.next_toast_id, toasts.wrapping_add(1));
}

#[test]
fn join_opens_room_and_lobby_with_intent() {
    let _rt = runtime();
    let _guard = _rt.enter();
    let design = room("!design:lattice.test");
    let notification = EventId::from("$ring:example.org");
    let (mut app, mut endpoint) = app_in_room("!design:lattice.test");
    let _ = drain(&mut endpoint);

    let _ = app.calls_event(&ring_event(&design, &notification, false));
    let mut call = incoming_call(&design, &notification);
    call.intent = CallIntent::Video;
    let _ = app.incoming_action(IncomingAction::Join(call));

    // The lobby opens with the intent of the call; no join goes out before its Join.
    assert!(app.incoming.is_empty());
    assert!(app.call_screens[&design].in_lobby());
    let commands = drain(&mut endpoint);
    assert!(join_intents(&commands).is_empty());
}

/// An app on the shell with the joined rooms `ids` listed and `open` open, and its call screens
/// made.
fn app_with_rooms(open: &str, ids: &[&str]) -> (App, lattice_core::api::CoreEndpoint) {
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    let _ = app
        .room_list
        .on_diff(ListDiff::Reset(ids.iter().map(|id| joined(id)).collect()));
    app.room.open(joined(open));
    app.sync_call_screens();
    (app, endpoint)
}

#[test]
fn pip_shows_a_joined_call_while_another_room_is_open() {
    let a = room("!a:example.org");
    let (mut app, _endpoint) =
        app_with_rooms("!b:example.org", &["!a:example.org", "!b:example.org"]);
    assert!(app.pip_screen().is_none());

    app.call_screens.insert(a.clone(), in_call(&a));
    assert_eq!(
        app.pip_screen().map(|(room, _)| room.clone()),
        Some(a.clone())
    );

    // At most one card: the first joined call in room order.
    let c = room("!c:example.org");
    app.call_screens.insert(c.clone(), in_call(&c));
    assert_eq!(app.pip_screen().map(|(room, _)| room.clone()), Some(a));
}

#[test]
fn pip_hidden_when_the_call_room_is_open() {
    let (a, b) = (room("!a:example.org"), room("!b:example.org"));
    let (mut app, _endpoint) =
        app_with_rooms("!b:example.org", &["!a:example.org", "!b:example.org"]);
    app.call_screens.insert(a.clone(), in_call(&a));
    assert!(app.pip_screen().is_some());

    app.room.open(joined("!a:example.org"));
    app.sync_call_screens();
    assert!(app.pip_screen().is_none());
    assert!(app.call_screens.contains_key(&a));
    assert!(!app.call_screens.contains_key(&b));
}

#[test]
fn pip_hidden_when_not_joined() {
    let a = room("!a:example.org");
    let (mut app, _endpoint) =
        app_with_rooms("!b:example.org", &["!a:example.org", "!b:example.org"]);
    app.call_screens
        .insert(a.clone(), CallScreen::new(a.clone()));
    assert!(app.pip_screen().is_none());

    // A join still pending is not a joined call.
    app.call_screens.insert(a.clone(), pending_join(&a).0);
    assert!(app.pip_screen().is_none());
}

#[test]
fn pip_hidden_outside_the_shell() {
    let a = room("!a:example.org");
    let (mut app, _endpoint) =
        app_with_rooms("!b:example.org", &["!a:example.org", "!b:example.org"]);
    app.call_screens.insert(a.clone(), in_call(&a));
    app.screen = Screen::RoomList;
    assert!(app.pip_screen().is_none());
}

#[test]
fn return_to_call_opens_the_room_of_the_call() {
    let (a, b) = (room("!a:example.org"), room("!b:example.org"));
    let (mut app, _endpoint) =
        app_with_rooms("!b:example.org", &["!a:example.org", "!b:example.org"]);
    app.call_screens.insert(a.clone(), in_call(&a));
    assert!(app.pip_screen().is_some());

    let _ = app.update(Message::CallView(a.clone(), CallMessage::ReturnToCall));
    assert_eq!(app.room.current(), Some(&a));
    assert!(app.pip_screen().is_none());
    assert_ne!(app.room.current(), Some(&b));
}

#[test]
fn shell_view_builds_with_the_pip_over_it() {
    let a = room("!a:example.org");
    let (mut app, _endpoint) =
        app_with_rooms("!b:example.org", &["!a:example.org", "!b:example.org"]);
    app.call_screens.insert(a.clone(), in_call(&a));
    assert!(app.pip_screen().is_some());
    // The card sits over the shell: the view builds with it.
    let _view = app.view();
}
