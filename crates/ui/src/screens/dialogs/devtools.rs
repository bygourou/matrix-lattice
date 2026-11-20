//! Developer tools dialog (F62b): explores the raw state events of the open room, sends custom
//! timeline or state events from JSON, and reads and writes the account data (of the room, or
//! global). The dialog never talks to the core: it queues the commands the app sends, and the
//! answers come back to [`State::on_event`]. One request is awaited at a time; a screen left
//! while its request is awaited ignores the late answer.
//!
//! Screens form a stack: Back returns to the screen the current one was opened from, and on the
//! first screen it closes the dialog. Escape acts as Back (see [`State::subscription`]). While a
//! request is awaited, the navigation waits for its answer: only Back, Close and the edits act.
//! Back drops the screen with its request, so no screen is left waiting. The app builds the
//! dialog with [`State::dialog`] and writes what [`State::take_clipboard`] returns.

use std::collections::BTreeMap;

use iced::alignment::Vertical;
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{column, row, text, text_editor};
use iced::{Element, Subscription};
use lattice_core::api::rooms::{AccountDataSource, RoomsCmd, RoomsEvt, StateEventSource};
use lattice_core::api::{Command, ErrorKind, Event, EventId, RequestId, RoomId};

use super::devtools_views::{
    account_view, form_view, home, json_view, room_state_view, state_keys_view,
};
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::modal::Dialog;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 560.0;

/// The content a new send form starts with.
const EMPTY_CONTENT: &str = "{}";

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// The room explored.
    room: Option<RoomId>,
    /// The name of the room, shown in the header.
    room_name: String,
    /// The screen shown.
    screen: Screen,
    /// The screens to go back to, the last one on top.
    stack: Vec<Screen>,
    /// The request whose answer is awaited, if one is.
    awaiting: Option<RequestId>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// The text waiting for the app to write it to the clipboard.
    clipboard: Option<String>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
}

/// The screen shown. Each variant is one level of the tools.
#[derive(Debug, Default)]
enum Screen {
    /// The four entries.
    #[default]
    Home,
    /// Level 1: the state event types of the room, with their counts.
    RoomState(Load<RoomEvents>),
    /// Level 2: the state keys of one state event type.
    StateKeys {
        /// The event type.
        event_type: String,
        /// The state events of this type.
        events: Vec<StateEventSource>,
    },
    /// Level 3: the JSON of one event or account data type.
    Json {
        /// What the JSON is, for Edit.
        origin: Origin,
        /// The pretty-printed JSON.
        json: String,
    },
    /// The send form.
    Form(Form),
    /// The account data types of a scope, and the lookup of one type.
    AccountData {
        /// The room or the global account data.
        scope: Scope,
        /// The types that are set.
        entries: Load<Vec<AccountDataSource>>,
        /// The lookup of the type typed in the field.
        lookup: Lookup,
        /// The type typed for the lookup.
        lookup_type: String,
    },
}

/// What a request is for: the state of a screen while its answer is awaited, or the answer.
#[derive(Debug)]
pub(super) enum Load<T> {
    /// The answer is awaited.
    Loading,
    /// The answer came.
    Ready(T),
    /// The request failed, or the core was not reached.
    Failed(ErrorKind),
}

/// The state events of the room, with the events of each type counted once, when they arrive.
#[derive(Debug)]
pub(super) struct RoomEvents {
    /// The events, as the core gave them.
    pub(super) events: Vec<StateEventSource>,
    /// The event types with their counts, sorted by type.
    pub(super) types: Vec<(String, usize)>,
}

/// The state of the account data lookup.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum Lookup {
    /// Nothing looked up.
    #[default]
    Idle,
    /// The type is being looked up.
    Loading,
    /// The type is not set.
    Absent,
    /// The lookup failed.
    Failed(ErrorKind),
}

/// Where the JSON of a level 3 screen came from, which Edit needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Origin {
    /// A raw state event: Edit sends its content as a state event with the same type and key.
    State {
        /// The event type.
        event_type: String,
        /// The state key.
        state_key: String,
    },
    /// An account data type: Edit writes it in the same scope.
    Account {
        /// The room or the global account data.
        scope: Scope,
        /// The account data type.
        event_type: String,
    },
}

/// Whether account data is the room's or the account's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The room's account data.
    Room,
    /// The global account data.
    Global,
}

/// What the send form sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    /// A custom message-like event.
    Timeline,
    /// A custom state event.
    State,
    /// Account data of a scope.
    Account(Scope),
}

/// The send form: the type, the state key (for a state event) and the JSON content.
#[derive(Debug)]
pub(super) struct Form {
    /// What the form sends.
    pub(super) target: Target,
    /// The event type typed.
    pub(super) event_type: String,
    /// The state key typed, for a state event.
    pub(super) state_key: String,
    /// The content typed, as JSON text.
    pub(super) content: text_editor::Content,
    /// Where the send stands.
    pub(super) phase: Phase,
}

/// Where a send stands.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum Phase {
    /// Nothing sent yet, or the last send was reset by an edit.
    #[default]
    Idle,
    /// The answer is awaited.
    Sending,
    /// Sent.
    Sent(Sent),
    /// Refused or failed; the form keeps what was typed.
    Failed(ErrorKind),
}

/// What a successful send gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sent {
    /// An event, with the ID the server gave it.
    Event(EventId),
    /// Account data, written.
    Saved,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Go back to the previous screen; on the first screen, close the dialog. Escape sends it.
    Back,
    /// Close the dialog.
    Close,
    /// Copy the room ID to the clipboard.
    CopyRoomId,
    /// Explore the raw state events of the room.
    ExploreRoomState,
    /// Explore the account data of a scope.
    ExploreAccountData(Scope),
    /// Open the send form of a timeline event.
    OpenTimelineForm,
    /// Open the send form of a custom state event.
    OpenStateForm,
    /// Open the send form of account data of a scope.
    OpenAccountForm(Scope),
    /// Open the state keys of an event type, or its only event.
    PickType(String),
    /// Open the event of a state key of the open event type.
    PickKey(String),
    /// Open the JSON of an account data type of the list.
    PickAccountType(String),
    /// Copy the JSON shown.
    CopyJson,
    /// Open the send form with the JSON shown.
    EditJson,
    /// The account data type typed for the lookup changed.
    LookupTypeChanged(String),
    /// Look the typed account data type up.
    LookUp,
    /// The event type of the send form changed.
    FormTypeChanged(String),
    /// The state key of the send form changed.
    FormKeyChanged(String),
    /// The state event box of the send form was ticked or unticked.
    FormToggleState,
    /// An edit of the content of the send form.
    FormEdit(text_editor::Action),
    /// Send the form.
    Send,
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Closed.
    Closed,
}

impl State {
    /// Opens the dialog on `room`, named `room_name`, at the home screen.
    pub fn open(&mut self, room: RoomId, room_name: String) {
        self.reset();
        self.room = Some(room);
        self.room_name = room_name;
        self.open = true;
        self.outcome = None;
    }

    /// Closes the dialog without an outcome (the app's session ended). A request still awaited
    /// is forgotten: its late answer is ignored.
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Takes the commands the app must send.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the text the app must write to the clipboard, if a copy was asked.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.clipboard.take()
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The core is not connected, so the request was not sent: the screen shows the failure.
    pub fn send_failed(&mut self) {
        if self.awaiting.take().is_some() {
            self.fail(ErrorKind::Network);
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        // The navigation waits for the awaited answer: a screen pushed over it would be left
        // loading, since its answer would have no request to come back to.
        if self.awaiting.is_some() && navigates(&message) {
            return;
        }
        match message {
            Message::Back => self.back(),
            Message::Close => self.finish(),
            Message::CopyRoomId => {
                self.clipboard = self.room.as_ref().map(|room| room.as_str().to_owned());
            }
            Message::ExploreRoomState => self.explore_room_state(),
            Message::ExploreAccountData(scope) => self.explore_account_data(scope),
            Message::OpenTimelineForm => self.push(Screen::Form(Form::new(
                Target::Timeline,
                String::new(),
                String::new(),
                EMPTY_CONTENT,
            ))),
            Message::OpenStateForm => self.push(Screen::Form(Form::new(
                Target::State,
                String::new(),
                String::new(),
                EMPTY_CONTENT,
            ))),
            Message::OpenAccountForm(scope) => self.push(Screen::Form(Form::new(
                Target::Account(scope),
                String::new(),
                String::new(),
                EMPTY_CONTENT,
            ))),
            Message::PickType(event_type) => self.pick_type(&event_type),
            Message::PickKey(state_key) => self.pick_key(&state_key),
            Message::PickAccountType(event_type) => self.pick_account_type(&event_type),
            Message::CopyJson => {
                if let Screen::Json { json, .. } = &self.screen {
                    self.clipboard = Some(json.clone());
                }
            }
            Message::EditJson => self.edit_json(),
            Message::LookupTypeChanged(value) => {
                if let Screen::AccountData { lookup_type, .. } = &mut self.screen {
                    *lookup_type = value;
                }
            }
            Message::LookUp => self.look_up(),
            Message::FormTypeChanged(value) => {
                if let Some(form) = self.form_mut() {
                    form.event_type = value;
                    form.edited();
                }
            }
            Message::FormKeyChanged(value) => {
                if let Some(form) = self.form_mut() {
                    form.state_key = value;
                    form.edited();
                }
            }
            Message::FormToggleState => {
                if let Some(form) = self.form_mut() {
                    form.target = match form.target {
                        Target::Timeline => Target::State,
                        Target::State => Target::Timeline,
                        Target::Account(scope) => Target::Account(scope),
                    };
                    form.edited();
                }
            }
            Message::FormEdit(action) => {
                if let Some(form) = self.form_mut() {
                    form.content.perform(action);
                    form.edited();
                }
            }
            Message::Send => self.send(),
        }
    }

    /// Gives a core answer to the dialog: only the answer to the awaited request is taken.
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Rooms(RoomsEvt::RoomState {
                request, events, ..
            }) if self.take_awaited(*request) => {
                if let Screen::RoomState(load) = &mut self.screen {
                    *load = Load::Ready(RoomEvents::new(events.clone()));
                }
            }
            Event::Rooms(RoomsEvt::AccountData {
                request, entries, ..
            }) if self.take_awaited(*request) => {
                if let Screen::AccountData { entries: load, .. } = &mut self.screen {
                    *load = Load::Ready(entries.clone());
                }
            }
            Event::Rooms(RoomsEvt::AccountDataEntry {
                request,
                event_type,
                json,
                ..
            }) if self.take_awaited(*request) => self.lookup_answered(event_type, json.as_deref()),
            Event::Rooms(RoomsEvt::CustomEventSent { request, event_id })
                if self.take_awaited(*request) =>
            {
                self.sent(Sent::Event(event_id.clone()));
            }
            Event::Rooms(RoomsEvt::AccountDataSet { request }) if self.take_awaited(*request) => {
                self.sent(Sent::Saved);
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.take_awaited(*request) => self.fail(kind.clone()),
            _ => {}
        }
    }

    /// The header with the room, the screen, and the Back button. `wrap` turns the dialog's
    /// messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        Dialog::new(t!("w11-devtools-title"), self.body().map(wrap))
            .secondary(t!("w5-action-close"), Some(wrap(Message::Close)))
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// Escape goes back while the dialog is open.
    pub fn subscription(&self) -> Subscription<Message> {
        if !self.open {
            return Subscription::none();
        }
        iced::event::listen_with(key_message)
    }

    /// Empties the dialog and closes it. The outcome is left alone; the commands queued stay.
    fn reset(&mut self) {
        self.open = false;
        self.room = None;
        self.room_name.clear();
        self.screen = Screen::Home;
        self.stack.clear();
        self.awaiting = None;
        self.clipboard = None;
    }

    /// Closes the dialog and records that it was closed.
    fn finish(&mut self) {
        self.reset();
        self.outcome = Some(Outcome::Closed);
    }

    /// Goes back to the previous screen, or closes the dialog from the first one. The screen left
    /// goes with the request it awaited: that request is forgotten and its late answer ignored.
    fn back(&mut self) {
        match self.stack.pop() {
            Some(previous) => {
                self.awaiting = None;
                self.screen = previous;
            }
            None => self.finish(),
        }
    }

    /// Shows `next`; the screen left is kept to go back to. Only called when no request is
    /// awaited (see [`State::update`]), so the screen left is never waiting.
    fn push(&mut self, next: Screen) {
        let previous = std::mem::replace(&mut self.screen, next);
        self.stack.push(previous);
    }

    /// Whether `request` is the awaited one; if it is, it is no longer awaited.
    fn take_awaited(&mut self, request: RequestId) -> bool {
        if self.awaiting == Some(request) {
            self.awaiting = None;
            true
        } else {
            false
        }
    }

    /// The send form on screen, if the form is on screen.
    fn form_mut(&mut self) -> Option<&mut Form> {
        match &mut self.screen {
            Screen::Form(form) => Some(form),
            _ => None,
        }
    }

    /// Asks the core for the raw state events of the room.
    fn explore_room_state(&mut self) {
        let Some(room) = self.room.clone() else {
            return;
        };
        let request = RequestId::next();
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetRoomState { request, room }));
        self.push(Screen::RoomState(Load::Loading));
        self.awaiting = Some(request);
    }

    /// Asks the core for the account data types of a scope.
    fn explore_account_data(&mut self, scope: Scope) {
        let Some(room) = self.room.clone() else {
            return;
        };
        let request = RequestId::next();
        self.outbox.push(Command::Rooms(RoomsCmd::GetAccountData {
            request,
            room: room_of(scope, room),
        }));
        self.push(Screen::AccountData {
            scope,
            entries: Load::Loading,
            lookup: Lookup::Idle,
            lookup_type: String::new(),
        });
        self.awaiting = Some(request);
    }

    /// Opens the event type: its only event at once, else the list of its state keys.
    fn pick_type(&mut self, event_type: &str) {
        let Screen::RoomState(Load::Ready(room)) = &self.screen else {
            return;
        };
        let matching: Vec<StateEventSource> = room
            .events
            .iter()
            .filter(|event| event.event_type == event_type)
            .cloned()
            .collect();
        if matching.is_empty() {
            return;
        }
        let next = if matching.len() == 1 {
            let only = &matching[0];
            Screen::Json {
                origin: Origin::State {
                    event_type: event_type.to_owned(),
                    state_key: only.state_key.clone(),
                },
                json: only.json.clone(),
            }
        } else {
            Screen::StateKeys {
                event_type: event_type.to_owned(),
                events: matching,
            }
        };
        self.push(next);
    }

    /// Opens the event of a state key of the event type on screen.
    fn pick_key(&mut self, state_key: &str) {
        let Screen::StateKeys { event_type, events } = &self.screen else {
            return;
        };
        let Some(event) = events.iter().find(|event| event.state_key == state_key) else {
            return;
        };
        let next = Screen::Json {
            origin: Origin::State {
                event_type: event_type.clone(),
                state_key: state_key.to_owned(),
            },
            json: event.json.clone(),
        };
        self.push(next);
    }

    /// Opens the JSON of an account data type of the list on screen.
    fn pick_account_type(&mut self, event_type: &str) {
        let Screen::AccountData {
            scope,
            entries: Load::Ready(entries),
            ..
        } = &self.screen
        else {
            return;
        };
        let Some(entry) = entries.iter().find(|entry| entry.event_type == event_type) else {
            return;
        };
        let next = Screen::Json {
            origin: Origin::Account {
                scope: *scope,
                event_type: event_type.to_owned(),
            },
            json: entry.json.clone(),
        };
        self.push(next);
    }

    /// Opens the send form prefilled with the JSON on screen.
    fn edit_json(&mut self) {
        let Screen::Json { origin, json } = &self.screen else {
            return;
        };
        let form = match origin {
            Origin::State {
                event_type,
                state_key,
            } => Form::new(
                Target::State,
                event_type.clone(),
                state_key.clone(),
                &event_content(json),
            ),
            Origin::Account { scope, event_type } => Form::new(
                Target::Account(*scope),
                event_type.clone(),
                String::new(),
                json,
            ),
        };
        self.push(Screen::Form(form));
    }

    /// Asks the core for the account data type typed, unless one is already being looked up.
    fn look_up(&mut self) {
        let Some(room) = self.room.clone() else {
            return;
        };
        let Screen::AccountData {
            scope,
            lookup,
            lookup_type,
            entries: Load::Ready(_),
        } = &mut self.screen
        else {
            return;
        };
        let event_type = lookup_type.trim().to_owned();
        if event_type.is_empty() || matches!(lookup, Lookup::Loading) {
            return;
        }
        let request = RequestId::next();
        *lookup = Lookup::Loading;
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetAccountDataEntry {
                request,
                room: room_of(*scope, room),
                event_type,
            }));
        self.awaiting = Some(request);
    }

    /// Sends the form: a custom event, or account data. Nothing is sent without a type.
    fn send(&mut self) {
        let Some(room) = self.room.clone() else {
            return;
        };
        let request = RequestId::next();
        let Some(form) = self.form_mut() else {
            return;
        };
        let event_type = form.event_type.trim().to_owned();
        if event_type.is_empty() || matches!(form.phase, Phase::Sending) {
            return;
        }
        let content = form.content.text().trim().to_owned();
        let command = match form.target {
            Target::Timeline => Command::Rooms(RoomsCmd::SendCustomEvent {
                request,
                room,
                event_type,
                state_key: None,
                content,
            }),
            Target::State => Command::Rooms(RoomsCmd::SendCustomEvent {
                request,
                room,
                event_type,
                state_key: Some(form.state_key.clone()),
                content,
            }),
            Target::Account(scope) => Command::Rooms(RoomsCmd::SetAccountData {
                request,
                room: room_of(scope, room),
                event_type,
                content,
            }),
        };
        form.phase = Phase::Sending;
        self.outbox.push(command);
        self.awaiting = Some(request);
    }

    /// The answer to a lookup: the type's JSON opens its screen, no JSON says it is not set.
    fn lookup_answered(&mut self, event_type: &str, json: Option<&str>) {
        let Screen::AccountData { scope, lookup, .. } = &mut self.screen else {
            return;
        };
        let Some(json) = json else {
            *lookup = Lookup::Absent;
            return;
        };
        *lookup = Lookup::Idle;
        let next = Screen::Json {
            origin: Origin::Account {
                scope: *scope,
                event_type: event_type.to_owned(),
            },
            json: json.to_owned(),
        };
        self.push(next);
    }

    /// The answer to the send: the form shows it, and keeps what was typed.
    fn sent(&mut self, sent: Sent) {
        if let Some(form) = self.form_mut() {
            form.phase = Phase::Sent(sent);
        }
    }

    /// A failed request: the screen awaiting it shows the error.
    fn fail(&mut self, kind: ErrorKind) {
        match &mut self.screen {
            Screen::RoomState(load) => *load = Load::Failed(kind),
            Screen::AccountData {
                entries, lookup, ..
            } => {
                if matches!(entries, Load::Loading) {
                    *entries = Load::Failed(kind);
                } else {
                    *lookup = Lookup::Failed(kind);
                }
            }
            Screen::Form(form) => form.phase = Phase::Failed(kind),
            Screen::Home | Screen::StateKeys { .. } | Screen::Json { .. } => {}
        }
    }

    /// The header, the screen, and the Back button.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let content: Element<'_, Message> = match &self.screen {
            Screen::Home => home(),
            Screen::RoomState(load) => room_state_view(load),
            Screen::StateKeys { event_type, events } => state_keys_view(event_type, events),
            Screen::Json { origin, json } => json_view(origin, json),
            Screen::Form(form) => form_view(form),
            Screen::AccountData {
                scope,
                entries,
                lookup,
                lookup_type,
            } => account_view(*scope, entries, lookup, lookup_type),
        };
        column![
            self.header(),
            content,
            button::secondary(&t!("w11-devtools-back"), Some(Message::Back)),
        ]
        .spacing(tokens.space.x3)
        .into()
    }

    /// The room name, the room ID with its Copy button.
    fn header(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let room_id = self.room.as_ref().map_or("", RoomId::as_str);
        column![
            text(self.room_name.clone())
                .size(tokens.font.size_body_md)
                .color(colors.text_primary),
            row![
                text(t!("w11-devtools-room-id", id = room_id))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
                button::tertiary(&t!("w11-devtools-copy"), Some(Message::CopyRoomId)),
            ]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center),
        ]
        .spacing(tokens.space.x1)
        .into()
    }
}

impl RoomEvents {
    /// The events, with their types counted here, once, rather than on each frame.
    fn new(events: Vec<StateEventSource>) -> Self {
        let types = type_counts(&events);
        Self { events, types }
    }
}

impl Form {
    /// An empty form of `target`, with `event_type`, `state_key` and `content` typed.
    fn new(target: Target, event_type: String, state_key: String, content: &str) -> Self {
        Self {
            target,
            event_type,
            state_key,
            content: text_editor::Content::with_text(content),
            phase: Phase::Idle,
        }
    }

    /// An edit makes a finished send (sent or refused) stale: the phase goes back to Idle. A
    /// send in flight is kept.
    fn edited(&mut self) {
        if matches!(self.phase, Phase::Sent(_) | Phase::Failed(_)) {
            self.phase = Phase::Idle;
        }
    }
}

/// Whether `message` opens another screen (or shows another level), so it waits for an awaited
/// answer.
fn navigates(message: &Message) -> bool {
    matches!(
        message,
        Message::ExploreRoomState
            | Message::ExploreAccountData(_)
            | Message::OpenTimelineForm
            | Message::OpenStateForm
            | Message::OpenAccountForm(_)
            | Message::PickType(_)
            | Message::PickKey(_)
            | Message::PickAccountType(_)
            | Message::EditJson
    )
}

/// The room of a scope: the room itself, or none for the global account data.
fn room_of(scope: Scope, room: RoomId) -> Option<RoomId> {
    match scope {
        Scope::Room => Some(room),
        Scope::Global => None,
    }
}

/// The number of state events of each type, sorted by type.
fn type_counts(events: &[StateEventSource]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for event in events {
        *counts.entry(event.event_type.as_str()).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|(event_type, count)| (event_type.to_owned(), count))
        .collect()
}

/// The `content` of a state event shown as JSON, pretty-printed; `{}` when it has none.
fn event_content(json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|event| event.get("content").cloned())
        .and_then(|content| serde_json::to_string_pretty(&content).ok())
        .unwrap_or_else(|| EMPTY_CONTENT.to_owned())
}

/// Escape goes back, unless a widget captured it (a text field typing Escape must not navigate).
fn key_message(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    if status == iced::event::Status::Captured {
        return None;
    }
    let iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(Named::Escape),
        ..
    }) = event
    else {
        return None;
    };
    Some(Message::Back)
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind, Event, RoomId};
    use serde_json::{Value, json};

    use super::*;

    const ROOM: &str = "!dev:lattice.test";

    /// The dialog open on the dev room.
    fn opened() -> State {
        let mut state = State::default();
        state.open(RoomId::from(ROOM), "Dev room".to_owned());
        state
    }

    /// A state event of `event_type` and `state_key`, with the content `{"name": "Design"}`.
    fn state_event(event_type: &str, state_key: &str) -> StateEventSource {
        let json = json!({
            "type": event_type,
            "state_key": state_key,
            "content": {"name": "Design"},
        });
        StateEventSource {
            event_type: event_type.to_owned(),
            state_key: state_key.to_owned(),
            json: json.to_string(),
        }
    }

    /// The request of a command the dialog queues.
    fn request_of(command: &Command) -> RequestId {
        match command {
            Command::Rooms(
                RoomsCmd::GetRoomState { request, .. }
                | RoomsCmd::SendCustomEvent { request, .. }
                | RoomsCmd::GetAccountData { request, .. }
                | RoomsCmd::GetAccountDataEntry { request, .. }
                | RoomsCmd::SetAccountData { request, .. },
            ) => *request,
            other => panic!("unexpected command {other:?}"),
        }
    }

    /// The request of the single command in `state`'s outbox.
    fn asked(state: &mut State) -> RequestId {
        let commands = state.take_outbox();
        match commands.as_slice() {
            [command] => request_of(command),
            _ => panic!("one command expected: {commands:?}"),
        }
    }

    /// The room state answer with `events`, to the request `request`.
    fn room_state(request: RequestId, events: Vec<StateEventSource>) -> Event {
        Event::Rooms(RoomsEvt::RoomState {
            request,
            room: RoomId::from(ROOM),
            events,
        })
    }

    #[test]
    fn state_answer_groups_types() {
        let mut state = opened();
        state.update(Message::ExploreRoomState);
        let request = asked(&mut state);
        state.on_event(&room_state(
            request,
            vec![
                state_event("m.room.name", ""),
                state_event("m.room.member", "@a:lattice.test"),
                state_event("m.room.member", "@b:lattice.test"),
            ],
        ));

        let Screen::RoomState(Load::Ready(room)) = &state.screen else {
            panic!("the types are listed: {:?}", state.screen);
        };
        assert_eq!(
            room.types,
            vec![
                ("m.room.member".to_owned(), 2),
                ("m.room.name".to_owned(), 1)
            ]
        );
        assert_eq!(room.events.len(), 3);
    }

    #[test]
    fn single_key_type_opens_event() {
        let mut state = opened();
        state.update(Message::ExploreRoomState);
        let request = asked(&mut state);
        state.on_event(&room_state(request, vec![state_event("m.room.name", "")]));

        state.update(Message::PickType("m.room.name".to_owned()));

        let Screen::Json { origin, json } = &state.screen else {
            panic!("the event is shown: {:?}", state.screen);
        };
        assert_eq!(
            origin,
            &Origin::State {
                event_type: "m.room.name".to_owned(),
                state_key: String::new(),
            }
        );
        assert!(json.contains("m.room.name"), "{json}");
    }

    #[test]
    fn late_answer_is_ignored() {
        let mut state = opened();
        state.update(Message::ExploreRoomState);
        let request = asked(&mut state);
        state.update(Message::Back);

        state.on_event(&room_state(request, vec![state_event("m.room.name", "")]));

        assert!(matches!(state.screen, Screen::Home), "{:?}", state.screen);
        assert!(state.is_open());
    }

    #[test]
    fn edit_prefills_send_form() {
        let mut state = opened();
        state.update(Message::ExploreRoomState);
        let request = asked(&mut state);
        state.on_event(&room_state(
            request,
            vec![state_event("m.room.member", "@alice:lattice.test")],
        ));
        state.update(Message::PickType("m.room.member".to_owned()));

        state.update(Message::EditJson);

        let Screen::Form(form) = &state.screen else {
            panic!("the form is shown: {:?}", state.screen);
        };
        assert_eq!(form.target, Target::State);
        assert_eq!(form.event_type, "m.room.member");
        assert_eq!(form.state_key, "@alice:lattice.test");
        let content: Value = serde_json::from_str(&form.content.text()).expect("JSON content");
        assert_eq!(content, json!({"name": "Design"}));
    }

    #[test]
    fn send_error_keeps_form() {
        let mut state = opened();
        state.update(Message::OpenTimelineForm);
        state.update(Message::FormTypeChanged("m.test".to_owned()));
        state.update(Message::Send);
        let request = asked(&mut state);

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Other("bad content".to_owned()),
        });

        let Screen::Form(form) = &state.screen else {
            panic!("the form is kept: {:?}", state.screen);
        };
        assert_eq!(form.event_type, "m.test");
        assert_eq!(
            form.phase,
            Phase::Failed(ErrorKind::Other("bad content".to_owned()))
        );
    }

    #[test]
    fn lookup_absent_shows_message() {
        let mut state = opened();
        state.update(Message::ExploreAccountData(Scope::Room));
        let request = asked(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::AccountData {
            request,
            room: Some(RoomId::from(ROOM)),
            entries: Vec::new(),
        }));
        state.update(Message::LookupTypeChanged("m.fully_read".to_owned()));
        state.update(Message::LookUp);
        let request = asked(&mut state);

        state.on_event(&Event::Rooms(RoomsEvt::AccountDataEntry {
            request,
            room: Some(RoomId::from(ROOM)),
            event_type: "m.fully_read".to_owned(),
            json: None,
        }));

        let Screen::AccountData { lookup, .. } = &state.screen else {
            panic!("the list stays: {:?}", state.screen);
        };
        assert_eq!(lookup, &Lookup::Absent);
    }

    /// A key press of Escape, as the window reports it.
    fn escape_press() -> iced::Event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            modified_key: Key::Named(Named::Escape),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn stale_answer_for_other_request_ignored() {
        let mut state = opened();
        state.update(Message::ExploreRoomState);
        let stale = asked(&mut state);
        state.update(Message::Back);
        state.update(Message::ExploreRoomState);
        let current = asked(&mut state);

        state.on_event(&room_state(stale, vec![state_event("m.room.name", "")]));
        assert!(
            matches!(state.screen, Screen::RoomState(Load::Loading)),
            "{:?}",
            state.screen
        );

        state.on_event(&room_state(current, vec![state_event("m.room.name", "")]));
        assert!(
            matches!(state.screen, Screen::RoomState(Load::Ready(_))),
            "{:?}",
            state.screen
        );
    }

    #[test]
    fn error_for_other_request_ignored() {
        let mut state = opened();
        state.update(Message::ExploreRoomState);
        let request = asked(&mut state);

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(RequestId::next()),
            kind: ErrorKind::Network,
        });
        assert!(
            matches!(state.screen, Screen::RoomState(Load::Loading)),
            "{:?}",
            state.screen
        );

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(
            matches!(
                state.screen,
                Screen::RoomState(Load::Failed(ErrorKind::Network))
            ),
            "{:?}",
            state.screen
        );
    }

    #[test]
    fn send_success_shows_event_id() {
        let mut state = opened();
        state.update(Message::OpenTimelineForm);
        state.update(Message::FormTypeChanged("m.test".to_owned()));
        state.update(Message::Send);
        let request = asked(&mut state);
        let event_id = EventId::from("$sent:lattice.test");

        state.on_event(&Event::Rooms(RoomsEvt::CustomEventSent {
            request,
            event_id: event_id.clone(),
        }));

        let Screen::Form(form) = &state.screen else {
            panic!("the form is kept: {:?}", state.screen);
        };
        assert_eq!(form.phase, Phase::Sent(Sent::Event(event_id)));
    }

    #[test]
    fn account_save_shows_saved() {
        let mut state = opened();
        state.update(Message::OpenAccountForm(Scope::Global));
        state.update(Message::FormTypeChanged("m.test".to_owned()));
        state.update(Message::Send);
        let request = asked(&mut state);

        state.on_event(&Event::Rooms(RoomsEvt::AccountDataSet { request }));

        let Screen::Form(form) = &state.screen else {
            panic!("the form is kept: {:?}", state.screen);
        };
        assert_eq!(form.phase, Phase::Sent(Sent::Saved));
    }

    #[test]
    fn send_failed_shows_error() {
        let mut state = opened();
        state.update(Message::OpenTimelineForm);
        state.update(Message::FormTypeChanged("m.test".to_owned()));
        state.update(Message::Send);
        let _ = asked(&mut state);

        state.send_failed();

        let Screen::Form(form) = &state.screen else {
            panic!("the form is kept: {:?}", state.screen);
        };
        assert_eq!(form.phase, Phase::Failed(ErrorKind::Network));
    }

    #[test]
    fn edit_after_refused_send_resets_phase() {
        let mut state = opened();
        state.update(Message::OpenTimelineForm);
        state.update(Message::FormTypeChanged("m.test".to_owned()));
        state.update(Message::Send);
        let request = asked(&mut state);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        state.update(Message::FormTypeChanged("m.other".to_owned()));

        let Screen::Form(form) = &state.screen else {
            panic!("the form is kept: {:?}", state.screen);
        };
        assert_eq!(form.phase, Phase::Idle);
        assert_eq!(form.event_type, "m.other");
    }

    #[test]
    fn back_walk_reaches_home() {
        let mut state = opened();
        state.update(Message::ExploreRoomState);
        let request = asked(&mut state);
        state.on_event(&room_state(
            request,
            vec![
                state_event("m.room.member", "@a:lattice.test"),
                state_event("m.room.member", "@b:lattice.test"),
            ],
        ));
        state.update(Message::PickType("m.room.member".to_owned()));
        state.update(Message::PickKey("@a:lattice.test".to_owned()));
        assert!(
            matches!(state.screen, Screen::Json { .. }),
            "{:?}",
            state.screen
        );

        state.update(Message::Back);
        assert!(
            matches!(state.screen, Screen::StateKeys { .. }),
            "{:?}",
            state.screen
        );
        state.update(Message::Back);
        assert!(
            matches!(state.screen, Screen::RoomState(Load::Ready(_))),
            "{:?}",
            state.screen
        );
        state.update(Message::Back);
        assert!(matches!(state.screen, Screen::Home), "{:?}", state.screen);
        assert!(state.is_open());

        state.update(Message::Back);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn back_while_loading_does_not_stick() {
        let mut state = opened();
        state.update(Message::ExploreRoomState);
        let first = asked(&mut state);

        // Navigation waits for the answer: the form is not opened over the loading level.
        state.update(Message::OpenAccountForm(Scope::Global));
        assert!(state.take_outbox().is_empty());
        assert!(
            matches!(state.screen, Screen::RoomState(Load::Loading)),
            "{:?}",
            state.screen
        );

        state.update(Message::Back);
        assert!(matches!(state.screen, Screen::Home), "{:?}", state.screen);

        // The late answer is ignored, and a new request is answered as usual.
        state.update(Message::ExploreRoomState);
        let second = asked(&mut state);
        state.on_event(&room_state(first, vec![state_event("m.room.name", "")]));
        assert!(
            matches!(state.screen, Screen::RoomState(Load::Loading)),
            "{:?}",
            state.screen
        );
        state.on_event(&room_state(second, vec![state_event("m.room.name", "")]));
        assert!(
            matches!(state.screen, Screen::RoomState(Load::Ready(_))),
            "{:?}",
            state.screen
        );
    }

    #[test]
    fn escape_in_captured_field_does_nothing() {
        let window = iced::window::Id::unique();

        assert!(
            key_message(escape_press(), iced::event::Status::Captured, window).is_none(),
            "a captured Escape is left to the widget"
        );
        assert!(matches!(
            key_message(escape_press(), iced::event::Status::Ignored, window),
            Some(Message::Back)
        ));
    }
}
