//! The legacy 1:1 call events (`m.call.*`, MSC2746, VoIP versions 0 and 1) as internal types.
//!
//! ruma's `call::*` types do the wire format. [`parse`] turns received content into a
//! [`CallEvent`], and [`to_content`] turns a [`CallEvent`] this device sends back into ruma
//! content. The signalling machine only sees [`CallEvent`].

use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use std::collections::BTreeMap;

use matrix_sdk::ruma::events::call::answer::CallAnswerEventContent;
use matrix_sdk::ruma::events::call::candidates::{
    CallCandidatesEventContent, Candidate as WireCandidate,
};
use matrix_sdk::ruma::events::call::hangup::{CallHangupEventContent, Reason};
use matrix_sdk::ruma::events::call::invite::CallInviteEventContent;
use matrix_sdk::ruma::events::call::negotiate::CallNegotiateEventContent;
use matrix_sdk::ruma::events::call::reject::CallRejectEventContent;
use matrix_sdk::ruma::events::call::sdp_stream_metadata_changed::CallSdpStreamMetadataChangedEventContent;
use matrix_sdk::ruma::events::call::select_answer::CallSelectAnswerEventContent;
use matrix_sdk::ruma::events::call::{SessionDescription, StreamMetadata, StreamPurpose};
use matrix_sdk::ruma::{OwnedUserId, OwnedVoipId, UInt, VoipVersionId};
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The id of the one media stream of our side of a call (the tracks are added to it), and the key of
/// its `sdp_stream_metadata`.
pub const STREAM_ID: &str = "lattice";

/// Our mute state, as the stream metadata of our invite or answer says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamMute {
    /// Whether the microphone is muted.
    pub audio_muted: bool,
    /// Whether the camera is off (or the call has none).
    pub video_muted: bool,
}

/// The VoIP version of an event. Version 0 has no party IDs and no reject, select-answer or
/// negotiation events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    /// Version `0`, also sent as the integer `0` by old clients.
    V0,
    /// Version `"1"`.
    V1,
}

/// A session description: an SDP offer or answer, as WebRTC names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sdp {
    /// `offer` or `answer` (the `type` field of the WebRTC description).
    pub session_type: String,
    /// The SDP text.
    pub sdp: String,
}

/// One ICE candidate. An empty `candidate` marks the end of the candidates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The candidate line, empty for the end-of-candidates marker.
    pub candidate: String,
    /// The media stream ID of the candidate.
    pub sdp_mid: Option<String>,
    /// The media line index of the candidate.
    pub sdp_m_line_index: Option<UInt>,
}

impl Candidate {
    /// The end-of-candidates marker: no more candidates will be sent.
    pub fn end_of_candidates() -> Self {
        Self {
            candidate: String::new(),
            sdp_mid: None,
            sdp_m_line_index: None,
        }
    }

    /// Whether this is the end-of-candidates marker.
    pub fn is_end(&self) -> bool {
        self.candidate.is_empty()
    }
}

/// Why a call ended, as `m.call.hangup` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HangupReason {
    /// ICE negotiation failed before media flowed.
    IceFailed,
    /// The other party did not answer in time.
    InviteTimeout,
    /// The connection failed after media had flowed.
    IceTimeout,
    /// The user ended the call (the default).
    UserHangup,
    /// This device could not capture media.
    UserMediaFailed,
    /// The user is busy with another call.
    UserBusy,
    /// Something else failed.
    UnknownError,
    /// A reason this version does not know, as sent.
    Other(String),
}

/// A legacy call event, parsed or ready to send.
#[derive(Clone, Debug, PartialEq)]
pub enum CallEvent {
    /// `m.call.invite`: the caller offers a call.
    Invite {
        /// The call.
        call_id: OwnedVoipId,
        /// The caller's session (absent in version 0).
        party_id: Option<OwnedVoipId>,
        /// The VoIP version.
        version: Version,
        /// How long the invite is valid, in milliseconds.
        lifetime: UInt,
        /// The caller's offer.
        offer: Sdp,
        /// The one user the invite is for; `None` for everyone in the room but the sender.
        invitee: Option<OwnedUserId>,
    },
    /// `m.call.answer`: the callee answers.
    Answer {
        /// The call.
        call_id: OwnedVoipId,
        /// The callee's session (absent in version 0).
        party_id: Option<OwnedVoipId>,
        /// The VoIP version.
        version: Version,
        /// The callee's answer.
        answer: Sdp,
    },
    /// `m.call.candidates`: ICE candidates of one session.
    Candidates {
        /// The call.
        call_id: OwnedVoipId,
        /// The session the candidates belong to (absent in version 0).
        party_id: Option<OwnedVoipId>,
        /// The VoIP version.
        version: Version,
        /// The candidates, in order; the end-of-candidates marker may be last.
        candidates: Vec<Candidate>,
    },
    /// `m.call.hangup`: the call ends.
    Hangup {
        /// The call.
        call_id: OwnedVoipId,
        /// The session that hangs up (absent in version 0).
        party_id: Option<OwnedVoipId>,
        /// The VoIP version.
        version: Version,
        /// Why.
        reason: HangupReason,
    },
    /// `m.call.reject` (version 1): the callee declines the invite.
    Reject {
        /// The call.
        call_id: OwnedVoipId,
        /// The callee's session.
        party_id: OwnedVoipId,
        /// The VoIP version.
        version: Version,
    },
    /// `m.call.select_answer` (version 1): the caller picks the answer it accepts.
    SelectAnswer {
        /// The call.
        call_id: OwnedVoipId,
        /// The caller's session.
        party_id: OwnedVoipId,
        /// The session whose answer was picked.
        selected_party_id: OwnedVoipId,
        /// The VoIP version.
        version: Version,
    },
    /// `m.call.negotiate` (version 1): a renegotiation of a connected call.
    Negotiate {
        /// The call.
        call_id: OwnedVoipId,
        /// The session that renegotiates.
        party_id: OwnedVoipId,
        /// The VoIP version.
        version: Version,
        /// How long the negotiation is valid, in milliseconds.
        lifetime: UInt,
        /// The offer or answer of the renegotiation.
        description: Sdp,
    },
    /// `m.call.sdp_stream_metadata_changed` (version 1): the user-media stream of the sender was
    /// muted or unmuted, no negotiation needed.
    SdpStreamMetadataChanged {
        /// The call.
        call_id: OwnedVoipId,
        /// The session that sends it.
        party_id: OwnedVoipId,
        /// The VoIP version.
        version: Version,
        /// The id of the user-media stream the mute state is about.
        stream_id: String,
        /// Whether its audio is muted.
        audio_muted: bool,
        /// Whether its video is muted (the camera is off).
        video_muted: bool,
    },
}

impl CallEvent {
    /// The call this event belongs to.
    pub fn call_id(&self) -> &OwnedVoipId {
        match self {
            Self::Invite { call_id, .. }
            | Self::Answer { call_id, .. }
            | Self::Candidates { call_id, .. }
            | Self::Hangup { call_id, .. }
            | Self::Reject { call_id, .. }
            | Self::SelectAnswer { call_id, .. }
            | Self::Negotiate { call_id, .. }
            | Self::SdpStreamMetadataChanged { call_id, .. } => call_id,
        }
    }

    /// The session that sent this event, if it has one (version 0 events have none).
    pub fn party_id(&self) -> Option<&OwnedVoipId> {
        match self {
            Self::Invite { party_id, .. }
            | Self::Answer { party_id, .. }
            | Self::Candidates { party_id, .. }
            | Self::Hangup { party_id, .. } => party_id.as_ref(),
            Self::Reject { party_id, .. }
            | Self::SelectAnswer { party_id, .. }
            | Self::Negotiate { party_id, .. }
            | Self::SdpStreamMetadataChanged { party_id, .. } => Some(party_id),
        }
    }

    /// The VoIP version of this event.
    pub fn version(&self) -> Version {
        match self {
            Self::Invite { version, .. }
            | Self::Answer { version, .. }
            | Self::Candidates { version, .. }
            | Self::Hangup { version, .. }
            | Self::Reject { version, .. }
            | Self::SelectAnswer { version, .. }
            | Self::Negotiate { version, .. }
            | Self::SdpStreamMetadataChanged { version, .. } => *version,
        }
    }
}

/// Why received content is not a call event this version reads.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    /// The event type is not one of the legacy call events.
    #[error("{0} is not a legacy call event")]
    NotCallEvent(String),
    /// The content does not match the event type.
    #[error("invalid {event_type} content: {reason}")]
    Content {
        /// The event type.
        event_type: String,
        /// What is wrong.
        reason: String,
    },
    /// A VoIP version this version does not know.
    #[error("unknown VoIP version {0}")]
    UnknownVersion(String),
}

/// Parses the content of a legacy call event of type `event_type`.
pub fn parse(event_type: &str, content: &Value) -> Result<CallEvent, ParseError> {
    match event_type {
        "m.call.invite" => {
            let c: CallInviteEventContent = decode(event_type, content)?;
            Ok(CallEvent::Invite {
                version: version(&c.version)?,
                call_id: c.call_id,
                party_id: c.party_id,
                lifetime: c.lifetime,
                offer: sdp(c.offer),
                invitee: c.invitee,
            })
        }
        "m.call.answer" => {
            let c: CallAnswerEventContent = decode(event_type, content)?;
            Ok(CallEvent::Answer {
                version: version(&c.version)?,
                call_id: c.call_id,
                party_id: c.party_id,
                answer: sdp(c.answer),
            })
        }
        "m.call.candidates" => {
            let c: CallCandidatesEventContent = decode(event_type, content)?;
            Ok(CallEvent::Candidates {
                version: version(&c.version)?,
                call_id: c.call_id,
                party_id: c.party_id,
                candidates: c.candidates.into_iter().map(candidate).collect(),
            })
        }
        "m.call.hangup" => {
            let c: CallHangupEventContent = decode(event_type, content)?;
            Ok(CallEvent::Hangup {
                version: version(&c.version)?,
                call_id: c.call_id,
                party_id: c.party_id,
                reason: reason(&c.reason),
            })
        }
        "m.call.reject" => {
            let c: CallRejectEventContent = decode(event_type, content)?;
            Ok(CallEvent::Reject {
                version: version(&c.version)?,
                call_id: c.call_id,
                party_id: c.party_id,
            })
        }
        "m.call.select_answer" => {
            let c: CallSelectAnswerEventContent = decode(event_type, content)?;
            Ok(CallEvent::SelectAnswer {
                version: version(&c.version)?,
                call_id: c.call_id,
                party_id: c.party_id,
                selected_party_id: c.selected_party_id,
            })
        }
        "m.call.negotiate" => {
            let c: CallNegotiateEventContent = decode(event_type, content)?;
            Ok(CallEvent::Negotiate {
                version: version(&c.version)?,
                call_id: c.call_id,
                party_id: c.party_id,
                lifetime: c.lifetime,
                description: sdp(c.description),
            })
        }
        "m.call.sdp_stream_metadata_changed" => {
            let c: CallSdpStreamMetadataChangedEventContent = decode(event_type, content)?;
            // The mute state is read from the user-media stream: a screen share has its own.
            let (stream_id, meta) = c
                .sdp_stream_metadata
                .into_iter()
                .find(|(_, meta)| meta.purpose == StreamPurpose::UserMedia)
                .ok_or_else(|| ParseError::Content {
                    event_type: event_type.to_owned(),
                    reason: "no m.usermedia stream".to_owned(),
                })?;
            Ok(CallEvent::SdpStreamMetadataChanged {
                version: version(&c.version)?,
                call_id: c.call_id,
                party_id: c.party_id,
                stream_id,
                audio_muted: meta.audio_muted,
                video_muted: meta.video_muted,
            })
        }
        other => Err(ParseError::NotCallEvent(other.to_owned())),
    }
}

/// The ruma content of an event this device sends, as given: the machine sets the party ID
/// (none for version 0).
pub fn to_content(event: &CallEvent) -> AnyMessageLikeEventContent {
    match event {
        CallEvent::Invite {
            call_id,
            party_id,
            version,
            lifetime,
            offer,
            invitee,
        } => {
            let mut c = CallInviteEventContent::new(
                call_id.clone(),
                *lifetime,
                wire_sdp(offer),
                wire_version(*version),
            );
            c.party_id = party_id.clone();
            c.invitee = invitee.clone();
            AnyMessageLikeEventContent::CallInvite(c)
        }
        CallEvent::Answer {
            call_id,
            party_id,
            version,
            answer,
        } => {
            let mut c = CallAnswerEventContent::new(
                wire_sdp(answer),
                call_id.clone(),
                wire_version(*version),
            );
            c.party_id = party_id.clone();
            AnyMessageLikeEventContent::CallAnswer(c)
        }
        CallEvent::Candidates {
            call_id,
            party_id,
            version,
            candidates,
        } => {
            let wire = candidates.iter().map(wire_candidate).collect();
            let mut c =
                CallCandidatesEventContent::new(call_id.clone(), wire, wire_version(*version));
            c.party_id = party_id.clone();
            AnyMessageLikeEventContent::CallCandidates(c)
        }
        CallEvent::Hangup {
            call_id,
            party_id,
            version,
            reason,
        } => {
            let mut c = CallHangupEventContent::new(call_id.clone(), wire_version(*version));
            c.party_id = party_id.clone();
            c.reason = wire_reason(reason);
            AnyMessageLikeEventContent::CallHangup(c)
        }
        CallEvent::Reject {
            call_id,
            party_id,
            version,
        } => AnyMessageLikeEventContent::CallReject(CallRejectEventContent::new(
            call_id.clone(),
            party_id.clone(),
            wire_version(*version),
        )),
        CallEvent::SelectAnswer {
            call_id,
            party_id,
            selected_party_id,
            version,
        } => AnyMessageLikeEventContent::CallSelectAnswer(CallSelectAnswerEventContent::new(
            call_id.clone(),
            party_id.clone(),
            selected_party_id.clone(),
            wire_version(*version),
        )),
        CallEvent::Negotiate {
            call_id,
            party_id,
            version,
            lifetime,
            description,
        } => AnyMessageLikeEventContent::CallNegotiate(CallNegotiateEventContent::new(
            call_id.clone(),
            party_id.clone(),
            wire_version(*version),
            *lifetime,
            wire_sdp(description),
        )),
        CallEvent::SdpStreamMetadataChanged {
            call_id,
            party_id,
            version,
            stream_id,
            audio_muted,
            video_muted,
        } => {
            let mut meta = StreamMetadata::new(StreamPurpose::UserMedia);
            meta.audio_muted = *audio_muted;
            meta.video_muted = *video_muted;
            AnyMessageLikeEventContent::CallSdpStreamMetadataChanged(
                CallSdpStreamMetadataChangedEventContent::new(
                    call_id.clone(),
                    party_id.clone(),
                    wire_version(*version),
                    BTreeMap::from([(stream_id.clone(), meta)]),
                ),
            )
        }
    }
}

/// The JSON content of an event this device sends. [`to_content`] plus what ruma cannot say:
/// ruma leaves `audio_muted`/`video_muted` out when `false`, and matrix-js-sdk merges received
/// metadata into the previous one, so an unmute would never apply. Every stream metadata is
/// written with both booleans. Version 1 invites and answers carry the metadata of our stream, so
/// the peer knows its id from the start, with our mute state `mute` at that moment (the other events
/// carry their own state, `mute` is not read for them).
pub fn to_wire(event: &CallEvent, mute: StreamMute) -> Result<Value, serde_json::Error> {
    let mut content = to_content(event);
    match (&mut content, event) {
        (
            AnyMessageLikeEventContent::CallInvite(c),
            CallEvent::Invite {
                version: Version::V1,
                ..
            },
        ) => {
            c.sdp_stream_metadata = user_media_metadata(mute);
        }
        (
            AnyMessageLikeEventContent::CallAnswer(c),
            CallEvent::Answer {
                version: Version::V1,
                ..
            },
        ) => {
            c.sdp_stream_metadata = user_media_metadata(mute);
        }
        _ => {}
    }
    let mut json = serde_json::to_value(&content)?;
    if let Some(Value::Object(streams)) = json.get_mut("sdp_stream_metadata") {
        for meta in streams.values_mut().filter_map(Value::as_object_mut) {
            for key in ["audio_muted", "video_muted"] {
                meta.entry(key).or_insert(Value::Bool(false));
            }
        }
    }
    Ok(json)
}

/// The metadata of our user-media stream, muted as `mute` says.
fn user_media_metadata(mute: StreamMute) -> BTreeMap<String, StreamMetadata> {
    let mut meta = StreamMetadata::new(StreamPurpose::UserMedia);
    meta.audio_muted = mute.audio_muted;
    meta.video_muted = mute.video_muted;
    BTreeMap::from([(STREAM_ID.to_owned(), meta)])
}

fn decode<T: DeserializeOwned>(event_type: &str, content: &Value) -> Result<T, ParseError> {
    T::deserialize(content).map_err(|err| ParseError::Content {
        event_type: event_type.to_owned(),
        reason: err.to_string(),
    })
}

fn version(v: &VoipVersionId) -> Result<Version, ParseError> {
    match v {
        VoipVersionId::V0 => Ok(Version::V0),
        VoipVersionId::V1 => Ok(Version::V1),
        // ruma reads the integer 0 as V0; the string "0" (also sent by some clients) is not.
        other if other.as_ref() == "0" => Ok(Version::V0),
        other => Err(ParseError::UnknownVersion(other.as_ref().to_owned())),
    }
}

fn wire_version(v: Version) -> VoipVersionId {
    match v {
        Version::V0 => VoipVersionId::V0,
        Version::V1 => VoipVersionId::V1,
    }
}

fn sdp(d: SessionDescription) -> Sdp {
    Sdp {
        session_type: d.session_type,
        sdp: d.sdp,
    }
}

fn wire_sdp(d: &Sdp) -> SessionDescription {
    SessionDescription::new(d.session_type.clone(), d.sdp.clone())
}

fn candidate(c: WireCandidate) -> Candidate {
    Candidate {
        candidate: c.candidate,
        sdp_mid: c.sdp_mid,
        sdp_m_line_index: c.sdp_m_line_index,
    }
}

fn wire_candidate(c: &Candidate) -> WireCandidate {
    let mut wire = WireCandidate::new(c.candidate.clone());
    wire.sdp_mid = c.sdp_mid.clone();
    wire.sdp_m_line_index = c.sdp_m_line_index;
    wire
}

fn reason(r: &Reason) -> HangupReason {
    match r.as_str() {
        "ice_failed" => HangupReason::IceFailed,
        "invite_timeout" => HangupReason::InviteTimeout,
        "ice_timeout" => HangupReason::IceTimeout,
        "user_hangup" => HangupReason::UserHangup,
        "user_media_failed" => HangupReason::UserMediaFailed,
        "user_busy" => HangupReason::UserBusy,
        "unknown_error" => HangupReason::UnknownError,
        other => HangupReason::Other(other.to_owned()),
    }
}

fn wire_reason(r: &HangupReason) -> Reason {
    let name = match r {
        HangupReason::IceFailed => "ice_failed",
        HangupReason::InviteTimeout => "invite_timeout",
        HangupReason::IceTimeout => "ice_timeout",
        HangupReason::UserHangup => "user_hangup",
        HangupReason::UserMediaFailed => "user_media_failed",
        HangupReason::UserBusy => "user_busy",
        HangupReason::UnknownError => "unknown_error",
        HangupReason::Other(other) => other.as_str(),
    };
    Reason::from(name)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn vid(s: &str) -> OwnedVoipId {
        OwnedVoipId::from(s)
    }

    fn offer() -> Value {
        json!({ "type": "offer", "sdp": "v=0" })
    }

    #[test]
    fn parse_invite_v1_reads_every_field() {
        let content = json!({
            "call_id": "c1", "party_id": "p1", "version": "1", "lifetime": 60000,
            "offer": offer(), "invitee": "@bob:localhost",
        });
        let event = parse("m.call.invite", &content).expect("invite");
        assert_eq!(
            event,
            CallEvent::Invite {
                call_id: vid("c1"),
                party_id: Some(vid("p1")),
                version: Version::V1,
                lifetime: UInt::new_saturating(60_000),
                offer: Sdp {
                    session_type: "offer".into(),
                    sdp: "v=0".into()
                },
                invitee: Some(OwnedUserId::try_from("@bob:localhost").expect("user")),
            }
        );
    }

    #[test]
    fn parse_version_zero_as_string_and_integer() {
        for version in [json!("0"), json!(0)] {
            let content = json!({
                "call_id": "c1", "version": version, "lifetime": 1000, "offer": offer(),
            });
            let CallEvent::Invite {
                version, party_id, ..
            } = parse("m.call.invite", &content).expect("v0 invite")
            else {
                panic!("not an invite");
            };
            assert_eq!(version, Version::V0);
            assert_eq!(party_id, None, "version 0 has no party");
        }
    }

    #[test]
    fn parse_unknown_version_is_an_error() {
        let content =
            json!({ "call_id": "c1", "party_id": "p", "version": "7", "reason": "user_hangup" });
        assert_eq!(
            parse("m.call.hangup", &content),
            Err(ParseError::UnknownVersion("7".into()))
        );
    }

    #[test]
    fn parse_other_type_is_not_a_call_event() {
        assert_eq!(
            parse("m.room.message", &json!({})),
            Err(ParseError::NotCallEvent("m.room.message".into()))
        );
    }

    #[test]
    fn parse_missing_call_id_is_a_content_error() {
        let content = json!({ "version": "1", "party_id": "p", "answer": offer() });
        assert!(matches!(
            parse("m.call.answer", &content),
            Err(ParseError::Content { .. })
        ));
    }

    #[test]
    fn parse_hangup_defaults_reason_and_keeps_unknown_ones() {
        let plain = json!({ "call_id": "c", "party_id": "p", "version": "1" });
        assert!(matches!(
            parse("m.call.hangup", &plain),
            Ok(CallEvent::Hangup {
                reason: HangupReason::UserHangup,
                ..
            })
        ));
        let odd = json!({ "call_id": "c", "version": "1", "reason": "from_the_future" });
        assert!(matches!(
            parse("m.call.hangup", &odd),
            Ok(CallEvent::Hangup { reason: HangupReason::Other(ref s), .. }) if s == "from_the_future"
        ));
    }

    #[test]
    fn parse_candidates_keeps_the_end_marker() {
        let content = json!({
            "call_id": "c", "party_id": "p", "version": "1",
            "candidates": [
                { "candidate": "a", "sdpMid": "0", "sdpMLineIndex": 0 },
                { "candidate": "" },
            ],
        });
        let CallEvent::Candidates { candidates, .. } =
            parse("m.call.candidates", &content).expect("candidates")
        else {
            panic!("not candidates");
        };
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].sdp_mid.as_deref(), Some("0"));
        assert!(candidates[1].is_end());
    }

    #[test]
    fn parse_select_answer_and_reject_need_v1_fields() {
        let select = json!({
            "call_id": "c", "party_id": "us", "selected_party_id": "them", "version": "1",
        });
        assert!(matches!(
            parse("m.call.select_answer", &select),
            Ok(CallEvent::SelectAnswer { .. })
        ));
        let reject = json!({ "call_id": "c", "party_id": "them", "version": "1" });
        assert!(matches!(
            parse("m.call.reject", &reject),
            Ok(CallEvent::Reject { .. })
        ));
    }

    #[test]
    fn parse_stream_metadata_reads_the_usermedia_mute_state() {
        let content = json!({
            "call_id": "c", "party_id": "them", "version": "1",
            "org.matrix.msc3077.sdp_stream_metadata": {},
            "sdp_stream_metadata": {
                "screen": { "purpose": "m.screenshare", "video_muted": false },
                "cam": { "purpose": "m.usermedia", "audio_muted": false, "video_muted": true },
            },
        });
        assert_eq!(
            parse("m.call.sdp_stream_metadata_changed", &content),
            Ok(CallEvent::SdpStreamMetadataChanged {
                call_id: vid("c"),
                party_id: vid("them"),
                version: Version::V1,
                stream_id: "cam".to_owned(),
                audio_muted: false,
                video_muted: true,
            })
        );
    }

    #[test]
    fn parse_stream_metadata_without_usermedia_is_a_content_error() {
        let content = json!({
            "call_id": "c", "party_id": "them", "version": "1",
            "sdp_stream_metadata": { "s": { "purpose": "m.screenshare" } },
        });
        assert!(matches!(
            parse("m.call.sdp_stream_metadata_changed", &content),
            Err(ParseError::Content { .. })
        ));
    }

    #[test]
    fn to_content_of_stream_metadata_round_trips_through_parse() {
        let event = CallEvent::SdpStreamMetadataChanged {
            call_id: vid("c"),
            party_id: vid("us"),
            version: Version::V1,
            stream_id: STREAM_ID.to_owned(),
            audio_muted: true,
            video_muted: true,
        };
        let AnyMessageLikeEventContent::CallSdpStreamMetadataChanged(content) = to_content(&event)
        else {
            panic!("not a stream metadata event");
        };
        let json = serde_json::to_value(&content).expect("serialize");
        assert_eq!(
            json["sdp_stream_metadata"][STREAM_ID]["purpose"],
            "m.usermedia"
        );
        assert_eq!(json["sdp_stream_metadata"][STREAM_ID]["video_muted"], true);
        assert_eq!(
            parse("m.call.sdp_stream_metadata_changed", &json),
            Ok(event)
        );
    }

    #[test]
    fn to_wire_of_stream_metadata_keeps_false_booleans() {
        let event = CallEvent::SdpStreamMetadataChanged {
            call_id: vid("c"),
            party_id: vid("us"),
            version: Version::V1,
            stream_id: STREAM_ID.to_owned(),
            audio_muted: false,
            video_muted: false,
        };
        let muted = StreamMute {
            audio_muted: true,
            video_muted: true,
        };
        let json = to_wire(&event, muted).expect("serialize");
        let meta = &json["sdp_stream_metadata"][STREAM_ID];
        assert_eq!(meta["purpose"], "m.usermedia");
        assert_eq!(meta["audio_muted"], false);
        assert_eq!(meta["video_muted"], false);
    }

    #[test]
    fn to_wire_of_v1_invite_and_answer_carries_stream_metadata() {
        let sdp = Sdp {
            session_type: "offer".to_owned(),
            sdp: "v=0".to_owned(),
        };
        let invite = CallEvent::Invite {
            call_id: vid("c"),
            party_id: Some(vid("us")),
            version: Version::V1,
            lifetime: UInt::new_saturating(60_000),
            offer: sdp.clone(),
            invitee: None,
        };
        let answer = CallEvent::Answer {
            call_id: vid("c"),
            party_id: Some(vid("us")),
            version: Version::V1,
            answer: Sdp {
                session_type: "answer".to_owned(),
                sdp: "v=0".to_owned(),
            },
        };
        for event in [invite.clone(), answer.clone()] {
            let json = to_wire(&event, StreamMute::default()).expect("serialize");
            let meta = &json["sdp_stream_metadata"][STREAM_ID];
            assert_eq!(meta["purpose"], "m.usermedia");
            assert_eq!(meta["audio_muted"], false);
            assert_eq!(meta["video_muted"], false);
        }
        let states = [(true, false), (false, true), (true, true)];
        for event in [invite, answer] {
            for (audio_muted, video_muted) in states {
                let mute = StreamMute {
                    audio_muted,
                    video_muted,
                };
                let json = to_wire(&event, mute).expect("serialize");
                let meta = &json["sdp_stream_metadata"][STREAM_ID];
                assert_eq!(meta["audio_muted"], audio_muted);
                assert_eq!(meta["video_muted"], video_muted);
            }
        }
    }

    #[test]
    fn accessors_report_call_party_and_version() {
        let event = CallEvent::Reject {
            call_id: vid("c"),
            party_id: vid("p"),
            version: Version::V1,
        };
        assert_eq!(event.call_id(), &vid("c"));
        assert_eq!(event.party_id(), Some(&vid("p")));
        assert_eq!(event.version(), Version::V1);
    }

    #[test]
    fn to_content_round_trips_through_parse() {
        let event = CallEvent::Hangup {
            call_id: vid("c"),
            party_id: Some(vid("p")),
            version: Version::V1,
            reason: HangupReason::IceTimeout,
        };
        let AnyMessageLikeEventContent::CallHangup(content) = to_content(&event) else {
            panic!("not a hangup");
        };
        let json = serde_json::to_value(&content).expect("serialize");
        assert_eq!(json["reason"], "ice_timeout");
        assert_eq!(json["version"], "1");
        assert_eq!(parse("m.call.hangup", &json), Ok(event));
    }

    #[test]
    fn to_content_of_version_zero_has_no_party() {
        let event = CallEvent::Hangup {
            call_id: vid("c"),
            party_id: None,
            version: Version::V0,
            reason: HangupReason::UserBusy,
        };
        let AnyMessageLikeEventContent::CallHangup(content) = to_content(&event) else {
            panic!("not a hangup");
        };
        let json = serde_json::to_value(&content).expect("serialize");
        assert!(json.get("party_id").is_none());
        // The v0 wire form is the integer 0.
        assert_eq!(json["version"], 0);
        assert_eq!(json["reason"], "user_busy");
    }

    #[test]
    fn end_of_candidates_is_empty_and_detected() {
        assert!(Candidate::end_of_candidates().is_end());
        assert!(
            !Candidate {
                candidate: "x".into(),
                sdp_mid: None,
                sdp_m_line_index: None
            }
            .is_end()
        );
    }
}
