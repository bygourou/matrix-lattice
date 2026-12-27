//! Call view (W8).
//!
//! The stub `State` and `Message` below are the screen the app holds; they stay as they are until
//! the app is wired. The call screen of task 8.4a-1 (the banner of a call this device is not in,
//! and the in-call view once it joined) is [`CallScreen`], with its messages [`CallMessage`].
//!
//! Like the server-info reference slice, [`CallScreen`] never talks to the core. `update` queues
//! [`Command`]s, the app sends what [`CallScreen::take_outbox`] returns, and the core's events come
//! back to [`CallScreen::on_event`].

pub mod incoming;
mod legacy;
mod lobby;
pub mod pip;
mod tiles;
mod view;

pub use incoming::IncomingCall;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use core_api::calls::{
    CallIntent, CallParticipantVm, CallsCmd, CallsEvt, LegacyCallState, LegacyCallVm, LocalMediaVm,
    RoomCallVm, ScreenSourceInfo, VideoFrames, VideoKey,
};
use core_api::{Command, DeviceId, Event, RequestId, RoomId, UserId};
use iced::Element;
use iced::Task;
use iced::widget::Column;
use iced::widget::image::Handle;

use crate::t;

/// Screen state.
#[derive(Debug, Default)]
pub struct State;

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {}

/// The local media of a device that is not in a call: nothing on, nothing shared.
fn no_media() -> LocalMediaVm {
    LocalMediaVm {
        audio_available: false,
        mic_muted: false,
        camera_on: false,
        screen_sharing: false,
        screen_share_available: false,
    }
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {}
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        Column::new().into()
    }
}

/// How the in-call view lays out its tiles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CallLayout {
    /// Every tile in a grid of the same size.
    #[default]
    Grid,
    /// The focused tile large, the others in a strip below it.
    Spotlight,
}

/// The call of one room, as this device sees it.
#[derive(Debug)]
pub struct CallScreen {
    /// The room of the call.
    room: RoomId,
    /// The user of this device, once the app set it (the avatar of the local tile).
    own_user: Option<UserId>,
    /// Whether the room is end-to-end encrypted, as the app set it from the room's summary.
    encrypted: bool,
    /// Whether the homeserver advertises a LiveKit focus for group calls, as the app set
    /// it from the announced capabilities. `true` while unknown. Without a focus the
    /// banner offers no join: joining would fail at the focus discovery.
    livekit_focus: bool,
    /// The LiveKit identity of this device (`@user:server:DEVICE`), once the app set it: the key of
    /// its camera frames and its name among the speakers.
    own_identity: Option<String>,
    /// The call of the room, `None` when nobody is in it.
    call: Option<RoomCallVm>,
    /// Whether the core has said what the room's call is (the first `RoomCall` came).
    call_known: bool,
    /// The 1:1 call of the room, as the core last sent it (`None` when there is none).
    legacy: Option<LegacyCallVm>,
    /// When the 1:1 call connected: its duration counts from then.
    connected_since: Option<Instant>,
    /// The camera command of the 1:1 call waiting for its answer: a failure is shown.
    legacy_camera: Option<RequestId>,
    /// Whether this device is in the call.
    joined: bool,
    /// The join waiting for its answer.
    joining: Option<RequestId>,
    /// The lobby the pending join was sent from: it is open again if the join fails.
    joining_lobby: Option<lobby::Lobby>,
    /// Whether the pending join publishes the microphone muted.
    joining_muted: bool,
    /// The user hung up while the join was pending: the call is left as soon as it is joined.
    joining_dropped: bool,
    /// The app was locked while the join was pending: its camera goes off once the call has it.
    joining_dark: bool,
    /// Whether the app lock covers the window (see [`Self::set_covered`]).
    covered: bool,
    /// The leave waiting for its answer.
    leaving: Option<RequestId>,
    /// The local media of this device in the call.
    local: LocalMediaVm,
    /// Whether the core has said what the local media of the running call is.
    local_known: bool,
    /// The remote participants, by LiveKit identity.
    participants: BTreeMap<String, CallParticipantVm>,
    /// The LiveKit identities of the active speakers.
    speakers: BTreeSet<String>,
    /// The layout of the in-call view.
    layout: CallLayout,
    /// The participant pinned in the spotlight (its LiveKit identity, this device's own included).
    pinned: Option<String>,
    /// The image of the newest frame of each camera track of the room.
    video: BTreeMap<VideoKey, Handle>,
    /// The pixels each image was built from, to keep an image while its frame is unchanged.
    frames: BTreeMap<VideoKey, Arc<[u8]>>,
    /// The error to show, as text.
    error: Option<String>,
    /// The lobby of the call, while it is open (see [`lobby::Lobby`]).
    lobby: Option<lobby::Lobby>,
    /// The screens and windows to share, while the share picker is open (its listing answered).
    screen_sources: Option<Vec<ScreenSourceInfo>>,
    /// The listing of the screens waiting for its answer.
    listing: Option<RequestId>,
    /// The screen share command waiting for its answer, with the state it asks for (`true` shares).
    sharing: Option<(RequestId, bool)>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// Messages of the call screen.
#[derive(Debug, Clone)]
pub enum CallMessage {
    /// The user pressed a Join button. With a lobby open, the join takes the lobby's media; without
    /// one, it starts with `intent`.
    Join(CallIntent),
    /// The user pressed a call button (voice or video): opens the lobby for `intent`.
    OpenLobby(CallIntent),
    /// The user pressed Cancel in the lobby.
    CancelLobby,
    /// The user chose the microphone of the lobby, by device ID (`""` is the system default).
    SelectInput(String),
    /// The user chose the speaker of the lobby, by device ID (`""` is the system default).
    SelectOutput(String),
    /// The user chose the camera of the lobby, by device ID (`""` is the default camera).
    SelectCamera(String),
    /// The user pressed the microphone button.
    ToggleMic,
    /// The user pressed the camera button.
    ToggleCamera,
    /// The user pressed the leave button.
    Leave,
    /// The user pressed Share screen: lists the screens and windows, and opens the picker.
    OpenScreenPicker,
    /// The user cancelled the share picker.
    CloseScreenPicker,
    /// The user picked a screen or window (its picker ID) to share.
    ShareScreen(String),
    /// The user pressed Stop sharing.
    StopScreenShare,
    /// The user chose a layout.
    SetLayout(CallLayout),
    /// The user clicked a tile (its identity) or the pinned one again (`None` unpins). Pinning
    /// switches to the spotlight.
    Pin(Option<String>),
    /// The user clicked the picture-in-picture card: the app opens the room of the call.
    ReturnToCall,
    /// The newest frames of every video track of the app.
    Frames(VideoFrames),
    /// The user dismissed the error.
    DismissError,
}

impl CallScreen {
    /// The screen of the call of `room`, not joined yet.
    pub fn new(room: RoomId) -> Self {
        Self {
            room,
            own_user: None,
            encrypted: false,
            livekit_focus: true,
            own_identity: None,
            call: None,
            call_known: false,
            legacy: None,
            connected_since: None,
            legacy_camera: None,
            joined: false,
            joining: None,
            joining_lobby: None,
            joining_muted: false,
            joining_dropped: false,
            joining_dark: false,
            covered: false,
            leaving: None,
            local: no_media(),
            local_known: false,
            participants: BTreeMap::new(),
            speakers: BTreeSet::new(),
            layout: CallLayout::Grid,
            pinned: None,
            video: BTreeMap::new(),
            frames: BTreeMap::new(),
            error: None,
            lobby: None,
            screen_sources: None,
            listing: None,
            sharing: None,
            outbox: Vec::new(),
        }
    }

    /// The room of the call.
    pub fn room(&self) -> &RoomId {
        &self.room
    }

    /// Sets the user and device of this device. Its identity is `user:device`, the LiveKit identity
    /// the core publishes its frames and speaking state under. Set again, it replaces the old one.
    pub fn set_own(&mut self, user: UserId, device: DeviceId) {
        self.own_identity = Some(format!("{user}:{device}"));
        self.own_user = Some(user);
    }

    /// Sets whether the room is end-to-end encrypted (the call's media keys follow it).
    pub fn set_encrypted(&mut self, encrypted: bool) {
        self.encrypted = encrypted;
    }

    /// Sets whether the homeserver offers group calls (a LiveKit focus).
    pub fn set_livekit_focus(&mut self, livekit_focus: bool) {
        self.livekit_focus = livekit_focus;
    }

    /// Whether a group call can be joined on this homeserver.
    pub fn livekit_focus(&self) -> bool {
        self.livekit_focus
    }

    /// Whether this device is in the call. A 1:1 call that is placed or connected counts as a call.
    pub fn in_call(&self) -> bool {
        self.joined || self.legacy_in_call()
    }

    /// Whether this device is joining the call, and the user did not hang up since.
    pub fn connecting(&self) -> bool {
        self.joining.is_some() && !self.joining_dropped
    }

    /// Whether nothing of this device's microphone goes to the call: it is muted, or there is none.
    /// While the join is pending, whether it starts muted. A call whose media is not known yet
    /// counts as one with the microphone on.
    pub fn mic_muted(&self) -> bool {
        if self.joining.is_some() {
            self.joining_muted
        } else {
            self.local.mic_muted || (self.local_known && !self.local.audio_available)
        }
    }

    /// Tells the screen whether the app lock covers the window. Behind it a call goes on with its
    /// sound only: the camera and the screen share are turned off, those that start later too, and
    /// they stay off after the unlock. Queues commands.
    pub fn set_covered(&mut self, covered: bool) {
        if covered == self.covered {
            return;
        }
        self.covered = covered;
        if !covered {
            return;
        }
        if self.lobby_wants_camera() {
            self.toggle_lobby_camera();
        }
        // The camera of a pending join is not on in a call yet: the join is told not to start it,
        // and it goes off once the call has it if that came too late.
        self.joining_dark = self.joining.is_some();
        if self.joining_dark {
            self.camera_off();
        }
        if let Some(lobby) = &mut self.joining_lobby {
            lobby.camera_on = false;
        }
        self.stop_video();
    }

    /// Queues the end of the camera.
    fn camera_off(&mut self) {
        self.outbox.push(Command::Calls(CallsCmd::SetCameraOn {
            request: RequestId::next(),
            room: self.room.clone(),
            on: false,
        }));
    }

    /// Queues the end of the camera and of the screen share, those that are on.
    fn stop_video(&mut self) {
        if self.local.camera_on {
            self.camera_off();
        }
        if self.local.screen_sharing {
            self.outbox.push(Command::Calls(CallsCmd::SetScreenShare {
                request: RequestId::next(),
                room: self.room.clone(),
                source: None,
            }));
        }
    }

    /// Whether this device is in the call or joining it: the screen must outlive a room switch. A
    /// 1:1 call that rings or runs holds it too.
    pub fn holds_call(&self) -> bool {
        self.joined || self.joining.is_some() || self.legacy_live()
    }

    /// Whether somebody is in the room's group call, `None` until the core said.
    pub fn group_call_live(&self) -> Option<bool> {
        self.call_known.then(|| {
            self.joined
                || self
                    .call
                    .as_ref()
                    .is_some_and(|call| !call.members.is_empty())
        })
    }

    /// Whether a call runs in the room: somebody is in it, or this device is, or a 1:1 call rings.
    pub fn has_call(&self) -> bool {
        self.joined
            || self.legacy_live()
            || self
                .call
                .as_ref()
                .is_some_and(|call| !call.members.is_empty())
    }

    /// Whether the screen has nothing to draw: no call, no lobby, no join and no error. Its view is
    /// then empty, and the room shows no call banner.
    pub fn is_idle(&self) -> bool {
        self.lobby.is_none() && self.joining.is_none() && self.error.is_none() && !self.has_call()
    }

    /// The 1:1 call of the room, as the core last sent it.
    pub(super) fn legacy(&self) -> Option<&LegacyCallVm> {
        self.legacy.as_ref()
    }

    /// Whether a 1:1 call of this device is live here: ringing, placed, connecting or connected.
    pub fn legacy_live(&self) -> bool {
        self.legacy
            .as_ref()
            .is_some_and(|call| !matches!(call.state, LegacyCallState::Ended(_)))
    }

    /// Whether the live 1:1 call is on screen as a call: placed, connecting or connected (a ring is
    /// answered from its toast first).
    fn legacy_in_call(&self) -> bool {
        self.legacy.as_ref().is_some_and(|call| {
            matches!(
                call.state,
                LegacyCallState::Inviting
                    | LegacyCallState::Connecting
                    | LegacyCallState::Connected
            )
        })
    }

    /// The LiveKit identity of the other side of the 1:1 call, the key of its camera frames.
    pub(super) fn legacy_peer_key(&self) -> Option<String> {
        self.legacy_live()
            .then(|| {
                self.legacy
                    .as_ref()
                    .map(|call| call.peer.as_str().to_owned())
            })
            .flatten()
    }

    /// Handles a message.
    pub fn update(&mut self, message: CallMessage) -> Task<CallMessage> {
        match message {
            CallMessage::Join(intent) => self.join(intent),
            CallMessage::OpenLobby(intent) => self.open_lobby(intent),
            CallMessage::CancelLobby => self.cancel_lobby(),
            CallMessage::SelectInput(id) => self.select_device(lobby::Device::Input, id),
            CallMessage::SelectOutput(id) => self.select_device(lobby::Device::Output, id),
            CallMessage::SelectCamera(id) => self.select_device(lobby::Device::Camera, id),
            CallMessage::ToggleMic => self.toggle_mic(),
            CallMessage::ToggleCamera => self.toggle_camera(),
            CallMessage::Leave => self.leave(),
            CallMessage::OpenScreenPicker => self.open_screen_picker(),
            CallMessage::CloseScreenPicker => self.screen_sources = None,
            CallMessage::ShareScreen(id) => self.share_screen(Some(id)),
            CallMessage::StopScreenShare => self.share_screen(None),
            CallMessage::SetLayout(layout) => self.layout = layout,
            CallMessage::Pin(identity) => self.pin(identity),
            // The app opens the room of the call (see `App::call_view_message`).
            CallMessage::ReturnToCall => {}
            CallMessage::Frames(frames) => self.set_frames(&frames),
            CallMessage::DismissError => self.error = None,
        }
        Task::none()
    }

    /// Queues the join. With a lobby open, the join takes the lobby's intent, microphone and camera,
    /// and the lobby closes. Without one, it starts with `intent`: the microphone unmuted, the camera
    /// on for a video call. Nothing happens while the call is joined or a join is pending.
    fn join(&mut self, intent: CallIntent) {
        if self.joined || self.joining.is_some() {
            return;
        }
        let (intent, mic_muted, camera_on) = match self.close_lobby() {
            Some(lobby) => {
                let media = (lobby.intent.clone(), lobby.mic_muted, lobby.camera_on);
                self.joining_lobby = Some(lobby);
                media
            }
            None => {
                let camera_on = matches!(intent, CallIntent::Video);
                (intent, false, camera_on)
            }
        };
        let request = RequestId::next();
        self.outbox.push(Command::Calls(CallsCmd::Join {
            request,
            room: self.room.clone(),
            intent,
            mic_muted,
            camera_on,
        }));
        self.joining = Some(request);
        self.joining_muted = mic_muted;
        self.joining_dropped = false;
        self.joining_dark = false;
        self.error = None;
    }

    /// Flips the microphone of the lobby, or queues the inverse of the microphone state when this
    /// device is in the call.
    fn toggle_mic(&mut self) {
        if self.lobby.is_some() {
            self.toggle_lobby_mic();
            return;
        }
        if !self.can_act() {
            return;
        }
        let request = RequestId::next();
        self.outbox.push(Command::Calls(CallsCmd::SetMicMuted {
            request,
            room: self.room.clone(),
            muted: !self.local.mic_muted,
        }));
    }

    /// Flips the camera of the lobby (its preview), or queues the inverse of the camera state when
    /// this device is in the call.
    fn toggle_camera(&mut self) {
        if self.lobby.is_some() {
            self.toggle_lobby_camera();
            return;
        }
        if !self.can_act() {
            return;
        }
        let request = RequestId::next();
        if self.legacy_live() {
            self.legacy_camera = Some(request);
        }
        self.outbox.push(Command::Calls(CallsCmd::SetCameraOn {
            request,
            room: self.room.clone(),
            on: !self.local.camera_on,
        }));
    }

    /// Queues the leave, when this device is in the call. A 1:1 call that rings is declined, one in
    /// progress is hung up. A join that is pending is left once it is answered: a leave sent now
    /// could be handled before it.
    fn leave(&mut self) {
        if self.legacy_live() {
            self.hang_up_legacy();
            return;
        }
        if self.joining.is_some() {
            self.joining_dropped = true;
            return;
        }
        if !self.can_act() {
            return;
        }
        let request = RequestId::next();
        self.outbox.push(Command::Calls(CallsCmd::Leave {
            request,
            room: self.room.clone(),
        }));
        self.leaving = Some(request);
    }

    /// Queues the end of the 1:1 call: its ring is declined, its call is hung up.
    fn hang_up_legacy(&mut self) {
        let Some(call) = self.legacy.as_ref() else {
            return;
        };
        let request = RequestId::next();
        let room = self.room.clone();
        let command = if call.state == LegacyCallState::Ringing {
            CallsCmd::RejectLegacyCall { request, room }
        } else {
            CallsCmd::HangupLegacyCall { request, room }
        };
        self.outbox.push(Command::Calls(command));
    }

    /// Queues the listing of the screens and windows that can be shared, when this device is in the
    /// call. The answer opens the picker.
    fn open_screen_picker(&mut self) {
        if !self.can_act() {
            return;
        }
        let request = RequestId::next();
        self.outbox
            .push(Command::Calls(CallsCmd::ListScreenSources { request }));
        self.listing = Some(request);
    }

    /// Queues the share of `source` (`None` stops the share). The picker closes; the answer is the
    /// new local media, or an error.
    fn share_screen(&mut self, source: Option<String>) {
        if !self.can_act() {
            return;
        }
        self.screen_sources = None;
        let request = RequestId::next();
        let on = source.is_some();
        self.outbox.push(Command::Calls(CallsCmd::SetScreenShare {
            request,
            room: self.room.clone(),
            source,
        }));
        self.sharing = Some((request, on));
        self.error = None;
    }

    /// Pins `identity`, or unpins: a tile pinned again is unpinned, another one is pinned and the
    /// view switches to the spotlight.
    fn pin(&mut self, identity: Option<String>) {
        match identity {
            Some(identity) if self.pinned.as_deref() != Some(identity.as_str()) => {
                self.pinned = Some(identity);
                self.layout = CallLayout::Spotlight;
            }
            _ => self.pinned = None,
        }
    }

    /// Whether the in-call controls may send a command now.
    fn can_act(&self) -> bool {
        (self.joined || self.legacy_live()) && self.leaving.is_none()
    }

    /// Keeps the frames of this room. A frame whose pixels are the same `Arc` as before keeps its
    /// image; the others get a new one.
    fn set_frames(&mut self, frames: &VideoFrames) {
        let mut video = BTreeMap::new();
        let mut kept = BTreeMap::new();
        for (key, frame) in frames.iter().filter(|(key, _)| key.room == self.room) {
            let reused = match self.frames.get(key) {
                Some(old) if Arc::ptr_eq(old, &frame.rgba) => self.video.get(key).cloned(),
                _ => None,
            };
            let handle = reused.unwrap_or_else(|| {
                Handle::from_rgba(frame.width, frame.height, frame.rgba.to_vec())
            });
            video.insert(key.clone(), handle);
            kept.insert(key.clone(), Arc::clone(&frame.rgba));
        }
        self.video = video;
        self.frames = kept;
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Applies a core event. Events of other rooms are ignored.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Calls(evt) => self.on_calls(evt),
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    fn on_calls(&mut self, evt: &CallsEvt) {
        match evt {
            CallsEvt::RoomCall { room, call } if self.is_ours(room) => {
                self.call = call.clone();
                self.call_known = true;
            }
            CallsEvt::Joined { request, room }
                if self.is_ours(room) && self.joining == Some(*request) =>
            {
                self.joined = true;
                self.joining = None;
                self.joining_lobby = None;
                // The microphone starts as the join asked, until the core says more.
                self.local.mic_muted = self.joining_muted;
                if std::mem::take(&mut self.joining_dropped) {
                    self.leave();
                }
            }
            CallsEvt::Left { room, .. } if self.is_ours(room) => self.left(),
            CallsEvt::LocalMedia { room, media } if self.is_ours(room) => {
                self.local = media.clone();
                self.local_known = true;
                let dark = std::mem::take(&mut self.joining_dark);
                if self.covered || dark {
                    self.stop_video();
                }
                // Only the answer to the share itself settles it: another media change is not one.
                if self
                    .sharing
                    .is_some_and(|(_, on)| on == media.screen_sharing)
                {
                    self.sharing = None;
                }
            }
            CallsEvt::ScreenSources { request, sources } if self.listing == Some(*request) => {
                self.listing = None;
                self.screen_sources = Some(sources.clone());
            }
            CallsEvt::ParticipantChanged { room, participant } if self.is_ours(room) => {
                self.participants
                    .insert(participant.identity.clone(), participant.clone());
            }
            CallsEvt::ParticipantLeft { room, identity } if self.is_ours(room) => {
                self.remove_participant(identity);
            }
            CallsEvt::Speakers { room, identities } if self.is_ours(room) => {
                self.speakers = identities.iter().cloned().collect();
            }
            CallsEvt::CameraPreview { request, room, .. } if self.is_ours(room) => {
                self.camera_preview(*request);
            }
            CallsEvt::LegacyCall { room, call, .. } if self.is_ours(room) => {
                self.legacy_changed(call.clone());
            }
            CallsEvt::AudioDevices {
                request,
                inputs,
                outputs,
                cameras,
                selected_input,
                selected_output,
                selected_camera,
            } => self.audio_devices(
                *request,
                lobby::Devices {
                    inputs,
                    outputs,
                    cameras,
                },
                lobby::Chosen {
                    input: selected_input,
                    output: selected_output,
                    camera: selected_camera,
                },
            ),
            CallsEvt::AudioSettingsSet { request } => self.audio_settings_set(*request),
            CallsEvt::CameraDeviceSet { request } => self.camera_device_set(*request),
            _ => {}
        }
    }

    /// The 1:1 call of the room changed. A `None` answer to a command that found no call does not end
    /// a live one. The duration counts from the moment the call connects.
    fn legacy_changed(&mut self, call: Option<LegacyCallVm>) {
        if call.is_none() && self.legacy_live() {
            return;
        }
        let connected = call
            .as_ref()
            .is_some_and(|call| call.state == LegacyCallState::Connected);
        if !connected {
            self.connected_since = None;
        } else if self.connected_since.is_none() {
            self.connected_since = Some(Instant::now());
        }
        self.legacy = call;
        // The media of a call that ended says nothing of the next one.
        if !self.legacy_live() && !self.joined {
            self.local = no_media();
            self.local_known = false;
        }
    }

    /// The error answering the pending join, leave or lobby request, if it is one.
    fn on_error(&mut self, request: RequestId) {
        if self.joining == Some(request) {
            self.joining = None;
            self.joining_dark = false;
            let lobby = self.joining_lobby.take();
            // The user gave the call up meanwhile: there is nothing to try again.
            if std::mem::take(&mut self.joining_dropped) {
                return;
            }
            self.error = Some(t!("w8-call-join-failed"));
            if let Some(lobby) = lobby {
                self.restore_lobby(lobby);
            }
        } else if self.leaving == Some(request) {
            self.leaving = None;
            self.error = Some(t!("w8-call-leave-failed"));
        } else if matches!(self.sharing, Some((pending, _)) if pending == request) {
            self.sharing = None;
            self.error = Some(t!("w8-call-share-failed"));
        } else if self.listing == Some(request) {
            self.listing = None;
            self.error = Some(t!("w8-call-share-list-failed"));
        } else if self.legacy_camera == Some(request) {
            self.legacy_camera = None;
            self.error = Some(t!("w16-voip-camera-failed"));
        } else {
            self.lobby_error(request);
        }
    }

    /// This device left the call: the other participants and their video go with it.
    fn left(&mut self) {
        self.joined = false;
        self.leaving = None;
        self.pinned = None;
        self.participants.clear();
        self.speakers.clear();
        self.video.clear();
        self.frames.clear();
        self.screen_sources = None;
        self.listing = None;
        self.sharing = None;
        self.local = no_media();
        self.local_known = false;
        self.joining_dark = false;
    }

    /// A remote participant left: its speaking state and its video go too.
    fn remove_participant(&mut self, identity: &str) {
        self.participants.remove(identity);
        self.speakers.remove(identity);
        if self.pinned.as_deref() == Some(identity) {
            self.pinned = None;
        }
        self.video
            .retain(|key, _| key.participant.as_str() != identity);
        self.frames
            .retain(|key, _| key.participant.as_str() != identity);
    }

    fn is_ours(&self, room: &RoomId) -> bool {
        *room == self.room
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, CallMessage> {
        view::view(self)
    }
}
