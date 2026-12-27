//! SDK timeline item → `api::timeline::TimelineItem` (W3.1, messages and media; reactions,
//! receipts and send state included). State events come from `state.rs` (W3.9).

use crate::event_cache_ext::RoomEventCacheExt as _;
use matrix_sdk::Room;
use matrix_sdk::ruma::events::room::ImageInfo as SdkImageInfo;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::room::message::{
    AudioMessageEventContent, FormattedBody, MessageFormat, MessageType, VideoMessageEventContent,
};
use matrix_sdk::ruma::events::sticker::StickerMediaSource;
use matrix_sdk::ruma::{EventId as SdkEventId, UInt, UserId as SdkUserId};
use matrix_sdk_base::crypto::types::events::UtdCause;
use matrix_sdk_ui::timeline::{
    EmbeddedEvent, EncryptedMessage, EventSendState, EventTimelineItem, InReplyToDetails,
    LiveLocationState, Message, MsgLikeKind, Profile, ReactionsByKeyBySender, Sticker,
    TimelineDetails, TimelineEventItemId, TimelineItem as SdkItem, TimelineItemContent,
    TimelineItemKind as SdkItemKind, VirtualTimelineItem,
};

use crate::api::crypto::UtdReason;
use crate::api::media::MediaRef;
use crate::api::timeline::{
    CallNotice, EventItem, EventKey, FileInfo, ImageInfo, LiveLocationInfo, MessageContent,
    MessageKind, ReactionGroup, Redaction, ReplyDetails, ReplyMediaKind, ReplyPreview, SendState,
    ThreadSummary, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind, VideoInfo,
    VirtualItem, VoiceInfo,
};
use crate::api::{EventId, ListDiff, MxcUri, UserId};
use crate::crypto::classify_utd;

use super::poll;
use super::poll_end::PollEnds;
use super::sanitize;
use super::state;

/// Converts one SDK item with the default shield (`strict` false), for the tests that
/// do not set the device setting. `own_user` is the logged-in user (for `is_own`,
/// `reacted_by_me` and the read receipts shown).
#[cfg(test)]
pub(super) fn to_vm(item: &SdkItem, own_user: &SdkUserId) -> TimelineItem {
    to_vm_strict(item, own_user, false, &PollEnds::default())
}

/// Converts one SDK item. `strict` is the "exclude insecure devices" setting: it decides
/// the shield of encrypted events (see `event_to_vm`). `ends` holds the verdicts on poll ends.
pub(super) fn to_vm_strict(
    item: &SdkItem,
    own_user: &SdkUserId,
    strict: bool,
    ends: &PollEnds,
) -> TimelineItem {
    let kind = match item.kind() {
        SdkItemKind::Event(event) => {
            TimelineItemKind::Event(Box::new(event_to_vm(event, own_user, strict, ends)))
        }
        SdkItemKind::Virtual(virtual_item) => {
            TimelineItemKind::Virtual(virtual_to_vm(virtual_item))
        }
    };
    TimelineItem {
        id: TimelineItemId(item.unique_id().0.clone()),
        kind,
    }
}

fn virtual_to_vm(item: &VirtualTimelineItem) -> VirtualItem {
    match item {
        VirtualTimelineItem::DateDivider(timestamp) => VirtualItem::DayDivider {
            timestamp_ms: u64::from(timestamp.0),
        },
        VirtualTimelineItem::ReadMarker => VirtualItem::ReadMarker,
        VirtualTimelineItem::TimelineStart => VirtualItem::TimelineStart,
    }
}

fn event_to_vm(
    event: &EventTimelineItem,
    own_user: &SdkUserId,
    strict: bool,
    ends: &PollEnds,
) -> EventItem {
    let content = event.content();
    let reactions = reactions_to_vm(event.reactions(), own_user);
    let encrypted = event.encryption_info().is_some();
    // A poll whose end is not checked yet keeps the SDK's view.
    let end_valid = event
        .event_id()
        .and_then(|id| ends.verdict(id))
        .unwrap_or(true);
    let content_vm = call_line(event)
        .or_else(|| super::stable_poll::line(event, own_user, ends))
        .unwrap_or_else(|| content_to_vm_with(content, Some(own_user), end_valid));
    // Only a redacted event has a redaction to read: the others skip the lookup.
    let redaction = matches!(content_vm, TimelineContent::Redacted)
        .then(|| redaction_to_vm(event))
        .flatten();
    EventItem {
        key: event_key(event.identifier()),
        sender: UserId::from(event.sender().to_string()),
        sender_name: profile_name(event.sender_profile()),
        sender_avatar: profile_avatar(event.sender_profile()),
        timestamp_ms: u64::from(event.timestamp().0),
        is_own: event.is_own(),
        content: content_vm,
        reactions,
        // Everyone who read it, except the logged-in user: the UI hides their own receipt.
        read_by: event
            .read_receipts()
            .keys()
            .filter(|user| user.as_str() != own_user.as_str())
            .map(|user| UserId::from(user.to_string()))
            .collect(),
        send_state: event.send_state().map(send_state_to_vm),
        redaction_pending: event.redaction_send_state().is_some(),
        redaction,
        edited: content.as_message().is_some_and(Message::is_edited),
        in_reply_to: content.in_reply_to().map(|details| reply_to_vm(&details)),
        thread_root: content
            .thread_root()
            .map(|id| EventId::from(id.to_string())),
        thread_summary: content.thread_summary().map(|summary| ThreadSummary {
            replies: summary.num_replies,
            latest: embedded_preview(&summary.latest_event),
        }),
        // Only encrypted events have a shield; a plain event has none.
        shield: encrypted.then(|| crate::crypto::shield_to_vm(event.get_shield(strict))),
        can_edit: event.is_editable(),
        can_reply: event.can_be_replied_to(),
    }
}

/// Who redacted an event and why, from `unsigned.redacted_because` (the redaction event).
/// `None` when the server did not send that event.
fn redaction_to_vm(event: &EventTimelineItem) -> Option<Redaction> {
    let unsigned: serde_json::Value = event
        .original_json()?
        .get_field("unsigned")
        .ok()
        .flatten()?;
    redaction_from_unsigned(&unsigned)
}

/// Fills `redaction` of the redacted remote events of `diff` that have none. The SDK drops the
/// JSON of an event it redacts live (`RemoteEventTimelineItem::redact`, matrix-sdk-ui
/// `event_item/remote.rs`), so `event_to_vm` finds no `unsigned.redacted_because` then. The room's
/// event cache redacts its copy with `apply_redaction` (matrix-sdk-base `room_info.rs`), which
/// keeps the redaction event in `unsigned.redacted_because`: that copy is read back here.
/// A local echo (`redaction_pending`) is left alone, the event cache does not know it yet.
pub(super) async fn fill_redactions(room: &Room, diff: &mut ListDiff<TimelineItem>) {
    let items: Vec<&mut TimelineItem> = match diff {
        ListDiff::Append(values) | ListDiff::Reset(values) => values.iter_mut().collect(),
        ListDiff::PushFront(value)
        | ListDiff::PushBack(value)
        | ListDiff::Insert { value, .. }
        | ListDiff::Set { value, .. } => vec![value],
        _ => return,
    };
    let mut cache = None;
    for item in items {
        let TimelineItemKind::Event(event) = &mut item.kind else {
            continue;
        };
        let EventKey::Remote(id) = &event.key else {
            continue;
        };
        if !matches!(event.content, TimelineContent::Redacted)
            || event.redaction.is_some()
            || event.redaction_pending
        {
            continue;
        }
        if cache.is_none() {
            cache = room.event_cache().await.ok();
        }
        let Some((cache, _handles)) = &cache else {
            return;
        };
        let Ok(sdk_id) = <&SdkEventId>::try_from(id.as_str()) else {
            continue;
        };
        let found = cache.find_event(sdk_id).await.ok().flatten();
        event.redaction = found
            .and_then(|found| {
                found
                    .raw()
                    .get_field::<serde_json::Value>("unsigned")
                    .ok()
                    .flatten()
            })
            .and_then(|unsigned| redaction_from_unsigned(&unsigned));
    }
}

/// The redaction in an `unsigned` object: its sender, and its reason when it is not empty.
pub(super) fn redaction_from_unsigned(unsigned: &serde_json::Value) -> Option<Redaction> {
    let because = unsigned.get("redacted_because")?;
    let by = because.get("sender")?.as_str()?;
    let reason = because
        .pointer("/content/reason")
        .and_then(serde_json::Value::as_str)
        .filter(|reason| !reason.is_empty())
        .map(str::to_owned);
    Some(Redaction {
        by: UserId::from(by.to_owned()),
        // Resolving the name needs the room members: the UI shows the user ID until then.
        by_name: None,
        reason,
    })
}

/// Local echoes are keyed by transaction ID, sent events by event ID.
fn event_key(id: TimelineEventItemId) -> EventKey {
    match id {
        TimelineEventItemId::TransactionId(txn) => EventKey::Local(txn.to_string()),
        TimelineEventItemId::EventId(event_id) => {
            EventKey::Remote(EventId::from(event_id.to_string()))
        }
    }
}

fn profile_name(profile: &TimelineDetails<Profile>) -> Option<String> {
    match profile {
        TimelineDetails::Ready(profile) => profile.display_name.clone(),
        TimelineDetails::Unavailable | TimelineDetails::Pending | TimelineDetails::Error(_) => None,
    }
}

fn profile_avatar(profile: &TimelineDetails<Profile>) -> Option<MediaRef> {
    match profile {
        TimelineDetails::Ready(profile) => profile
            .avatar_url
            .as_ref()
            .and_then(|uri| media_ref(&MediaSource::Plain(uri.clone()))),
        TimelineDetails::Unavailable | TimelineDetails::Pending | TimelineDetails::Error(_) => None,
    }
}

fn send_state_to_vm(state: &EventSendState) -> SendState {
    match state {
        EventSendState::NotSentYet { .. } => SendState::Sending,
        EventSendState::SendingFailed {
            error,
            is_recoverable,
        } => SendState::Failed {
            recoverable: *is_recoverable,
            reason: error.to_string(),
        },
        EventSendState::Sent { .. } => SendState::Sent,
    }
}

/// Reactions grouped by key, in the order the SDK keeps them.
fn reactions_to_vm(reactions: &ReactionsByKeyBySender, own_user: &SdkUserId) -> Vec<ReactionGroup> {
    reactions
        .iter()
        .map(|(key, senders)| ReactionGroup {
            key: key.clone(),
            senders: senders
                .keys()
                .map(|user| UserId::from(user.to_string()))
                .collect(),
            reacted_by_me: senders
                .keys()
                .any(|user| user.as_str() == own_user.as_str()),
        })
        .collect()
}

fn reply_to_vm(details: &InReplyToDetails) -> ReplyDetails {
    ReplyDetails {
        event: EventId::from(details.event_id.to_string()),
        preview: embedded_preview(&details.event),
    }
}

/// The sender and text of an embedded event (a replied-to event, a thread's latest reply), once
/// the SDK has it.
fn embedded_preview(event: &TimelineDetails<Box<EmbeddedEvent>>) -> Option<ReplyPreview> {
    match event {
        TimelineDetails::Ready(embedded) => {
            let message = embedded.content.as_message();
            Some(ReplyPreview {
                sender: UserId::from(embedded.sender.to_string()),
                sender_name: profile_name(&embedded.sender_profile),
                sender_avatar: profile_avatar(&embedded.sender_profile),
                // A poll shows its question, as the room list does; other kinds show no text.
                body: message
                    .map(|message| message.body().to_owned())
                    .or_else(|| {
                        embedded
                            .content
                            .as_poll()
                            .map(|poll| poll.results().question)
                    })
                    .unwrap_or_default(),
                media: message.and_then(|message| reply_media_kind(message.msgtype())),
            })
        }
        TimelineDetails::Unavailable | TimelineDetails::Pending | TimelineDetails::Error(_) => None,
    }
}

/// The media kind a message shows a prefix for in a preview, as Element does.
fn reply_media_kind(msgtype: &MessageType) -> Option<ReplyMediaKind> {
    match msgtype {
        MessageType::Image(_) => Some(ReplyMediaKind::Image),
        MessageType::Video(_) => Some(ReplyMediaKind::Video),
        MessageType::Audio(_) => Some(ReplyMediaKind::Audio),
        MessageType::File(_) => Some(ReplyMediaKind::File),
        _ => None,
    }
}

/// Content of an event item. `own_user` (when known) marks the poll answers they picked.
pub(super) fn content_to_vm_for(
    content: &TimelineItemContent,
    own_user: Option<&SdkUserId>,
) -> TimelineContent {
    content_to_vm_with(content, own_user, true)
}

/// Content of an event item, as `content_to_vm_for`. `end_valid` tells whether the end of a
/// poll counts. Every SDK variant is listed, so a new one breaks the build here.
fn content_to_vm_with(
    content: &TimelineItemContent,
    own_user: Option<&SdkUserId>,
    end_valid: bool,
) -> TimelineContent {
    match content {
        TimelineItemContent::MsgLike(msg) => match &msg.kind {
            MsgLikeKind::Message(message) => message_to_vm(message),
            MsgLikeKind::Sticker(sticker) => sticker_to_vm(sticker),
            MsgLikeKind::Poll(poll_state) => {
                TimelineContent::Poll(poll::to_vm(poll_state, own_user, end_valid))
            }
            MsgLikeKind::Redacted => TimelineContent::Redacted,
            MsgLikeKind::UnableToDecrypt(encrypted) => {
                let (reason, cause) = utd_reason(encrypted);
                TimelineContent::UnableToDecrypt { reason, cause }
            }
            MsgLikeKind::Other(other) => unsupported(&other.event_type().to_string()),
            MsgLikeKind::LiveLocation(state) => live_location_to_vm(state),
        },
        TimelineItemContent::FailedToParseMessageLike { event_type, error } => {
            TimelineContent::Invalid {
                event_type: event_type.to_string(),
                error: error.to_string(),
            }
        }
        TimelineItemContent::FailedToParseState {
            event_type, error, ..
        } => TimelineContent::Invalid {
            event_type: event_type.to_string(),
            error: error.to_string(),
        },
        TimelineItemContent::CallInvite => unsupported("m.call.invite"),
        TimelineItemContent::RtcNotification { .. } => {
            unsupported("org.matrix.msc4075.rtc.notification")
        }
        TimelineItemContent::MembershipChange(_)
        | TimelineItemContent::ProfileChange(_)
        | TimelineItemContent::OtherState(_) => {
            state::state_content(content).unwrap_or_else(|| unsupported("state event"))
        }
    }
}

/// The MSC4075 call notification (group call ring or start), shown as a call start.
const RTC_NOTIFICATION: &str = "org.matrix.msc4075.rtc.notification";

/// The timeline line of a legacy call event (`m.call.invite`, `answer`, `reject`, `hangup`).
/// `None` for the other events, which keep the unsupported line.
fn call_line(event: &EventTimelineItem) -> Option<TimelineContent> {
    let event_type = match event.content() {
        TimelineItemContent::CallInvite => "m.call.invite".to_owned(),
        TimelineItemContent::RtcNotification { .. } => RTC_NOTIFICATION.to_owned(),
        TimelineItemContent::MsgLike(msg) => match &msg.kind {
            MsgLikeKind::Other(other) => other.event_type().to_string(),
            _ => return None,
        },
        _ => return None,
    };
    // The content is only needed for the hangup reason: a local echo has none yet.
    let content = event
        .original_json()
        .and_then(|raw| raw.get_field::<serde_json::Value>("content").ok().flatten());
    let field = |name: &str| content.as_ref().and_then(|c| c.get(name));
    let call_id = field("call_id")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let lifetime_ms = field("lifetime").and_then(serde_json::Value::as_u64);
    call_notice(&event_type, content.as_ref()).map(|notice| TimelineContent::Call {
        notice,
        call_id,
        lifetime_ms,
    })
}

/// What a call event says, from its type and (when known) its content.
fn call_notice(event_type: &str, content: Option<&serde_json::Value>) -> Option<CallNotice> {
    match event_type {
        "m.call.invite" => Some(CallNotice::Started),
        RTC_NOTIFICATION | "m.rtc.notification" => Some(CallNotice::GroupStarted),
        "m.call.answer" => Some(CallNotice::Answered),
        "m.call.reject" => Some(CallNotice::Declined),
        "m.call.hangup" => {
            let timeout = content
                .and_then(|c| c.get("reason"))
                .and_then(serde_json::Value::as_str)
                == Some("invite_timeout");
            Some(if timeout {
                CallNotice::Missed
            } else {
                CallNotice::Ended
            })
        }
        _ => None,
    }
}

fn unsupported(description: &str) -> TimelineContent {
    TimelineContent::Unsupported {
        description: description.to_owned(),
    }
}

/// Why an event could not be decrypted: a short sentence for the user, and the typed cause.
fn utd_reason(encrypted: &EncryptedMessage) -> (String, UtdReason) {
    match encrypted {
        EncryptedMessage::MegolmV1AesSha2 { cause, .. } => megolm_utd(cause),
        EncryptedMessage::OlmV1Curve25519AesSha2 { .. } => (
            "Encrypted with an Olm message this device cannot read".to_owned(),
            UtdReason::Unknown,
        ),
        EncryptedMessage::Unknown => (
            "Encrypted with an unknown algorithm".to_owned(),
            UtdReason::Unknown,
        ),
    }
}

/// A Megolm UTD: the sentence for the cause, and the reason the UI words.
fn megolm_utd(cause: &UtdCause) -> (String, UtdReason) {
    (utd_cause_text(*cause).to_owned(), classify_utd(cause))
}

fn utd_cause_text(cause: UtdCause) -> &'static str {
    match cause {
        UtdCause::Unknown => "The message could not be decrypted",
        UtdCause::Malformed => "The encrypted message is malformed",
        UtdCause::SentBeforeWeJoined => "Sent before you joined the room",
        UtdCause::VerificationViolation => "The sender's verified identity has changed",
        UtdCause::UnsignedDevice => "Sent from a device its owner has not verified",
        UtdCause::UnknownDevice => "Sent from a device this session does not know",
        UtdCause::HistoricalMessageAndBackupIsDisabled => {
            "Old message, and key backup is turned off"
        }
        UtdCause::WithheldForUnverifiedOrInsecureDevice => {
            "The sender only shares keys with verified devices"
        }
        UtdCause::WithheldBySender => "The sender did not share the key for this message",
        UtdCause::HistoricalMessageAndDeviceIsUnverified => {
            "Old message from a device that is not verified"
        }
    }
}

fn sticker_to_vm(sticker: &Sticker) -> TimelineContent {
    let content = sticker.content();
    // Encrypted stickers need a ruma feature this build does not enable.
    let StickerMediaSource::Plain(uri) = &content.source else {
        return unsupported("m.sticker");
    };
    match media_ref(&MediaSource::Plain(uri.clone())) {
        Some(source) => TimelineContent::Sticker {
            body: content.body.clone(),
            source,
        },
        None => unsupported("m.sticker"),
    }
}

fn message_to_vm(message: &Message) -> TimelineContent {
    let msgtype = message.msgtype();
    match message_parts(msgtype) {
        Some((body, formatted, kind)) => TimelineContent::Message(MessageContent {
            mentions_room: message.mentions().is_some_and(|mentions| mentions.room),
            body,
            formatted_html: formatted.and_then(formatted_html),
            kind,
        }),
        None => unsupported(msgtype.msgtype()),
    }
}

/// A live location share (MSC3489) as a message: its latest position, live or ended.
fn live_location_to_vm(state: &LiveLocationState) -> TimelineContent {
    let latest = state.latest_location();
    let info = LiveLocationInfo {
        live: state.is_live(),
        description: state.description().map(str::to_owned),
        started_ms: u64::from(state.ts().get()),
        timeout_ms: u64::try_from(state.timeout().as_millis()).unwrap_or(u64::MAX),
        latest_geo_uri: latest.map(|position| position.geo_uri().to_owned()),
        latest_ms: latest.map(|position| u64::from(position.ts().get())),
    };
    let body = match state.description() {
        Some(text) => format!("Live location {text}"),
        None => "Live location".to_owned(),
    };
    TimelineContent::Message(MessageContent {
        mentions_room: false,
        body,
        formatted_html: None,
        kind: MessageKind::LiveLocation(info),
    })
}

/// Body, formatted body and kind of a message. `None` when a media source cannot be kept:
/// the message then shows as unsupported rather than with a download that cannot work.
pub(super) fn message_parts(
    msgtype: &MessageType,
) -> Option<(String, Option<&FormattedBody>, MessageKind)> {
    let parts = match msgtype {
        MessageType::Text(c) => (c.body.clone(), c.formatted.as_ref(), MessageKind::Text),
        MessageType::Emote(c) => (c.body.clone(), c.formatted.as_ref(), MessageKind::Emote),
        MessageType::Notice(c) => (c.body.clone(), c.formatted.as_ref(), MessageKind::Notice),
        MessageType::Image(c) => (
            c.body.clone(),
            c.formatted.as_ref(),
            MessageKind::Image(image_info(media_ref(&c.source)?, c.info.as_deref())),
        ),
        MessageType::File(c) => (
            c.body.clone(),
            c.formatted.as_ref(),
            MessageKind::File(file_info(
                media_ref(&c.source)?,
                c.filename.as_ref(),
                c.info.as_deref().map(|i| (i.mimetype.as_ref(), i.size)),
            )),
        ),
        MessageType::Audio(c) => {
            let file = file_info(
                media_ref(&c.source)?,
                c.filename.as_ref(),
                c.info.as_deref().map(|i| (i.mimetype.as_ref(), i.size)),
            );
            let kind = if c.voice.is_some() {
                MessageKind::Voice(voice_info(c, file))
            } else {
                MessageKind::Audio(file)
            };
            (c.body.clone(), c.formatted.as_ref(), kind)
        }
        MessageType::Video(c) => (
            c.body.clone(),
            c.formatted.as_ref(),
            MessageKind::Video(video_info(c)?),
        ),
        MessageType::Location(c) => (
            c.body.clone(),
            None,
            MessageKind::Location {
                geo_uri: c.geo_uri.clone(),
                description: c
                    .location
                    .as_ref()
                    .and_then(|location| location.description.clone()),
            },
        ),
        other => (
            other.body().to_owned(),
            None,
            MessageKind::Other {
                msgtype: other.msgtype().to_owned(),
            },
        ),
    };
    Some(parts)
}

/// Sanitised HTML of a formatted body; other formats are not kept.
fn formatted_html(formatted: &FormattedBody) -> Option<String> {
    matches!(formatted.format, MessageFormat::Html).then(|| sanitize::sanitize(&formatted.body))
}

fn image_info(source: MediaRef, info: Option<&SdkImageInfo>) -> ImageInfo {
    ImageInfo {
        source,
        thumbnail: info
            .and_then(|i| i.thumbnail_source.as_ref())
            .and_then(media_ref),
        width: info
            .and_then(|i| i.width)
            .and_then(|w| u32::try_from(w).ok()),
        height: info
            .and_then(|i| i.height)
            .and_then(|h| u32::try_from(h).ok()),
        blurhash: info.and_then(|i| i.blurhash.clone()),
        mimetype: info.and_then(|i| i.mimetype.clone()),
        is_animated: info.and_then(|i| i.is_animated),
    }
}

/// `info` is the MIME type and size of the file, when the sender gave them.
fn file_info(
    source: MediaRef,
    filename: Option<&String>,
    info: Option<(Option<&String>, Option<UInt>)>,
) -> FileInfo {
    let (mimetype, size) = info.unwrap_or_default();
    FileInfo {
        source,
        filename: filename.cloned(),
        size: size.map(u64::from),
        mimetype: mimetype.cloned(),
    }
}

/// The most waveform values kept on a voice message, received or sent.
pub(super) const MAX_WAVEFORM: usize = 1000;

/// A waveform value in 0..=1; NaN counts as 0.
pub(super) fn waveform_value(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// A voice message: the duration is the MSC1767 one, else the one of `info`. The waveform is
/// the MSC1767 amplitudes (0..=1024) scaled to 0..=1, empty when there are none.
fn voice_info(audio: &AudioMessageEventContent, file: FileInfo) -> VoiceInfo {
    let details = audio.audio.as_ref();
    let duration = details
        .map(|details| details.duration)
        .or_else(|| audio.info.as_deref().and_then(|i| i.duration));
    let waveform = details
        .map(|details| {
            details
                .waveform
                .iter()
                .take(MAX_WAVEFORM)
                .map(|amplitude| {
                    // MSC1767 amplitudes run 0..=1024.
                    let value = u64::from(amplitude.get()).min(1024);
                    waveform_value(value as f32 / 1024.0)
                })
                .collect()
        })
        .unwrap_or_default();
    VoiceInfo {
        file,
        duration_ms: duration.and_then(|d| u64::try_from(d.as_millis()).ok()),
        waveform,
    }
}

fn video_info(video: &VideoMessageEventContent) -> Option<VideoInfo> {
    let info = video.info.as_deref();
    Some(VideoInfo {
        file: file_info(
            media_ref(&video.source)?,
            video.filename.as_ref(),
            info.map(|i| (i.mimetype.as_ref(), i.size)),
        ),
        thumbnail: info
            .and_then(|i| i.thumbnail_source.as_ref())
            .and_then(media_ref),
        width: info
            .and_then(|i| i.width)
            .and_then(|w| u32::try_from(w).ok()),
        height: info
            .and_then(|i| i.height)
            .and_then(|h| u32::try_from(h).ok()),
        blurhash: info.and_then(|i| i.blurhash.clone()),
        duration_ms: info
            .and_then(|i| i.duration)
            .and_then(|d| u64::try_from(d.as_millis()).ok()),
    })
}

/// The `mxc://` URI (the ciphertext's for encrypted media) and the SDK source as JSON.
/// `None` when the source cannot be serialised: there would be nothing usable to download.
fn media_ref(source: &MediaSource) -> Option<MediaRef> {
    let uri = match source {
        MediaSource::Plain(uri) => uri.to_string(),
        MediaSource::Encrypted(file) => file.url.to_string(),
    };
    match serde_json::to_string(source) {
        Ok(source_json) => Some(MediaRef {
            uri: MxcUri::from(uri),
            source_json,
        }),
        Err(err) => {
            tracing::warn!(error = %err, "media source cannot be serialised, media dropped");
            None
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod redaction_tests {
    use serde_json::json;

    use super::redaction_from_unsigned;
    use crate::api::UserId;

    #[test]
    fn redaction_keeps_sender_and_reason() {
        let unsigned = json!({ "redacted_because": {
            "sender": "@mod:localhost",
            "content": { "reason": "spam" }
        } });

        let redaction = redaction_from_unsigned(&unsigned).expect("redaction");

        assert_eq!(redaction.by, UserId::from("@mod:localhost".to_owned()));
        assert_eq!(redaction.reason.as_deref(), Some("spam"));
        assert_eq!(redaction.by_name, None);
    }

    #[test]
    fn redaction_without_reason_has_no_reason() {
        let unsigned = json!({ "redacted_because": {
            "sender": "@alice:localhost",
            "content": {}
        } });

        let redaction = redaction_from_unsigned(&unsigned).expect("redaction");

        assert_eq!(redaction.reason, None);
    }

    #[test]
    fn redaction_with_empty_reason_has_no_reason() {
        let unsigned = json!({ "redacted_because": {
            "sender": "@alice:localhost",
            "content": { "reason": "" }
        } });

        let redaction = redaction_from_unsigned(&unsigned).expect("redaction");

        assert_eq!(redaction.reason, None);
    }

    #[test]
    fn redaction_absent_without_redacted_because() {
        assert_eq!(redaction_from_unsigned(&json!({ "age": 12 })), None);
    }

    #[test]
    fn redaction_absent_without_sender() {
        let unsigned = json!({ "redacted_because": { "content": { "reason": "spam" } } });

        assert_eq!(redaction_from_unsigned(&unsigned), None);
    }
}

#[cfg(test)]
mod call_notice_tests {
    use serde_json::json;

    use super::call_notice;
    use crate::api::timeline::CallNotice;

    #[test]
    fn call_notice_names_invite_answer_and_reject() {
        assert_eq!(
            call_notice("m.call.invite", None),
            Some(CallNotice::Started)
        );
        assert_eq!(
            call_notice("m.call.answer", None),
            Some(CallNotice::Answered)
        );
        assert_eq!(
            call_notice("m.call.reject", None),
            Some(CallNotice::Declined)
        );
    }

    #[test]
    fn call_notice_rtc_notification_is_a_call_start() {
        assert_eq!(
            call_notice("org.matrix.msc4075.rtc.notification", None),
            Some(CallNotice::GroupStarted)
        );
    }

    #[test]
    fn call_notice_hangup_on_timeout_is_missed() {
        let content = json!({ "call_id": "c", "version": "1", "reason": "invite_timeout" });
        assert_eq!(
            call_notice("m.call.hangup", Some(&content)),
            Some(CallNotice::Missed)
        );
    }

    #[test]
    fn call_notice_hangup_for_any_other_reason_or_no_content_is_ended() {
        let user = json!({ "call_id": "c", "version": "1", "reason": "user_hangup" });
        assert_eq!(
            call_notice("m.call.hangup", Some(&user)),
            Some(CallNotice::Ended)
        );
        assert_eq!(call_notice("m.call.hangup", None), Some(CallNotice::Ended));
    }

    #[test]
    fn call_notice_leaves_signalling_events_without_a_line() {
        for event_type in [
            "m.call.candidates",
            "m.call.negotiate",
            "m.call.select_answer",
        ] {
            assert_eq!(call_notice(event_type, None), None, "{event_type}");
        }
    }
}
