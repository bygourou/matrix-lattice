//! Rooms contract: room list, room state, membership, spaces (W2). Owned by one workstream; append-only.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{ErrorKind, EventId, MxcUri, RequestId, RoomId, UserId};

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

/// A joined space, as an item of the `Spaces` list. The list holds every joined space; the UI
/// builds the tree from `parents`.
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
