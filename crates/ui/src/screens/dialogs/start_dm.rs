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

use std::time::{Duration, Instant};

use iced::alignment::Vertical;
use iced::widget::button::{self, Status};
use iced::widget::text::Wrapping;
use iced::widget::{Column, Row, button as button_widget, column, container, operation, row, text};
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

impl Invite {
    /// The invite of `room`, with the members already there.
    fn new(room: RoomId, room_name: String, members: &[Member]) -> Self {
        let present = members
            .iter()
            .filter_map(|member| match member.state {
                MemberState::Joined => Some((member.id.clone(), Presence::InRoom)),
                MemberState::Invited => Some((member.id.clone(), Presence::Invited)),
                _ => None,
            })
            .collect();
        Self {
            room,
            room_name,
            present,
            waiting: Vec::new(),
            sent: 0,
            refused: Vec::new(),
        }
    }

    /// The status of `user` in the room, if they are there or invited.
    fn presence(&self, user: &UserId) -> Option<Presence> {
        self.present
            .iter()
            .find(|(id, _)| id == user)
            .map(|(_, presence)| *presence)
    }
}

/// Why a person's row shows a status instead of a pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    /// Already in the room.
    InRoom,
    /// Already invited.
    Invited,
}

impl Presence {
    /// The status line of the row.
    fn label(self) -> String {
        match self {
            Self::InRoom => t!("w11-invite-in-room"),
            Self::Invited => t!("w11-invite-invited"),
        }
    }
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

    /// Whether invites are asked and not answered yet.
    fn inviting(&self) -> bool {
        matches!(&self.mode, Mode::Invite(invite) if !invite.waiting.is_empty())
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

    /// Whether `request` is the one the direct message is opened with.
    fn is_opening(&self, request: RequestId) -> bool {
        self.opening
            .as_ref()
            .is_some_and(|opening| opening.request == request)
    }

    /// Whether `request` is a profile lookup the dialog waits for.
    fn is_looking(&self, request: RequestId) -> bool {
        self.checking
            .as_ref()
            .is_some_and(|lookups| lookups.asked.iter().any(|(pending, _)| *pending == request))
    }

    /// Records the answer to a profile lookup. When the last one is in, the invite or the direct
    /// message goes on if every profile was found; else the warning lists the people not found.
    fn answer_lookup(&mut self, request: RequestId, found: bool) {
        let Some(lookups) = self.checking.as_mut() else {
            return;
        };
        let Some(index) = lookups
            .asked
            .iter()
            .position(|(pending, _)| *pending == request)
        else {
            return;
        };
        let (_, user) = lookups.asked.remove(index);
        if !found {
            lookups.missing.push(user);
        }
        if !lookups.asked.is_empty() {
            return;
        }
        let missing = std::mem::take(&mut lookups.missing);
        self.checking = None;
        if missing.is_empty() {
            self.proceed();
        } else {
            self.unknown = missing;
        }
    }

    /// A profile lookup failed for a reason other than "not found": the people's existence is
    /// unknown, so the lookups stop, nothing is sent, and the error line shows.
    fn fail_lookup(&mut self) {
        self.checking = None;
        self.check_failed = true;
    }

    /// Whether `request` is an invite the dialog waits for.
    fn awaits_invite(&self, request: RequestId) -> bool {
        matches!(&self.mode, Mode::Invite(invite)
            if invite.waiting.iter().any(|(pending, _)| *pending == request))
    }

    /// Picks a person: direct mode picks the one person; invite mode toggles the person in the
    /// list of people to invite. The people already in the room cannot be picked.
    fn pick(&mut self, user: UserId) {
        match &self.mode {
            Mode::Direct => self.picked = Some(user),
            Mode::Invite(invite) => {
                if invite.presence(&user).is_some() {
                    return;
                }
                match self.picks.iter().position(|pick| pick.id == user) {
                    Some(index) => {
                        self.picks.remove(index);
                    }
                    None => {
                        let Some(entry) = self.rows.iter().find(|entry| entry.id == user) else {
                            return;
                        };
                        self.picks.push(entry.clone());
                    }
                }
            }
        }
    }

    /// Removes the pick of `user` (the × of its chip). Only in invite mode, and not while the
    /// invites are sent.
    fn unpick(&mut self, user: &UserId) {
        if self.busy() || !matches!(self.mode, Mode::Invite(_)) {
            return;
        }
        self.picks.retain(|pick| pick.id != *user);
    }

    /// Whether the row of `user` shows it as picked.
    fn is_picked(&self, user: &UserId) -> bool {
        match self.mode {
            Mode::Direct => self.picked.as_ref() == Some(user),
            Mode::Invite(_) => self.picks.iter().any(|pick| pick.id == *user),
        }
    }

    /// The status of `user` in the room, in invite mode.
    fn presence(&self, user: &UserId) -> Option<Presence> {
        match &self.mode {
            Mode::Direct => None,
            Mode::Invite(invite) => invite.presence(user),
        }
    }

    /// Queues one invite per person picked. The picks stay until their invite is answered.
    fn send_invites(&mut self) {
        let Mode::Invite(invite) = &mut self.mode else {
            return;
        };
        invite.refused.clear();
        for pick in &self.picks {
            let request = RequestId::next();
            self.outbox.push(Command::Rooms(RoomsCmd::InviteUser {
                request,
                room: invite.room.clone(),
                user: pick.id.clone(),
                reason: None,
            }));
            invite.waiting.push((request, pick.id.clone()));
        }
    }

    /// Records the answer to an invite: an accepted one leaves the picks, a refused one is
    /// listed. When the last answer of the batch is in, the dialog ends or stays open.
    fn answer_invite(&mut self, request: RequestId, accepted: bool) {
        let Mode::Invite(invite) = &mut self.mode else {
            return;
        };
        let Some(index) = invite
            .waiting
            .iter()
            .position(|(pending, _)| *pending == request)
        else {
            return;
        };
        let (_, user) = invite.waiting.remove(index);
        if accepted {
            invite.sent += 1;
            self.picks.retain(|pick| pick.id != user);
        } else {
            invite.refused.push(user);
        }
        if invite.waiting.is_empty() {
            self.end_invites();
        }
    }

    /// Every invite of the batch is answered. Without refusals the dialog ends with the count;
    /// with some, it stays open, the picks left are the refused people.
    fn end_invites(&mut self) {
        let Mode::Invite(invite) = &self.mode else {
            return;
        };
        if invite.refused.is_empty() {
            let sent = invite.sent;
            self.reset();
            self.outcome = Some(Outcome::Invited(sent));
        } else {
            self.picks.retain(|pick| invite.refused.contains(&pick.id));
        }
    }

    /// The invites that were not sent (no core connected): they count as refused.
    fn refuse_waiting(&mut self) {
        if let Mode::Invite(invite) = &mut self.mode {
            let pending = std::mem::take(&mut invite.waiting);
            invite
                .refused
                .extend(pending.into_iter().map(|(_, user)| user));
        }
        self.end_invites();
    }

    /// The query, without the spaces around it.
    fn term(&self) -> &str {
        self.query.trim()
    }

    /// Stores the new query and starts its pause. The results of the previous query go, the
    /// direct-message pick is dropped, and the answers to it are stale. The people picked to
    /// invite stay picked. A term too short to search starts no pause.
    fn set_query(&mut self, query: String) -> Task<Message> {
        self.query = query;
        self.generation = self.generation.wrapping_add(1);
        self.search = Search::Idle;
        self.search_failed = false;
        self.users.clear();
        self.picked = None;
        self.unknown.clear();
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

    /// Go: when allowed, looks up the profiles first if the switch is on, else goes on at once.
    fn go(&mut self) {
        if !self.can_go() {
            return;
        }
        self.check_failed = false;
        if !self.prompt_unknown {
            self.proceed();
            return;
        }
        let people: Vec<UserId> = match &self.mode {
            Mode::Direct => self.picked.iter().cloned().collect(),
            Mode::Invite(_) => self.picks.iter().map(|pick| pick.id.clone()).collect(),
        };
        self.look_up(people);
    }

    /// Asks the core for the profile of each person; the answers come back to `on_event`.
    fn look_up(&mut self, people: Vec<UserId>) {
        if people.is_empty() {
            return;
        }
        let asked: Vec<(RequestId, UserId)> = people
            .into_iter()
            .map(|user| {
                let request = RequestId::next();
                self.outbox.push(Command::Rooms(RoomsCmd::GetUserProfile {
                    request,
                    user: user.clone(),
                }));
                (request, user)
            })
            .collect();
        let now = Instant::now();
        self.checking = Some(Lookups {
            asked,
            missing: Vec::new(),
            started: now,
            now,
        });
    }

    /// Goes on with the Go: the invites of the people picked, or the direct message with the
    /// person picked.
    fn proceed(&mut self) {
        if matches!(self.mode, Mode::Invite(_)) {
            self.send_invites();
            return;
        }
        let Some(user) = self.picked.clone() else {
            return;
        };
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
                    avatar: None,
                    id: typed,
                });
            }
        }
        rows.extend(self.users.iter().map(user_entry));
        self.rows = rows;
    }

    /// Clears the fields and closes the dialog. The outcome is left alone. The generation moves
    /// on, so that the pause of a query typed before is stale. Back to direct-message mode.
    fn reset(&mut self) {
        self.open = false;
        self.query.clear();
        self.generation = self.generation.wrapping_add(1);
        self.search = Search::Idle;
        self.search_failed = false;
        self.rows.clear();
        self.users.clear();
        self.picked = None;
        self.picks.clear();
        self.mode = Mode::Direct;
        self.opening = None;
        self.failed = false;
        self.checking = None;
        self.unknown.clear();
        self.check_failed = false;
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

        // In invite mode the label, the chips and the field form one group, so the label is
        // drawn here, above the chips, rather than by the field.
        let invite = matches!(self.mode, Mode::Invite(_));
        let mut field = text_field(
            (!invite).then_some(search_label.as_str()),
            &self.query,
            placeholder.as_str(),
            Message::QueryChanged,
        );
        if let Some(hint) = self.hint() {
            field = field.help(&hint);
        }
        let field = field.id(field_id()).on_submit(Message::Go);
        let search: Element<'_, Message> = if invite {
            let mut group = Column::new().spacing(tokens.space.x1).push(
                text(search_label.clone())
                    .size(tokens.font.size_root)
                    .color(tokens.colors.text_primary),
            );
            if !self.picks.is_empty() {
                group = group.push(self.chips_view(busy));
            }
            group.push(field_view(field, busy)).into()
        } else {
            field_view(field, busy)
        };

        let mut list = Column::new().spacing(tokens.space.x1);
        for entry in &self.rows {
            let selected = self.is_picked(&entry.id);
            let presence = self.presence(&entry.id);
            let on_press = (!busy && presence.is_none()).then(|| Message::Pick(entry.id.clone()));
            list = list.push(row_view(entry, selected, presence, on_press));
        }

        let mut column = Column::new()
            .spacing(tokens.space.x3)
            .push(search)
            .push(list);

        if self.search_failed {
            column = column.push(error_text(t!("w11-start-dm-search-failed")));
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
        if let Some(lookups) = self.checking.as_ref() {
            let phase = spinner::phase_at(lookups.started, lookups.now);
            column = column.push(
                Row::new()
                    .spacing(tokens.space.x2)
                    .align_y(Vertical::Center)
                    .push(spinner::spinner(SPINNER_SIZE, phase))
                    .push(text(t!("w11-invite-checking")).size(tokens.font.size_body_sm)),
            );
        }
        if !self.unknown.is_empty() {
            column = column.push(self.unknown_view());
        }
        if self.failed {
            column = column.push(error_text(t!("w11-start-dm-failed")));
        }
        if self.check_failed {
            column = column.push(error_text(t!("w11-start-dm-check-failed")));
        }
        if let Mode::Invite(invite) = &self.mode {
            if self.inviting() {
                column = column.push(
                    text(t!("w11-invite-inviting"))
                        .size(tokens.font.size_body_sm)
                        .color(tokens.colors.text_secondary),
                );
            }
            if !invite.refused.is_empty() && !busy {
                let users: Vec<&str> = invite.refused.iter().map(UserId::as_str).collect();
                column = column.push(error_text(t!(
                    "w11-invite-failed",
                    users = users.join(", ")
                )));
            }
        }
        column.into()
    }
}

impl State {
    /// The warning about the people whose profile was not found: their IDs, and Invite anyway or
    /// Cancel (which keeps the people picked, and sends nothing).
    fn unknown_view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let users: Vec<&str> = self.unknown.iter().map(UserId::as_str).collect();
        let warning = text(t!("w11-invite-unknown", users = users.join(", ")))
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_warning_primary);
        let cancel = t!("w11-start-dm-cancel");
        let anyway = t!("w11-invite-anyway");
        let buttons = Row::new()
            .spacing(tokens.space.x2)
            .push(ui_button::secondary(&cancel, Some(Message::DismissUnknown)))
            .push(ui_button::primary(&anyway, Some(Message::InviteAnyway)));
        Column::new()
            .spacing(tokens.space.x2)
            .push(warning)
            .push(buttons)
            .into()
    }
}

impl State {
    /// The chips of the picks (invite mode), wrapping over the lines of the dialog. Their × is
    /// off while the invites are sent.
    fn chips_view(&self, busy: bool) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut chips = Row::new().spacing(tokens.space.x2);
        for pick in &self.picks {
            let on_remove = (!busy).then(|| Message::Unpick(pick.id.clone()));
            chips = chips.push(chip_view(pick, on_remove));
        }
        chips.wrap().vertical_spacing(tokens.space.x2).into()
    }
}

/// A pick of the invite: a chip with a small avatar, the name (the user ID when there is none)
/// and a × sending `on_remove` (none while the invites are sent).
fn chip_view<'a>(entry: &Entry, on_remove: Option<Message>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let radius = tokens.radius.md;
    let background = colors.bg_subtle_secondary;

    let avatar: Element<'a, Message> = Avatar::new(entry.id.as_str(), Some(entry.name.as_str()))
        .mxc(entry.avatar.as_ref())
        .size(CHIP_AVATAR_SIZE)
        .view();
    let shown = streamer::name(&entry.name).into_owned();
    let name = text(shown.clone())
        .size(tokens.font.size_body_sm)
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let label = t!("w11-invite-unpick", name = shown);
    let remove = icon_button_labelled(Icon::Close, CHIP_ICON_SIZE, on_remove, label.as_str());
    let content = row![avatar, name, remove]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
    container(content)
        .padding([tokens.space.x1, tokens.space.x2])
        .style(move |_| iced::widget::container::Style {
            background: Some(iced::Background::Color(background)),
            border: iced::Border {
                radius: radius.into(),
                ..iced::Border::default()
            },
            ..iced::widget::container::Style::default()
        })
        .into()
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
        avatar: user.avatar.clone(),
    }
}

/// One result row: avatar, name and user ID, and the status of a person already in the room
/// or invited. It is a button sending `on_press` (none while a direct message opens, or for a
/// person already there), highlighted when it is picked.
fn row_view<'a>(
    entry: &Entry,
    selected: bool,
    presence: Option<Presence>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let avatar: Element<'a, Message> = Avatar::new(entry.id.as_str(), Some(entry.name.as_str()))
        .mxc(entry.avatar.as_ref())
        .size(avatar::MD)
        .view();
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
        let detail = text(entry.detail.clone())
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .wrapping(Wrapping::None);
        let detail = container(detail).width(Length::Fill).clip(true);
        column![name, detail]
            .spacing(tokens.space.x1)
            .width(Length::Fill)
            .into()
    };
    let mut content = row![avatar, body]
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center);
    if let Some(presence) = presence {
        content = content.push(
            text(presence.label())
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary)
                .wrapping(Wrapping::None),
        );
    }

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

    /// A member of the room, with its membership.
    fn member(id: &str, state: MemberState) -> Member {
        Member {
            id: UserId::from(id),
            display_name: None,
            avatar: None,
            power_level: 0,
            state,
        }
    }

    /// An invite dialog for `!design:lattice.test`, with `members` in the room, where `query`
    /// was typed and its search answered with `users`.
    fn invite_answered(members: &[Member], query: &str, users: Vec<UserHit>) -> State {
        let mut state = State::default();
        state.open_invite(
            RoomId::from("!design:lattice.test"),
            "Design review".to_owned(),
            members,
        );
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

    /// The invites queued since the last call: their requests, rooms and people.
    fn invites(state: &mut State) -> Vec<(RequestId, RoomId, UserId)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::InviteUser {
                    request,
                    room,
                    user,
                    reason: None,
                }) => Some((request, room, user)),
                _ => None,
            })
            .collect()
    }

    /// The people picked to invite, in pick order.
    fn picked_users(state: &State) -> Vec<UserId> {
        state.picks.iter().map(|pick| pick.id.clone()).collect()
    }

    /// The people whose invite the latest batch refused, in invite mode.
    fn refused_of(state: &State) -> Vec<UserId> {
        match &state.mode {
            Mode::Invite(invite) => invite.refused.clone(),
            Mode::Direct => Vec::new(),
        }
    }

    fn ann_and_bob() -> Vec<UserHit> {
        vec![
            hit("@ann:lattice.test", Some("Ann")),
            hit("@bob:lattice.test", Some("Bob")),
        ]
    }

    #[test]
    fn invite_go_is_disabled_until_a_pick() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        assert!(!state.can_go());
        let _ = state.update(Message::Go);
        assert!(invites(&mut state).is_empty());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        assert!(state.can_go());
    }

    #[test]
    fn invite_picks_toggle_and_survive_a_new_query() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        assert_eq!(
            picked_users(&state),
            vec![UserId::from("@bob:lattice.test")]
        );
        let _ = state.update(Message::QueryChanged("bob".to_owned()));
        assert_eq!(
            picked_users(&state),
            vec![UserId::from("@bob:lattice.test")]
        );
    }

    #[test]
    fn a_pick_stays_a_chip_with_its_name_after_a_new_query() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::QueryChanged("zoe".to_owned()));
        let generation = state.generation();
        let _ = state.update(Message::SearchDue(generation));
        let (request, _) = searches(&mut state).remove(0);
        state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
            request,
            users: vec![hit("@zoe:lattice.test", Some("Zoe"))],
        }));
        assert!(
            !state
                .rows
                .iter()
                .any(|row| row.id.as_str() == "@ann:lattice.test")
        );
        assert_eq!(state.picks.len(), 1);
        assert_eq!(state.picks[0].id, UserId::from("@ann:lattice.test"));
        assert_eq!(state.picks[0].name, "Ann");
    }

    #[test]
    fn the_chip_cross_removes_the_pick_only_in_invite_mode() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Unpick(UserId::from("@ann:lattice.test")));
        assert_eq!(
            picked_users(&state),
            vec![UserId::from("@bob:lattice.test")]
        );
        assert!(state.can_go());
        let _ = state.update(Message::Unpick(UserId::from("@bob:lattice.test")));
        assert!(state.picks.is_empty());
        assert!(!state.can_go());

        let mut direct = State::default();
        direct.open();
        let _ = direct.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = direct.update(Message::Unpick(UserId::from("@ann:lattice.test")));
        assert!(direct.can_go());
    }

    #[test]
    fn go_invites_each_person_picked_once() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Go);
        let sent = invites(&mut state);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].1, RoomId::from("!design:lattice.test"));
        assert_eq!(sent[0].2, UserId::from("@ann:lattice.test"));
        assert_eq!(sent[1].2, UserId::from("@bob:lattice.test"));
        assert!(state.busy());
        assert!(!state.can_go());
    }

    #[test]
    fn accepted_invites_close_the_dialog_with_the_count() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Go);
        for (request, _, _) in invites(&mut state) {
            state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        }
        assert!(!state.is_open());
        assert!(!state.busy());
        assert_eq!(state.take_outcome(), Some(Outcome::Invited(2)));
    }

    #[test]
    fn a_refused_invite_keeps_the_dialog_open_with_that_person_picked() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Go);
        let sent = invites(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request: sent[0].0 }));
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(sent[1].0),
            kind: ErrorKind::Forbidden,
        });
        assert!(state.is_open());
        assert!(!state.busy());
        assert_eq!(state.take_outcome(), None);
        assert_eq!(
            picked_users(&state),
            vec![UserId::from("@bob:lattice.test")]
        );
        assert_eq!(refused_of(&state), vec![UserId::from("@bob:lattice.test")]);
    }

    #[test]
    fn cancel_after_some_invites_reports_the_count() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Go);
        let sent = invites(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request: sent[0].0 }));
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(sent[1].0),
            kind: ErrorKind::Forbidden,
        });
        let _ = state.update(Message::Cancel);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Invited(1)));
    }

    #[test]
    fn a_send_that_fails_refuses_the_invites_and_keeps_the_dialog_open() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let _ = invites(&mut state);
        state.send_failed();
        assert!(state.is_open());
        assert!(!state.busy());
        assert_eq!(refused_of(&state), vec![UserId::from("@ann:lattice.test")]);
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn people_already_in_the_room_cannot_be_picked() {
        let members = [
            member("@bob:lattice.test", MemberState::Joined),
            member("@ann:lattice.test", MemberState::Invited),
            member("@carol:lattice.test", MemberState::Left),
        ];
        let mut state = invite_answered(
            &members,
            "ann",
            vec![
                hit("@ann:lattice.test", Some("Ann")),
                hit("@bob:lattice.test", Some("Bob")),
                hit("@carol:lattice.test", Some("Carol")),
            ],
        );
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        assert!(state.picks.is_empty());
        assert_eq!(
            state.presence(&UserId::from("@bob:lattice.test")),
            Some(Presence::InRoom)
        );
        assert_eq!(
            state.presence(&UserId::from("@ann:lattice.test")),
            Some(Presence::Invited)
        );
        assert_eq!(state.presence(&UserId::from("@carol:lattice.test")), None);
        let _ = state.update(Message::Pick(UserId::from("@carol:lattice.test")));
        assert_eq!(
            picked_users(&state),
            vec![UserId::from("@carol:lattice.test")]
        );
    }

    #[test]
    fn the_hint_shows_exactly_while_go_is_off() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        assert!(!state.can_go());
        assert_eq!(
            state.hint().as_deref(),
            Some(t!("w11-start-dm-hint").as_str())
        );
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        assert!(state.can_go());
        assert_eq!(state.hint(), None);
        let _ = state.update(Message::Go);
        assert!(state.busy());
        assert_eq!(state.hint(), None, "the spinner says why Go is off");
    }

    #[test]
    fn the_invite_hint_shows_until_someone_is_picked() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        assert_eq!(
            state.hint().as_deref(),
            Some(t!("w11-invite-hint").as_str())
        );
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        assert_eq!(state.hint(), None);
        let _ = state.update(Message::Unpick(UserId::from("@ann:lattice.test")));
        assert!(state.hint().is_some());
    }

    #[test]
    fn no_hint_while_the_dialog_is_closed() {
        let mut state = State::default();
        assert_eq!(state.hint(), None);
        state.open();
        assert!(state.hint().is_some());
        state.cancel();
        assert_eq!(state.hint(), None);
    }

    #[test]
    fn opening_the_dialog_again_is_direct_mode() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        state.cancel();
        assert!(!state.is_open());
        state.open();
        assert!(matches!(state.mode, Mode::Direct));
        assert!(state.picks.is_empty());
        assert_eq!(state.title(), t!("w11-start-dm-title"));
    }

    /// The profile lookups queued since the last call: their requests and people.
    fn lookups(state: &mut State) -> Vec<(RequestId, UserId)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::GetUserProfile { request, user }) => Some((request, user)),
                _ => None,
            })
            .collect()
    }

    /// Answers a profile lookup: the person is found.
    fn found(state: &mut State, request: RequestId, user: &UserId) {
        state.on_event(&Event::Rooms(RoomsEvt::UserProfile {
            request,
            user: user.clone(),
        }));
    }

    /// Answers a profile lookup: the person is not found.
    fn not_found(state: &mut State, request: RequestId) {
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::NotFound,
        });
    }

    #[test]
    fn without_the_prompt_go_sends_the_direct_message_at_once() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let sent = state.take_outbox();
        assert_eq!(sent.len(), 1);
        assert!(matches!(sent[0], Command::Rooms(RoomsCmd::CreateDm { .. })));
    }

    #[test]
    fn with_the_prompt_go_looks_the_person_up_first() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        assert!(state.busy());
        assert!(!state.can_go());
        let asked = lookups(&mut state);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].1, UserId::from("@ann:lattice.test"));
        assert!(dms(&mut state).is_empty());
        found(&mut state, asked[0].0, &asked[0].1);
        assert!(state.unknown.is_empty());
        assert_eq!(dms(&mut state).len(), 1);
    }

    #[test]
    fn a_person_not_found_gets_the_warning_and_no_direct_message() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let asked = lookups(&mut state);
        not_found(&mut state, asked[0].0);
        assert!(state.is_open());
        assert!(!state.busy());
        assert!(!state.can_go());
        assert_eq!(state.unknown, vec![UserId::from("@ann:lattice.test")]);
        assert_eq!(state.hint(), None);
        assert!(dms(&mut state).is_empty());
    }

    #[test]
    fn invite_anyway_goes_on_with_the_direct_message() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let asked = lookups(&mut state);
        not_found(&mut state, asked[0].0);
        let _ = state.update(Message::InviteAnyway);
        assert!(state.unknown.is_empty());
        assert!(state.busy());
        assert_eq!(dms(&mut state).len(), 1);
    }

    #[test]
    fn cancel_of_the_warning_sends_nothing_and_keeps_the_pick() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let asked = lookups(&mut state);
        not_found(&mut state, asked[0].0);
        let _ = state.update(Message::DismissUnknown);
        assert!(state.unknown.is_empty());
        assert!(state.take_outbox().is_empty());
        assert!(state.is_open());
        assert!(state.can_go());
        assert_eq!(state.picked, Some(UserId::from("@ann:lattice.test")));
    }

    #[test]
    fn cancel_is_refused_while_the_profiles_are_looked_up() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let _ = state.update(Message::Cancel);
        assert!(state.is_open());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn a_send_that_fails_during_the_lookup_shows_the_error_not_the_warning() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let _ = lookups(&mut state);
        state.send_failed();
        assert!(!state.busy());
        assert!(state.is_open());
        assert!(state.unknown.is_empty());
        assert!(state.check_failed);
        assert!(dms(&mut state).is_empty());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn a_lookup_failing_for_another_reason_than_not_found_invites_nobody() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let asked = lookups(&mut state);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(asked[0].0),
            kind: ErrorKind::Network,
        });
        assert!(state.is_open());
        assert!(!state.busy());
        assert!(state.unknown.is_empty());
        assert!(state.check_failed);
        assert!(dms(&mut state).is_empty());
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn go_again_after_a_failed_lookup_looks_up_again() {
        let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Go);
        let asked = lookups(&mut state);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(asked[0].0),
            kind: ErrorKind::Network,
        });
        assert!(state.can_go());
        let _ = state.update(Message::Go);
        assert!(!state.check_failed);
        let retried = lookups(&mut state);
        assert_eq!(retried.len(), 1);
        found(&mut state, retried[0].0, &retried[0].1);
        assert_eq!(dms(&mut state).len(), 1);
    }

    #[test]
    fn invite_looks_up_each_person_then_invites_them() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Go);
        assert!(!state.can_go());
        let asked = lookups(&mut state);
        assert_eq!(asked.len(), 2);
        assert!(invites(&mut state).is_empty());
        found(&mut state, asked[0].0, &asked[0].1);
        found(&mut state, asked[1].0, &asked[1].1);
        let sent = invites(&mut state);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].2, UserId::from("@ann:lattice.test"));
        assert_eq!(sent[1].2, UserId::from("@bob:lattice.test"));
    }

    #[test]
    fn invite_warns_about_the_people_not_found_and_invites_all_on_invite_anyway() {
        let mut state = invite_answered(&[], "ann", ann_and_bob());
        state.set_prompt_unknown(true);
        let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
        let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::Go);
        let asked = lookups(&mut state);
        found(&mut state, asked[0].0, &asked[0].1);
        not_found(&mut state, asked[1].0);
        assert!(invites(&mut state).is_empty());
        assert_eq!(state.unknown, vec![UserId::from("@bob:lattice.test")]);
        assert!(!state.can_go());
        let _ = state.update(Message::InviteAnyway);
        assert_eq!(invites(&mut state).len(), 2);
    }
}
