//! Room list rows, sync status, membership, invites, room creation and the directory.

use super::*;

/// State of the sync loop, as the UI shows it (banner, spinner).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncStatus {
    /// Not started, or stopped.
    Idle,
    /// Syncing normally: the server answered recently.
    Running,
    /// Started, but the server has not answered yet (the first sync of this run, which can
    /// take long on a slow server or a big account). Not an error.
    Connecting,
    /// Running, but the server stopped answering: no sync response for a while. Recovers to
    /// [`SyncStatus::Running`] with the next response.
    Stalled,
    /// The homeserver cannot be reached: after a sync failure, or a quiet sync, the core's own
    /// probes of it (`/_matrix/client/versions`) failed for about 10 s. Published once, never
    /// for a failed request or two. Cleared as soon as a probe answers: [`SyncStatus::Connecting`] until the
    /// next sync response.
    Offline,
    /// Sync failed and the homeserver is still reachable (a rejected or failing sync). Not
    /// published at once: the sync is restarted, and the failure is shown only when it lasted
    /// about 10 s without a sync response. `retry_in_ms` is the backoff of the retry that was
    /// planned when the failure happened. Cleared by the next sync response.
    Error {
        /// Message for logs and bug reports.
        message: String,
        /// Delay before the next attempt.
        retry_in_ms: Option<u64>,
    },
}

impl SyncStatus {
    /// The server cannot be reached or does not answer ([`SyncStatus::Stalled`],
    /// [`SyncStatus::Offline`], [`SyncStatus::Error`]): what arrives from it may be stale.
    #[must_use]
    pub fn is_degraded(&self) -> bool {
        matches!(self, Self::Stalled | Self::Offline | Self::Error { .. })
    }
}

/// The user's membership of a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Membership {
    /// Joined.
    Joined,
    /// Invited, not answered yet.
    Invited,
    /// Knock sent, waiting for approval.
    Knocked,
    /// Left (kept until forgotten).
    Left,
    /// Banned.
    Banned,
}

/// One row of the room list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomSummary {
    /// Room ID.
    pub id: RoomId,
    /// Display name (computed by the SDK; never empty).
    pub name: String,
    /// Avatar, as an `mxc://` URI; the media layer downloads it.
    pub avatar: Option<MxcUri>,
    /// Plain-text preview of the last message.
    pub last_message: Option<String>,
    /// Timestamp of the last activity, milliseconds since the Unix epoch.
    pub timestamp_ms: Option<u64>,
    /// Number of unread messages.
    pub unread_count: u64,
    /// Number of unread mentions / keyword matches (highlights).
    pub highlight_count: u64,
    /// Flagged unread by hand.
    pub marked_unread: bool,
    /// Direct message.
    pub is_dm: bool,
    /// End-to-end encrypted.
    pub is_encrypted: bool,
    /// Tagged `m.favourite`.
    pub is_favourite: bool,
    /// Tagged `m.lowpriority`.
    pub is_low_priority: bool,
    /// The room is a space.
    pub is_space: bool,
    /// Our membership.
    pub membership: Membership,
    /// Joined members, as the local state knows them.
    pub member_count: u64,
    /// Plain-text topic (`m.room.topic`), `None` when unset or empty.
    pub topic: Option<String>,
}

/// Which rooms the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoomListFilter {
    /// Every joined room.
    #[default]
    All,
    /// Rooms with unread messages or flagged unread.
    Unread,
    /// Direct messages.
    People,
    /// Group rooms (not DMs).
    Rooms,
    /// Favourites.
    Favourites,
    /// Rooms with unread mentions.
    Mentions,
    /// Pending invites.
    Invites,
    /// Low-priority rooms.
    LowPriority,
}

/// How the room list is ordered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoomSort {
    /// Most recent activity first.
    #[default]
    Activity,
    /// A to Z by display name, compared in lowercase. Rooms without a name come last; ties go
    /// by room ID. Choosing this sort re-sends the whole list in the new order; a later change
    /// to one room is sent as an update of that row, or as a whole new order if it moves.
    Name,
}

/// Filter, sort and text search of the room list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomListQuery {
    /// Category filter.
    pub filter: RoomListFilter,
    /// Ordering.
    pub sort: RoomSort,
    /// Text typed in the search box; empty means no text filter.
    pub text: String,
    /// The folder shown (Room folders & labels). A folder holds rooms of any space, so the space
    /// scope does not apply; the other filters do. A folder that does not exist, or the feature
    /// off, is the same as `None`.
    #[serde(default)]
    pub folder: Option<crate::extras::FolderId>,
}

/// Who invited us.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inviter {
    /// Their user ID.
    pub id: UserId,
    /// Their display name, if known.
    pub display_name: Option<String>,
    /// Their avatar.
    pub avatar: Option<MxcUri>,
}

/// What the invite screen shows before accepting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InvitePreview {
    /// The invited room.
    pub room: RoomId,
    /// Room name.
    pub name: String,
    /// Room topic.
    pub topic: Option<String>,
    /// Room avatar.
    pub avatar: Option<MxcUri>,
    /// Canonical alias, if any.
    pub alias: Option<String>,
    /// The invite is to a direct message.
    pub is_dm: bool,
    /// Joined member count, if known.
    pub member_count: Option<u64>,
    /// Who invited us, if known.
    pub inviter: Option<Inviter>,
}

/// Who may join a new room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoomAccess {
    /// Invite only.
    #[default]
    Private,
    /// Anyone can join and the room is in the directory.
    Public,
    /// Anyone can ask to join (knock).
    Knock,
}

/// Options of [`RoomsCmd::CreateRoom`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateRoomOptions {
    /// Room name.
    pub name: String,
    /// Topic.
    pub topic: Option<String>,
    /// Who may join.
    pub access: RoomAccess,
    /// Turn on end-to-end encryption.
    pub encrypted: bool,
    /// Local part of the public alias (`#alias:server`), without `#` or server.
    pub alias: Option<String>,
    /// Users to invite at creation.
    pub invite: Vec<UserId>,
    /// The space the room joins: the room gets `m.space.parent`, and the space `m.space.child`
    /// for it. We must be allowed to send `m.space.child` in the space, else nothing is created.
    pub space: Option<RoomId>,
}

/// What can be seen of a room we are not in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomPreviewInfo {
    /// Room ID.
    pub room: RoomId,
    /// Name.
    pub name: Option<String>,
    /// Topic.
    pub topic: Option<String>,
    /// Canonical alias.
    pub alias: Option<String>,
    /// Avatar.
    pub avatar: Option<MxcUri>,
    /// Joined members, if known.
    pub member_count: Option<u64>,
    /// Our relation to the room.
    pub membership: Option<Membership>,
    /// Anyone can join it.
    pub can_join: bool,
    /// Knocking is allowed.
    pub can_knock: bool,
}

/// One public room of the directory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectoryRoom {
    /// Room ID.
    pub room: RoomId,
    /// Name.
    pub name: Option<String>,
    /// Topic.
    pub topic: Option<String>,
    /// Canonical alias.
    pub alias: Option<String>,
    /// Avatar.
    pub avatar: Option<MxcUri>,
    /// Joined members.
    pub member_count: u64,
    /// Guests may join.
    pub guest_can_join: bool,
    /// History readable without joining.
    pub world_readable: bool,
    /// Room type from `m.room.create` (`m.space` for a space), if any.
    pub room_type: Option<String>,
}

/// A user found by [`RoomsCmd::SearchUsers`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserHit {
    /// User ID.
    pub id: UserId,
    /// Display name.
    pub display_name: Option<String>,
    /// Avatar.
    pub avatar: Option<MxcUri>,
}
