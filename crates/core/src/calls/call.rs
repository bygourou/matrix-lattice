//! Joining and leaving a room call (8.1b): the membership that says this device is in the call,
//! its delayed leave and keep-alive, the ring or notification that starts it, and the LiveKit room
//! the device connects to.
//!
//! A join goes: grant (LiveKit service and JWT), delayed leave, membership, keep-alive, LiveKit
//! connect, then the notification when first. A failure after the delayed leave was created rolls
//! the membership back (see [`publish_presence`]). A leave goes the other way round: the keep-alive
//! stops, the delayed leave is sent now (or the leave is written), then the LiveKit room closes.
//! Without the `calls` feature a join stops before any write (see [`start`]), so the items that only
//! a live call builds are unused in that build.

#![cfg_attr(not(feature = "calls"), allow(dead_code))]

#[cfg(feature = "calls")]
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::Room;
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval_at};
use tracing::{debug, warn};

#[cfg(feature = "calls")]
use tokio::sync::mpsc::UnboundedReceiver;

use super::video::VideoChannel;
#[cfg(feature = "calls")]
use super::video::{LocalCamera, LocalScreen, RemoteVideos, publish_camera, publish_screen};
use crate::ports::{CameraSource, ScreenSource};
#[cfg(feature = "calls")]
use livekit::prelude::RemoteTrack;
#[cfg(feature = "calls")]
use livekit::prelude::TrackSource;

#[cfg(feature = "calls")]
use crate::api::Area;
#[cfg(feature = "calls")]
use crate::api::calls::CallParticipantVm;
#[cfg(feature = "calls")]
use crate::api::calls::{VideoKey, VideoSource};
#[cfg(feature = "calls")]
use crate::api::{CallsEvt, Event};
use crate::api::{
    RoomId,
    calls::{AudioSettings, CallIntent, LocalMediaVm},
};
use crate::ctx::CoreCtx;
#[cfg(feature = "calls")]
use tokio::sync::Notify;

use super::CallsError;
use super::delayed::{DelayedAction, send_delayed_leave, update_delayed};
#[cfg(feature = "calls")]
use super::e2ee::{self, CallKeys};
#[cfg(feature = "calls")]
use super::focus::{self, GrantRequest};
use super::media::JoinMedia;
#[cfg(feature = "calls")]
use super::media::{apply_audio_settings, open_audio, participant_vm, publish_mic};
use super::membership::{
    intent_name, leave_content, live_devices, now_ms, read_state, send_membership,
};
#[cfg(feature = "calls")]
use super::membership::{join_content, state_key};
#[cfg(feature = "calls")]
use livekit::PlatformAudio;
#[cfg(feature = "calls")]
use livekit::e2ee::E2eeOptions;
#[cfg(feature = "calls")]
use livekit::e2ee::manager::E2eeManager;
#[cfg(feature = "calls")]
use livekit::prelude::LocalTrackPublication;
#[cfg(feature = "calls")]
use matrix_sdk::event_handler::EventHandlerDropGuard;

/// The state event type of the ring or notification that starts a call (MSC4075).
pub(crate) const NOTIFICATION_EVENT_TYPE: &str = "org.matrix.msc4075.rtc.notification";
/// How long the receivers keep a notification, in milliseconds.
const NOTIFICATION_LIFETIME_MS: u64 = 90_000;
/// The keep-alive restarts the delayed leave this often. It is shorter than the leave delay.
const RESTART_EVERY: Duration = Duration::from_secs(5);
/// After this many failed restarts in a row, the keep-alive replaces the delayed leave and sends
/// the membership again: two restarts are about ten seconds.
const RESTART_FAILURES_BEFORE_RECOVERY: u32 = 2;
/// The keep-alive sends the membership again this often, before its four hours run out.
const RESEND_EVERY: Duration = Duration::from_secs(3 * 60 * 60);

/// The periods of the keep-alive. A live call uses [`Pace::LIVE`]; the tests use shorter ones, so
/// they run in real time and do not depend on the paused clock and socket I/O.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pace {
    /// How often the delayed leave is restarted.
    pub(crate) restart: Duration,
    /// How often the membership is sent again.
    pub(crate) resend: Duration,
}

impl Pace {
    /// The periods of a live call.
    pub(crate) const LIVE: Pace = Pace {
        restart: RESTART_EVERY,
        resend: RESEND_EVERY,
    };
}

/// How long the LiveKit connect may take before the join fails.
#[cfg(feature = "calls")]
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// The delay ID of a membership: shared by the keep-alive, which replaces it when it recovers, and
/// by the call, which sends it when the call ends. `None` when the homeserver has no delayed events.
type DelayId = Arc<StdMutex<Option<String>>>;

/// The slot of one room: the call this device is in there, if any. Held across a join or a leave,
/// so the two never interleave for one room.
pub(crate) type Slot = AsyncMutex<Option<ActiveCall>>;

/// The membership of this device while it is in a call: the state key, the delayed leave, and the
/// keep-alive task. Dropping it stops the keep-alive; the delayed leave then ends the membership.
pub(crate) struct Presence {
    state_key: String,
    delay: DelayId,
    keep_alive: JoinHandle<()>,
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.keep_alive.abort();
    }
}

/// A call this device is in: the generation of the join, the membership, the LiveKit room, and the
/// task that watches the LiveKit room for a disconnect. Finishing or dropping the call aborts the
/// tasks it owns.
pub(crate) struct ActiveCall {
    pub(crate) generation: u64,
    room: Room,
    /// The room ID of the call, for the video entries.
    room_id: RoomId,
    /// The LiveKit identity of this device (`@user:server:DEVICE`), for the video entries.
    identity: String,
    /// The latest-frame channel of the video.
    frames: VideoChannel,
    /// Whether a screen source was there when the call joined: the UI offers the share only then.
    screen_available: bool,
    presence: Presence,
    #[cfg(feature = "calls")]
    live: livekit::Room,
    /// The platform audio: the microphone and the speaker. `None` without an audio device.
    #[cfg(feature = "calls")]
    audio: Option<PlatformAudio>,
    /// The published microphone. `None` without an audio device, or when the publish failed.
    #[cfg(feature = "calls")]
    mic: Option<LocalTrackPublication>,
    /// The disconnect watch. `None` once it is aborted, or when the watch itself ends the call.
    #[cfg(feature = "calls")]
    watch: Option<JoinHandle<()>>,
    /// The published camera: its capture and its track publication. `None` when the camera is off.
    #[cfg(feature = "calls")]
    camera: Option<(LocalCamera, LocalTrackPublication)>,
    /// The published screen share: its capture and its track publication. `None` when not sharing.
    #[cfg(feature = "calls")]
    screen: Option<(LocalScreen, LocalTrackPublication)>,
    /// Notified when the camera or the screen capture ends on its own: the room event loop then
    /// stops it.
    #[cfg(feature = "calls")]
    capture_ended: Arc<Notify>,
    /// The call keys of an encrypted room. `None` in an unencrypted room.
    #[cfg(feature = "calls")]
    keys: Option<Arc<CallKeys>>,
    /// The to-device handler that installs the call keys of others. Dropped with the call.
    #[cfg(feature = "calls")]
    key_handler: Option<EventHandlerDropGuard>,
}

impl ActiveCall {
    /// Ends the call: the membership first, then the LiveKit room. On failure the call is left
    /// running (its keep-alive is stopped, its LiveKit room still connected), so the caller can put
    /// it back and try again. The LiveKit room is closed only once the membership is ended.
    pub(crate) async fn finish(&mut self) -> Result<(), CallsError> {
        end_presence(&self.room, &self.presence).await?;
        #[cfg(feature = "calls")]
        {
            if let Some(watch) = self.watch.take() {
                watch.abort();
            }
            if let Some(keys) = &self.keys {
                keys.stop();
            }
            self.key_handler = None;
            self.stop_screen().await;
            self.stop_camera().await;
            if let Err(err) = self.live.close().await {
                debug!("cannot close the LiveKit room: {err}");
            }
            // The media goes after the LiveKit room: the microphone and the speaker stop with the last
            // handle of the platform audio.
            self.mic = None;
            self.audio = None;
        }
        // The remote tracks end with the watch (their entries too); this clears them now.
        self.frames.clear_room(&self.room_id);
        Ok(())
    }

    /// Publishes (`on`) or unpublishes the camera of this device in the call. Turning on needs a
    /// camera `port`; when the camera cannot start or publish, nothing changes and it fails.
    pub(crate) async fn set_camera(
        &mut self,
        on: bool,
        port: Option<&Arc<dyn CameraSource>>,
        device: Option<&str>,
    ) -> Result<(), CallsError> {
        #[cfg(feature = "calls")]
        {
            if !on {
                self.stop_camera().await;
                return Ok(());
            }
            self.stop_ended_camera().await;
            if self.camera.is_some() {
                return Ok(());
            }
            let port = port.ok_or(CallsError::CameraUnavailable)?;
            let key = VideoKey {
                room: self.room_id.clone(),
                participant: self.identity.clone(),
                source: VideoSource::Camera,
            };
            let camera = publish_camera(
                &self.live,
                port,
                key,
                device,
                self.frames.clone(),
                Arc::clone(&self.capture_ended),
            )
            .await?;
            self.camera = Some(camera);
            Ok(())
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = (on, port, device);
            if on {
                Err(CallsError::CameraUnavailable)
            } else {
                Ok(())
            }
        }
    }

    /// Starts sharing the screen `source` (an ID from the screen port) in the call, or switches the
    /// share to it (`Some`), or stops the share (`None`). Starting needs a `port`. When the new source
    /// cannot start or publish, the call fails and the share is off: a switch has already stopped the
    /// old capture and unpublished its track. Only one share runs per call: a switch stops the old
    /// capture before the new one starts, on the same track.
    pub(crate) async fn set_screen(
        &mut self,
        port: Option<&Arc<dyn ScreenSource>>,
        source: Option<&str>,
    ) -> Result<(), CallsError> {
        #[cfg(feature = "calls")]
        {
            let Some(id) = source else {
                self.stop_screen().await;
                return Ok(());
            };
            let port = port.ok_or(CallsError::ScreenUnavailable)?;
            if let Some((screen, publication)) = self.screen.take() {
                match screen.switch(port, id, self.frames.clone()).await {
                    Ok(next) => self.screen = Some((next, publication)),
                    Err(err) => {
                        self.unpublish(&publication).await;
                        return Err(err);
                    }
                }
                return Ok(());
            }
            let key = VideoKey {
                room: self.room_id.clone(),
                participant: self.identity.clone(),
                source: VideoSource::Screenshare,
            };
            let screen = publish_screen(
                &self.live,
                port,
                key,
                id,
                self.frames.clone(),
                Arc::clone(&self.capture_ended),
            )
            .await?;
            self.screen = Some(screen);
            Ok(())
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = (port, source);
            Err(CallsError::ScreenUnavailable)
        }
    }

    /// Unpublishes the screen track and stops the capture. Does nothing when not sharing.
    #[cfg(feature = "calls")]
    async fn stop_screen(&mut self) {
        if let Some((screen, publication)) = self.screen.take() {
            self.unpublish(&publication).await;
            drop(screen);
        }
    }

    /// Stops the share when its capture ended on its own. Returns whether it did.
    #[cfg(feature = "calls")]
    async fn stop_ended_screen(&mut self) -> bool {
        if self
            .screen
            .as_ref()
            .is_some_and(|(screen, _)| screen.has_ended())
        {
            self.stop_screen().await;
            true
        } else {
            false
        }
    }

    /// Unpublishes the camera track and stops the capture when the capture ended on its own.
    /// Returns whether it did.
    #[cfg(feature = "calls")]
    async fn stop_ended_camera(&mut self) -> bool {
        if self
            .camera
            .as_ref()
            .is_some_and(|(camera, _)| camera.has_ended())
        {
            self.stop_camera().await;
            true
        } else {
            false
        }
    }

    /// Stops the camera and the share whose captures ended on their own. Returns whether any did.
    #[cfg(feature = "calls")]
    async fn stop_ended_captures(&mut self) -> bool {
        let camera = self.stop_ended_camera().await;
        let screen = self.stop_ended_screen().await;
        camera || screen
    }

    /// Moves the published camera to `device`. The old capture is stopped before the new one starts,
    /// and the new one feeds the same track. When the new capture cannot start, the camera is off:
    /// its track is unpublished and the error is returned. Does nothing when the camera is off.
    pub(crate) async fn restart_camera(
        &mut self,
        port: &Arc<dyn CameraSource>,
        device: Option<&str>,
    ) -> Result<(), CallsError> {
        #[cfg(feature = "calls")]
        {
            let Some((camera, publication)) = self.camera.take() else {
                return Ok(());
            };
            let key = camera.key().clone();
            let ended = camera.ended();
            let source = camera.detach();
            drop(camera);
            match LocalCamera::start(port, device, key, self.frames.clone(), ended).await {
                Ok(next) => {
                    if let Some(source) = source {
                        next.attach(source);
                    }
                    self.camera = Some((next, publication));
                    Ok(())
                }
                Err(err) => {
                    self.unpublish(&publication).await;
                    Err(err)
                }
            }
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = (port, device);
            Ok(())
        }
    }

    /// Unpublishes the camera track and stops the capture. Does nothing when the camera is off.
    #[cfg(feature = "calls")]
    async fn stop_camera(&mut self) {
        if let Some((camera, publication)) = self.camera.take() {
            self.unpublish(&publication).await;
            drop(camera);
        }
    }

    /// Unpublishes the camera track `publication` from the LiveKit room. A failure is logged.
    #[cfg(feature = "calls")]
    async fn unpublish(&self, publication: &LocalTrackPublication) {
        if let Err(err) = self
            .live
            .local_participant()
            .unpublish_track(&publication.sid())
            .await
        {
            debug!("cannot unpublish the camera: {err}");
        }
    }

    /// The local media of this device in the call.
    pub(crate) fn local_media(&self) -> LocalMediaVm {
        LocalMediaVm {
            audio_available: self.has_mic(),
            mic_muted: self.mic_muted(),
            camera_on: self.has_camera(),
            screen_sharing: self.has_screen(),
            screen_share_available: self.screen_available,
        }
    }

    /// Whether a screen share track is published.
    fn has_screen(&self) -> bool {
        #[cfg(feature = "calls")]
        {
            self.screen.is_some()
        }
        #[cfg(not(feature = "calls"))]
        {
            false
        }
    }

    /// Whether a camera track is published.
    fn has_camera(&self) -> bool {
        #[cfg(feature = "calls")]
        {
            self.camera.is_some()
        }
        #[cfg(not(feature = "calls"))]
        {
            false
        }
    }

    /// Whether a microphone track is published.
    fn has_mic(&self) -> bool {
        #[cfg(feature = "calls")]
        {
            self.mic.is_some()
        }
        #[cfg(not(feature = "calls"))]
        {
            false
        }
    }

    /// Whether the published microphone is muted.
    fn mic_muted(&self) -> bool {
        #[cfg(feature = "calls")]
        {
            self.mic
                .as_ref()
                .is_some_and(LocalTrackPublication::is_muted)
        }
        #[cfg(not(feature = "calls"))]
        {
            false
        }
    }

    /// Mutes or unmutes the published microphone, on the server. Does nothing without a microphone.
    pub(crate) fn set_mic_muted(&self, muted: bool) {
        #[cfg(feature = "calls")]
        {
            if let Some(mic) = &self.mic {
                if muted {
                    mic.mute();
                } else {
                    mic.unmute();
                }
            }
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = muted;
        }
    }

    /// Applies `settings` to the platform audio of the call: devices and processing.
    pub(crate) async fn apply_settings(&self, settings: &AudioSettings) {
        #[cfg(feature = "calls")]
        {
            if let Some(audio) = self.audio.clone() {
                let settings = settings.clone();
                if let Err(err) =
                    tokio::task::spawn_blocking(move || apply_audio_settings(&audio, &settings))
                        .await
                {
                    debug!("cannot apply the audio settings: {err}");
                }
            }
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = settings;
        }
    }
}

impl Drop for ActiveCall {
    fn drop(&mut self) {
        #[cfg(feature = "calls")]
        {
            if let Some(watch) = self.watch.take() {
                watch.abort();
            }
        }
    }
}

/// The content of the ring or notification that starts a call. It points at the membership event
/// that started it. `ring` is set for a direct message of two.
pub(crate) fn notification_content(
    ring: bool,
    intent: &CallIntent,
    membership_id: &str,
    sender_ts: u64,
    room_id: &str,
) -> Value {
    json!({
        "notification_type": if ring { "ring" } else { "notification" },
        "sender_ts": sender_ts,
        "lifetime": NOTIFICATION_LIFETIME_MS,
        "m.mentions": {"room": true, "user_ids": []},
        "m.call.intent": intent_name(intent),
        "slot_id": format!("m.call#{room_id}"),
        "msc4354_sticky_key": format!("m.call#{room_id}"),
        "m.relates_to": {"rel_type": "m.reference", "event_id": membership_id},
    })
}

/// Publishes the membership `membership` of `me` (user, device) under `state_key` in `room`, then
/// runs `connect` (the LiveKit connect of a live call), and returns the presence with the value of
/// `connect`.
///
/// Schedules the delayed leave, sends the membership, starts the keep-alive, then waits for
/// `connect`. A failure at any step after the delayed leave was created rolls the membership back:
/// the delayed leave is sent now, or, without one, the leave is written when the membership may
/// have been written. The ring or notification comes last, once `connect` succeeded, and only when
/// no other device is live in the call. A failed notification is logged and does not fail the join.
pub(crate) async fn publish_presence<T>(
    room: &Room,
    state_key: &str,
    me: (&str, &str),
    membership: Value,
    intent: &CallIntent,
    pace: Pace,
    connect: impl Future<Output = Result<T, CallsError>>,
) -> Result<(Presence, T), CallsError> {
    let delay: DelayId = Arc::new(StdMutex::new(send_delayed_leave(room, state_key).await?));
    let mut written = false;
    let (first, event_id) =
        match write_membership(room, state_key, me, &membership, &mut written).await {
            Ok(joined) => joined,
            Err(err) => {
                if let Err(undo) = end_membership(room, state_key, &delay, written).await {
                    debug!("cannot undo the membership after a failed join: {undo}");
                }
                return Err(err);
            }
        };
    let presence = Presence {
        state_key: state_key.to_owned(),
        keep_alive: spawn_keep_alive(
            room.clone(),
            state_key.to_owned(),
            Arc::clone(&delay),
            membership,
            pace,
        ),
        delay,
    };
    let value = match connect.await {
        Ok(value) => value,
        Err(err) => {
            if let Err(undo) = end_presence(room, &presence).await {
                debug!("cannot undo the membership after a failed connect: {undo}");
            }
            return Err(err);
        }
    };
    if first && let Err(err) = notify(room, intent, &event_id).await {
        warn!("cannot notify the room of the call: {err}");
    }
    Ok((presence, value))
}

/// Reads the call and writes the membership. Returns whether no other device was live, and the
/// event ID of the membership. `written` is set before the membership is sent, because a failed
/// send may still have written it.
async fn write_membership(
    room: &Room,
    state_key: &str,
    me: (&str, &str),
    membership: &Value,
    written: &mut bool,
) -> Result<(bool, String), CallsError> {
    let members = read_state(room).await?;
    let first = !live_devices(&members, now_ms())
        .iter()
        .any(|device| device.vm.user.as_str() != me.0 || device.vm.device.as_str() != me.1);
    *written = true;
    let event_id = send_membership(room, state_key, membership.clone()).await?;
    Ok((first, event_id))
}

/// Sends the ring (a direct message of two joined members) or the notification of a call that
/// started with the membership `membership_id`.
async fn notify(room: &Room, intent: &CallIntent, membership_id: &str) -> Result<(), CallsError> {
    let ring = room.is_direct().await.unwrap_or(false) && room.joined_members_count() == 2;
    let content = notification_content(
        ring,
        intent,
        membership_id,
        now_ms(),
        room.room_id().as_str(),
    );
    room.send_raw(NOTIFICATION_EVENT_TYPE, content).await?;
    Ok(())
}

/// The delay ID that is current, if there is one.
fn current_delay(delay: &DelayId) -> Option<String> {
    delay.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Keeps the membership alive until it is aborted: restarts the delayed leave every
/// [`RESTART_EVERY`], and sends `membership` again every [`RESEND_EVERY`].
///
/// A failed restart is retried at the next tick. After [`RESTART_FAILURES_BEFORE_RECOVERY`]
/// failures in a row, [`recover`] replaces the delayed leave and sends the membership again. Missed
/// ticks are skipped, so a slow restart does not make a burst of them.
fn spawn_keep_alive(
    room: Room,
    state_key: String,
    delay: DelayId,
    membership: Value,
    pace: Pace,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut restart = interval_at(Instant::now() + pace.restart, pace.restart);
        restart.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut resend = interval_at(Instant::now() + pace.resend, pace.resend);
        resend.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut failures: u32 = 0;
        loop {
            tokio::select! {
                _ = restart.tick() => {
                    if let Some(id) = current_delay(&delay) {
                        match update_delayed(&room, &id, DelayedAction::Restart).await {
                            Ok(()) => failures = 0,
                            Err(err) => {
                                failures += 1;
                                warn!("cannot restart the delayed leave ({failures} in a row): {err}");
                                if failures >= RESTART_FAILURES_BEFORE_RECOVERY
                                    && recover(&room, &state_key, &delay, &membership).await
                                {
                                    failures = 0;
                                }
                            }
                        }
                    }
                }
                _ = resend.tick() => {
                    if let Err(err) = send_membership(&room, &state_key, membership.clone()).await {
                        warn!("cannot renew the membership: {err}");
                    }
                }
            }
        }
    })
}

/// Replaces the delayed leave of a membership whose restarts fail, then sends the membership again.
/// The new delay ID is stored as soon as it exists, so the next restart uses it even when the
/// membership cannot be sent. Returns whether the membership was sent.
async fn recover(room: &Room, state_key: &str, delay: &DelayId, membership: &Value) -> bool {
    match send_delayed_leave(room, state_key).await {
        Ok(fresh) => *delay.lock().unwrap_or_else(PoisonError::into_inner) = fresh,
        Err(err) => {
            warn!("cannot create a new delayed leave: {err}");
            return false;
        }
    }
    match send_membership(room, state_key, membership.clone()).await {
        Ok(_) => true,
        Err(err) => {
            warn!("cannot send the membership again: {err}");
            false
        }
    }
}

/// Ends the membership of `presence`: stops the keep-alive, then ends the membership (see
/// [`end_membership`]).
pub(crate) async fn end_presence(room: &Room, presence: &Presence) -> Result<(), CallsError> {
    presence.keep_alive.abort();
    end_membership(room, &presence.state_key, &presence.delay, true).await
}

/// Ends the membership under `state_key`: the delayed leave is sent now. When there is none, or
/// sending it fails, the leave is written, if the membership may have been written (`written`).
/// A delayed leave that cannot be sent is an error only when nothing was written.
async fn end_membership(
    room: &Room,
    state_key: &str,
    delay: &DelayId,
    written: bool,
) -> Result<(), CallsError> {
    if let Some(id) = current_delay(delay) {
        match update_delayed(room, &id, DelayedAction::Send).await {
            Ok(()) => return Ok(()),
            Err(err) if !written => return Err(err),
            Err(err) => debug!("cannot send the delayed leave now, leaving directly: {err}"),
        }
    }
    if written {
        send_membership(room, state_key, leave_content()).await?;
    }
    Ok(())
}

/// Which join this is and how long it may run before it writes its membership.
#[derive(Clone, Copy, Debug)]
pub(crate) struct JoinTicket {
    /// The generation of the call (see [`ActiveCall::generation`]).
    pub generation: u64,
    /// When the steps before the membership give up (see `focus::before`).
    pub grant_deadline: tokio::time::Instant,
}

/// Joins the call of `room_id` as this device of `client`, with `intent`, as call `ticket.generation`.
///
/// The caller holds `slot` of the room: no other join or leave of that room runs meanwhile. Without
/// the `calls` feature this fails before anything is written.
pub(crate) async fn start(
    ctx: &CoreCtx,
    client: &Client,
    slot: &Arc<Slot>,
    room_id: &RoomId,
    intent: &CallIntent,
    ticket: JoinTicket,
    media: &JoinMedia,
) -> Result<ActiveCall, CallsError> {
    let JoinTicket {
        generation,
        grant_deadline,
    } = ticket;
    #[cfg(not(feature = "calls"))]
    {
        let _ = (
            ctx,
            client,
            slot,
            room_id,
            intent,
            generation,
            media,
            grant_deadline,
        );
        Err(CallsError::Live(
            "this build has no calls feature".to_owned(),
        ))
    }
    #[cfg(feature = "calls")]
    {
        let ruma_room = matrix_sdk::ruma::RoomId::parse(room_id.as_str())
            .map_err(|_| CallsError::InvalidId(room_id.as_str().to_owned()))?;
        let room = client.get_room(&ruma_room).ok_or(CallsError::NoRoom)?;
        let user = client.user_id().ok_or(CallsError::NotLoggedIn)?.to_string();
        let device = client
            .device_id()
            .ok_or(CallsError::NotLoggedIn)?
            .to_string();
        let key = state_key(&user, &device)?;
        let member_id = format!("{user}:{device}");

        // Nothing is written yet: a step that hangs fails the join cleanly at the deadline.
        let service = focus::before(
            grant_deadline,
            "transport discovery",
            focus::service_url(client),
        )
        .await??;
        let grant = focus::before(
            grant_deadline,
            "LiveKit grant",
            focus::fetch_grant(
                client,
                &service,
                GrantRequest {
                    room_id: room_id.as_str(),
                    user_id: &user,
                    device_id: &device,
                    member_id: &member_id,
                },
                ctx.config().proxy.as_deref(),
            ),
        )
        .await??;

        let membership = join_content(
            &user,
            &device,
            &service,
            Some(&grant.url),
            room_id.as_str(),
            intent,
        );
        // In an encrypted room the own call key is made before the connect: the LiveKit room encrypts
        // with it from the start.
        let keys = if room.encryption_state().is_encrypted() {
            Some(Arc::new(CallKeys::new(
                client.clone(),
                ruma_room.clone(),
                member_id.clone(),
            )?))
        } else {
            None
        };
        // The key handler goes first: peers send their keys as soon as they see us, and to-device
        // events are not buffered.
        let key_handler = keys
            .as_ref()
            .map(|keys| e2ee::install_key_handler(client, keys));
        let (presence, (live, events)) = publish_presence(
            &room,
            &key,
            (&user, &device),
            membership,
            intent,
            Pace::LIVE,
            connect_live(
                &grant.url,
                &grant.jwt,
                keys.as_ref().map(|keys| keys.options()),
            ),
        )
        .await?;
        let e2ee = keys
            .as_ref()
            .map(|keys| (Arc::clone(keys), live.e2ee_manager().clone()));
        #[cfg(feature = "calls")]
        let (audio, mic) = open_media(&live, media).await;
        let initial: Vec<livekit::prelude::RemoteParticipant> =
            live.remote_participants().into_values().collect();
        // The watch comes first: it owns the signal that the camera and the share end on their own.
        let (watch, capture_ended) = spawn_disconnect_watch(
            events,
            initial,
            Arc::clone(slot),
            generation,
            room_id.clone(),
            ctx.clone(),
            e2ee,
        );
        // A camera that cannot start or publish leaves the join without video (the logs say why).
        #[cfg(feature = "calls")]
        let camera = if media.camera_on {
            join_camera(
                ctx,
                &live,
                room_id,
                &member_id,
                media.camera_device.as_deref(),
                Arc::clone(&capture_ended),
            )
            .await
        } else {
            None
        };
        Ok(ActiveCall {
            generation,
            room,
            room_id: room_id.clone(),
            identity: member_id,
            frames: ctx.video_channel(),
            screen_available: ctx.screen().is_some(),
            presence,
            live,
            #[cfg(feature = "calls")]
            audio,
            #[cfg(feature = "calls")]
            mic,
            watch: Some(watch),
            #[cfg(feature = "calls")]
            camera,
            #[cfg(feature = "calls")]
            screen: None,
            #[cfg(feature = "calls")]
            capture_ended,
            #[cfg(feature = "calls")]
            keys,
            #[cfg(feature = "calls")]
            key_handler,
        })
    }
}

/// Connects to the LiveKit room at `url` with `jwt`, without tracks, within [`CONNECT_TIMEOUT`].
/// `encryption` is the frame encryption of an encrypted room, `None` otherwise.
#[cfg(feature = "calls")]
async fn connect_live(
    url: &str,
    jwt: &str,
    encryption: Option<E2eeOptions>,
) -> Result<(livekit::Room, UnboundedReceiver<livekit::RoomEvent>), CallsError> {
    let mut options = livekit::RoomOptions::default();
    options.encryption = encryption;
    let connect = livekit::Room::connect(url, jwt, options);
    match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
        Ok(result) => result.map_err(|err| CallsError::Live(err.to_string())),
        Err(_) => Err(CallsError::Live(format!(
            "no answer within {} s",
            CONNECT_TIMEOUT.as_secs()
        ))),
    }
}

/// Joins the media of a call: opens the platform audio with the settings of `media`, then publishes
/// the microphone. Without an audio device, or when the publish fails, the call goes on without a
/// microphone (the logs say why).
#[cfg(feature = "calls")]
async fn open_media(
    live: &livekit::Room,
    media: &JoinMedia,
) -> (Option<PlatformAudio>, Option<LocalTrackPublication>) {
    let settings = media.settings.clone();
    let audio = match tokio::task::spawn_blocking(move || open_audio(&settings)).await {
        Ok(audio) => audio,
        Err(err) => {
            warn!("cannot open the audio device: {err}");
            None
        }
    };
    let Some(audio) = audio else {
        return (None, None);
    };
    let mic = publish_mic(live, &audio, media.mic_muted).await;
    (Some(audio), mic)
}

/// Starts the camera of a join and publishes it. `None` (logged) when there is no camera port or the
/// camera cannot start or publish: the join goes on without video.
#[cfg(feature = "calls")]
async fn join_camera(
    ctx: &CoreCtx,
    live: &livekit::Room,
    room_id: &RoomId,
    identity: &str,
    device: Option<&str>,
    ended: Arc<Notify>,
) -> Option<(LocalCamera, LocalTrackPublication)> {
    let Some(port) = ctx.camera() else {
        warn!("no camera: the call starts without video");
        return None;
    };
    let key = VideoKey {
        room: room_id.clone(),
        participant: identity.to_owned(),
        source: VideoSource::Camera,
    };
    match publish_camera(live, &port, key, device, ctx.video_channel(), ended).await {
        Ok(camera) => Some(camera),
        Err(err) => {
            warn!("the call starts without camera: {err}");
            None
        }
    }
}

/// The last view-model sent per remote participant, by identity: a view-model is sent only when it
/// differs from the last one.
#[cfg(feature = "calls")]
#[derive(Default)]
struct SeenParticipants(HashMap<String, CallParticipantVm>);

#[cfg(feature = "calls")]
impl SeenParticipants {
    /// Sends `participant` to the UI when its view-model differs from the last one sent.
    fn refresh(
        &mut self,
        ctx: &CoreCtx,
        room: &RoomId,
        participant: &livekit::prelude::RemoteParticipant,
    ) {
        let identity = participant.identity().to_string();
        let vm = participant_vm(&identity, participant);
        if self.0.get(&identity) == Some(&vm) {
            return;
        }
        self.0.insert(identity, vm.clone());
        ctx.emit(Event::Calls(CallsEvt::ParticipantChanged {
            room: room.clone(),
            participant: vm,
        }));
    }

    /// Forgets the participant `identity`, which left.
    fn forget(&mut self, identity: &str) {
        self.0.remove(identity);
    }
}

/// The room event loop of a call. It tells the UI about the remote participants (`initial` are the
/// ones already in the room) and the active speakers. When the LiveKit room disconnects on its own,
/// it ends the call and tells the UI with `Left`. When a capture (the camera or the screen share)
/// ends on its own, the returned signal is notified and the capture is stopped. The task acts on the
/// call only while `slot` still holds the call of `generation`, so a call that already left, or a
/// newer one, is not ended. The task is aborted with the call that owns it.
#[cfg(feature = "calls")]
fn spawn_disconnect_watch(
    mut events: UnboundedReceiver<livekit::RoomEvent>,
    initial: Vec<livekit::prelude::RemoteParticipant>,
    slot: Arc<Slot>,
    generation: u64,
    room_id: RoomId,
    ctx: CoreCtx,
    e2ee: Option<(Arc<CallKeys>, E2eeManager)>,
) -> (JoinHandle<()>, Arc<Notify>) {
    let capture_ended = Arc::new(Notify::new());
    let ended = Arc::clone(&capture_ended);
    let task = tokio::spawn(async move {
        let mut seen = SeenParticipants::default();
        // The decoders of the remote video tracks: their entries go when this task ends.
        #[cfg(feature = "calls")]
        let mut videos = RemoteVideos::new(room_id.clone(), ctx.video_channel());
        for participant in &initial {
            seen.refresh(&ctx, &room_id, participant);
            if let Some((keys, _)) = &e2ee {
                e2ee::member_joined(keys, &participant.identity().to_string());
            }
        }
        loop {
            let event = tokio::select! {
                event = events.recv() => match event {
                    Some(event) => event,
                    None => break,
                },
                () = ended.notified() => {
                    end_ended_captures(&slot, generation, &room_id, &ctx).await;
                    continue;
                }
            };
            match event {
                livekit::RoomEvent::ParticipantConnected(participant) => {
                    if let Some((keys, _)) = &e2ee {
                        e2ee::member_joined(keys, &participant.identity().to_string());
                    }
                    seen.refresh(&ctx, &room_id, &participant);
                }
                livekit::RoomEvent::ParticipantDisconnected(participant) => {
                    let identity = participant.identity().to_string();
                    seen.forget(&identity);
                    if let Some((keys, manager)) = &e2ee {
                        e2ee::member_left(keys, manager, &identity);
                    }
                    #[cfg(feature = "calls")]
                    videos.remove_participant(&identity);
                    ctx.emit(Event::Calls(CallsEvt::ParticipantLeft {
                        room: room_id.clone(),
                        identity,
                    }));
                }
                #[cfg(feature = "calls")]
                livekit::RoomEvent::TrackSubscribed {
                    track: RemoteTrack::Video(track),
                    publication,
                    participant,
                } => {
                    let source = if matches!(publication.source(), TrackSource::Screenshare) {
                        VideoSource::Screenshare
                    } else {
                        VideoSource::Camera
                    };
                    let identity = participant.identity().to_string();
                    videos.subscribe(&identity, publication.sid(), source, track);
                    seen.refresh(&ctx, &room_id, &participant);
                }
                #[cfg(feature = "calls")]
                livekit::RoomEvent::TrackUnsubscribed {
                    track,
                    publication,
                    participant,
                } => {
                    if matches!(track, RemoteTrack::Video(_)) {
                        let identity = participant.identity().to_string();
                        videos.unsubscribe(&identity, publication.sid());
                    }
                    seen.refresh(&ctx, &room_id, &participant);
                }
                livekit::RoomEvent::TrackPublished { participant, .. }
                | livekit::RoomEvent::TrackUnpublished { participant, .. }
                | livekit::RoomEvent::TrackSubscribed { participant, .. }
                | livekit::RoomEvent::TrackMuted {
                    participant: livekit::prelude::Participant::Remote(participant),
                    ..
                }
                | livekit::RoomEvent::TrackUnmuted {
                    participant: livekit::prelude::Participant::Remote(participant),
                    ..
                } => seen.refresh(&ctx, &room_id, &participant),
                livekit::RoomEvent::ActiveSpeakersChanged { speakers } => {
                    ctx.emit(Event::Calls(CallsEvt::Speakers {
                        room: room_id.clone(),
                        identities: speakers
                            .iter()
                            .map(|speaker| speaker.identity().to_string())
                            .collect(),
                    }));
                }
                livekit::RoomEvent::Disconnected { .. } => {
                    let call = {
                        let mut guard = slot.lock().await;
                        if guard
                            .as_ref()
                            .is_some_and(|call| call.generation == generation)
                        {
                            guard.take()
                        } else {
                            None
                        }
                    };
                    if let Some(mut call) = call {
                        // This task is the watch: it must not abort itself while it ends the call.
                        call.watch = None;
                        if let Err(err) = call.finish().await {
                            ctx.error(Area::Calls, None, err.kind());
                        }
                        ctx.emit(Event::Calls(CallsEvt::Left {
                            request: None,
                            room: room_id.clone(),
                        }));
                    }
                    break;
                }
                _ => {}
            }
        }
    });
    (task, capture_ended)
}

/// Stops the camera and the share of the call of `generation` whose captures ended on their own, and
/// tells the UI the new local media. A call that already left, or a newer one, is not touched.
#[cfg(feature = "calls")]
async fn end_ended_captures(slot: &Slot, generation: u64, room_id: &RoomId, ctx: &CoreCtx) {
    let mut guard = slot.lock().await;
    let Some(call) = guard.as_mut().filter(|call| call.generation == generation) else {
        return;
    };
    if call.stop_ended_captures().await {
        ctx.emit(Event::Calls(CallsEvt::LocalMedia {
            room: room_id.clone(),
            media: call.local_media(),
        }));
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    #[cfg(not(feature = "calls"))]
    use tokio::sync::broadcast;
    use wiremock::matchers::{
        body_json, body_partial_json, method, path, path_regex, query_param, query_param_is_missing,
    };
    use wiremock::{Mock, Request, ResponseTemplate};

    use super::*;
    #[cfg(not(feature = "calls"))]
    use crate::api::{CallsCmd, ErrorKind, Event, RequestId};
    #[cfg(not(feature = "calls"))]
    use crate::calls::CallsHandler;
    use crate::calls::membership::{join_content, state_key};
    use crate::calls::test_support::{ROOM, SERVICE, joined_room_with_state, member_event};
    #[cfg(not(feature = "calls"))]
    use crate::ctx::AreaHandler;
    #[cfg(not(feature = "calls"))]
    use crate::test_util::{await_event, test_config};

    const ALICE: &str = "@alice:localhost";
    const PHONE: &str = "PHONE";
    const MEMBER_ID: &str = "$member:localhost";

    /// The membership content of alice from her phone, as a join sends it.
    fn alice_join() -> Value {
        join_content(ALICE, PHONE, SERVICE, None, ROOM, &CallIntent::Audio)
    }

    /// The state key of alice on her phone.
    fn alice_key() -> String {
        state_key(ALICE, PHONE).unwrap()
    }

    /// The keep-alive periods of the tests that check the cadence: real time, restarts every 20 ms.
    const FAST: Pace = Pace {
        restart: Duration::from_millis(20),
        resend: RESEND_EVERY,
    };

    /// Publishes alice's join in `room`, with a connect that succeeds.
    async fn join_presence(room: &Room) -> Result<Presence, CallsError> {
        join_presence_at(room, Pace::LIVE).await
    }

    /// Publishes alice's join in `room` with the keep-alive periods `pace`.
    async fn join_presence_at(room: &Room, pace: Pace) -> Result<Presence, CallsError> {
        publish_presence(
            room,
            &alice_key(),
            (ALICE, PHONE),
            alice_join(),
            &CallIntent::Audio,
            pace,
            async { Ok::<(), CallsError>(()) },
        )
        .await
        .map(|(presence, ())| presence)
    }

    /// Mounts the delayed leave: the membership PUT with the delay query parameter. Answers
    /// `response`, and expects `times` calls.
    async fn mount_delayed(server: &MatrixMockServer, response: ResponseTemplate, times: u64) {
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
            ))
            .and(query_param("org.matrix.msc4140.delay", "20000"))
            .and(body_json(json!({})))
            .respond_with(response)
            .expect(times)
            .mount(server.server())
            .await;
    }

    /// Mounts the membership PUT of a join: answers `response`, and expects `times` calls.
    async fn mount_join_with(server: &MatrixMockServer, response: ResponseTemplate, times: u64) {
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
            ))
            .and(query_param_is_missing("org.matrix.msc4140.delay"))
            .and(body_partial_json(json!({"application": "m.call"})))
            .respond_with(response)
            .expect(times)
            .mount(server.server())
            .await;
    }

    /// Mounts the membership PUT of a join that succeeds, and expects `times` calls.
    async fn mount_join(server: &MatrixMockServer, times: u64) {
        mount_join_with(
            server,
            ResponseTemplate::new(200).set_body_json(json!({"event_id": MEMBER_ID})),
            times,
        )
        .await;
    }

    /// Mounts the notification PUT, and expects `times` calls.
    async fn mount_notification(server: &MatrixMockServer, times: u64) {
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/send/org\.matrix\.msc4075\.rtc\.notification/",
            ))
            .and(body_partial_json(json!({
                "notification_type": "notification",
                "lifetime": 90000,
                "msc4354_sticky_key": format!("m.call#{ROOM}"),
                "m.relates_to": {"event_id": MEMBER_ID},
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$notif"})))
            .expect(times)
            .mount(server.server())
            .await;
    }

    /// Mounts the action endpoint of delayed event `delay_id` for `action`, and expects `times`.
    async fn mount_action(
        server: &MatrixMockServer,
        delay_id: &str,
        action: &str,
        response: ResponseTemplate,
        times: u64,
    ) {
        Mock::given(method("POST"))
            .and(path(format!(
                "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/{delay_id}/{action}"
            )))
            .respond_with(response)
            .expect(times)
            .mount(server.server())
            .await;
    }

    fn delayed_ok() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({"delay_id": "d1"}))
    }

    fn delayed_unsupported() -> ResponseTemplate {
        ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_UNRECOGNIZED",
            "error": "unrecognised request",
        }))
    }

    fn server_error() -> ResponseTemplate {
        ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN",
            "error": "failed",
        }))
    }

    fn ok_empty() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({}))
    }

    /// A membership of bob from his laptop that is live now (created now, so it has not expired).
    fn bob_live_content() -> Value {
        let mut content = join_content(
            "@bob:localhost",
            "LAPTOP",
            SERVICE,
            None,
            ROOM,
            &CallIntent::Video,
        );
        content["created_ts"] = json!(now_ms());
        content
    }

    /// Waits, in real time and for at most five seconds, until the mock server has received `count`
    /// requests that `pred` accepts. Returns how many it has received by then.
    async fn wait_for_requests(
        server: &MatrixMockServer,
        count: usize,
        pred: impl Fn(&Request) -> bool,
    ) -> usize {
        let mut seen = 0;
        for _ in 0..1000 {
            let requests = server
                .server()
                .received_requests()
                .await
                .unwrap_or_default();
            seen = requests.iter().filter(|request| pred(request)).count();
            if seen >= count {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        seen
    }

    /// Mounts an action endpoint of delayed event `delay_id` that answers `response` to any number
    /// of calls.
    async fn mount_action_any(
        server: &MatrixMockServer,
        delay_id: &str,
        action: &str,
        response: ResponseTemplate,
    ) {
        Mock::given(method("POST"))
            .and(path(format!(
                "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/{delay_id}/{action}"
            )))
            .respond_with(response)
            .mount(server.server())
            .await;
    }

    /// Whether a request is a restart of delayed event `delay_id`.
    fn restart_of(delay_id: &'static str) -> impl Fn(&Request) -> bool {
        move |request| {
            request
                .url
                .path()
                .ends_with(&format!("/{delay_id}/restart"))
        }
    }

    /// Whether a request is the membership PUT of a join.
    /// Whether a request writes the membership now (a delayed leave has the delay query parameter).
    fn membership_put(request: &Request) -> bool {
        request.method.as_str() == "PUT"
            && request
                .url
                .path()
                .contains("/state/org.matrix.msc3401.call.member/")
            && !request
                .url
                .query_pairs()
                .any(|(key, _)| key == "org.matrix.msc4140.delay")
    }

    #[tokio::test]
    async fn join_sends_delayed_leave_membership_and_notification_when_first() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_delayed(&server, delayed_ok(), 1).await;
        mount_join(&server, 1).await;
        mount_notification(&server, 1).await;

        let presence = join_presence(&room).await.unwrap();

        assert_eq!(current_delay(&presence.delay).as_deref(), Some("d1"));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn join_skips_notification_when_others_present() {
        let server = MatrixMockServer::new().await;
        let bob = member_event(
            "$bob",
            "@bob:localhost",
            "_@bob:localhost_LAPTOP_m.call",
            bob_live_content(),
        );
        let (_client, room) = joined_room_with_state(&server, vec![bob]).await;
        mount_delayed(&server, delayed_ok(), 1).await;
        mount_join(&server, 1).await;
        mount_notification(&server, 0).await;

        join_presence(&room).await.unwrap();

        server.server().verify().await;
    }

    #[tokio::test]
    async fn join_continues_when_delayed_events_unsupported() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_delayed(&server, delayed_unsupported(), 1).await;
        mount_join(&server, 1).await;
        mount_notification(&server, 1).await;

        let presence = join_presence(&room).await.unwrap();

        assert_eq!(current_delay(&presence.delay), None);
        server.server().verify().await;
    }

    #[tokio::test]
    async fn join_rolls_back_when_membership_fails() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_delayed(&server, delayed_ok(), 1).await;
        mount_join_with(&server, server_error(), 1).await;
        mount_action(&server, "d1", "send", ok_empty(), 1).await;
        mount_notification(&server, 0).await;

        let result = join_presence(&room).await;

        assert!(result.is_err());
        server.server().verify().await;
    }

    #[tokio::test]
    async fn join_rolls_back_when_connect_fails() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_delayed(&server, delayed_ok(), 1).await;
        mount_join(&server, 1).await;
        mount_action(&server, "d1", "send", ok_empty(), 1).await;
        mount_notification(&server, 0).await;

        let result = publish_presence(
            &room,
            &alice_key(),
            (ALICE, PHONE),
            alice_join(),
            &CallIntent::Audio,
            Pace::LIVE,
            async { Err::<(), _>(CallsError::Live("refused".to_owned())) },
        )
        .await;

        assert!(matches!(result, Err(CallsError::Live(_))));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn leave_sends_the_delayed_leave_now() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_delayed(&server, delayed_ok(), 1).await;
        mount_join(&server, 1).await;
        mount_notification(&server, 1).await;
        // The leave is sent by the homeserver, so no leave is written by the client.
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
            ))
            .and(query_param_is_missing("org.matrix.msc4140.delay"))
            .and(body_json(json!({})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$leave"})))
            .expect(0)
            .mount(server.server())
            .await;
        mount_action(&server, "d1", "send", ok_empty(), 1).await;
        let presence = join_presence(&room).await.unwrap();

        end_presence(&room, &presence).await.unwrap();

        server.server().verify().await;
    }

    #[tokio::test]
    async fn leave_without_delay_sends_empty_membership() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_delayed(&server, delayed_unsupported(), 1).await;
        mount_join(&server, 1).await;
        mount_notification(&server, 1).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
            ))
            .and(query_param_is_missing("org.matrix.msc4140.delay"))
            .and(body_json(json!({})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$leave"})))
            .expect(1)
            .mount(server.server())
            .await;
        let presence = join_presence(&room).await.unwrap();

        end_presence(&room, &presence).await.unwrap();

        server.server().verify().await;
    }

    #[tokio::test]
    async fn keep_alive_restarts_the_delayed_leave_on_every_tick() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_delayed(&server, delayed_ok(), 1).await;
        mount_join(&server, 1).await;
        mount_notification(&server, 1).await;
        mount_action_any(&server, "d1", "restart", ok_empty()).await;
        let presence = join_presence_at(&room, FAST).await.unwrap();

        // The period is shortened by `FAST`: the cadence is what is checked, not the five seconds.
        let restarts = wait_for_requests(&server, 3, restart_of("d1")).await;

        drop(presence);
        assert!(restarts >= 3, "{restarts} restarts seen");
    }

    #[tokio::test]
    async fn keep_alive_recreates_the_delayed_leave_and_resends_membership_after_two_failed_restarts()
     {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        // The first delayed leave, then the one that replaces it after the restarts fail.
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
            ))
            .and(query_param("org.matrix.msc4140.delay", "20000"))
            .respond_with(delayed_ok())
            .up_to_n_times(1)
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
            ))
            .and(query_param("org.matrix.msc4140.delay", "20000"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"delay_id": "d2"})))
            .expect(1)
            .mount(server.server())
            .await;
        mount_action(&server, "d1", "restart", server_error(), 2).await;
        mount_action_any(&server, "d2", "restart", ok_empty()).await;
        mount_join(&server, 2).await;
        mount_notification(&server, 1).await;
        let presence = join_presence_at(&room, FAST).await.unwrap();

        // Two failed restarts of d1 start the recovery: a new delayed leave, then the membership.
        assert_eq!(wait_for_requests(&server, 2, restart_of("d1")).await, 2);
        assert_eq!(
            wait_for_requests(&server, 2, membership_put).await,
            2,
            "the membership is sent again"
        );
        assert_eq!(current_delay(&presence.delay).as_deref(), Some("d2"));
        // The next restart uses the new delay ID.
        assert!(wait_for_requests(&server, 1, restart_of("d2")).await >= 1);

        drop(presence);
        // d1 is restarted exactly twice: after the recovery only d2 is restarted.
        server.server().verify().await;
    }

    #[cfg(not(feature = "calls"))]
    #[tokio::test]
    async fn join_fails_without_calls_feature_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(8));
        let server = MatrixMockServer::new().await;
        let (client, _room) = joined_room_with_state(&server, Vec::new()).await;
        ctx.set_client(Some(client));
        mount_delayed(&server, delayed_ok(), 0).await;
        mount_join(&server, 0).await;
        let mut events = ctx.subscribe_events();

        CallsHandler::default()
            .handle(
                CallsCmd::Join {
                    request: RequestId::next(),
                    room: RoomId::from(ROOM),
                    intent: CallIntent::Audio,
                    mic_muted: false,
                    camera_on: false,
                },
                &ctx,
            )
            .await;

        let event = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Error { .. })
        })
        .await
        .expect("an error answers the join");
        assert!(
            matches!(
                event,
                Event::Error {
                    kind: ErrorKind::Other(_),
                    ..
                }
            ),
            "{event:?}"
        );
        server.server().verify().await;
    }
}
