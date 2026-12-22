//! Rooms commands (the UI to core) and the options of a chat export.

use super::*;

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
        /// `true` sends a private read receipt when marking read, `false` a public one. Ignored
        /// when `unread` is `true`.
        private: bool,
    },
    /// Marks every unread room of `scope` as read: the joined, non-space, non-hidden rooms that
    /// have unread messages, highlights or an unread flag. Home ignores `show_all_rooms` (every
    /// room is in scope). Rooms that fail are skipped, and the first failure is reported after
    /// the others are done. `private` as in [`RoomsCmd::SetUnread`].
    MarkAllRead {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The rooms to mark: Home, or one space with its descendants.
        scope: SpaceScope,
        /// `true` sends private read receipts, `false` public ones.
        private: bool,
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
        /// Only rooms of this type (`m.space` for spaces); `None` for every type.
        room_type: Option<String>,
    },
    /// Invites a user to a room.
    InviteUser {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Who to invite.
        user: UserId,
        /// Sent as the invite's reason (unencrypted rooms only, see `members::invite`); `None`
        /// sends none.
        reason: Option<String>,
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
    /// Looks up a user's profile, to tell whether the account exists before inviting it.
    /// Answered by [`RoomsEvt::UserProfile`] when the profile is there; a user that does not
    /// exist (or whose profile the server does not show) is answered by [`RoomsEvt::Error`].
    GetUserProfile {
        /// Request answered by [`RoomsEvt::UserProfile`].
        request: RequestId,
        /// The user to look up.
        user: UserId,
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
    /// Reads the live summary of a known room, whether or not the room list currently shows it
    /// (the scope or a filter may hide it). Answered by [`RoomsEvt::RoomSummary`], with `None`
    /// when the room is unknown.
    GetRoomSummary {
        /// Request echoed in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Reads a room's general settings, answered by [`RoomsEvt::RoomSettings`].
    GetRoomSettings {
        /// Request echoed in the answer.
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Renames a room.
    SetRoomName {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New name.
        name: String,
    },
    /// Sets a room's topic.
    SetRoomTopic {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New topic.
        topic: String,
    },
    /// Uploads and sets a room avatar.
    SetRoomAvatar {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// MIME type of `data`, e.g. `image/png`.
        mime: String,
        /// Image bytes.
        data: Vec<u8>,
    },
    /// Removes a room avatar.
    RemoveRoomAvatar {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Sets the room avatar to an existing `mxc://` URL, without uploading anything
    /// (the `/roomavatar <mxc>` command). A malformed URL is refused before any request.
    SetRoomAvatarUrl {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// The `mxc://` URL of the avatar.
        url: MxcUri,
    },
    /// Turns URL previews on or off for a room (for us only).
    SetUrlPreviews {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New value.
        enabled: bool,
    },
    /// Lists a room's aliases, answered by [`RoomsEvt::Aliases`].
    GetAliases {
        /// Request echoed in the answer.
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Creates a local alias (`#alias:server`) for a room.
    AddLocalAlias {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Full alias, e.g. `#team:example.org`.
        alias: String,
    },
    /// Deletes a local alias.
    RemoveLocalAlias {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Full alias.
        alias: String,
    },
    /// Publishes (`true`) or unpublishes an alias in the room's `m.room.canonical_alias`
    /// alternatives and the room directory.
    SetAliasPublished {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Full alias.
        alias: String,
        /// New value.
        published: bool,
    },
    /// Sets or clears the canonical (main) alias.
    SetCanonicalAlias {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Full alias, or `None` to clear.
        alias: Option<String>,
    },
    /// Reads a room's security settings, answered by [`RoomsEvt::SecuritySettings`].
    GetSecuritySettings {
        /// Request echoed in the answer.
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Changes who may join.
    SetJoinRule {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New rule.
        rule: JoinRuleSetting,
    },
    /// Allows or forbids guests.
    SetGuestAccess {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Whether guests may join.
        allowed: bool,
    },
    /// Changes who can read the history.
    SetHistoryVisibility {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New visibility.
        visibility: HistoryVisibilitySetting,
    },
    /// Turns on end-to-end encryption (irreversible).
    EnableEncryption {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Reads a room's power levels, answered by [`RoomsEvt::Permissions`].
    GetPermissions {
        /// Request echoed in the answer.
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Sets one user's power level.
    SetUserPowerLevel {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// The user.
        user: UserId,
        /// New level.
        level: i64,
    },
    /// Sets the level required to send an event type (`"m.room.message"`, ...).
    SetEventPowerLevel {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// Event type.
        event_type: String,
        /// Level required.
        level: i64,
    },
    /// Sets the room-wide default levels.
    SetPowerDefaults {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New defaults.
        defaults: PowerDefaults,
    },
    /// Reads our notification mode for a room, answered by [`RoomsEvt::RoomNotificationMode`].
    GetRoomNotificationMode {
        /// Request echoed in the answer.
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Sets our notification mode for a room.
    SetRoomNotificationMode {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// New mode; `Default` removes the per-room setting.
        mode: NotifyMode,
    },
    /// Ignores a user (account data `m.ignored_user_list`): their events are hidden.
    IgnoreUser {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The user to ignore.
        user: UserId,
    },
    /// Stops ignoring a user.
    UnignoreUser {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The user to stop ignoring.
        user: UserId,
    },
    /// Lists the ignored users, answered by [`RoomsEvt::IgnoredUsers`].
    GetIgnoredUsers {
        /// Request echoed in the answer.
        request: RequestId,
    },
    /// Lists the pinned events of a room, answered by [`RoomsEvt::PinnedEvents`].
    GetPinnedEvents {
        /// Request echoed in the answer.
        request: RequestId,
        /// Target room.
        room: RoomId,
    },
    /// Pins an event.
    PinEvent {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// The event.
        event: EventId,
    },
    /// Unpins an event.
    UnpinEvent {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Target room.
        room: RoomId,
        /// The event.
        event: EventId,
    },
    /// Reads the account notification settings, answered by [`RoomsEvt::NotificationSettings`].
    GetNotificationSettings {
        /// Request echoed in the answer.
        request: RequestId,
    },
    /// Sets the default mode of a kind of chat (both the encrypted and the unencrypted rule).
    SetDefaultNotifyMode {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Which kind of chat.
        category: ChatCategory,
        /// New mode. `Default` and `Mute` are invalid here (a default cannot mute): answered
        /// with an error.
        mode: NotifyMode,
    },
    /// Turns one account rule on or off.
    SetNotifyRule {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// Which rule.
        rule: NotifyRule,
        /// Enabled.
        enabled: bool,
    },
    /// Adds a keyword that notifies.
    AddKeyword {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The keyword.
        keyword: String,
    },
    /// Removes a keyword.
    RemoveKeyword {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The keyword.
        keyword: String,
    },
    /// Turns email notifications on or off for one of the account's verified email addresses.
    SetEmailNotifications {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The email address.
        email: String,
        /// Enabled.
        enabled: bool,
    },
    /// Chooses what the room list shows: the home or one space. Answered by nothing; the room
    /// list stream carries the change.
    SetSpaceScope {
        /// The scope.
        scope: SpaceScope,
    },
    /// Loads the next page of a space hierarchy (the `SpaceChildren` list for `space`).
    LoadMoreSpaceChildren {
        /// The space.
        space: RoomId,
    },
    /// Adds a room or space to a space (again, to change `suggested`).
    AddSpaceChild {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The parent space.
        space: RoomId,
        /// The child.
        child: RoomId,
        /// Suggested to members of the space.
        suggested: bool,
    },
    /// Removes a room or space from a space.
    RemoveSpaceChild {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The parent space.
        space: RoomId,
        /// The child.
        child: RoomId,
    },
    /// Asks which joined spaces `room` can be added to (the spaces where we may send
    /// `m.space.child`), answered by [`RoomsEvt::SpaceTargets`].
    SpaceTargets {
        /// Request answered by [`RoomsEvt::SpaceTargets`].
        request: RequestId,
        /// The room to add.
        room: RoomId,
    },
    /// Asks for the rooms that can be added to `space` (the picker of its "Add existing room"):
    /// the joined rooms, spaces included, that are not children of it yet. Needs the power to send
    /// `m.space.child` in `space`. Answered by [`RoomsEvt::SpaceCandidates`].
    SpaceCandidates {
        /// Request answered by [`RoomsEvt::SpaceCandidates`].
        request: RequestId,
        /// The space.
        space: RoomId,
    },
    /// Adds `room` to the space `to`, and removes it from the space `from` when given (a move).
    /// `from` must be a space we may edit too. The add happens first: when the removal then fails,
    /// the room stays in `to` and the failure is reported. Answered by [`RoomsEvt::ActionDone`].
    MoveToSpace {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The room to add.
        room: RoomId,
        /// The space it joins.
        to: RoomId,
        /// The space it leaves, for a move.
        from: Option<RoomId>,
    },
    /// Creates a space and its first rooms, answered by [`RoomsEvt::RoomCreated`] with the space.
    /// A first room that fails is reported by [`RoomsEvt::SpaceRoomFailed`] before the answer.
    CreateSpace {
        /// Request echoed in the answer.
        request: RequestId,
        /// Name.
        name: String,
        /// Topic.
        topic: Option<String>,
        /// Who can join. A public space is public, a private one restricts its rooms to it.
        access: RoomAccess,
        /// Local part of the public alias (`#alias:server`), used for public spaces only.
        alias: Option<String>,
        /// Names of the first rooms, created in order; blank names are skipped.
        rooms: Vec<String>,
    },
    /// Moves a top-level space to index `to` of the root spaces, answered by
    /// [`RoomsEvt::SpaceMoved`].
    MoveSpace {
        /// Request echoed in the answer.
        request: RequestId,
        /// The space to move.
        space: RoomId,
        /// The index it takes among the top-level spaces.
        to: usize,
    },
    /// Reads one page of the account's past notifications, newest first, answered by
    /// [`RoomsEvt::Notifications`].
    ListNotifications {
        /// Request echoed in the answer.
        request: RequestId,
        /// Token of the page to read (`next` of the previous answer); `None` for the first.
        from: Option<String>,
        /// Only the notifications that highlight (mentions and keywords).
        only_highlight: bool,
    },
    /// Reads the room's version, upgrade state and the rooms it links to, answered by
    /// [`RoomsEvt::Advanced`].
    GetAdvanced {
        /// Request echoed in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Reads the room that replaced this one, from local state, answered by
    /// [`RoomsEvt::Successor`].
    GetSuccessor {
        /// Request echoed in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Upgrades the room to `version`, answered by [`RoomsEvt::RoomUpgraded`]. With
    /// `invite_members`, every joined member except us is invited to the new room.
    UpgradeRoom {
        /// Request echoed in the answer.
        request: RequestId,
        /// The room to upgrade.
        room: RoomId,
        /// The room version of the new room.
        version: String,
        /// Whether to invite the joined members to the new room.
        invite_members: bool,
    },
    /// Reads the banned users of the room, answered by [`RoomsEvt::Banned`].
    GetBanned {
        /// Request echoed in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Reads who removed us from the room and why, from our own member event. Answered by
    /// [`RoomsEvt::Removal`].
    GetRemoval {
        /// Request echoed in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Sets our display name in this room only (`None` goes back to the global name),
    /// answered by [`RoomsEvt::ActionDone`] or `Event::Error`.
    SetRoomNick {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The new per-room name; `None` removes it.
        name: Option<String>,
    },
    /// Marks the room as a direct message (`true`) or as a room (`false`), answered by
    /// [`RoomsEvt::ActionDone`] or `Event::Error`.
    SetDirect {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The room.
        room: RoomId,
        /// Whether the room is a direct message.
        is_direct: bool,
    },
    /// Reports the room to the server admins, answered by [`RoomsEvt::ActionDone`] or
    /// `Event::Error`. Joining is not required.
    ReportRoom {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The room to report.
        room: RoomId,
        /// Why the room is reported.
        reason: String,
    },
    /// Reports a user to the server admins, answered by [`RoomsEvt::ActionDone`] or
    /// `Event::Error`. A server without the endpoint answers `NotFound`.
    ReportUser {
        /// Request answered by [`RoomsEvt::ActionDone`].
        request: RequestId,
        /// The user to report.
        user: UserId,
        /// Why the user is reported.
        reason: String,
    },
    /// Reads the room's server ACL and bridges from the local state, answered by
    /// [`RoomsEvt::Moderation`]. No server call.
    GetModeration {
        /// Request echoed in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Lists the raw state events of a room from the server, answered by
    /// [`RoomsEvt::RoomState`] or `Event::Error`. Needs the room to be known locally.
    GetRoomState {
        /// Request answered by [`RoomsEvt::RoomState`].
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Sends a custom event from JSON, answered by [`RoomsEvt::CustomEventSent`] or
    /// `Event::Error`. With a state key it is a state event, without one a message-like event.
    SendCustomEvent {
        /// Request answered by [`RoomsEvt::CustomEventSent`].
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The event type; empty is refused.
        event_type: String,
        /// The state key, for a state event; `None` for a message-like event.
        state_key: Option<String>,
        /// The content, as JSON text. It must be a JSON object.
        content: String,
    },
    /// Lists the account data of a room (`None` for the global account data) from the local
    /// state, answered by [`RoomsEvt::AccountData`] or `Event::Error`. Only the known types are
    /// read: no endpoint lists them all.
    GetAccountData {
        /// Request answered by [`RoomsEvt::AccountData`].
        request: RequestId,
        /// The room; `None` for the global account data.
        room: Option<RoomId>,
    },
    /// Reads one account data type (`None` room for the global data), answered by
    /// [`RoomsEvt::AccountDataEntry`] or `Event::Error`. Global data is read from the server,
    /// room data from the local state.
    GetAccountDataEntry {
        /// Request answered by [`RoomsEvt::AccountDataEntry`].
        request: RequestId,
        /// The room; `None` for the global account data.
        room: Option<RoomId>,
        /// The account data type.
        event_type: String,
    },
    /// Writes one account data type from JSON (`None` room for the global data), answered by
    /// [`RoomsEvt::AccountDataSet`] or `Event::Error`.
    SetAccountData {
        /// Request answered by [`RoomsEvt::AccountDataSet`].
        request: RequestId,
        /// The room; `None` for the global account data.
        room: Option<RoomId>,
        /// The account data type.
        event_type: String,
        /// The content, as JSON text. It must be a JSON object.
        content: String,
    },
    /// Exports a room's chat to `destination`, answered by [`RoomsEvt::ExportFinished`], with
    /// [`RoomsEvt::ExportProgress`] while it reads. A failure answers `Event::Error`.
    ExportChat {
        /// Request answered by the export events.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// What to export and how.
        options: ExportOptions,
        /// The file to write: the export itself, or a zip of it and `attachments/` when
        /// attachments are included.
        destination: PathBuf,
    },
    /// Cancels the export started by `request`. That export answers `Event::Error` (cancelled);
    /// cancelling an export that is not running does nothing. No answer of its own.
    CancelExport {
        /// The request of the export to cancel.
        request: RequestId,
    },
}

/// What a chat export contains and how it is written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportOptions {
    /// The output format.
    pub format: ExportFormat,
    /// The part of the room to export.
    pub range: ExportRange,
    /// Whether to include the attachments. The output is then a zip file.
    pub attachments: bool,
    /// Attachments larger than this many bytes are skipped.
    pub max_attachment_bytes: u64,
}

/// The output formats of a chat export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    /// One self-contained HTML page.
    Html,
    /// One line per event.
    PlainText,
    /// The raw events, as received (decrypted when the keys are known).
    Json,
}

/// The part of a room a chat export covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportRange {
    /// Every event of the room, from its first one.
    Beginning,
    /// The last `n` messages and the events between them. Counts messages, not state events.
    LastMessages(u32),
}
