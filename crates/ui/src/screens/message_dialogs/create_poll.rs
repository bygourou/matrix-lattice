//! Create poll dialog (W11, F33b): asks a question and two or more answers, then sends the poll
//! to the room. An open poll shows its votes as they come; a closed poll shows them once it
//! ends. The poll takes one answer per voter. A failed send keeps the form filled in.
//!
//! The same form edits a poll the user sent, while nobody has voted: it is prefilled with the
//! poll, and the send replaces the poll.

use crate::theme::fonts::text;
use iced::widget::{Space, column, row};
use iced::{Alignment, Element, Length};
use lattice_core::api::timeline::{EventKey, Poll, PollKind, TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, EventId, RequestId, RoomId};

use crate::screens::message_dialogs::MessageRef;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::error_text::error_text;
use crate::widgets::radio::radio_group_disabled;
use crate::widgets::text_field::text_field;

/// Fewest answers a poll takes.
const MIN_ANSWERS: usize = 2;

/// Most answers a poll takes.
const MAX_ANSWERS: usize = 20;

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The room the poll is sent to, `None` while the dialog is closed.
    room: Option<RoomId>,
    /// The thread root the poll is sent in, `None` for the main timeline.
    thread: Option<EventId>,
    /// The poll being edited, `None` when the dialog sends a new poll.
    edit_of: Option<EventId>,
    /// The question typed.
    question: String,
    /// The answers typed, in order: at least [`MIN_ANSWERS`] while the dialog is open.
    options: Vec<String>,
    /// Whether the poll is closed (its votes are hidden until it ends). An open poll by default.
    closed: bool,
    /// The user tried to send with a blank question or a blank answer.
    invalid: bool,
    /// Where the send stands.
    phase: Phase,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// Where the send stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The form is filled in by the user.
    #[default]
    Editing,
    /// Sent; the core's answer awaited.
    Sending(RequestId),
    /// The core failed to queue the poll: the form is shown again with an error.
    Failed,
    /// The core queued the poll: the dialog is done.
    Done,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed the question.
    QuestionChanged(String),
    /// The user typed the answer at this position.
    OptionChanged(usize, String),
    /// The user asked for one more answer.
    AddOption,
    /// The user removed the answer at this position.
    RemoveOption(usize),
    /// The poll type was picked: `true` for a closed poll, `false` for an open one.
    KindChanged(bool),
    /// The poll is sent (Enter in a field, or the create button).
    Send,
    /// The cancel button was pressed. The parent closes the dialog.
    Cancel,
}

impl State {
    /// Opens the dialog for a poll in `room` (in the thread `thread` when it is given), with two
    /// blank answers.
    pub fn open(&mut self, room: RoomId, thread: Option<EventId>) {
        self.reset();
        self.room = Some(room);
        self.thread = thread;
    }

    /// Opens the dialog to edit the poll `message` with the content `poll`: the form starts
    /// with its question, answers and poll type.
    pub fn open_edit(&mut self, message: &MessageRef, poll: &Poll) {
        self.reset();
        self.room = Some(message.room.clone());
        self.thread = message.thread.clone();
        self.edit_of = Some(message.event.clone());
        self.question = poll.question.clone();
        self.options = poll
            .answers
            .iter()
            .map(|answer| answer.text.clone())
            .collect();
        while self.options.len() < MIN_ANSWERS {
            self.options.push(String::new());
        }
        self.closed = poll.kind == PollKind::Undisclosed;
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.reset();
    }

    /// Whether the poll was queued, so the dialog closes.
    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// Applies a core event: the answer to the poll sent.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::Queued { request, .. })
                if self.phase == Phase::Sending(*request) =>
            {
                self.phase = Phase::Done;
            }
            Event::Timeline(TimelineEvt::Done { request })
                if self.phase == Phase::Sending(*request) =>
            {
                self.phase = Phase::Done;
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.phase == Phase::Sending(*request) => self.phase = Phase::Failed,
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::QuestionChanged(question) => {
                self.question = question;
                self.invalid = false;
                self.back_to_editing();
            }
            Message::OptionChanged(index, answer) => {
                if let Some(option) = self.options.get_mut(index) {
                    *option = answer;
                }
                self.invalid = false;
                self.back_to_editing();
            }
            Message::AddOption => {
                if self.options.len() < MAX_ANSWERS {
                    self.options.push(String::new());
                }
                self.invalid = false;
            }
            Message::RemoveOption(index) => {
                if self.options.len() > MIN_ANSWERS && index < self.options.len() {
                    self.options.remove(index);
                }
                self.invalid = false;
            }
            Message::KindChanged(closed) => self.closed = closed,
            Message::Send => self.send(),
            // The parent closes the dialog.
            Message::Cancel => {}
        }
    }

    /// Leaves the failed phase when the user edits the poll after a failure: the error line goes
    /// and the form is ready to send again.
    fn back_to_editing(&mut self) {
        if self.phase == Phase::Failed {
            self.phase = Phase::Editing;
        }
    }

    /// Renders the dialog body: the question, the answers, the poll type and the buttons.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let sending = matches!(self.phase, Phase::Sending(_));

        let question_label = t!("w11-poll-question");
        let mut question = text_field(
            Some(&question_label),
            &self.question,
            "",
            Message::QuestionChanged,
        );
        if self.invalid && self.question.trim().is_empty() {
            let missing = t!("w11-poll-missing-question");
            question = question.error(&missing);
        }
        question = if sending {
            question.disabled()
        } else {
            question.on_submit(Message::Send)
        };

        let mut body = column![Element::from(question)].spacing(tokens.space.x3);
        for (index, answer) in self.options.iter().enumerate() {
            let label = t!("w11-poll-option", number = index + 1);
            let mut field = text_field(Some(&label), answer, "", move |value| {
                Message::OptionChanged(index, value)
            });
            if self.invalid && answer.trim().is_empty() {
                let missing = t!("w11-poll-missing-option");
                field = field.error(&missing);
            }
            field = if sending {
                field.disabled()
            } else {
                field.on_submit(Message::Send)
            };
            let mut line = row![Element::from(field)].spacing(tokens.space.x2);
            if self.options.len() > MIN_ANSWERS {
                line = line.push(button::tertiary(
                    &t!("w11-poll-remove-option"),
                    (!sending).then_some(Message::RemoveOption(index)),
                ));
            }
            body = body.push(line.align_y(Alignment::Center));
        }

        let can_add = !sending && self.options.len() < MAX_ANSWERS;
        body = body.push(button::secondary(
            &t!("w11-poll-add-option"),
            can_add.then_some(Message::AddOption),
        ));
        if self.options.len() >= MAX_ANSWERS {
            body = body.push(
                text(t!("w11-poll-max-answers", count = MAX_ANSWERS))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        }

        let open_label = t!("w11-poll-type-open");
        let closed_label = t!("w11-poll-type-closed");
        let kinds = [(false, open_label.as_str()), (true, closed_label.as_str())];
        body = body
            .push(
                text(t!("w11-poll-type-label"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            )
            .push(radio_group_disabled(
                &kinds,
                Some(self.closed),
                Message::KindChanged,
                sending,
            ))
            .push(
                text(t!("w11-poll-type-help"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        if self.phase == Phase::Failed {
            body = body.push(error_text(t!("w11-poll-create-failed")));
        }

        let submit = if self.edit_of.is_some() {
            t!("w11-poll-save")
        } else {
            t!("w11-poll-create")
        };
        let actions = row![
            Space::new().width(Length::Fill),
            button::secondary(&t!("w11-poll-cancel"), Some(Message::Cancel)),
            button::primary(&submit, (!sending).then_some(Message::Send)),
        ]
        .spacing(tokens.space.x2);

        body.push(actions).into()
    }

    /// Sends the poll, unless one is being sent or the dialog is done. A poll needs a question
    /// and answers with text: without them, the form asks for them.
    fn send(&mut self) {
        if matches!(self.phase, Phase::Sending(_) | Phase::Done) {
            return;
        }
        let Some(room) = self.room.clone() else {
            return;
        };
        let question = self.question.trim().to_owned();
        let answers: Vec<String> = self
            .options
            .iter()
            .map(|answer| answer.trim().to_owned())
            .collect();
        if question.is_empty()
            || answers.len() < MIN_ANSWERS
            || answers.iter().any(String::is_empty)
        {
            self.invalid = true;
            return;
        }
        let request = RequestId::next();
        let kind = self.kind();
        let command = match &self.edit_of {
            Some(event) => TimelineCmd::EditPoll {
                request,
                room,
                thread: self.thread.clone(),
                poll: EventKey::Remote(event.clone()),
                question,
                answers,
                kind,
                max_selections: 1,
            },
            None => TimelineCmd::SendPoll {
                request,
                room,
                thread: self.thread.clone(),
                question,
                answers,
                kind,
                max_selections: 1,
            },
        };
        self.outbox.push(Command::Timeline(command));
        self.phase = Phase::Sending(request);
        self.invalid = false;
    }

    /// The kind of the poll the form describes.
    fn kind(&self) -> PollKind {
        if self.closed {
            PollKind::Undisclosed
        } else {
            PollKind::Disclosed
        }
    }

    /// Clears the dialog for the next opening. Queued commands are kept.
    fn reset(&mut self) {
        self.room = None;
        self.thread = None;
        self.edit_of = None;
        self.question.clear();
        self.options = vec![String::new(); MIN_ANSWERS];
        self.closed = false;
        self.invalid = false;
        self.phase = Phase::Editing;
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::PollAnswer;
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:example.org")
    }

    fn open() -> State {
        let mut state = State::default();
        state.open(room(), None);
        state
    }

    /// The thread of the send command of the outbox.
    fn thread_of(state: &mut State) -> Option<EventId> {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::SendPoll { thread, .. }) => thread.clone(),
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn thread_poll_dialog_sends_thread() {
        let mut state = State::default();
        state.open(room(), Some(EventId::from("$root")));
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        state.update(Message::Send);
        assert_eq!(thread_of(&mut state), Some(EventId::from("$root")));
    }

    #[test]
    fn main_poll_sends_no_thread() {
        let mut state = open();
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        state.update(Message::Send);
        assert_eq!(thread_of(&mut state), None);
    }

    fn fill(state: &mut State, question: &str, answers: &[&str]) {
        state.update(Message::QuestionChanged(question.to_owned()));
        for (index, answer) in answers.iter().enumerate() {
            if index >= state.options.len() {
                state.update(Message::AddOption);
            }
            state.update(Message::OptionChanged(index, (*answer).to_owned()));
        }
    }

    /// The send command of the outbox: its request, question, answers and kind.
    fn send_of(state: &mut State) -> (RequestId, String, Vec<String>, PollKind) {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::SendPoll {
                request,
                question,
                answers,
                kind,
                max_selections,
                ..
            }) => {
                assert_eq!(*max_selections, 1);
                (*request, question.clone(), answers.clone(), *kind)
            }
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn opens_with_two_blank_answers_and_an_open_poll() {
        let state = open();
        assert_eq!(state.options.len(), MIN_ANSWERS);
        assert_eq!(state.kind(), PollKind::Disclosed);
    }

    #[test]
    fn blank_question_or_answer_is_refused() {
        let mut state = open();
        fill(&mut state, "  ", &["a", "b"]);
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());
        assert!(state.invalid);

        fill(&mut state, "Lunch?", &["a", "   "]);
        assert!(!state.invalid, "an edit clears the error");
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());
        assert!(state.invalid);
    }

    #[test]
    fn send_queues_the_trimmed_poll() {
        let mut state = open();
        fill(&mut state, "  Lunch?  ", &[" pizza ", "sushi"]);
        state.update(Message::Send);
        let (_, question, answers, kind) = send_of(&mut state);
        assert_eq!(question, "Lunch?");
        assert_eq!(answers, vec!["pizza".to_owned(), "sushi".to_owned()]);
        assert_eq!(kind, PollKind::Disclosed);
    }

    #[test]
    fn closed_poll_sends_an_undisclosed_kind() {
        let mut state = open();
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        state.update(Message::KindChanged(true));
        state.update(Message::Send);
        let (_, _, _, kind) = send_of(&mut state);
        assert_eq!(kind, PollKind::Undisclosed);
    }

    #[test]
    fn answers_stay_between_two_and_twenty() {
        let mut state = open();
        state.update(Message::RemoveOption(0));
        assert_eq!(state.options.len(), MIN_ANSWERS);
        for _ in 0..MAX_ANSWERS {
            state.update(Message::AddOption);
        }
        assert_eq!(state.options.len(), MAX_ANSWERS);
        state.update(Message::RemoveOption(0));
        assert_eq!(state.options.len(), MAX_ANSWERS - 1);
    }

    #[test]
    fn queued_closes_the_dialog() {
        let mut state = open();
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        state.update(Message::Send);
        let (request, _, _, _) = send_of(&mut state);
        state.on_event(&Event::Timeline(TimelineEvt::Queued {
            request,
            room: room(),
        }));
        assert!(state.is_done());
    }

    #[test]
    fn error_keeps_the_form_for_a_retry() {
        let mut state = open();
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        state.update(Message::Send);
        let (request, _, _, _) = send_of(&mut state);
        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(!state.is_done());
        assert_eq!(state.phase, Phase::Failed);
        assert_eq!(state.question, "Lunch?");
        state.update(Message::Send);
        let (_, question, _, _) = send_of(&mut state);
        assert_eq!(question, "Lunch?");
    }

    #[test]
    fn a_second_send_while_sending_is_ignored() {
        let mut state = open();
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        state.update(Message::Send);
        state.update(Message::Send);
        assert_eq!(state.take_outbox().len(), 1);
    }

    /// Fails a send of the form `state` holds, leaving it in the failed phase.
    fn fail_send(state: &mut State) {
        state.update(Message::Send);
        let (request, _, _, _) = send_of(state);
        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.phase, Phase::Failed);
    }

    #[test]
    fn editing_the_question_after_a_failure_returns_to_editing() {
        let mut state = open();
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        fail_send(&mut state);
        state.update(Message::QuestionChanged("Dinner?".to_owned()));
        assert_eq!(state.phase, Phase::Editing);
        state.update(Message::Send);
        let (_, question, _, _) = send_of(&mut state);
        assert_eq!(question, "Dinner?");
    }

    #[test]
    fn editing_an_answer_after_a_failure_returns_to_editing() {
        let mut state = open();
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        fail_send(&mut state);
        state.update(Message::OptionChanged(0, "ramen".to_owned()));
        assert_eq!(state.phase, Phase::Editing);
        assert!(!state.invalid);
    }

    #[test]
    fn editing_while_sending_keeps_the_send_in_flight() {
        let mut state = open();
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        state.update(Message::Send);
        state.update(Message::QuestionChanged("Dinner?".to_owned()));
        assert!(matches!(state.phase, Phase::Sending(_)));
    }

    fn edit_message() -> MessageRef {
        MessageRef {
            room: room(),
            event: EventId::from("$poll"),
            thread: None,
        }
    }

    /// A poll of the given answers and kind, with no vote.
    fn poll_of(answers: &[&str], kind: PollKind) -> Poll {
        Poll {
            question: "Lunch?".to_owned(),
            kind,
            max_selections: 1,
            answers: answers
                .iter()
                .map(|text| PollAnswer {
                    id: (*text).to_owned(),
                    text: (*text).to_owned(),
                    votes: 0,
                })
                .collect(),
            total_votes: 0,
            own_votes: Vec::new(),
            ended: false,
            edited: false,
        }
    }

    #[test]
    fn edit_opens_prefilled_with_the_poll() {
        let mut state = State::default();
        let poll = poll_of(&["pizza", "sushi", "ramen"], PollKind::Undisclosed);
        state.open_edit(&edit_message(), &poll);
        assert_eq!(state.question, "Lunch?");
        assert_eq!(
            state.options,
            vec!["pizza".to_owned(), "sushi".to_owned(), "ramen".to_owned()]
        );
        assert!(state.closed);
        assert_eq!(state.edit_of, Some(EventId::from("$poll")));
    }

    #[test]
    fn edit_send_queues_edit_poll_for_the_poll() {
        let mut state = State::default();
        let poll = poll_of(&["pizza", "sushi"], PollKind::Disclosed);
        state.open_edit(&edit_message(), &poll);
        state.update(Message::QuestionChanged("Dinner?".to_owned()));
        state.update(Message::Send);
        let commands = state.take_outbox();
        match &commands[..] {
            [
                Command::Timeline(TimelineCmd::EditPoll {
                    poll,
                    question,
                    answers,
                    kind,
                    thread,
                    ..
                }),
            ] => {
                assert_eq!(poll, &EventKey::Remote(EventId::from("$poll")));
                assert_eq!(question, "Dinner?");
                assert_eq!(answers, &vec!["pizza".to_owned(), "sushi".to_owned()]);
                assert_eq!(*kind, PollKind::Disclosed);
                assert_eq!(thread, &None);
            }
            other => panic!("unexpected commands {other:?}"),
        }
    }

    #[test]
    fn done_closes_the_edit_dialog() {
        let mut state = State::default();
        let poll = poll_of(&["pizza", "sushi"], PollKind::Disclosed);
        state.open_edit(&edit_message(), &poll);
        state.update(Message::Send);
        let (request, _, _, _) = send_of_edit(&mut state);
        state.on_event(&Event::Timeline(TimelineEvt::Done { request }));
        assert!(state.is_done());
    }

    #[test]
    fn opening_a_new_poll_after_an_edit_sends_a_new_poll() {
        let mut state = State::default();
        let poll = poll_of(&["pizza", "sushi"], PollKind::Disclosed);
        state.open_edit(&edit_message(), &poll);
        state.open(room(), None);
        assert_eq!(state.edit_of, None);
        fill(&mut state, "Lunch?", &["pizza", "sushi"]);
        state.update(Message::Send);
        let _ = send_of(&mut state);
    }

    /// The request, question, answers and kind of the edit command of the outbox.
    fn send_of_edit(state: &mut State) -> (RequestId, String, Vec<String>, PollKind) {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::EditPoll {
                request,
                question,
                answers,
                kind,
                ..
            }) => (*request, question.clone(), answers.clone(), *kind),
            other => panic!("unexpected command {other:?}"),
        }
    }
}
