//! Rooms contract: room list, room state, membership, spaces (W2). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{EventId, MxcUri, RequestId, RoomId, UserId};

/// Commands for the rooms area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoomsCmd {
    /// Health check: the area handler answers [`RoomsEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Starts syncing (after login or restore). Progress arrives as [`RoomsEvt::SyncState`].
    StartSync,
    /// Stops syncing (app in background, logout).
    StopSync,
    /// Replaces the filter, sort and text of the room list stream (`ListKey::RoomList`).
    SetRoomListQuery(RoomListQuery),
    /// Shows one more page of the room list (infinite scroll).
    LoadMoreRooms,
    /// Adds or removes the favourite tag (removes low priority when adding).
    SetFavourite {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New value.
        value: bool,
    },
    /// Adds or removes the low-priority tag (removes favourite when adding).
    SetLowPriority {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New value.
        value: bool,
    },
    /// Marks a room as read (`false` unread flag) or flags it unread.
    SetUnread {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// `true` flags the room unread, `false` marks it read.
        unread: bool,
    },
    /// Leaves a room.
    Leave {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Forgets a left or banned room.
    Forget {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Loads the preview of an invite, answered by [`RoomsEvt::InvitePreview`].
    GetInvitePreview {
        /// Request echoed in the answer.
        request: RequestId,
        /// The invited room.
        room: RoomId,
    },
    /// Accepts an invite (joins the room).
    AcceptInvite {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The invited room.
        room: RoomId,
    },
    /// Declines an invite, optionally ignoring the inviter.
    DeclineInvite {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The invited room.
        room: RoomId,
        /// Also ignore the user who invited us.
        ignore_inviter: bool,
    },
    /// Creates a room, answered by [`RoomsEvt::RoomCreated`].
    CreateRoom {
        /// Request echoed in the answer.
        request: RequestId,
        /// What to create.
        options: CreateRoomOptions,
    },
    /// Opens a DM with `user`, reusing an existing one; answered by [`RoomsEvt::DmReady`].
    CreateDm {
        /// Request echoed in the answer.
        request: RequestId,
        /// The other person.
        user: UserId,
    },
    /// Joins a room by ID, alias or `matrix.to` link; answered by [`RoomsEvt::Joined`].
    JoinRoom {
        /// Request echoed in the answer.
        request: RequestId,
        /// Room ID, alias, or `https://matrix.to/#/...` link (via servers in the link are used).
        target: String,
        /// Extra servers to try (server names).
        via: Vec<String>,
    },
    /// Asks to join a room that allows knocking; answered by [`RoomsEvt::ActionDone`].
    Knock {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Room ID, alias or `matrix.to` link.
        target: String,
        /// Extra servers to try.
        via: Vec<String>,
        /// Optional message to the admins.
        reason: Option<String>,
    },
    /// Previews a room we are not in, answered by [`RoomsEvt::RoomPreview`].
    GetRoomPreview {
        /// Request echoed in the answer.
        request: RequestId,
        /// Room ID, alias or `matrix.to` link.
        target: String,
        /// Extra servers to try.
        via: Vec<String>,
    },
    /// Searches the public room directory, answered by [`RoomsEvt::DirectoryPage`].
    SearchDirectory {
        /// Request echoed in the answer.
        request: RequestId,
        /// Server whose directory to query; `None` is our homeserver.
        server: Option<String>,
        /// Search term; empty lists everything.
        term: String,
        /// `next_batch` of the previous page; `None` for the first page.
        since: Option<String>,
        /// Page size.
        limit: u32,
    },
    /// Invites a user to a room.
    InviteUser {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Who to invite.
        user: UserId,
    },
    /// Kicks a member.
    KickUser {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Who to kick.
        user: UserId,
        /// Optional reason shown to them.
        reason: Option<String>,
    },
    /// Bans a user.
    BanUser {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Who to ban.
        user: UserId,
        /// Optional reason shown to them.
        reason: Option<String>,
    },
    /// Lifts a ban.
    UnbanUser {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Who to unban.
        user: UserId,
        /// Optional reason.
        reason: Option<String>,
    },
    /// Searches the user directory, answered by [`RoomsEvt::UserSearchResults`].
    SearchUsers {
        /// Request echoed in the answer.
        request: RequestId,
        /// Search term.
        term: String,
        /// Maximum number of results.
        limit: u64,
    },
}

/// Events from the rooms area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoomsEvt {
    /// Answer to [`RoomsCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// The sync state changed.
    SyncState(SyncStatus),
    /// The room list finished its initial load (show the empty state only after this).
    RoomListLoaded,
    /// A room action succeeded.
    ActionDone {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`RoomsCmd::GetInvitePreview`].
    InvitePreview {
        /// The request being answered.
        request: RequestId,
        /// What the invite is about.
        preview: InvitePreview,
    },
    /// Answer to [`RoomsCmd::CreateRoom`].
    RoomCreated {
        /// The request being answered.
        request: RequestId,
        /// The new room.
        room: RoomId,
    },
    /// Answer to [`RoomsCmd::CreateDm`].
    DmReady {
        /// The request being answered.
        request: RequestId,
        /// The DM room.
        room: RoomId,
        /// `true` when an existing DM was reused.
        existed: bool,
    },
    /// Answer to [`RoomsCmd::JoinRoom`].
    Joined {
        /// The request being answered.
        request: RequestId,
        /// The joined room.
        room: RoomId,
    },
    /// Answer to [`RoomsCmd::GetRoomPreview`].
    RoomPreview {
        /// The request being answered.
        request: RequestId,
        /// What we can see of the room.
        preview: RoomPreviewInfo,
    },
    /// Answer to [`RoomsCmd::SearchDirectory`].
    DirectoryPage {
        /// The request being answered.
        request: RequestId,
        /// Rooms of this page.
        rooms: Vec<DirectoryRoom>,
        /// Pass as `since` to get the next page; `None` at the end.
        next_batch: Option<String>,
    },
    /// Answer to [`RoomsCmd::SearchUsers`].
    UserSearchResults {
        /// The request being answered.
        request: RequestId,
        /// Matching users.
        users: Vec<UserHit>,
    },
    /// A new event the account's push rules say should notify (sync is running). The app
    /// decides whether to show it (window focus, the open room); the core only filters by
    /// push rules and drops the user's own events.
    Notification(NotificationItem),
}

/// A message to show as a desktop notification. Plain text only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotificationItem {
    /// The room the event is in.
    pub room: RoomId,
    /// The room's display name.
    pub room_name: String,
    /// The event, so a click can open the room at it.
    pub event: EventId,
    /// The sender's display name, or user ID when it has none.
    pub sender_name: String,
    /// The body as plain text (spoilers hidden, formatting dropped). A generic text such as
    /// "Encrypted message" when the event could not be decrypted.
    pub body: String,
    /// Whether the room is a direct chat.
    pub is_dm: bool,
    /// Whether the push rules ask for a sound.
    pub is_noisy: bool,
    /// Whether the push rules highlight it (a mention or keyword).
    pub is_highlight: bool,
}

/// State of the sync loop, as the UI shows it (banner, spinner).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncStatus {
    /// Not started, or stopped.
    Idle,
    /// Syncing normally.
    Running,
    /// The network is unreachable; retrying.
    Offline,
    /// Sync failed; it is retried after a backoff of `retry_in_ms` (if a retry is planned).
    Error {
        /// Message for logs and bug reports.
        message: String,
        /// Delay before the next attempt.
        retry_in_ms: Option<u64>,
    },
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
    /// Number of unread messages (client-side count).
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
    /// A to Z by name. Not implemented yet: falls back to activity (task 2.19).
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

/// A member's membership state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemberState {
    /// In the room.
    Joined,
    /// Invited, not answered.
    Invited,
    /// Asked to join (knock).
    Knocking,
    /// Banned.
    Banned,
    /// Left or kicked.
    Left,
}

/// One row of the member list (`ListKey::Members`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    /// User ID.
    pub id: UserId,
    /// Display name, if set.
    pub display_name: Option<String>,
    /// Avatar.
    pub avatar: Option<MxcUri>,
    /// Power level (0 default, 50 moderator, 100 admin).
    pub power_level: i64,
    /// Membership state.
    pub state: MemberState,
}
