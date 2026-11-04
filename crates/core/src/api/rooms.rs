//! Rooms contract: room list, room state, membership, spaces (W2). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{MxcUri, RequestId, RoomId, UserId};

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
