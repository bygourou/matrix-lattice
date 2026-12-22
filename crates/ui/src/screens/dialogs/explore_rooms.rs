//! Explore-rooms dialog (F44c), from element-web's SpotlightDialog in its public rooms view: the
//! public room directory of our homeserver, listed at open (empty term) and searched as the user
//! types. Each row has a Join button, or View for a room we are in; a join runs one at a time and
//! a failure keeps the dialog open with a line under its row. Load more asks the next page.
//!
//! The dialog never talks to the core. `update` queues a [`Command`], the app sends what
//! [`State::take_outbox`] returns, and the core's answer comes back to [`State::on_event`].
//! Only the answers to our own latest requests count: an answer to an older search is stale. The
//! search is sent once the typing paused for [`DEBOUNCE`]. The app builds the dialog with
//! [`State::dialog`] and closes it on the [`Outcome`] it takes.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Column, container, operation, row};
use iced::{Element, Length, Subscription, Task, widget};
use lattice_core::api::rooms::{DirectoryRoom, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, ListDiff, MxcUri, RequestId, RoomId};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::button::{self as kit, Kind, Size};
use crate::widgets::error_text::error_text;
use crate::widgets::modal::Dialog;
use crate::widgets::spinner;
use crate::widgets::text_field::{TextField, text_field};
use crate::widgets::virtual_list;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// Height of the list of rows, once there are rows: it scrolls past it.
const LIST_HEIGHT: f32 = 360.0;

/// Side of the spinner shown while a page loads, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Rooms asked per page.
const PAGE_SIZE: u32 = 20;

/// Pause after the last keystroke before the search is sent.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// Stable ID of the search field, so the app can focus it (see [`State::focus_task`]).
const FIELD_ID: &str = "w11-explore-rooms-field";

/// Dialog state.
#[derive(Debug)]
pub struct State {
    /// Whether the dialog is shown.
    open: bool,
    /// The text typed in the search field.
    query: String,
    /// Counts the queries typed: the pause tick of an older query is stale.
    generation: u64,
    /// Where the directory search stands.
    search: Search,
    /// The rooms of the pages loaded so far, as the directory gave them.
    rooms: Vec<DirectoryRoom>,
    /// Pass as `since` to load the next page; `None` at the end of the directory.
    next_batch: Option<String>,
    /// The rows shown, on the virtualised list. Kept equal to the rooms, with the joined rooms
    /// marked; reset with the dialog, so that its scroll goes back to the top too.
    rows: virtual_list::State<Entry>,
    /// The rooms we are in (from the room list, given at open): their row says View.
    joined: HashSet<RoomId>,
    /// The join running: one at a time.
    joining: Option<Joining>,
    /// The room whose join failed: its row shows a line saying so.
    failed: Option<RoomId>,
    /// The last search failed; the list shows an error line. Cleared by the next search.
    search_failed: bool,
    /// Whether rooms named or topiced with "nsfw" are listed (the Show NSFW public rooms switch).
    show_nsfw: bool,
    /// Whether the dialog lists spaces only (opened from the quick switcher's "Public spaces").
    spaces_only: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, until the app takes it.
    outcome: Option<Outcome>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            generation: 0,
            search: Search::Idle,
            rooms: Vec::new(),
            next_batch: None,
            rows: virtual_list::State::new(Vec::new()),
            joined: HashSet::new(),
            joining: None,
            failed: None,
            search_failed: false,
            show_nsfw: false,
            spaces_only: false,
            outbox: Vec::new(),
            outcome: None,
        }
    }
}

/// Whether a directory room is a space.
fn is_space(room: &DirectoryRoom) -> bool {
    room.room_type.as_deref() == Some("m.space")
}

/// Whether a directory room is marked NSFW: its name or its topic has "nsfw", in any case.
fn is_nsfw(room: &DirectoryRoom) -> bool {
    let marked = |text: &Option<String>| {
        text.as_deref()
            .is_some_and(|text| text.to_lowercase().contains("nsfw"))
    };
    marked(&room.name) || marked(&room.topic)
}

/// Where the directory search stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Search {
    /// Not searched: the query was just typed, and its pause is running.
    #[default]
    Idle,
    /// A page is asked; its answer is awaited.
    Waiting(Wait),
    /// The latest page came, or failed (a failed first page is an empty list).
    Answered,
}

impl Search {
    /// Whether the answer to `request` is the one awaited: `Some(true)` for a page after the
    /// first (its rows are appended), `Some(false)` for the first page (its rows replace the
    /// others). Answers to any other request are stale.
    fn awaited(self, request: RequestId) -> Option<bool> {
        match self {
            Self::Waiting(wait) if wait.request == request => Some(wait.more),
            _ => None,
        }
    }
}

/// A page being asked: the request, whether it is a page after the first, and the spinner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wait {
    /// The request answered by the page.
    request: RequestId,
    /// Whether the page follows the rows already shown.
    more: bool,
    /// When the wait started, and the last frame of the spinner.
    spin: Spin,
}

/// The clock of a spinner: when its wait started, and the last frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spin {
    /// When the wait started: the spinner turns from here.
    started: Instant,
    /// The last frame of the spinner.
    now: Instant,
}

impl Spin {
    /// The spinner phase of the last frame.
    fn phase(self) -> f32 {
        spinner::phase_at(self.started, self.now)
    }
}

/// A join being asked: the request asked to the core, the room, and the spinner's clock.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Joining {
    /// The request answered by `Joined` (or by an error).
    request: RequestId,
    /// The room being joined.
    room: RoomId,
    /// The clock of the join.
    spin: Spin,
}

/// One row: the room, the name shown, the topic and the member count, and whether we are in it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    /// The room the row acts on.
    room: RoomId,
    /// The name shown first (the alias, or the room ID, when the room has no name).
    name: String,
    /// The topic under the name (empty when none).
    topic: String,
    /// Joined members.
    members: u64,
    /// Whether we are in the room: its row says View.
    joined: bool,
    /// The avatar of the room, `None` when it has none.
    avatar: Option<MxcUri>,
}

impl Entry {
    /// The row of a directory room.
    fn new(room: &DirectoryRoom, joined: bool) -> Self {
        let name = room
            .name
            .clone()
            .or_else(|| room.alias.clone())
            .unwrap_or_else(|| room.room.as_str().to_owned());
        Self {
            room: room.room.clone(),
            name,
            topic: room.topic.clone().unwrap_or_default(),
            members: room.member_count,
            joined,
            avatar: room.avatar.clone(),
        }
    }
}

/// The labels of the rows, computed once per view (not once per row).
struct Labels {
    /// The button of a room we are in.
    view: String,
    /// The button of a room to join.
    join: String,
    /// The button of the room being joined.
    joining: String,
    /// The line under the row whose join failed.
    join_failed: String,
}

impl Labels {
    /// The labels in the current language.
    fn new() -> Self {
        Self {
            view: t!("w11-explore-rooms-view"),
            join: t!("w11-explore-rooms-join"),
            joining: t!("w11-explore-rooms-joining"),
            join_failed: t!("w11-explore-rooms-join-failed"),
        }
    }
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed in the search field.
    QueryChanged(String),
    /// Join (the row's button).
    Join(RoomId),
    /// View (the row's button of a room we are in): the room opens.
    View(RoomId),
    /// Load more (the foot of the list).
    LoadMore,
    /// The pause after a query ran out: the search is sent when `generation` is still the
    /// latest one.
    SearchDue(u64),
    /// A frame of the spinners, while a page or a join is awaited.
    Tick(Instant),
    /// A message of the virtualised list of rows (scroll, measures).
    List(virtual_list::Message),
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The room is joined, or viewed: open it.
    OpenRoom(RoomId),
    /// Closed without a room.
    Closed,
}

impl State {
    /// Sets the Show NSFW public rooms switch; the rows follow at once.
    pub fn set_show_nsfw(&mut self, on: bool) {
        if self.show_nsfw != on {
            self.show_nsfw = on;
            self.refresh();
        }
    }

    /// Opens the dialog: the first page of the directory is asked with an empty term. `joined`
    /// are the rooms we are in, whose rows say View.
    pub fn open(&mut self, joined: HashSet<RoomId>) {
        self.open_mode(joined, String::new(), false);
    }

    /// Opens the dialog listing spaces only, as the quick switcher's "Public spaces" does.
    pub fn open_spaces(&mut self, joined: HashSet<RoomId>) {
        self.open_mode(joined, String::new(), true);
    }

    /// Opens the dialog with `query` prefilled, and sends its search at once (an empty query
    /// lists the first page of the directory). `joined` are the rooms we are in.
    pub fn open_with_query(&mut self, joined: HashSet<RoomId>, query: String) {
        self.open_mode(joined, query, false);
    }

    /// Opens the dialog listing spaces only, with `query` prefilled.
    pub fn open_spaces_with_query(&mut self, joined: HashSet<RoomId>, query: String) {
        self.open_mode(joined, query, true);
    }

    fn open_mode(&mut self, joined: HashSet<RoomId>, query: String, spaces_only: bool) {
        self.reset();
        self.joined = joined;
        self.open = true;
        self.outcome = None;
        self.spaces_only = spaces_only;
        if !query.trim().is_empty() {
            self.query = query;
        }
        self.ask(None);
        self.refresh();
    }

    /// Closes the dialog without an outcome (the app's session ended).
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Cancels the dialog, unless a join is running: the request cannot be stopped, and its
    /// answer is the one that opens the room. The app closes the dialog on the
    /// [`Outcome::Closed`] it takes.
    pub fn cancel(&mut self) {
        if !self.open || self.busy() {
            return;
        }
        self.reset();
        self.outcome = Some(Outcome::Closed);
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether a join is running. The close button is off meanwhile.
    pub fn busy(&self) -> bool {
        self.joining.is_some()
    }

    /// The generation of the latest query: the pause tick of the search carries it.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Takes the commands the app must send.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The task that gives the search field the keyboard focus. The app runs it when the
    /// dialog opens; [`State::open`] cannot return a task.
    pub fn focus_task() -> Task<Message> {
        operation::focus(field_id())
    }

    /// The core is not connected, so the request was not sent. A join being asked goes first:
    /// its row shows the failure. Else the search being awaited is answered as failed.
    pub fn send_failed(&mut self) {
        if let Some(joining) = self.joining.take() {
            self.failed = Some(joining.room);
        } else if let Search::Waiting(wait) = self.search {
            self.search = Search::Answered;
            self.fail_search(wait.more);
        }
    }

    /// The spinner frames, while a page or a join is awaited. Nothing otherwise.
    pub fn subscription(&self) -> Subscription<Message> {
        if self.busy() || matches!(self.search, Search::Waiting(_)) {
            spinner::ticks().map(Message::Tick)
        } else {
            Subscription::none()
        }
    }

    /// Handles a message. The task is the pause of the search after a typed query, or the list's
    /// own task (scroll, measures).
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick(now) => {
                self.tick(now);
                Task::none()
            }
            // The list follows its scroll and its measures while a join runs too.
            Message::List(message) => self.rows.update(message).map(Message::List),
            // Nothing is changed while the dialog is closed or a join runs.
            _ if !self.open || self.busy() => Task::none(),
            Message::QueryChanged(query) => self.set_query(query),
            Message::Join(room) => {
                self.join(room);
                Task::none()
            }
            Message::View(room) => {
                self.view_room(room);
                Task::none()
            }
            Message::LoadMore => {
                self.load_more();
                Task::none()
            }
            Message::SearchDue(generation) => {
                self.send_search(generation);
                Task::none()
            }
        }
    }

    /// Applies a core event: a page of the directory shows its rooms (a stale page is ignored),
    /// the answer to our join closes the dialog on its room, and a failure keeps the dialog open
    /// with a line under its row (or, for a search, a line instead of the rooms).
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Rooms(RoomsEvt::DirectoryPage {
                request,
                rooms,
                next_batch,
            }) => {
                if let Some(more) = self.search.awaited(*request) {
                    if more {
                        self.rooms.extend(rooms.iter().cloned());
                    } else {
                        self.rooms = rooms.clone();
                    }
                    self.next_batch = next_batch.clone();
                    self.search = Search::Answered;
                    self.refresh();
                }
            }
            Event::Rooms(RoomsEvt::Joined { request, room }) if self.is_joining(*request) => {
                self.reset();
                self.outcome = Some(Outcome::OpenRoom(room.clone()));
            }
            Event::Error {
                request: Some(request),
                ..
            } => {
                if let Some(more) = self.search.awaited(*request) {
                    self.search = Search::Answered;
                    self.fail_search(more);
                } else if self.is_joining(*request) {
                    self.failed = self.joining.take().map(|joining| joining.room);
                }
            }
            _ => {}
        }
    }

    /// The search field, the rows and the foot of the list, over the app's modal: the title and
    /// the close button. `wrap` turns the dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let title = if self.spaces_only {
            t!("w11-explore-rooms-title-spaces")
        } else {
            t!("w11-explore-rooms-title")
        };
        Dialog::new(title, self.body().map(wrap))
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// Whether `request` is the join being asked.
    fn is_joining(&self, request: RequestId) -> bool {
        self.joining
            .as_ref()
            .is_some_and(|joining| joining.request == request)
    }

    /// The query, without the spaces around it.
    fn term(&self) -> &str {
        self.query.trim()
    }

    /// Moves the spinner clocks to `now`.
    fn tick(&mut self, now: Instant) {
        if let Search::Waiting(wait) = &mut self.search {
            wait.spin.now = now;
        }
        if let Some(joining) = self.joining.as_mut() {
            joining.spin.now = now;
        }
    }

    /// Stores the new query and starts its pause. The rooms of the previous query go, and the
    /// answers to it are stale.
    fn set_query(&mut self, query: String) -> Task<Message> {
        self.query = query;
        self.generation = self.generation.wrapping_add(1);
        self.search = Search::Idle;
        self.search_failed = false;
        self.rooms.clear();
        self.next_batch = None;
        self.refresh();
        let generation = self.generation;
        // The sleep is built inside the future so that it only needs a runtime when polled.
        Task::perform(
            async move {
                tokio::time::sleep(DEBOUNCE).await;
                generation
            },
            Message::SearchDue,
        )
    }

    /// Asks the core for the directory search, when `generation` is still the latest one.
    fn send_search(&mut self, generation: u64) {
        if generation != self.generation {
            return;
        }
        self.ask(None);
    }

    /// Asks a page of the directory for the term: the first one when `since` is `None`, the
    /// next one otherwise. A new ask clears the search failure.
    fn ask(&mut self, since: Option<String>) {
        let request = RequestId::next();
        let now = Instant::now();
        let more = since.is_some();
        self.outbox.push(Command::Rooms(RoomsCmd::SearchDirectory {
            request,
            server: None,
            term: self.term().to_owned(),
            since,
            limit: PAGE_SIZE,
            room_type: self.spaces_only.then(|| "m.space".to_owned()),
        }));
        self.search = Search::Waiting(Wait {
            request,
            more,
            spin: Spin { started: now, now },
        });
        self.search_failed = false;
    }

    /// Asks the next page, when the last one came with a next batch.
    fn load_more(&mut self) {
        if self.search != Search::Answered {
            return;
        }
        if let Some(since) = self.next_batch.clone() {
            self.ask(Some(since));
        }
    }

    /// A failed search: a failed page after the first keeps the rows, and Load more stays; a
    /// failed first page shows no rooms.
    fn fail_search(&mut self, more: bool) {
        if !more {
            self.rooms.clear();
            self.next_batch = None;
        }
        self.search_failed = true;
        self.refresh();
    }

    /// Queues the join of `room`, unless we are in it already.
    fn join(&mut self, room: RoomId) {
        if self.joined.contains(&room) {
            return;
        }
        let request = RequestId::next();
        let now = Instant::now();
        let target = room.as_str().to_owned();
        self.joining = Some(Joining {
            request,
            room,
            spin: Spin { started: now, now },
        });
        self.failed = None;
        self.outbox.push(Command::Rooms(RoomsCmd::JoinRoom {
            request,
            target,
            via: Vec::new(),
        }));
    }

    /// Closes the dialog on `room`, which we are in.
    fn view_room(&mut self, room: RoomId) {
        self.reset();
        self.outcome = Some(Outcome::OpenRoom(room));
    }

    /// Brings the rows up to the rooms and the joined rooms. NSFW rooms are left out unless the
    /// switch is on.
    fn refresh(&mut self) {
        let show_nsfw = self.show_nsfw;
        let entries: Vec<Entry> = self
            .rooms
            .iter()
            .filter(|room| !self.spaces_only || is_space(room))
            .filter(|room| show_nsfw || !is_nsfw(room))
            .map(|room| Entry::new(room, self.joined.contains(&room.room)))
            .collect();
        self.rows.apply_diff(ListDiff::Reset(entries));
    }

    /// Clears the fields and closes the dialog. The outcome is left alone. The generation moves
    /// on, so that the pause of a query typed before is stale. The list is a new one, so that
    /// its scroll goes back to the top.
    fn reset(&mut self) {
        self.open = false;
        self.query.clear();
        self.generation = self.generation.wrapping_add(1);
        self.search = Search::Idle;
        self.search_failed = false;
        self.spaces_only = false;
        self.rooms.clear();
        self.next_batch = None;
        self.rows = virtual_list::State::new(Vec::new());
        self.joined.clear();
        self.joining = None;
        self.failed = None;
    }

    /// The search field, the rows and the foot of the list.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let busy = self.busy();
        let search_label = t!("w11-explore-rooms-search-label");
        let placeholder = t!("w11-explore-rooms-placeholder");

        let field = text_field(
            Some(search_label.as_str()),
            &self.query,
            placeholder.as_str(),
            Message::QueryChanged,
        )
        .id(field_id());

        let mut column = Column::new()
            .spacing(tokens.space.x3)
            .push(field_view(field, busy));
        if !self.rows.items().is_empty() {
            let labels = Labels::new();
            let joining = self.joining.as_ref().map(|joining| joining.room.clone());
            let failed = self.failed.clone();
            let list = virtual_list::virtual_list(
                &self.rows,
                move |entry| {
                    let action = action(entry, &labels, busy, joining.as_ref());
                    let failed = failed.as_ref() == Some(&entry.room);
                    row_view(entry, action, failed, &labels)
                },
                Message::List,
            );
            column = column.push(
                container(list)
                    .width(Length::Fill)
                    .height(Length::Fixed(LIST_HEIGHT)),
            );
        }
        if let Some(foot) = self.footer(busy) {
            column = column.push(foot);
        }
        column.into()
    }

    /// The foot of the list: a spinner while a page loads; else the search failure, or "No
    /// results" when the search found no room; and Load more while the directory has more.
    /// Nothing before the first answer.
    fn footer(&self, busy: bool) -> Option<Element<'_, Message>> {
        let tokens = theme::active();
        match self.search {
            Search::Idle => None,
            Search::Waiting(wait) => Some(spinner::spinner(SPINNER_SIZE, wait.spin.phase())),
            Search::Answered => {
                let mut lines: Vec<Element<'_, Message>> = Vec::new();
                if self.search_failed {
                    lines.push(error_text(t!("w11-explore-rooms-search-failed")));
                } else if self.rows.items().is_empty() {
                    lines.push(
                        text(t!("w11-explore-rooms-no-results"))
                            .size(tokens.font.size_body_sm)
                            .color(tokens.colors.text_secondary)
                            .into(),
                    );
                }
                if self.next_batch.is_some() && !self.rows.items().is_empty() {
                    let on_press = (!busy).then_some(Message::LoadMore);
                    lines.push(kit::secondary(&t!("w11-explore-rooms-load-more"), on_press).into());
                }
                (!lines.is_empty())
                    .then(|| Column::with_children(lines).spacing(tokens.space.x2).into())
            }
        }
    }
}

/// The search field, locked while a join runs.
fn field_view(field: TextField<'_, Message>, busy: bool) -> Element<'_, Message> {
    if busy {
        field.disabled().into()
    } else {
        field.into()
    }
}

/// The stable ID of the search field.
fn field_id() -> widget::Id {
    widget::Id::new(FIELD_ID)
}

/// The button of `entry`: View for a room we are in, Joining while its join runs, else Join.
/// The others are disabled while a join runs.
fn action<'a>(
    entry: &Entry,
    labels: &Labels,
    busy: bool,
    joining: Option<&RoomId>,
) -> Element<'a, Message> {
    if entry.joined {
        kit::sized(
            Kind::Secondary,
            &labels.view,
            (!busy).then(|| Message::View(entry.room.clone())),
            Size::Small,
        )
        .into()
    } else if joining == Some(&entry.room) {
        kit::sized(Kind::Secondary, &labels.joining, None, Size::Small).into()
    } else {
        kit::sized(
            Kind::Primary,
            &labels.join,
            (!busy).then(|| Message::Join(entry.room.clone())),
            Size::Small,
        )
        .into()
    }
}

/// A line of text that takes the free width and clips what does not fit.
fn clipped<'a>(line: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(line).width(Length::Fill).clip(true).into()
}

/// One row: avatar, name, topic and members, the action on the right. The line of a failed join
/// sits under the name, inside the row it belongs to.
fn row_view<'a>(
    entry: &Entry,
    action: Element<'a, Message>,
    failed: bool,
    labels: &Labels,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let avatar: Element<'a, Message> = Avatar::new(entry.room.as_str(), Some(entry.name.as_str()))
        .mxc(entry.avatar.as_ref())
        .size(avatar::MD)
        .view();
    let name = text(streamer::name(&entry.name).into_owned())
        .size(tokens.font.size_body_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let mut body = Column::new()
        .spacing(tokens.space.x1)
        .width(Length::Fill)
        .push(clipped(name));
    if failed {
        body = body.push(error_text(labels.join_failed.clone()));
    }
    if !entry.topic.is_empty() {
        let topic = text(entry.topic.clone())
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .wrapping(Wrapping::None);
        body = body.push(clipped(topic));
    }
    body = body.push(
        text(t!("w11-explore-rooms-members", count = entry.members))
            .size(tokens.font.size_body_xs)
            .color(colors.text_secondary),
    );

    let line = row![avatar, body, action]
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center)
        .width(Length::Fill);
    container(line)
        .padding([tokens.space.x2, 0.0])
        .width(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::{Area, ErrorKind};

    /// A room of the directory, named `name`, with `members` members.
    fn room(id: &str, name: Option<&str>, members: u64) -> DirectoryRoom {
        DirectoryRoom {
            room: RoomId::from(id),
            name: name.map(str::to_owned),
            topic: None,
            alias: None,
            avatar: None,
            member_count: members,
            guest_can_join: false,
            world_readable: false,
            room_type: None,
        }
    }

    /// A space of the directory, named `name`.
    fn space(id: &str, name: &str) -> DirectoryRoom {
        DirectoryRoom {
            room_type: Some("m.space".to_owned()),
            ..room(id, Some(name), 3)
        }
    }

    /// The rooms of `ids`, as a set.
    fn joined(ids: &[&str]) -> HashSet<RoomId> {
        ids.iter().map(|id| RoomId::from(*id)).collect()
    }

    /// A page answer for `request`.
    fn page(request: RequestId, rooms: Vec<DirectoryRoom>, next: Option<&str>) -> Event {
        Event::Rooms(RoomsEvt::DirectoryPage {
            request,
            rooms,
            next_batch: next.map(str::to_owned),
        })
    }

    /// The directory searches queued since the last call: their requests, terms and `since`.
    fn searches(state: &mut State) -> Vec<(RequestId, String, Option<String>)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::SearchDirectory {
                    request,
                    term,
                    since,
                    ..
                }) => Some((request, term, since)),
                _ => None,
            })
            .collect()
    }

    /// The joins queued since the last call: their requests and room targets.
    fn joins(state: &mut State) -> Vec<(RequestId, String)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::JoinRoom {
                    request, target, ..
                }) => Some((request, target)),
                _ => None,
            })
            .collect()
    }

    /// An open dialog whose first page was answered with `rooms`, and `next` as next batch.
    fn listed(joined_ids: &[&str], rooms: Vec<DirectoryRoom>, next: Option<&str>) -> State {
        let mut state = State::default();
        state.open(joined(joined_ids));
        let (request, _, _) = searches(&mut state).remove(0);
        state.on_event(&page(request, rooms, next));
        state
    }

    /// An open dialog whose first page is asked, not answered yet.
    fn asked() -> State {
        let mut state = State::default();
        state.open(HashSet::new());
        let _ = searches(&mut state);
        state
    }

    /// The ids of the rows shown, in order.
    fn shown(state: &State) -> Vec<&str> {
        state
            .rows
            .items()
            .iter()
            .map(|row| row.room.as_str())
            .collect()
    }

    #[test]
    fn open_queues_the_first_page_with_an_empty_term() {
        let mut state = State::default();
        state.open(HashSet::new());
        let sent = searches(&mut state);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, "");
        assert_eq!(sent[0].2, None);
        assert!(state.is_open());
    }

    #[test]
    fn typing_re_searches_after_the_pause_and_drops_stale_pages() {
        let mut state = State::default();
        state.open(HashSet::new());
        let (first, _, _) = searches(&mut state).remove(0);
        let _ = state.update(Message::QueryChanged("an".to_owned()));
        let stale = state.generation();
        let _ = state.update(Message::QueryChanged("ann".to_owned()));
        let due = state.generation();
        let _ = state.update(Message::SearchDue(stale));
        assert!(searches(&mut state).is_empty());
        let _ = state.update(Message::SearchDue(due));
        let sent = searches(&mut state);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, "ann");
        // The first page, answered late, is stale: it shows nothing.
        state.on_event(&page(
            first,
            vec![room("!old:lattice.test", Some("Old"), 1)],
            None,
        ));
        assert!(state.rows.items().is_empty());
        state.on_event(&page(
            sent[0].0,
            vec![room("!ann:lattice.test", Some("Ann"), 2)],
            None,
        ));
        assert_eq!(shown(&state), ["!ann:lattice.test"]);
    }

    #[test]
    fn load_more_asks_the_next_batch_and_appends() {
        let mut state = listed(
            &[],
            vec![room("!a:lattice.test", Some("A"), 1)],
            Some("batch-1"),
        );
        assert_eq!(state.rows.items().len(), 1);
        let _ = state.update(Message::LoadMore);
        let sent = searches(&mut state);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].2.as_deref(), Some("batch-1"));
        state.on_event(&page(
            sent[0].0,
            vec![room("!b:lattice.test", Some("B"), 2)],
            None,
        ));
        assert_eq!(shown(&state), ["!a:lattice.test", "!b:lattice.test"]);
        assert_eq!(state.next_batch, None);
    }

    #[test]
    fn join_sends_join_room_and_shows_joining() {
        let mut state = listed(&[], vec![room("!a:lattice.test", Some("A"), 1)], None);
        let _ = state.update(Message::Join(RoomId::from("!a:lattice.test")));
        let sent = joins(&mut state);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, "!a:lattice.test");
        assert!(state.busy());
        assert_eq!(
            state.joining.as_ref().map(|joining| &joining.room),
            Some(&RoomId::from("!a:lattice.test"))
        );
    }

    #[test]
    fn joined_for_our_request_closes_and_opens_the_room() {
        let mut state = listed(&[], vec![room("!a:lattice.test", Some("A"), 1)], None);
        let _ = state.update(Message::Join(RoomId::from("!a:lattice.test")));
        let (request, _) = joins(&mut state).remove(0);
        state.on_event(&Event::Rooms(RoomsEvt::Joined {
            request: RequestId::next(),
            room: RoomId::from("!other:lattice.test"),
        }));
        assert!(state.is_open());
        state.on_event(&Event::Rooms(RoomsEvt::Joined {
            request,
            room: RoomId::from("!a:lattice.test"),
        }));
        assert!(!state.is_open());
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!a:lattice.test")))
        );
    }

    #[test]
    fn a_joined_room_shows_view_and_opens_it() {
        let mut state = listed(
            &["!a:lattice.test"],
            vec![
                room("!a:lattice.test", Some("A"), 1),
                room("!b:lattice.test", Some("B"), 2),
            ],
            None,
        );
        assert!(state.rows.items()[0].joined);
        assert!(!state.rows.items()[1].joined);
        let _ = state.update(Message::Join(RoomId::from("!a:lattice.test")));
        assert!(joins(&mut state).is_empty());
        let _ = state.update(Message::View(RoomId::from("!a:lattice.test")));
        assert!(!state.is_open());
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!a:lattice.test")))
        );
    }

    #[test]
    fn a_failed_join_shows_its_line_on_that_row_and_keeps_the_dialog() {
        let mut state = listed(
            &[],
            vec![
                room("!a:lattice.test", Some("A"), 1),
                room("!b:lattice.test", Some("B"), 2),
            ],
            None,
        );
        let _ = state.update(Message::Join(RoomId::from("!a:lattice.test")));
        let (request, _) = joins(&mut state).remove(0);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.is_open());
        assert!(!state.busy());
        assert_eq!(state.failed, Some(RoomId::from("!a:lattice.test")));
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn cancel_is_refused_while_the_join_runs() {
        let mut state = listed(&[], vec![room("!a:lattice.test", Some("A"), 1)], None);
        let _ = state.update(Message::Join(RoomId::from("!a:lattice.test")));
        state.cancel();
        assert!(state.is_open());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn a_failed_search_shows_its_line_and_the_next_search_clears_it() {
        let mut state = asked();
        let _ = state.update(Message::QueryChanged("ann".to_owned()));
        let _ = state.update(Message::SearchDue(state.generation()));
        let (request, _, _) = searches(&mut state).remove(0);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.search_failed);
        assert!(state.rows.items().is_empty());
        let _ = state.update(Message::QueryChanged("anna".to_owned()));
        let _ = state.update(Message::SearchDue(state.generation()));
        assert_eq!(searches(&mut state).len(), 1);
        assert!(!state.search_failed);
    }

    #[test]
    fn a_failed_page_after_the_first_keeps_the_rows() {
        let mut state = listed(
            &[],
            vec![room("!a:lattice.test", Some("A"), 1)],
            Some("batch-1"),
        );
        let _ = state.update(Message::LoadMore);
        let (request, _, _) = searches(&mut state).remove(0);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.search_failed);
        assert_eq!(shown(&state), ["!a:lattice.test"]);
        assert_eq!(state.next_batch.as_deref(), Some("batch-1"));
    }

    #[test]
    fn a_send_that_fails_while_searching_shows_the_search_failure() {
        let mut state = asked();
        state.send_failed();
        assert!(state.search_failed);
        assert!(!state.busy());
        assert!(state.is_open());
    }

    #[test]
    fn a_send_that_fails_while_joining_stops_the_join_and_shows_its_line() {
        let mut state = listed(&[], vec![room("!a:lattice.test", Some("A"), 1)], None);
        let _ = state.update(Message::Join(RoomId::from("!a:lattice.test")));
        let _ = joins(&mut state);
        state.send_failed();
        assert!(!state.busy());
        assert!(state.is_open());
        assert_eq!(state.failed, Some(RoomId::from("!a:lattice.test")));
    }

    #[test]
    fn reopening_after_a_failure_is_fresh() {
        let mut state = asked();
        state.send_failed();
        state.open(HashSet::new());
        assert!(state.is_open());
        assert!(!state.search_failed);
        assert!(state.rows.items().is_empty());
    }

    #[test]
    fn nsfw_rooms_are_listed_only_with_the_switch_on() {
        let mut by_topic = room("!t:lattice.test", Some("Chat"), 2);
        by_topic.topic = Some("Adults only, NsFw".to_owned());
        let by_name = room("!n:lattice.test", Some("NSFW corner"), 5);
        let mut plain = room("!p:lattice.test", Some("Garden"), 9);
        plain.topic = Some("Plants".to_owned());
        let rooms = vec![by_topic, by_name, plain];

        let mut state = listed(&[], rooms, None);
        assert_eq!(shown(&state), vec!["!p:lattice.test"]);

        state.set_show_nsfw(true);
        assert_eq!(
            shown(&state),
            vec!["!t:lattice.test", "!n:lattice.test", "!p:lattice.test"]
        );

        state.set_show_nsfw(false);
        assert_eq!(shown(&state), vec!["!p:lattice.test"]);
    }

    #[test]
    fn reopening_while_a_join_runs_is_fresh() {
        let mut state = listed(&[], vec![room("!a:lattice.test", Some("A"), 1)], None);
        let _ = state.update(Message::Join(RoomId::from("!a:lattice.test")));
        state.open(HashSet::new());
        assert!(!state.busy());
        assert_eq!(state.failed, None);
        assert!(state.rows.items().is_empty());
    }

    #[test]
    fn spaces_mode_asks_for_spaces_and_lists_only_them() {
        let mut state = State::default();
        state.open_spaces_with_query(HashSet::new(), "design".to_owned());
        let commands = state.take_outbox();
        let [
            Command::Rooms(RoomsCmd::SearchDirectory {
                request,
                term,
                room_type,
                ..
            }),
        ] = commands.as_slice()
        else {
            panic!("one directory search expected: {commands:?}");
        };
        assert_eq!(term, "design");
        assert_eq!(room_type.as_deref(), Some("m.space"));
        state.on_event(&page(
            *request,
            vec![
                space("!s:lattice.test", "Design space"),
                room("!r:lattice.test", Some("Design room"), 2),
            ],
            None,
        ));
        assert_eq!(shown(&state), ["!s:lattice.test"]);
    }

    #[test]
    fn spaces_mode_keeps_the_space_filter_across_pages() {
        let mut state = State::default();
        state.open_spaces(HashSet::new());
        let (request, _, _) = searches(&mut state).remove(0);
        state.on_event(&page(
            request,
            vec![space("!s:lattice.test", "Design space")],
            Some("next"),
        ));
        let _ = state.update(Message::LoadMore);
        let commands = state.take_outbox();
        assert!(matches!(
            commands.as_slice(),
            [Command::Rooms(RoomsCmd::SearchDirectory { room_type, since: Some(since), .. })]
                if room_type.as_deref() == Some("m.space") && since == "next"
        ));
    }

    #[test]
    fn quick_switcher_open_with_query_prefills_the_field_and_searches_at_once() {
        let mut state = State::default();
        state.open_with_query(HashSet::new(), "gael".to_owned());
        assert!(state.is_open());
        assert_eq!(state.query, "gael");
        let commands = state.take_outbox();
        assert!(matches!(
            commands.as_slice(),
            [Command::Rooms(RoomsCmd::SearchDirectory { term, since: None, .. })]
                if term == "gael"
        ));
    }
}
