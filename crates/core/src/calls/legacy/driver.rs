//! The legacy 1:1 call of this device, run for the calls area (W16.9e). It places and answers calls,
//! reads the `m.call.*` events of the joined direct messages of two, and runs each call on the glue
//! ([`super::glue`]): one [`Runner`] over a [`LegacyPeer`] and the room ([`RoomOutbox`]), driven by
//! [`drive`], which also runs the machine's timers. Every change of the call goes to the UI as
//! [`CallsEvt::LegacyCall`]. One call at a time.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedUserId, OwnedVoipId, TransactionId};
use matrix_sdk::{Client, Room, RoomMemberships, RoomState};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, watch};
use tracing::{debug, warn};

use crate::api::calls::{
    LegacyCallState, LegacyCallVm, LegacyEndReason, LocalMediaVm, VideoKey, VideoSource,
};
use crate::api::{Area, CallsEvt, ErrorKind, Event, RequestId, RoomId, UserId};
use crate::calls::media::{JoinMedia, open_audio};
use crate::calls::membership::now_ms;
use crate::calls::{CallsError, known_room};
use crate::ctx::CoreCtx;

use super::event::{CallEvent, HangupReason, StreamMute, parse};
use super::glue::{Command, LegacyError, RoomOutbox, Runner, Schedule, drive, elapsed_ms};
use super::machine::{EndReason, Input, Machine, State};
use super::media::{CameraPlan, LegacyPeer, MediaPlan};
use super::turn::{TurnCache, current_ice_servers};

/// Builds the media of a call: the argument is whether it has video. The microphone state and the
/// audio settings come from the calls area, which owns them.
pub(crate) type MediaSource = Arc<dyn Fn(bool) -> JoinMedia + Send + Sync>;

/// The call of this device, if any. Shared with the watchers of the calls, which clear it when a
/// call ends.
type Current = tokio::sync::Mutex<Option<Active>>;

/// The legacy 1:1 call of this device: one at a time, and the sync handler that rings the others.
#[derive(Default)]
pub(crate) struct LegacyCalls {
    /// The call of this device, if any.
    active: Arc<Current>,
    /// The TURN credentials, cached across calls.
    turn: Mutex<TurnCache>,
    /// The media of the calls: set with the sync handler.
    media: Mutex<Option<MediaSource>>,
    /// The sync handler of the current client. Replacing or dropping it removes the old one.
    handler: Mutex<Option<EventHandlerDropGuard>>,
}

/// The call of this device, as the calls area holds it.
struct Active {
    /// The direct message of the call.
    room: RoomId,
    /// The call as the UI shows it.
    base: Base,
    /// Whether the call has a microphone to send with.
    audio_available: bool,
    /// Whether the call has a camera track: it starts with the camera, and no video is added later.
    camera_available: bool,
    /// Whether the microphone is muted.
    mic_muted: bool,
    /// Whether the camera is on (its track is enabled). Always false without a camera track.
    camera_on: bool,
    /// The commands of the driver.
    commands: mpsc::UnboundedSender<Command>,
}

/// What the UI shows of a call, apart from its state.
#[derive(Clone, Debug)]
struct Base {
    /// The call ID the two sides share.
    call_id: OwnedVoipId,
    /// The other user.
    peer: UserId,
    /// Whether the call has video.
    video: bool,
    /// Whether this device placed the call.
    outgoing: bool,
}

impl Base {
    /// The view-model of the call in `state`.
    fn vm(&self, state: LegacyCallState) -> LegacyCallVm {
        LegacyCallVm {
            call_id: self.call_id.to_string(),
            peer: self.peer.clone(),
            video: self.video,
            outgoing: self.outgoing,
            state,
        }
    }
}

/// What a driver starts with: its runner, its command channel, the state channel the runner
/// publishes on, the clock origin and the timers already asked for.
struct Launch {
    runner: Runner<LegacyPeer, RoomOutbox>,
    commands: mpsc::UnboundedReceiver<Command>,
    tx: mpsc::UnboundedSender<Command>,
    states: watch::Receiver<State>,
    started: Instant,
    timers: Vec<Schedule>,
}

/// The control of a ringing or running call from the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Answer,
    Reject,
    Hangup,
}

/// A timeline event the calls area reads: its sender, its server time and the parsed call event.
struct Timeline {
    sender: OwnedUserId,
    ts: u64,
    call: CallEvent,
}

impl LegacyCalls {
    /// Installs the sync handler of the client in `ctx` (replacing the previous one, which is
    /// dropped) and the media source of the calls. Without a client the handler is removed.
    pub(crate) fn register(self: &Arc<Self>, ctx: &CoreCtx, media: MediaSource) {
        *self.media.lock().unwrap_or_else(PoisonError::into_inner) = Some(media);
        let guard = ctx.client().map(|client| {
            let this = Arc::clone(self);
            let ctx = ctx.clone();
            let handle =
                client.add_event_handler(move |raw: Raw<AnySyncTimelineEvent>, room: Room| {
                    let this = Arc::clone(&this);
                    let ctx = ctx.clone();
                    async move { this.on_timeline(&ctx, &raw, room).await }
                });
            client.event_handler_drop_guard(handle)
        });
        *self.handler.lock().unwrap_or_else(PoisonError::into_inner) = guard;
    }

    /// Ends the call of this device, if any: the client changed.
    pub(crate) async fn end(&self) {
        if let Some(call) = self.active.lock().await.as_ref() {
            let _ = call
                .commands
                .send(Command::Input(Input::Hangup(HangupReason::UserHangup)));
        }
    }

    /// Places a call to the other member of the direct message `room_id`. Answered with the call
    /// as it starts, or an error.
    pub(crate) async fn place(
        &self,
        ctx: &CoreCtx,
        request: RequestId,
        room_id: RoomId,
        video: bool,
    ) {
        let Some(client) = ctx.client() else {
            return ctx.error(Area::Calls, Some(request), CallsError::NotLoggedIn.kind());
        };
        let room = match known_room(&client, &room_id) {
            Ok(room) => room,
            Err(err) => return ctx.error(Area::Calls, Some(request), err.kind()),
        };
        let Some(me) = client.user_id().map(ToOwned::to_owned) else {
            return ctx.error(Area::Calls, Some(request), CallsError::NotLoggedIn.kind());
        };
        let mut active = self.active.lock().await;
        if active.is_some() {
            return ctx.error(Area::Calls, Some(request), busy());
        }
        let Some(peer) = direct_peer(&room, &me).await else {
            return ctx.error(
                Area::Calls,
                Some(request),
                ErrorKind::Other("a legacy call needs a direct message of two".to_owned()),
            );
        };
        let started = Instant::now();
        let media = self.media_for(video);
        let mic_muted = media.mic_muted;
        let (tx, commands) = mpsc::unbounded_channel();
        let (states_tx, states) = watch::channel(State::Idle);
        let (peer_media, audio_available) =
            match connect(ctx, &client, &self.turn, &room_id, &peer, media, tx.clone()).await {
                Ok(connected) => connected,
                Err(err) => {
                    return ctx.error(
                        Area::Calls,
                        Some(request),
                        ErrorKind::Other(err.to_string()),
                    );
                }
            };
        let start = Start {
            audio_available,
            camera_available: peer_media.has_camera(),
            mic_muted,
        };
        let mut runner = Runner::new(
            Machine::new(me, new_id()),
            peer_media,
            RoomOutbox::new(room.clone(), states_tx, start.mute()),
        );
        let call_id = new_id();
        let timers = match runner
            .place(
                elapsed_ms(started),
                call_id.clone(),
                Some(peer.clone()),
                None,
            )
            .await
        {
            Ok(timers) => timers,
            Err(err) => {
                return ctx.error(
                    Area::Calls,
                    Some(request),
                    ErrorKind::Other(err.to_string()),
                );
            }
        };
        let base = Base {
            call_id,
            peer: UserId::from(peer.as_str()),
            video,
            outgoing: true,
        };
        let launch = Launch {
            runner,
            commands,
            tx,
            states,
            started,
            timers,
        };
        let call = launch_call(
            ctx,
            &self.active,
            room_id.clone(),
            base.clone(),
            start,
            launch,
        );
        let vm = base.vm(LegacyCallState::Inviting);
        *active = Some(call);
        ctx.emit(Event::Calls(CallsEvt::LocalMedia {
            room: room_id.clone(),
            media: start.vm(),
        }));
        ctx.emit(Event::Calls(CallsEvt::LegacyCall {
            request: Some(request),
            room: room_id,
            call: Some(vm),
        }));
    }

    /// Answers the ringing call of `room_id`.
    pub(crate) async fn answer(&self, ctx: &CoreCtx, request: RequestId, room_id: RoomId) {
        self.control(ctx, request, room_id, Control::Answer).await;
    }

    /// Declines the ringing call of `room_id`.
    pub(crate) async fn reject(&self, ctx: &CoreCtx, request: RequestId, room_id: RoomId) {
        self.control(ctx, request, room_id, Control::Reject).await;
    }

    /// Ends the call of `room_id`.
    pub(crate) async fn hangup(&self, ctx: &CoreCtx, request: RequestId, room_id: RoomId) {
        self.control(ctx, request, room_id, Control::Hangup).await;
    }

    /// Mutes or unmutes the microphone of the call of `room_id`. `false` when no legacy call is in
    /// that room: the request is not answered then, the caller handles it.
    pub(crate) async fn set_mic_muted(&self, ctx: &CoreCtx, room_id: &RoomId, muted: bool) -> bool {
        let mut active = self.active.lock().await;
        let Some(call) = active.as_mut().filter(|call| call.room == *room_id) else {
            return false;
        };
        call.mic_muted = muted;
        let _ = call.commands.send(Command::SetMicMuted(muted));
        let _ = call.commands.send(Command::SendStreamMetadata {
            audio_muted: muted,
            video_muted: !call.camera_on,
        });
        ctx.emit(Event::Calls(CallsEvt::LocalMedia {
            room: room_id.clone(),
            media: local_media(call.audio_available, muted, call.camera_on),
        }));
        true
    }

    /// Turns the camera of the call of `room_id` on or off. `false` when no legacy call is in that
    /// room. A call without a camera track (it started audio-only, or the camera did not start)
    /// fails with `CameraUnavailable`: the camera is chosen when the call starts.
    pub(crate) async fn set_camera(
        &self,
        ctx: &CoreCtx,
        request: RequestId,
        room_id: &RoomId,
        on: bool,
    ) -> bool {
        let mut active = self.active.lock().await;
        let Some(call) = active.as_mut().filter(|call| call.room == *room_id) else {
            return false;
        };
        if !call.camera_available {
            ctx.error(
                Area::Calls,
                Some(request),
                CallsError::CameraUnavailable.kind(),
            );
            return true;
        }
        call.camera_on = on;
        let _ = call.commands.send(Command::SetCamera(on));
        let _ = call.commands.send(Command::SendStreamMetadata {
            audio_muted: call.mic_muted,
            video_muted: !on,
        });
        ctx.emit(Event::Calls(CallsEvt::LocalMedia {
            room: room_id.clone(),
            media: local_media(call.audio_available, call.mic_muted, on),
        }));
        true
    }

    /// Runs one UI control of the call of `room_id`, and answers it with the state it leads to.
    async fn control(&self, ctx: &CoreCtx, request: RequestId, room_id: RoomId, action: Control) {
        let active = self.active.lock().await;
        let call = active.as_ref().filter(|call| call.room == room_id);
        let reply = match (call, action) {
            (Some(call), Control::Answer) if !call.base.outgoing => {
                let _ = call.commands.send(Command::Answer);
                Some((call, LegacyCallState::Connecting))
            }
            (Some(call), Control::Reject) if !call.base.outgoing => {
                let _ = call.commands.send(Command::Input(Input::Reject));
                Some((call, LegacyCallState::Ended(LegacyEndReason::Rejected)))
            }
            (Some(call), Control::Hangup) => {
                let _ = call
                    .commands
                    .send(Command::Input(Input::Hangup(HangupReason::UserHangup)));
                Some((call, LegacyCallState::Ended(LegacyEndReason::Hangup)))
            }
            _ => None,
        };
        let call = reply.map(|(call, state)| call.base.vm(state));
        ctx.emit(Event::Calls(CallsEvt::LegacyCall {
            request: Some(request),
            room: room_id,
            call,
        }));
    }

    /// The media of a call with (`video`) or without video, from the calls area.
    fn media_for(&self, video: bool) -> JoinMedia {
        let source = self
            .media
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut media = source.map_or_else(JoinMedia::default, |source| source(video));
        media.camera_on = video;
        media
    }

    /// Handles one timeline event of a room: a call event goes to the call of that room; an invite
    /// rings when this device is idle. Events of this user's own sessions go to the call as
    /// [`Input::Own`] (the machine ignores this session's own echo); they never ring.
    async fn on_timeline(&self, ctx: &CoreCtx, raw: &Raw<AnySyncTimelineEvent>, room: Room) {
        let Some(timeline) = read(raw) else {
            return;
        };
        let client = room.client();
        let Some(me) = client.user_id().map(ToOwned::to_owned) else {
            return;
        };
        if room.state() != RoomState::Joined {
            return;
        }
        let own = timeline.sender == me;
        let room_id = RoomId::from(room.room_id().as_str());
        let mut active = self.active.lock().await;
        if let Some(call) = active.as_ref() {
            if call.room == room_id {
                let input = if own {
                    Input::Own(timeline.call)
                } else {
                    Input::Remote(timeline.call)
                };
                let _ = call.commands.send(Command::Input(input));
            }
            return;
        }
        if !own && matches!(timeline.call, CallEvent::Invite { .. }) {
            self.ring(ctx, &client, &room, room_id, timeline, &mut active)
                .await;
        }
    }

    /// Rings for the invite `timeline` in `room`, when it is fresh and the room is a direct message
    /// of two. Nothing rings otherwise: the invite then expires at the other side.
    async fn ring(
        &self,
        ctx: &CoreCtx,
        client: &Client,
        room: &Room,
        room_id: RoomId,
        timeline: Timeline,
        active: &mut Option<Active>,
    ) {
        let CallEvent::Invite {
            call_id,
            lifetime,
            offer,
            ..
        } = &timeline.call
        else {
            return;
        };
        let lifetime = u64::from(*lifetime);
        if timeline.ts.saturating_add(lifetime) < now_ms() {
            debug!("an invite that already expired is not rung");
            return;
        }
        if !is_pair(room).await {
            return;
        }
        let Some(me) = client.user_id().map(ToOwned::to_owned) else {
            return;
        };
        let video = offers_video(&offer.sdp);
        let started = Instant::now();
        let media = self.media_for(video);
        let mic_muted = media.mic_muted;
        let peer = timeline.sender.clone();
        let (tx, commands) = mpsc::unbounded_channel();
        let (states_tx, states) = watch::channel(State::Idle);
        let (peer_media, audio_available) =
            match connect(ctx, client, &self.turn, &room_id, &peer, media, tx.clone()).await {
                Ok(connected) => connected,
                Err(err) => {
                    warn!("cannot ring the legacy call: {err}");
                    return;
                }
            };
        let start = Start {
            audio_available,
            camera_available: peer_media.has_camera(),
            mic_muted,
        };
        let mut runner = Runner::new(
            Machine::new(me, new_id()),
            peer_media,
            RoomOutbox::new(room.clone(), states_tx, start.mute()),
        );
        let timers = match runner
            .input(elapsed_ms(started), Input::Remote(timeline.call.clone()))
            .await
        {
            Ok(timers) => timers,
            Err(err) => {
                warn!("cannot ring the legacy call: {err}");
                return;
            }
        };
        if !matches!(runner.state(), State::Ringing(_)) {
            return;
        }
        let base = Base {
            call_id: call_id.clone(),
            peer: UserId::from(peer.as_str()),
            video,
            outgoing: false,
        };
        let launch = Launch {
            runner,
            commands,
            tx,
            states,
            started,
            timers,
        };
        ctx.emit(Event::Calls(CallsEvt::LocalMedia {
            room: room_id.clone(),
            media: start.vm(),
        }));
        *active = Some(launch_call(ctx, &self.active, room_id, base, start, launch));
    }
}

/// The local media a call starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Start {
    /// Whether the call has a microphone to send with.
    audio_available: bool,
    /// Whether the call has a camera track; the camera starts on when it has one.
    camera_available: bool,
    /// Whether the microphone starts muted.
    mic_muted: bool,
}

impl Start {
    /// The mute state the invite or the answer says, until the user changes it.
    fn mute(self) -> StreamMute {
        StreamMute {
            audio_muted: self.mic_muted,
            video_muted: !self.camera_available,
        }
    }

    /// The local media of the call as it starts.
    fn vm(self) -> LocalMediaVm {
        local_media(self.audio_available, self.mic_muted, self.camera_available)
    }
}

/// Whether an incoming offer has a video section. A peer's voice call has none: the offer of a
/// microphone-only peer has no `m=video` line, so the call rings as a voice call.
fn offers_video(sdp: &str) -> bool {
    sdp.lines().any(|line| line.starts_with("m=video"))
}

/// Starts the driver of a call and its watcher, which reports the call's states to the UI and
/// clears the call of this device when it ends. `start` is the local media the call starts with.
fn launch_call(
    ctx: &CoreCtx,
    current: &Arc<Current>,
    room: RoomId,
    base: Base,
    start: Start,
    launch: Launch,
) -> Active {
    let Launch {
        runner,
        commands,
        tx,
        mut states,
        started,
        timers,
    } = launch;
    let ctx = ctx.clone();
    let current = Arc::clone(current);
    let watched = base.clone();
    let watched_room = room.clone();
    tokio::spawn(async move {
        while states.changed().await.is_ok() {
            let state = states.borrow_and_update().clone();
            let Some(state) = call_state(&state) else {
                continue;
            };
            let ended = matches!(state, LegacyCallState::Ended(_));
            if ended {
                release(&current, &watched.call_id).await;
            }
            ctx.emit(Event::Calls(CallsEvt::LegacyCall {
                request: None,
                room: watched_room.clone(),
                call: Some(watched.vm(state)),
            }));
            if ended {
                break;
            }
        }
    });
    tokio::spawn(drive(runner, commands, started, timers));
    Active {
        room,
        base,
        audio_available: start.audio_available,
        camera_available: start.camera_available,
        mic_muted: start.mic_muted,
        camera_on: start.camera_available,
        commands: tx,
    }
}

/// Clears the call of this device when it is the call `call_id`.
async fn release(current: &Current, call_id: &OwnedVoipId) {
    let mut guard = current.lock().await;
    if guard
        .as_ref()
        .is_some_and(|call| call.base.call_id == *call_id)
    {
        *guard = None;
    }
}

/// Connects the media of a call: the TURN servers, the microphone and, when `media.camera_on`, the
/// camera, and the remote camera. Returns the peer and whether it has a microphone.
async fn connect(
    ctx: &CoreCtx,
    client: &Client,
    turn: &Mutex<TurnCache>,
    room: &RoomId,
    peer: &OwnedUserId,
    media: JoinMedia,
    commands: mpsc::UnboundedSender<Command>,
) -> Result<(LegacyPeer, bool), LegacyError> {
    let video = media.camera_on;
    let local = match (client.user_id(), client.device_id()) {
        (Some(user), Some(device)) => format!("{user}:{device}"),
        _ => String::new(),
    };
    let servers = current_ice_servers(client, turn).await;
    let settings = media.settings.clone();
    let audio = tokio::task::spawn_blocking(move || open_audio(&settings))
        .await
        .ok()
        .flatten();
    let audio_available = audio.is_some();
    let mic = audio.map(|audio| (audio, media.mic_muted));
    let camera = match (video, ctx.camera()) {
        (true, Some(port)) => Some(CameraPlan {
            port,
            device: media.camera_device.clone(),
            key: VideoKey {
                room: room.clone(),
                participant: local,
                source: VideoSource::Camera,
            },
            ended: Arc::new(Notify::new()),
        }),
        _ => None,
    };
    let plan = MediaPlan {
        servers,
        mic,
        camera,
        remote_key: VideoKey {
            room: room.clone(),
            participant: peer.to_string(),
            source: VideoSource::Camera,
        },
        channel: ctx.video_channel(),
    };
    let peer = LegacyPeer::connect(plan, commands).await?;
    Ok((peer, audio_available))
}

/// Reads a timeline event as a legacy call event. `None` for any other event.
fn read(raw: &Raw<AnySyncTimelineEvent>) -> Option<Timeline> {
    let value: Value = serde_json::from_str(raw.json().get()).ok()?;
    let kind = value.get("type")?.as_str()?;
    if !kind.starts_with("m.call.") {
        return None;
    }
    let call = parse(kind, value.get("content")?).ok()?;
    Some(Timeline {
        sender: OwnedUserId::try_from(value.get("sender")?.as_str()?).ok()?,
        ts: value.get("origin_server_ts")?.as_u64()?,
        call,
    })
}

/// Whether `room` is a direct message of two joined members: the only rooms a 1:1 call runs in.
async fn is_pair(room: &Room) -> bool {
    room.is_direct().await.unwrap_or(false) && room.joined_members_count() == 2
}

/// The other member of the direct message `room`, when it is a pair with `me`.
async fn direct_peer(room: &Room, me: &OwnedUserId) -> Option<OwnedUserId> {
    if !is_pair(room).await {
        return None;
    }
    let members = room.members(RoomMemberships::JOIN).await.ok()?;
    members
        .into_iter()
        .map(|member| member.user_id().to_owned())
        .find(|user| user != me)
}

/// The local media of a 1:1 call.
fn local_media(audio_available: bool, mic_muted: bool, camera_on: bool) -> LocalMediaVm {
    LocalMediaVm {
        audio_available,
        mic_muted,
        camera_on,
        screen_sharing: false,
        screen_share_available: false,
    }
}

/// The error of a call placed while another runs.
fn busy() -> ErrorKind {
    ErrorKind::Other("a call is already running".to_owned())
}

/// A new random ID for a call or a session: the protocol takes them opaque.
fn new_id() -> OwnedVoipId {
    OwnedVoipId::from(TransactionId::new().as_str())
}

/// The view-model state of a machine state. `None` for idle: there is no call to show.
fn call_state(state: &State) -> Option<LegacyCallState> {
    Some(match state {
        State::Idle => return None,
        State::Ringing(_) => LegacyCallState::Ringing,
        State::Inviting(_) => LegacyCallState::Inviting,
        State::Connecting(_) => LegacyCallState::Connecting,
        State::Connected(_) => LegacyCallState::Connected,
        State::Ended(reason) => LegacyCallState::Ended(end_reason(reason)),
    })
}

/// Why a call ended, as the UI shows it. An invite that expired unanswered is a missed call.
fn end_reason(reason: &EndReason) -> LegacyEndReason {
    match reason {
        EndReason::Rejected => LegacyEndReason::Rejected,
        EndReason::AnsweredElsewhere => LegacyEndReason::AnsweredElsewhere,
        EndReason::Expired | EndReason::Hangup(HangupReason::InviteTimeout) => {
            LegacyEndReason::NoAnswer
        }
        EndReason::Hangup(HangupReason::UserBusy) => LegacyEndReason::Busy,
        EndReason::Hangup(HangupReason::UserHangup | HangupReason::Other(_)) => {
            LegacyEndReason::Hangup
        }
        EndReason::Hangup(
            HangupReason::IceFailed
            | HangupReason::IceTimeout
            | HangupReason::UserMediaFailed
            | HangupReason::UnknownError,
        ) => LegacyEndReason::Failed,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::events::AnySyncTimelineEvent;
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk::ruma::{OwnedUserId, OwnedVoipId, UInt};
    use serde_json::json;
    use tokio::sync::mpsc;

    use super::super::event::StreamMute;
    use super::super::event::{CallEvent, Candidate, HangupReason, Sdp, Version};
    use super::super::glue::{Command, LegacyError, Outbox, Peer, Runner, drive};
    use super::super::machine::{Input, Machine, State};
    use super::{Start, call_state, end_reason, read};
    use crate::api::calls::{LegacyCallState, LegacyEndReason};

    /// A peer that does nothing: the wiring is under test, not the media.
    struct NullPeer;

    impl Peer for NullPeer {
        async fn create_offer(&mut self) -> Result<Sdp, LegacyError> {
            Ok(sdp("offer", "local-offer"))
        }

        async fn create_answer(&mut self) -> Result<Sdp, LegacyError> {
            Ok(sdp("answer", "local-answer"))
        }

        async fn set_local(&mut self, _sdp: Sdp) -> Result<(), LegacyError> {
            Ok(())
        }

        async fn set_remote(&mut self, _sdp: Sdp) -> Result<(), LegacyError> {
            Ok(())
        }

        async fn add_candidates(&mut self, _candidates: Vec<Candidate>) -> Result<(), LegacyError> {
            Ok(())
        }

        fn close(&mut self) {}
    }

    /// An outbox that reports what the room would get, and the states, on a channel.
    struct Room(mpsc::UnboundedSender<String>);

    impl Outbox for Room {
        async fn send(&mut self, event: CallEvent) -> Result<(), LegacyError> {
            let kind = match event {
                CallEvent::Invite { .. } => "invite",
                CallEvent::Answer { .. } => "answer",
                CallEvent::Hangup { .. } => "hangup",
                CallEvent::Reject { .. } => "reject",
                _ => "other",
            };
            let _ = self.0.send(format!("send {kind}"));
            Ok(())
        }

        fn state(&mut self, state: &State) {
            let _ = self.0.send(format!("{:?}", call_state(state)));
        }
    }

    fn me() -> OwnedUserId {
        OwnedUserId::try_from("@me:example.org").expect("user id")
    }

    fn sdp(kind: &str, text: &str) -> Sdp {
        Sdp {
            session_type: kind.to_owned(),
            sdp: text.to_owned(),
        }
    }

    /// Starts the driver of a fresh machine over the fakes; returns its commands and reports.
    fn start() -> (
        mpsc::UnboundedSender<Command>,
        mpsc::UnboundedReceiver<String>,
    ) {
        let (report_tx, report_rx) = mpsc::unbounded_channel();
        let machine = Machine::new(me(), OwnedVoipId::from("ME"));
        let runner = Runner::new(machine, NullPeer, Room(report_tx));
        let (commands_tx, commands_rx) = mpsc::unbounded_channel();
        tokio::spawn(drive(
            runner,
            commands_rx,
            std::time::Instant::now(),
            Vec::new(),
        ));
        (commands_tx, report_rx)
    }

    #[test]
    fn start_mute_follows_the_initial_microphone_and_camera() {
        let voice_muted = Start {
            audio_available: true,
            camera_available: false,
            mic_muted: true,
        };
        assert_eq!(
            voice_muted.mute(),
            StreamMute {
                audio_muted: true,
                video_muted: true,
            }
        );
        let vm = voice_muted.vm();
        assert!(vm.mic_muted && !vm.camera_on);
        let video = Start {
            audio_available: true,
            camera_available: true,
            mic_muted: false,
        };
        assert_eq!(video.mute(), StreamMute::default());
        assert!(video.vm().camera_on);
    }

    #[test]
    fn voice_offer_has_no_video_section() {
        assert!(!super::offers_video(
            "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\n"
        ));
        assert!(super::offers_video(
            "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n"
        ));
        // A mention of video in an attribute is not a video section.
        assert!(!super::offers_video("v=0\r\na=msid:x m=video\r\n"));
    }

    /// The next report, or a panic after 5 s.
    async fn next(reports: &mut mpsc::UnboundedReceiver<String>) -> String {
        tokio::time::timeout(Duration::from_secs(5), reports.recv())
            .await
            .expect("a report within 5 s")
            .expect("the driver is running")
    }

    fn invite(call_id: &str, lifetime_ms: u64) -> CallEvent {
        CallEvent::Invite {
            call_id: OwnedVoipId::from(call_id),
            party_id: Some(OwnedVoipId::from("PEER")),
            version: Version::V1,
            lifetime: UInt::new_saturating(lifetime_ms),
            offer: sdp("offer", "m=audio\r\nm=video"),
            invitee: None,
        }
    }

    #[tokio::test]
    async fn incoming_invite_rings_then_reject_sends_reject() {
        let (commands, mut reports) = start();
        commands
            .send(Command::Input(Input::Remote(invite("c-1", 60_000))))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "Some(Ringing)");
        commands
            .send(Command::Input(Input::Reject))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "send reject");
        assert_eq!(next(&mut reports).await, "Some(Ended(Rejected))");
    }

    #[tokio::test]
    async fn answering_a_ring_connects_once_media_flows() {
        let (commands, mut reports) = start();
        commands
            .send(Command::Input(Input::Remote(invite("c-1", 60_000))))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "Some(Ringing)");
        commands.send(Command::Answer).expect("driver");
        assert_eq!(next(&mut reports).await, "send answer");
        assert_eq!(next(&mut reports).await, "Some(Connecting)");
        commands
            .send(Command::Input(Input::Connected))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "Some(Connected)");
    }

    #[tokio::test]
    async fn hangup_sends_the_event_and_ends_the_call() {
        let (commands, mut reports) = start();
        commands
            .send(Command::Input(Input::Remote(invite("c-1", 60_000))))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "Some(Ringing)");
        commands
            .send(Command::Input(Input::Hangup(HangupReason::UserHangup)))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "send hangup");
        assert_eq!(next(&mut reports).await, "Some(Ended(Hangup))");
    }

    #[tokio::test]
    async fn unanswered_invite_expires_as_missed() {
        let (commands, mut reports) = start();
        commands
            .send(Command::Input(Input::Remote(invite("c-1", 30))))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "Some(Ringing)");
        assert_eq!(next(&mut reports).await, "Some(Ended(NoAnswer))");
    }

    #[tokio::test]
    async fn answer_from_another_own_device_stops_the_ring() {
        let (commands, mut reports) = start();
        commands
            .send(Command::Input(Input::Remote(invite("c-1", 60_000))))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "Some(Ringing)");
        commands
            .send(Command::Input(Input::Own(CallEvent::Answer {
                call_id: OwnedVoipId::from("c-1"),
                party_id: Some(OwnedVoipId::from("LAPTOP")),
                version: Version::V1,
                answer: sdp("answer", "other-device"),
            })))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "Some(Ended(AnsweredElsewhere))");
    }

    #[tokio::test]
    async fn own_echo_keeps_the_ring_until_we_decline() {
        let (commands, mut reports) = start();
        commands
            .send(Command::Input(Input::Remote(invite("c-1", 60_000))))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "Some(Ringing)");
        commands
            .send(Command::Input(Input::Own(CallEvent::Reject {
                call_id: OwnedVoipId::from("c-1"),
                party_id: OwnedVoipId::from("ME"),
                version: Version::V1,
            })))
            .expect("driver");
        commands
            .send(Command::Input(Input::Reject))
            .expect("driver");
        assert_eq!(next(&mut reports).await, "send reject");
        assert_eq!(next(&mut reports).await, "Some(Ended(Rejected))");
    }

    #[test]
    fn end_reasons_map_to_the_ui_reasons() {
        assert_eq!(
            end_reason(&super::super::machine::EndReason::Hangup(
                HangupReason::InviteTimeout
            )),
            LegacyEndReason::NoAnswer
        );
        assert_eq!(
            end_reason(&super::super::machine::EndReason::Hangup(
                HangupReason::UserBusy
            )),
            LegacyEndReason::Busy
        );
        assert_eq!(
            end_reason(&super::super::machine::EndReason::Hangup(
                HangupReason::IceTimeout
            )),
            LegacyEndReason::Failed
        );
    }

    #[test]
    fn idle_has_no_state_to_show() {
        assert_eq!(call_state(&State::Idle), None);
        assert_eq!(
            call_state(&State::Ended(super::super::machine::EndReason::Expired)),
            Some(LegacyCallState::Ended(LegacyEndReason::NoAnswer))
        );
    }

    #[test]
    fn read_takes_call_events_only() {
        let call: Raw<AnySyncTimelineEvent> = serde_json::from_value(json!({
            "type": "m.call.hangup",
            "sender": "@bob:example.org",
            "event_id": "$h",
            "origin_server_ts": 5,
            "content": {"call_id": "c-1", "version": "1", "party_id": "PEER", "reason": "user_hangup"},
        }))
        .expect("raw");
        let timeline = read(&call).expect("a call event");
        assert_eq!(timeline.sender, "@bob:example.org");
        assert_eq!(timeline.ts, 5);
        assert!(matches!(timeline.call, CallEvent::Hangup { .. }));
        let message: Raw<AnySyncTimelineEvent> = serde_json::from_value(json!({
            "type": "m.room.message",
            "sender": "@bob:example.org",
            "event_id": "$m",
            "origin_server_ts": 5,
            "content": {"msgtype": "m.text", "body": "hi"},
        }))
        .expect("raw");
        assert!(read(&message).is_none());
    }
}
