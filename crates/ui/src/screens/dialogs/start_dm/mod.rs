//! Start-chat dialog (F44b), from element-web's InviteDialog in direct-message mode: a search
//! for people by name or Matrix ID, the results, and Go, which opens a direct message with the
//! person picked (the existing one when there is one).
//!
//! The same dialog serves the right panel's Invite (W11 F50): [`State::open_invite`] switches it
//! to invite mode, where the people picked (several) are invited to the room, one command each.
//! The people already in the room, or invited, are shown with that status and cannot be picked.
//! The dialog stays open while an invite is refused, and lists the refused people.
//!
//! With the prompt switch on ([`State::set_prompt_unknown`]), Go first looks up the profile of
//! each person (`GetUserProfile`) and the spinner shows meanwhile. A person whose profile is not
//! found gets an inline warning, with Invite anyway and Cancel. A lookup that fails for another
//! reason than "not found" sends nothing and shows an error line, so Go can be pressed again.
//! Without the switch Go acts at once.
//!
//! The dialog never talks to the core. `update` queues a [`Command`], the app sends what
//! [`State::take_outbox`] returns, and the core's answer comes back to [`State::on_event`].
//! Only the answers to our own requests count. The search is sent once the typing paused for
//! [`DEBOUNCE`]: a pause tick of an older query does nothing. The app builds the dialog with
//! [`State::dialog`] and closes it on the [`Outcome`] it takes.

mod flow;
mod invite;
mod search;
mod view;

use view::field_id;

use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::button::{self, Status};
use iced::widget::text::Wrapping;
use iced::widget::{Column, Row, button as button_widget, container, operation, row};
use iced::{Element, Length, Subscription, Task, widget};
use lattice_core::api::rooms::{Member, MemberState, RoomsCmd, RoomsEvt, UserHit};
use lattice_core::api::{Command, ErrorKind, Event, MxcUri, RequestId, RoomId, UserId};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::button as ui_button;
use crate::widgets::error_text::error_text;
use crate::widgets::icon::{Icon, icon_button_labelled};
use crate::widgets::modal::Dialog;
use crate::widgets::spinner;
use crate::widgets::text_field::{TextField, text_field};

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// Side of the spinner shown while the direct message opens, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Side of the × of a chip, in logical pixels.
const CHIP_ICON_SIZE: f32 = 12.0;

/// Side of the avatar of a chip, in logical pixels.
const CHIP_AVATAR_SIZE: f32 = 20.0;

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
    /// The person picked: Go opens a direct message with them (direct mode).
    picked: Option<UserId>,
    /// The people picked to invite (invite mode), with the name their chip shows: Go invites all
    /// of them. A pick stays here whatever the results show.
    picks: Vec<Entry>,
    /// Direct message or invite.
    mode: Mode,
    /// The direct message being opened, while the core answers.
    opening: Option<Opening>,
    /// The last opening failed; the dialog shows an error line.
    failed: bool,
    /// Whether Go looks up the profiles first (the Preferences switch), set by the app.
    prompt_unknown: bool,
    /// The profile lookups asked before the invite or the direct message, while the core answers.
    checking: Option<Lookups>,
    /// The people whose profile was not found, waiting for the user to invite them anyway or
    /// to cancel. Empty when there is no warning.
    unknown: Vec<UserId>,
    /// A profile lookup failed for another reason than "not found": nothing was sent, and the
    /// dialog shows an error line. Cleared by the next Go.
    check_failed: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, until the app takes it.
    outcome: Option<Outcome>,
}

/// What Go does.
#[derive(Debug, Default, Clone)]
enum Mode {
    /// Opens a direct message with the person picked.
    #[default]
    Direct,
    /// Invites the people picked to the room.
    Invite(Invite),
}

/// The room of an invite, and where its requests stand.
#[derive(Debug, Clone)]
struct Invite {
    /// The room the people are invited to.
    room: RoomId,
    /// The name shown in the title.
    room_name: String,
    /// The people already in the room or invited: their rows show it, and cannot be picked.
    present: Vec<(UserId, Presence)>,
    /// The invites asked, not answered yet, with the person each one is for.
    waiting: Vec<(RequestId, UserId)>,
    /// The invites the core accepted, over the dialog's life.
    sent: usize,
    /// The people whose invite was refused by the latest batch.
    refused: Vec<UserId>,
}

/// Why a person's row shows a status instead of a pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    /// Already in the room.
    InRoom,
    /// Already invited.
    Invited,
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

/// The profile lookups of one Go, while the core answers. Their spinner clock is as in
/// [`Opening`].
#[derive(Debug, Clone)]
struct Lookups {
    /// The lookups not answered yet, with the person each one is for.
    asked: Vec<(RequestId, UserId)>,
    /// The people whose profile the core could not find.
    missing: Vec<UserId>,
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
    /// The avatar of the person, `None` when there is none.
    avatar: Option<MxcUri>,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed in the search field.
    QueryChanged(String),
    /// A row was clicked: its person is picked.
    Pick(UserId),
    /// The × of a chip: its person is no longer picked (invite mode).
    Unpick(UserId),
    /// Go (the button, or Enter in the search field).
    Go,
    /// Cancel (the button).
    Cancel,
    /// Invite anyway (the warning about people whose profile was not found).
    InviteAnyway,
    /// Cancel the warning: nothing is sent, the people stay picked.
    DismissUnknown,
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
    /// The invites were sent (the count of people invited): say so.
    Invited(usize),
    /// Closed without a room (Cancel).
    Closed,
}

impl State {
    /// Opens the dialog with an empty search, in direct-message mode.
    pub fn open(&mut self) {
        self.reset();
        self.open = true;
        self.outcome = None;
    }

    /// Opens the dialog in direct-message mode with `query` prefilled and its search started.
    /// Returns the pause task the search needs (none for a query too short to search).
    pub fn open_with_query(&mut self, query: String) -> Task<Message> {
        self.open();
        if query.trim().is_empty() {
            Task::none()
        } else {
            self.set_query(query)
        }
    }

    /// Opens the dialog in invite mode for `room`; `members` are the members of the room
    /// (joined and invited ones are shown as such).
    pub fn open_invite(&mut self, room: RoomId, room_name: String, members: &[Member]) {
        self.open();
        self.mode = Mode::Invite(Invite::new(room, room_name, members));
    }

    /// Sets whether Go looks up the profiles first. Kept across openings, like the other
    /// settings the app hands over.
    pub fn set_prompt_unknown(&mut self, on: bool) {
        self.prompt_unknown = on;
    }

    /// Closes the dialog without an outcome (the app's session ended).
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Cancels the dialog, unless a direct message is being opened or invites are sent: the
    /// requests cannot be stopped. The outcome says whether invites were sent before.
    pub fn cancel(&mut self) {
        if !self.open || self.busy() {
            return;
        }
        let outcome = match &self.mode {
            Mode::Invite(invite) if invite.sent > 0 => Outcome::Invited(invite.sent),
            _ => Outcome::Closed,
        };
        self.reset();
        self.outcome = Some(outcome);
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether a direct message is being opened, or invites are waiting for the core. The close
    /// button is off meanwhile.
    pub fn busy(&self) -> bool {
        self.opening.is_some() || self.inviting() || self.checking.is_some()
    }

    /// The core is not connected, so the request was not sent. A direct message being opened
    /// stops waiting and shows its failure; the invites waiting are refused; else the search
    /// being awaited is answered as failed. No search runs while a direct message opens or
    /// invites are sent, so the three cannot be mixed up.
    pub fn send_failed(&mut self) {
        if self.checking.is_some() {
            // The profiles could not be looked up: nothing is sent, and the error line says so.
            self.fail_lookup();
        } else if self.opening.take().is_some() {
            self.failed = true;
        } else if self.inviting() {
            self.refuse_waiting();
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
        if self.opening.is_some() || self.checking.is_some() {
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
                if let Some(lookups) = self.checking.as_mut() {
                    lookups.now = now;
                }
                Task::none()
            }
            // Nothing is changed while the dialog is closed or a direct message is opened.
            _ if !self.open || self.busy() => Task::none(),
            Message::QueryChanged(query) => self.set_query(query),
            Message::Pick(user) => {
                self.pick(user);
                Task::none()
            }
            Message::Unpick(user) => {
                self.unpick(&user);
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
            Message::InviteAnyway => {
                if !self.unknown.is_empty() {
                    self.unknown.clear();
                    self.proceed();
                }
                Task::none()
            }
            Message::DismissUnknown => {
                self.unknown.clear();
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
            Event::Rooms(RoomsEvt::UserProfile { request, .. }) if self.is_looking(*request) => {
                self.answer_lookup(*request, true);
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.is_looking(*request) => {
                if matches!(kind, ErrorKind::NotFound) {
                    self.answer_lookup(*request, false);
                } else {
                    self.fail_lookup();
                }
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) if self.awaits_invite(*request) => {
                self.answer_invite(*request, true);
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.awaits_invite(*request) => {
                self.answer_invite(*request, false);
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
        let go = match self.mode {
            Mode::Direct => t!("w11-start-dm-go"),
            Mode::Invite(_) => t!("w11-invite-go"),
        };
        Dialog::new(self.title(), self.body().map(wrap))
            .secondary(
                t!("w11-start-dm-cancel"),
                (!self.busy()).then(|| wrap(Message::Cancel)),
            )
            .primary(go, self.can_go().then(|| wrap(Message::Go)))
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// The title: the direct message, or the invite to the room.
    fn title(&self) -> String {
        match &self.mode {
            Mode::Direct => t!("w11-start-dm-title"),
            Mode::Invite(invite) => t!(
                "w11-invite-title",
                room = streamer::name(&invite.room_name).into_owned()
            ),
        }
    }

    /// A failed search: no people, and the error line instead of the results.
    fn fail_search(&mut self) {
        self.users.clear();
        self.search_failed = true;
        self.refresh();
    }

    /// Whether Go is allowed: a person is picked (or, invite mode, one or more), and nothing is
    /// being opened or sent.
    fn can_go(&self) -> bool {
        let picked = match self.mode {
            Mode::Direct => self.picked.is_some(),
            Mode::Invite(_) => !self.picks.is_empty(),
        };
        self.open && !self.busy() && self.unknown.is_empty() && picked
    }

    /// The line under the search field, while Go is off for want of a person picked. Nothing
    /// while a direct message opens, the profiles are looked up or invites are sent, nor while
    /// the warning about unknown people shows.
    fn hint(&self) -> Option<String> {
        if !self.open || self.busy() || !self.unknown.is_empty() || self.can_go() {
            return None;
        }
        Some(match self.mode {
            Mode::Direct => t!("w11-start-dm-hint"),
            Mode::Invite(_) => t!("w11-invite-hint"),
        })
    }
}

#[cfg(test)]
mod tests;
