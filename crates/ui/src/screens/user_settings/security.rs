//! User settings tab "Security & Privacy" (F4, F9): the message search of this device, the bulk
//! answers to the invites, and the users the account ignores.
//!
//! Message search: the switch is a Device setting, read when the tab is entered with the index
//! state (watched from the core) and the size of the index. A change is optimistic, as in the
//! Preferences tab: the switch shows the new value at once and the write is kept in `write` until
//! the core answers it. The index is reset only when the core cannot open it.
//!
//! Bulk options: one request per invite, all sent at once. An invite answered leaves the list; a
//! refused one stays and is counted. The invites are the ones the dialog was opened with.
//!
//! The ignored users are read when the tab is entered. Each "Unignore" goes out with its request,
//! kept in `pending` until its answer: when the core confirms it, the row goes and the list is read
//! again; when it fails, the row says so. An answer the tab does not wait for is ignored.

use std::collections::{HashMap, HashSet};

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, row};
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::search::{IndexState, IndexStats, SearchCmd, SearchEvt};
use lattice_core::api::settings::{EVENT_INDEXING, SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::{Command, Event, RequestId, RoomId, UserId};
use serde_json::{Value, json};

use super::{heading, line};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::{button, toggle};

/// Tab state.
#[derive(Debug, Default)]
pub struct State {
    /// Where the read of the list stands.
    status: Status,
    /// The read sent after an unignore, while it is in flight.
    reload: Option<RequestId>,
    /// The unignores the core has not answered yet, by request.
    pending: HashMap<RequestId, UserId>,
    /// The users whose last unignore failed.
    failed: HashSet<UserId>,
    /// The message search of this device.
    search: Search,
    /// The invites the bulk options answer, in the order of the room list.
    invites: Vec<RoomId>,
    /// The invites of the bulk answer in flight, by request, until each is answered.
    bulk_waiting: HashMap<RequestId, RoomId>,
    /// How many invites the last bulk answer could not answer.
    bulk_failed: usize,
    /// The decline of every invite waits for its confirmation.
    decline_confirming: bool,
    /// Who can invite the user: the switch of the invite rules (W16.2).
    invite_rules: super::invite_rules::State,
}

/// The state of the read of the list.
#[derive(Debug, Default)]
enum Status {
    /// Not read yet.
    #[default]
    Idle,
    /// Waiting for the answer to `request`.
    Loading { request: RequestId },
    /// The ignored users, sorted by user ID.
    Loaded(Vec<UserId>),
    /// The read failed, or the read after an unignore did.
    Failed,
}

/// The message search of this device.
#[derive(Debug, Default)]
struct Search {
    /// The read of the setting, while it is in flight.
    read: Option<RequestId>,
    /// The stored setting, from the read and the changes. `None` until it is read.
    enabled: Option<bool>,
    /// The read of the setting was refused.
    read_failed: bool,
    /// The write of the setting in flight.
    write: Option<Write>,
    /// The last write was refused.
    save_failed: bool,
    /// The state of the index, from the core's watch.
    index: Option<IndexState>,
    /// The size of the index, from the last answer.
    stats: Option<IndexStats>,
    /// The read of the size, while it is in flight.
    stats_request: Option<RequestId>,
    /// The deletion of the index, while it is in flight.
    reset: Option<RequestId>,
    /// The index is deleted when the app starts again.
    restart_required: bool,
    /// The deletion was refused.
    reset_failed: bool,
    /// The deletion waits for its confirmation.
    reset_confirming: bool,
}

impl Search {
    /// The shown value of the switch: the value of the write in flight, else the stored value.
    fn shown(&self) -> bool {
        match self.write {
            Some(write) => write.value,
            None => self.enabled.unwrap_or(false),
        }
    }

    /// Whether a write of the setting is in flight.
    fn busy(&self) -> bool {
        self.write.is_some()
    }
}

/// A write of the setting sent and not answered yet.
#[derive(Debug, Clone, Copy)]
struct Write {
    request: RequestId,
    value: bool,
}

/// What the message search shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchView {
    /// The switch is off: nothing else to show.
    Off,
    /// Indexing is done.
    Idle,
    /// Old messages are being indexed.
    Crawling { done: u64, total: u64 },
    /// The index cannot be opened: it can be reset.
    Unreadable,
    /// Nothing to say yet: the core has not given the index state, or the index is disabled
    /// while the switch is on (the core is starting it).
    Unknown,
}

/// The message search view for a setting value and an index state.
fn search_view(enabled: bool, index: Option<IndexState>) -> SearchView {
    if !enabled {
        return SearchView::Off;
    }
    match index {
        None | Some(IndexState::Disabled) => SearchView::Unknown,
        Some(IndexState::Idle) => SearchView::Idle,
        Some(IndexState::Crawling {
            rooms_done,
            rooms_total,
        }) => SearchView::Crawling {
            done: rooms_done,
            total: rooms_total,
        },
        Some(IndexState::Unreadable) => SearchView::Unreadable,
    }
}

/// The status line of an idle index: up to date when it holds rooms, else not indexing anything.
fn idle_key(rooms: u64) -> &'static str {
    if rooms > 0 {
        "w11-search-index-idle"
    } else {
        "w11-security-search-idle"
    }
}

/// Whether message search is on, from the value of the setting in an answer or a change. Absent
/// means on: that is the default of the setting.
pub fn indexing_enabled(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool).unwrap_or(true)
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Reads the list again (after a failed read).
    Retry,
    /// The invite rules switch (W16.2).
    Invites(super::invite_rules::Message),
    /// Stops ignoring a user.
    Unignore(UserId),
    /// Turns the message search of this device on or off.
    SetSearch(bool),
    /// Asks for the confirmation before the local search index is deleted.
    AskResetIndex,
    /// Keeps the search index: the confirmation is closed.
    CancelResetIndex,
    /// Deletes the local search index, once confirmed (offered when the index cannot be opened).
    ResetIndex,
    /// Asks for the confirmation before every invite is declined.
    AskDecline,
    /// Keeps the invites: the confirmation is closed.
    CancelDecline,
    /// Accepts every invite, or declines them once confirmed.
    Bulk(BulkAction),
    /// Restarts the app now, so that the index is deleted. The tab list turns it into
    /// `Intent::RestartApp`: the tab itself has nothing to do.
    RestartNow,
}

/// What the bulk options do to every invite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkAction {
    /// Join the rooms.
    Accept,
    /// Decline the invites, without ignoring the inviters.
    Decline,
}

impl State {
    /// Queues the read of the list. The unignores in flight are kept: their answers still land
    /// after the reload, and a reopened tab still removes their rows.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.status = Status::Loading { request };
        self.reload = None;
        self.failed.clear();
        outbox.push(Command::Rooms(RoomsCmd::GetIgnoredUsers { request }));
    }

    /// Queues the read of the message search: the index is watched, and the setting and the size
    /// of the index are read.
    pub fn load_search(&mut self, outbox: &mut Vec<Command>) {
        let read = RequestId::next();
        let stats = RequestId::next();
        self.search.read = Some(read);
        self.search.enabled = None;
        self.search.read_failed = false;
        self.search.stats_request = Some(stats);
        outbox.push(Command::Search(SearchCmd::WatchIndex));
        outbox.push(Command::Settings(SettingsCmd::Get {
            request: read,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
        }));
        outbox.push(Command::Search(SearchCmd::GetIndexStats { request: stats }));
    }

    /// Queues the read of the invite rules switch.
    pub fn load_invites(&mut self, outbox: &mut Vec<Command>) {
        self.invite_rules.load(outbox);
    }

    /// Gives the bulk options the invites to answer. Ignored while an answer is in flight.
    pub fn set_invites(&mut self, invites: Vec<RoomId>) {
        if self.bulk_waiting.is_empty() {
            self.invites = invites;
        }
    }

    /// Applies a core event: the list, the message search, the answers to the unignores and to
    /// the bulk answers, and their errors.
    pub fn on_event(&mut self, event: &Event, outbox: &mut Vec<Command>) {
        self.invite_rules.on_event(event);
        match event {
            Event::Rooms(RoomsEvt::IgnoredUsers { request, users })
                if self.is_loading(*request) || self.reload == Some(*request) =>
            {
                // A read sent before the latest reread may answer after it: only the reread's
                // answer clears the reread.
                if self.reload == Some(*request) {
                    self.reload = None;
                }
                self.status = Status::Loaded(users.clone());
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => {
                if self.bulk_answered(*request, false) {
                    return;
                }
                let Some(user) = self.pending.remove(request) else {
                    return;
                };
                self.failed.remove(&user);
                if let Status::Loaded(users) = &mut self.status {
                    users.retain(|known| *known != user);
                }
                let reread = RequestId::next();
                self.reload = Some(reread);
                outbox.push(Command::Rooms(RoomsCmd::GetIgnoredUsers {
                    request: reread,
                }));
            }
            Event::Settings(SettingsEvt::Value {
                request,
                key,
                level: SettingLevel::Device,
                value,
            }) if key == EVENT_INDEXING && self.search.read == Some(*request) => {
                self.search.read = None;
                self.search.enabled = Some(indexing_enabled(value.as_ref()));
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value,
            }) if key == EVENT_INDEXING => {
                self.search.enabled = Some(indexing_enabled(value.as_ref()));
            }
            Event::Settings(SettingsEvt::Done { request })
                if self
                    .search
                    .write
                    .is_some_and(|write| write.request == *request) =>
            {
                self.search.write = None;
            }
            Event::Search(SearchEvt::IndexStatus(index)) => self.on_index(*index, outbox),
            Event::Search(SearchEvt::IndexStats { request, stats })
                if self.search.stats_request == Some(*request) =>
            {
                self.search.stats_request = None;
                self.search.stats = Some(*stats);
            }
            Event::Search(SearchEvt::IndexDeleted {
                request,
                restart_required,
            }) if self.search.reset == Some(*request) => {
                self.search.reset = None;
                self.search.restart_required = *restart_required;
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `outbox`.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) {
        match message {
            Message::Retry => self.load(outbox),
            Message::Unignore(user) => self.unignore(user, outbox),
            Message::SetSearch(on) => self.set_search(on, outbox),
            Message::AskResetIndex => self.ask_reset(),
            Message::CancelResetIndex => self.search.reset_confirming = false,
            Message::ResetIndex => self.reset_index(outbox),
            Message::AskDecline => self.ask_decline(),
            Message::CancelDecline => self.decline_confirming = false,
            Message::Bulk(action) => self.bulk(action, outbox),
            Message::RestartNow => {}
            Message::Invites(message) => self.invite_rules.update(message, outbox),
        }
    }

    /// Renders the tab.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(&tokens, t!("w11-security-search-title")),
            line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-security-search-explain"),
            ),
        ];
        items.extend(self.search_items(&tokens));
        items.push(self.invite_rules.view(&tokens).map(Message::Invites));
        let bulk = self.bulk_items(&tokens);
        if !bulk.is_empty() {
            items.push(heading(&tokens, t!("w11-security-advanced")));
            items.extend(bulk);
        }
        items.push(heading(&tokens, t!("w11-security-title")));
        items.push(line(
            &tokens,
            tokens.colors.text_secondary,
            t!("w11-security-explain"),
        ));
        match &self.status {
            Status::Idle | Status::Loading { .. } => items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-security-loading"),
            )),
            Status::Failed => {
                items.push(line(
                    &tokens,
                    tokens.colors.text_critical_primary,
                    t!("w11-security-load-failed"),
                ));
                items.push(
                    button::secondary(&t!("w11-security-retry"), Some(Message::Retry)).into(),
                );
            }
            Status::Loaded(users) if users.is_empty() => items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-security-empty"),
            )),
            Status::Loaded(users) => {
                for user in users {
                    items.push(self.user_row(user, &tokens));
                }
            }
        }
        column(items)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }

    /// The message search: the switch, then what the index is doing.
    fn search_items(&self, tokens: &Tokens) -> Vec<Element<'_, Message>> {
        let search = &self.search;
        let mut items: Vec<Element<'_, Message>> = Vec::new();
        match search.enabled {
            None if search.read_failed => items.push(line(
                tokens,
                tokens.colors.text_critical_primary,
                t!("w11-security-search-load-failed"),
            )),
            None => items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-security-search-loading"),
            )),
            Some(_) => {
                let shown = search.shown();
                let on_toggle = (!search.busy()).then_some(|on: bool| Message::SetSearch(on));
                items.push(toggle::toggle(
                    t!("w11-security-search-toggle"),
                    shown,
                    on_toggle,
                ));
                if search.save_failed {
                    items.push(line(
                        tokens,
                        tokens.colors.text_critical_primary,
                        t!("w11-security-search-save-failed"),
                    ));
                }
                if shown {
                    items.push(line(
                        tokens,
                        tokens.colors.text_secondary,
                        t!("w11-security-search-off"),
                    ));
                }
                items.extend(self.index_items(tokens, search_view(shown, search.index)));
            }
        }
        items
    }

    /// What the index is doing, for the view of the index.
    fn index_items(&self, tokens: &Tokens, view: SearchView) -> Vec<Element<'_, Message>> {
        let search = &self.search;
        let mut items: Vec<Element<'_, Message>> = Vec::new();
        match view {
            SearchView::Off | SearchView::Unknown => {}
            SearchView::Idle => {
                if let Some(stats) = search.stats {
                    items.push(line(
                        tokens,
                        tokens.colors.text_secondary,
                        crate::i18n::tr(idle_key(stats.rooms)),
                    ));
                    items.push(line(
                        tokens,
                        tokens.colors.text_secondary,
                        t!(
                            "w11-security-search-stats",
                            rooms = stats.rooms.to_string(),
                            size = format_size(stats.size_bytes),
                        ),
                    ));
                }
            }
            SearchView::Crawling { done, total } => items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!(
                    "w11-security-search-indexing",
                    done = done.to_string(),
                    total = total.to_string(),
                ),
            )),
            // The index is open in this process: the files go when the app starts again.
            SearchView::Unreadable if search.restart_required => {
                items.push(line(
                    tokens,
                    tokens.colors.text_secondary,
                    t!("w11-security-search-restart", brand = brand::APP_NAME),
                ));
                items.push(
                    button::secondary(&t!("rel-restart-now"), Some(Message::RestartNow)).into(),
                );
            }
            SearchView::Unreadable => {
                items.push(line(
                    tokens,
                    tokens.colors.text_secondary,
                    t!("w11-security-search-unreadable"),
                ));
                if search.reset_failed {
                    items.push(line(
                        tokens,
                        tokens.colors.text_critical_primary,
                        t!("w11-security-search-reset-failed"),
                    ));
                }
                if search.reset_confirming {
                    items.push(line(
                        tokens,
                        tokens.colors.text_secondary,
                        t!("w11-security-search-reset-warning"),
                    ));
                    items.push(
                        row![
                            button::destructive_primary(
                                &t!("w11-security-search-reset-confirm"),
                                Some(Message::ResetIndex),
                            ),
                            button::secondary(
                                &t!("w11-security-cancel"),
                                Some(Message::CancelResetIndex),
                            ),
                        ]
                        .spacing(tokens.space.x2)
                        .into(),
                    );
                } else {
                    items.push(
                        button::secondary(
                            &t!("w11-security-search-reset"),
                            search.reset.is_none().then_some(Message::AskResetIndex),
                        )
                        .into(),
                    );
                }
            }
        }
        items
    }

    /// The bulk options: the buttons to accept or decline every invite, hidden without invites.
    fn bulk_items(&self, tokens: &Tokens) -> Vec<Element<'_, Message>> {
        if !self.bulk_shown() {
            return Vec::new();
        }
        let busy = !self.bulk_waiting.is_empty();
        let mut items: Vec<Element<'_, Message>> =
            vec![heading(tokens, t!("w11-security-bulk-title"))];
        if busy {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-security-bulk-working"),
            ));
        }
        items.push(
            button::secondary(
                &t!("w11-security-bulk-accept", count = self.invites.len()),
                (!busy).then_some(Message::Bulk(BulkAction::Accept)),
            )
            .into(),
        );
        if self.decline_confirming {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-security-bulk-decline-warning"),
            ));
            items.push(
                row![
                    button::destructive_primary(
                        &t!("w11-security-bulk-decline-confirm"),
                        Some(Message::Bulk(BulkAction::Decline)),
                    ),
                    button::secondary(&t!("w11-security-cancel"), Some(Message::CancelDecline),),
                ]
                .spacing(tokens.space.x2)
                .into(),
            );
        } else {
            items.push(
                button::secondary(
                    &t!("w11-security-bulk-decline", count = self.invites.len()),
                    (!busy).then_some(Message::AskDecline),
                )
                .into(),
            );
        }
        if self.bulk_failed > 0 {
            items.push(line(
                tokens,
                tokens.colors.text_critical_primary,
                t!("w11-security-bulk-failed", count = self.bulk_failed),
            ));
        }
        items
    }

    /// Whether the bulk options are shown: there are invites to answer.
    fn bulk_shown(&self) -> bool {
        !self.invites.is_empty()
    }

    /// One ignored user: the ID, the button to stop ignoring, and the error when the last
    /// unignore failed. The button is disabled while the unignore is in flight.
    fn user_row<'a>(&'a self, user: &'a UserId, tokens: &Tokens) -> Element<'a, Message> {
        let waiting = self.pending.values().any(|pending| pending == user);
        let label = if waiting {
            t!("w11-security-unignoring")
        } else {
            t!("w11-security-unignore")
        };
        let action = button::secondary(&label, (!waiting).then(|| Message::Unignore(user.clone())));
        let mut line_items: Vec<Element<'_, Message>> = vec![
            row![
                text(user.as_str())
                    .size(tokens.font.size_root)
                    .color(tokens.colors.text_primary)
                    .width(Length::Fill),
                action,
            ]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center)
            .into(),
        ];
        if self.failed.contains(user) {
            line_items.push(line(
                tokens,
                tokens.colors.text_critical_primary,
                t!("w11-security-unignore-failed"),
            ));
        }
        column(line_items).spacing(tokens.space.x1).into()
    }

    /// Whether `request` is the pending read of the list.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self.status, Status::Loading { request: pending } if pending == request)
    }

    /// Sends the unignore of `user`, unless one is already in flight for it.
    fn unignore(&mut self, user: UserId, outbox: &mut Vec<Command>) {
        if !matches!(self.status, Status::Loaded(_)) {
            return;
        }
        if self.pending.values().any(|pending| *pending == user) {
            return;
        }
        let request = RequestId::next();
        self.failed.remove(&user);
        self.pending.insert(request, user.clone());
        outbox.push(Command::Rooms(RoomsCmd::UnignoreUser { request, user }));
    }

    /// Writes the message search switch. Nothing is sent before the setting is read, while a write
    /// is in flight, or when the switch already shows the value.
    fn set_search(&mut self, on: bool, outbox: &mut Vec<Command>) {
        if self.search.enabled.is_none() || self.search.busy() || self.search.shown() == on {
            return;
        }
        let request = RequestId::next();
        self.search.save_failed = false;
        self.search.write = Some(Write { request, value: on });
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: json!(on),
        }));
    }

    /// Whether the index can be deleted: it cannot be opened, and no deletion is in flight or
    /// waiting for the restart.
    fn reset_allowed(&self) -> bool {
        self.search.reset.is_none()
            && !self.search.restart_required
            && self.search.index == Some(IndexState::Unreadable)
    }

    /// Asks for the confirmation of the index deletion, when it can be deleted.
    fn ask_reset(&mut self) {
        if self.reset_allowed() {
            self.search.reset_confirming = true;
        }
    }

    /// Deletes the index, when the core cannot open it and no deletion is in flight.
    fn reset_index(&mut self, outbox: &mut Vec<Command>) {
        if !self.reset_allowed() {
            return;
        }
        let request = RequestId::next();
        self.search.reset = Some(request);
        self.search.reset_failed = false;
        self.search.reset_confirming = false;
        outbox.push(Command::Search(SearchCmd::DeleteIndex { request }));
    }

    /// Asks for the confirmation of the decline of every invite, when there is one to answer and
    /// no answer is in flight.
    fn ask_decline(&mut self) {
        if self.bulk_waiting.is_empty() && self.bulk_shown() {
            self.decline_confirming = true;
        }
    }

    /// Sends the accept or decline of every invite: one request per room. Nothing is sent while
    /// an answer is in flight or without invites.
    fn bulk(&mut self, action: BulkAction, outbox: &mut Vec<Command>) {
        if !self.bulk_waiting.is_empty() || !self.bulk_shown() {
            return;
        }
        self.decline_confirming = false;
        self.bulk_failed = 0;
        for room in &self.invites {
            let request = RequestId::next();
            self.bulk_waiting.insert(request, room.clone());
            let command = match action {
                BulkAction::Accept => RoomsCmd::AcceptInvite {
                    request,
                    room: room.clone(),
                },
                BulkAction::Decline => RoomsCmd::DeclineInvite {
                    request,
                    room: room.clone(),
                    ignore_inviter: false,
                },
            };
            outbox.push(Command::Rooms(command));
        }
    }

    /// Applies the answer of a bulk request, when it is one this tab waits for: an accepted or
    /// declined invite leaves the list, a refused one is counted. Returns whether it was one.
    fn bulk_answered(&mut self, request: RequestId, refused: bool) -> bool {
        let Some(room) = self.bulk_waiting.remove(&request) else {
            return false;
        };
        if refused {
            self.bulk_failed += 1;
        } else {
            self.invites.retain(|invite| *invite != room);
        }
        true
    }

    /// Applies an index state. When the index becomes idle from another state (a crawl ends, or
    /// indexing starts up), the size of the index is read again. The first state the core gives
    /// is not a change: the size read at the load is still in flight for it.
    fn on_index(&mut self, index: IndexState, outbox: &mut Vec<Command>) {
        let previous = self.search.index.replace(index);
        if index == IndexState::Idle && previous.is_some_and(|previous| previous != index) {
            let request = RequestId::next();
            self.search.stats_request = Some(request);
            outbox.push(Command::Search(SearchCmd::GetIndexStats { request }));
        }
    }

    /// The answer to a request that failed: the reads fail their part of the tab, and the writes
    /// and the answers mark their row or switch.
    fn on_error(&mut self, request: RequestId) {
        if self.search.read == Some(request) {
            self.search.read = None;
            self.search.read_failed = true;
            return;
        }
        if self.search.stats_request == Some(request) {
            self.search.stats_request = None;
            return;
        }
        if self
            .search
            .write
            .is_some_and(|write| write.request == request)
        {
            self.search.write = None;
            self.search.save_failed = true;
            return;
        }
        if self.search.reset == Some(request) {
            self.search.reset = None;
            self.search.reset_failed = true;
            return;
        }
        if self.bulk_answered(request, true) {
            return;
        }
        if self.is_loading(request) || self.reload == Some(request) {
            self.reload = None;
            self.status = Status::Failed;
            return;
        }
        if let Some(user) = self.pending.remove(&request) {
            self.failed.insert(user);
        }
    }
}

/// A size on disk, in KB or MB.
fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    if bytes >= MB {
        t!(
            "w11-security-search-size-mb",
            value = format!("{:.1}", bytes as f64 / MB as f64),
        )
    } else {
        t!(
            "w11-security-search-size-kb",
            value = (bytes / KB).to_string()
        )
    }
}

#[cfg(test)]
mod tests;
