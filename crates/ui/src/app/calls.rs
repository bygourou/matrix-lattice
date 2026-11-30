//! The call screens of the app (W8): one per joined room whose call the app watches. The open room's
//! screen shows between its header and its timeline. A screen in a call stays when the selection moves on, since the
//! call goes on in the core; the other screens are dropped, and their room unwatched, at once.

use super::*;

use iced::Length;
use iced::widget::container;
use lattice_core::api::calls::{
    CallIntent, CallsCmd, CallsEvt, LegacyCallState, LegacyCallVm, LegacyEndReason,
};

use crate::screens::call::{IncomingCall, incoming};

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
        let cmds = switch_room(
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
        // The open room's tiles show a group call start as ended once nobody is in the call.
        let live = self
            .call_room
            .as_ref()
            .and_then(|room| self.call_screens.get(room))
            .and_then(CallScreen::group_call_live);
        self.room.tiles.set_group_call_live(live);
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
            .map(Message::Shell)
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
        let lobby = match self.call_screens.get(&room).map(CallScreen::holds_call) {
            Some(true) => Task::none(),
            Some(false) => {
                self.call_view_message(room.clone(), CallMessage::OpenLobby(call.intent))
            }
            None => {
                // The screen comes with the open room, at the end of the update: the lobby waits.
                self.pending_lobby = Some((room, call.intent));
                Task::none()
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
                let toast = Toast::new(id, Kind::Error, t!("w16-voip-ended-failed"))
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
mod tests {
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
}
