//! Send state, replies and quotes, membership, profile and state changes, text and image packs.

use super::*;

/// Delivery state of an event sent from this device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SendState {
    /// Queued or being sent.
    Sending,
    /// The send failed.
    Failed {
        /// Retrying may work (network, rate limit) rather than needing a change.
        recoverable: bool,
        /// Reason, for display.
        reason: String,
    },
    /// The server accepted it.
    Sent,
}

/// The target of a reply, as far as it is loaded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplyDetails {
    /// The replied-to event.
    pub event: EventId,
    /// Its content once fetched.
    pub preview: Option<ReplyPreview>,
}

/// The kind of media of a message, for the prefix of its excerpt (`Image: name.png`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplyMediaKind {
    /// An image (`m.image`).
    Image,
    /// A video (`m.video`).
    Video,
    /// An audio file or voice message (`m.audio`).
    Audio,
    /// A file (`m.file`).
    File,
}

/// Enough of the replied-to event to draw the quote.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplyPreview {
    /// Sender of the replied-to event.
    pub sender: UserId,
    /// Display name, if known.
    pub sender_name: Option<String>,
    /// Avatar of the sender, once known.
    pub sender_avatar: Option<MediaRef>,
    /// Plain-text excerpt.
    pub body: String,
    /// Media kind, when the event is a media message.
    pub media: Option<ReplyMediaKind>,
}

/// The message a link points to, as a quote card shows it. Its `Debug` hides the text and the
/// names, so a logged event never shows them.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct QuotePreview {
    /// The room the event is in, as the account knows it.
    pub room: RoomId,
    /// The room's name (its display name, or its id when it has none).
    pub room_name: String,
    /// Sender of the event.
    pub sender: UserId,
    /// Display name of the sender, or the user id when the room does not give one.
    pub sender_name: String,
    /// Plain-text excerpt of the message, cut to a short length.
    pub body: String,
    /// The quoted event.
    pub event: EventId,
}

impl std::fmt::Debug for QuotePreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuotePreview")
            .field("room", &self.room)
            .field("room_name", &"<redacted>")
            .field("sender", &self.sender)
            .field("sender_name", &"<redacted>")
            .field("body", &"<redacted>")
            .field("event", &self.event)
            .finish()
    }
}

/// Summary of a thread under its root event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadSummary {
    /// Number of replies.
    pub replies: u32,
    /// The latest reply (sender and plain-text excerpt), once the SDK has loaded it.
    pub latest: Option<ReplyPreview>,
}

/// A membership change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MembershipChange {
    /// Whose membership changed.
    pub user: UserId,
    /// What happened.
    pub change: MembershipKind,
    /// Reason given, if any.
    pub reason: Option<String>,
    /// Display name of `user` from the event's `displayname`, if any.
    pub user_name: Option<String>,
}

/// Kinds of membership change; also the grouping key for "N joined" (3.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MembershipKind {
    /// Joined.
    Joined,
    /// Left by choice.
    Left,
    /// Invited.
    Invited,
    /// Invitation accepted.
    InvitationAccepted,
    /// Invitation rejected.
    InvitationRejected,
    /// Invitation withdrawn.
    InvitationRevoked,
    /// Kicked.
    Kicked,
    /// Banned.
    Banned,
    /// Unbanned.
    Unbanned,
    /// Kicked and banned.
    KickedAndBanned,
    /// Knocked.
    Knocked,
    /// Knock accepted.
    KnockAccepted,
    /// Knock retracted.
    KnockRetracted,
    /// Knock denied.
    KnockDenied,
    /// Membership event without a visible change.
    NotImplemented,
}

/// A change of display name or avatar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileChange {
    /// Whose profile changed.
    pub user: UserId,
    /// Old and new display name, when it changed.
    pub display_name: Option<(Option<String>, Option<String>)>,
    /// New avatar, when it changed (`None` inside = removed).
    pub avatar: Option<Option<MxcUri>>,
}

/// A room state change shown as a line in the timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StateChange {
    /// `m.room.name`.
    Name(Option<String>),
    /// `m.room.topic`.
    Topic(Option<String>),
    /// `m.room.avatar`.
    Avatar(Option<MxcUri>),
    /// `m.room.canonical_alias`.
    CanonicalAlias(Option<String>),
    /// `m.room.create`.
    Created,
    /// `m.room.encryption`.
    Encryption,
    /// `m.room.power_levels`.
    PowerLevels,
    /// `m.room.server_acl`.
    ServerAcl,
    /// `m.room.join_rules`.
    JoinRules,
    /// `m.room.history_visibility`.
    HistoryVisibility,
    /// `m.room.guest_access`.
    GuestAccess,
    /// `m.room.pinned_events`.
    PinnedEvents,
    /// `m.room.tombstone`.
    Tombstone {
        /// Explanation from the room admins.
        body: String,
    },
    /// Any other state event type.
    Other(String),
}

/// How a message body is interpreted before sending.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextFormat {
    /// Sent as is.
    Plain,
    /// Markdown rendered to `formatted_body`; plain text when it has no markup.
    Markdown,
    /// HTML typed by the user (`/html`): sanitised into `formatted_body`, its tags removed for
    /// `body`.
    Html,
    /// Plain text coloured letter by letter as a rainbow (`/rainbow`): `formatted_body` only.
    Rainbow,
}

/// The `msgtype` of an outgoing text message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextKind {
    /// `m.text`.
    #[default]
    Text,
    /// `m.emote` (`/me`).
    Emote,
    /// `m.notice`.
    Notice,
}

/// The content of an outgoing text message, as `TimelineCmd::SendText` carries it, without the
/// room and the request. A scheduled message keeps the same content, so it is sent as the composer
/// would have sent it at once. `kind` and `emoticons` default when a stored message lacks them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextMessage {
    /// The text typed by the user (for HTML, its plain fallback is made by the core).
    pub body: String,
    /// How to interpret `body`.
    pub format: TextFormat,
    /// The `msgtype`.
    #[serde(default)]
    pub kind: TextKind,
    /// The custom emoji the text uses, as in `TimelineCmd::SendText`.
    #[serde(default)]
    pub emoticons: Vec<Emoticon>,
}

/// A custom emoji (MSC2545) of an image pack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Emoticon {
    /// The shortcode, without colons: the text writes it as `:shortcode:`.
    pub shortcode: String,
    /// The `mxc://` URI of the image.
    pub mxc: MxcUri,
    /// The image's `body` (its text alternative), when the pack gives one.
    pub body: Option<String>,
}

/// An image pack: the custom emoji a user, a room or the account offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagePack {
    /// `user` (`im.ponies.user_emotes`), `user/m.image_pack` (the account's `m.image_pack`),
    /// or `<room id>/<state key>` for a room pack.
    pub id: String,
    /// The pack's `display_name`, else the room's name for a room pack, else `id`.
    pub name: String,
    /// The pack's `avatar_url`, when it has one.
    pub avatar: Option<MxcUri>,
    /// The emoticons of the pack, sorted by shortcode.
    pub emoticons: Vec<Emoticon>,
}
