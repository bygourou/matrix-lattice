//! The call screens of the app (W8): one per joined room whose call the app watches. The open room's
//! screen shows between its header and its timeline. A screen in a call stays when the selection moves on, since the
//! call goes on in the core; the other screens are dropped, and their room unwatched, at once.

use super::*;

use core_api::calls::{
    CallIntent, CallsCmd, CallsEvt, LegacyCallState, LegacyCallVm, LegacyEndReason,
};
use iced::Length;
use iced::widget::container;

use crate::screens::call::{IncomingCall, incoming};
use crate::screens::extras::streamer;

/// An incoming call the app shows: its toast, and the ringtone while it plays.
pub(super) struct IncomingRing {
    /// The account the call rings for.
    pub(super) account: AccountKey,
    /// The toast of the call.
    toast: u64,
    /// The ringtone, once it plays (a direct message ring, not in a call).
    ringtone: Option<Shared<dyn HostPlayback>>,
    /// The ringtone is being started: its playback job is out, its answer not in yet.
    starting: bool,
    /// The toast was closed: no ringtone plays for this ring any more.
    silenced: bool,
}

/// A 1:1 call that rings (W16.9e): its toast, and its ringtone while it plays. It is kept while the
/// call rings; an answer, a decline or an end of the call takes it away.
pub(super) struct LegacyRing {
    /// The account the call rings for.
    account: AccountKey,
    /// The direct message of the call.
    room: RoomId,
    /// The toast of the call.
    toast: u64,
    /// The ringtone, once it plays.
    ringtone: Option<Shared<dyn HostPlayback>>,
    /// The toast was closed: no ringtone plays for this ring any more.
    silenced: bool,
}

/// An answer of the incoming call toast or of its ringtone, routed back to the app.
#[derive(Debug, Clone)]
pub enum IncomingAction {
    /// Joins the call: the lobby of its room opens with the media of the call.
    Join(IncomingCall),
    /// Declines the call: the decline goes to the room.
    Decline(IncomingCall),
    /// An answer to the ring of account `AccountKey`: a join shows that account first (see
    /// [`App::incoming_for`]).
    For(AccountKey, Box<IncomingAction>),
    /// The ringtone of the ring of a notification started, or could not.
    RingtoneStarted(EventId, Result<Shared<dyn HostPlayback>, String>),
    /// Answers the 1:1 call that rings in the room (with the media the caller offers).
    LegacyAnswer(RoomId),
    /// Declines the 1:1 call that rings in the room.
    LegacyReject(RoomId),
    /// The ringtone of the 1:1 call started, or could not.
    LegacyRingtone(Result<Shared<dyn HostPlayback>, String>),
}

/// The core handle as the input of the video frames subscription. Its identity is a constant.
#[derive(Clone)]
pub(super) struct FramesSource {
    pub(super) key: AccountKey,
    pub(super) core: CoreHandle,
}

impl Hash for FramesSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-call-frames".hash(state);
        self.key.hash(state);
    }
}

/// Builder for the video frames subscription (`run_with` needs a fn taking the data). Yields the
/// newest frames each time the core publishes some, and ends when the core is gone.
pub(super) fn frames_sub(source: &FramesSource) -> impl Stream<Item = Message> + use<> {
    let frames = source.core.video_frames();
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
        | CallsEvt::CameraPreview { room, .. }
        | CallsEvt::LegacyCall { room, .. } => Some(room),
        CallsEvt::Pong { .. }
        | CallsEvt::AudioDevices { .. }
        | CallsEvt::AudioSettingsSet { .. }
        | CallsEvt::CameraDeviceSet { .. }
        | CallsEvt::ScreenSources { .. } => None,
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
        let mut cmds = switch_room(
            &mut self.call_screens,
            self.call_room.as_ref(),
            next.as_ref(),
        );
        self.call_room = next;
        // Every screen, the new ones included, knows this device once the session is known.
        let own = self.accounts.active_slot();
        if let (Some(user), Some(device)) = (
            own.and_then(|slot| slot.user.as_ref()),
            own.and_then(|slot| slot.device.as_ref()),
        ) {
            for screen in self.call_screens.values_mut() {
                screen.set_own(user.clone(), device.clone());
            }
        }
        // Each screen shows the encryption of its room, from the room's summary.
        for (room, screen) in self.call_screens.iter_mut() {
            let encrypted = self
                .room_list
                .rooms()
                .iter()
                .any(|summary| &summary.id == room && summary.is_encrypted);
            screen.set_encrypted(encrypted);
        }
        // Without a LiveKit focus the header keeps only the legacy pair call, and the
        // banner offers no group join (see `ServerCapabilities::livekit_focus`).
        let group_calls = self.capabilities.is_none_or(|caps| caps.livekit_focus);
        self.room.set_group_calls(group_calls);
        for screen in self.call_screens.values_mut() {
            screen.set_livekit_focus(group_calls);
        }
        // The open room's tiles show a group call start as ended once nobody is in the call.
        let live = self
            .call_room
            .as_ref()
            .and_then(|room| self.call_screens.get(room))
            .and_then(CallScreen::group_call_live);
        self.room.tiles.set_group_call_live(live);
        let covered = self.lock.covers();
        for screen in self.call_screens.values_mut() {
            screen.set_covered(covered);
            cmds.extend(screen.take_outbox());
        }
        for cmd in cmds {
            self.send(cmd);
        }
    }

    /// Starts a call of the open room (the header's voice or video button): its screen opens the
    /// lobby for `intent`, and the join is sent from there. Nothing happens without an open room and
    /// its screen, or while this device is in that call or joining it.
    ///
    /// In a direct message of two joined members with no group call running, the call is a 1:1 call
    /// (`m.call.*`), as in Element. Any other room, a direct message with more members included,
    /// starts a group call.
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
        let group_call = screen.has_call();
        if self.room.is_pair() && !group_call {
            let video = matches!(intent, CallIntent::Video);
            let request = RequestId::next();
            self.send(Command::Calls(CallsCmd::PlaceLegacyCall {
                request,
                room,
                video,
            }));
            return Task::none();
        }
        // A group call cannot be joined without a LiveKit focus: the buttons hide then,
        // and this keeps a stray click (a pair message with a group call running) inert
        // instead of opening a lobby whose join must fail.
        if self.capabilities.is_some_and(|caps| !caps.livekit_focus) {
            return Task::none();
        }
        self.call_view_message(room, CallMessage::OpenLobby(intent))
    }

    /// Applies a core event to the call screens: a calls event goes to the screen of its room, an
    /// error to every screen (each one matches its own request). Their commands are sent. A call
    /// that ended outside the open room drops that room's screen. A stray camera preview is turned
    /// off again. A ring shows its incoming call; a decline answer is matched to its request.
    pub(super) fn calls_event(&mut self, event: &Event) -> Task<Message> {
        let mut tasks = Vec::new();
        match event {
            Event::Calls(CallsEvt::Ringing {
                room,
                notification,
                intent,
                ring,
                ..
            }) => {
                let key = self.shown_key();
                tasks.push(self.ringing(key, room, notification, intent.clone(), *ring));
            }
            Event::Calls(CallsEvt::RingingEnded { notification, .. }) => {
                tasks.push(self.ring_ended(notification));
            }
            Event::Calls(CallsEvt::Declined { request, .. }) => {
                self.pending_declines.remove(request);
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.pending_declines.remove(request) => {
                self.error_toast(t!("w8-call-decline-failed"));
            }
            // Only the core's own changes of a 1:1 call ring or end it: an answer to a command has
            // its request and reaches the screen of its room below.
            Event::Calls(CallsEvt::LegacyCall {
                room,
                call,
                request: None,
            }) => {
                tasks.push(self.legacy_changed(room, call.as_ref()));
            }
            _ => {}
        }
        // A 1:1 call has a screen of its room from its first event (a ring, in a room not open).
        if let Event::Calls(CallsEvt::LegacyCall {
            room,
            call: Some(_),
            ..
        }) = event
            && !self.call_screens.contains_key(room)
        {
            self.call_screens
                .insert(room.clone(), CallScreen::new(room.clone()));
            let watch = Command::Calls(CallsCmd::WatchRoom { room: room.clone() });
            self.send(watch);
        }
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
        // A 1:1 call that ended leaves its room's screen too, unless the room is the open one.
        if let Event::Calls(CallsEvt::LegacyCall {
            room,
            call: Some(call),
            ..
        }) = event
            && matches!(call.state, LegacyCallState::Ended(_))
        {
            cmds.extend(drop_ended(
                &mut self.call_screens,
                self.call_room.as_ref(),
                room,
            ));
        }
        for cmd in cmds {
            self.send(cmd);
        }
        Task::batch(tasks)
    }

    /// Shows the incoming call of a ring or a notification: its sticky toast, and the ringtone for a
    /// direct message ring this device is not in a call for. A call already shown is not shown again.
    pub(super) fn ringing(
        &mut self,
        key: AccountKey,
        room: &RoomId,
        notification: &EventId,
        intent: CallIntent,
        ring: bool,
    ) -> Task<Message> {
        if self.incoming.contains_key(notification) {
            return Task::none();
        }
        let call = IncomingCall {
            room: room.clone(),
            room_name: self.ring_title(key, room),
            notification: notification.clone(),
            intent,
            ring,
        };
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let answer = |action: IncomingAction| {
            Message::ToastAction(
                id,
                Box::new(Message::IncomingCall(IncomingAction::For(
                    key,
                    Box::new(action),
                ))),
            )
        };
        let join = answer(IncomingAction::Join(call.clone()));
        let decline = answer(IncomingAction::Decline(call.clone()));
        self.shell
            .push_toast(incoming::toast(id, &call, join, decline));
        let in_call = self.call_screens.values().any(CallScreen::holds_call);
        // One ringtone at a time: a ring while another one plays or starts stays silent.
        let other_ringing = self
            .incoming
            .values()
            .any(|other| other.starting || other.ringtone.is_some());
        self.incoming.insert(
            notification.clone(),
            IncomingRing {
                account: key,
                toast: id,
                ringtone: None,
                starting: false,
                silenced: false,
            },
        );
        if !ring || in_call || other_ringing {
            return Task::none();
        }
        if let Some(ring) = self.incoming.get_mut(notification) {
            ring.starting = true;
        }
        let play = self.host.play_audio.clone();
        let job =
            tokio::task::spawn_blocking(move || play(incoming::ringtone_wav()).map(Shared::new));
        let notification = notification.clone();
        Task::perform(
            async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
            move |result| {
                Message::IncomingCall(IncomingAction::RingtoneStarted(notification, result))
            },
        )
    }

    /// Forgets the incoming call of `notification` and stops its ringtone. Returns its toast.
    fn end_ring(&mut self, notification: &EventId) -> Option<u64> {
        let ring = self.incoming.remove(notification)?;
        if let Some(player) = ring.ringtone {
            stop_host_player(&player);
        }
        Some(ring.toast)
    }

    /// Dismisses the toast `id`.
    fn dismiss_toast(&mut self, id: u64) -> Task<Message> {
        self.shell
            .update(screens::shell::Message::DismissToast(id))
            .map(Message::from)
    }

    /// The ring of `notification` is over: its toast goes and its ringtone stops.
    pub(super) fn ring_ended(&mut self, notification: &EventId) -> Task<Message> {
        match self.end_ring(notification) {
            Some(id) => self.dismiss_toast(id),
            None => Task::none(),
        }
    }

    /// The title of an incoming call's room in its toast. A call of another account names the
    /// account after the room.
    fn ring_title(&self, key: AccountKey, room: &RoomId) -> String {
        let name = self.room_name_of(key, room);
        if self.shows_rooms(key) {
            return name;
        }
        let name = if self.hides_names_of(key) {
            streamer::MASK.to_owned()
        } else {
            name
        };
        let (label, _) = self.account_label(key);
        if label.is_empty() {
            name
        } else {
            t!(
                "w14-ring-title",
                room = name.as_str(),
                account = label.as_str()
            )
        }
    }

    /// Answers the ring of account `key`. A join shows that account first, and does nothing when the
    /// switch is refused. A decline goes to its room, without a switch.
    fn incoming_for(&mut self, key: AccountKey, action: IncomingAction) -> Task<Message> {
        match action {
            IncomingAction::Join(call) => {
                if self.accounts.active == Some(key) {
                    return self.join_incoming(call);
                }
                let switched = self.switch_account(key);
                if self.accounts.active != Some(key) {
                    return Task::none();
                }
                // The join waits for the account's restore: its core has not answered yet, and the
                // join sends commands to it (see `App::open_pending_join`).
                self.pending_join = Some((key, call));
                switched
            }
            IncomingAction::Decline(call) => self.decline_incoming(key, call),
            other => self.incoming_action(other),
        }
    }

    /// Answers the incoming call toast or its ringtone.
    pub(super) fn incoming_action(&mut self, action: IncomingAction) -> Task<Message> {
        match action {
            IncomingAction::Join(call) => self.join_incoming(call),
            IncomingAction::Decline(call) => {
                let key = self.shown_key();
                self.decline_incoming(key, call)
            }
            IncomingAction::For(key, action) => self.incoming_for(key, *action),
            IncomingAction::RingtoneStarted(notification, result) => {
                self.ringtone_started(&notification, result);
                Task::none()
            }
            IncomingAction::LegacyAnswer(room) => self.legacy_answer(room),
            IncomingAction::LegacyReject(room) => self.legacy_reject(room),
            IncomingAction::LegacyRingtone(result) => {
                self.legacy_ringtone(result);
                Task::none()
            }
        }
    }

    /// Joins the incoming call: the ring is over, the room opens and its lobby opens for the media of
    /// the call. A room whose screen is in a call gets no lobby.
    fn join_incoming(&mut self, call: IncomingCall) -> Task<Message> {
        let _ = self.end_ring(&call.notification);
        let room = call.room.clone();
        let open = if self.room.current() == Some(&room) {
            Task::none()
        } else {
            self.open_room(&room)
        };
        // Without a LiveKit focus the join cannot succeed: open the room, offer no lobby.
        // (A screen already in the call is untouched: `holds_call` keeps its view.)
        let no_focus = self.capabilities.is_some_and(|caps| !caps.livekit_focus);
        let lobby = if no_focus {
            Task::none()
        } else {
            match self.call_screens.get(&room).map(CallScreen::holds_call) {
                Some(true) => Task::none(),
                Some(false) => {
                    self.call_view_message(room.clone(), CallMessage::OpenLobby(call.intent))
                }
                None => {
                    // The screen comes with the open room, at the end of the update: the lobby waits.
                    self.pending_lobby = Some((room, call.intent));
                    Task::none()
                }
            }
        };
        Task::batch([open, lobby])
    }

    /// Does the join of another account's ring once that account is shown (its restore answered and
    /// the shell is up). A switch away from it in the meantime drops the join (see `App::activate`).
    pub(super) fn open_pending_join(&mut self) -> Task<Message> {
        let Some((key, _)) = self.pending_join.as_ref() else {
            return Task::none();
        };
        if self.accounts.active != Some(*key) || !self.accounts.routes(*key) {
            return Task::none();
        }
        match self.pending_join.take() {
            Some((_, call)) => self.join_incoming(call),
            None => Task::none(),
        }
    }

    /// Opens the lobby that a join waited for, once the screen of its room exists and the room is
    /// the open one. A lobby whose room was left for another open room is dropped. Called after each
    /// update, the screens being in place then.
    pub(super) fn open_pending_lobby(&mut self) -> Task<Message> {
        let Some((room, intent)) = self.pending_lobby.clone() else {
            return Task::none();
        };
        match self.call_room.as_ref() {
            // The room is not open yet: the lobby keeps waiting.
            None => Task::none(),
            Some(open) if *open != room => {
                self.pending_lobby = None;
                Task::none()
            }
            Some(_) => {
                if !self.call_screens.contains_key(&room) {
                    return Task::none();
                }
                self.pending_lobby = None;
                if self.call_screens[&room].holds_call() {
                    return Task::none();
                }
                self.call_view_message(room, CallMessage::OpenLobby(intent))
            }
        }
    }

    /// Declines the incoming call: the ring is over, its toast goes, and the decline is sent to the
    /// room. An error of that decline is shown.
    fn decline_incoming(&mut self, key: AccountKey, call: IncomingCall) -> Task<Message> {
        let toast = self.end_ring(&call.notification);
        let request = RequestId::next();
        self.pending_declines.insert(request);
        self.send_to(
            key,
            Command::Calls(CallsCmd::Decline {
                request,
                room: call.room,
                notification: call.notification,
            }),
        );
        match toast {
            Some(id) => self.dismiss_toast(id),
            None => Task::none(),
        }
    }

    /// A 1:1 call changed in `room`. A call that rings shows its toast and plays the ringtone; a call
    /// that ended shows why (the reasons the user did not cause); any other state, or none, takes the
    /// ring away: it was answered, declined, or ended.
    fn legacy_changed(&mut self, room: &RoomId, call: Option<&LegacyCallVm>) -> Task<Message> {
        let Some(call) = call else {
            return self.end_legacy_ring(room);
        };
        match &call.state {
            LegacyCallState::Ringing => self.legacy_ring_shown(room, call.video),
            LegacyCallState::Ended(reason) => {
                let task = self.end_legacy_ring(room);
                self.legacy_end_toast(*reason);
                task
            }
            _ => self.end_legacy_ring(room),
        }
    }

    /// Shows the toast of the 1:1 call that rings in `room` and starts its ringtone. A ring already
    /// shown for `room` is not shown again; another room's ring is replaced.
    fn legacy_ring_shown(&mut self, room: &RoomId, video: bool) -> Task<Message> {
        if self
            .legacy_ring
            .as_ref()
            .is_some_and(|ring| ring.room == *room)
        {
            return Task::none();
        }
        let replaced = match self.legacy_ring.as_ref().map(|ring| ring.room.clone()) {
            Some(other) => self.end_legacy_ring(&other),
            None => Task::none(),
        };
        let account = self.shown_key();
        let name = self.room_name_of(account, room);
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let answer = Message::ToastAction(
            id,
            Box::new(Message::IncomingCall(IncomingAction::LegacyAnswer(
                room.clone(),
            ))),
        );
        let reject = Message::ToastAction(
            id,
            Box::new(Message::IncomingCall(IncomingAction::LegacyReject(
                room.clone(),
            ))),
        );
        self.shell
            .push_toast(incoming::legacy_toast(id, &name, video, answer, reject));
        self.legacy_ring = Some(LegacyRing {
            account,
            room: room.clone(),
            toast: id,
            ringtone: None,
            silenced: false,
        });
        let play = self.host.play_audio.clone();
        let job =
            tokio::task::spawn_blocking(move || play(incoming::ringtone_wav()).map(Shared::new));
        let ringtone = Task::perform(
            async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
            |result| Message::IncomingCall(IncomingAction::LegacyRingtone(result)),
        );
        Task::batch([replaced, ringtone])
    }

    /// Takes away the ring of the 1:1 call in `room`, if one shows: its toast goes, its ringtone
    /// stops.
    fn end_legacy_ring(&mut self, room: &RoomId) -> Task<Message> {
        if !self
            .legacy_ring
            .as_ref()
            .is_some_and(|ring| ring.room == *room)
        {
            return Task::none();
        }
        let Some(ring) = self.legacy_ring.take() else {
            return Task::none();
        };
        if let Some(player) = ring.ringtone {
            stop_host_player(&player);
        }
        self.dismiss_toast(ring.toast)
    }

    /// Shows why a 1:1 call ended, when the user did not end it: busy, no answer, answered on another
    /// device, or a failed media.
    fn legacy_end_toast(&mut self, reason: LegacyEndReason) {
        match reason {
            LegacyEndReason::Busy => self.info_toast(t!("w16-voip-ended-busy")),
            LegacyEndReason::NoAnswer => self.info_toast(t!("w16-voip-ended-no-answer")),
            LegacyEndReason::AnsweredElsewhere => {
                self.info_toast(t!("w16-voip-ended-answered-elsewhere"));
            }
            LegacyEndReason::Failed => {
                // An error toast stays until dismissed by default: this one goes on its own.
                let id = self.next_toast_id;
                self.next_toast_id = self.next_toast_id.wrapping_add(1);
                let toast = Toast::<Message>::new(id, Kind::Error, t!("w16-voip-ended-failed"))
                    .duration(Some(std::time::Duration::from_secs(8)));
                self.shell.push_toast(toast);
            }
            LegacyEndReason::Hangup | LegacyEndReason::Rejected => {}
        }
    }

    /// Answers the 1:1 call that rings in `room`: its toast goes, and the room opens. The answer is
    /// the core's; the call view follows its state.
    fn legacy_answer(&mut self, room: RoomId) -> Task<Message> {
        let dismissed = self.end_legacy_ring(&room);
        let open = if self.room.current() == Some(&room) {
            Task::none()
        } else {
            self.open_room(&room)
        };
        let request = RequestId::next();
        self.send(Command::Calls(CallsCmd::AnswerLegacyCall { request, room }));
        Task::batch([dismissed, open])
    }

    /// Declines the 1:1 call that rings in `room`: its toast goes, and the decline goes to the core.
    fn legacy_reject(&mut self, room: RoomId) -> Task<Message> {
        let dismissed = self.end_legacy_ring(&room);
        let request = RequestId::next();
        self.send(Command::Calls(CallsCmd::RejectLegacyCall { request, room }));
        dismissed
    }

    /// Keeps the ringtone of the 1:1 call that started. It stops at once when the ring is over or its
    /// toast was closed since.
    fn legacy_ringtone(&mut self, result: Result<Shared<dyn HostPlayback>, String>) {
        let player = match result {
            Ok(player) => player,
            Err(err) => {
                tracing::warn!(error = %err, "the ringtone of a 1:1 call could not play");
                return;
            }
        };
        match self.legacy_ring.as_mut() {
            Some(ring) if !ring.silenced && ring.ringtone.is_none() => {
                ring.ringtone = Some(player);
            }
            _ => stop_host_player(&player),
        }
    }

    /// Keeps the ringtone that started for the ring of `notification`. It stops at once when the
    /// ring is over or its toast was closed since.
    fn ringtone_started(
        &mut self,
        notification: &EventId,
        result: Result<Shared<dyn HostPlayback>, String>,
    ) {
        let player = match result {
            Ok(player) => player,
            Err(err) => {
                tracing::warn!(error = %err, "the ringtone of an incoming call could not play");
                return;
            }
        };
        match self.incoming.get_mut(notification) {
            Some(ring) if !ring.silenced && ring.ringtone.is_none() => {
                ring.starting = false;
                ring.ringtone = Some(player);
            }
            _ => stop_host_player(&player),
        }
    }

    /// The toast `id` was closed: the ring it shows stays known (it does not ring again), but its
    /// ringtone stops and does not start.
    pub(super) fn silence_toast(&mut self, id: u64) {
        if let Some(ring) = self.legacy_ring.as_mut().filter(|ring| ring.toast == id) {
            ring.silenced = true;
            if let Some(player) = ring.ringtone.take() {
                stop_host_player(&player);
            }
        }
        for ring in self.incoming.values_mut().filter(|ring| ring.toast == id) {
            ring.silenced = true;
            if let Some(player) = ring.ringtone.take() {
                stop_host_player(&player);
            }
        }
    }

    /// Stops the ringtone of every incoming call. The calls stay: they can be answered.
    pub(super) fn silence_rings(&mut self) {
        let toasts: Vec<u64> = self
            .incoming
            .values()
            .map(|ring| ring.toast)
            .chain(self.legacy_ring.as_ref().map(|ring| ring.toast))
            .collect();
        for toast in toasts {
            self.silence_toast(toast);
        }
    }

    /// The account `key` is signed out: its incoming calls go (their toasts are dismissed, their
    /// ringtones stop).
    pub(super) fn drop_incoming_of(&mut self, key: AccountKey) -> Task<Message> {
        let notifications: Vec<EventId> = self
            .incoming
            .iter()
            .filter(|(_, ring)| ring.account == key)
            .map(|(notification, _)| notification.clone())
            .collect();
        let mut tasks = Vec::new();
        for notification in notifications {
            if let Some(id) = self.end_ring(&notification) {
                tasks.push(self.dismiss_toast(id));
            }
        }
        if let Some(room) = self
            .legacy_ring
            .as_ref()
            .filter(|ring| ring.account == key)
            .map(|ring| ring.room.clone())
        {
            tasks.push(self.end_legacy_ring(&room));
        }
        Task::batch(tasks)
    }

    /// The account is gone: the incoming calls and the declines of it are forgotten, their ringtones
    /// stop.
    pub(super) fn clear_incoming(&mut self) {
        for ring in std::mem::take(&mut self.incoming).into_values() {
            if let Some(player) = ring.ringtone {
                stop_host_player(&player);
            }
        }
        if let Some(ring) = self.legacy_ring.take()
            && let Some(player) = ring.ringtone
        {
            stop_host_player(&player);
        }
        self.pending_declines.clear();
        self.pending_lobby = None;
    }

    /// Handles a message of the call screen of `room`: the screen updates, and its commands are
    /// sent. The task of the screen comes back as messages of the same room.
    pub(super) fn call_view_message(
        &mut self,
        room: RoomId,
        message: CallMessage,
    ) -> Task<Message> {
        // The picture-in-picture card of the call opens its room, as a room-list row does.
        if matches!(message, CallMessage::ReturnToCall) {
            return self.open_room(&room);
        }
        // The share of the card opens the room too: the share picker is drawn in the call view.
        let open = (matches!(message, CallMessage::OpenScreenPicker)
            && self.room.current() != Some(&room))
        .then(|| self.open_room(&room));
        let Some(screen) = self.call_screens.get_mut(&room) else {
            return open.unwrap_or_else(Task::none);
        };
        let task = screen
            .update(message)
            .map(move |m| Message::CallView(room.clone(), m));
        let cmds = screen.take_outbox();
        for cmd in cmds {
            self.send(cmd);
        }
        match open {
            Some(open) => Task::batch([open, task]),
            None => task,
        }
    }

    /// The call the picture-in-picture card shows: the first joined call (in room order) whose room
    /// is not the open one, while the shell shows. At most one card; `None` otherwise.
    pub(super) fn pip_screen(&self) -> Option<(&RoomId, &CallScreen)> {
        if self.screen != Screen::Shell {
            return None;
        }
        let open = self.room.current();
        self.call_screens
            .iter()
            .find(|(room, screen)| screen.in_call() && Some(*room) != open)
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

    /// The call view of the open room, for the room pane: between its header and its timeline. In a
    /// call, or with its lobby open, it takes 3 parts of the height and the timeline 2; with a call
    /// this device is not in, it is its natural height. `None` otherwise.
    pub(super) fn open_call_view(&self) -> Option<Element<'_, Message>> {
        let id = self.room.current()?;
        let screen = self.call_screens.get(id)?;
        if screen.in_call() || screen.in_lobby() {
            let view = screen.view().map(move |m| Message::CallView(id.clone(), m));
            Some(container(view).height(Length::FillPortion(3)).into())
        } else if screen.has_call() {
            Some(screen.view().map(move |m| Message::CallView(id.clone(), m)))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests;
