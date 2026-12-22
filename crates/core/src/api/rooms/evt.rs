//! Rooms events (core to the UI) and the notification rows they carry.

use super::*;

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
    /// A room asked with [`RoomsCmd::CreateSpace`] could not be created. Sent before the
    /// space's [`RoomsEvt::RoomCreated`] with the same request; the space is still created.
    SpaceRoomFailed {
        /// The request of the space creation.
        request: RequestId,
        /// The name the room was asked with.
        name: String,
        /// Why it failed.
        kind: ErrorKind,
    },
    /// Answer to [`RoomsCmd::MoveSpace`]; the new order is in the `Spaces` list.
    SpaceMoved {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`RoomsCmd::SpaceTargets`].
    SpaceTargets {
        /// The request being answered.
        request: RequestId,
        /// The room to add.
        room: RoomId,
        /// The list's space, when it is a space we may edit: the one a move leaves.
        current: Option<RoomId>,
        /// The joined spaces the room can be added to, in the `Spaces` list order.
        spaces: Vec<SpaceSummary>,
    },
    /// Answer to [`RoomsCmd::SpaceCandidates`].
    SpaceCandidates {
        /// The request being answered.
        request: RequestId,
        /// The space the rooms can be added to.
        space: RoomId,
        /// The rooms, in no particular order.
        rooms: Vec<RoomSummary>,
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
    /// Answer to [`RoomsCmd::GetUserProfile`]: the profile of `user` exists.
    UserProfile {
        /// The request being answered.
        request: RequestId,
        /// The user found.
        user: UserId,
    },
    /// Answer to [`RoomsCmd::SearchUsers`].
    UserSearchResults {
        /// The request being answered.
        request: RequestId,
        /// Matching users.
        users: Vec<UserHit>,
    },
    /// Answer to [`RoomsCmd::GetRoomSummary`]. `summary` is `None` when the room is unknown.
    RoomSummary {
        /// The request being answered.
        request: RequestId,
        /// The room asked about.
        room: RoomId,
        /// The summary, when the core knows the room.
        summary: Option<RoomSummary>,
    },
    /// Answer to [`RoomsCmd::GetRoomSettings`].
    RoomSettings {
        /// The request being answered.
        request: RequestId,
        /// The settings.
        settings: RoomSettings,
    },
    /// Answer to [`RoomsCmd::GetAliases`].
    Aliases {
        /// The request being answered.
        request: RequestId,
        /// The aliases.
        aliases: RoomAliases,
    },
    /// Answer to [`RoomsCmd::GetSecuritySettings`].
    SecuritySettings {
        /// The request being answered.
        request: RequestId,
        /// The settings.
        settings: SecuritySettings,
    },
    /// Answer to [`RoomsCmd::GetPermissions`].
    Permissions {
        /// The request being answered.
        request: RequestId,
        /// The power levels.
        permissions: Permissions,
    },
    /// Answer to [`RoomsCmd::GetRoomNotificationMode`].
    RoomNotificationMode {
        /// The request being answered.
        request: RequestId,
        /// The mode in effect (`Default` when none is set for the room).
        mode: NotifyMode,
    },
    /// Answer to [`RoomsCmd::GetIgnoredUsers`].
    IgnoredUsers {
        /// The request being answered.
        request: RequestId,
        /// The ignored users, sorted by user ID.
        users: Vec<UserId>,
    },
    /// Answer to [`RoomsCmd::GetPinnedEvents`].
    PinnedEvents {
        /// The request being answered.
        request: RequestId,
        /// Pinned events, in pin order.
        events: Vec<PinnedEvent>,
    },
    /// Answer to [`RoomsCmd::GetNotificationSettings`].
    NotificationSettings {
        /// The request being answered.
        request: RequestId,
        /// The settings.
        settings: AccountNotificationSettings,
    },
    /// A new event the account's push rules say should notify (sync is running). The app
    /// decides whether to show it (window focus, the open room); the core only filters by
    /// push rules and drops the user's own events.
    Notification(NotificationItem),
    /// Where the pagination of the `SpaceChildren(space)` list stands. Sent by its producer
    /// around each page request (the first one included, before its first reset).
    SpaceChildrenPage {
        /// The space.
        space: RoomId,
        /// The pagination state.
        page: HierarchyPage,
    },
    /// Answer to [`RoomsCmd::ListNotifications`].
    Notifications {
        /// The request being answered.
        request: RequestId,
        /// The notifications of this page, newest first. Events that cannot be read are left out.
        items: Vec<NotificationEntry>,
        /// Pass as `from` to get the next page; `None` at the end.
        next: Option<String>,
    },
    /// Answer to [`RoomsCmd::GetAdvanced`].
    Advanced {
        /// The request being answered.
        request: RequestId,
        /// The room's version and upgrade state.
        info: RoomAdvanced,
    },
    /// Answer to [`RoomsCmd::GetSuccessor`].
    Successor {
        /// The request being answered.
        request: RequestId,
        /// The room asked about.
        room: RoomId,
        /// The room that replaced it, if it was upgraded.
        successor: Option<RoomSuccessor>,
    },
    /// Answer to [`RoomsCmd::UpgradeRoom`].
    RoomUpgraded {
        /// The request being answered.
        request: RequestId,
        /// The room that was upgraded.
        old: RoomId,
        /// The room that replaces it.
        new: RoomId,
    },
    /// Sent after [`RoomsEvt::RoomUpgraded`] when some joined members of the old room could not
    /// be invited to the new one. Not an answer: it carries no request.
    UpgradeInvitesFailed {
        /// The room that was upgraded.
        old: RoomId,
        /// The room that replaces it.
        new: RoomId,
        /// The members whose invite failed.
        users: Vec<UserId>,
    },
    /// Answer to [`RoomsCmd::GetBanned`].
    Banned {
        /// The request being answered.
        request: RequestId,
        /// The room asked about.
        room: RoomId,
        /// The banned users, sorted by display name, then ID.
        banned: Vec<BannedMember>,
        /// Whether our own level lets us unban (ban level or above).
        can_unban: bool,
    },
    /// Answer to [`RoomsCmd::GetRemoval`]: `removal` is `None` when we left the room ourselves, or
    /// it is not in the local state.
    Removal {
        /// The request being answered.
        request: RequestId,
        /// The room asked about.
        room: RoomId,
        /// Who removed us, and why. `None` when we left by ourselves.
        removal: Option<Removal>,
    },
    /// Answer to [`RoomsCmd::GetModeration`].
    Moderation {
        /// The request being answered.
        request: RequestId,
        /// The room's server ACL and bridges.
        info: RoomModeration,
    },
    /// Answer to [`RoomsCmd::GetRoomState`].
    RoomState {
        /// The request being answered.
        request: RequestId,
        /// The room asked about.
        room: RoomId,
        /// The state events, sorted by event type, then state key. Events that cannot be read
        /// are omitted.
        events: Vec<StateEventSource>,
    },
    /// Answer to [`RoomsCmd::SendCustomEvent`].
    CustomEventSent {
        /// The request being answered.
        request: RequestId,
        /// The ID the server gave the event.
        event_id: EventId,
    },
    /// Answer to [`RoomsCmd::GetAccountData`].
    AccountData {
        /// The request being answered.
        request: RequestId,
        /// The room asked about; `None` for the global account data.
        room: Option<RoomId>,
        /// The account data types that exist, sorted by type.
        entries: Vec<AccountDataSource>,
    },
    /// Answer to [`RoomsCmd::GetAccountDataEntry`].
    AccountDataEntry {
        /// The request being answered.
        request: RequestId,
        /// The room asked about; `None` for the global account data.
        room: Option<RoomId>,
        /// The account data type asked about.
        event_type: String,
        /// The content as pretty-printed JSON; `None` when the type is not set.
        json: Option<String>,
    },
    /// Answer to [`RoomsCmd::SetAccountData`].
    AccountDataSet {
        /// The request being answered.
        request: RequestId,
    },
    /// Progress of the export started by `request`: the events read so far. Throttled.
    ExportProgress {
        /// The export request.
        request: RequestId,
        /// Events read so far.
        events: u32,
    },
    /// Answer to [`RoomsCmd::ExportChat`]: the file written.
    ExportFinished {
        /// The request being answered.
        request: RequestId,
        /// The file written: the export itself, or the zip with its attachments.
        path: PathBuf,
        /// Events in the exported range (messages, state changes and reactions).
        events: u32,
        /// Attachments left out: over the size limit, or not downloadable.
        skipped_attachments: u32,
    },
}

/// Where the pagination of a space hierarchy stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HierarchyPage {
    /// A page request is in flight.
    Loading,
    /// The last page loaded; more pages are left.
    Idle,
    /// Every page is loaded: `LoadMoreSpaceChildren` would do nothing.
    End,
    /// The last page request failed; `LoadMoreSpaceChildren` retries it.
    Failed(ErrorKind),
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

/// One past notification, as the Notifications panel lists it. Plain text only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotificationEntry {
    /// The room the event is in.
    pub room: RoomId,
    /// The room's display name, or its ID when the room is not known locally.
    pub room_name: String,
    /// The event, so a click can open the room at it.
    pub event: EventId,
    /// The sender.
    pub sender: UserId,
    /// The sender's display name, or user ID when it has none.
    pub sender_name: String,
    /// The body as plain text. A generic text such as "Encrypted message" when the event is
    /// still encrypted.
    pub body: String,
    /// `origin_server_ts`, milliseconds since the Unix epoch.
    pub ts: u64,
    /// The push rules highlight it (a mention or keyword).
    pub is_highlight: bool,
    /// The account has read it.
    pub read: bool,
}
