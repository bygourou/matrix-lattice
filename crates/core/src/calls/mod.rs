//! Calls area (W8). The handler dispatches the commands; the features live in sibling files.

pub mod error;
/// The LiveKit focus of a call: the service URL the homeserver advertises, and the JWT grant.
pub mod focus;
/// Legacy 1:1 VoIP (`m.call.*`, MSC2746): the event model and the signalling machine (16.9).
#[cfg(feature = "calls")]
pub mod legacy;
/// MatrixRTC membership of a room call: the state events that say a device is in it.
pub mod membership;

mod call;
mod delayed;
mod e2ee;
mod incoming;
mod media;
pub(crate) mod video;
mod watch;

#[cfg(test)]
pub(crate) mod test_support;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use matrix_sdk::Client;
use matrix_sdk::Room;
use tracing::{debug, warn};

pub use error::CallsError;

use crate::api::calls::{AudioSettings, CallIntent, VideoKey, VideoSource};
use crate::api::{Area, CallsCmd, CallsEvt, Event, EventId, RequestId, RoomId};
use crate::ctx::{AreaHandler, CoreCtx};
use crate::ports::CameraSource;

use call::Slot;
use incoming::{Incoming, Slots};
use media::JoinMedia;
use membership::now_ms;
use video::LocalCamera;
use watch::Watch;

/// Key of the task that drops the watches when the client changes.
const TASK_KEY: &str = "calls.client";

/// Handles [`CallsCmd`]: the rooms whose call is watched, and the call this device is in, per room.
#[derive(Default)]
pub struct CallsHandler {
    /// Watches by room. Shared with the client-change task, which clears them.
    watches: Arc<Mutex<BTreeMap<RoomId, Watch>>>,
    /// Slots by room. A slot holds the call this device is in there. Shared with the client-change
    /// task, which ends the calls.
    slots: Slots,
    /// The incoming-call handler of the current client, if one is logged in. Replaced when the
    /// client changes: the rings shown with the old one end without a message.
    incoming: Arc<Mutex<Option<Incoming>>>,
    /// Numbers the joins, so a disconnect only ends the call it was started for.
    generation: AtomicU64,
    /// The audio settings: used by the later joins, and applied to the calls in progress. Shared with
    /// the media source of the legacy calls.
    audio: Arc<Mutex<AudioSettings>>,
    /// The camera device for the later starts (memory only); `None` is the default camera. Shared with
    /// the media source of the legacy calls.
    camera_device: Arc<Mutex<Option<String>>>,
    /// The local preview: the room it is for, and its capture. One preview at most. Held across a
    /// camera start, and always taken before a call slot: no preview and no call camera start run
    /// at once.
    preview: tokio::sync::Mutex<PreviewSlot>,
    /// The legacy 1:1 call of this device (16.9): its signalling, media and sync handler.
    #[cfg(feature = "calls")]
    legacy: Arc<legacy::driver::LegacyCalls>,
}

/// The local preview: the room it is for, and its capture.
type PreviewSlot = Option<(RoomId, LocalCamera)>;

impl fmt::Debug for CallsHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallsHandler").finish_non_exhaustive()
    }
}

impl AreaHandler for CallsHandler {
    type Cmd = CallsCmd;

    fn start(&self, ctx: &CoreCtx) {
        let watches = Arc::clone(&self.watches);
        let slots = Arc::clone(&self.slots);
        let incoming = Arc::clone(&self.incoming);
        register_incoming(ctx, &incoming, Arc::clone(&slots));
        #[cfg(feature = "calls")]
        let (legacy, media) = (Arc::clone(&self.legacy), self.media_source());
        #[cfg(feature = "calls")]
        legacy.register(ctx, Arc::clone(&media));
        let task_ctx = ctx.clone();
        let mut changes = ctx.client_changes();
        let task = tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                // The new client's incoming handler comes first, so a ring it receives while the
                // calls of the old client end is not missed. The rings of the old client end
                // silently: its handler is dropped when it is replaced.
                register_incoming(&task_ctx, &incoming, Arc::clone(&slots));
                #[cfg(feature = "calls")]
                {
                    legacy.end().await;
                    legacy.register(&task_ctx, Arc::clone(&media));
                }
                // The watches belong to the client they were started with: a new client, or none
                // after a logout, drops them.
                watches
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clear();
                // The calls end through the client they joined with: each call holds its own room.
                // The new client is published by now, so the calls are ended from the old one.
                let drained: Vec<Arc<Slot>> = slots
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .values()
                    .cloned()
                    .collect();
                for slot in drained {
                    if let Some(mut call) = slot.lock().await.take()
                        && let Err(err) = call.finish().await
                    {
                        debug!("cannot end a call of the previous client: {err}");
                    }
                }
            }
        });
        ctx.replace_task(TASK_KEY, task.abort_handle());
    }

    async fn handle(&self, cmd: CallsCmd, ctx: &CoreCtx) {
        match cmd {
            CallsCmd::Ping { request } => ctx.emit(Event::Calls(CallsEvt::Pong { request })),
            CallsCmd::WatchRoom { room } => self.watch_room(ctx, room),
            CallsCmd::UnwatchRoom { room } => self.unwatch_room(&room),
            CallsCmd::Join {
                request,
                room,
                intent,
                mic_muted,
                camera_on,
            } => {
                self.join(ctx, request, room, intent, mic_muted, camera_on)
                    .await;
            }
            CallsCmd::Leave { request, room } => self.leave(ctx, request, room).await,
            CallsCmd::Decline {
                request,
                room,
                notification,
            } => self.decline(ctx, request, room, notification).await,
            CallsCmd::SetMicMuted {
                request,
                room,
                muted,
            } => self.set_mic_muted(ctx, request, room, muted).await,
            CallsCmd::SetCameraOn { request, room, on } => {
                self.set_camera_on(ctx, request, room, on).await;
            }
            CallsCmd::SetCameraDevice { request, device } => {
                self.set_camera_device(ctx, request, device).await;
            }
            CallsCmd::ListAudioDevices { request } => self.list_audio_devices(ctx, request).await,
            CallsCmd::SetAudioSettings { request, settings } => {
                self.set_audio_settings(ctx, request, settings).await;
            }
            CallsCmd::ListScreenSources { request } => {
                self.list_screen_sources(ctx, request).await;
            }
            CallsCmd::SetScreenShare {
                request,
                room,
                source,
            } => self.set_screen_share(ctx, request, room, source).await,
            #[cfg(feature = "calls")]
            CallsCmd::PlaceLegacyCall {
                request,
                room,
                video,
            } => self.legacy.place(ctx, request, room, video).await,
            #[cfg(feature = "calls")]
            CallsCmd::AnswerLegacyCall { request, room } => {
                self.legacy.answer(ctx, request, room).await;
            }
            #[cfg(feature = "calls")]
            CallsCmd::RejectLegacyCall { request, room } => {
                self.legacy.reject(ctx, request, room).await;
            }
            #[cfg(feature = "calls")]
            CallsCmd::HangupLegacyCall { request, room } => {
                self.legacy.hangup(ctx, request, room).await;
            }
            #[cfg(not(feature = "calls"))]
            CallsCmd::PlaceLegacyCall { request, .. }
            | CallsCmd::AnswerLegacyCall { request, .. }
            | CallsCmd::RejectLegacyCall { request, .. }
            | CallsCmd::HangupLegacyCall { request, .. } => {
                ctx.error(Area::Calls, Some(request), no_legacy_calls());
            }
        }
    }
}

/// The error of a legacy call command in a build without the calls feature.
#[cfg(not(feature = "calls"))]
fn no_legacy_calls() -> crate::api::ErrorKind {
    CallsError::Live("this build has no calls feature".to_owned()).kind()
}

impl CallsHandler {
    /// Starts watching the call of `room`. The watch replaces an earlier one of the same room.
    fn watch_room(&self, ctx: &CoreCtx, room_id: RoomId) {
        let Some(client) = ctx.client() else {
            return ctx.error(Area::Calls, None, CallsError::NotLoggedIn.kind());
        };
        let room = match known_room(&client, &room_id) {
            Ok(room) => room,
            Err(err) => return ctx.error(Area::Calls, None, err.kind()),
        };
        let me = match identity(&client) {
            Ok(me) => me,
            Err(err) => return ctx.error(Area::Calls, None, err.kind()),
        };
        let watch = watch::start(ctx, room, me, now_ms);
        self.watches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(room_id, watch);
    }

    /// Stops watching the call of `room`, if it is watched.
    fn unwatch_room(&self, room_id: &RoomId) {
        self.watches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(room_id);
    }

    /// Joins the call of `room`. A room already joined is answered without a second join. The local
    /// media is sent after the answer.
    async fn join(
        &self,
        ctx: &CoreCtx,
        request: RequestId,
        room_id: RoomId,
        intent: CallIntent,
        mic_muted: bool,
        camera_on: bool,
    ) {
        let Some(client) = ctx.client() else {
            return ctx.error(Area::Calls, Some(request), CallsError::NotLoggedIn.kind());
        };
        // The call takes the camera: no preview starts while the call starts its camera. The
        // preview lock is held for the whole start (LiveKit connection included): preview and
        // camera-device commands wait for it, which is the price of never opening the camera twice.
        //
        // Until the membership is written the join gives up at `deadline`, with an answer: a lock
        // held by a stuck call or a silent server never leaves the lobby waiting.
        let deadline = tokio::time::Instant::now() + focus::PRE_JOIN_BUDGET;
        let mut preview = if camera_on {
            match focus::before(deadline, "camera preview", self.preview.lock()).await {
                Ok(preview) => Some(preview),
                Err(err) => return ctx.error(Area::Calls, Some(request), err.kind()),
            }
        } else {
            None
        };
        let slot = self.slot(&room_id);
        let mut guard = match focus::before(deadline, "call slot", slot.lock()).await {
            Ok(guard) => guard,
            Err(err) => return ctx.error(Area::Calls, Some(request), err.kind()),
        };
        if guard.is_none() {
            // The preview of any room gives the camera up first. No event: the join has one
            // answer, and `Joined` ends the preview (see `CallsCmd::SetCameraOn`).
            if let Some(preview) = preview.as_mut() {
                release_preview(preview);
            }
            let ticket = call::JoinTicket {
                generation: self.generation.fetch_add(1, Ordering::Relaxed),
                grant_deadline: deadline,
            };
            let media = JoinMedia {
                mic_muted,
                settings: self.audio_settings(),
                camera_on,
                camera_device: self.camera_device(),
            };
            match call::start(ctx, &client, &slot, &room_id, &intent, ticket, &media).await {
                Ok(call) => *guard = Some(call),
                Err(err) => return ctx.error(Area::Calls, Some(request), err.kind()),
            }
        }
        // This device is in the call now: the rings of the room are over.
        self.with_incoming(|incoming| incoming.end_room(&room_id));
        ctx.emit(Event::Calls(CallsEvt::Joined {
            request,
            room: room_id.clone(),
        }));
        if let Some(call) = guard.as_ref() {
            ctx.emit(Event::Calls(CallsEvt::LocalMedia {
                room: room_id,
                media: call.local_media(),
            }));
        }
    }

    /// Mutes or unmutes the microphone of the call of `room`, answered with the local media. A room
    /// this device is not in gets a `NotJoined` error.
    async fn set_mic_muted(&self, ctx: &CoreCtx, request: RequestId, room_id: RoomId, muted: bool) {
        #[cfg(feature = "calls")]
        if self.legacy.set_mic_muted(ctx, &room_id, muted).await {
            return;
        }
        let slot = self.slot(&room_id);
        let guard = slot.lock().await;
        let Some(call) = guard.as_ref() else {
            return ctx.error(Area::Calls, Some(request), CallsError::NotJoined.kind());
        };
        call.set_mic_muted(muted);
        ctx.emit(Event::Calls(CallsEvt::LocalMedia {
            room: room_id,
            media: call.local_media(),
        }));
    }

    /// Turns the camera on or off: in the call of `room` when this device is in it (the camera is
    /// published or unpublished, answered with the local media), else the local preview of `room`.
    async fn set_camera_on(&self, ctx: &CoreCtx, request: RequestId, room_id: RoomId, on: bool) {
        // A legacy 1:1 call in this room has its own camera track: it is muted or unmuted there.
        #[cfg(feature = "calls")]
        if self.legacy.set_camera(ctx, request, &room_id, on).await {
            return;
        }
        // The preview lock comes first, as for every camera start.
        let mut preview = self.preview.lock().await;
        let slot = self.slot(&room_id);
        let mut guard = slot.lock().await;
        if let Some(call) = guard.as_mut() {
            let device = self.camera_device();
            let port = ctx.camera();
            match call.set_camera(on, port.as_ref(), device.as_deref()).await {
                Ok(()) => ctx.emit(Event::Calls(CallsEvt::LocalMedia {
                    room: room_id,
                    media: call.local_media(),
                })),
                Err(err) => ctx.error(Area::Calls, Some(request), err.kind()),
            }
            return;
        }
        drop(guard);
        // The camera is one device: while a call of this device has it on, no preview starts.
        if on && self.camera_in_call().await {
            return ctx.error(
                Area::Calls,
                Some(request),
                CallsError::CameraUnavailable.kind(),
            );
        }
        self.set_preview(ctx, request, room_id, on, &mut preview)
            .await;
    }

    /// Whether this device has its camera on in a call, in any room.
    async fn camera_in_call(&self) -> bool {
        let slots: Vec<Arc<Slot>> = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for slot in slots {
            if slot
                .lock()
                .await
                .as_ref()
                .is_some_and(|call| call.local_media().camera_on)
            {
                return true;
            }
        }
        false
    }

    /// Starts the preview of `room` (replacing the one running, if any), or stops it. The answer
    /// tells whether the preview of `room` runs now.
    async fn set_preview(
        &self,
        ctx: &CoreCtx,
        request: RequestId,
        room_id: RoomId,
        on: bool,
        preview: &mut PreviewSlot,
    ) {
        if !on {
            stop_preview(preview, &room_id);
            return ctx.emit(Event::Calls(CallsEvt::CameraPreview {
                request,
                room: room_id,
                on: false,
            }));
        }
        let Some(port) = ctx.camera() else {
            return ctx.error(
                Area::Calls,
                Some(request),
                CallsError::CameraUnavailable.kind(),
            );
        };
        let Some(client) = ctx.client() else {
            return ctx.error(Area::Calls, Some(request), CallsError::NotLoggedIn.kind());
        };
        let (user, device) = match identity(&client) {
            Ok(identity) => identity,
            Err(err) => return ctx.error(Area::Calls, Some(request), err.kind()),
        };
        let key = VideoKey {
            room: room_id.clone(),
            participant: format!("{user}:{device}"),
            source: VideoSource::Camera,
        };
        // The old preview gives up its capture and its entry before the new capture starts, and the
        // new one is stored before the lock is released. When the new one cannot start, no preview
        // runs.
        drop(preview.take());
        let device = self.camera_device();
        // No watch runs for a preview: when its capture ends on its own, its frame goes but the
        // preview stays listed.
        match LocalCamera::start(
            &port,
            device.as_deref(),
            key,
            ctx.video_channel(),
            Arc::default(),
        )
        .await
        {
            Ok(camera) => *preview = Some((room_id.clone(), camera)),
            Err(err) => return ctx.error(Area::Calls, Some(request), err.kind()),
        }
        ctx.emit(Event::Calls(CallsEvt::CameraPreview {
            request,
            room: room_id,
            on: true,
        }));
    }

    /// Stores the camera device for the later starts, and restarts the running capture (the
    /// preview, or the camera of a call) on it at once.
    async fn set_camera_device(&self, ctx: &CoreCtx, request: RequestId, device: Option<String>) {
        *self
            .camera_device
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = device.clone();
        // The device is stored either way; a capture that cannot start on it stays off.
        let mut failure = None;
        let mut preview_off = None;
        if let Some(port) = ctx.camera() {
            // The preview lock comes first, as for every camera start: no call camera starts while
            // the preview restarts.
            let mut preview = self.preview.lock().await;
            if let Some((room, err)) =
                restart_preview(ctx, &port, device.as_deref(), &mut preview).await
            {
                preview_off = Some(room);
                failure.get_or_insert(err);
            }
            let slots: Vec<(RoomId, Arc<Slot>)> = self
                .slots
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .map(|(room, slot)| (room.clone(), Arc::clone(slot)))
                .collect();
            for (room, slot) in slots {
                let mut guard = slot.lock().await;
                if let Some(call) = guard.as_mut()
                    && let Err(err) = call.restart_camera(&port, device.as_deref()).await
                {
                    warn!("cannot restart the camera of a call: {err}");
                    // The camera of the call is off now: its track is unpublished.
                    ctx.emit(Event::Calls(CallsEvt::LocalMedia {
                        room: room.clone(),
                        media: call.local_media(),
                    }));
                    failure.get_or_insert(err);
                }
            }
        }
        if let Some(room) = preview_off {
            ctx.emit(Event::Calls(CallsEvt::CameraPreview {
                request,
                room,
                on: false,
            }));
        }
        match failure {
            Some(err) => ctx.error(Area::Calls, Some(request), err.kind()),
            None => ctx.emit(Event::Calls(CallsEvt::CameraDeviceSet { request })),
        }
    }

    /// The camera device stored by the last [`CallsCmd::SetCameraDevice`].
    fn camera_device(&self) -> Option<String> {
        self.camera_device
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Lists the screens and windows that can be shared: answered by `ScreenSources`, empty without a
    /// screen source. A listing that fails is an error of the request.
    async fn list_screen_sources(&self, ctx: &CoreCtx, request: RequestId) {
        match media::list_screens(ctx.screen()).await {
            Ok(sources) => ctx.emit(Event::Calls(CallsEvt::ScreenSources { request, sources })),
            Err(message) => ctx.error(
                Area::Calls,
                Some(request),
                crate::api::ErrorKind::Other(message),
            ),
        }
    }

    /// Starts, switches or stops the screen share of this device in the call of `room`, answered with
    /// the local media. Starting without a screen source is `ScreenUnavailable`, checked before the
    /// call: a device that is not in the call gets `NotJoined` once a source is there.
    async fn set_screen_share(
        &self,
        ctx: &CoreCtx,
        request: RequestId,
        room_id: RoomId,
        source: Option<String>,
    ) {
        let port = ctx.screen();
        if source.is_some() && port.is_none() {
            return ctx.error(
                Area::Calls,
                Some(request),
                CallsError::ScreenUnavailable.kind(),
            );
        }
        let slot = self.slot(&room_id);
        let mut guard = slot.lock().await;
        let Some(call) = guard.as_mut() else {
            return ctx.error(Area::Calls, Some(request), CallsError::NotJoined.kind());
        };
        // A failed switch has already torn the old share down, so the media is sent either way.
        let result = call.set_screen(port.as_ref(), source.as_deref()).await;
        ctx.emit(Event::Calls(CallsEvt::LocalMedia {
            room: room_id,
            media: call.local_media(),
        }));
        if let Err(err) = result {
            ctx.error(Area::Calls, Some(request), err.kind());
        }
    }

    /// Lists the microphones, speakers and cameras. Without a device, or without the calls feature,
    /// the lists are empty: this is never an error.
    async fn list_audio_devices(&self, ctx: &CoreCtx, request: RequestId) {
        let (inputs, outputs) = media::list_audio_devices().await;
        let cameras = media::list_cameras(ctx.camera()).await;
        ctx.emit(Event::Calls(CallsEvt::AudioDevices {
            request,
            inputs,
            outputs,
            cameras,
        }));
    }

    /// Stores `settings` for the later joins, applies them to the calls in progress, and answers.
    async fn set_audio_settings(&self, ctx: &CoreCtx, request: RequestId, settings: AudioSettings) {
        *self.audio.lock().unwrap_or_else(PoisonError::into_inner) = settings.clone();
        let slots: Vec<Arc<Slot>> = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for slot in slots {
            if let Some(call) = slot.lock().await.as_ref() {
                call.apply_settings(&settings).await;
            }
        }
        ctx.emit(Event::Calls(CallsEvt::AudioSettingsSet { request }));
    }

    /// The audio settings stored by the last [`CallsCmd::SetAudioSettings`].
    fn audio_settings(&self) -> AudioSettings {
        self.audio
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Leaves the call of `room`. Answered even when this device is not in the call; then nothing
    /// is written. When the membership cannot be ended, the call stays in its slot, so a retry ends
    /// it again, and the answer is the error, not `Left`.
    async fn leave(&self, ctx: &CoreCtx, request: RequestId, room_id: RoomId) {
        let slot = self.slot(&room_id);
        let mut guard = slot.lock().await;
        if let Some(call) = guard.as_mut()
            && let Err(err) = call.finish().await
        {
            return ctx.error(Area::Calls, Some(request), err.kind());
        }
        *guard = None;
        ctx.emit(Event::Calls(CallsEvt::Left {
            request: Some(request),
            room: room_id,
        }));
    }

    /// Declines the ring `notification` of `room`: the decline is sent to the room, the ring ends if
    /// it is shown, then the answer. A failed send is answered with its error, and the ring stays.
    async fn decline(
        &self,
        ctx: &CoreCtx,
        request: RequestId,
        room_id: RoomId,
        notification: EventId,
    ) {
        let Some(client) = ctx.client() else {
            return ctx.error(Area::Calls, Some(request), CallsError::NotLoggedIn.kind());
        };
        let room = match known_room(&client, &room_id) {
            Ok(room) => room,
            Err(err) => return ctx.error(Area::Calls, Some(request), err.kind()),
        };
        if let Err(err) = incoming::send_decline(&room, &notification).await {
            return ctx.error(Area::Calls, Some(request), err.kind());
        }
        self.with_incoming(|incoming| incoming.end(&notification));
        ctx.emit(Event::Calls(CallsEvt::Declined {
            request,
            room: room_id,
        }));
    }

    /// Runs `f` on the incoming-call handler, when one is registered.
    fn with_incoming(&self, f: impl FnOnce(&Incoming)) {
        if let Some(incoming) = self
            .incoming
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            f(incoming);
        }
    }

    /// The media of the legacy calls: the audio settings and the camera device, as they are now.
    #[cfg(feature = "calls")]
    fn media_source(&self) -> legacy::driver::MediaSource {
        let audio = Arc::clone(&self.audio);
        let camera = Arc::clone(&self.camera_device);
        Arc::new(move |camera_on: bool| JoinMedia {
            mic_muted: false,
            settings: audio.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            camera_on,
            camera_device: camera
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        })
    }

    /// The slot of `room_id`, created on first use.
    fn slot(&self, room_id: &RoomId) -> Arc<Slot> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(slots.entry(room_id.clone()).or_default())
    }
}

/// Registers the incoming-call handler of the client in `ctx`, replacing the one in `slot`. With no
/// client, `slot` is left empty.
fn register_incoming(ctx: &CoreCtx, slot: &Mutex<Option<Incoming>>, slots: Slots) {
    let incoming = ctx
        .client()
        .and_then(|client| incoming::start(ctx, &client, slots, Arc::new(now_ms)));
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = incoming;
}

/// The room of `room_id` in the client, or an error when the client does not know it.
fn known_room(client: &Client, room_id: &RoomId) -> Result<Room, CallsError> {
    let id = matrix_sdk::ruma::RoomId::parse(room_id.as_str())
        .map_err(|_| CallsError::InvalidId(room_id.as_str().to_owned()))?;
    client.get_room(&id).ok_or(CallsError::NoRoom)
}

/// The user and device of the client: the identity this device joins with.
fn identity(client: &Client) -> Result<(String, String), CallsError> {
    let user = client.user_id().ok_or(CallsError::NotLoggedIn)?;
    let device = client.device_id().ok_or(CallsError::NotLoggedIn)?;
    Ok((user.to_string(), device.to_string()))
}

/// Stops the preview of `room`, if it is the one running.
fn stop_preview(preview: &mut PreviewSlot, room_id: &RoomId) {
    if preview
        .as_ref()
        .is_some_and(|(running, _)| running == room_id)
    {
        *preview = None;
    }
}

/// Stops the preview, whichever room it is for. A join that takes the camera gives the preview up
/// this way, with no event of its own.
fn release_preview(preview: &mut PreviewSlot) {
    drop(preview.take());
}

/// Restarts the preview, if one runs, on `device`. The old capture is dropped first. When the new
/// one cannot start, no preview runs: the room of that preview is returned with the error.
async fn restart_preview(
    ctx: &CoreCtx,
    port: &Arc<dyn CameraSource>,
    device: Option<&str>,
    preview: &mut PreviewSlot,
) -> Option<(RoomId, CallsError)> {
    let (room, camera) = preview.take()?;
    let key = camera.key().clone();
    let ended = camera.ended();
    drop(camera);
    match LocalCamera::start(port, device, key, ctx.video_channel(), ended).await {
        Ok(next) => {
            *preview = Some((room, next));
            None
        }
        Err(err) => Some((room, err)),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::broadcast;

    use super::*;
    use std::path::Path;

    use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;

    use crate::api::RequestId;
    use crate::api::calls::{AudioDeviceVm, AudioSettings, VideoFrames};
    use crate::calls::test_support::{FakeCamera, FakeScreen, ROOM};
    use crate::ctx::AreaHandler;
    use crate::ports::ScreenSource;
    use crate::test_util::{await_event, test_config};
    use std::sync::OnceLock;
    use tokio::sync::watch;

    /// A second room, for the previews that move from one room to another.
    const OTHER_ROOM: &str = "!other:localhost";
    /// The LiveKit identity of the logged-in account of [`camera_ctx`]: alice on DEVICEID.
    const ME: &str = "@alice:localhost:DEVICEID";

    #[tokio::test]
    async fn set_mic_muted_when_not_joined_is_not_joined_error() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(
                CallsCmd::SetMicMuted {
                    request,
                    room: RoomId::from(ROOM),
                    muted: true,
                },
                &ctx,
            )
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Error { .. })
        })
        .await
        .expect("an error answers the command");
        assert!(
            matches!(
                &event,
                Event::Error {
                    request: Some(answered),
                    kind: crate::api::ErrorKind::Other(_),
                    ..
                } if *answered == request
            ),
            "{event:?}"
        );
    }

    #[tokio::test]
    async fn set_audio_settings_is_stored_and_answered() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
        let mut events = ctx.subscribe_events();
        let handler = CallsHandler::default();
        let request = RequestId::next();
        let settings = AudioSettings {
            input: Some("mic-2".to_owned()),
            output: None,
        };

        handler
            .handle(
                CallsCmd::SetAudioSettings {
                    request,
                    settings: settings.clone(),
                },
                &ctx,
            )
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::AudioSettingsSet { .. }))
        })
        .await
        .expect("the settings are answered");
        assert!(
            matches!(
                &event,
                Event::Calls(CallsEvt::AudioSettingsSet { request: answered }) if *answered == request
            ),
            "{event:?}"
        );
        assert_eq!(handler.audio_settings(), settings);
    }

    #[cfg(not(feature = "calls"))]
    #[tokio::test]
    async fn list_audio_devices_without_calls_feature_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(CallsCmd::ListAudioDevices { request }, &ctx)
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::AudioDevices { .. }))
        })
        .await
        .expect("the devices are answered");
        assert!(
            matches!(
                &event,
                Event::Calls(CallsEvt::AudioDevices { request: answered, inputs, outputs, cameras })
                    if *answered == request && inputs.is_empty() && outputs.is_empty() && cameras.is_empty()
            ),
            "{event:?}"
        );
    }

    /// A camera source that lists one camera and nothing else.
    struct ListedCamera;

    impl CameraSource for ListedCamera {
        fn start(
            &self,
            _device: Option<&str>,
            _frames: tokio::sync::mpsc::Sender<crate::ports::RgbaFrame>,
        ) -> Result<crate::ports::CameraCapture, crate::ports::PortError> {
            Err(crate::ports::PortError::Failed(
                "not started in this test".to_owned(),
            ))
        }

        fn devices(&self) -> Vec<(String, String)> {
            vec![("2".to_owned(), "Front camera".to_owned())]
        }
    }

    #[tokio::test]
    async fn list_audio_devices_includes_cameras() {
        let dir = tempfile::tempdir().unwrap();
        let slot = Arc::new(OnceLock::new());
        let port: Arc<dyn CameraSource> = Arc::new(ListedCamera);
        let _ = slot.set(port);
        let ctx = CoreCtx::with_media(
            test_config(dir.path()),
            broadcast::Sender::new(16),
            watch::Sender::new(Arc::default()),
            slot,
            Arc::default(),
        );
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(CallsCmd::ListAudioDevices { request }, &ctx)
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::AudioDevices { .. }))
        })
        .await
        .expect("the devices are answered");
        assert!(
            matches!(
                &event,
                Event::Calls(CallsEvt::AudioDevices { request: answered, cameras, .. })
                    if *answered == request
                        && *cameras == vec![AudioDeviceVm {
                            id: "2".to_owned(),
                            name: "Front camera".to_owned(),
                        }]
            ),
            "{event:?}"
        );
    }

    #[tokio::test]
    async fn leave_when_not_joined_answers_left() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(
                CallsCmd::Leave {
                    request,
                    room: RoomId::from(ROOM),
                },
                &ctx,
            )
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::Left { .. }))
        })
        .await
        .expect("a leave is answered");
        assert!(
            matches!(
                event,
                Event::Calls(CallsEvt::Left { request: Some(answered), .. }) if answered == request
            ),
            "{event:?}"
        );
    }

    /// The `Join` of `ROOM` for `request`, without media.
    fn join_cmd(request: RequestId) -> CallsCmd {
        CallsCmd::Join {
            request,
            room: RoomId::from(ROOM),
            intent: CallIntent::Audio,
            mic_muted: false,
            camera_on: false,
        }
    }

    /// The answer of `request` in `events`: its error kind, or `None` if it joined.
    async fn join_answer(
        events: &mut broadcast::Receiver<Event>,
        request: RequestId,
    ) -> Option<crate::api::ErrorKind> {
        // A paused clock runs ahead while the join waits: the limit is far above the join's.
        let event = await_event(events, Duration::from_secs(300), |event| {
            matches!(
                event,
                Event::Error { request: Some(answered), .. }
                    | Event::Calls(CallsEvt::Joined { request: answered, .. })
                if *answered == request
            )
        })
        .await
        .expect("the join is answered");
        match event {
            Event::Error { kind, .. } => Some(kind),
            _ => None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn join_fails_when_the_room_slot_stays_busy() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _server) = camera_ctx(dir.path(), None).await;
        let mut events = ctx.subscribe_events();
        let handler = CallsHandler::default();
        // Another join or leave holds the slot of the room and never lets go.
        let slot = handler.slot(&RoomId::from(ROOM));
        let _busy = slot.lock().await;
        let request = RequestId::next();
        let started = tokio::time::Instant::now();

        handler.handle(join_cmd(request), &ctx).await;

        assert_eq!(
            join_answer(&mut events, request).await,
            Some(crate::api::ErrorKind::Network)
        );
        assert_eq!(started.elapsed(), focus::PRE_JOIN_BUDGET);
    }

    /// The homeserver never answers the transport discovery: the join ends with an error, and the
    /// slot of the room is free again for a retry.
    #[cfg(feature = "calls")]
    #[tokio::test]
    async fn join_fails_when_the_homeserver_never_answers() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, server) = camera_ctx(dir.path(), None).await;
        let client = ctx.client().unwrap();
        crate::calls::test_support::joined_room_of(&server, client, Vec::new()).await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex("rtc/transports"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_delay(Duration::from_secs(600)))
            .mount(server.server())
            .await;
        let mut events = ctx.subscribe_events();
        let handler = CallsHandler::default();
        let request = RequestId::next();
        // The sync above needed the real clock; from here the wait is virtual.
        tokio::time::pause();

        handler.handle(join_cmd(request), &ctx).await;

        assert_eq!(
            join_answer(&mut events, request).await,
            Some(crate::api::ErrorKind::Network)
        );
        assert!(handler.slot(&RoomId::from(ROOM)).try_lock().is_ok());
    }

    /// A context whose camera is `camera`, and a client logged in as alice on DEVICEID.
    async fn camera_ctx(
        dir: &Path,
        camera: Option<Arc<FakeCamera>>,
    ) -> (CoreCtx, MatrixMockServer) {
        let slot = Arc::new(OnceLock::new());
        if let Some(camera) = camera {
            let port: Arc<dyn CameraSource> = camera;
            let _ = slot.set(port);
        }
        let ctx = CoreCtx::with_media(
            test_config(dir),
            broadcast::Sender::new(64),
            watch::Sender::new(Arc::default()),
            slot,
            Arc::default(),
        );
        let server = MatrixMockServer::new().await;
        let user: OwnedUserId = "@alice:localhost".parse().unwrap();
        let device: OwnedDeviceId = "DEVICEID".into();
        let client = server
            .client_builder()
            .logged_in_with_token("1234".to_owned(), user, device)
            .build()
            .await;
        ctx.set_client(Some(client));
        (ctx, server)
    }

    /// The key of alice's camera in `room`.
    fn camera_key(room: &str) -> VideoKey {
        VideoKey {
            room: RoomId::from(room),
            participant: ME.to_owned(),
            source: VideoSource::Camera,
        }
    }

    /// Sends `SetCameraOn` for `room` through `handler`, and returns its request.
    async fn set_camera_on(
        handler: &CallsHandler,
        ctx: &CoreCtx,
        room: &str,
        on: bool,
    ) -> RequestId {
        let request = RequestId::next();
        handler
            .handle(
                CallsCmd::SetCameraOn {
                    request,
                    room: RoomId::from(room),
                    on,
                },
                ctx,
            )
            .await;
        request
    }

    /// Awaits the `CameraPreview` answer to `request`, and returns whether the preview runs.
    async fn preview_answer(events: &mut broadcast::Receiver<Event>, request: RequestId) -> bool {
        let event = await_event(events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::CameraPreview { .. }))
        })
        .await
        .expect("the preview is answered");
        match event {
            Event::Calls(CallsEvt::CameraPreview {
                request: answered,
                on,
                ..
            }) if answered == request => on,
            other => panic!("{other:?}"),
        }
    }

    /// Starts the preview of `room`, and waits until its first frame is in the channel.
    async fn preview_running(
        handler: &CallsHandler,
        ctx: &CoreCtx,
        events: &mut broadcast::Receiver<Event>,
        room: &str,
    ) {
        let request = set_camera_on(handler, ctx, room, true).await;
        assert!(preview_answer(events, request).await);
        let key = camera_key(room);
        let mut frames = ctx.video_frames().subscribe();
        tokio::time::timeout(
            Duration::from_secs(5),
            frames.wait_for(|map| map.contains_key(&key)),
        )
        .await
        .expect("a frame arrives")
        .expect("the channel is open");
    }

    #[tokio::test]
    async fn set_camera_on_without_port_is_camera_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _server) = camera_ctx(dir.path(), None).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();

        let request = set_camera_on(&handler, &ctx, ROOM, true).await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Error { .. })
        })
        .await
        .expect("an error answers the command");
        assert!(
            matches!(
                &event,
                Event::Error {
                    request: Some(answered),
                    kind: crate::api::ErrorKind::Other(_),
                    ..
                } if *answered == request
            ),
            "{event:?}"
        );
        assert!(ctx.video_frames().borrow().is_empty());
    }

    #[tokio::test]
    async fn set_camera_on_failing_camera_is_camera_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::failing());
        let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();

        let request = set_camera_on(&handler, &ctx, ROOM, true).await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Error { .. })
        })
        .await
        .expect("an error answers the command");
        assert!(
            matches!(
                &event,
                Event::Error {
                    request: Some(answered),
                    kind: crate::api::ErrorKind::Other(_),
                    ..
                } if *answered == request
            ),
            "{event:?}"
        );
        assert!(ctx.video_frames().borrow().is_empty());
    }

    #[tokio::test]
    async fn set_camera_on_not_joined_starts_preview_and_frames_arrive() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::default());
        let (ctx, _server) = camera_ctx(dir.path(), Some(Arc::clone(&camera))).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        let mut frames = ctx.video_frames().subscribe();

        let request = set_camera_on(&handler, &ctx, ROOM, true).await;
        assert!(preview_answer(&mut events, request).await);

        let key = camera_key(ROOM);
        let seen = tokio::time::timeout(
            Duration::from_secs(5),
            frames.wait_for(|map| map.contains_key(&key)),
        )
        .await
        .expect("a frame arrives")
        .expect("the channel is open");
        let frame = seen.get(&key).expect("the preview frame");
        assert_eq!((frame.width, frame.height), (2, 2));
        assert_eq!(camera.devices(), vec![None]);
    }

    #[tokio::test]
    async fn set_camera_off_stops_preview_and_clears_frame() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::default());
        let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        preview_running(&handler, &ctx, &mut events, ROOM).await;

        let request = set_camera_on(&handler, &ctx, ROOM, false).await;

        assert!(!preview_answer(&mut events, request).await);
        assert!(!ctx.video_frames().borrow().contains_key(&camera_key(ROOM)));
    }

    #[tokio::test]
    async fn preview_in_other_room_replaces_previous() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::default());
        let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        preview_running(&handler, &ctx, &mut events, ROOM).await;

        preview_running(&handler, &ctx, &mut events, OTHER_ROOM).await;

        let map: VideoFrames = ctx.video_frames().borrow().clone();
        assert!(
            !map.contains_key(&camera_key(ROOM)),
            "the old preview is gone"
        );
        assert!(map.contains_key(&camera_key(OTHER_ROOM)));
    }

    #[tokio::test]
    async fn preview_swap_stops_old_before_start() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::default());
        let (ctx, _server) = camera_ctx(dir.path(), Some(Arc::clone(&camera))).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        preview_running(&handler, &ctx, &mut events, ROOM).await;

        preview_running(&handler, &ctx, &mut events, OTHER_ROOM).await;

        assert_eq!(
            camera.live_at_start(),
            vec![0, 0],
            "the old capture is stopped before the new one starts"
        );
    }

    #[tokio::test]
    async fn preview_device_swap_keeps_new_entry() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::default());
        let (ctx, _server) = camera_ctx(dir.path(), Some(Arc::clone(&camera))).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        preview_running(&handler, &ctx, &mut events, ROOM).await;

        let request = RequestId::next();
        handler
            .handle(
                CallsCmd::SetCameraDevice {
                    request,
                    device: Some("cam-2".to_owned()),
                },
                &ctx,
            )
            .await;
        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::CameraDeviceSet { .. }))
        })
        .await
        .expect("the device is answered");
        assert!(matches!(
            event,
            Event::Calls(CallsEvt::CameraDeviceSet { request: answered }) if answered == request
        ));

        // The old capture was dropped before the new one started: the entry of the new capture
        // stays, frame after frame, and nothing of the old one removes it.
        let key = camera_key(ROOM);
        let mut frames = ctx.video_frames().subscribe();
        tokio::time::timeout(
            Duration::from_secs(5),
            frames.wait_for(|map| map.contains_key(&key)),
        )
        .await
        .expect("a frame of the new capture arrives")
        .expect("the channel is open");
        // The next frame is a change too: the entry is still there after it.
        tokio::time::timeout(Duration::from_secs(5), frames.changed())
            .await
            .expect("another frame arrives")
            .expect("the channel is open");
        assert!(ctx.video_frames().borrow().contains_key(&key));
        assert_eq!(camera.live_at_start().len(), 2);
    }

    #[tokio::test]
    async fn device_swap_failure_turns_preview_off() {
        let dir = tempfile::tempdir().unwrap();
        // The first start (the preview) works; the restart on the new device fails.
        let camera = Arc::new(FakeCamera::failing_after(1));
        let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        preview_running(&handler, &ctx, &mut events, ROOM).await;

        let request = RequestId::next();
        handler
            .handle(
                CallsCmd::SetCameraDevice {
                    request,
                    device: Some("cam-2".to_owned()),
                },
                &ctx,
            )
            .await;

        let preview = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::CameraPreview { .. }))
        })
        .await
        .expect("the preview is answered");
        assert!(
            matches!(
                &preview,
                Event::Calls(CallsEvt::CameraPreview { request: answered, room, on: false })
                    if *answered == request && room.as_str() == ROOM
            ),
            "{preview:?}"
        );
        let error = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Error { .. })
        })
        .await
        .expect("the failed device is answered with an error");
        assert!(
            matches!(
                &error,
                Event::Error {
                    request: Some(answered),
                    kind: crate::api::ErrorKind::Other(_),
                    ..
                } if *answered == request
            ),
            "{error:?}"
        );
        assert!(!ctx.video_frames().borrow().contains_key(&camera_key(ROOM)));
        assert!(handler.preview.lock().await.is_none(), "no preview runs");
    }

    /// The step a join with the camera runs first: the preview of any room is released, its frames
    /// removed. (A whole join needs a LiveKit service.)
    #[tokio::test]
    async fn release_preview_stops_other_room_preview() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::default());
        let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        preview_running(&handler, &ctx, &mut events, OTHER_ROOM).await;

        let mut preview = handler.preview.lock().await;
        release_preview(&mut preview);
        drop(preview);

        assert!(handler.preview.lock().await.is_none());
        assert!(
            !ctx.video_frames()
                .borrow()
                .contains_key(&camera_key(OTHER_ROOM))
        );
    }

    #[tokio::test]
    async fn set_camera_device_is_stored_and_restarts_preview() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::default());
        let (ctx, _server) = camera_ctx(dir.path(), Some(Arc::clone(&camera))).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        preview_running(&handler, &ctx, &mut events, ROOM).await;

        let request = RequestId::next();
        handler
            .handle(
                CallsCmd::SetCameraDevice {
                    request,
                    device: Some("cam-2".to_owned()),
                },
                &ctx,
            )
            .await;
        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::CameraDeviceSet { .. }))
        })
        .await
        .expect("the device is answered");
        assert!(
            matches!(
                event,
                Event::Calls(CallsEvt::CameraDeviceSet { request: answered }) if answered == request
            ),
            "{event:?}"
        );
        assert_eq!(
            camera.devices(),
            vec![None, Some("cam-2".to_owned())],
            "the running preview restarted on the new device"
        );

        preview_running(&handler, &ctx, &mut events, OTHER_ROOM).await;
        assert_eq!(
            camera.devices().last(),
            Some(&Some("cam-2".to_owned())),
            "a later start uses the stored device"
        );
    }

    /// A camera start blocks its thread for 200 ms. The test runs on one runtime thread, so a task
    /// spawned just before the command only runs if the start leaves that thread free: the start
    /// runs off the runtime, and the preview still starts.
    #[tokio::test]
    async fn camera_start_runs_off_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let camera = Arc::new(FakeCamera::slow(Duration::from_millis(200)));
        let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
        let handler = CallsHandler::default();
        let mut events = ctx.subscribe_events();
        let (sent, mut ran) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _ = sent.send(());
        });

        let request = set_camera_on(&handler, &ctx, ROOM, true).await;

        assert!(
            ran.try_recv().is_ok(),
            "the spawned task ran while the camera started"
        );
        assert!(preview_answer(&mut events, request).await);
    }

    /// A context whose screen source is `screen`, with no camera.
    fn screen_ctx(dir: &Path, screen: Option<Arc<FakeScreen>>) -> CoreCtx {
        let slot = Arc::new(OnceLock::new());
        if let Some(screen) = screen {
            let port: Arc<dyn ScreenSource> = screen;
            let _ = slot.set(port);
        }
        CoreCtx::with_media(
            test_config(dir),
            broadcast::Sender::new(64),
            watch::Sender::new(Arc::default()),
            Arc::default(),
            slot,
        )
    }

    /// Awaits the error answer to `request`, and returns its kind.
    async fn error_answer(
        events: &mut broadcast::Receiver<Event>,
        request: RequestId,
    ) -> crate::api::ErrorKind {
        let event = await_event(events, Duration::from_secs(5), |event| {
            matches!(event, Event::Error { request: Some(answered), .. } if *answered == request)
        })
        .await
        .expect("the command is answered with an error");
        match event {
            Event::Error { kind, .. } => kind,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn list_screen_sources_with_port_lists_them() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = screen_ctx(dir.path(), Some(Arc::new(FakeScreen::default())));
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(CallsCmd::ListScreenSources { request }, &ctx)
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::ScreenSources { .. }))
        })
        .await
        .expect("the screens are answered");
        match event {
            Event::Calls(CallsEvt::ScreenSources {
                request: answered,
                sources,
            }) if answered == request => {
                let ids: Vec<&str> = sources.iter().map(|s| s.id.as_str()).collect();
                assert_eq!(ids, vec!["screen:1", "window:7"]);
            }
            other => panic!("{other:?}"),
        }
    }

    /// A screen port whose listing panics: the blocking task fails.
    struct FailingScreen;

    impl ScreenSource for FailingScreen {
        fn sources(&self) -> Vec<crate::api::calls::ScreenSourceInfo> {
            panic!("the listing fails")
        }

        fn start(
            &self,
            _source: &str,
            _frames: tokio::sync::mpsc::Sender<crate::ports::RgbaFrame>,
        ) -> Result<crate::ports::ScreenCapture, crate::ports::PortError> {
            panic!("no capture in this test")
        }
    }

    #[tokio::test]
    async fn list_screen_sources_that_fails_is_an_error_of_the_request() {
        let dir = tempfile::tempdir().unwrap();
        let slot = Arc::new(OnceLock::new());
        let port: Arc<dyn ScreenSource> = Arc::new(FailingScreen);
        let _ = slot.set(port);
        let ctx = CoreCtx::with_media(
            test_config(dir.path()),
            broadcast::Sender::new(64),
            watch::Sender::new(Arc::default()),
            Arc::default(),
            slot,
        );
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(CallsCmd::ListScreenSources { request }, &ctx)
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Error { request: Some(answered), .. } if *answered == request)
        })
        .await
        .expect("the listing is answered with an error");
        assert!(matches!(
            event,
            Event::Error {
                area: Area::Calls,
                kind: crate::api::ErrorKind::Other(_),
                ..
            }
        ));
    }

    #[tokio::test]
    async fn list_screen_sources_without_port_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = screen_ctx(dir.path(), None);
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(CallsCmd::ListScreenSources { request }, &ctx)
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::ScreenSources { .. }))
        })
        .await
        .expect("the screens are answered");
        match event {
            Event::Calls(CallsEvt::ScreenSources {
                request: answered,
                sources,
            }) if answered == request => assert!(sources.is_empty()),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn set_screen_share_without_port_is_screen_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = screen_ctx(dir.path(), None);
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(
                CallsCmd::SetScreenShare {
                    request,
                    room: RoomId::from(ROOM),
                    source: Some("screen:1".to_owned()),
                },
                &ctx,
            )
            .await;

        assert_eq!(
            error_answer(&mut events, request).await,
            CallsError::ScreenUnavailable.kind()
        );
    }

    #[tokio::test]
    async fn set_screen_share_not_joined_is_not_joined() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = screen_ctx(dir.path(), Some(Arc::new(FakeScreen::default())));
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(
                CallsCmd::SetScreenShare {
                    request,
                    room: RoomId::from(ROOM),
                    source: Some("screen:1".to_owned()),
                },
                &ctx,
            )
            .await;

        assert_eq!(
            error_answer(&mut events, request).await,
            CallsError::NotJoined.kind()
        );
    }

    #[tokio::test]
    async fn stop_screen_share_not_joined_is_not_joined() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(FakeScreen::default());
        let ctx = screen_ctx(dir.path(), Some(Arc::clone(&fake)));
        let mut events = ctx.subscribe_events();
        let request = RequestId::next();

        CallsHandler::default()
            .handle(
                CallsCmd::SetScreenShare {
                    request,
                    room: RoomId::from(ROOM),
                    source: None,
                },
                &ctx,
            )
            .await;

        assert_eq!(
            error_answer(&mut events, request).await,
            CallsError::NotJoined.kind()
        );
        assert!(fake.started().is_empty(), "no capture starts on a stop");
    }
}
