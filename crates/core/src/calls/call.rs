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
use std::sync::atomic::AtomicBool;
#[cfg(feature = "calls")]
use std::sync::atomic::Ordering;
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

/// Which join this is and how long it may run before it writes its membership.
#[derive(Clone, Debug)]
pub(crate) struct JoinTicket {
    /// The generation of the call (see [`ActiveCall::generation`]).
    pub generation: u64,
    /// When the steps before the membership give up (see `focus::before`).
    pub grant_deadline: tokio::time::Instant,
    /// Whether the camera the join was asked for is still wanted: false once a
    /// [`crate::api::CallsCmd::SetCameraOn`] turned it off while the join ran.
    pub camera_wanted: Arc<AtomicBool>,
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
        camera_wanted,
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
            camera_wanted,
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
        // One turned off since the join was asked for never starts.
        #[cfg(feature = "calls")]
        let camera = if media.camera_on && camera_wanted.load(Ordering::Acquire) {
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

mod active;
mod participants;
mod presence;

pub(crate) use self::active::ActiveCall;
#[cfg_attr(not(feature = "calls"), allow(unused_imports))]
use self::participants::*;
use self::presence::*;

#[cfg(test)]
mod tests;
