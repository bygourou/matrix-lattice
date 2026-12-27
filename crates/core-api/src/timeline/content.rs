//! Message content: text kinds, media info, live location and polls.

use super::*;

/// A message event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MessageContent {
    /// Plain-text body (fallback for every kind).
    pub body: String,
    /// Sanitised HTML (ammonia allow-list), when the sender sent a formatted body.
    pub formatted_html: Option<String>,
    /// The `msgtype` and its data.
    pub kind: MessageKind,
    /// Whether the message mentions the whole room (`m.mentions.room`): its `@room` is then drawn
    /// as a pill. False when the message has no `m.mentions`.
    #[serde(default)]
    pub mentions_room: bool,
}

/// The `msgtype` of a message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MessageKind {
    /// `m.text`.
    Text,
    /// `m.emote`.
    Emote,
    /// `m.notice`.
    Notice,
    /// `m.image`.
    Image(ImageInfo),
    /// `m.file`.
    File(FileInfo),
    /// `m.audio`.
    Audio(FileInfo),
    /// `m.audio` marked as a voice message (MSC3245).
    Voice(VoiceInfo),
    /// `m.video`.
    Video(VideoInfo),
    /// `m.location`.
    Location {
        /// `geo:` URI.
        geo_uri: String,
        /// The label of the place, when the sender gave one.
        description: Option<String>,
    },
    /// A live location share (MSC3489), shown with its latest position.
    LiveLocation(LiveLocationInfo),
    /// Any other `msgtype`; the body is shown as text.
    Other {
        /// The `msgtype` string.
        msgtype: String,
    },
}

/// A live location share (`org.matrix.msc3672.beacon_info`) and its latest position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveLocationInfo {
    /// Whether the share is still live: not stopped, and not past its timeout.
    pub live: bool,
    /// The label of the share, when the sharer gave one.
    pub description: Option<String>,
    /// When the share started, in milliseconds since the Unix epoch.
    pub started_ms: u64,
    /// How long the share lasts from its start, in milliseconds.
    pub timeout_ms: u64,
    /// The `geo:` URI of the latest position, if one was received.
    pub latest_geo_uri: Option<String>,
    /// When the latest position was sent, in milliseconds since the Unix epoch.
    pub latest_ms: Option<u64>,
}

/// Why a live location command did not change anything.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LiveLocationError {
    /// The client does not know the room.
    RoomNotFound,
    /// No live location share is running for the user in the room.
    NotLive,
    /// The latitude, longitude or accuracy is not a valid position.
    InvalidPosition,
    /// Any other failure, with a short reason (never the coordinates or the description).
    Failed(String),
}

/// An image message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageInfo {
    /// The full image.
    pub source: MediaRef,
    /// Server or sender thumbnail, if any.
    pub thumbnail: Option<MediaRef>,
    /// Width in pixels, if known.
    pub width: Option<u32>,
    /// Height in pixels, if known.
    pub height: Option<u32>,
    /// Blurhash placeholder, if any.
    pub blurhash: Option<String>,
    /// MIME type, if known.
    pub mimetype: Option<String>,
    /// Whether the sender says the image is animated (MSC4230), `None` when it does not say.
    pub is_animated: Option<bool>,
}

/// A file or audio message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    /// The file.
    pub source: MediaRef,
    /// File name from the event, if present.
    pub filename: Option<String>,
    /// Size in bytes, if known.
    pub size: Option<u64>,
    /// MIME type, if known.
    pub mimetype: Option<String>,
}

/// A voice message: an `m.audio` marked with MSC3245.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceInfo {
    /// The recording.
    pub file: FileInfo,
    /// Duration in milliseconds, from the MSC1767 audio details, else from `info`; `None` when
    /// neither gives one.
    pub duration_ms: Option<u64>,
    /// Waveform values in 0..=1, at most 1000; empty when the event has none.
    pub waveform: Vec<f32>,
}

/// A video message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoInfo {
    /// The video.
    pub file: FileInfo,
    /// Poster image, if any.
    pub thumbnail: Option<MediaRef>,
    /// Width in pixels, if known.
    pub width: Option<u32>,
    /// Height in pixels, if known.
    pub height: Option<u32>,
    /// Blurhash placeholder, if any.
    pub blurhash: Option<String>,
    /// Duration in milliseconds, if known.
    pub duration_ms: Option<u64>,
}

/// A poll (MSC3381): its question, answers and the votes counted so far.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Poll {
    /// The question.
    pub question: String,
    /// Whether the votes are shown before the poll ends.
    pub kind: PollKind,
    /// How many answers one voter may pick.
    pub max_selections: u64,
    /// The answers, in the order the poll gave them.
    pub answers: Vec<PollAnswer>,
    /// How many distinct users have voted.
    pub total_votes: u64,
    /// The ids of the answers the logged-in user picked.
    pub own_votes: Vec<String>,
    /// The poll has been closed.
    pub ended: bool,
    /// The question or the answers were edited.
    pub edited: bool,
}

/// One answer of a [`Poll`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PollAnswer {
    /// The id voters send back.
    pub id: String,
    /// The text shown.
    pub text: String,
    /// How many users picked this answer.
    pub votes: u64,
}

/// Whether a poll shows its votes while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PollKind {
    /// The votes are shown while the poll is open.
    Disclosed,
    /// The votes are shown once the poll has ended.
    Undisclosed,
}

/// A poll of a room's history, as the poll history lists it (no votes: see the poll itself
/// for those).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollSummary {
    /// The event that starts the poll.
    pub event: EventId,
    /// The user who sent the poll.
    pub sender: UserId,
    /// The question, the latest one when the poll was edited.
    pub question: String,
    /// When the poll was sent, in milliseconds since the Unix epoch.
    pub ts: u64,
    /// An end event sent by the poll's sender was found for it in the pages read.
    pub ended: bool,
    /// The thread root when the poll is in a thread; `None` = the main timeline. Pass it back
    /// to `VotePoll`, `EndPoll`, `EditPoll` and `Focus`.
    pub thread: Option<EventId>,
}

/// Reactions sharing one key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReactionGroup {
    /// The emoji (or other key).
    pub key: String,
    /// Who reacted, in order.
    pub senders: Vec<UserId>,
    /// The logged-in user is among the senders.
    pub reacted_by_me: bool,
}
