//! Right panel: room info (6.7). The summary of the open room, its people list and the info of one
//! member, the pinned messages, the threads and the files of the room (from the server, one page
//! at a time), the notifications of the account (the same way, account-wide), the extensions
//! (placeholder) and the link to the room settings.
//! The app gives it the open room ([`State::set_room`]) and the diffs of the room's member list
//! ([`State::on_members`]); the composer's autocomplete reads the same list through
//! [`State::members`]. Commands to the core go out through [`State::take_outbox`], requests to
//! the app through [`State::take_intents`].

mod files;
mod member;
mod notifications;
mod people;
mod pinned;
mod polls;
mod summary;
mod threads;

use std::collections::HashSet;

use iced::alignment::Vertical;
use iced::widget::{column, container, row, space, text};
use iced::{Background, Element, Length, Padding, Task};
use lattice_core::api::media::MediaRef;
use lattice_core::api::rooms::{
    Member, MemberState, NotificationEntry, RoomSummary, RoomsCmd, RoomsEvt,
};
use lattice_core::api::timeline::{RoomFile, ThreadFilter, ThreadRoot};
use lattice_core::api::{
    Command, Event, EventId, ListDiff, RequestId, RoomId, TimelineCmd, TimelineEvt, UserId,
};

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

/// A paginated list from the server: the rows so far, the token of the next page, and the page
/// in flight. The first page replaces the rows, the next ones are appended. An answer for a
/// request that is not the one awaited is ignored. The rows are a virtualised list: the first
/// page is a `Reset`, the next ones are `Append`s.
#[derive(Debug)]
pub struct Paged<T> {
    /// The page whose answer is awaited.
    pending: Option<Pending>,
    /// The rows so far, in the server's order, on the virtualised list.
    list: ListState<T>,
    /// The token of the next page; `None` at the end of the list.
    next: Option<String>,
    /// At least one page was answered, the empty ones included.
    loaded: bool,
    /// The last page asked failed.
    failed: bool,
}

/// The page awaited: its request, and whether it is the first one (it replaces the rows).
#[derive(Debug, Clone, Copy)]
struct Pending {
    request: RequestId,
    first: bool,
}

impl<T> Default for Paged<T> {
    fn default() -> Self {
        Self {
            pending: None,
            list: ListState::new(Vec::new()),
            next: None,
            loaded: false,
            failed: false,
        }
    }
}

impl<T> Paged<T> {
    /// Starts the list again with its first page, sent as `request`. The rows so far go, and the
    /// answer of any previous request is ignored.
    pub fn open(&mut self, request: RequestId) {
        *self = Self {
            pending: Some(Pending {
                request,
                first: true,
            }),
            ..Self::default()
        };
    }

    /// Starts the first page again as `request`, keeping the rows until its answer replaces them.
    /// The token of the next page is forgotten: the answer brings a new one.
    pub fn reopen(&mut self, request: RequestId) {
        self.pending = Some(Pending {
            request,
            first: true,
        });
        self.next = None;
        self.loaded = false;
        self.failed = false;
    }

    /// Forgets the rows and the requests: the room changed, or the page closed.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether the next page can be asked: there is one, and no page is in flight.
    pub fn can_load_more(&self) -> bool {
        self.pending.is_none() && self.next.is_some()
    }

    /// Starts the next page as `request`, from the token of the last answer. Returns the token,
    /// or `None` when no page can be asked.
    pub fn load_more(&mut self, request: RequestId) -> Option<String> {
        if !self.can_load_more() {
            return None;
        }
        self.pending = Some(Pending {
            request,
            first: false,
        });
        self.failed = false;
        self.next.clone()
    }

    /// Takes the answer to `request`: its rows and the token of the next page. Returns whether
    /// the answer was the one awaited.
    pub fn answer(&mut self, request: RequestId, rows: Vec<T>, next: Option<String>) -> bool {
        let Some(pending) = self.take_pending(request) else {
            return false;
        };
        let diff = if pending.first {
            ListDiff::Reset(rows)
        } else {
            ListDiff::Append(rows)
        };
        self.list.apply_diff(diff);
        self.next = next;
        self.loaded = true;
        self.failed = false;
        true
    }

    /// Takes the failure of `request` when it is the one awaited. Returns whether it was.
    pub fn fail(&mut self, request: RequestId) -> bool {
        if self.take_pending(request).is_none() {
            return false;
        }
        self.failed = true;
        true
    }

    /// Replaces the rows `edit` changes: it returns the new row, or `None` to keep the row. Each
    /// change is a `Set` on the list, so the other rows stay as they are.
    pub fn update_rows(&mut self, mut edit: impl FnMut(&T) -> Option<T>) {
        let changes: Vec<(usize, T)> = self
            .list
            .items()
            .iter()
            .enumerate()
            .filter_map(|(index, row)| edit(row).map(|value| (index, value)))
            .collect();
        for (index, value) in changes {
            self.list.apply_diff(ListDiff::Set { index, value });
        }
    }

    /// Clears the page in flight when it is `request`.
    fn take_pending(&mut self, request: RequestId) -> Option<Pending> {
        match self.pending {
            Some(pending) if pending.request == request => {
                self.pending = None;
                Some(pending)
            }
            _ => None,
        }
    }

    /// The rows so far.
    pub fn rows(&self) -> &[T] {
        self.list.items()
    }

    /// The virtualised list of the rows, for the view.
    pub fn state(&self) -> &ListState<T> {
        &self.list
    }

    /// Handles a message of the rows' list (scroll, measures).
    pub fn update(&mut self, message: virtual_list::Message) -> Task<virtual_list::Message> {
        self.list.update(message)
    }

    /// Whether a page is in flight.
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    /// Whether at least one page was answered.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// Whether the last page asked failed.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Whether the server has more pages.
    pub fn has_next(&self) -> bool {
        self.next.is_some()
    }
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
}

/// What the panel asks the app to do.
#[derive(Debug, Clone)]
pub enum Intent {
    /// Open the invite dialog for the room (6.10a).
    Invite(RoomId),
    /// Open the share-room dialog of the room (F54).
    ShareRoom(RoomId),
    /// Copy the link of the room to the clipboard (F54).
    CopyRoomLink(RoomId),
    /// Open the report dialog of the room; the dialog can also leave the room (F59b).
    ReportRoom(RoomId),
    /// Open the report dialog of a user; the dialog can also ignore them (F59b).
    ReportUser(UserId),
    /// Copy the user ID of a member to the clipboard.
    CopyUserId(UserId),
    /// Start verifying the user (6.6).
    Verify(UserId),
    /// Open the settings of the room.
    OpenSettings(RoomId),
    /// Open the thread rooted on this event in the timeline.
    OpenThread(EventId),
    /// Save a file of the room: the source to download, and the name it has.
    SaveFile { source: MediaRef, name: String },
    /// Open the room at this event (a notification was clicked).
    OpenEvent { room: RoomId, event: EventId },
    /// Close the right panel.
    Close,
}

impl State {
    /// Sets the open room and its summary, when the app has it. A new room id clears the member
    /// list, the filter, the pinned messages and the pending requests, and goes back to the
    /// summary, and drops the ignored users and the ignore in flight. The same id keeps them, and
    /// takes the summary as it comes.
    pub fn set_room(&mut self, room: Option<RoomId>, summary: Option<RoomSummary>) {
        if self.room_id != room {
            self.members.clear();
            self.people = people::Rows::default();
            self.members_loaded = false;
            self.page = Page::Summary;
            self.filter.clear();
            self.pending.clear();
            self.failed = false;
            self.pinned.clear();
            self.threads.clear();
            self.thread_filter = ThreadFilter::default();
            self.files.clear();
            self.polls.clear();
            self.ignored.clear();
            // The notifications are the account's, not the room's: they stay.
            self.ignored_request = None;
            self.ignoring = None;
            self.cancel_confirm();
        }
        self.room_id = room;
        self.summary = summary;
    }

    /// The open room's id.
    pub fn room(&self) -> Option<&RoomId> {
        self.room_id.as_ref()
    }

    /// The open room's summary, when the app has it.
    pub fn summary(&self) -> Option<&RoomSummary> {
        self.summary.as_ref()
    }

    /// Sets the user we are, to know our power level: kick and ban need it. `None` hides them.
    pub fn set_own_user(&mut self, user: Option<UserId>) {
        self.own_user = user;
    }

    /// Applies a diff of the open room's member list. A diff that does not apply resets the
    /// list to empty (the core sends a `Reset` next).
    pub fn on_members(&mut self, diff: ListDiff<Member>) {
        if let Err(error) = diff.apply(&mut self.members) {
            tracing::warn!(%error, "member list diff did not apply");
            self.members.clear();
        }
        self.refresh_people();
        self.members_loaded = true;
        self.leave_departed_member();
    }

    /// The members of the open room, in the core's order.
    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// Applies a core event: the pinned list, the threads and the files, the ignored users, and
    /// the answers of the member and unpin actions. An error of one of them is shown on its page.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::ActionDone { request } | RoomsEvt::DmReady { request, .. }) => {
                self.pending.remove(request);
                self.pinned.unpin_done(*request);
                if self.release_ignore(*request) {
                    self.refresh_ignored();
                }
            }
            Event::Rooms(RoomsEvt::PinnedEvents { request, events }) => {
                self.pinned.answer(*request, events.clone());
            }
            Event::Rooms(RoomsEvt::IgnoredUsers { request, users }) => {
                if self.ignored_request == Some(*request) {
                    self.ignored = users.iter().cloned().collect();
                    self.ignored_request = None;
                }
            }
            Event::Timeline(TimelineEvt::Threads {
                request,
                room,
                threads,
                next,
            }) => {
                if self.room_id.as_ref() == Some(room) {
                    self.threads.answer(*request, threads.clone(), next.clone());
                }
            }
            Event::Timeline(TimelineEvt::Files {
                request,
                room,
                files,
                next,
            }) => {
                if self.room_id.as_ref() == Some(room) {
                    self.files.answer(*request, files.clone(), next.clone());
                }
            }
            Event::Timeline(TimelineEvt::PollHistory {
                request,
                polls,
                next,
                reached_start,
            }) => {
                self.polls
                    .answer(*request, polls.clone(), next.clone(), *reached_start);
            }
            Event::Rooms(RoomsEvt::Notifications {
                request,
                items,
                next,
            }) => {
                self.notifications
                    .answer(*request, items.clone(), next.clone());
            }
            Event::Error {
                request: Some(request),
                ..
            } => {
                if self.pinned.fail(*request)
                    || self.threads.fail(*request)
                    || self.files.fail(*request)
                    || self.polls.fail(*request)
                    || self.notifications.fail(*request)
                {
                    return;
                }
                if self.ignored_request == Some(*request) {
                    self.ignored_request = None;
                    self.failed = true;
                    return;
                }
                if self.release_ignore(*request) {
                    self.failed = true;
                    return;
                }
                self.pinned.unpin_failed(*request);
                let ours = self.pending.remove(request);
                self.failed |= ours;
            }
            _ => {}
        }
    }

    /// The pinned messages of the open room, for the page and the tests.
    pub fn pinned(&self) -> &pinned::Pinned {
        &self.pinned
    }

    /// The threads of the open room, for the page and the tests.
    pub fn threads(&self) -> &Paged<ThreadRoot> {
        &self.threads
    }

    /// The files of the open room, for the page and the tests.
    pub fn files(&self) -> &Paged<RoomFile> {
        &self.files
    }

    /// The polls of the open room, for the page and the tests.
    pub fn polls(&self) -> &polls::Polls {
        &self.polls
    }

    /// The notifications of the account, for the page and the tests.
    pub fn notifications(&self) -> &Paged<NotificationEntry> {
        &self.notifications
    }

    /// Whether the notifications show the highlights only, for the page and the tests.
    pub fn notifications_mentions(&self) -> bool {
        self.notifications_mentions
    }

    /// The page shown, for the tests.
    pub fn page(&self) -> &Page {
        &self.page
    }

    /// Whether `user` is ignored, as the core last listed them.
    pub fn is_ignored(&self, user: &UserId) -> bool {
        self.ignored.contains(user)
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::List(kind, message) => return self.list_update(kind, message),
            Message::OpenPeople => self.set_page(Page::People),
            Message::OpenMember(user) => {
                if self.is_listed(&user) {
                    self.failed = false;
                    self.set_page(Page::Member(user));
                    self.refresh_ignored();
                }
            }
            Message::OpenPinned => self.open_pinned(),
            Message::OpenThreads => self.open_threads(),
            Message::LoadMoreThreads => self.load_more_threads(),
            Message::ThreadFilter(filter) => self.set_thread_filter(filter),
            Message::OpenFiles => self.open_files(),
            Message::LoadMoreFiles => self.load_more_files(),
            Message::OpenPolls => self.open_polls(),
            Message::LoadMorePolls => self.load_more_polls(),
            Message::WidenPolls => self.widen_polls(),
            Message::PollsFilter(past) => self.polls.set_past(past),
            Message::OpenPoll(event) => self.open_poll(event),
            Message::OpenNotifications => self.open_notifications(),
            Message::LoadMoreNotifications => self.load_more_notifications(),
            Message::NotificationsFilter(mentions) => self.set_notifications_filter(mentions),
            Message::OpenNotification(index) => self.open_notification(index),
            Message::OpenThreadRoot(root) => {
                self.clear_thread_unread(&root);
                self.intents.push(Intent::OpenThread(root));
            }
            Message::SaveFile(event) => {
                if let Some((source, name)) = files::save_target(self.files.rows(), &event) {
                    self.intents.push(Intent::SaveFile { source, name });
                }
            }
            Message::Ignore(user) => self.set_ignored(user, true),
            Message::Unignore(user) => self.set_ignored(user, false),
            Message::OpenExtensions => self.set_page(Page::Extensions),
            Message::OpenSettings => {
                self.cancel_confirm();
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::OpenSettings(room));
                }
            }
            Message::Back => {
                match self.page {
                    Page::Pinned => self.pinned.clear(),
                    Page::Threads => self.threads.clear(),
                    Page::Files => self.files.clear(),
                    Page::Polls => self.polls.clear(),
                    Page::Notifications => self.notifications.clear(),
                    _ => {}
                }
                let page = match self.page {
                    Page::Member(_) => Page::People,
                    Page::People
                    | Page::Summary
                    | Page::Pinned
                    | Page::Threads
                    | Page::Files
                    | Page::Polls
                    | Page::Notifications
                    | Page::Extensions => Page::Summary,
                };
                self.failed = false;
                self.set_page(page);
            }
            Message::Close => self.intents.push(Intent::Close),
            Message::Filter(filter) => {
                self.filter = filter;
                // A fresh list: the filtered rows start at the top.
                self.people = people::Rows::default();
                self.refresh_people();
            }
            Message::Invite => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::Invite(room));
                }
            }
            Message::ShareRoom => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::ShareRoom(room));
                }
            }
            Message::CopyLink => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::CopyRoomLink(room));
                }
            }
            Message::ReportRoom => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::ReportRoom(room));
                }
            }
            Message::ReportUser(user) => self.intents.push(Intent::ReportUser(user)),
            Message::CopyUserId(user) => self.intents.push(Intent::CopyUserId(user)),
            Message::StartDm(user) => {
                let request = self.track();
                self.outbox
                    .push(Command::Rooms(RoomsCmd::CreateDm { request, user }));
            }
            Message::Verify(user) => self.intents.push(Intent::Verify(user)),
            Message::AskKick(user) => self.ask(user, Confirm::Kick),
            Message::AskBan(user) => self.ask(user, Confirm::Ban),
            Message::Reason(reason) => self.reason = reason,
            Message::ConfirmAction => {
                let reason =
                    Some(self.reason.trim().to_owned()).filter(|reason| !reason.is_empty());
                match self.confirm.take() {
                    Some(Confirm::Kick(user)) => {
                        self.moderate(user, |request, room, user| RoomsCmd::KickUser {
                            request,
                            room,
                            user,
                            reason,
                        });
                    }
                    Some(Confirm::Ban(user)) => {
                        self.moderate(user, |request, room, user| RoomsCmd::BanUser {
                            request,
                            room,
                            user,
                            reason,
                        });
                    }
                    None => {}
                }
                self.reason.clear();
            }
            Message::CancelAction => self.cancel_confirm(),
            Message::SetPower(user, level) => self.set_power(user, level),
            Message::Unpin(event) => self.unpin(event),
            Message::OpenPinnedEvent(event) => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::OpenEvent { room, event });
                }
            }
        }
        Task::none()
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the panel asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        let room = match self.room_id.as_ref() {
            Some(room) => room,
            // The notifications are the account's: their page shows without a room, under the
            // same card header.
            None if self.page == Page::Notifications => {
                return column![
                    card_header(self.page_title(), self.has_back()),
                    notifications::view(&self.notifications, self.notifications_mentions),
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
            }
            None => {
                let tokens = theme::active();
                return container(text(t!("w6-room-no-room")).color(tokens.colors.text_secondary))
                    .padding(tokens.space.x4)
                    .into();
            }
        };
        let page: Element<'_, Message> = match &self.page {
            Page::Summary => {
                // The count waits for the first diff: before it, the list is empty, not zero.
                let joined = self.members_loaded.then(|| self.joined_count());
                summary::view(room, self.summary.as_ref(), joined)
            }
            Page::People => people::view(&self.people, self.filter.as_str()),
            Page::Pinned => pinned::view(&self.pinned, &self.members, self.failed),
            Page::Threads => threads::view(&self.threads, &self.members, self.thread_filter),
            Page::Files => files::view(&self.files, &self.members),
            Page::Polls => polls::view(&self.polls),
            Page::Notifications => {
                notifications::view(&self.notifications, self.notifications_mentions)
            }
            Page::Extensions => extensions_view(),
            Page::Member(user) => match self.members.iter().find(|m| &m.id == user) {
                Some(member) => {
                    let actions = member::Actions {
                        is_self: self.is_self(&member.id),
                        can_moderate: self.can_moderate(member),
                        own_power: self.power_editor(member),
                        confirm: self.confirm.as_ref().filter(|c| c.user() == &member.id),
                        reason: self.reason.as_str(),
                        failed: self.failed,
                        ignored: self.is_ignored(&member.id),
                        ignore_busy: self.ignoring.is_some(),
                    };
                    member::view(member, actions)
                }
                None => people::view(&self.people, self.filter.as_str()),
            },
        };
        column![card_header(self.page_title(), self.has_back()), page]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// The title of the page, in the card header. A member's page is titled with the member's
    /// name (the people list when the member is not listed any more).
    fn page_title(&self) -> String {
        match &self.page {
            Page::Summary => t!("w6-room-info"),
            Page::People => t!("w6-panel-people"),
            Page::Member(user) => match self.members.iter().find(|m| &m.id == user) {
                Some(member) => streamer::name(display_name(member)).into_owned(),
                None => t!("w6-panel-people"),
            },
            Page::Pinned => t!("w6-panel-pinned"),
            Page::Threads => t!("w11-panel-threads"),
            Page::Files => t!("w11-panel-files"),
            Page::Polls => t!("w11-panel-polls"),
            Page::Notifications => t!("w11-notif-title"),
            Page::Extensions => t!("w6-panel-extensions"),
        }
    }

    /// Whether the card header shows a back button: every page but the summary has one.
    fn has_back(&self) -> bool {
        self.page != Page::Summary
    }

    /// Opens the pinned messages and queues the list of the room. A new open replaces the request
    /// of the previous one.
    fn open_pinned(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.pinned.open(request);
        self.failed = false;
        self.set_page(Page::Pinned);
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetPinnedEvents { request, room }));
    }

    /// The pins of `room` changed: when the pinned page of that room is open, its list is asked
    /// again under a request of its own.
    pub fn pins_changed(&mut self, room: &RoomId) {
        if self.page != Page::Pinned || self.room_id.as_ref() != Some(room) {
            return;
        }
        let request = RequestId::next();
        self.pinned.reload(request);
        self.outbox.push(Command::Rooms(RoomsCmd::GetPinnedEvents {
            request,
            room: room.clone(),
        }));
    }

    /// Opens the threads of the room, first page. A new open replaces the request of the previous
    /// one.
    fn open_threads(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.threads.open(request);
        self.set_page(Page::Threads);
        self.outbox
            .push(Command::Timeline(TimelineCmd::ListThreads {
                request,
                room,
                from: None,
                filter: self.thread_filter,
            }));
    }

    /// Asks the next page of threads, or retries the failed one: both start from the token of the
    /// last answer.
    fn load_more_threads(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if let Some(from) = self.threads.load_more(request) {
            self.outbox
                .push(Command::Timeline(TimelineCmd::ListThreads {
                    request,
                    room,
                    from: Some(from),
                    filter: self.thread_filter,
                }));
        }
    }

    /// Shows the threads of `filter`. A change starts the first page again with that filter; the
    /// same filter does nothing.
    fn set_thread_filter(&mut self, filter: ThreadFilter) {
        if self.thread_filter == filter {
            return;
        }
        self.thread_filter = filter;
        self.open_threads();
    }

    /// Clears the unread mark of the thread rooted on `root` in the list: it is opened.
    fn clear_thread_unread(&mut self, root: &EventId) {
        self.threads.update_rows(|thread| {
            (thread.event == *root && thread.unread).then(|| ThreadRoot {
                unread: false,
                ..thread.clone()
            })
        });
    }

    /// Opens the files of the room, first page. A new open replaces the request of the previous
    /// one.
    fn open_files(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.files.open(request);
        self.set_page(Page::Files);
        self.outbox.push(Command::Timeline(TimelineCmd::ListFiles {
            request,
            room,
            from: None,
        }));
    }

    /// Asks the next page of files, or retries the failed one: both start from the token of the
    /// last answer.
    fn load_more_files(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if let Some(from) = self.files.load_more(request) {
            self.outbox.push(Command::Timeline(TimelineCmd::ListFiles {
                request,
                room,
                from: Some(from),
            }));
        }
    }

    /// Opens the polls of the room sent in the past 30 days, first page. A new open replaces the
    /// request of the previous one.
    fn open_polls(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.polls.open(request);
        self.set_page(Page::Polls);
        self.outbox
            .push(Command::Timeline(TimelineCmd::GetPollHistory {
                request,
                room,
                days: polls::HISTORY_DAYS,
                from: None,
            }));
    }

    /// Asks the next page of polls, or retries the failed one: both start from the token of the
    /// last answer.
    fn load_more_polls(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if let Some(from) = self.polls.load_more(request) {
            self.outbox
                .push(Command::Timeline(TimelineCmd::GetPollHistory {
                    request,
                    room,
                    days: self.polls.days(),
                    from: Some(from),
                }));
        }
    }

    /// Asks the polls of the room over one more 30 days, first page. The rows stay until that
    /// answer replaces them. Does nothing unless the window is at its end.
    fn widen_polls(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if let Some(days) = self.polls.widen(request) {
            self.outbox
                .push(Command::Timeline(TimelineCmd::GetPollHistory {
                    request,
                    room,
                    days,
                    from: None,
                }));
        }
    }

    /// Asks to open the poll `event` of the list. A poll of the main timeline opens in the room
    /// at its event. A poll in a thread opens the thread it is in: the thread view does not focus
    /// the poll yet.
    fn open_poll(&mut self, event: EventId) {
        let Some(poll) = self.polls.find(&event) else {
            return;
        };
        let intent = match (&poll.thread, self.room_id.clone()) {
            (Some(root), _) => Intent::OpenThread(root.clone()),
            (None, Some(room)) => Intent::OpenEvent {
                room,
                event: poll.event.clone(),
            },
            (None, None) => return,
        };
        self.intents.push(intent);
    }

    /// Opens the notifications of the account, first page. A new open replaces the request of the
    /// previous one. Not tied to the open room.
    fn open_notifications(&mut self) {
        let request = RequestId::next();
        self.notifications.open(request);
        self.set_page(Page::Notifications);
        self.outbox
            .push(Command::Rooms(RoomsCmd::ListNotifications {
                request,
                from: None,
                only_highlight: self.notifications_mentions,
            }));
    }

    /// Sets the notifications filter. A change starts the list again with its first page, for
    /// the new filter; the same value sends nothing.
    fn set_notifications_filter(&mut self, mentions: bool) {
        if self.notifications_mentions == mentions {
            return;
        }
        self.notifications_mentions = mentions;
        self.open_notifications();
    }

    /// Asks the next page of notifications, or retries the failed one: both start from the token
    /// of the last answer, with the current filter.
    fn load_more_notifications(&mut self) {
        let request = RequestId::next();
        if let Some(from) = self.notifications.load_more(request) {
            self.outbox
                .push(Command::Rooms(RoomsCmd::ListNotifications {
                    request,
                    from: Some(from),
                    only_highlight: self.notifications_mentions,
                }));
        }
    }

    /// Asks to open the room of the notification at `index` of the list, at its event.
    fn open_notification(&mut self, index: usize) {
        if let Some(entry) = self.notifications.rows().get(index) {
            self.intents.push(Intent::OpenEvent {
                room: entry.room.clone(),
                event: entry.event.clone(),
            });
        }
    }

    /// Ignores `user` (`ignore`) or stops ignoring them. One at a time: while one is in flight,
    /// the ignore buttons are disabled. We cannot ignore ourselves.
    fn set_ignored(&mut self, user: UserId, ignore: bool) {
        if self.ignoring.is_some() || self.is_self(&user) {
            return;
        }
        if !self.members.iter().any(|member| member.id == user) {
            return;
        }
        let request = RequestId::next();
        self.failed = false;
        self.ignoring = Some(IgnoreAction {
            request,
            user: user.clone(),
        });
        let command = if ignore {
            RoomsCmd::IgnoreUser { request, user }
        } else {
            RoomsCmd::UnignoreUser { request, user }
        };
        self.outbox.push(Command::Rooms(command));
    }

    /// Asks the core for the list of ignored users. Its answer is taken only when it is the last
    /// one asked.
    fn refresh_ignored(&mut self) {
        let request = RequestId::next();
        self.ignored_request = Some(request);
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetIgnoredUsers { request }));
    }

    /// Ends the ignore or unignore sent as `request`, when it is ours. Returns whether it was.
    fn release_ignore(&mut self, request: RequestId) -> bool {
        match &self.ignoring {
            Some(action) if action.request == request => {
                self.ignoring = None;
                true
            }
            _ => false,
        }
    }

    /// Whether `user` is the own user.
    fn is_self(&self, user: &UserId) -> bool {
        self.own_user.as_ref() == Some(user)
    }

    /// Removes the row of a pinned message at once, and sends the unpin.
    fn unpin(&mut self, event: EventId) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if !self.pinned.unpin(request, &event) {
            return;
        }
        self.track_as(request);
        self.outbox.push(Command::Rooms(RoomsCmd::UnpinEvent {
            request,
            room,
            event,
        }));
    }

    /// Asks for the confirmation of a kick or a ban of `user`, when the own power allows it. The
    /// reason starts empty.
    fn ask(&mut self, user: UserId, confirm: fn(UserId) -> Confirm) {
        let allowed = self
            .members
            .iter()
            .find(|member| member.id == user)
            .is_some_and(|target| self.can_moderate(target));
        if allowed {
            self.confirm = Some(confirm(user));
            self.reason.clear();
        }
    }

    /// Shows `page`. The kick or ban waiting for its confirmation belongs to the page it was asked
    /// on, so it is dropped.
    fn set_page(&mut self, page: Page) {
        self.cancel_confirm();
        self.page = page;
        if self.page == Page::People {
            self.refresh_people();
        }
    }

    /// Drops the kick or ban waiting for its confirmation, and its reason.
    fn cancel_confirm(&mut self) {
        self.confirm = None;
        self.reason.clear();
    }

    /// Sends a kick or a ban of `user`, when the own power allows it.
    fn moderate(
        &mut self,
        user: UserId,
        command: impl FnOnce(RequestId, RoomId, UserId) -> RoomsCmd,
    ) {
        let Some(target) = self.members.iter().find(|m| m.id == user) else {
            return;
        };
        if !self.can_moderate(target) {
            return;
        }
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = self.track();
        self.outbox
            .push(Command::Rooms(command(request, room, user)));
    }

    /// Sets the power level of `user` to `level`, when we may change it, the level is at most
    /// ours, and it differs from the current one.
    fn set_power(&mut self, user: UserId, level: i64) {
        let Some(target) = self.members.iter().find(|m| m.id == user) else {
            return;
        };
        let Some(own) = self.power_editor(target) else {
            return;
        };
        if level > own || target.power_level == level {
            return;
        }
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = self.track();
        self.outbox
            .push(Command::Rooms(RoomsCmd::SetUserPowerLevel {
                request,
                room,
                user,
                level,
            }));
    }

    /// A fresh request, remembered so that its error is shown. Starting a request clears the
    /// previous error.
    fn track(&mut self) -> RequestId {
        let request = RequestId::next();
        self.track_as(request);
        request
    }

    /// Remembers `request` so that its error is shown, and clears the previous error.
    fn track_as(&mut self, request: RequestId) {
        self.pending.insert(request);
        self.failed = false;
    }

    /// Whether `user` is in the people list (joined or invited).
    fn is_listed(&self, user: &UserId) -> bool {
        self.members
            .iter()
            .any(|member| &member.id == user && listed(member.state))
    }

    /// Goes back to the people list when the member on the member page has left the list (left,
    /// banned, or removed from the room).
    fn leave_departed_member(&mut self) {
        let departed = match &self.page {
            Page::Member(user) => !self.is_listed(user),
            Page::Summary
            | Page::People
            | Page::Pinned
            | Page::Threads
            | Page::Files
            | Page::Polls
            | Page::Notifications
            | Page::Extensions => false,
        };
        if departed {
            self.page = Page::People;
            self.cancel_confirm();
        }
    }

    /// Whether the own user may kick or ban `target`: the target is still in the room (joined or
    /// invited), we are a moderator, our power is above theirs, and it is not us.
    fn can_moderate(&self, target: &Member) -> bool {
        let Some(own) = self.own_user.as_ref() else {
            return false;
        };
        if own == &target.id || !listed(target.state) {
            return false;
        }
        self.members
            .iter()
            .find(|member| &member.id == own)
            .is_some_and(|me| {
                me.power_level >= MODERATOR_POWER && me.power_level > target.power_level
            })
    }

    /// Our power level, when we may change the power level of `target`: it is not us, and our
    /// level is above theirs. `None` otherwise.
    fn power_editor(&self, target: &Member) -> Option<i64> {
        let own = self.own_user.as_ref()?;
        if own == &target.id {
            return None;
        }
        let me = self.members.iter().find(|member| &member.id == own)?;
        (me.power_level > target.power_level).then_some(me.power_level)
    }

    /// The number of joined members.
    fn joined_count(&self) -> usize {
        self.members
            .iter()
            .filter(|member| member.state == MemberState::Joined)
            .count()
    }

    /// Rebuilds the rows of the people list from the members and the filter. Only while the
    /// People page is shown: the rows are rebuilt again when it opens.
    fn refresh_people(&mut self) {
        if self.page != Page::People {
            return;
        }
        let people = people_of(&self.members, &self.filter);
        self.people.reset(&people);
    }

    /// Routes a message of one of the virtualised lists to that list.
    fn list_update(&mut self, kind: Kind, message: virtual_list::Message) -> Task<Message> {
        let task = match kind {
            Kind::People => self.people.update(message),
            Kind::Pinned => self.pinned.update(message),
            Kind::Threads => self.threads.update(message),
            Kind::Files => self.files.update(message),
            Kind::Polls => self.polls.update(message),
            Kind::Notifications => self.notifications.update(message),
        };
        task.map(move |message| Message::List(kind, message))
    }
}

/// The rows of the people list: the joined members, then the invited ones, the ones matching
/// the filter only. The filter is lowercased once here, not per row.
fn people_of<'a>(members: &'a [Member], filter: &str) -> Vec<&'a Member> {
    let needle = filter.to_lowercase();
    let mut rows: Vec<&Member> = members
        .iter()
        .filter(|member| member.state == MemberState::Joined && matches_filter(member, &needle))
        .collect();
    rows.extend(
        members.iter().filter(|member| {
            member.state == MemberState::Invited && matches_filter(member, &needle)
        }),
    );
    rows
}

/// Whether a member is in the people list.
fn listed(state: MemberState) -> bool {
    matches!(state, MemberState::Joined | MemberState::Invited)
}

/// Whether the member's display name or user ID contains `needle`, ignoring the case. `needle`
/// is already lowercase; an empty one matches everyone.
fn matches_filter(member: &Member, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    member.id.as_str().to_lowercase().contains(needle)
        || display_name(member).to_lowercase().contains(needle)
}

/// The name shown for a member: the display name, or the user ID when it has none.
fn display_name(member: &Member) -> &str {
    member
        .display_name
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or(member.id.as_str())
}

/// The power label of a level: "Admin" from 100, "Moderator" from 50, none below.
fn power_label(level: i64) -> Option<String> {
    if level >= ADMIN_POWER {
        Some(t!("w6-panel-power-admin"))
    } else if level >= MODERATOR_POWER {
        Some(t!("w6-panel-power-moderator"))
    } else {
        None
    }
}

/// The card header of the panel: a bar of 64 px with the back button (every page but the
/// summary), the title of the page and the close button, over a 1 px rule. The buttons are
/// Element's round icon buttons.
fn card_header<'a>(title: String, back: bool) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let mut bar = row![].spacing(tokens.space.x3).align_y(Vertical::Center);
    if back {
        bar = bar.push(icon::round_icon_button_labelled(
            Icon::ChevronLeft,
            IconButtonSize::Small,
            Some(Message::Back),
            &t!("w6-panel-back"),
            Position::Bottom,
        ));
    }
    let bar = bar
        .push(
            text(title)
                .size(tokens.font.size_heading_sm)
                .font(fonts::weight(tokens.font.weight_semibold))
                .color(colors.text_primary)
                .wrapping(iced::widget::text::Wrapping::None)
                .width(Length::Fill),
        )
        .push(icon::round_icon_button_labelled(
            Icon::Close,
            IconButtonSize::Small,
            Some(Message::Close),
            &t!("w5-action-close"),
            Position::Bottom,
        ));
    let bar = container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(HEADER_HEIGHT - RULE_THICKNESS))
        .padding(Padding::from([0.0, tokens.space.x4]))
        .align_y(Vertical::Center);
    let rule_colour = colors.separator_primary;
    let rule = container(
        space()
            .width(Length::Fill)
            .height(Length::Fixed(RULE_THICKNESS)),
    )
    .width(Length::Fill)
    .style(move |_: &iced::Theme| container::Style {
        background: Some(Background::Color(rule_colour)),
        ..container::Style::default()
    });
    column![bar, rule].width(Length::Fill).into()
}

/// The extensions page: a placeholder until the extensions exist.
fn extensions_view<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let page = text(t!("w6-panel-extensions-placeholder"))
        .size(tokens.font.size_body_md)
        .color(colors.text_secondary);
    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

/// Whether `item` is the last of `items`, by address: the row closure of a virtual list gets no
/// index, so the separator under each row but the last one is decided this way. It holds because
/// the closure gets references into the same `items` buffer (zero-sized `T` is not supported: all
/// zero-sized items share one address).
fn is_last<T>(items: &[T], item: &T) -> bool {
    items.last().is_some_and(|last| std::ptr::eq(last, item))
}

/// A row of a list, with the separator and the gap under it unless it is the last row. The gap
/// is padding: the virtual list stacks its rows without spacing.
fn divided<'a>(row: Element<'a, Message>, last: bool) -> Element<'a, Message> {
    if last {
        return row;
    }
    let tokens = theme::active();
    column![row, separator::horizontal()]
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .padding(Padding::ZERO.bottom(tokens.space.x2))
        .into()
}

/// The end of a paginated list: the page in flight (once there are rows), the failure of the
/// page asked with its retry, or the button of the next page. `open` starts the list again and
/// `more` asks the next page; a failed first page is retried with `open`, a failed next page with
/// `more`. `None` when there is nothing to show.
fn paged_footer<'a, T>(
    list: &Paged<T>,
    failed_text: String,
    open: Message,
    more: Message,
) -> Option<Element<'a, Message>> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    if list.loading() {
        if list.rows().is_empty() {
            return None;
        }
        return Some(
            text(t!("w11-spaces-loading-more"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary)
                .into(),
        );
    }
    if list.failed() {
        let retry = if list.loaded() { more } else { open };
        let failure = error_text(failed_text);
        return Some(
            column![
                failure,
                button::secondary(&t!("w11-spaces-retry"), Some(retry)),
            ]
            .spacing(tokens.space.x2)
            .into(),
        );
    }
    if list.has_next() {
        return Some(button::secondary(&t!("w6-spaces-load-more"), Some(more)).into());
    }
    None
}

#[cfg(test)]
mod tests {
    use lattice_core::api::rooms::{Membership, PinnedEvent};
    use lattice_core::api::timeline::{FileInfo, MessageKind};
    use lattice_core::api::{Area, ErrorKind, MxcUri};

    use super::*;

    fn room(id: &str) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: "Design review".to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            is_dm: false,
            is_encrypted: true,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            membership: Membership::Joined,
            topic: None,
        }
    }

    fn member(id: &str, name: Option<&str>, power_level: i64, state: MemberState) -> Member {
        Member {
            id: UserId::from(id),
            display_name: name.map(str::to_owned),
            avatar: None,
            power_level,
            state,
        }
    }

    /// Alice (admin), Bob (moderator), Carol (no name), and Dave (invited).
    fn sample() -> Vec<Member> {
        vec![
            member(
                "@alice:lattice.test",
                Some("Alice"),
                100,
                MemberState::Joined,
            ),
            member("@bob:lattice.test", Some("Bob"), 50, MemberState::Joined),
            member("@carol:lattice.test", None, 0, MemberState::Joined),
            member("@dave:lattice.test", Some("Dave"), 0, MemberState::Invited),
        ]
    }

    /// A panel with room `!a:lattice.test` and `members`.
    fn panel(members: Vec<Member>) -> State {
        let mut state = State::default();
        state.set_room(
            Some(RoomId::from("!a:lattice.test")),
            Some(room("!a:lattice.test")),
        );
        state.on_members(ListDiff::Reset(members));
        state
    }

    /// The user IDs of the member rows of the people list, in order (section labels skipped).
    fn people_ids(state: &State) -> Vec<&str> {
        state
            .people
            .state()
            .items()
            .iter()
            .filter_map(|row| match row {
                people::Row::Member(member) => Some(member.id.as_str()),
                people::Row::Section(_) => None,
            })
            .collect()
    }

    fn pinned_event(event: &str, sender: &str, body: Option<&str>) -> PinnedEvent {
        PinnedEvent {
            event: EventId::from(event),
            sender: UserId::from(sender),
            body: body.map(str::to_owned),
            timestamp_ms: Some(1_700_000_000_000),
        }
    }

    /// The request of the `GetPinnedEvents` in the outbox.
    fn pinned_request(state: &mut State) -> RequestId {
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::GetPinnedEvents { request, .. })] => *request,
            other => panic!("expected one GetPinnedEvents, got {other:?}"),
        }
    }

    /// A panel on the pinned page, with two pinned events answered.
    fn pinned_panel() -> State {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPinned);
        let request = pinned_request(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request,
            events: vec![
                pinned_event("$one", "@bob:lattice.test", Some("First")),
                pinned_event("$two", "@carol:lattice.test", None),
            ],
        }));
        state
    }

    #[test]
    fn set_room_other_room_resets_page_and_members() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::Filter("bo".to_owned()));
        let _ = state.update(Message::OpenMember(UserId::from("@bob:lattice.test")));
        assert_eq!(state.page, Page::Member(UserId::from("@bob:lattice.test")));

        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );

        assert_eq!(state.page, Page::Summary);
        assert!(state.filter.is_empty());
        assert!(state.members().is_empty());
    }

    #[test]
    fn set_room_same_id_keeps_page_and_filter_and_updates_summary() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::Filter("bo".to_owned()));

        let mut renamed = room("!a:lattice.test");
        renamed.name = "Renamed".to_owned();
        state.set_room(Some(RoomId::from("!a:lattice.test")), Some(renamed));

        assert_eq!(state.page, Page::People);
        assert_eq!(state.filter, "bo");
        assert_eq!(state.members().len(), 4);
        assert_eq!(
            state.summary().map(|summary| summary.name.as_str()),
            Some("Renamed")
        );
    }

    #[test]
    fn set_room_without_summary_keeps_members_and_the_id() {
        let mut state = panel(sample());

        state.set_room(Some(RoomId::from("!a:lattice.test")), None);

        assert_eq!(state.members().len(), 4);
        assert!(state.summary().is_none());
        assert_eq!(state.room(), Some(&RoomId::from("!a:lattice.test")));
    }

    #[test]
    fn error_of_a_tracked_request_is_shown() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::AskKick(UserId::from("@carol:lattice.test")));
        let _ = state.update(Message::ConfirmAction);
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::KickUser { request, .. })] => *request,
            other => panic!("expected one KickUser, got {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.failed);
    }

    #[test]
    fn error_of_an_untracked_request_is_not_shown() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::AskKick(UserId::from("@carol:lattice.test")));
        let _ = state.update(Message::ConfirmAction);
        let _ = state.take_outbox();

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(RequestId::next()),
            kind: ErrorKind::Network,
        });
        assert!(!state.failed);

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: None,
            kind: ErrorKind::Network,
        });
        assert!(!state.failed);
    }

    #[test]
    fn moderate_refuses_a_member_who_left() {
        let mut members = sample();
        members.push(member(
            "@dan:lattice.test",
            Some("Dan"),
            0,
            MemberState::Left,
        ));
        let mut state = panel(members);
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let dan = UserId::from("@dan:lattice.test");

        let _ = state.update(Message::AskKick(dan.clone()));
        let _ = state.update(Message::AskBan(dan));
        let _ = state.update(Message::ConfirmAction);

        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn people_list_applies_member_diffs() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        assert_eq!(
            people_ids(&state),
            [
                "@alice:lattice.test",
                "@bob:lattice.test",
                "@carol:lattice.test",
                "@dave:lattice.test",
            ]
        );

        // Carol leaves the room: her row goes, the rest keep their order.
        state.on_members(ListDiff::Remove { index: 2 });
        assert_eq!(
            people_ids(&state),
            [
                "@alice:lattice.test",
                "@bob:lattice.test",
                "@dave:lattice.test",
            ]
        );

        // Eve joins: a joined member lands before the invited section.
        state.on_members(ListDiff::Insert {
            index: 3,
            value: member("@eve:lattice.test", Some("Eve"), 0, MemberState::Joined),
        });
        assert_eq!(
            people_ids(&state),
            [
                "@alice:lattice.test",
                "@bob:lattice.test",
                "@eve:lattice.test",
                "@dave:lattice.test",
            ]
        );
        let sections: Vec<MemberState> = state
            .people
            .state()
            .items()
            .iter()
            .filter_map(|row| match row {
                people::Row::Section(section) => Some(*section),
                people::Row::Member(_) => None,
            })
            .collect();
        assert_eq!(sections, [MemberState::Joined, MemberState::Invited]);
    }

    #[test]
    fn people_rebuild_with_equal_rows_keeps_generation() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let generation = state.people.list.generation();

        state.refresh_people();
        state.on_members(ListDiff::Set {
            index: 0,
            value: sample()[0].clone(),
        });
        assert_eq!(state.people.list.generation(), generation);

        // A real change does go through.
        state.on_members(ListDiff::Remove { index: 0 });
        assert_ne!(state.people.list.generation(), generation);
    }

    #[test]
    fn people_offset_is_zero_after_room_or_filter_change() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let generation = state.people.list.generation();
        let _ = state.people.list.update(virtual_list::Message::Measured {
            generation,
            index: 0,
            height: 40.0,
        });
        let _ = state.people.list.scroll_to(2);
        assert!(state.people.list.offset() > 0.0);

        let _ = state.update(Message::Filter("a".to_owned()));
        assert_eq!(state.people.list.offset(), 0.0);

        let _ = state.people.list.scroll_to(2);
        assert!(state.people.list.offset() > 0.0);
        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );
        assert_eq!(state.people.list.offset(), 0.0);
    }

    #[test]
    fn filter_matches_name_and_id() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);

        let _ = state.update(Message::Filter("ALI".to_owned()));
        assert_eq!(people_ids(&state), ["@alice:lattice.test"]);

        let _ = state.update(Message::Filter("bob:latt".to_owned()));
        assert_eq!(people_ids(&state), ["@bob:lattice.test"]);

        // A member without a display name matches on the user ID.
        let _ = state.update(Message::Filter("CAROL".to_owned()));
        assert_eq!(people_ids(&state), ["@carol:lattice.test"]);

        let _ = state.update(Message::Filter(String::new()));
        assert_eq!(people_ids(&state).len(), 4);
    }

    #[test]
    fn people_hides_banned_and_left() {
        let state_members = vec![
            member("@zed:lattice.test", Some("Zed"), 0, MemberState::Invited),
            member("@bob:lattice.test", Some("Bob"), 50, MemberState::Joined),
            member("@carol:lattice.test", Some("Carol"), 0, MemberState::Banned),
            member("@dan:lattice.test", Some("Dan"), 0, MemberState::Left),
            member("@erin:lattice.test", Some("Erin"), 0, MemberState::Knocking),
            member(
                "@alice:lattice.test",
                Some("Alice"),
                100,
                MemberState::Joined,
            ),
        ];
        let mut state = panel(state_members);
        let _ = state.update(Message::OpenPeople);

        // Joined first, then invited; banned, left and knocking members are not listed.
        assert_eq!(
            people_ids(&state),
            [
                "@bob:lattice.test",
                "@alice:lattice.test",
                "@zed:lattice.test"
            ]
        );
    }

    #[test]
    fn start_dm_pushes_create_dm() {
        let mut state = panel(sample());
        let bob = UserId::from("@bob:lattice.test");

        let _ = state.update(Message::StartDm(bob.clone()));

        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::CreateDm { user, .. })] => assert_eq!(user, &bob),
            other => panic!("expected one CreateDm, got {other:?}"),
        }
    }

    #[test]
    fn may_moderate_false_without_power() {
        let mut state = panel(sample());
        let bob = sample()[1].clone();

        // Carol has power 0: no kick or ban, and nothing is sent.
        state.set_own_user(Some(UserId::from("@carol:lattice.test")));
        assert!(!state.can_moderate(&bob));
        let _ = state.update(Message::AskKick(bob.id.clone()));
        let _ = state.update(Message::AskBan(bob.id.clone()));
        let _ = state.update(Message::ConfirmAction);
        assert!(state.take_outbox().is_empty());
        assert!(state.confirm.is_none());

        // Until the app tells us who we are, nothing is allowed either.
        state.set_own_user(None);
        assert!(!state.can_moderate(&sample()[2]));
    }

    #[test]
    fn may_moderate_true_with_higher_power() {
        let mut state = panel(sample());
        let alice = sample()[0].clone();
        let bob = sample()[1].clone();
        let carol = sample()[2].clone();
        state.set_own_user(Some(bob.id.clone()));

        // Bob (50) may act on Carol (0), not on Alice (100), nor on himself.
        assert!(state.can_moderate(&carol));
        assert!(!state.can_moderate(&alice));
        assert!(!state.can_moderate(&bob));

        let _ = state.update(Message::AskKick(carol.id.clone()));
        assert!(state.take_outbox().is_empty());
        let _ = state.update(Message::ConfirmAction);
        match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::KickUser {
                    room, user, reason, ..
                }),
            ] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(user, &carol.id);
                assert!(reason.is_none());
            }
            other => panic!("expected one KickUser, got {other:?}"),
        }

        let _ = state.update(Message::AskBan(carol.id.clone()));
        let _ = state.update(Message::ConfirmAction);
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::BanUser { user, .. })] => assert_eq!(user, &carol.id),
            other => panic!("expected one BanUser, got {other:?}"),
        }
    }

    #[test]
    fn kick_asks_confirm_before_sending() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::AskKick(carol.clone()));

        assert!(state.take_outbox().is_empty());
        assert_eq!(state.confirm, Some(Confirm::Kick(carol)));
    }

    #[test]
    fn kick_confirm_sends_trimmed_reason() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::AskKick(carol.clone()));
        let _ = state.update(Message::Reason("  spam  ".to_owned()));
        let _ = state.update(Message::ConfirmAction);

        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::KickUser { user, reason, .. })] => {
                assert_eq!(user, &carol);
                assert_eq!(reason.as_deref(), Some("spam"));
            }
            other => panic!("expected one KickUser, got {other:?}"),
        }
        assert!(state.confirm.is_none());
    }

    #[test]
    fn ban_confirm_empty_reason_is_none() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::AskBan(carol.clone()));
        let _ = state.update(Message::Reason("   ".to_owned()));
        let _ = state.update(Message::ConfirmAction);

        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::BanUser { user, reason, .. })] => {
                assert_eq!(user, &carol);
                assert!(reason.is_none());
            }
            other => panic!("expected one BanUser, got {other:?}"),
        }
    }

    #[test]
    fn back_cancels_confirm() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::OpenMember(carol.clone()));
        // The member page also asks the ignored users: not what this test is about.
        let _ = state.take_outbox();
        let _ = state.update(Message::AskKick(carol));
        let _ = state.update(Message::Reason("spam".to_owned()));

        let _ = state.update(Message::Back);
        let _ = state.update(Message::ConfirmAction);

        assert_eq!(state.page, Page::People);
        assert!(state.confirm.is_none());
        assert!(state.reason.is_empty());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn power_change_sends_set_user_power_level() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@alice:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::OpenMember(carol.clone()));
        // The member page also asks the ignored users: not what this test is about.
        let _ = state.take_outbox();

        let _ = state.update(Message::SetPower(carol.clone(), 50));

        match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::SetUserPowerLevel {
                    room, user, level, ..
                }),
            ] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(user, &carol);
                assert_eq!(*level, 50);
            }
            other => panic!("expected one SetUserPowerLevel, got {other:?}"),
        }
    }

    #[test]
    fn power_editor_only_for_members_below_us() {
        let mut members = sample();
        members[2].power_level = 50;
        let mut state = panel(members.clone());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = members[2].clone();

        // Carol is at our level: no dropdown.
        assert!(state.power_editor(&carol).is_none());
        // We are not editing ourselves either.
        assert!(state.power_editor(&members[1]).is_none());

        // Below us: the dropdown is there, with our level as the ceiling.
        let mut low = carol.clone();
        low.power_level = 0;
        assert_eq!(state.power_editor(&low), Some(50));
    }

    #[test]
    fn room_change_clears_pinned() {
        let mut state = pinned_panel();
        assert!(state.pinned().pinned_events().is_some());
        // A request of the old room, still pending.
        let _ = state.update(Message::StartDm(UserId::from("@bob:lattice.test")));
        let old = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::CreateDm { request, .. })] => *request,
            other => panic!("expected one CreateDm, got {other:?}"),
        };

        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );

        assert!(state.pinned().pinned_events().is_none());
        assert_eq!(state.page, Page::Summary);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(old),
            kind: ErrorKind::Network,
        });
        assert!(!state.failed, "the pending requests were cleared");
    }

    #[test]
    fn open_pinned_queues_get_pinned_events() {
        let mut state = panel(sample());

        let _ = state.update(Message::OpenPinned);

        assert_eq!(state.page, Page::Pinned);
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::GetPinnedEvents { room, .. })] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
            }
            other => panic!("expected one GetPinnedEvents, got {other:?}"),
        }
    }

    #[test]
    fn pin_change_asks_again_while_the_pinned_page_is_open() {
        let mut state = pinned_panel();
        let _ = state.update(Message::OpenPinned);
        let before = pinned_request(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: before,
            events: vec![pinned_event("$one", "@bob:lattice.test", Some("First"))],
        }));

        state.pins_changed(&RoomId::from("!a:lattice.test"));

        let after = pinned_request(&mut state);
        assert_ne!(after, before);
        assert!(
            state.pinned().pinned_events().is_some(),
            "the rows stay until the new answer"
        );
        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: after,
            events: Vec::new(),
        }));
        assert!(
            state
                .pinned()
                .pinned_events()
                .is_some_and(|rows| rows.is_empty())
        );
    }

    #[test]
    fn pin_change_is_ignored_off_the_pinned_page_or_for_another_room() {
        let mut state = panel(sample());
        state.pins_changed(&RoomId::from("!a:lattice.test"));
        assert!(state.take_outbox().is_empty());

        let _ = state.update(Message::OpenPinned);
        state.take_outbox();
        state.pins_changed(&RoomId::from("!b:lattice.test"));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn pinned_answer_for_other_request_ignored() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPinned);
        let request = pinned_request(&mut state);
        let events = vec![pinned_event("$one", "@bob:lattice.test", Some("First"))];

        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: RequestId::next(),
            events: events.clone(),
        }));
        assert!(state.pinned().pinned_events().is_none());

        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents { request, events }));
        assert_eq!(
            state.pinned().pinned_events().map(|rows| rows.len()),
            Some(1)
        );
    }

    #[test]
    fn pinned_reopen_ignores_first_answer() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPinned);
        let first = pinned_request(&mut state);
        let _ = state.update(Message::OpenPinned);
        let second = pinned_request(&mut state);

        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: first,
            events: vec![pinned_event("$one", "@bob:lattice.test", Some("First"))],
        }));
        assert!(state.pinned().pinned_events().is_none());

        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: second,
            events: vec![
                pinned_event("$one", "@bob:lattice.test", Some("First")),
                pinned_event("$two", "@carol:lattice.test", None),
            ],
        }));
        assert_eq!(
            state.pinned().pinned_events().map(|rows| rows.len()),
            Some(2)
        );
    }

    #[test]
    fn pinned_answer_after_room_switch_ignored() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPinned);
        let old = pinned_request(&mut state);

        // A, then B, then A again: the request of the first visit to A is stale.
        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );
        state.set_room(
            Some(RoomId::from("!a:lattice.test")),
            Some(room("!a:lattice.test")),
        );
        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: old,
            events: vec![pinned_event("$one", "@bob:lattice.test", Some("First"))],
        }));

        assert!(state.pinned().pinned_events().is_none());
    }

    #[test]
    fn pinned_click_opens_event() {
        let mut state = pinned_panel();
        let _ = state.update(Message::OpenPinnedEvent(EventId::from("$two")));
        match state.take_intents().as_slice() {
            [Intent::OpenEvent { room, event }] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(event, &EventId::from("$two"));
            }
            other => panic!("expected one OpenEvent, got {other:?}"),
        }
    }

    #[test]
    fn unpin_removes_row_and_sends_unpin() {
        let mut state = pinned_panel();

        let _ = state.update(Message::Unpin(EventId::from("$one")));

        let events = state.pinned().pinned_events().expect("the list is loaded");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event, EventId::from("$two"));
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { event, .. })] => {
                assert_eq!(event, &EventId::from("$one"));
            }
            other => panic!("expected one UnpinEvent, got {other:?}"),
        }
    }

    /// The event IDs of the rows of the pinned list, as the list shows them.
    fn pinned_row_ids(state: &State) -> Vec<EventId> {
        state
            .pinned
            .state()
            .items()
            .iter()
            .map(|row| row.event.clone())
            .collect()
    }

    #[test]
    fn pinned_rows_follow_unpin_and_failure() {
        let mut state = pinned_panel();
        assert_eq!(
            pinned_row_ids(&state),
            [EventId::from("$one"), EventId::from("$two")]
        );

        let _ = state.update(Message::Unpin(EventId::from("$one")));
        assert_eq!(pinned_row_ids(&state), [EventId::from("$two")]);
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(
            pinned_row_ids(&state),
            [EventId::from("$one"), EventId::from("$two")]
        );
    }

    #[test]
    fn pinned_rows_follow_unpin_done() {
        let mut state = pinned_panel();
        let _ = state.update(Message::Unpin(EventId::from("$two")));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };

        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        assert_eq!(pinned_row_ids(&state), [EventId::from("$one")]);
    }

    #[test]
    fn unpin_error_restores_row() {
        let mut state = pinned_panel();
        let _ = state.update(Message::Unpin(EventId::from("$one")));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        let events = state.pinned().pinned_events().expect("the list is loaded");
        let ids: Vec<EventId> = events.iter().map(|row| row.event.clone()).collect();
        assert_eq!(ids, [EventId::from("$one"), EventId::from("$two")]);
        assert!(state.failed);
    }

    #[test]
    fn unpin_errors_out_of_order_restore_pin_order() {
        let mut state = pinned_panel();
        let _ = state.update(Message::Unpin(EventId::from("$one")));
        let first = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };
        let _ = state.update(Message::Unpin(EventId::from("$two")));
        let second = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };

        // The second unpin fails first: $two comes back, $one is still hidden.
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(second),
            kind: ErrorKind::Network,
        });
        let ids: Vec<EventId> = state
            .pinned()
            .pinned_events()
            .expect("the list is loaded")
            .iter()
            .map(|row| row.event.clone())
            .collect();
        assert_eq!(ids, [EventId::from("$two")]);

        // Then the first one fails: both rows are back, in pin order.
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(first),
            kind: ErrorKind::Network,
        });
        let ids: Vec<EventId> = state
            .pinned()
            .pinned_events()
            .expect("the list is loaded")
            .iter()
            .map(|row| row.event.clone())
            .collect();
        assert_eq!(ids, [EventId::from("$one"), EventId::from("$two")]);
    }

    #[test]
    fn unpin_error_after_room_switch_does_not_fail() {
        let mut state = pinned_panel();
        let _ = state.update(Message::Unpin(EventId::from("$one")));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };
        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(!state.failed);
    }

    #[test]
    fn close_pushes_close_intent() {
        let mut state = panel(sample());

        let _ = state.update(Message::Close);

        match state.take_intents().as_slice() {
            [Intent::Close] => {}
            other => panic!("expected one Close, got {other:?}"),
        }
    }

    #[test]
    fn summary_page_title_is_room_info() {
        let state = panel(sample());

        assert_eq!(state.page_title(), "Room info");
        assert!(!state.has_back());
    }

    #[test]
    fn every_sub_page_has_back_to_the_summary() {
        for open in [
            Message::OpenPeople,
            Message::OpenPinned,
            Message::OpenThreads,
            Message::OpenFiles,
            Message::OpenNotifications,
            Message::OpenExtensions,
        ] {
            let mut state = panel(sample());
            let _ = state.update(open);
            assert!(state.has_back(), "{:?} has no back", state.page);

            let _ = state.update(Message::Back);
            assert_eq!(state.page, Page::Summary);
        }
    }

    #[test]
    fn member_page_has_back() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::OpenMember(UserId::from("@bob:lattice.test")));

        assert!(state.has_back());
        assert_eq!(state.page_title(), "Bob");
    }

    #[test]
    fn settings_row_emits_open_settings() {
        let mut state = panel(sample());

        let _ = state.update(Message::OpenSettings);

        match state.take_intents().as_slice() {
            [Intent::OpenSettings(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
            other => panic!("expected one OpenSettings, got {other:?}"),
        }
    }

    #[test]
    fn share_room_row_emits_share_room() {
        let mut state = panel(sample());

        let _ = state.update(Message::ShareRoom);

        match state.take_intents().as_slice() {
            [Intent::ShareRoom(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
            other => panic!("expected one ShareRoom, got {other:?}"),
        }
    }

    #[test]
    fn report_room_row_emits_report_room() {
        let mut state = panel(sample());

        let _ = state.update(Message::ReportRoom);

        match state.take_intents().as_slice() {
            [Intent::ReportRoom(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
            other => panic!("expected one ReportRoom, got {other:?}"),
        }
    }

    #[test]
    fn report_user_emits_report_user() {
        let mut state = panel(sample());
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::ReportUser(carol.clone()));

        match state.take_intents().as_slice() {
            [Intent::ReportUser(user)] => assert_eq!(user, &carol),
            other => panic!("expected one ReportUser, got {other:?}"),
        }
    }

    #[test]
    fn copy_link_row_emits_copy_room_link() {
        let mut state = panel(sample());

        let _ = state.update(Message::CopyLink);

        match state.take_intents().as_slice() {
            [Intent::CopyRoomLink(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
            other => panic!("expected one CopyRoomLink, got {other:?}"),
        }
    }

    #[test]
    fn copy_user_id_emits_copy_user_id() {
        let mut state = panel(sample());
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::CopyUserId(carol.clone()));

        match state.take_intents().as_slice() {
            [Intent::CopyUserId(user)] => assert_eq!(user, &carol),
            other => panic!("expected one CopyUserId, got {other:?}"),
        }
    }

    #[test]
    fn invite_pushes_intent() {
        let mut state = panel(sample());

        let _ = state.update(Message::Invite);

        match state.take_intents().as_slice() {
            [Intent::Invite(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
            other => panic!("expected one Invite, got {other:?}"),
        }
    }

    #[test]
    fn member_removed_falls_back_to_people() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let bob = UserId::from("@bob:lattice.test");
        let _ = state.update(Message::OpenMember(bob.clone()));
        assert_eq!(state.page, Page::Member(bob.clone()));

        // Bob is at index 1 of the member list.
        state.on_members(ListDiff::Remove { index: 1 });
        assert_eq!(state.page, Page::People);

        // A member who leaves (state change, still in the list) also falls back.
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::OpenMember(bob.clone()));
        state.on_members(ListDiff::Set {
            index: 1,
            value: member("@bob:lattice.test", Some("Bob"), 50, MemberState::Left),
        });
        assert_eq!(state.page, Page::People);
    }

    /// A thread root with a body and no replies.
    fn thread_root(event: &str, sender: &str, body: &str) -> ThreadRoot {
        ThreadRoot {
            event: EventId::from(event),
            sender: UserId::from(sender),
            body: Some(body.to_owned()),
            timestamp_ms: Some(1_700_000_000_000),
            replies: None,
            latest_sender: None,
            latest_body: None,
            latest_event: None,
            latest_timestamp_ms: None,
            unread: false,
        }
    }

    /// A file message with a source and a name.
    fn room_file(event: &str, name: &str) -> RoomFile {
        RoomFile {
            event: EventId::from(event),
            sender: UserId::from("@bob:lattice.test"),
            timestamp_ms: Some(1_700_000_000_000),
            body: name.to_owned(),
            kind: MessageKind::File(FileInfo {
                source: MediaRef {
                    uri: MxcUri::from(format!("mxc://example.org/{name}").as_str()),
                    source_json: "{}".to_owned(),
                },
                filename: Some(name.to_owned()),
                size: None,
                mimetype: None,
            }),
        }
    }

    /// The request and the token of the `ListThreads` in the outbox.
    fn threads_command(state: &mut State) -> (RequestId, Option<String>) {
        match state.take_outbox().as_slice() {
            [Command::Timeline(TimelineCmd::ListThreads { request, from, .. })] => {
                (*request, from.clone())
            }
            other => panic!("expected one ListThreads, got {other:?}"),
        }
    }

    /// The request and the token of the `ListFiles` in the outbox.
    fn files_command(state: &mut State) -> (RequestId, Option<String>) {
        match state.take_outbox().as_slice() {
            [Command::Timeline(TimelineCmd::ListFiles { request, from, .. })] => {
                (*request, from.clone())
            }
            other => panic!("expected one ListFiles, got {other:?}"),
        }
    }

    /// Answers a threads request of room `!a:lattice.test`.
    fn answer_threads(
        state: &mut State,
        request: RequestId,
        threads: Vec<ThreadRoot>,
        next: Option<&str>,
    ) {
        state.on_event(&Event::Timeline(TimelineEvt::Threads {
            request,
            room: RoomId::from("!a:lattice.test"),
            threads,
            next: next.map(str::to_owned),
        }));
    }

    /// Answers a files request of room `!a:lattice.test`.
    fn answer_files(
        state: &mut State,
        request: RequestId,
        files: Vec<RoomFile>,
        next: Option<&str>,
    ) {
        state.on_event(&Event::Timeline(TimelineEvt::Files {
            request,
            room: RoomId::from("!a:lattice.test"),
            files,
            next: next.map(str::to_owned),
        }));
    }

    #[test]
    fn open_threads_sends_first_page() {
        let mut state = panel(sample());

        let _ = state.update(Message::OpenThreads);

        assert_eq!(state.page, Page::Threads);
        let (_, from) = threads_command(&mut state);
        assert_eq!(from, None);
    }

    #[test]
    fn threads_answer_fills_list_and_next() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);

        answer_threads(
            &mut state,
            request,
            vec![
                thread_root("$t1", "@alice:lattice.test", "First"),
                thread_root("$t2", "@bob:lattice.test", "Second"),
            ],
            Some("tok-1"),
        );

        assert_eq!(state.threads().rows().len(), 2);
        assert!(state.threads().loaded());
        assert!(!state.threads().loading());
        assert!(state.threads().has_next());
    }

    #[test]
    fn threads_load_more_sends_from_token() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t1", "@alice:lattice.test", "First")],
            Some("tok-1"),
        );

        let _ = state.update(Message::LoadMoreThreads);

        let (next_request, from) = threads_command(&mut state);
        assert_eq!(from.as_deref(), Some("tok-1"));
        answer_threads(
            &mut state,
            next_request,
            vec![thread_root("$t2", "@bob:lattice.test", "Second")],
            None,
        );
        assert_eq!(state.threads().rows().len(), 2);
        assert!(!state.threads().has_next());
    }

    #[test]
    fn threads_load_more_hidden_at_end() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t1", "@alice:lattice.test", "First")],
            None,
        );

        let _ = state.update(Message::LoadMoreThreads);

        assert!(!state.threads().has_next());
        assert!(!state.threads().can_load_more());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn threads_answer_of_old_request_ignored() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (old, _) = threads_command(&mut state);
        // Opening again starts over: the first request is no longer the one awaited.
        let _ = state.update(Message::OpenThreads);
        let (current, _) = threads_command(&mut state);

        answer_threads(
            &mut state,
            old,
            vec![thread_root("$t1", "@alice:lattice.test", "Stale")],
            None,
        );
        assert!(state.threads().rows().is_empty());
        assert!(!state.threads().loaded());

        answer_threads(
            &mut state,
            current,
            vec![thread_root("$t2", "@bob:lattice.test", "Fresh")],
            None,
        );
        assert_eq!(state.threads().rows().len(), 1);
    }

    #[test]
    fn threads_error_shows_failed() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.threads().failed());
        assert!(!state.threads().loading());
        assert!(
            !state.failed,
            "the page's own error does not set the panel's"
        );
    }

    /// The request and the token of the `ListNotifications` in the outbox.
    fn notifications_command(state: &mut State) -> (RequestId, Option<String>) {
        match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::ListNotifications {
                    request,
                    from,
                    only_highlight: false,
                }),
            ] => (*request, from.clone()),
            other => panic!("expected one ListNotifications, got {other:?}"),
        }
    }

    /// A notification of room `!a:lattice.test`, sent by Bob.
    fn notification(event: &str, body: &str, read: bool) -> NotificationEntry {
        NotificationEntry {
            room: RoomId::from("!a:lattice.test"),
            room_name: "Design review".to_owned(),
            event: EventId::from(event),
            sender: UserId::from("@bob:lattice.test"),
            sender_name: "Bob".to_owned(),
            body: body.to_owned(),
            ts: 1_700_000_000_000,
            is_highlight: false,
            read,
        }
    }

    /// Answers a notifications request.
    fn answer_notifications(
        state: &mut State,
        request: RequestId,
        items: Vec<NotificationEntry>,
        next: Option<&str>,
    ) {
        state.on_event(&Event::Rooms(RoomsEvt::Notifications {
            request,
            items,
            next: next.map(str::to_owned),
        }));
    }

    #[test]
    fn open_notifications_sends_first_page() {
        let mut state = panel(sample());

        let _ = state.update(Message::OpenNotifications);

        assert_eq!(state.page, Page::Notifications);
        let (_, from) = notifications_command(&mut state);
        assert_eq!(from, None);
    }

    #[test]
    fn notifications_answer_appends_pages() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenNotifications);
        let (request, _) = notifications_command(&mut state);
        answer_notifications(
            &mut state,
            request,
            vec![
                notification("$n1", "First", false),
                notification("$n2", "Second", true),
            ],
            Some("tok-1"),
        );

        let _ = state.update(Message::LoadMoreNotifications);
        let (next_request, from) = notifications_command(&mut state);
        assert_eq!(from.as_deref(), Some("tok-1"));
        answer_notifications(
            &mut state,
            next_request,
            vec![notification("$n3", "Third", true)],
            None,
        );

        let bodies: Vec<&str> = state
            .notifications()
            .rows()
            .iter()
            .map(|entry| entry.body.as_str())
            .collect();
        assert_eq!(bodies, ["First", "Second", "Third"]);
        assert!(!state.notifications().has_next());
    }

    #[test]
    fn stale_notifications_answer_is_ignored() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenNotifications);
        let (old, _) = notifications_command(&mut state);
        // Opening again starts over: the first request is no longer the one awaited.
        let _ = state.update(Message::OpenNotifications);
        let (current, _) = notifications_command(&mut state);

        answer_notifications(
            &mut state,
            old,
            vec![notification("$old", "Stale", false)],
            None,
        );
        assert!(state.notifications().rows().is_empty());
        assert!(!state.notifications().loaded());

        answer_notifications(
            &mut state,
            current,
            vec![notification("$new", "Fresh", false)],
            None,
        );
        assert_eq!(state.notifications().rows().len(), 1);
    }

    #[test]
    fn open_notification_asks_to_open_event() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenNotifications);
        let (request, _) = notifications_command(&mut state);
        answer_notifications(
            &mut state,
            request,
            vec![
                notification("$one", "First", false),
                notification("$two", "Second", true),
            ],
            None,
        );

        let _ = state.update(Message::OpenNotification(1));

        match state.take_intents().as_slice() {
            [Intent::OpenEvent { room, event }] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(event, &EventId::from("$two"));
            }
            other => panic!("expected one OpenEvent, got {other:?}"),
        }
    }

    /// The request and the token of the `ListNotifications` in the outbox, asking the highlights.
    fn mentions_command(state: &mut State) -> (RequestId, Option<String>) {
        match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::ListNotifications {
                    request,
                    from,
                    only_highlight: true,
                }),
            ] => (*request, from.clone()),
            other => panic!("expected one highlight ListNotifications, got {other:?}"),
        }
    }

    /// A notification of room `!a:lattice.test` that highlights, sent by Bob.
    fn highlight(event: &str, body: &str) -> NotificationEntry {
        NotificationEntry {
            is_highlight: true,
            ..notification(event, body, false)
        }
    }

    #[test]
    fn notifications_filter_sends_highlight_only() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenNotifications);
        let (first, _) = notifications_command(&mut state);
        answer_notifications(
            &mut state,
            first,
            vec![notification("$n1", "First", false)],
            None,
        );

        let _ = state.update(Message::NotificationsFilter(true));

        assert!(state.notifications_mentions());
        assert!(state.notifications().rows().is_empty());
        assert!(state.notifications().loading());
        let (request, from) = mentions_command(&mut state);
        assert_eq!(from, None);

        // The answer of the list asked before the filter change is ignored.
        answer_notifications(
            &mut state,
            first,
            vec![notification("$stale", "Stale", false)],
            None,
        );
        assert!(state.notifications().rows().is_empty());

        answer_notifications(&mut state, request, vec![highlight("$m1", "Ping")], None);
        let bodies: Vec<&str> = state
            .notifications()
            .rows()
            .iter()
            .map(|entry| entry.body.as_str())
            .collect();
        assert_eq!(bodies, ["Ping"]);

        // Back to all: the list starts again without the filter.
        let _ = state.update(Message::NotificationsFilter(false));
        assert!(!state.notifications_mentions());
        let (_, from) = notifications_command(&mut state);
        assert_eq!(from, None);
    }

    #[test]
    fn notifications_load_more_keeps_filter() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenNotifications);
        let _ = state.take_outbox();
        let _ = state.update(Message::NotificationsFilter(true));
        let (request, _) = mentions_command(&mut state);
        answer_notifications(
            &mut state,
            request,
            vec![highlight("$m1", "Ping")],
            Some("tok-1"),
        );

        let _ = state.update(Message::LoadMoreNotifications);

        let (_, from) = mentions_command(&mut state);
        assert_eq!(from.as_deref(), Some("tok-1"));
    }

    #[test]
    fn notifications_same_filter_sends_nothing() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenNotifications);
        let _ = state.take_outbox();

        // The filter is already "all": setting it again changes nothing.
        let _ = state.update(Message::NotificationsFilter(false));
        assert!(state.take_outbox().is_empty());

        let _ = state.update(Message::NotificationsFilter(true));
        let _ = state.take_outbox();
        let _ = state.update(Message::NotificationsFilter(true));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn notifications_page_opens_without_a_room() {
        let mut state = State::default();

        let _ = state.update(Message::OpenNotifications);

        assert_eq!(state.page(), &Page::Notifications);
        assert!(state.room().is_none());
        let (_, from) = notifications_command(&mut state);
        assert_eq!(from, None);
    }

    #[test]
    fn open_files_sends_first_page() {
        let mut state = panel(sample());

        let _ = state.update(Message::OpenFiles);

        assert_eq!(state.page, Page::Files);
        let (_, from) = files_command(&mut state);
        assert_eq!(from, None);
    }

    #[test]
    fn files_answer_appends_pages() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenFiles);
        let (request, _) = files_command(&mut state);
        answer_files(
            &mut state,
            request,
            vec![room_file("$f1", "a.pdf"), room_file("$f2", "b.png")],
            Some("page-2"),
        );

        let _ = state.update(Message::LoadMoreFiles);
        let (next_request, from) = files_command(&mut state);
        assert_eq!(from.as_deref(), Some("page-2"));
        answer_files(
            &mut state,
            next_request,
            vec![room_file("$f3", "c.txt")],
            None,
        );

        let names: Vec<&str> = state
            .files()
            .rows()
            .iter()
            .map(|file| file.body.as_str())
            .collect();
        assert_eq!(names, ["a.pdf", "b.png", "c.txt"]);
        assert!(!state.files().has_next());
    }

    #[test]
    fn files_room_change_clears_list() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenFiles);
        let (request, _) = files_command(&mut state);
        answer_files(&mut state, request, vec![room_file("$f1", "a.pdf")], None);
        assert_eq!(state.files().rows().len(), 1);

        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );

        assert!(state.files().rows().is_empty());
        assert!(!state.files().loaded());
        assert_eq!(state.page, Page::Summary);
    }

    #[test]
    fn thread_row_click_intent_open_thread() {
        let mut state = panel(sample());

        let _ = state.update(Message::OpenThreadRoot(EventId::from("$t1")));

        match state.take_intents().as_slice() {
            [Intent::OpenThread(event)] => assert_eq!(event, &EventId::from("$t1")),
            other => panic!("expected one OpenThread, got {other:?}"),
        }
    }

    #[test]
    fn file_save_intent_carries_source() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenFiles);
        let (request, _) = files_command(&mut state);
        answer_files(
            &mut state,
            request,
            vec![room_file("$f1", "agenda.pdf")],
            None,
        );

        let _ = state.update(Message::SaveFile(EventId::from("$f1")));

        match state.take_intents().as_slice() {
            [Intent::SaveFile { source, name }] => {
                assert_eq!(name, "agenda.pdf");
                assert_eq!(source.uri.as_str(), "mxc://example.org/agenda.pdf");
            }
            other => panic!("expected one SaveFile, got {other:?}"),
        }
    }

    #[test]
    fn member_page_requests_ignored_users() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);

        let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));

        assert_eq!(
            state.page,
            Page::Member(UserId::from("@carol:lattice.test"))
        );
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::GetIgnoredUsers { .. })] => {}
            other => panic!("expected one GetIgnoredUsers, got {other:?}"),
        }
    }

    #[test]
    fn ignore_sends_command_and_refreshes_on_done() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::Ignore(carol.clone()));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::IgnoreUser { request, user })] => {
                assert_eq!(user, &carol);
                *request
            }
            other => panic!("expected one IgnoreUser, got {other:?}"),
        };

        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        let refresh = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::GetIgnoredUsers { request })] => *request,
            other => panic!("expected one GetIgnoredUsers, got {other:?}"),
        };

        state.on_event(&Event::Rooms(RoomsEvt::IgnoredUsers {
            request: refresh,
            users: vec![carol.clone()],
        }));
        assert!(state.is_ignored(&carol));
    }

    /// The filter and the token of the `ListThreads` in the outbox.
    fn threads_command_filter(state: &mut State) -> (ThreadFilter, Option<String>) {
        match state.take_outbox().as_slice() {
            [Command::Timeline(TimelineCmd::ListThreads { filter, from, .. })] => {
                (*filter, from.clone())
            }
            other => panic!("expected one ListThreads, got {other:?}"),
        }
    }

    #[test]
    fn thread_filter_mine_asks_the_first_page_with_mine() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t1", "@alice:lattice.test", "First")],
            Some("page-2"),
        );

        let _ = state.update(Message::ThreadFilter(ThreadFilter::Mine));

        assert_eq!(state.thread_filter, ThreadFilter::Mine);
        assert!(
            state.threads().rows().is_empty(),
            "rows kept on a filter change"
        );
        assert!(state.threads().loading());
        let (filter, from) = threads_command_filter(&mut state);
        assert_eq!(filter, ThreadFilter::Mine);
        assert_eq!(from, None);
    }

    #[test]
    fn thread_filter_same_does_nothing() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t1", "@alice:lattice.test", "First")],
            None,
        );

        let _ = state.update(Message::ThreadFilter(ThreadFilter::All));

        assert!(state.take_outbox().is_empty());
        assert_eq!(state.threads().rows().len(), 1);
        assert!(state.threads().loaded());
    }

    #[test]
    fn thread_filter_kept_by_load_more() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t1", "@alice:lattice.test", "First")],
            Some("page-2"),
        );
        let _ = state.update(Message::ThreadFilter(ThreadFilter::Mine));
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t2", "@bob:lattice.test", "Second")],
            Some("page-3"),
        );

        let _ = state.update(Message::LoadMoreThreads);

        let (filter, from) = threads_command_filter(&mut state);
        assert_eq!(filter, ThreadFilter::Mine);
        assert_eq!(from.as_deref(), Some("page-3"));
    }

    #[test]
    fn open_thread_root_clears_unread() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![
                ThreadRoot {
                    unread: true,
                    ..thread_root("$t1", "@alice:lattice.test", "First")
                },
                ThreadRoot {
                    unread: true,
                    ..thread_root("$t2", "@bob:lattice.test", "Second")
                },
            ],
            None,
        );

        let _ = state.update(Message::OpenThreadRoot(EventId::from("$t1")));

        let rows = state.threads().rows();
        assert!(!rows[0].unread);
        assert!(rows[1].unread, "another thread's mark cleared");
        assert_eq!(state.take_intents().len(), 1);
    }

    #[test]
    fn room_change_resets_thread_filter() {
        let mut state = panel(sample());
        let _ = state.update(Message::ThreadFilter(ThreadFilter::Mine));
        assert_eq!(state.thread_filter, ThreadFilter::Mine);

        state.set_room(Some(RoomId::from("!b:lattice.test")), None);

        assert_eq!(state.thread_filter, ThreadFilter::All);
    }

    #[test]
    fn threads_answer_for_other_room_ignored() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);

        state.on_event(&Event::Timeline(TimelineEvt::Threads {
            request,
            room: RoomId::from("!b:lattice.test"),
            threads: vec![thread_root("$t1", "@alice:lattice.test", "Elsewhere")],
            next: None,
        }));
        assert!(state.threads().rows().is_empty());
        assert!(state.threads().loading());

        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t2", "@bob:lattice.test", "Here")],
            None,
        );
        assert_eq!(state.threads().rows().len(), 1);
    }

    #[test]
    fn threads_pages_append_to_list() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![
                thread_root("$t1", "@alice:lattice.test", "First"),
                thread_root("$t2", "@bob:lattice.test", "Second"),
            ],
            Some("tok-1"),
        );

        let _ = state.update(Message::LoadMoreThreads);
        let (next_request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            next_request,
            vec![thread_root("$t3", "@carol:lattice.test", "Third")],
            None,
        );

        let bodies: Vec<&str> = state
            .threads()
            .state()
            .items()
            .iter()
            .map(|thread| thread.body.as_deref().unwrap_or_default())
            .collect();
        assert_eq!(bodies, ["First", "Second", "Third"]);
        assert!(!state.threads().has_next());
    }

    #[test]
    fn files_reset_on_room_change() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenFiles);
        let (request, _) = files_command(&mut state);
        answer_files(
            &mut state,
            request,
            vec![room_file("$f1", "a.pdf")],
            Some("page-2"),
        );
        assert_eq!(state.files().state().items().len(), 1);

        // Another room: the rows go with the page.
        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );
        assert!(state.files().state().items().is_empty());

        // Back in the first room, the list starts from its first page: no row is kept.
        state.set_room(
            Some(RoomId::from("!a:lattice.test")),
            Some(room("!a:lattice.test")),
        );
        let _ = state.update(Message::OpenFiles);
        let (request, _) = files_command(&mut state);
        answer_files(&mut state, request, vec![room_file("$f2", "b.png")], None);
        let names: Vec<&str> = state
            .files()
            .state()
            .items()
            .iter()
            .map(|file| file.body.as_str())
            .collect();
        assert_eq!(names, ["b.png"]);
    }

    #[test]
    fn files_error_shows_failed() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenFiles);
        let (request, _) = files_command(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.files().failed());
        assert!(!state.files().loading());
    }

    #[test]
    fn files_empty_answer_shows_empty() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenFiles);
        let (request, _) = files_command(&mut state);

        answer_files(&mut state, request, Vec::new(), None);

        assert!(state.files().loaded());
        assert!(state.files().rows().is_empty());
        assert!(!state.files().has_next());
        assert!(!state.files().failed());
    }

    #[test]
    fn load_more_refused_while_in_flight() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t1", "@alice:lattice.test", "First")],
            Some("tok-1"),
        );

        let _ = state.update(Message::LoadMoreThreads);
        let _ = threads_command(&mut state);
        let _ = state.update(Message::LoadMoreThreads);

        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn retry_after_failed_next_page_resends_token() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenThreads);
        let (request, _) = threads_command(&mut state);
        answer_threads(
            &mut state,
            request,
            vec![thread_root("$t1", "@alice:lattice.test", "First")],
            Some("tok-1"),
        );
        let _ = state.update(Message::LoadMoreThreads);
        let (next_request, _) = threads_command(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(next_request),
            kind: ErrorKind::Network,
        });
        assert!(state.threads().failed());
        assert_eq!(state.threads().rows().len(), 1, "the rows so far are kept");

        let _ = state.update(Message::LoadMoreThreads);
        let (_, from) = threads_command(&mut state);
        assert_eq!(from.as_deref(), Some("tok-1"));
    }

    #[test]
    fn ignore_refused_while_in_flight() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));

        let _ = state.update(Message::Ignore(UserId::from("@carol:lattice.test")));
        assert_eq!(state.take_outbox().len(), 1);

        let _ = state.update(Message::Ignore(UserId::from("@dave:lattice.test")));
        let _ = state.update(Message::Unignore(UserId::from("@carol:lattice.test")));

        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn ignore_error_releases_button_and_fails() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");
        let _ = state.update(Message::Ignore(carol.clone()));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::IgnoreUser { request, .. })] => *request,
            other => panic!("expected one IgnoreUser, got {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.failed);
        assert!(!state.is_ignored(&carol));
        let _ = state.update(Message::Ignore(carol));
        assert_eq!(state.take_outbox().len(), 1, "the button is released");
    }

    #[test]
    fn ignored_users_error_shows_failed() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::GetIgnoredUsers { request })] => *request,
            other => panic!("expected one GetIgnoredUsers, got {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.failed);
        assert!(state.ignored_request.is_none());
    }

    #[test]
    fn room_change_drops_ignore_in_flight() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Ignore(UserId::from("@carol:lattice.test")));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::IgnoreUser { request, .. })] => *request,
            other => panic!("expected one IgnoreUser, got {other:?}"),
        };

        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );
        assert!(state.ignoring.is_none());

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(
            !state.failed,
            "the error of the old room does not mark the new one"
        );
    }

    #[test]
    fn unignore_sends_for_ignored_user() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");
        let _ = state.update(Message::OpenMember(carol.clone()));
        let refresh = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::GetIgnoredUsers { request })] => *request,
            other => panic!("expected one GetIgnoredUsers, got {other:?}"),
        };
        state.on_event(&Event::Rooms(RoomsEvt::IgnoredUsers {
            request: refresh,
            users: vec![carol.clone()],
        }));

        // The member page offers Unignore for Carol: it is the message sent.
        assert!(state.is_ignored(&carol));
        let _ = state.update(Message::Unignore(carol.clone()));
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnignoreUser { user, .. })] => assert_eq!(user, &carol),
            other => panic!("expected one UnignoreUser, got {other:?}"),
        }
    }

    #[test]
    fn ignore_refused_for_self() {
        let mut state = panel(sample());
        let bob = UserId::from("@bob:lattice.test");
        state.set_own_user(Some(bob.clone()));
        let _ = state.update(Message::OpenMember(bob.clone()));
        // The member page of our own user offers no ignore button: the view hides it for us.
        assert!(state.is_self(&bob));
        let _ = state.take_outbox();

        let _ = state.update(Message::Ignore(bob));

        assert!(state.take_outbox().is_empty());
    }
}
