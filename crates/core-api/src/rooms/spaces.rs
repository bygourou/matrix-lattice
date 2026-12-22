//! Spaces, threads, room moderation and the state and account data behind them.

use super::*;

/// What the room list shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpaceScope {
    /// Home: the rooms that are in no space; with `show_all_rooms`, every room.
    Home {
        /// Also show the rooms that are in a space.
        show_all_rooms: bool,
    },
    /// The rooms of one space (its descendants included).
    Space(RoomId),
}

/// A space, as an item of the `Spaces` list. The list holds every joined space and every space
/// we are invited to (`invited`); the UI builds the tree from `parents`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceSummary {
    /// Space ID.
    pub id: RoomId,
    /// Display name.
    pub name: String,
    /// Avatar.
    pub avatar: Option<MxcUri>,
    /// Topic.
    pub topic: Option<String>,
    /// The joined spaces that contain this one; empty for a top-level space.
    pub parents: Vec<RoomId>,
    /// Number of children (rooms and spaces).
    pub children_count: u64,
    /// Unread messages of its joined child rooms.
    pub unread_count: u64,
    /// Unread highlights of its joined child rooms.
    pub highlight_count: u64,
    /// The order set by the user (MSC3230), when valid. Root spaces with an order sort first.
    #[serde(default)]
    pub order: Option<String>,
    /// A pending invite: we have not joined this space. Accept or decline it as a room invite.
    #[serde(default)]
    pub invited: bool,
}

/// How unread a thread is, the strongest first. Activity is unread replies with no notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ThreadLevel {
    /// Unread replies, no notification (a dot).
    #[default]
    Activity,
    /// Replies the push rules notify (a count).
    Notification,
    /// A reply that mentions the user or matches a keyword (a red count).
    Highlight,
}

/// A room with unread threads, as an item of the `UnreadThreads` list (threads activity centre).
/// The list is ordered as the centre shows it: the strongest level first, then the latest reply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnreadThreadRoom {
    /// Room ID.
    pub room: RoomId,
    /// Display name.
    pub name: String,
    /// Avatar.
    pub avatar: Option<MxcUri>,
    /// The strongest level among the room's unread threads.
    pub level: ThreadLevel,
    /// Number of unread threads in the room.
    pub unread_threads: u64,
}

/// A child of a space, as an item of the `SpaceChildren` list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceChild {
    /// Room ID.
    pub room: RoomId,
    /// Display name.
    pub name: Option<String>,
    /// Topic.
    pub topic: Option<String>,
    /// Canonical alias.
    pub alias: Option<String>,
    /// Avatar.
    pub avatar: Option<MxcUri>,
    /// The child is a space itself.
    pub is_space: bool,
    /// Joined members.
    pub member_count: u64,
    /// Our membership, `None` when we are not in the room.
    pub membership: Option<Membership>,
    /// The space marks it as suggested.
    pub suggested: bool,
    /// Number of children, when it is a space.
    pub children_count: u64,
}

/// The version and upgrade state of a room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomAdvanced {
    /// Room ID.
    pub room: RoomId,
    /// Room version, from the create event; `None` when there is no create event.
    pub version: Option<String>,
    /// The server's default room version, if the server says it.
    pub recommended_version: Option<String>,
    /// Whether we can upgrade: the room has no successor yet, our level allows
    /// `m.room.tombstone`, and the version is known and differs from the recommended one.
    pub can_upgrade: bool,
    /// The room this one replaced, if it is an upgrade.
    pub predecessor: Option<RoomId>,
    /// The room that replaced this one, if it was upgraded.
    pub successor: Option<RoomSuccessor>,
}

/// The room that replaced a room, and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomSuccessor {
    /// The replacing room.
    pub room: RoomId,
    /// The reason given for the upgrade, if any.
    pub reason: Option<String>,
}

/// How we were removed from a room: kicked, or banned, by someone else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Removal {
    /// Whether we were banned (`true`) or kicked (`false`, the membership is `leave`).
    pub banned: bool,
    /// Who removed us (the sender of our member event).
    pub actor: UserId,
    /// Their display name in the room, or their ID when they have none.
    pub actor_name: String,
    /// The reason given, if any.
    pub reason: Option<String>,
}

/// A user banned from a room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BannedMember {
    /// The banned user.
    pub user: UserId,
    /// Their display name in the room, if set.
    pub display_name: Option<String>,
    /// The reason given for the ban, if any.
    pub reason: Option<String>,
    /// Who banned them (the sender of the ban event).
    pub banned_by: UserId,
}

/// The server ACL and the bridges of a room, from its local state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomModeration {
    /// The room.
    pub room: RoomId,
    /// The server ACL; `None` when the room has no `m.room.server_acl` event.
    pub server_acl: Option<ServerAcl>,
    /// The bridges to other networks, sorted by state key.
    pub bridges: Vec<BridgeInfo>,
}

/// The server ACL of a room: which servers may or may not take part in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerAcl {
    /// Glob patterns of the servers allowed (an empty list allows none).
    pub allow: Vec<String>,
    /// Glob patterns of the servers denied.
    pub deny: Vec<String>,
    /// Whether servers given as IP literals are allowed.
    pub allow_ip_literals: bool,
}

/// A bridge to another network (`m.bridge` or `uk.half-shot.bridge` state event).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeInfo {
    /// The state key of the bridge event.
    pub state_key: String,
    /// The bridge bot user, if the event names one.
    pub bridgebot: Option<UserId>,
    /// The user who created the bridge, if the event names one.
    pub creator: Option<UserId>,
    /// The protocol the bridge speaks.
    pub protocol: BridgeEntity,
    /// The network the protocol belongs to, if given.
    pub network: Option<BridgeEntity>,
    /// The bridged channel.
    pub channel: BridgeEntity,
}

/// A protocol, network or channel named by a bridge event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeEntity {
    /// The identifier of the entity, as the bridge names it.
    pub id: String,
    /// The display name, if given.
    pub name: Option<String>,
    /// The avatar, as an `mxc://` URI, if given.
    pub avatar: Option<String>,
    /// The external link, if given.
    pub url: Option<String>,
}

/// A raw state event of a room, as the developer tools list it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateEventSource {
    /// The event type (`type` field).
    pub event_type: String,
    /// The state key (`state_key` field).
    pub state_key: String,
    /// The whole event, pretty-printed JSON.
    pub json: String,
}

/// One account data type that is set, as the developer tools list it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountDataSource {
    /// The account data type.
    pub event_type: String,
    /// The content object, pretty-printed JSON.
    pub json: String,
}
