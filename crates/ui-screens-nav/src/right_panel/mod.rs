//! Right panel: room info (6.7). The summary of the open room, its people list and the info of one
//! member, the pinned messages, the threads and the files of the room (from the server, one page
//! at a time), the notifications of the account (the same way, account-wide), the extensions
//! (placeholder) and the link to the room settings.
//! The app gives it the open room ([`State::set_room`]) and the diffs of the room's member list
//! ([`State::on_members`]); the composer's autocomplete reads the same list through
//! [`State::members`]. Commands to the core go out through [`State::take_outbox`], requests to
//! the app through [`State::take_intents`].

mod files;
mod handlers;
mod member;
mod notifications;
mod paged;
mod people;
mod pinned;
mod polls;
mod roster;
mod state;
mod summary;
mod threads;
mod update;
mod view;

pub use paged::Paged;
use roster::{display_name, listed, people_of, power_label};
use view::{divided, is_last, paged_footer};

use std::collections::{HashMap, HashSet};

use crate::theme::fonts::text;
use core_api::extras::{NoteText, USER_NOTE_MAX_CHARS, USER_NOTES_TOO_LARGE};
use core_api::media::MediaRef;
use core_api::rooms::{Member, MemberState, NotificationEntry, RoomSummary, RoomsCmd, RoomsEvt};
use core_api::timeline::{RoomFile, ThreadFilter, ThreadRoot};
use core_api::{
    Command, ErrorKind, Event, EventId, ExtrasCmd, ExtrasEvt, ListDiff, RequestId, RoomId,
    TimelineCmd, TimelineEvt, UserId,
};
use iced::alignment::Vertical;
use iced::widget::{container, row, space, text_editor};
use iced::{Background, Element, Length, Padding, Subscription, Task};
use std::time::{Duration, Instant};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::error_text::error_text;
use crate::widgets::icon::{self, Icon, IconButtonSize};
use crate::widgets::separator;
use crate::widgets::tooltip::Position;
use crate::widgets::virtual_list::{self, State as ListState};

/// Height of the card header, its bottom rule included (Element's BaseCard header: 64px).
const HEADER_HEIGHT: f32 = 64.0;

/// Thickness of the rule under the card header, in logical pixels.
const RULE_THICKNESS: f32 = 1.0;

/// Power level from which a member is a moderator.
const MODERATOR_POWER: i64 = 50;

/// Power level from which a member is an admin.
const ADMIN_POWER: i64 = 100;

/// Side of the chevrons and of the icons, in logical pixels.
const ICON_SIZE: f32 = 16.0;

/// The pause after the last note change before it is saved.
const NOTE_DEBOUNCE: Duration = Duration::from_millis(800);
/// How often the note debounce checks the clock while a change is pending.
const NOTE_TICK: Duration = Duration::from_millis(100);

/// Screen state.
#[derive(Debug, Default)]
pub struct State {
    /// The open room's id; `None` while no room is open.
    room_id: Option<RoomId>,
    /// The open room's summary, when the app has it.
    summary: Option<RoomSummary>,
    /// The members of the open room, in the core's order.
    members: Vec<Member>,
    /// The rows of the people list, built from `members` and the filter.
    people: people::Rows,
    /// Whether the member list got its first diff for the open room.
    members_loaded: bool,
    /// The page shown.
    page: Page,
    /// The text of the people filter.
    filter: String,
    /// The user we are. Until the app tells us, kick and ban stay hidden.
    own_user: Option<UserId>,
    /// Requests the panel sent and that are not answered yet. An error for one of them is shown.
    pending: HashSet<RequestId>,
    /// The direct message asked by "Send message", while its answer is awaited: the answer opens
    /// the room.
    dm_request: Option<RequestId>,
    /// The last member action or unpin failed.
    failed: bool,
    /// The pinned messages of the open room, and the unpins in flight.
    pinned: pinned::Pinned,
    /// The threads of the open room, one page at a time.
    threads: Paged<ThreadRoot>,
    /// Which threads the threads list shows: all of them, or the ones the user took part in.
    thread_filter: ThreadFilter,
    /// The files of the open room, one page at a time.
    files: Paged<RoomFile>,
    /// The polls of the open room sent in the past 30 days, one page at a time.
    polls: polls::Polls,
    /// The notifications of the account, newest first, one page at a time.
    notifications: Paged<NotificationEntry>,
    /// Whether the notifications are the highlights only (the "Mentions" filter).
    notifications_mentions: bool,
    /// The users we ignore, as the core last listed them.
    ignored: HashSet<UserId>,
    /// The ignored-users list asked for, while its answer is awaited.
    ignored_request: Option<RequestId>,
    /// The ignore or unignore in flight. While it is, the ignore buttons are disabled.
    ignoring: Option<IgnoreAction>,
    /// The kick or ban waiting for its confirmation.
    confirm: Option<Confirm>,
    /// The reason typed in the confirmation.
    reason: String,
    /// The private notes of the account, by user ID, as the core last pushed or answered them.
    user_notes: HashMap<UserId, String>,
    /// Whether the UserNotes feature is on, set by the app.
    user_notes_on: bool,
    /// The member whose note draft is loaded, if any.
    note_user: Option<UserId>,
    /// The note draft of the member page.
    note_draft: text_editor::Content,
    /// Whether the draft has changes not sent yet.
    note_dirty: bool,
    /// When the pending note draft is due to be saved, if any.
    note_due: Option<Instant>,
    /// The note save awaiting its answer.
    note_request: Option<RequestId>,
    /// Whether the last note save failed.
    note_error: bool,
    /// Whether the last note save failed because the notes are too large.
    note_error_too_large: bool,
    /// Whether the draft is longer than the core accepts.
    note_too_long: bool,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
}

/// The page of the panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Page {
    /// The room summary, the first page.
    #[default]
    Summary,
    /// The people list.
    People,
    /// The info of one member.
    Member(UserId),
    /// The pinned messages of the room.
    Pinned,
    /// The threads of the room, from the server.
    Threads,
    /// The files of the room, from the server.
    Files,
    /// The polls of the room sent in the past 30 days, from the server.
    Polls,
    /// The notifications of the account, from the server.
    Notifications,
    /// The extensions (placeholder).
    Extensions,
}

/// An ignore or unignore waiting for its answer: the request sent, and the user it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
struct IgnoreAction {
    request: RequestId,
    user: UserId,
}

/// A kick or a ban waiting for its confirmation, with the member it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    /// Removes the member from the room.
    Kick(UserId),
    /// Bans the member from the room.
    Ban(UserId),
}

impl Confirm {
    /// The member the action is about.
    fn user(&self) -> &UserId {
        match self {
            Confirm::Kick(user) | Confirm::Ban(user) => user,
        }
    }
}

/// The virtualised lists of the panel, for the messages that scroll or measure their rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The people list.
    People,
    /// The pinned messages.
    Pinned,
    /// The threads.
    Threads,
    /// The files.
    Files,
    /// The polls.
    Polls,
    /// The notifications.
    Notifications,
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of one of the lists (see [`Kind`]): scroll or row measure.
    List(Kind, virtual_list::Message),
    /// Opens the people list.
    OpenPeople,
    /// Opens the info of a member of the people list.
    OpenMember(UserId),
    /// Opens the pinned messages of the room.
    OpenPinned,
    /// Opens the extensions placeholder.
    OpenExtensions,
    /// Opens the room settings.
    OpenSettings,
    /// Goes back one page (member, people, pinned, extensions, summary).
    Back,
    /// Closes the right panel (the close button of the card header).
    Close,
    /// The people filter changed.
    Filter(String),
    /// Invites a user to the open room.
    Invite,
    /// Opens the share-room dialog of the open room (F54).
    ShareRoom,
    /// Opens the export chat dialog of the open room (W11).
    ExportChat,
    /// Copies the link of the open room to the clipboard (F54).
    CopyLink,
    /// Opens the report dialog of the open room (F59b).
    ReportRoom,
    /// Opens a DM with a member.
    StartDm(UserId),
    /// Starts verifying a member.
    Verify(UserId),
    /// Asks to remove a member from the room; the reason and a confirmation come next.
    AskKick(UserId),
    /// Asks to ban a member from the room; the reason and a confirmation come next.
    AskBan(UserId),
    /// The reason of the kick or ban changed.
    Reason(String),
    /// Confirms the kick or ban asked for.
    ConfirmAction,
    /// Cancels the kick or ban asked for.
    CancelAction,
    /// Sets the power level of a member.
    SetPower(UserId, i64),
    /// Removes a pinned message.
    Unpin(EventId),
    /// Opens a pinned message in the timeline of the room.
    OpenPinnedEvent(EventId),
    /// Opens the threads of the room, first page.
    OpenThreads,
    /// Loads the next page of threads (or retries the failed one).
    LoadMoreThreads,
    /// Shows the threads of this filter: the first page is asked again when it changed.
    ThreadFilter(ThreadFilter),
    /// Opens the files of the room, first page.
    OpenFiles,
    /// Loads the next page of files (or retries the failed one).
    LoadMoreFiles,
    /// Opens the polls of the room sent in the past 30 days, first page.
    OpenPolls,
    /// Loads the next page of polls (or retries the failed one).
    LoadMorePolls,
    /// Widens the polls window by 30 days at the end of the window, and loads its first page.
    WidenPolls,
    /// Sets the polls filter: `true` shows the past (ended) polls, `false` the active ones.
    PollsFilter(bool),
    /// Opens the poll that starts at this event in the timeline (in its thread when it is one).
    OpenPoll(EventId),
    /// Opens the notifications of the account, first page.
    OpenNotifications,
    /// Loads the next page of notifications (or retries the failed one).
    LoadMoreNotifications,
    /// Sets the notifications filter: `true` shows the highlights only, `false` all of them.
    NotificationsFilter(bool),
    /// Opens the room of the notification at this position of the list, at its event.
    OpenNotification(usize),
    /// Opens the thread rooted on this event.
    OpenThreadRoot(EventId),
    /// Asks where to save the file of this event, then downloads it.
    SaveFile(EventId),
    /// Ignores a user.
    Ignore(UserId),
    /// Stops ignoring a user.
    Unignore(UserId),
    /// Opens the report dialog of a member (F59b).
    ReportUser(UserId),
    /// Copies the user ID of a member to the clipboard.
    CopyUserId(UserId),
    /// Copies the matrix.to link of a member to the clipboard.
    ShareLink(UserId),
    /// A change in the note editor of the member page.
    NoteEdit(text_editor::Action),
    /// The note debounce clock ticked.
    NoteTick,
}

/// What the panel asks the app to do.
#[derive(Debug, Clone)]
pub enum Intent {
    /// Open the invite dialog for the room (6.10a).
    Invite(RoomId),
    /// Open the share-room dialog of the room (F54).
    ShareRoom(RoomId),
    /// Open the export chat dialog of the room (W11).
    ExportChat(RoomId),
    /// Copy the link of the room to the clipboard (F54).
    CopyRoomLink(RoomId),
    /// Open the report dialog of the room; the dialog can also leave the room (F59b).
    ReportRoom(RoomId),
    /// Open the report dialog of a user; the dialog can also ignore them (F59b).
    ReportUser(UserId),
    /// Copy the user ID of a member to the clipboard.
    CopyUserId(UserId),
    /// Copy the matrix.to link of a member to the clipboard.
    CopyUserLink(UserId),
    /// Start verifying the user (6.6).
    Verify(UserId),
    /// Open the settings of the room.
    OpenSettings(RoomId),
    /// Open a room (the direct message asked by "Send message" is ready).
    OpenRoom(RoomId),
    /// Open the thread rooted on this event in the timeline.
    OpenThread(EventId),
    /// Save a file of the room: the source to download, and the name it has.
    SaveFile { source: MediaRef, name: String },
    /// Open the room at this event (a notification was clicked).
    OpenEvent { room: RoomId, event: EventId },
    /// Close the right panel.
    Close,
}

#[cfg(test)]
mod tests;
