//! The media of a legacy 1:1 call (MSC2746) on LiveKit's libwebrtc (`livekit::webrtc`): one
//! peer connection per call over the process-wide factory, the microphone and camera tracks of
//! the device, the remote camera, and the connection events as machine inputs.
//!
//! Remote audio needs no code here: the peer connection plays it through the platform audio
//! device module, which the call already holds (`PlatformAudio`), as it does for group calls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use livekit::PlatformAudio;
use livekit::prelude::LocalAudioTrack;
use livekit::webrtc::RtcError;
use livekit::webrtc::audio_track::RtcAudioTrack;
use livekit::webrtc::ice_candidate::IceCandidate;
use livekit::webrtc::media_stream_track::MediaStreamTrack;
use livekit::webrtc::peer_connection::{
    AnswerOptions, IceConnectionState, IceGatheringState, OfferOptions, PeerConnection, TrackEvent,
};
use livekit::webrtc::peer_connection_factory::{
    IceServer, PeerConnectionFactory, RtcConfiguration,
};
use livekit::webrtc::session_description::{SdpType, SessionDescription};
use livekit::webrtc::video_track::RtcVideoTrack;
use matrix_sdk::ruma::UInt;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedSender;
use tracing::warn;

use super::event::{Candidate, STREAM_ID, Sdp};
use super::glue::{Command, LegacyError, Peer};
use super::machine::Input;
use crate::api::calls::VideoKey;
use crate::calls::video::{LegacyVideo, LocalCamera, VideoChannel, start_legacy_camera};
use crate::ports::CameraSource;

/// The process-wide peer connection factory, created on first use.
fn factory() -> &'static PeerConnectionFactory {
    static FACTORY: OnceLock<PeerConnectionFactory> = OnceLock::new();
    FACTORY.get_or_init(PeerConnectionFactory::default)
}

/// The camera a call starts with.
pub(crate) struct CameraPlan {
    /// The platform cameras.
    pub(crate) port: Arc<dyn CameraSource>,
    /// The camera id, `None` for the first camera.
    pub(crate) device: Option<String>,
    /// Where the local preview goes.
    pub(crate) key: VideoKey,
    /// Notified when the capture ends on its own.
    pub(crate) ended: Arc<Notify>,
}

/// What a call's media starts with.
pub(crate) struct MediaPlan {
    /// The TURN servers (empty: host candidates only).
    pub(crate) servers: Vec<IceServer>,
    /// The device microphone, and whether it starts muted. `None` when there is none: the call
    /// goes on without audio to send.
    pub(crate) mic: Option<(PlatformAudio, bool)>,
    /// The camera, when the call starts with video.
    pub(crate) camera: Option<CameraPlan>,
    /// Where the remote camera goes: the key of the peer's device.
    pub(crate) remote_key: VideoKey,
    /// The channel the frames of both cameras are written to.
    pub(crate) channel: VideoChannel,
}

/// One legacy call's peer connection. Dropping it closes the connection and stops the cameras.
pub(crate) struct LegacyPeer {
    pc: PeerConnection,
    /// The local camera: its capture stops when this is dropped.
    camera: Option<LocalCamera>,
    /// The remote cameras, decoded until the peer is dropped.
    remote: Arc<Mutex<Vec<LegacyVideo>>>,
    /// Whether the peer's video is muted: a remote camera that starts later starts paused.
    remote_muted: Arc<AtomicBool>,
    /// The local microphone track, to mute it.
    mic: Option<RtcAudioTrack>,
    /// The local camera track, to mute it. `None` when the call has no camera: the camera is chosen
    /// when the call starts (renegotiating a video track in is not done yet).
    video: Option<RtcVideoTrack>,
}

impl LegacyPeer {
    /// Creates the connection with the tracks of `plan`. Candidates, connection changes and the
    /// end of the gathering go to `inputs` as machine inputs. A missing microphone or camera does
    /// not fail: the call goes on without it. Fails only when the connection cannot be created.
    pub(crate) async fn connect(
        plan: MediaPlan,
        inputs: UnboundedSender<Command>,
    ) -> Result<Self, LegacyError> {
        // Non-exhaustive: the fields are set on the default, one by one.
        let mut config = RtcConfiguration::default();
        config.ice_servers.extend(plan.servers);
        let pc = factory()
            .create_peer_connection(config)
            .map_err(media_error)?;

        let remote = Arc::new(Mutex::new(Vec::new()));
        // libwebrtc calls `on_track` from its own thread: the decoder is spawned on this runtime.
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|err| LegacyError::Media(err.to_string()))?;
        let (tx, key, channel) = (
            inputs.clone(),
            plan.remote_key.clone(),
            plan.channel.clone(),
        );
        let sink = Arc::clone(&remote);
        let remote_muted = Arc::new(AtomicBool::new(false));
        let muted = Arc::clone(&remote_muted);
        pc.on_track(Some(Box::new(move |event: TrackEvent| {
            if let MediaStreamTrack::Video(track) = event.track {
                let video = LegacyVideo::start(&runtime, channel.clone(), key.clone(), track);
                video.set_paused(muted.load(Ordering::SeqCst));
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(video);
            }
        })));
        pc.on_ice_candidate(Some(Box::new(move |candidate: IceCandidate| {
            let _ = tx.send(Command::Input(Input::LocalCandidate(candidate_of(
                &candidate,
            ))));
        })));
        let tx = inputs.clone();
        pc.on_ice_gathering_state_change(Some(Box::new(move |state| {
            if state == IceGatheringState::Complete {
                let _ = tx.send(Command::Input(Input::LocalCandidatesDone));
            }
        })));
        let tx = inputs;
        pc.on_ice_connection_state_change(Some(Box::new(move |state| match state {
            IceConnectionState::Connected | IceConnectionState::Completed => {
                let _ = tx.send(Command::Input(Input::Connected));
            }
            IceConnectionState::Failed => {
                let _ = tx.send(Command::Input(Input::IceFailed));
            }
            IceConnectionState::Disconnected => {
                let _ = tx.send(Command::Input(Input::IceDisconnected));
            }
            _ => {}
        })));

        let mic = match plan.mic {
            Some((audio, muted)) => add_microphone(&pc, &audio, muted),
            None => None,
        };
        let (camera, video) = match plan.camera {
            Some(camera) => match start_camera(&pc, camera, plan.channel.clone()).await {
                Some((camera, track)) => (Some(camera), Some(track)),
                None => (None, None),
            },
            None => (None, None),
        };
        Ok(Self {
            pc,
            camera,
            remote,
            remote_muted,
            mic,
            video,
        })
    }

    /// Whether the call has a camera track (it started with the camera).
    pub(crate) fn has_camera(&self) -> bool {
        self.video.is_some()
    }
}

/// Adds the device microphone as an audio track, muted when `muted`. Without it the call goes on
/// without audio to send: the failure is logged.
fn add_microphone(
    pc: &PeerConnection,
    audio: &PlatformAudio,
    muted: bool,
) -> Option<RtcAudioTrack> {
    let track = LocalAudioTrack::create_audio_track("mic", audio.rtc_source());
    let rtc = track.rtc_track();
    if muted {
        rtc.set_enabled(false);
    }
    match pc.add_track(MediaStreamTrack::Audio(rtc.clone()), &[STREAM_ID]) {
        Ok(_) => Some(rtc),
        Err(err) => {
            warn!("cannot add the microphone to the call: {}", err.message);
            None
        }
    }
}

/// Starts the camera of `plan` and adds its track. `None` when the camera does not start: the call
/// goes on without video.
async fn start_camera(
    pc: &PeerConnection,
    plan: CameraPlan,
    channel: VideoChannel,
) -> Option<(LocalCamera, RtcVideoTrack)> {
    match start_legacy_camera(
        &plan.port,
        plan.device.as_deref(),
        plan.key,
        channel,
        plan.ended,
    )
    .await
    {
        Ok((camera, track)) => {
            if let Err(err) = pc.add_track(MediaStreamTrack::Video(track.clone()), &[STREAM_ID]) {
                warn!("cannot add the camera to the call: {}", err.message);
                return None;
            }
            Some((camera, track))
        }
        Err(err) => {
            warn!("the camera is not in the call: {err}");
            None
        }
    }
}

impl Drop for LegacyPeer {
    fn drop(&mut self) {
        // Clear the callbacks first: they hold the remote cameras and the input channel.
        self.pc.on_track(None);
        self.pc.on_ice_candidate(None);
        self.pc.on_ice_gathering_state_change(None);
        self.pc.on_ice_connection_state_change(None);
        self.pc.close();
        self.remote
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

impl Peer for LegacyPeer {
    async fn create_offer(&mut self) -> Result<Sdp, LegacyError> {
        // The offer has a video line only for a call with video: the callee reads the media of the
        // call from it, so a voice call must not offer video.
        let options = OfferOptions {
            ice_restart: false,
            offer_to_receive_audio: true,
            offer_to_receive_video: self.has_camera(),
        };
        let offer = self.pc.create_offer(options).await.map_err(media_error)?;
        Ok(sdp_of(&offer))
    }

    async fn create_answer(&mut self) -> Result<Sdp, LegacyError> {
        let answer = self
            .pc
            .create_answer(AnswerOptions::default())
            .await
            .map_err(media_error)?;
        Ok(sdp_of(&answer))
    }

    async fn set_local(&mut self, sdp: Sdp) -> Result<(), LegacyError> {
        let description = description_of(&sdp)?;
        self.pc
            .set_local_description(description)
            .await
            .map_err(media_error)
    }

    async fn set_remote(&mut self, sdp: Sdp) -> Result<(), LegacyError> {
        let description = description_of(&sdp)?;
        self.pc
            .set_remote_description(description)
            .await
            .map_err(media_error)
    }

    async fn add_candidates(&mut self, candidates: Vec<Candidate>) -> Result<(), LegacyError> {
        for candidate in &candidates {
            let ice = ice_of(candidate)?;
            self.pc.add_ice_candidate(ice).await.map_err(media_error)?;
        }
        Ok(())
    }

    fn set_microphone(&mut self, enabled: bool) {
        if let Some(mic) = &self.mic {
            mic.set_enabled(enabled);
        }
    }

    fn set_camera(&mut self, enabled: bool) {
        if let Some(video) = &self.video {
            video.set_enabled(enabled);
        }
        // The capture keeps running: with the camera off the "You" tile drops its last frame.
        if let Some(camera) = &self.camera {
            camera.set_paused(!enabled);
        }
    }

    fn set_remote_video_muted(&mut self, muted: bool) {
        self.remote_muted.store(muted, Ordering::SeqCst);
        for video in self
            .remote
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            video.set_paused(muted);
        }
    }

    fn close(&mut self) {
        self.pc.close();
    }
}

/// A libwebrtc error as the glue's error.
fn media_error(err: RtcError) -> LegacyError {
    LegacyError::Media(err.message)
}

/// The SDP of a session description, with its Matrix type (`offer`, `answer`, `pranswer`,
/// `rollback`).
fn sdp_of(description: &SessionDescription) -> Sdp {
    let session_type = match description.sdp_type() {
        SdpType::Offer => "offer",
        SdpType::Answer => "answer",
        SdpType::PrAnswer => "pranswer",
        SdpType::Rollback => "rollback",
    };
    Sdp {
        session_type: session_type.to_owned(),
        sdp: description.to_string(),
    }
}

/// The session description of an SDP. Fails on an unknown type or an SDP that does not parse.
fn description_of(sdp: &Sdp) -> Result<SessionDescription, LegacyError> {
    let kind = match sdp.session_type.as_str() {
        "offer" => SdpType::Offer,
        "answer" => SdpType::Answer,
        "pranswer" => SdpType::PrAnswer,
        "rollback" => SdpType::Rollback,
        other => return Err(LegacyError::Media(format!("unknown SDP type {other}"))),
    };
    SessionDescription::parse(&sdp.sdp, kind).map_err(|err| LegacyError::Media(err.to_string()))
}

/// A local candidate as the event carries it.
fn candidate_of(candidate: &IceCandidate) -> Candidate {
    Candidate {
        candidate: candidate.candidate(),
        sdp_mid: Some(candidate.sdp_mid()),
        sdp_m_line_index: u64::try_from(candidate.sdp_mline_index())
            .ok()
            .map(UInt::new_saturating),
    }
}

/// The libwebrtc candidate of a remote candidate. The media line defaults to 0 and the mid to
/// empty, as the event may leave them out.
fn ice_of(candidate: &Candidate) -> Result<IceCandidate, LegacyError> {
    let mid = candidate.sdp_mid.clone().unwrap_or_default();
    let index = candidate
        .sdp_m_line_index
        .and_then(|index| i32::try_from(u64::from(index)).ok())
        .unwrap_or(0);
    IceCandidate::parse(&mid, index, &candidate.candidate)
        .map_err(|err| LegacyError::Media(err.to_string()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::event::{Candidate, Sdp};
    use super::{LegacyPeer, MediaPlan, candidate_of, description_of, ice_of};
    use crate::api::RoomId;
    use crate::api::calls::{VideoKey, VideoSource};
    use crate::calls::legacy::glue::Peer;
    use crate::calls::video::VideoChannel;
    use livekit::webrtc::ice_candidate::IceCandidate;
    use matrix_sdk::ruma::UInt;

    fn sdp(kind: &str, text: &str) -> Sdp {
        Sdp {
            session_type: kind.to_owned(),
            sdp: text.to_owned(),
        }
    }

    /// A real libwebrtc peer with no devices: its offer is local, no network is needed. Without a
    /// camera the offer is audio only, so the callee takes the call for a voice call.
    #[tokio::test]
    async fn offer_of_a_peer_without_devices_is_audio_only() {
        let (inputs, _rx) = tokio::sync::mpsc::unbounded_channel();
        let plan = MediaPlan {
            servers: Vec::new(),
            mic: None,
            camera: None,
            remote_key: VideoKey {
                room: RoomId::from("!room:example.org"),
                participant: "@bob:example.org:BOB".to_owned(),
                source: VideoSource::Camera,
            },
            channel: VideoChannel::new(tokio::sync::watch::Sender::new(Arc::default())),
        };
        let mut peer = LegacyPeer::connect(plan, inputs).await.expect("connect");
        let offer = peer.create_offer().await.expect("offer");
        assert_eq!(offer.session_type, "offer");
        assert!(offer.sdp.contains("m=audio"), "{}", offer.sdp);
        assert!(!offer.sdp.contains("m=video"), "{}", offer.sdp);
    }

    #[test]
    fn unknown_sdp_type_is_refused() {
        assert!(description_of(&sdp("bogus", "v=0")).is_err());
    }

    #[test]
    fn sdp_that_does_not_parse_is_refused() {
        assert!(description_of(&sdp("offer", "not an sdp")).is_err());
    }

    #[test]
    fn remote_candidate_that_does_not_parse_is_refused() {
        let candidate = Candidate {
            candidate: "candidate:garbage".to_owned(),
            sdp_mid: Some("0".to_owned()),
            sdp_m_line_index: Some(UInt::new_saturating(0)),
        };
        assert!(ice_of(&candidate).is_err());
    }

    #[test]
    fn local_candidate_keeps_its_line_and_mid() {
        let line = "candidate:1 1 udp 2122260223 192.168.1.2 54321 typ host";
        let parsed = IceCandidate::parse("audio", 1, line).expect("candidate");
        let event = candidate_of(&parsed);
        assert_eq!(event.sdp_mid.as_deref(), Some("audio"));
        assert_eq!(event.sdp_m_line_index, Some(UInt::new_saturating(1)));
        // libwebrtc may append attributes (e.g. ` generation 0`): the line is the prefix.
        assert!(event.candidate.starts_with(line), "{}", event.candidate);
    }
}
