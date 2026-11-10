//! Start-chat dialog (F44b), from element-web's InviteDialog in direct-message mode: a search
//! for people by name or Matrix ID, the results, and Go, which opens a direct message with the
//! person picked (the existing one when there is one).
//!
//! The dialog never talks to the core. `update` queues a [`Command`], the app sends what
//! [`State::take_outbox`] returns, and the core's answer comes back to [`State::on_event`].
//! Only the answers to our own requests count. The search is sent once the typing paused for
//! [`DEBOUNCE`]: a pause tick of an older query does nothing. The app builds the dialog with
//! [`State::dialog`] and closes it on the [`Outcome`] it takes.

use std::time::{Duration, Instant};

use iced::alignment::Vertical;
use iced::widget::button::{self, Status};
use iced::widget::text::Wrapping;
use iced::widget::{Column, Row, button as button_widget, column, container, operation, row, text};
use iced::{Element, Length, Subscription, Task, widget};
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt, UserHit};
use lattice_core::api::{Command, Event, RequestId, RoomId, UserId};

use crate::t;
use crate::theme;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::modal::Dialog;
use crate::widgets::spinner;
use crate::widgets::text_field::{TextField, text_field};

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// Side of the spinner shown while the direct message opens, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Shortest term (in characters) that is sent to the core.
const MIN_SEARCH_CHARS: usize = 2;

/// People asked for at most.
const SEARCH_LIMIT: u64 = 10;

/// Pause after the last keystroke before the search is sent.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// Stable ID of the search field, so the app can focus it (see [`State::focus_task`]).
const FIELD_ID: &str = "w11-start-dm-field";

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is shown.
    open: bool,
    /// The text typed in the search field.
    query: String,
    /// Counts the queries typed: the pause tick of an older query is stale.
    generation: u64,
    /// Where the people search stands.
    search: Search,
    /// The rows shown (a typed Matrix ID first, then the people), computed when the query or
    /// the answer change, so that the view only walks them.
    rows: Vec<Entry>,
    /// The people of the last answer to the search.
    users: Vec<UserHit>,
    /// The last search failed; the dialog shows an error line instead of the results. Cleared
    /// by the next search.
    search_failed: bool,
    /// The person picked: Go opens a direct message with them.
    picked: Option<UserId>,
    /// The direct message being opened, while the core answers.
    opening: Option<Opening>,
    /// The last opening failed; the dialog shows an error line.
    failed: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, until the app takes it.
    outcome: Option<Outcome>,
}

/// Where the people search stands: which request is the latest, and whether its answer came.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Search {
    /// Not searched (the query is too short, or still being typed).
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
}

/// A direct message being opened: the request asked to the core and the spinner's clock.
#[derive(Debug, Clone)]
struct Opening {
    /// The request answered by `DmReady` (or by an error).
    request: RequestId,
    /// When the wait started: the spinner turns from here.
    started: Instant,
    /// The last frame of the spinner.
    now: Instant,
}

/// One row of the results: the person, the name shown and the line under it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    /// The person the row picks.
    id: UserId,
    /// The name shown first (the user ID when there is no display name).
    name: String,
    /// The user ID under the name (empty when the name is the user ID).
    detail: String,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed in the search field.
    QueryChanged(String),
    /// A row was clicked: its person is picked.
    Pick(UserId),
    /// Go (the button, or Enter in the search field).
    Go,
    /// Cancel (the button).
    Cancel,
    /// The pause after a query ran out: the search is sent when `generation` is still the
    /// latest one.
    SearchDue(u64),
    /// A frame of the spinner, while the direct message opens.
    Tick(Instant),
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The direct message is there: open it.
    OpenRoom(RoomId),
    /// Closed without a room (Cancel).
    Closed,
}

impl State {
    /// Opens the dialog with an empty search.
    pub fn open(&mut self) {
        self.reset();
        self.open = true;
        self.outcome = None;
    }

    /// Closes the dialog without an outcome (the app's session ended).
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Cancels the dialog, unless a direct message is being opened: the request cannot be
    /// stopped. The app closes the dialog on the [`Outcome::Closed`] it takes.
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

    /// Whether a direct message is being opened. The close button is off meanwhile.
    pub fn busy(&self) -> bool {
        self.opening.is_some()
    }

    /// The core is not connected, so the request was not sent. A direct message being opened
    /// stops waiting and shows its failure; else the search being awaited is answered as failed.
    /// No search runs while a direct message opens, so the two cannot be mixed up.
    pub fn send_failed(&mut self) {
        if self.opening.take().is_some() {
            self.failed = true;
        } else if let Search::Waiting(request) = self.search {
            self.search = Search::Answered(request);
            self.fail_search();
        }
    }

    /// The generation of the latest query: the pause tick of the search carries it. The
    /// gallery page sends that tick at once, as it has no timer.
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

    /// The spinner frames, while a direct message opens. Nothing otherwise.
    pub fn subscription(&self) -> Subscription<Message> {
        if self.busy() {
            spinner::ticks().map(Message::Tick)
        } else {
            Subscription::none()
        }
    }

    /// Handles a message. The task is the pause of the search after a typed query.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick(now) => {
                if let Some(opening) = self.opening.as_mut() {
                    opening.now = now;
                }
                Task::none()
            }
            // Nothing is changed while the dialog is closed or a direct message is opened.
            _ if !self.open || self.busy() => Task::none(),
            Message::QueryChanged(query) => self.set_query(query),
            Message::Pick(user) => {
                self.picked = Some(user);
                Task::none()
            }
            Message::Go => {
                self.go();
                Task::none()
            }
            Message::Cancel => {
                self.cancel();
                Task::none()
            }
            Message::SearchDue(generation) => {
                self.send_search(generation);
                Task::none()
            }
        }
    }

    /// Applies a core event: the answer to the search shows the people, the answer to our
    /// direct message closes the dialog on its room, and a failure keeps it open with an error
    /// line. Other requests' answers are ignored.
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Rooms(RoomsEvt::UserSearchResults { request, users })
                if self.search.accepts(*request) =>
            {
                self.search = Search::Answered(*request);
                self.users = users.clone();
                self.refresh();
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.search.awaits(*request) => {
                self.search = Search::Answered(*request);
                self.fail_search();
            }
            Event::Rooms(RoomsEvt::DmReady { request, room, .. }) if self.is_opening(*request) => {
                self.reset();
                self.outcome = Some(Outcome::OpenRoom(room.clone()));
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.is_opening(*request) => {
                self.opening = None;
                self.failed = true;
            }
            _ => {}
        }
    }

    /// The dialog over the app's modal: the title, the search and the results, Cancel and Go.
    /// `wrap` turns the dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        Dialog::new(t!("w11-start-dm-title"), self.body().map(wrap))
            .secondary(
                t!("w11-start-dm-cancel"),
                (!self.busy()).then(|| wrap(Message::Cancel)),
            )
            .primary(
                t!("w11-start-dm-go"),
                self.can_go().then(|| wrap(Message::Go)),
            )
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// A failed search: no people, and the error line instead of the results.
    fn fail_search(&mut self) {
        self.users.clear();
        self.search_failed = true;
        self.refresh();
    }

    /// Whether Go is allowed: a person is picked, and no direct message is being opened.
    fn can_go(&self) -> bool {
        self.open && !self.busy() && self.picked.is_some()
    }

    /// Whether `request` is the one the direct message is opened with.
    fn is_opening(&self, request: RequestId) -> bool {
        self.opening
            .as_ref()
            .is_some_and(|opening| opening.request == request)
    }

    /// The query, without the spaces around it.
    fn term(&self) -> &str {
        self.query.trim()
    }

    /// Stores the new query and starts its pause. The results of the previous query go, the
    /// pick is dropped, and the answers to it are stale. A term too short to search starts no
    /// pause.
    fn set_query(&mut self, query: String) -> Task<Message> {
        self.query = query;
        self.generation = self.generation.wrapping_add(1);
        self.search = Search::Idle;
        self.search_failed = false;
        self.users.clear();
        self.picked = None;
        self.refresh();
        if self.term().chars().count() < MIN_SEARCH_CHARS {
            return Task::none();
        }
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

    /// Asks the core for the people matching the query, when `generation` is still the latest
    /// one and the term is long enough.
    fn send_search(&mut self, generation: u64) {
        if generation != self.generation || self.term().chars().count() < MIN_SEARCH_CHARS {
            return;
        }
        let request = RequestId::next();
        self.outbox.push(Command::Rooms(RoomsCmd::SearchUsers {
            request,
            term: self.term().to_owned(),
            limit: SEARCH_LIMIT,
        }));
        self.search = Search::Waiting(request);
        self.search_failed = false;
    }

    /// Queues the direct message with the person picked, when Go is allowed.
    fn go(&mut self) {
        let Some(user) = self.picked.clone() else {
            return;
        };
        if !self.can_go() {
            return;
        }
        let request = RequestId::next();
        let now = Instant::now();
        self.opening = Some(Opening {
            request,
            started: now,
            now,
        });
        self.failed = false;
        self.outbox
            .push(Command::Rooms(RoomsCmd::CreateDm { request, user }));
    }

    /// Recomputes the rows from the query and the last answer.
    fn refresh(&mut self) {
        let mut rows = Vec::new();
        if is_user_id(self.term()) {
            let typed = UserId::from(self.term());
            if !self.users.iter().any(|user| user.id == typed) {
                rows.push(Entry {
                    name: typed.as_str().to_owned(),
                    detail: String::new(),
                    id: typed,
                });
            }
        }
        rows.extend(self.users.iter().map(user_entry));
        self.rows = rows;
    }

    /// Clears the fields and closes the dialog. The outcome is left alone. The generation moves
    /// on, so that the pause of a query typed before is stale.
    fn reset(&mut self) {
        self.open = false;
        self.query.clear();
        self.generation = self.generation.wrapping_add(1);
        self.search = Search::Idle;
        self.search_failed = false;
        self.rows.clear();
        self.users.clear();
        self.picked = None;
        self.opening = None;
        self.failed = false;
    }

    /// Whether the dialog says "No results": a term long enough to be searched was answered
    /// with no people, and no typed Matrix ID is shown.
    fn shows_no_results(&self) -> bool {
        self.rows.is_empty()
            && !self.search_failed
            && self.term().chars().count() >= MIN_SEARCH_CHARS
            && matches!(self.search, Search::Answered(_))
    }

    /// The search field, the rows, the spinner and the error line.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let busy = self.busy();
        let search_label = t!("w11-start-dm-search");
        let placeholder = t!("w11-start-dm-placeholder");

        let field = text_field(
            Some(search_label.as_str()),
            &self.query,
            placeholder.as_str(),
            Message::QueryChanged,
        )
        .id(field_id())
        .on_submit(Message::Go);

        let mut list = Column::new().spacing(tokens.space.x1);
        for entry in &self.rows {
            let selected = self.picked.as_ref() == Some(&entry.id);
            let on_press = (!busy).then(|| Message::Pick(entry.id.clone()));
            list = list.push(row_view(entry, selected, on_press));
        }

        let mut column = Column::new()
            .spacing(tokens.space.x3)
            .push(field_view(field, busy))
            .push(list);

        if self.search_failed {
            column = column.push(
                text(t!("w11-start-dm-search-failed"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_critical_primary),
            );
        } else if self.shows_no_results() {
            column = column.push(
                text(t!("w11-start-dm-no-results"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
            );
        }
        if let Some(opening) = self.opening.as_ref() {
            let phase = spinner::phase_at(opening.started, opening.now);
            column = column.push(
                Row::new()
                    .spacing(tokens.space.x2)
                    .align_y(Vertical::Center)
                    .push(spinner::spinner(SPINNER_SIZE, phase))
                    .push(text(t!("w11-start-dm-opening")).size(tokens.font.size_body_sm)),
            );
        }
        if self.failed {
            column = column.push(
                text(t!("w11-start-dm-failed"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_critical_primary),
            );
        }
        column.into()
    }
}

/// The search field, locked while the direct message opens.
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

/// Whether `term` is a full Matrix ID (`@localpart:server`), by the rule the composer uses for
/// the user IDs of its commands.
fn is_user_id(term: &str) -> bool {
    term.starts_with('@') && term.contains(':') && !term.contains(char::is_whitespace)
}

/// The row of a person: the display name, with the user ID under it when there is a name.
fn user_entry(user: &UserHit) -> Entry {
    let (name, detail) = match &user.display_name {
        Some(name) => (name.clone(), user.id.as_str().to_owned()),
        None => (user.id.as_str().to_owned(), String::new()),
    };
    Entry {
        id: user.id.clone(),
        name,
        detail,
    }
}

/// One result row: avatar, name and user ID. It is a button sending `on_press` (none while a
/// direct message opens), highlighted when it is the person picked.
fn row_view<'a>(entry: &Entry, selected: bool, on_press: Option<Message>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let avatar: Element<'a, Message> = Avatar::new(entry.id.as_str(), Some(entry.name.as_str()))
        .size(avatar::MD)
        .view();
    let name = text(entry.name.clone())
        .size(tokens.font.size_body_md)
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let name = container(name).width(Length::Fill).clip(true);
    let detail = text(entry.detail.clone())
        .size(tokens.font.size_body_sm)
        .color(colors.text_secondary)
        .wrapping(Wrapping::None);
    let detail = container(detail).width(Length::Fill).clip(true);
    let body = column![name, detail]
        .spacing(tokens.space.x1)
        .width(Length::Fill);
    let content = row![avatar, body]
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
    use lattice_core::api::{Area, ErrorKind};

    /// A person found, with an optional display name.
    fn hit(id: &str, name: Option<&str>) -> UserHit {
        UserHit {
            id: UserId::from(id),
            display_name: name.map(str::to_owned),
            avatar: None,
        }
    }

    /// The searches queued since the last call: their requests and terms.
    fn searches(state: &mut State) -> Vec<(RequestId, String)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::SearchUsers { request, term, .. }) => {
                    Some((request, term))
                }
                _ => None,
            })
            .collect()
    }

    /// The direct messages queued since the last call: their requests and people.
    fn dms(state: &mut State) -> Vec<(RequestId, UserId)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::CreateDm { request, user }) => Some((request, user)),
                _ => None,
            })
            .collect()
    }

    /// An open dialog where `query` was typed, its pause ran out, and the search was answered
    /// with `users`.
    fn answered(query: &str, users: Vec<UserHit>) -> State {
        let mut state = State::default();
        state.open();
        let _ = state.update(Message::QueryChanged(query.to_owned()));
        let generation = state.generation();
        let _ = state.update(Message::SearchDue(generation));
        let (request, _) = searches(&mut state).remove(0);
        state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
            request,
            users,
        }));
        state
    }

    #[test]
    fn typing_queues_one_search_after_the_pause() {
        let mut state = State::default();
        state.open();
        let _ = state.update(Message::QueryChanged("an".to_owned()));
        let stale = state.generation();
        let _ = state.update(Message::QueryChanged("ann".to_owned()));
        let due = state.generation();
        let _ = state.update(Message::SearchDue(stale));
        assert!(searches(&mut state).is_empty());
        let _ = state.update(Message::SearchDue(due));
        let requests = searches(&mut state);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].1, "ann");
    }

    #[test]
    fn a_short_term_is_not_searched() {
        let mut state = State::default();
        state.open();
        let _ = state.update(Message::QueryChanged("a".to_owned()));
        let generation = state.generation();
        let _ = state.update(Message::SearchDue(generation));
        assert!(searches(&mut state).is_empty());
        assert!(state.rows.is_empty());
    }

    #[test]
    fn stale_results_are_ignored() {
        let mut state = State::default();
        state.open();
        let _ = state.update(Message::QueryChanged("ann".to_owned()));
        let _ = state.update(Message::SearchDue(state.generation()));
        let (old, _) = searches(&mut state).remove(0);
        let _ = state.update(Message::QueryChanged("bob".to_owned()));
        let _ = state.update(Message::SearchDue(state.generation()));
        let (latest, _) = searches(&mut state).remove(0);
        state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
            request: old,
            users: vec![hit("@ann:lattice.test", Some("Ann"))],
        }));
        assert!(state.rows.is_empty());
        state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
            request: latest,
            users: vec![hit("@bob:lattice.test", Some("Bob"))],
        }));
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].id, UserId::from("@bob:lattice.test"));
    }

    #[test]
    fn a_typed_matrix_id_is_its_own_first_row() {
        let state = answered(
            "@dave:lattice.test",
            vec![hit("@ann:lattice.test", Some("Ann"))],
        );
        assert_eq!(state.rows.len(), 2);
        assert_eq!(state.rows[0].id, UserId::from("@dave:lattice.test"));
        assert_eq!(state.rows[1].id, UserId::from("@ann:lattice.test"));
    }

    #[test]
    fn a_typed_matrix_id_already_in_the_results_is_not_repeated() {
        let state = answered(
            "@dave:lattice.test",
            vec![hit("@dave:lattice.test", Some("Dave"))],
        );
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].name, "Dave");
    }

    #[test]
    fn go_is_disabled_until_a_pick() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        assert!(!state.can_go());
        let _ = state.update(Message::Go);
        assert!(dms(&mut state).is_empty());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        assert!(state.can_go());
    }

    #[test]
    fn go_sends_create_dm_with_the_picked_user() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let sent = dms(&mut state);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, UserId::from("@ann:lattice.test"));
        assert!(state.busy());
        assert!(!state.can_go());
    }

    #[test]
    fn dm_ready_for_our_request_closes_and_opens_the_room() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let (request, _) = dms(&mut state).remove(0);
        state.on_event(&Event::Rooms(RoomsEvt::DmReady {
            request,
            room: RoomId::from("!dm:lattice.test"),
            existed: false,
        }));
        assert!(!state.is_open());
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!dm:lattice.test")))
        );
    }

    #[test]
    fn dm_ready_for_another_request_is_ignored() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let _ = dms(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::DmReady {
            request: RequestId::next(),
            room: RoomId::from("!other:lattice.test"),
            existed: true,
        }));
        assert!(state.is_open());
        assert!(state.busy());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn failure_keeps_the_dialog_open_with_an_error() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let (request, _) = dms(&mut state).remove(0);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.is_open());
        assert!(state.failed);
        assert!(!state.busy());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn cancel_is_refused_while_the_direct_message_opens() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let _ = state.update(Message::Cancel);
        assert!(state.is_open());
        assert_eq!(state.take_outcome(), None);
    }

    /// An open dialog where `query` was typed and its search is asked, not answered yet.
    fn asked(query: &str) -> State {
        let mut state = State::default();
        state.open();
        let _ = state.update(Message::QueryChanged(query.to_owned()));
        let generation = state.generation();
        let _ = state.update(Message::SearchDue(generation));
        state
    }

    #[test]
    fn a_failed_search_shows_its_line_and_the_next_search_clears_it() {
        let mut state = asked("ann");
        let (request, _) = searches(&mut state).remove(0);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.search_failed);
        assert!(state.rows.is_empty());
        assert!(!state.shows_no_results());
        let _ = state.update(Message::QueryChanged("anna".to_owned()));
        let generation = state.generation();
        let _ = state.update(Message::SearchDue(generation));
        assert_eq!(searches(&mut state).len(), 1);
        assert!(!state.search_failed);
    }

    #[test]
    fn a_send_that_fails_while_searching_shows_the_search_failure() {
        let mut state = asked("ann");
        let _ = searches(&mut state);
        state.send_failed();
        assert!(state.search_failed);
        assert!(!state.busy());
        assert!(state.is_open());
    }

    #[test]
    fn a_send_that_fails_stops_the_direct_message_wait() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let _ = dms(&mut state);
        state.send_failed();
        assert!(!state.busy());
        assert!(state.failed);
        assert!(state.is_open());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn reopening_after_a_failure_is_fresh() {
        let mut state = asked("ann");
        let _ = searches(&mut state);
        state.send_failed();
        state.open();
        assert!(state.is_open());
        assert!(!state.search_failed);
        assert!(!state.busy());
        assert!(state.query.is_empty());
    }
}
