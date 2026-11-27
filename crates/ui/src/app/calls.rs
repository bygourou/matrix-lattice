//! The call screens of the app (W8): one per joined room whose call the app watches. The open room's
//! screen shows above its timeline. A screen in a call stays when the selection moves on, since the
//! call goes on in the core; the other screens are dropped, and their room unwatched, at once.

use super::*;

use iced::Length;
use iced::widget::{column, container};
use lattice_core::api::calls::{CallIntent, CallsCmd, CallsEvt};

/// The core handle as the input of the video frames subscription. Its identity is a constant.
#[derive(Clone)]
pub(super) struct FramesSource(pub(super) CoreHandle);

impl Hash for FramesSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-call-frames".hash(state);
    }
}

/// Builder for the video frames subscription (`run_with` needs a fn taking the data). Yields the
/// newest frames each time the core publishes some, and ends when the core is gone.
pub(super) fn frames_sub(source: &FramesSource) -> impl Stream<Item = Message> + use<> {
    let frames = source.0.video_frames();
    stream::unfold(frames, |mut frames| async move {
        frames.changed().await.ok()?;
        let newest = frames.borrow().clone();
        Some((Message::CallFrames(newest), frames))
    })
}

/// Drops the screen of `room` unless a call runs in it (or is being joined), and returns the
/// commands for it: its lobby is cancelled first (so its camera preview stops), then the room is
/// unwatched. A screen in a call stays: its call goes on in the core.
fn forget(screens: &mut BTreeMap<RoomId, CallScreen>, room: &RoomId) -> Vec<Command> {
    if screens.get(room).is_none_or(|screen| screen.holds_call()) {
        return Vec::new();
    }
    let Some(mut screen) = screens.remove(room) else {
        return Vec::new();
    };
    let _ = screen.update(CallMessage::CancelLobby);
    let mut cmds = screen.take_outbox();
    cmds.push(Command::Calls(CallsCmd::UnwatchRoom { room: room.clone() }));
    cmds
}

/// The open room moves from `prev` to `next` (joined rooms, or `None`). The new room gets its
/// screen and is watched; the previous room is forgotten unless a call runs in it. Returns the
/// commands to send.
fn switch_room(
    screens: &mut BTreeMap<RoomId, CallScreen>,
    prev: Option<&RoomId>,
    next: Option<&RoomId>,
) -> Vec<Command> {
    let mut cmds = Vec::new();
    if let Some(prev) = prev.filter(|prev| Some(*prev) != next) {
        cmds.extend(forget(screens, prev));
    }
    if let Some(next) = next
        && !screens.contains_key(next)
    {
        screens.insert(next.clone(), CallScreen::new(next.clone()));
        cmds.push(Command::Calls(CallsCmd::WatchRoom { room: next.clone() }));
    }
    cmds
}

/// The call of `room` ended (the core left it on its own, or this device left it). The screen of a
/// room that is not the open one is dropped; the open room keeps its screen. Returns the commands
/// to send.
fn drop_ended(
    screens: &mut BTreeMap<RoomId, CallScreen>,
    selected: Option<&RoomId>,
    room: &RoomId,
) -> Vec<Command> {
    if selected == Some(room) {
        return Vec::new();
    }
    forget(screens, room)
}

/// The room a calls event is about; `None` for the answers that name no room.
fn calls_room(evt: &CallsEvt) -> Option<&RoomId> {
    match evt {
        CallsEvt::RoomCall { room, .. }
        | CallsEvt::Joined { room, .. }
        | CallsEvt::Left { room, .. }
        | CallsEvt::Ringing { room, .. }
        | CallsEvt::RingingEnded { room, .. }
        | CallsEvt::Declined { room, .. }
        | CallsEvt::LocalMedia { room, .. }
        | CallsEvt::ParticipantChanged { room, .. }
        | CallsEvt::ParticipantLeft { room, .. }
        | CallsEvt::Speakers { room, .. }
        | CallsEvt::CameraPreview { room, .. } => Some(room),
        CallsEvt::Pong { .. }
        | CallsEvt::AudioDevices { .. }
        | CallsEvt::AudioSettingsSet { .. }
        | CallsEvt::CameraDeviceSet { .. } => None,
    }
}

/// The camera preview of `event` that no lobby wants: an answer that turned the camera on for a
/// lobby closed since, or whose camera was turned off since. Returns its room. The core runs each
/// camera command on its own, so an "on" answer can arrive after the "off" that cancelled it.
fn stray_preview(screens: &BTreeMap<RoomId, CallScreen>, event: &Event) -> Option<RoomId> {
    let Event::Calls(CallsEvt::CameraPreview { room, on: true, .. }) = event else {
        return None;
    };
    let wanted = screens
        .get(room)
        .is_some_and(CallScreen::lobby_wants_camera);
    (!wanted).then(|| room.clone())
}

/// Gives a core event to the screens it concerns: a calls event to the screen of its room, an error
/// and the room-less answers (the device lists, the settings, the camera) to every screen (each one
/// matches its own request). Returns the commands the screens queued.
fn route_event(screens: &mut BTreeMap<RoomId, CallScreen>, event: &Event) -> Vec<Command> {
    let room = match event {
        Event::Calls(evt) => calls_room(evt),
        _ => None,
    };
    let to_all =
        matches!(event, Event::Error { .. }) || matches!(event, Event::Calls(_) if room.is_none());
    let mut cmds = Vec::new();
    for (id, screen) in screens.iter_mut() {
        if to_all || room == Some(id) {
            screen.on_event(event);
            cmds.extend(screen.take_outbox());
        }
    }
    cmds
}

impl App {
    /// The room the call screens follow: the open room, when the shell shows it and it is joined.
    fn call_room_now(&self) -> Option<RoomId> {
        if self.screen != Screen::Shell {
            return None;
        }
        let room = self.room.current()?;
        self.room_list
            .rooms()
            .iter()
            .any(|summary| &summary.id == room && summary.membership == Membership::Joined)
            .then(|| room.clone())
    }

    /// Brings the call screens to the room the call screens follow (see [`switch_room`]). Runs after
    /// each update, so a room that becomes joined while open gets its screen.
    pub(super) fn sync_call_screens(&mut self) {
        let next = self.call_room_now();
        let cmds = switch_room(
            &mut self.call_screens,
            self.call_room.as_ref(),
            next.as_ref(),
        );
        self.call_room = next;
        // Every screen, the new ones included, knows this device once the session is known.
        if let (Some(user), Some(device)) = (self.own_user.as_ref(), self.own_device.as_ref()) {
            for screen in self.call_screens.values_mut() {
                screen.set_own(user.clone(), device.clone());
            }
        }
        for cmd in cmds {
            self.send(cmd);
        }
    }

    /// Starts a call of the open room (the header's voice or video button): its screen opens the
    /// lobby for `intent`, and the join is sent from there. Nothing happens without an open room and
    /// its screen, or while this device is in that call or joining it.
    pub(super) fn start_call(&mut self, intent: CallIntent) -> Task<Message> {
        let Some(room) = self.room.current().cloned() else {
            return Task::none();
        };
        let Some(screen) = self.call_screens.get(&room) else {
            return Task::none();
        };
        if screen.holds_call() {
            return Task::none();
        }
        self.call_view_message(room, CallMessage::OpenLobby(intent))
    }

    /// Applies a core event to the call screens: a calls event goes to the screen of its room, an
    /// error to every screen (each one matches its own request). Their commands are sent. A call
    /// that ended outside the open room drops that room's screen. A stray camera preview is turned
    /// off again.
    pub(super) fn calls_event(&mut self, event: &Event) {
        let mut cmds = Vec::new();
        if let Some(room) = stray_preview(&self.call_screens, event) {
            cmds.push(Command::Calls(CallsCmd::SetCameraOn {
                request: RequestId::next(),
                room,
                on: false,
            }));
        }
        cmds.extend(route_event(&mut self.call_screens, event));
        if let Event::Calls(CallsEvt::Left { room, .. }) = event {
            cmds.extend(drop_ended(
                &mut self.call_screens,
                self.call_room.as_ref(),
                room,
            ));
        }
        for cmd in cmds {
            self.send(cmd);
        }
    }

    /// Handles a message of the call screen of `room`: the screen updates, and its commands are
    /// sent. The task of the screen comes back as messages of the same room.
    pub(super) fn call_view_message(
        &mut self,
        room: RoomId,
        message: CallMessage,
    ) -> Task<Message> {
        let Some(screen) = self.call_screens.get_mut(&room) else {
            return Task::none();
        };
        let task = screen
            .update(message)
            .map(move |m| Message::CallView(room.clone(), m));
        let cmds = screen.take_outbox();
        for cmd in cmds {
            self.send(cmd);
        }
        task
    }

    /// The newest video frames: every screen that wants frames (in a call, or with its lobby's camera
    /// on) takes them, and keeps those of its room.
    pub(super) fn call_frames(&mut self, frames: VideoFrames) {
        for screen in self
            .call_screens
            .values_mut()
            .filter(|screen| screen.wants_frames())
        {
            let _ = screen.update(CallMessage::Frames(frames.clone()));
        }
    }

    /// The room pane with the call of the open room. In a call, or with its lobby open, the call view
    /// takes 3 parts of the pane and the room 2; with a call this device is not in, its banner sits
    /// above the room; otherwise the room is alone.
    pub(super) fn with_call<'a>(&'a self, room: Element<'a, Message>) -> Element<'a, Message> {
        let Some(id) = self.room.current() else {
            return room;
        };
        let Some(screen) = self.call_screens.get(id) else {
            return room;
        };
        let view = screen.view().map(move |m| Message::CallView(id.clone(), m));
        if screen.in_call() || screen.in_lobby() {
            column![
                container(view).height(Length::FillPortion(3)),
                container(room).height(Length::FillPortion(2)),
            ]
            .height(Length::Fill)
            .into()
        } else if screen.has_call() {
            column![view, room].height(Length::Fill).into()
        } else {
            room
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::{Area, ErrorKind};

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
            commands.iter().any(|command| matches!(
                command,
                Command::Calls(CallsCmd::ListAudioDevices { .. })
            ))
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
        app.calls_event(&Event::Calls(CallsEvt::CameraPreview {
            request: preview,
            room: design.clone(),
            on: true,
        }));
        assert!(drain(&mut endpoint).is_empty());

        // The lobby is cancelled, then the "on" answer of an older request comes late: it is turned
        // off again.
        let _ = app.call_view_message(design.clone(), CallMessage::CancelLobby);
        let _ = drain(&mut endpoint);
        app.calls_event(&Event::Calls(CallsEvt::CameraPreview {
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
}
