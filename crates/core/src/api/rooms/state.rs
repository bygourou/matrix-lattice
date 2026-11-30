//! Room state: members, room settings, power levels and notification settings.

use super::*;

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

/// General settings of a room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomSettings {
    /// Room ID.
    pub room: RoomId,
    /// Name, if set.
    pub name: Option<String>,
    /// Topic, if set.
    pub topic: Option<String>,
    /// Avatar.
    pub avatar: Option<MxcUri>,
    /// URL previews are on for this room (for us).
    pub url_previews: bool,
}

/// The aliases of a room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomAliases {
    /// Room ID.
    pub room: RoomId,
    /// Main alias.
    pub canonical: Option<String>,
    /// Aliases listed in `m.room.canonical_alias` alternatives (published).
    pub published: Vec<String>,
    /// Aliases registered on our homeserver for this room.
    pub local: Vec<String>,
}

/// Who may join, as the settings UI sets it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinRuleSetting {
    /// Invite only.
    Invite,
    /// Anyone.
    Public,
    /// Anyone may ask.
    Knock,
    /// Members of these spaces may join (empty list is not allowed).
    Restricted {
        /// The spaces whose members may join.
        spaces: Vec<RoomId>,
    },
}

/// Who can read the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryVisibilitySetting {
    /// Anyone, even without joining.
    WorldReadable,
    /// Members, from before they joined.
    Shared,
    /// Members, from when they were invited.
    Invited,
    /// Members, from when they joined.
    Joined,
}

/// Security settings of a room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecuritySettings {
    /// Room ID.
    pub room: RoomId,
    /// Current join rule (`None` when the rule is one we cannot show).
    pub join_rule: Option<JoinRuleSetting>,
    /// Guests may join.
    pub guest_access: bool,
    /// Current history visibility (`None` when unknown).
    pub history_visibility: Option<HistoryVisibilitySetting>,
    /// End-to-end encrypted.
    pub encrypted: bool,
}

/// Room-wide default power levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerDefaults {
    /// Level of users with no entry.
    pub users_default: i64,
    /// Level needed to send message events.
    pub events_default: i64,
    /// Level needed to send state events.
    pub state_default: i64,
    /// Level needed to ban.
    pub ban: i64,
    /// Level needed to kick.
    pub kick: i64,
    /// Level needed to invite.
    pub invite: i64,
    /// Level needed to redact others' events.
    pub redact: i64,
}

/// A power level of one event type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventPowerLevel {
    /// Event type.
    pub event_type: String,
    /// Level required.
    pub level: i64,
}

/// A user with a non-default power level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserPowerLevel {
    /// The user.
    pub user: UserId,
    /// Their level.
    pub level: i64,
}

/// A room's power levels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Permissions {
    /// Room ID.
    pub room: RoomId,
    /// Room-wide defaults.
    pub defaults: PowerDefaults,
    /// Per-event-type levels.
    pub events: Vec<EventPowerLevel>,
    /// Users with an explicit level (the privileged users), highest first.
    pub users: Vec<UserPowerLevel>,
    /// Our own level.
    pub own_level: i64,
}

/// Per-room notification mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotifyMode {
    /// Follow the account default.
    Default,
    /// Every message.
    AllMessages,
    /// Mentions and keywords only.
    MentionsOnly,
    /// Nothing.
    Mute,
}

/// A pinned event, with a text preview.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinnedEvent {
    /// The event.
    pub event: EventId,
    /// Who sent it.
    pub sender: UserId,
    /// Plain-text preview; `None` when the event is not a text message or not loadable.
    pub body: Option<String>,
    /// `origin_server_ts`, milliseconds since the Unix epoch.
    pub timestamp_ms: Option<u64>,
}

/// Kind of chat a default notification mode applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatCategory {
    /// One-to-one chats.
    DirectMessages,
    /// Group chats.
    GroupChats,
}

/// An account rule that is simply on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotifyRule {
    /// Messages that mention us (`@user`, display name).
    UserMentions,
    /// `@room` mentions.
    RoomMentions,
    /// Room invites.
    Invites,
    /// Incoming calls.
    Calls,
}

/// The account notification settings (push rules).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountNotificationSettings {
    /// Default mode of one-to-one chats (never `Default`).
    pub direct_messages: NotifyMode,
    /// Default mode of group chats (never `Default`).
    pub group_chats: NotifyMode,
    /// Messages that mention us.
    pub user_mentions: bool,
    /// `@room` mentions.
    pub room_mentions: bool,
    /// Room invites.
    pub invites: bool,
    /// Incoming calls.
    pub calls: bool,
    /// Keywords that notify.
    pub keywords: Vec<String>,
    /// Email addresses that currently get email notifications.
    pub email_addresses: Vec<String>,
}
