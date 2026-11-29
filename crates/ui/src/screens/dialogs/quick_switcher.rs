//! Quick switcher (W6, 6.3b): the Ctrl+K "spotlight" dialog searching rooms, people and
//! public rooms.
//!
//! The dialog never talks to the core. `update` queues [`Command`]s, the app sends what
//! [`State::take_outbox`] returns, and the core's answers come back to [`State::on_event`].
//! Local rooms are searched here; people and public rooms come from the core, and only the
//! answers to the latest search count.

use std::collections::HashSet;
use std::time::Instant;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::keyboard::{self, Key, key::Named};
use iced::widget::button::{self, Status};
use iced::widget::text::Wrapping;
use iced::widget::{Space, button as button_widget, column, container, operation, row};
use iced::{Element, Length, Subscription, Task, widget};
use lattice_core::api::rooms::{
    DirectoryRoom, Membership, RoomSummary, RoomsCmd, RoomsEvt, UserHit,
};
use lattice_core::api::{Command, Event, MxcUri, RequestId, RoomId, UserId};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::avatar::Avatar;
use crate::widgets::error_text::error_text;
use crate::widgets::scroll;
use crate::widgets::spinner;
use crate::widgets::text_field::text_field;

/// Rooms shown at most. Joined rooms come first; the rest fill the remaining places.
const MAX_ROOMS: usize = 8;

/// People shown at most.
const MAX_PEOPLE: usize = 5;

/// Public rooms shown at most.
const MAX_PUBLIC: usize = 5;

/// Page size asked from the directory: the public rooms shown, plus the rooms that may be
/// dropped because they are already in the local list.
const DIRECTORY_LIMIT: u32 = 13;

/// Shortest query (in characters) that is sent to the core.
const MIN_SEARCH_CHARS: usize = 2;

/// Side of the spinner shown on the row being opened, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Stable ID of the search field, so the app can focus it (see [`State::focus_task`]).
const FIELD_ID: &str = "w6-quick-switcher-field";

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is shown.
    open: bool,
    /// The local rooms to search (spaces left out), as the room list had them at `open`.
    rooms: Vec<RoomSummary>,
    /// The spaces of the room list: never suggested as public rooms.
    spaces: HashSet<RoomId>,
    /// The text typed in the search field.
    query: String,
    /// The result the user highlighted, by identity: it stays highlighted while the results
    /// change. `None`, or a result that is gone, highlights the first row.
    highlight: Option<Choice>,
    /// Where the people search stands.
    users_search: Search,
    /// Where the public room search stands.
    directory_search: Search,
    /// The people of the last answer to the people search.
    people: Vec<UserHit>,
    /// The public rooms of the last answer to the directory search.
    public: Vec<DirectoryRoom>,
    /// The result groups shown, computed when the rooms, the query or an answer change, so
    /// that the view only walks them.
    sections: Vec<Section>,
    /// The room being opened (a DM or a join), while the core answers.
    pending: Option<Pending>,
    /// The last opening failed; the dialog shows an error line.
    failed: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, until the app takes it.
    outcome: Option<Outcome>,
}

/// The state of one search: which request is the latest, and whether its answer came.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Search {
    /// Not searched (the query is too short, or the dialog was just opened).
    #[default]
    Idle,
    /// Asked; the answer is awaited.
    Waiting(RequestId),
    /// The answer to the latest request came (or its failure: no results).
    Answered(RequestId),
}

impl Search {
    /// Whether an answer to `request` is the one awaited (or already applied). Answers to
    /// older requests are stale and do not count.
    fn accepts(self, request: RequestId) -> bool {
        matches!(self, Self::Waiting(latest) | Self::Answered(latest) if latest == request)
    }

    /// Whether the answer, or the failure, to `request` is awaited.
    fn awaits(self, request: RequestId) -> bool {
        matches!(self, Self::Waiting(latest) if latest == request)
    }

    /// Whether an answer is still awaited.
    fn is_waiting(self) -> bool {
        matches!(self, Self::Waiting(_))
    }
}

/// A room being opened: the request asked to the core and what it opens.
#[derive(Debug, Clone)]
struct Pending {
    /// The request answered by `DmReady` or `Joined` (or by an error).
    request: RequestId,
    /// The person or public room chosen.
    choice: Choice,
    /// When the wait started: the spinner turns from here.
    started: Instant,
    /// The last frame of the spinner.
    now: Instant,
}

/// A result the user can choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// A room we have: opened at once.
    Room(RoomId),
    /// A person: a DM is opened (created when there is none).
    Person(UserId),
    /// A public room we are not in: joined, then opened.
    Public(RoomId),
    /// Search the messages for the query, in the message search.
    Messages,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed in the search field.
    QueryChanged(String),
    /// Enter in the search field: chooses the highlighted result.
    Submit,
    /// A result was clicked.
    Activate(Choice),
    /// Up arrow: highlights the result above (wraps to the last one).
    MoveUp,
    /// Down arrow: highlights the result below (wraps to the first one).
    MoveDown,
    /// Escape: closes the dialog.
    Escape,
    /// A frame of the spinner, while a room opens.
    Tick(Instant),
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Open this room (selected in the room list).
    OpenRoom(RoomId),
    /// Search the messages for this query (trimmed, not empty).
    SearchMessages(String),
    /// Closed without a choice (Escape).
    Closed,
}

/// One row of the results: what it chooses and what it shows.
#[derive(Debug, Clone)]
struct Row {
    /// What the row chooses.
    choice: Choice,
    /// The ID the avatar is coloured and labelled from.
    avatar_id: String,
    /// The picture of the avatar, `None` when unset.
    avatar: Option<MxcUri>,
    /// The name shown first.
    name: String,
    /// The line shown under the name (may be empty).
    detail: String,
}

/// A group of results under one heading.
#[derive(Debug)]
struct Section {
    /// The heading, already translated.
    heading: String,
    /// The rows of the group, never empty.
    rows: Vec<Row>,
}

impl State {
    /// Opens the dialog with an empty query; `rooms` is the room list to search locally.
    pub fn open(&mut self, rooms: &[RoomSummary]) {
        self.reset();
        self.spaces = rooms
            .iter()
            .filter(|room| room.is_space)
            .map(|room| room.id.clone())
            .collect();
        self.rooms = rooms
            .iter()
            .filter(|room| !room.is_space)
            .cloned()
            .collect();
        self.open = true;
        self.outcome = None;
        self.refresh();
    }

    /// Closes the dialog without an outcome (the app's modal was dismissed).
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Applies a core event (user search and directory results, joined rooms, DMs).
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Rooms(RoomsEvt::UserSearchResults { request, users })
                if self.users_search.accepts(*request) =>
            {
                self.users_search = Search::Answered(*request);
                self.people = users.clone();
                self.refresh();
            }
            Event::Rooms(RoomsEvt::DirectoryPage { request, rooms, .. })
                if self.directory_search.accepts(*request) =>
            {
                self.directory_search = Search::Answered(*request);
                self.public = rooms.clone();
                self.refresh();
            }
            // A failed search counts as answered with no results.
            Event::Error {
                request: Some(request),
                ..
            } if self.users_search.awaits(*request) => {
                self.users_search = Search::Answered(*request);
                self.people.clear();
                self.refresh();
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.directory_search.awaits(*request) => {
                self.directory_search = Search::Answered(*request);
                self.public.clear();
                self.refresh();
            }
            Event::Rooms(RoomsEvt::DmReady { request, room, .. })
            | Event::Rooms(RoomsEvt::Joined { request, room })
                if self.is_pending(*request) =>
            {
                self.finish(Outcome::OpenRoom(room.clone()));
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.is_pending(*request) => {
                self.pending = None;
                self.failed = true;
            }
            _ => {}
        }
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the outcome once the dialog is done.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::QueryChanged(query) => self.set_query(query),
            Message::Submit => {
                if let Some(choice) = self.highlighted().cloned() {
                    self.activate(choice);
                }
            }
            Message::Activate(choice) => self.activate(choice),
            Message::MoveUp => self.step(false),
            Message::MoveDown => self.step(true),
            Message::Escape => self.finish(Outcome::Closed),
            Message::Tick(now) => {
                if let Some(pending) = self.pending.as_mut() {
                    pending.now = now;
                }
            }
        }
        Task::none()
    }

    /// Renders the dialog body (search field and results). Only walks the cached sections.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;

        let placeholder = t!("w6-quick-switcher-placeholder");
        let field = text_field(None, &self.query, &placeholder, Message::QueryChanged)
            .id(field_id())
            .on_submit(Message::Submit);

        let highlighted = self.highlighted();
        let mut list = column![].spacing(tokens.space.x1);
        for section in &self.sections {
            // Inset like the rows, whose padding is `space.x4` on the left.
            list = list.push(
                container(
                    text(section.heading.clone())
                        .size(tokens.font.size_body_xs)
                        .color(colors.text_secondary),
                )
                .padding([0.0, tokens.space.x4]),
            );
            for entry in &section.rows {
                let selected = highlighted == Some(&entry.choice);
                let busy = self
                    .pending
                    .as_ref()
                    .filter(|pending| pending.choice == entry.choice)
                    .map(|pending| spinner::phase_at(pending.started, pending.now));
                let on_press = self
                    .pending
                    .is_none()
                    .then(|| Message::Activate(entry.choice.clone()));
                list = list.push(row_view(entry.clone(), selected, busy, on_press));
            }
        }

        if self.searching() && !self.has_matches() {
            list = list.push(
                text(t!("w11-search-quick-searching"))
                    .size(tokens.font.size_root)
                    .color(colors.text_secondary),
            );
        }
        if self.shows_no_results() {
            list = list.push(
                text(t!("w6-quick-switcher-no-results"))
                    .size(tokens.font.size_root)
                    .color(colors.text_secondary),
            );
        }
        if self.failed {
            list = list.push(error_text(t!("w6-quick-switcher-error")));
        }

        column![
            Element::from(field),
            scroll::vertical(list).width(Length::Fill)
        ]
        .spacing(tokens.space.x3)
        .into()
    }

    /// The task that gives the search field the keyboard focus. The app runs it when the
    /// dialog opens; [`State::open`] cannot return a task.
    pub fn focus_task() -> Task<Message> {
        operation::focus(field_id())
    }

    /// The keyboard of the dialog, and the spinner frames while a room opens. Nothing while
    /// the dialog is closed. Up, Down and Escape are taken even when the search field has
    /// the focus.
    pub fn subscription(&self) -> Subscription<Message> {
        if !self.open {
            return Subscription::none();
        }
        let keys = iced::event::listen_with(key_message);
        if self.pending.is_some() {
            Subscription::batch([keys, spinner::ticks().map(Message::Tick)])
        } else {
            keys
        }
    }

    /// Clears everything the dialog holds for the current query and opening.
    fn reset(&mut self) {
        self.open = false;
        self.rooms.clear();
        self.spaces.clear();
        self.query.clear();
        self.highlight = None;
        self.users_search = Search::Idle;
        self.directory_search = Search::Idle;
        self.people.clear();
        self.public.clear();
        self.sections.clear();
        self.pending = None;
        self.failed = false;
    }

    /// Ends the dialog with `outcome`, which the app takes with [`State::take_outcome`].
    fn finish(&mut self, outcome: Outcome) {
        self.reset();
        self.outcome = Some(outcome);
    }

    /// Whether `request` is the one a room is being opened with.
    fn is_pending(&self, request: RequestId) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.request == request)
    }

    /// Whether a people or public room search is still awaited.
    fn searching(&self) -> bool {
        self.users_search.is_waiting() || self.directory_search.is_waiting()
    }

    /// Whether the dialog says "No results": nothing local or remote matches a query long
    /// enough to be searched, and no search is still awaited.
    fn shows_no_results(&self) -> bool {
        !self.has_matches()
            && self.query.trim().chars().count() >= MIN_SEARCH_CHARS
            && !self.searching()
    }

    /// Whether a room, a person or a public room matches (the message row does not count).
    fn has_matches(&self) -> bool {
        self.rows().any(|row| row.choice != Choice::Messages)
    }

    /// Stores the new query and, when it is long enough, asks the core for people and public
    /// rooms. The results of the previous query are dropped, and the answers to it are stale.
    fn set_query(&mut self, query: String) {
        self.query = query;
        self.highlight = None;
        self.people.clear();
        self.public.clear();
        let term = self.query.trim().to_owned();
        if term.chars().count() < MIN_SEARCH_CHARS {
            self.users_search = Search::Idle;
            self.directory_search = Search::Idle;
        } else {
            let users = RequestId::next();
            let directory = RequestId::next();
            self.outbox.push(Command::Rooms(RoomsCmd::SearchUsers {
                request: users,
                term: term.clone(),
                limit: MAX_PEOPLE as u64,
            }));
            self.outbox.push(Command::Rooms(RoomsCmd::SearchDirectory {
                request: directory,
                server: None,
                term,
                since: None,
                limit: DIRECTORY_LIMIT,
            }));
            self.users_search = Search::Waiting(users);
            self.directory_search = Search::Waiting(directory);
        }
        self.refresh();
    }

    /// Recomputes the result groups from the room list, the query and the last answers.
    fn refresh(&mut self) {
        self.sections = self.compute_sections();
    }

    /// Moves the highlight one result down (`forward`) or up, wrapping around the ends.
    fn step(&mut self, forward: bool) {
        let count = self.rows().count();
        if count == 0 {
            return;
        }
        let current = self.highlighted_index().unwrap_or(0);
        let next = if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        let chosen = self.rows().nth(next).map(|row| row.choice.clone());
        self.highlight = chosen;
    }

    /// Chooses a result. A room is opened at once; a person or a public room is opened when
    /// the core answers. One opening at a time: a choice made while waiting is ignored.
    fn activate(&mut self, choice: Choice) {
        if self.pending.is_some() {
            return;
        }
        self.failed = false;
        match choice {
            Choice::Room(room) => self.finish(Outcome::OpenRoom(room)),
            Choice::Messages => {
                let query = self.query.trim().to_owned();
                self.finish(Outcome::SearchMessages(query));
            }
            Choice::Person(user) => {
                let request = RequestId::next();
                self.outbox.push(Command::Rooms(RoomsCmd::CreateDm {
                    request,
                    user: user.clone(),
                }));
                self.wait(request, Choice::Person(user));
            }
            Choice::Public(room) => {
                let Some(hit) = self.public.iter().find(|hit| hit.room == room) else {
                    return;
                };
                let target = hit
                    .alias
                    .clone()
                    .unwrap_or_else(|| room.as_str().to_owned());
                let via = server_of(&target).into_iter().collect();
                let request = RequestId::next();
                self.outbox.push(Command::Rooms(RoomsCmd::JoinRoom {
                    request,
                    target,
                    via,
                }));
                self.wait(request, Choice::Public(room));
            }
        }
    }

    /// Records the opening that waits for `request`.
    fn wait(&mut self, request: RequestId, choice: Choice) {
        let started = Instant::now();
        self.pending = Some(Pending {
            request,
            choice,
            started,
            now: started,
        });
    }

    /// Every shown result, in the order of the sections: what Up and Down move through.
    fn rows(&self) -> impl Iterator<Item = &Row> {
        self.sections.iter().flat_map(|section| section.rows.iter())
    }

    /// The position of the highlighted result among [`State::rows`], `None` when the
    /// highlight is not shown (or not set).
    fn highlighted_index(&self) -> Option<usize> {
        let choice = self.highlight.as_ref()?;
        self.rows().position(|row| &row.choice == choice)
    }

    /// The result the view highlights and Enter chooses: the highlighted one while it is
    /// shown, else the first one. `None` when nothing is shown.
    fn highlighted(&self) -> Option<&Choice> {
        let index = self.highlighted_index().unwrap_or(0);
        self.rows().nth(index).map(|row| &row.choice)
    }

    /// The local rooms matching the query (case-insensitive), joined ones first, at most
    /// [`MAX_ROOMS`]. An empty query matches every room.
    fn room_hits(&self) -> Vec<&RoomSummary> {
        let term = self.query.trim().to_lowercase();
        let mut hits: Vec<&RoomSummary> = self
            .rooms
            .iter()
            .filter(|room| room.name.to_lowercase().contains(&term))
            .collect();
        hits.sort_by_key(|room| room.membership != Membership::Joined);
        hits.truncate(MAX_ROOMS);
        hits
    }

    /// The public rooms of the last answer that are neither in the local list nor a space
    /// of the room list, at most [`MAX_PUBLIC`].
    fn public_hits(&self) -> Vec<&DirectoryRoom> {
        self.public
            .iter()
            .filter(|hit| !self.spaces.contains(&hit.room))
            .filter(|hit| !self.rooms.iter().any(|room| room.id == hit.room))
            .take(MAX_PUBLIC)
            .collect()
    }

    /// The result groups, in display order; empty groups are left out.
    fn compute_sections(&self) -> Vec<Section> {
        let mut sections = Vec::new();

        let rooms: Vec<Row> = self.room_hits().into_iter().map(room_row).collect();
        push_section(&mut sections, t!("w6-quick-switcher-rooms"), rooms);

        let people: Vec<Row> = self
            .people
            .iter()
            .take(MAX_PEOPLE)
            .map(person_row)
            .collect();
        push_section(&mut sections, t!("w6-quick-switcher-people"), people);

        let public: Vec<Row> = self.public_hits().into_iter().map(public_row).collect();
        push_section(&mut sections, t!("w6-quick-switcher-public"), public);

        let term = self.query.trim();
        if !term.is_empty() {
            let row = Row {
                choice: Choice::Messages,
                avatar_id: "messages".to_owned(),
                avatar: None,
                name: t!("w11-search-quick-messages", query = term),
                detail: String::new(),
            };
            push_section(&mut sections, t!("w11-search-quick-heading"), vec![row]);
        }

        sections
    }
}

/// Adds a group under `heading`, unless it has no rows.
fn push_section(sections: &mut Vec<Section>, heading: String, rows: Vec<Row>) {
    if !rows.is_empty() {
        sections.push(Section { heading, rows });
    }
}

/// The row of a local room.
fn room_row(room: &RoomSummary) -> Row {
    let detail = if room.membership == Membership::Invited {
        t!("w6-room-list-invited")
    } else {
        String::new()
    };
    Row {
        choice: Choice::Room(room.id.clone()),
        avatar_id: room.id.as_str().to_owned(),
        avatar: room.avatar.clone(),
        name: room.name.clone(),
        detail,
    }
}

/// The row of a person: the display name, with the user ID under it when there is a name.
fn person_row(user: &UserHit) -> Row {
    let (name, detail) = match &user.display_name {
        Some(name) => (name.clone(), user.id.as_str().to_owned()),
        None => (user.id.as_str().to_owned(), String::new()),
    };
    Row {
        choice: Choice::Person(user.id.clone()),
        avatar_id: user.id.as_str().to_owned(),
        avatar: user.avatar.clone(),
        name,
        detail,
    }
}

/// The row of a public room: its name (or alias), with the alias and the member count under it.
fn public_row(room: &DirectoryRoom) -> Row {
    let members = t!("w6-quick-switcher-members", count = room.member_count);
    let (name, detail) = match (&room.name, &room.alias) {
        (Some(name), Some(alias)) => (
            name.clone(),
            t!(
                "w6-quick-switcher-alias-members",
                alias = alias.as_str(),
                members = members.as_str()
            ),
        ),
        (Some(name), None) => (name.clone(), members),
        (None, Some(alias)) => (alias.clone(), members),
        (None, None) => (room.room.as_str().to_owned(), members),
    };
    Row {
        choice: Choice::Public(room.room.clone()),
        avatar_id: room.room.as_str().to_owned(),
        avatar: room.avatar.clone(),
        name,
        detail,
    }
}

/// The server part of a room ID or alias (`!id:server`, `#alias:server`), used as the
/// server to join through.
fn server_of(id: &str) -> Option<String> {
    id.split_once(':').map(|(_, server)| server.to_owned())
}

/// The stable ID of the search field.
fn field_id() -> widget::Id {
    widget::Id::new(FIELD_ID)
}

/// The keyboard shortcuts of the dialog: Up, Down and Escape, whatever widget has the focus.
fn key_message(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) = event else {
        return None;
    };
    match key {
        Key::Named(Named::ArrowUp) => Some(Message::MoveUp),
        Key::Named(Named::ArrowDown) => Some(Message::MoveDown),
        Key::Named(Named::Escape) => Some(Message::Escape),
        _ => None,
    }
}

/// One result row: avatar, name and detail, and a spinner when it is being opened (`busy`
/// is its phase). The whole row is a button sending `on_press`, which is `None` while
/// another room opens.
fn row_view<'a>(
    entry: Row,
    selected: bool,
    busy: Option<f32>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let avatar = Avatar::new(&entry.avatar_id, Some(&entry.name)).mxc(entry.avatar.as_ref());
    let name = text(streamer::name(&entry.name).into_owned())
        .size(tokens.font.size_body_md)
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let name = container(name).width(Length::Fill).clip(true);
    // A row without a detail is one line: an empty detail would still take a line of height and
    // push the name above the avatar's centre.
    let body: Element<'a, Message> = if entry.detail.is_empty() {
        name.into()
    } else {
        let detail = text(entry.detail)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .wrapping(Wrapping::None);
        let detail = container(detail).width(Length::Fill).clip(true);
        column![name, detail]
            .spacing(tokens.space.x1)
            .width(Length::Fill)
            .into()
    };

    let trailing: Element<'a, Message> = match busy {
        Some(phase) => spinner::spinner(SPINNER_SIZE, phase),
        None => Space::new().into(),
    };
    let content = row![avatar.view(), body, trailing]
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center);

    let selected_background = selected.then_some(colors.bg_subtle_secondary);
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    let text_color = colors.text_primary;
    button_widget(
        container(content)
            .padding([tokens.space.x2, tokens.space.x4])
            .width(Length::Fill),
    )
    .on_press_maybe(on_press)
    .padding(0)
    .width(Length::Fill)
    .style(move |_, status: Status| {
        let background = match status {
            Status::Pressed => Some(pressed_background),
            Status::Hovered => Some(hovered_background),
            Status::Active | Status::Disabled => selected_background,
        };
        button::Style {
            background: background.map(iced::Background::Color),
            text_color,
            ..button::Style::default()
        }
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A joined room with the given ID and name.
    fn room(id: &str, name: &str) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: name.to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            topic: None,
            is_dm: false,
            is_encrypted: false,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            member_count: 2,
            membership: Membership::Joined,
        }
    }

    /// A dialog open on `rooms`, with `query` typed.
    fn typed(rooms: &[RoomSummary], query: &str) -> State {
        let mut state = State::default();
        state.open(rooms);
        let _ = state.update(Message::QueryChanged(query.to_owned()));
        state
    }

    /// The room, person and public room results shown, in order (not the message row).
    fn choices(state: &State) -> Vec<Choice> {
        state
            .rows()
            .map(|row| row.choice.clone())
            .filter(|choice| *choice != Choice::Messages)
            .collect()
    }

    /// The requests of the people and directory searches in the outbox, which must hold
    /// exactly those two.
    fn searches(state: &mut State) -> (RequestId, RequestId) {
        let commands = state.take_outbox();
        let [
            Command::Rooms(RoomsCmd::SearchUsers { request: users, .. }),
            Command::Rooms(RoomsCmd::SearchDirectory {
                request: directory, ..
            }),
        ] = commands.as_slice()
        else {
            panic!("expected the two searches, got {commands:?}");
        };
        (*users, *directory)
    }

    fn user(id: &str, name: Option<&str>) -> UserHit {
        UserHit {
            id: UserId::from(id),
            display_name: name.map(str::to_owned),
            avatar: None,
        }
    }

    fn public(id: &str, alias: Option<&str>) -> DirectoryRoom {
        DirectoryRoom {
            room: RoomId::from(id),
            name: Some(format!("Public {id}")),
            topic: None,
            alias: alias.map(str::to_owned),
            avatar: None,
            member_count: 3,
            guest_can_join: false,
            world_readable: true,
        }
    }

    fn users_answer(request: RequestId, users: Vec<UserHit>) -> Event {
        Event::Rooms(RoomsEvt::UserSearchResults { request, users })
    }

    fn directory_answer(request: RequestId, rooms: Vec<DirectoryRoom>) -> Event {
        Event::Rooms(RoomsEvt::DirectoryPage {
            request,
            rooms,
            next_batch: None,
        })
    }

    fn search_error(request: RequestId) -> Event {
        Event::Error {
            area: lattice_core::api::Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        }
    }

    #[test]
    fn query_filters_rooms_case_insensitively() {
        let rooms = [
            room("!design:x", "Design review"),
            room("!team:x", "Team Lattice"),
        ];
        let state = typed(&rooms, "DESIGN");
        assert_eq!(
            choices(&state),
            vec![Choice::Room(RoomId::from("!design:x"))]
        );
    }

    #[test]
    fn short_query_sends_no_search() {
        let mut state = typed(&[room("!a:x", "Alpha")], "a");
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn search_queues_users_and_directory() {
        let mut state = typed(&[], "alice");
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 2, "{commands:?}");
        assert!(matches!(
            &commands[0],
            Command::Rooms(RoomsCmd::SearchUsers { term, limit, .. })
                if term == "alice" && *limit == MAX_PEOPLE as u64
        ));
        assert!(matches!(
            &commands[1],
            Command::Rooms(RoomsCmd::SearchDirectory { term, server: None, .. })
                if term == "alice"
        ));
    }

    #[test]
    fn stale_results_are_ignored() {
        let mut state = typed(&[], "ali");
        let (old_users, old_directory) = searches(&mut state);
        let _ = state.update(Message::QueryChanged("alic".to_owned()));
        let (users, _directory) = searches(&mut state);

        state.on_event(&users_answer(old_users, vec![user("@old:x", None)]));
        state.on_event(&directory_answer(
            old_directory,
            vec![public("!old:x", None)],
        ));
        assert!(state.people.is_empty());
        assert!(state.public.is_empty());

        state.on_event(&users_answer(users, vec![user("@new:x", None)]));
        assert_eq!(state.people.len(), 1);
        assert_eq!(state.people[0].id, UserId::from("@new:x"));
    }

    #[test]
    fn enter_opens_highlighted_room() {
        let rooms = [room("!a:x", "Alpha"), room("!b:x", "Beta")];
        let mut state = typed(&rooms, "");
        let _ = state.update(Message::MoveDown);
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!b:x")))
        );
        assert!(!state.is_open());
    }

    #[test]
    fn arrow_down_wraps() {
        let rooms = [room("!a:x", "Alpha"), room("!b:x", "Beta")];
        let mut state = typed(&rooms, "");
        let _ = state.update(Message::MoveDown);
        let _ = state.update(Message::MoveDown);
        assert_eq!(
            state.highlighted(),
            Some(&Choice::Room(RoomId::from("!a:x")))
        );
        let _ = state.update(Message::MoveUp);
        assert_eq!(
            state.highlighted(),
            Some(&Choice::Room(RoomId::from("!b:x")))
        );
    }

    #[test]
    fn arrows_and_enter_only_reach_the_message_row_without_results() {
        let mut state = typed(&[], "zzz");
        let _ = searches(&mut state);
        let _ = state.update(Message::MoveDown);
        let _ = state.update(Message::MoveUp);
        assert_eq!(state.highlighted(), Some(&Choice::Messages));
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::SearchMessages("zzz".to_owned()))
        );
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn new_query_resets_the_highlight() {
        let rooms = [room("!a:x", "Alpha"), room("!b:x", "Beta")];
        let mut state = typed(&rooms, "");
        let _ = state.update(Message::MoveDown);
        assert_eq!(
            state.highlighted(),
            Some(&Choice::Room(RoomId::from("!b:x")))
        );
        let _ = state.update(Message::QueryChanged("a".to_owned()));
        assert_eq!(state.highlight, None);
        assert_eq!(
            state.highlighted(),
            Some(&Choice::Room(RoomId::from("!a:x")))
        );
    }

    #[test]
    fn highlight_follows_the_chosen_row_when_results_arrive() {
        let mut state = typed(&[], "al");
        let (users, directory) = searches(&mut state);
        state.on_event(&directory_answer(
            directory,
            vec![
                public("!one:x", Some("#one:x")),
                public("!two:x", Some("#two:x")),
            ],
        ));
        let _ = state.update(Message::MoveDown);
        assert_eq!(
            state.highlighted(),
            Some(&Choice::Public(RoomId::from("!two:x")))
        );

        // The people answer arrives later and is shown above the public rooms.
        state.on_event(&users_answer(users, vec![user("@alice:x", Some("Alice"))]));
        assert_eq!(state.rows().count(), 4, "three results and the message row");
        assert_eq!(
            state.highlighted(),
            Some(&Choice::Public(RoomId::from("!two:x")))
        );

        let _ = state.update(Message::Submit);
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::JoinRoom { target, .. })] => {
                assert_eq!(target, "#two:x");
            }
            other => panic!("expected one JoinRoom, got {other:?}"),
        }
    }

    #[test]
    fn escape_closes() {
        let mut state = typed(&[room("!a:x", "Alpha")], "al");
        let _ = state.update(Message::Escape);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
        assert!(state.query.is_empty());
        assert!(state.rooms.is_empty());
    }

    #[test]
    fn escape_while_opening_ignores_the_later_join() {
        let mut state = typed(&[], "club");
        let (_, directory) = searches(&mut state);
        state.on_event(&directory_answer(
            directory,
            vec![public("!club:x", Some("#club:x"))],
        ));
        let _ = state.update(Message::Activate(Choice::Public(RoomId::from("!club:x"))));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::JoinRoom { request, .. })] => *request,
            other => panic!("expected one JoinRoom, got {other:?}"),
        };

        let _ = state.update(Message::Escape);
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
        state.on_event(&Event::Rooms(RoomsEvt::Joined {
            request,
            room: RoomId::from("!club:x"),
        }));
        assert_eq!(state.take_outcome(), None);
        assert!(!state.is_open());
    }

    #[test]
    fn person_choice_waits_for_dm_ready() {
        let mut state = typed(&[], "alice");
        let (users, _) = searches(&mut state);
        state.on_event(&users_answer(users, vec![user("@alice:x", Some("Alice"))]));
        let _ = state.update(Message::Activate(Choice::Person(UserId::from("@alice:x"))));

        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::CreateDm { request, user })] => {
                assert_eq!(user, &UserId::from("@alice:x"));
                *request
            }
            other => panic!("expected one CreateDm, got {other:?}"),
        };
        assert!(state.is_open());
        assert_eq!(state.take_outcome(), None);

        state.on_event(&Event::Rooms(RoomsEvt::DmReady {
            request: RequestId::next(),
            room: RoomId::from("!stale:x"),
            existed: false,
        }));
        assert_eq!(state.take_outcome(), None);

        state.on_event(&Event::Rooms(RoomsEvt::DmReady {
            request,
            room: RoomId::from("!dm:x"),
            existed: false,
        }));
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!dm:x")))
        );
        assert!(!state.is_open());
    }

    #[test]
    fn public_room_already_joined_not_repeated() {
        let rooms = [room("!design:x", "Design review")];
        let mut state = typed(&rooms, "design");
        let (_, directory) = searches(&mut state);
        state.on_event(&directory_answer(
            directory,
            vec![
                public("!design:x", Some("#design:x")),
                public("!other:x", None),
            ],
        ));
        assert_eq!(
            choices(&state),
            vec![
                Choice::Room(RoomId::from("!design:x")),
                Choice::Public(RoomId::from("!other:x")),
            ]
        );
    }

    #[test]
    fn joined_space_is_not_suggested_as_public_room() {
        let mut space = room("!space:x", "Design space");
        space.is_space = true;
        let mut state = typed(&[space], "design");
        let (_, directory) = searches(&mut state);
        state.on_event(&directory_answer(
            directory,
            vec![
                public("!space:x", Some("#space:x")),
                public("!other:x", None),
            ],
        ));
        assert_eq!(
            choices(&state),
            vec![Choice::Public(RoomId::from("!other:x"))]
        );
    }

    #[test]
    fn joined_rooms_come_first_and_at_most_eight() {
        let rooms: Vec<RoomSummary> = (0..10)
            .map(|i| {
                let mut summary = room(&format!("!n{i}:x"), &format!("Note {i}"));
                if i < 4 {
                    summary.membership = Membership::Invited;
                }
                summary
            })
            .collect();
        let state = typed(&rooms, "");
        let expected: Vec<Choice> = [4, 5, 6, 7, 8, 9, 0, 1]
            .into_iter()
            .map(|i| Choice::Room(RoomId::from(format!("!n{i}:x").as_str())))
            .collect();
        assert_eq!(choices(&state), expected);
    }

    #[test]
    fn people_capped_at_five() {
        let mut state = typed(&[], "al");
        let (users, directory) = searches(&mut state);
        let hits: Vec<UserHit> = (0..7).map(|i| user(&format!("@u{i}:x"), None)).collect();
        state.on_event(&users_answer(users, hits));
        state.on_event(&directory_answer(directory, Vec::new()));
        let people = choices(&state)
            .into_iter()
            .filter(|choice| matches!(choice, Choice::Person(_)))
            .count();
        assert_eq!(people, MAX_PEOPLE);
    }

    #[test]
    fn public_rooms_capped_at_five() {
        let mut state = typed(&[], "club");
        let (_, directory) = searches(&mut state);
        let rooms: Vec<DirectoryRoom> = (0..7).map(|i| public(&format!("!p{i}:x"), None)).collect();
        state.on_event(&directory_answer(directory, rooms));
        assert_eq!(choices(&state).len(), MAX_PUBLIC);
    }

    #[test]
    fn public_row_shows_the_member_count_next_to_the_alias() {
        let mut room = public("!p1:x", Some("#lounge:x"));
        room.member_count = 1;
        assert_eq!(public_row(&room).detail, "#lounge:x · 1 member");
        room.member_count = 12;
        assert_eq!(public_row(&room).detail, "#lounge:x · 12 members");
        room.alias = None;
        assert_eq!(public_row(&room).detail, "12 members");
    }

    #[test]
    fn public_choice_waits_for_joined_and_joins_by_alias() {
        let mut state = typed(&[], "club");
        let (_, directory) = searches(&mut state);
        state.on_event(&directory_answer(
            directory,
            vec![public("!club:x", Some("#club:x"))],
        ));
        let _ = state.update(Message::Activate(Choice::Public(RoomId::from("!club:x"))));
        let request = match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::JoinRoom {
                    request,
                    target,
                    via,
                }),
            ] => {
                assert_eq!(target, "#club:x");
                assert_eq!(via, &vec!["x".to_owned()]);
                *request
            }
            other => panic!("expected one JoinRoom, got {other:?}"),
        };
        state.on_event(&Event::Rooms(RoomsEvt::Joined {
            request,
            room: RoomId::from("!club:x"),
        }));
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!club:x")))
        );
    }

    #[test]
    fn failed_opening_shows_error_and_keeps_dialog() {
        let mut state = typed(&[], "alice");
        let (users, _) = searches(&mut state);
        state.on_event(&users_answer(users, vec![user("@alice:x", None)]));
        let _ = state.update(Message::Activate(Choice::Person(UserId::from("@alice:x"))));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::CreateDm { request, .. })] => *request,
            other => panic!("expected one CreateDm, got {other:?}"),
        };
        state.on_event(&Event::Error {
            area: lattice_core::api::Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.is_open());
        assert!(state.failed);
        assert!(state.pending.is_none());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn failed_search_counts_as_no_results() {
        let mut state = typed(&[], "alice");
        let (users, directory) = searches(&mut state);
        state.on_event(&search_error(users));
        assert!(state.searching(), "the directory search is still awaited");
        assert!(!state.shows_no_results());

        state.on_event(&search_error(directory));
        assert!(!state.searching());
        assert!(state.shows_no_results());
        assert!(!state.failed, "a failed search is not a failed opening");
    }

    #[test]
    fn no_match_and_answered_shows_no_results() {
        let mut state = typed(&[room("!a:x", "Alpha")], "zzz");
        let (users, directory) = searches(&mut state);
        assert!(state.searching());
        state.on_event(&users_answer(users, Vec::new()));
        state.on_event(&directory_answer(directory, Vec::new()));
        assert!(!state.searching());
        assert!(!state.has_matches());
        assert!(state.shows_no_results());
    }

    #[test]
    fn message_row_searches_the_query_when_no_room_matches() {
        let mut state = typed(&[], "polish");
        let (users, directory) = searches(&mut state);
        state.on_event(&users_answer(users, Vec::new()));
        state.on_event(&directory_answer(directory, Vec::new()));
        assert!(state.shows_no_results());
        assert!(state.rows().map(|row| &row.choice).eq([&Choice::Messages]));

        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::SearchMessages("polish".to_owned()))
        );
    }

    #[test]
    fn message_row_is_not_a_match() {
        let mut state = typed(&[], "zzz");
        let (users, directory) = searches(&mut state);
        assert!(!state.has_matches());
        assert!(state.searching());
        state.on_event(&users_answer(users, Vec::new()));
        state.on_event(&directory_answer(directory, Vec::new()));
        assert!(state.shows_no_results());
    }

    #[test]
    fn no_message_row_for_a_blank_query() {
        let state = typed(&[room("!a:x", "Alpha")], "   ");
        assert!(state.rows().all(|row| row.choice != Choice::Messages));
    }

    #[test]
    fn no_results_hidden_below_min_chars_without_local_match() {
        let state = typed(&[room("!a:x", "Alpha")], "q");
        assert!(!state.shows_no_results());
        let state = typed(&[room("!a:x", "Alpha")], "al");
        assert!(!state.sections.is_empty());
        assert!(!state.shows_no_results());
    }
}
