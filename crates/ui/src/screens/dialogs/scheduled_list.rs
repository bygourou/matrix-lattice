//! Scheduled messages dialog (W16.1): what the open room has scheduled, each with its time and
//! state, and per message Send now and Cancel. A message that failed says so and stays listed until
//! it is cancelled or sent now.
//!
//! The dialog never talks to the core: it queues `ScheduledCmd::SendNow` and `ScheduledCmd::Cancel`,
//! the app sends what [`State::take_outbox`] returns, and the answers come back to
//! [`State::on_event`]. The messages come from the app, which holds every room's list; the dialog
//! shows the open room's.

use crate::theme::fonts::text;
use iced::widget::{Column, Row};
use iced::{Element, Length};
use lattice_core::api::{
    Command, ErrorKind, Event, RequestId, RoomId, ScheduledCmd, ScheduledEvt, ScheduledId,
    ScheduledMessage, ScheduledState,
};

use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::modal::Dialog;
use crate::widgets::time::{self, ClockFormat};

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// Longest excerpt of a scheduled message shown, in characters.
const EXCERPT_CHARS: usize = 120;

/// The dialog's state.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// The room whose messages are listed.
    room: Option<RoomId>,
    /// Whether the times are shown on a 12-hour clock.
    twelve_hour: bool,
    /// The requests in flight, with the message each one acts on.
    pending: Vec<(RequestId, ScheduledId)>,
    /// Why the last action was refused, shown until the next action.
    failed: Option<ErrorKind>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Send this message now.
    SendNow(ScheduledId),
    /// Cancel this message.
    Cancel(ScheduledId),
    /// Close the dialog.
    Close,
}

/// How the dialog ended; the app closes it on this outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Closed.
    Closed,
}

impl State {
    /// Opens the dialog on the messages of `room`.
    pub fn open(&mut self, room: RoomId, twelve_hour: bool) {
        self.reset();
        self.room = Some(room);
        self.twelve_hour = twelve_hour;
        self.open = true;
        self.outcome = None;
    }

    /// Closes the dialog without an outcome (the session ended).
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Closes the dialog and records that it was closed.
    pub fn cancel(&mut self) {
        if !self.open {
            return;
        }
        self.reset();
        self.outcome = Some(Outcome::Closed);
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Takes the commands the app must send.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The core is not connected, so the actions in flight were not sent: they end, and the dialog
    /// says so.
    pub fn send_failed(&mut self) {
        if !self.pending.is_empty() {
            self.pending.clear();
            self.failed = Some(ErrorKind::Network);
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::SendNow(id) => {
                self.act(id, |request, id| ScheduledCmd::SendNow { request, id });
            }
            Message::Cancel(id) => {
                self.act(id, |request, id| ScheduledCmd::Cancel { request, id });
            }
            Message::Close => self.cancel(),
        }
    }

    /// Queues one action on a message, unless an action on it is still in flight.
    fn act(
        &mut self,
        id: ScheduledId,
        command: impl FnOnce(RequestId, ScheduledId) -> ScheduledCmd,
    ) {
        if self.is_busy(&id) {
            return;
        }
        let request = RequestId::next();
        self.pending.push((request, id.clone()));
        self.failed = None;
        self.outbox.push(Command::Scheduled(command(request, id)));
    }

    /// Applies a core event: an answer ends the action it answers, and a refusal says why.
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Scheduled(
                ScheduledEvt::Cancelled { request, .. } | ScheduledEvt::SentNow { request, .. },
            ) => self.finish(*request),
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.pending.iter().any(|(pending, _)| pending == request) => {
                self.finish(*request);
                self.failed = Some(kind.clone());
            }
            _ => {}
        }
    }

    /// The dialog: the open room's messages, each with Send now and Cancel, and Close. `items` is
    /// every room's list. `wrap` turns the dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        items: &'a [ScheduledMessage],
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        Dialog::new(t!("w16-scheduled-list-title"), self.body(items).map(wrap))
            .secondary(t!("w5-action-close"), Some(wrap(Message::Close)))
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// Clears the dialog. The outcome is left alone.
    fn reset(&mut self) {
        self.open = false;
        self.room = None;
        self.pending.clear();
        self.failed = None;
    }

    /// Whether an action on `id` is in flight.
    fn is_busy(&self, id: &ScheduledId) -> bool {
        self.pending.iter().any(|(_, pending)| pending == id)
    }

    /// Ends the action `request` answers.
    fn finish(&mut self, request: RequestId) {
        self.pending.retain(|(pending, _)| *pending != request);
    }

    /// The list of the open room, or the empty line, and why the last action was refused.
    fn body<'a>(&'a self, items: &'a [ScheduledMessage]) -> Element<'a, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let mine: Vec<&ScheduledMessage> = items
            .iter()
            .filter(|item| Some(&item.room) == self.room.as_ref())
            .collect();
        let mut body = Column::new().spacing(tokens.space.x3).width(Length::Fill);
        if mine.is_empty() {
            body = body.push(
                text(t!("w16-scheduled-list-empty"))
                    .size(tokens.font.size_body_md)
                    .color(colors.text_secondary),
            );
        }
        for item in mine {
            body = body.push(self.row(item));
        }
        if self.failed.is_some() {
            body = body.push(
                text(t!("w16-scheduled-list-error"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_critical_primary),
            );
        }
        body.into()
    }

    /// One scheduled message: its excerpt, its time and state, and its two buttons.
    fn row<'a>(&'a self, item: &ScheduledMessage) -> Element<'a, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let busy = self.is_busy(&item.id);
        let when = time::full_timestamp(
            item.send_at_ms,
            &time::local_zone(),
            if self.twelve_hour {
                ClockFormat::H12
            } else {
                ClockFormat::H24
            },
        );
        let (state, state_color) = match &item.state {
            ScheduledState::Pending => (
                t!("w16-scheduled-list-pending", when = when),
                colors.text_secondary,
            ),
            ScheduledState::Failed(_) => (
                t!("w16-scheduled-list-failed-state", when = when),
                colors.text_critical_primary,
            ),
        };
        let send_now = button::secondary(
            &t!("w16-scheduled-list-send-now"),
            (!busy).then(|| Message::SendNow(item.id.clone())),
        );
        let cancel = button::destructive_secondary(
            &t!("w16-scheduled-list-cancel"),
            (!busy).then(|| Message::Cancel(item.id.clone())),
        );
        Column::new()
            .spacing(tokens.space.x1)
            .width(Length::Fill)
            .push(
                text(excerpt(&item.message.body))
                    .size(tokens.font.size_body_md)
                    .color(colors.text_primary),
            )
            .push(
                text(state)
                    .size(tokens.font.size_body_sm)
                    .color(state_color),
            )
            .push(
                Row::new()
                    .spacing(tokens.space.x2)
                    .push(send_now)
                    .push(cancel),
            )
            .into()
    }
}

/// The first line of `body`, cut to [`EXCERPT_CHARS`] characters with an ellipsis.
fn excerpt(body: &str) -> String {
    let line = body.lines().next().unwrap_or_default();
    if line.chars().count() <= EXCERPT_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(EXCERPT_CHARS).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::{TextFormat, TextMessage};
    use lattice_core::api::{Area, ScheduleMode};

    use super::*;

    const ROOM: &str = "!design:lattice.test";

    fn item(id: &str, room: &str) -> ScheduledMessage {
        ScheduledMessage {
            id: ScheduledId(id.to_owned()),
            room: RoomId::from(room),
            message: TextMessage {
                body: format!("message {id}"),
                format: TextFormat::Plain,
                kind: Default::default(),
                emoticons: Vec::new(),
            },
            send_at_ms: 1_800_000_000_000,
            mode: ScheduleMode::Local,
            state: ScheduledState::Pending,
        }
    }

    fn opened() -> State {
        let mut state = State::default();
        state.open(RoomId::from(ROOM), false);
        state
    }

    fn commands(state: &mut State) -> Vec<ScheduledCmd> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Scheduled(cmd) => Some(cmd),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn send_now_queues_the_command_for_the_message() {
        let mut state = opened();
        state.update(Message::SendNow(ScheduledId("txn_1".to_owned())));

        let sent = commands(&mut state);

        assert!(matches!(
            sent.as_slice(),
            [ScheduledCmd::SendNow { id, .. }] if id.0 == "txn_1"
        ));
    }

    #[test]
    fn cancel_queues_the_command_for_the_message() {
        let mut state = opened();
        state.update(Message::Cancel(ScheduledId("txn_2".to_owned())));

        assert!(matches!(
            commands(&mut state).as_slice(),
            [ScheduledCmd::Cancel { id, .. }] if id.0 == "txn_2"
        ));
    }

    #[test]
    fn a_second_action_on_a_busy_message_is_ignored() {
        let mut state = opened();
        let id = ScheduledId("txn_3".to_owned());
        state.update(Message::Cancel(id.clone()));
        state.update(Message::SendNow(id));

        assert_eq!(commands(&mut state).len(), 1);
    }

    #[test]
    fn answer_ends_the_action_and_the_message_can_be_acted_on_again() {
        let mut state = opened();
        let id = ScheduledId("txn_4".to_owned());
        state.update(Message::Cancel(id.clone()));
        let request = state.pending[0].0;

        state.on_event(&Event::Scheduled(ScheduledEvt::Cancelled {
            request,
            id: id.clone(),
        }));

        assert!(!state.is_busy(&id));
        assert!(state.is_open(), "answers keep the dialog open");
    }

    #[test]
    fn refused_action_says_why_and_frees_the_message() {
        let mut state = opened();
        let id = ScheduledId("txn_5".to_owned());
        state.update(Message::SendNow(id.clone()));
        let request = state.pending[0].0;

        state.on_event(&Event::Error {
            area: Area::Scheduled,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert_eq!(state.failed, Some(ErrorKind::Network));
        assert!(!state.is_busy(&id));
    }

    #[test]
    fn the_open_room_is_the_one_listed() {
        let state = opened();
        let items = [item("a", ROOM), item("b", "!other:lattice.test")];

        let mine: Vec<&ScheduledMessage> = items
            .iter()
            .filter(|item| Some(&item.room) == state.room.as_ref())
            .collect();

        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].id.0, "a");
    }

    #[test]
    fn close_records_that_it_was_closed() {
        let mut state = opened();
        state.update(Message::Close);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn excerpt_keeps_the_first_line_and_cuts_long_ones() {
        assert_eq!(excerpt("one\ntwo"), "one");
        let long = "x".repeat(EXCERPT_CHARS + 5);
        let cut = excerpt(&long);
        assert_eq!(cut.chars().count(), EXCERPT_CHARS + 1);
        assert!(cut.ends_with('…'));
    }
}
