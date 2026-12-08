//! Create-a-room dialog (F44a), from element-web's CreateRoomDialog: the name, the topic, the
//! join rule, end-to-end encryption (private rooms only) and the address (public rooms only).
//!
//! The dialog never talks to the core. `update` queues a [`Command`], the app sends what
//! [`State::take_outbox`] returns, and the core's answer comes back to [`State::on_event`].
//! Only the answer to our own request counts. The app builds the dialog with [`State::dialog`]
//! and closes it on the [`Outcome`] it takes.

use std::fmt;
use std::time::Instant;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{Column, Row, operation};
use iced::{Element, Subscription, Task, widget};
use lattice_core::api::rooms::{CreateRoomOptions, RoomAccess, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, RequestId, RoomId};

use crate::t;
use crate::theme;
use crate::widgets::dropdown::dropdown;
use crate::widgets::error_text::error_text;
use crate::widgets::modal::Dialog;
use crate::widgets::spinner;
use crate::widgets::text_field::{TextField, text_field};
use crate::widgets::toggle::toggle;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// Side of the spinner shown while the room is created, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Stable ID of the name field, so the app can focus it (see [`State::focus_task`]).
const FIELD_ID: &str = "w11-create-room-field";

/// The join rule of the room, as the dropdown offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rule {
    /// Invite only (the default).
    #[default]
    Invite,
    /// Anyone can ask to join (knock).
    Knock,
    /// Anyone can join, and the room is in the directory.
    Public,
}

impl Rule {
    /// Every rule, in the order the dropdown lists them.
    const ALL: [Self; 3] = [Self::Invite, Self::Knock, Self::Public];

    /// The access the core creates the room with.
    fn access(self) -> RoomAccess {
        match self {
            Self::Invite => RoomAccess::Private,
            Self::Knock => RoomAccess::Knock,
            Self::Public => RoomAccess::Public,
        }
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Invite => t!("w11-create-room-rule-invite"),
            Self::Knock => t!("w11-create-room-rule-knock"),
            Self::Public => t!("w11-create-room-rule-public"),
        };
        f.write_str(&label)
    }
}

/// Dialog state.
#[derive(Debug)]
pub struct State {
    /// Whether the dialog is shown.
    open: bool,
    /// The name typed (required).
    name: String,
    /// The topic typed (optional).
    topic: String,
    /// The join rule chosen.
    rule: Rule,
    /// The encryption toggle: on by default, ignored for a public room.
    encryption_on: bool,
    /// The address typed (its local part is sent; required for a public room).
    alias: String,
    /// The space the room joins, when the dialog opened from one.
    space: Option<RoomId>,
    /// The creation in flight: its request, and the spinner's clock.
    creating: Option<Creating>,
    /// The last creation failed; the dialog shows an error line.
    failed: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, until the app takes it.
    outcome: Option<Outcome>,
}

impl Default for State {
    /// Closed, with encryption on: a private room is encrypted unless the user turns it off.
    fn default() -> Self {
        Self {
            open: false,
            name: String::new(),
            topic: String::new(),
            rule: Rule::default(),
            encryption_on: true,
            alias: String::new(),
            space: None,
            creating: None,
            failed: false,
            outbox: Vec::new(),
            outcome: None,
        }
    }
}

/// A room being created: the request asked to the core and the spinner's clock.
#[derive(Debug, Clone)]
struct Creating {
    /// The request answered by `RoomCreated` (or by an error).
    request: RequestId,
    /// When the wait started: the spinner turns from here.
    started: Instant,
    /// The last frame of the spinner.
    now: Instant,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed the name.
    NameChanged(String),
    /// The user typed the topic.
    TopicChanged(String),
    /// The user chose a join rule.
    RuleChanged(Rule),
    /// The user switched end-to-end encryption.
    EncryptionToggled(bool),
    /// The user typed the address.
    AliasChanged(String),
    /// Create room (the button, or Enter in the name field).
    Create,
    /// Cancel (the button).
    Cancel,
    /// A frame of the spinner, while the room is created.
    Tick(Instant),
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The room was created: open it.
    OpenRoom(RoomId),
    /// Closed without a room (Cancel).
    Closed,
}

impl State {
    /// Opens the dialog with empty fields.
    pub fn open(&mut self) {
        self.open_in(None);
    }

    /// Opens the dialog for a room that joins `space` (the space of the room list, when one is
    /// shown), or for a room of no space.
    pub fn open_in(&mut self, space: Option<RoomId>) {
        self.reset();
        self.open = true;
        self.outcome = None;
        self.space = space;
    }

    /// Closes the dialog without an outcome (the app's session ended).
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Cancels the dialog, unless a room is being created: the creation cannot be stopped.
    /// The app closes the dialog on the [`Outcome::Closed`] it takes.
    pub fn cancel(&mut self) {
        if !self.open || self.creating.is_some() {
            return;
        }
        self.reset();
        self.outcome = Some(Outcome::Closed);
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether a room is being created. The close button is off meanwhile.
    pub fn busy(&self) -> bool {
        self.creating.is_some()
    }

    /// The task that gives the name field the keyboard focus. The app runs it when the dialog
    /// opens; [`State::open`] cannot return a task.
    pub fn focus_task() -> Task<Message> {
        operation::focus(field_id())
    }

    /// Takes the commands the app must send.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The core is not connected, so the creation was not sent: the dialog stops waiting and
    /// shows its failure.
    pub fn send_failed(&mut self) {
        if self.creating.take().is_some() {
            self.failed = true;
        }
    }

    /// The spinner frames, while a room is created. Nothing otherwise.
    pub fn subscription(&self) -> Subscription<Message> {
        if self.creating.is_some() {
            spinner::ticks().map(Message::Tick)
        } else {
            Subscription::none()
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Tick(now) => {
                if let Some(creating) = self.creating.as_mut() {
                    creating.now = now;
                }
            }
            // Nothing is changed while the dialog is closed or a room is being created.
            _ if !self.open || self.creating.is_some() => {}
            Message::NameChanged(name) => self.name = name,
            Message::TopicChanged(topic) => self.topic = topic,
            Message::RuleChanged(rule) => self.rule = rule,
            Message::EncryptionToggled(on) => self.encryption_on = on,
            Message::AliasChanged(alias) => self.alias = alias,
            Message::Create => self.create(),
            Message::Cancel => self.cancel(),
        }
    }

    /// Applies a core event: the answer to our creation closes the dialog on the new room, and
    /// a failure keeps it open with an error line. Other requests' answers are ignored.
    pub fn on_event(&mut self, event: &Event) {
        let Some(creating) = self.creating.as_ref() else {
            return;
        };
        let request = creating.request;
        match event {
            Event::Rooms(RoomsEvt::RoomCreated {
                request: answer,
                room,
            }) if *answer == request => {
                self.reset();
                self.outcome = Some(Outcome::OpenRoom(room.clone()));
            }
            Event::Error {
                request: Some(answer),
                ..
            } if *answer == request => {
                self.creating = None;
                self.failed = true;
            }
            _ => {}
        }
    }

    /// The dialog over the app's modal: the title, the body, Cancel and Create room. `wrap`
    /// turns the dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let label = if self.busy() {
            t!("w11-create-room-creating")
        } else {
            t!("w11-create-room-confirm")
        };
        Dialog::new(t!("w11-create-room-title"), self.body().map(wrap))
            .secondary(
                t!("w11-create-room-cancel"),
                (!self.busy()).then(|| wrap(Message::Cancel)),
            )
            .primary(label, self.can_create().then(|| wrap(Message::Create)))
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// Whether the room is encrypted: the toggle, for a room that is not public.
    pub fn encrypted(&self) -> bool {
        self.rule != Rule::Public && self.encryption_on
    }

    /// Whether Create room is allowed: a name, and a valid address for a public room.
    fn can_create(&self) -> bool {
        self.open
            && !self.busy()
            && !self.name.trim().is_empty()
            && (self.rule != Rule::Public || address_valid(address_local(&self.alias)))
    }

    /// The line under the address field, while the typed address cannot be an address of a
    /// room. Nothing while it is empty (the hint asks for one) or while the room is created.
    fn address_error(&self) -> Option<String> {
        let local = address_local(&self.alias);
        (self.open
            && !self.busy()
            && self.rule == Rule::Public
            && !local.is_empty()
            && !address_valid(local))
        .then(|| t!("w11-create-room-alias-invalid"))
    }

    /// The line under the name field, while Create room is off for want of a name. Nothing while
    /// the room is created: the spinner says why.
    fn name_hint(&self) -> Option<String> {
        (self.open && !self.busy() && self.name.trim().is_empty())
            .then(|| t!("w11-create-room-hint-name"))
    }

    /// The line under the address field, while Create room is off for want of the address of a
    /// public room. Nothing while the room is created.
    fn address_hint(&self) -> Option<String> {
        (self.open
            && !self.busy()
            && self.rule == Rule::Public
            && address_local(&self.alias).is_empty())
        .then(|| t!("w11-create-room-hint-address"))
    }

    /// Queues the creation, when it is allowed.
    fn create(&mut self) {
        if !self.can_create() {
            return;
        }
        let request = RequestId::next();
        let now = Instant::now();
        self.creating = Some(Creating {
            request,
            started: now,
            now,
        });
        self.failed = false;
        self.outbox.push(Command::Rooms(RoomsCmd::CreateRoom {
            request,
            options: self.options(),
        }));
    }

    /// The options of the creation, from the fields.
    fn options(&self) -> CreateRoomOptions {
        let access = self.rule.access();
        CreateRoomOptions {
            name: self.name.trim().to_owned(),
            topic: Some(self.topic.trim().to_owned()).filter(|topic| !topic.is_empty()),
            access,
            encrypted: self.encrypted(),
            alias: (access == RoomAccess::Public).then(|| address_local(&self.alias).to_owned()),
            invite: Vec::new(),
            space: self.space.clone(),
        }
    }

    /// Clears the fields and closes the dialog. The outcome is left alone.
    fn reset(&mut self) {
        self.open = false;
        self.space = None;
        self.name.clear();
        self.topic.clear();
        self.rule = Rule::default();
        self.encryption_on = true;
        self.alias.clear();
        self.creating = None;
        self.failed = false;
    }

    /// The fields, the toggle, the spinner and the error line.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let busy = self.busy();
        let name_label = t!("w11-create-room-name");
        let topic_label = t!("w11-create-room-topic");
        let visibility_label = t!("w11-create-room-visibility");

        let mut name_field = text_field(
            Some(name_label.as_str()),
            &self.name,
            "",
            Message::NameChanged,
        )
        .id(field_id())
        .on_submit(Message::Create);
        if let Some(hint) = self.name_hint() {
            name_field = name_field.help(&hint);
        }
        let mut column = Column::new()
            .spacing(tokens.space.x3)
            .push(field(name_field, busy))
            .push(field(
                text_field(
                    Some(topic_label.as_str()),
                    &self.topic,
                    "",
                    Message::TopicChanged,
                ),
                busy,
            ))
            .push(
                text(visibility_label)
                    .size(tokens.font.size_root)
                    .color(tokens.colors.text_primary),
            )
            .push(dropdown(
                Rule::ALL.to_vec(),
                Some(self.rule),
                "",
                Message::RuleChanged,
            ));

        if self.rule == Rule::Public {
            let address_label = t!("w11-create-room-address");
            let placeholder = t!("w11-create-room-address-placeholder");
            let mut address = text_field(
                Some(address_label.as_str()),
                &self.alias,
                placeholder.as_str(),
                Message::AliasChanged,
            );
            if let Some(hint) = self.address_hint() {
                address = address.help(&hint);
            }
            if let Some(error) = self.address_error() {
                address = address.error(&error);
            }
            column = column.push(field(address, busy));
        } else {
            let encryption_label = t!("w11-create-room-encryption");
            let on_toggle = (!busy).then_some(Message::EncryptionToggled as fn(bool) -> Message);
            column = column
                .push(toggle(encryption_label, self.encrypted(), on_toggle))
                .push(
                    text(t!("w11-create-room-encryption-warning"))
                        .size(tokens.font.size_body_sm)
                        .color(tokens.colors.text_secondary),
                );
        }

        if let Some(creating) = self.creating.as_ref() {
            let phase = spinner::phase_at(creating.started, creating.now);
            column = column.push(
                Row::new()
                    .spacing(tokens.space.x2)
                    .align_y(Vertical::Center)
                    .push(spinner::spinner(SPINNER_SIZE, phase))
                    .push(text(t!("w11-create-room-creating")).size(tokens.font.size_body_sm)),
            );
        }
        if self.failed {
            column = column.push(error_text(t!("w11-create-room-failed")));
        }
        column.into()
    }
}

/// The stable ID of the name field.
fn field_id() -> widget::Id {
    widget::Id::new(FIELD_ID)
}

/// A text field, locked while the room is created.
fn field(field: TextField<'_, Message>, busy: bool) -> Element<'_, Message> {
    if busy {
        field.disabled().into()
    } else {
        field.into()
    }
}

/// Whether a local part can name a room: lowercase letters, digits and `. _ - = /`, as the
/// Matrix spec allows in a room alias. Checked here before the request, so a typo shows on the
/// field instead of as a server error.
fn address_valid(local: &str) -> bool {
    !local.is_empty()
        && local
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-=/".contains(c))
}

/// The local part of an address: `#alias:server` gives `alias`.
fn address_local(address: &str) -> &str {
    let address = address.trim().trim_start_matches('#');
    address
        .split_once(':')
        .map_or(address, |(local, _)| local)
        .trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::{Area, ErrorKind};

    /// An open dialog with `name` typed.
    fn filled(name: &str) -> State {
        let mut state = State::default();
        state.open();
        state.update(Message::NameChanged(name.to_owned()));
        state
    }

    /// The creations queued since the last call: their requests and options.
    fn sent(state: &mut State) -> Vec<(RequestId, CreateRoomOptions)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::CreateRoom { request, options }) => {
                    Some((request, options))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn room_opened_from_a_space_joins_it() {
        let mut state = State::default();
        state.open_in(Some(RoomId::from("!s:lattice.test")));
        state.update(Message::NameChanged("Team".to_owned()));
        state.update(Message::Create);
        let requests = sent(&mut state);
        assert_eq!(requests[0].1.space, Some(RoomId::from("!s:lattice.test")));

        state.open();
        state.update(Message::NameChanged("Other".to_owned()));
        state.update(Message::Create);
        assert_eq!(sent(&mut state)[0].1.space, None);
    }

    #[test]
    fn blank_name_disables_create() {
        let mut state = filled("   ");
        assert!(!state.can_create());
        state.update(Message::Create);
        assert!(sent(&mut state).is_empty());
    }

    #[test]
    fn private_room_is_invite_only_and_encrypted() {
        let mut state = filled("Team");
        state.update(Message::Create);
        let requests = sent(&mut state);
        assert_eq!(requests.len(), 1);
        let options = &requests[0].1;
        assert_eq!(options.name, "Team");
        assert_eq!(options.access, RoomAccess::Private);
        assert!(options.encrypted);
        assert_eq!(options.alias, None);
    }

    #[test]
    fn public_room_sends_the_address_and_no_encryption() {
        let mut state = filled("Team");
        state.update(Message::RuleChanged(Rule::Public));
        state.update(Message::AliasChanged("#team:lattice.test".to_owned()));
        state.update(Message::Create);
        let requests = sent(&mut state);
        assert_eq!(requests.len(), 1);
        let options = &requests[0].1;
        assert_eq!(options.access, RoomAccess::Public);
        assert!(!options.encrypted);
        assert_eq!(options.alias.as_deref(), Some("team"));
    }

    #[test]
    fn public_room_needs_an_address() {
        let mut state = filled("Team");
        state.update(Message::RuleChanged(Rule::Public));
        assert!(!state.can_create());
        state.update(Message::Create);
        assert!(sent(&mut state).is_empty());
    }

    #[test]
    fn public_room_rejects_an_address_that_is_not_one() {
        let mut state = filled("Team");
        state.update(Message::RuleChanged(Rule::Public));
        state.update(Message::AliasChanged("Bad Addr!".to_owned()));
        assert!(!state.can_create(), "a space or a capital is no address");
        assert!(state.address_error().is_some());
        state.update(Message::Create);
        assert!(sent(&mut state).is_empty());

        state.update(Message::AliasChanged("#team:lattice.test".to_owned()));
        assert!(state.can_create());
        assert_eq!(state.address_error(), None);
    }

    #[test]
    fn an_empty_address_is_asked_for_not_called_invalid() {
        let mut state = filled("Team");
        state.update(Message::RuleChanged(Rule::Public));
        assert_eq!(state.address_error(), None, "the hint asks for one instead");
        assert!(state.address_hint().is_some());
    }

    #[test]
    fn name_hint_shows_only_while_the_name_is_missing() {
        let mut state = State::default();
        assert_eq!(state.name_hint(), None, "a closed dialog shows no hint");
        state.open();
        assert_eq!(
            state.name_hint().as_deref(),
            Some(t!("w11-create-room-hint-name").as_str())
        );
        state.update(Message::NameChanged("  ".to_owned()));
        assert!(state.name_hint().is_some(), "a blank name is no name");
        state.update(Message::NameChanged("Team".to_owned()));
        assert_eq!(state.name_hint(), None);
    }

    #[test]
    fn address_hint_shows_only_for_a_public_room_without_address() {
        let mut state = filled("Team");
        assert_eq!(
            state.address_hint(),
            None,
            "no address asked for a private room"
        );
        state.update(Message::RuleChanged(Rule::Public));
        assert!(state.address_hint().is_some());
        state.update(Message::AliasChanged("#team:lattice.test".to_owned()));
        assert_eq!(state.address_hint(), None);
    }

    #[test]
    fn hints_show_exactly_when_create_is_off() {
        let mut state = State::default();
        for step in [
            |s: &mut State| s.open(),
            |s: &mut State| s.update(Message::NameChanged("Team".to_owned())),
            |s: &mut State| s.update(Message::RuleChanged(Rule::Public)),
            |s: &mut State| s.update(Message::AliasChanged("#team:lattice.test".to_owned())),
            |s: &mut State| s.update(Message::Create),
        ] {
            step(&mut state);
            let off = !state.can_create();
            let hinted = state.name_hint().is_some() || state.address_hint().is_some();
            assert_eq!(
                hinted,
                off && !state.busy(),
                "hint and disabled button disagree"
            );
        }
    }

    #[test]
    fn room_created_for_our_request_closes_and_opens_it() {
        let mut state = filled("Team");
        state.update(Message::Create);
        let (request, _) = sent(&mut state).remove(0);
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from("!new:lattice.test"),
        }));
        assert!(!state.is_open());
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!new:lattice.test")))
        );
    }

    #[test]
    fn room_created_for_another_request_is_ignored() {
        let mut state = filled("Team");
        state.update(Message::Create);
        let _ = sent(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
            request: RequestId::next(),
            room: RoomId::from("!other:lattice.test"),
        }));
        assert!(state.is_open());
        assert!(state.busy());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn failure_keeps_the_dialog_open_with_an_error() {
        let mut state = filled("Team");
        state.update(Message::Create);
        let (request, _) = sent(&mut state).remove(0);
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
    fn cancel_is_refused_while_the_room_is_created() {
        let mut state = filled("Team");
        state.update(Message::Create);
        state.update(Message::Cancel);
        assert!(state.is_open());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn a_send_that_fails_stops_the_wait_and_shows_the_failure() {
        let mut state = filled("Team");
        state.update(Message::Create);
        let _ = sent(&mut state);
        state.send_failed();
        assert!(state.is_open());
        assert!(!state.busy());
        assert!(state.failed);
        state.update(Message::Cancel);
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn reopening_after_a_failure_is_fresh() {
        let mut state = filled("Team");
        state.update(Message::Create);
        state.send_failed();
        state.open();
        assert!(state.is_open());
        assert!(!state.busy());
        assert!(!state.failed);
        assert!(state.name.is_empty());
    }

    #[test]
    fn reopening_while_busy_is_fresh() {
        let mut state = filled("Team");
        state.update(Message::Create);
        state.open();
        assert!(!state.busy());
        assert!(state.name.is_empty());
    }

    #[test]
    fn encryption_is_on_by_default() {
        assert!(State::default().encrypted());
        assert!(State::default().encryption_on);
    }
}
