//! Gallery page of the message dialogs (W11, tasks F15b and F33b): the forward, view source,
//! report, create poll and end poll dialogs. The page keeps the dialogs state: its messages are
//! applied to it, and the commands it queues are answered by a fake core, as the app would
//! answer them. Fixtures are plain `lattice_core::api` data; no network. The dark look is the
//! gallery's `--dark` flag.

use iced::Element;
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, RoomId};
use ui::screens::message_dialogs::create_poll::Message as CreatePollMessage;
use ui::screens::message_dialogs::end_poll::Message as EndPollMessage;
use ui::screens::message_dialogs::forward::Message as ForwardMessage;
use ui::screens::message_dialogs::report::Message as ReportMessage;
use ui::screens::message_dialogs::{Message, State};

use crate::fixtures::screens::message_dialogs as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `forward` (the rooms to forward to), `forward_sent_failed` (one copy
/// sent, one refused), `source` (the JSON of the message), `source_decrypted` (an encrypted
/// message: its stored JSON and the decrypted one), `source_loading` (no answer yet),
/// `source_unavailable` (the core has no JSON for the event), `report` (the empty form),
/// `report_error` (a reason typed, and the core refuses the report), `report_room` (the room
/// report form, with its leave checkbox), `report_user` (the user report form, with its ignore
/// checkbox), `report_user_unsupported` (a user report the core refuses because the server does
/// not support it), `create_poll` (the empty
/// form), `create_poll_filled` (a question and three answers typed), `create_poll_error` (the
/// same form, and the core refuses the poll), `create_poll_invalid` (the empty form, sent with
/// nothing typed), `end_poll` (the confirmation to end a poll) and `end_poll_error` (the same
/// confirmation, confirmed, and the core refuses to end the poll) and `help` (the command help
/// dialog, listing the slash commands).
pub fn page() -> Page {
    Page {
        name: "message_dialogs",
        fixtures: &[
            "forward",
            "forward_sent_failed",
            "source",
            "source_decrypted",
            "source_loading",
            "source_unavailable",
            "report",
            "report_error",
            "report_room",
            "report_user",
            "report_user_unsupported",
            "create_poll",
            "create_poll_filled",
            "create_poll_error",
            "create_poll_invalid",
            "end_poll",
            "end_poll_error",
            "help",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    let mut log = Vec::new();
    match fixture {
        "forward" => state.open_forward(fixtures::message(), &fixtures::rooms()),
        "forward_sent_failed" => {
            state.open_forward(fixtures::message(), &fixtures::rooms());
            send_copy(&mut state, fixtures::DESIGN);
            settle(&mut state, answer_ok);
            send_copy(&mut state, fixtures::DEV);
            log = settle(&mut state, answer_refused);
        }
        "source" => {
            state.open_source(fixtures::message());
            log = settle(&mut state, answer_ok);
        }
        "source_decrypted" => {
            state.open_source(fixtures::message());
            log = settle(&mut state, answer_decrypted);
        }
        "source_loading" => state.open_source(fixtures::message()),
        "source_unavailable" => {
            state.open_source(fixtures::message());
            log = settle(&mut state, answer_no_json);
        }
        "report" => state.open_report(fixtures::message(), fixtures::sender()),
        "report_error" => {
            state.open_report(fixtures::message(), fixtures::sender());
            state.update(Message::Report(ReportMessage::ReasonChanged(
                "Spam about crypto".to_owned(),
            )));
            state.update(Message::Report(ReportMessage::Send));
            log = settle(&mut state, answer_refused);
        }
        "report_room" => state.open_report_room(RoomId::from(fixtures::MESSAGE_ROOM)),
        "report_user" => state.open_report_user(fixtures::sender()),
        "report_user_unsupported" => {
            state.open_report_user(fixtures::sender());
            state.update(Message::Report(ReportMessage::ReasonChanged(
                "Spam about crypto".to_owned(),
            )));
            state.update(Message::Report(ReportMessage::Send));
            log = settle(&mut state, answer_unsupported);
        }
        "create_poll" => state.open_create_poll(RoomId::from(fixtures::MESSAGE_ROOM), None),
        "create_poll_filled" => {
            state.open_create_poll(RoomId::from(fixtures::MESSAGE_ROOM), None);
            fill_poll(&mut state);
        }
        "create_poll_error" => {
            state.open_create_poll(RoomId::from(fixtures::MESSAGE_ROOM), None);
            fill_poll(&mut state);
            state.update(Message::CreatePoll(CreatePollMessage::Send));
            log = settle(&mut state, answer_refused);
        }
        "create_poll_invalid" => {
            state.open_create_poll(RoomId::from(fixtures::MESSAGE_ROOM), None);
            state.update(Message::CreatePoll(CreatePollMessage::Send));
        }
        "end_poll" => state.open_end_poll(fixtures::poll()),
        "end_poll_error" => {
            state.open_end_poll(fixtures::poll());
            state.update(Message::EndPoll(EndPollMessage::Confirm));
            log = settle(&mut state, answer_refused);
        }
        "help" => state.open_help(),
        _ => {}
    }
    Box::new(MessageDialogsPage { state, log })
}

/// Types the question and three answers of the poll form, as the user does.
fn fill_poll(state: &mut State) {
    state.update(Message::CreatePoll(CreatePollMessage::QuestionChanged(
        "Where do we eat?".to_owned(),
    )));
    for (index, answer) in ["Pizza", "Sushi", "Ramen"].into_iter().enumerate() {
        if index == 2 {
            state.update(Message::CreatePoll(CreatePollMessage::AddOption));
        }
        state.update(Message::CreatePoll(CreatePollMessage::OptionChanged(
            index,
            answer.to_owned(),
        )));
    }
}

/// Queues the copy of the message to the room `to`, as the forward dialog's send button does.
fn send_copy(state: &mut State, to: &str) {
    state.update(Message::Forward(ForwardMessage::Send(RoomId::from(to))));
}

/// Answers the commands the dialogs queued with `answer`, and returns their log.
pub(super) fn settle(state: &mut State, answer: fn(&Command) -> Option<Event>) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Some(event) = answer(&command) {
            state.on_event(&event);
        }
    }
    log
}

/// The core's answers when everything works: the copy is sent, the report received, and the
/// JSON of the message given.
pub(super) fn answer_ok(command: &Command) -> Option<Event> {
    match command {
        Command::Timeline(TimelineCmd::Forward { request, to, .. }) => {
            Some(Event::Timeline(TimelineEvt::Forwarded {
                request: *request,
                to: to.clone(),
            }))
        }
        Command::Timeline(TimelineCmd::Report { request, .. }) => {
            Some(Event::Timeline(TimelineEvt::Reported { request: *request }))
        }
        Command::Timeline(TimelineCmd::GetEventSource { request, .. }) => {
            Some(Event::Timeline(TimelineEvt::EventSource {
                request: *request,
                json: Some(fixtures::source_json()),
                decrypted: None,
            }))
        }
        Command::Timeline(
            TimelineCmd::SendPoll { request, room, .. }
            | TimelineCmd::SendLocation { request, room, .. },
        ) => Some(Event::Timeline(TimelineEvt::Queued {
            request: *request,
            room: room.clone(),
        })),
        Command::Timeline(TimelineCmd::EndPoll { request, .. }) => {
            Some(Event::Timeline(TimelineEvt::Done { request: *request }))
        }
        Command::Rooms(
            RoomsCmd::ReportRoom { request, .. } | RoomsCmd::ReportUser { request, .. },
        ) => Some(Event::Rooms(RoomsEvt::ActionDone { request: *request })),
        _ => None,
    }
}

/// The core's answers when the server does not support reporting users: the report of a user
/// is refused as not found, the other commands are answered as when everything works.
fn answer_unsupported(command: &Command) -> Option<Event> {
    match command {
        Command::Rooms(RoomsCmd::ReportUser { request, .. }) => Some(Event::Error {
            area: Area::Rooms,
            request: Some(*request),
            kind: ErrorKind::NotFound,
        }),
        _ => answer_ok(command),
    }
}

/// The core's answers when the event has no JSON (a local echo, or one that left the timeline).
fn answer_no_json(command: &Command) -> Option<Event> {
    match command {
        Command::Timeline(TimelineCmd::GetEventSource { request, .. }) => {
            Some(Event::Timeline(TimelineEvt::EventSource {
                request: *request,
                json: None,
                decrypted: None,
            }))
        }
        _ => answer_ok(command),
    }
}

/// The core's answers for an encrypted event: the stored JSON, and the decrypted one.
fn answer_decrypted(command: &Command) -> Option<Event> {
    match command {
        Command::Timeline(TimelineCmd::GetEventSource { request, .. }) => {
            Some(Event::Timeline(TimelineEvt::EventSource {
                request: *request,
                json: Some(fixtures::encrypted_json()),
                decrypted: Some(fixtures::source_json()),
            }))
        }
        _ => answer_ok(command),
    }
}

/// The core's answers when it refuses: a network error for each request.
pub(super) fn answer_refused(command: &Command) -> Option<Event> {
    let request = match command {
        Command::Timeline(
            TimelineCmd::Forward { request, .. }
            | TimelineCmd::Report { request, .. }
            | TimelineCmd::GetEventSource { request, .. }
            | TimelineCmd::SendPoll { request, .. }
            | TimelineCmd::SendLocation { request, .. }
            | TimelineCmd::EndPoll { request, .. },
        ) => *request,
        Command::Rooms(
            RoomsCmd::ReportRoom { request, .. } | RoomsCmd::ReportUser { request, .. },
        ) => *request,
        _ => return None,
    };
    Some(Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    })
}

/// The page: the dialogs, their messages wrapped as [`PageMsg`], and the log of their commands.
struct MessageDialogsPage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for MessageDialogsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a dialog message, then answers the commands it queued (as the core would) and
    /// logs them.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        let log = settle(&mut self.state, answer_ok);
        self.log.extend(log);
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn forward_fixture_lists_the_rooms() {
        let out = dump("forward");
        for wanted in ["Team Lattice", "Design review", "Dev", "Weekend plans"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Sent"), "{out}");
    }

    #[test]
    fn forward_sent_failed_shows_both_outcomes() {
        let out = dump("forward_sent_failed");
        assert!(out.contains("Sent"), "{out}");
        assert!(out.contains("Failed to send"), "{out}");
    }

    #[test]
    fn source_fixture_shows_the_json() {
        let out = dump("source");
        assert!(out.contains("Room ID: !team:example.org"), "{out}");
        assert!(out.contains("Lunch at the usual place?"), "{out}");
    }

    #[test]
    fn source_decrypted_fixture_shows_both_sections() {
        let out = dump("source_decrypted");
        assert!(out.contains("Original event source"), "{out}");
        assert!(out.contains("Decrypted event source"), "{out}");
        assert!(out.contains("m.megolm.v1.aes-sha2"), "{out}");
        assert!(out.contains("Lunch at the usual place?"), "{out}");
    }

    #[test]
    fn source_loading_fixture_waits() {
        let out = dump("source_loading");
        assert!(out.contains("Loading source"), "{out}");
    }

    #[test]
    fn source_unavailable_fixture_says_so() {
        let out = dump("source_unavailable");
        assert!(out.contains("Source unavailable"), "{out}");
    }

    #[test]
    fn report_fixture_asks_for_a_reason() {
        let out = dump("report");
        for wanted in ["Report", "Reason", "Ignore user", "Send report"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Failed to send the report"), "{out}");
    }

    #[test]
    fn report_error_fixture_keeps_the_form_with_an_error() {
        let out = dump("report_error");
        assert!(out.contains("Failed to send the report"), "{out}");
        assert!(out.contains("Spam about crypto"), "{out}");
    }

    #[test]
    fn create_poll_fixture_asks_for_the_question_and_answers() {
        let out = dump("create_poll");
        for wanted in ["Question", "Answer 1", "Poll type", "Create poll"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("could not be created"), "{out}");
    }

    #[test]
    fn create_poll_filled_fixture_keeps_the_typed_poll() {
        let out = dump("create_poll_filled");
        for wanted in ["Where do we eat?", "Pizza", "Sushi", "Ramen", "Answer 3"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn create_poll_error_fixture_keeps_the_form_with_an_error() {
        let out = dump("create_poll_error");
        assert!(out.contains("The poll could not be created"), "{out}");
        assert!(out.contains("Where do we eat?"), "{out}");
    }

    #[test]
    fn create_poll_error_queues_the_poll_once() {
        let mut page = build("create_poll_error");
        let log = page.take_log();
        assert_eq!(
            log.iter()
                .filter(|line| line.starts_with("cmd: Timeline(SendPoll"))
                .count(),
            1,
            "{log:?}"
        );
    }

    #[test]
    fn create_poll_invalid_fixture_asks_for_a_question_and_answers() {
        let out = dump("create_poll_invalid");
        for wanted in ["Write a question.", "Write an answer."] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("could not be created"), "{out}");
    }

    #[test]
    fn end_poll_fixture_asks_for_confirmation() {
        let out = dump("end_poll");
        for wanted in ["End poll", "Ending the poll closes it", "Cancel"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("could not be ended"), "{out}");
    }

    #[test]
    fn end_poll_error_fixture_keeps_the_dialog_with_an_error() {
        let out = dump("end_poll_error");
        assert!(out.contains("The poll could not be ended"), "{out}");
        assert!(out.contains("Ending the poll closes it"), "{out}");
    }

    #[test]
    fn end_poll_error_queues_the_end_once() {
        let mut page = build("end_poll_error");
        let log = page.take_log();
        assert_eq!(
            log.iter()
                .filter(|line| line.starts_with("cmd: Timeline(EndPoll"))
                .count(),
            1,
            "{log:?}"
        );
    }

    #[test]
    fn help_fixture_lists_the_commands() {
        let out = dump("help");
        // The title "Command Help" is drawn by the app's modal, not by the body.
        for wanted in ["/myroomnick", "/roomavatar", "/help"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn report_room_fixture_offers_to_leave() {
        // The title "Report room" is drawn by the app's modal, not by the body.
        let out = dump("report_room");
        for wanted in [
            "Report this chat to your account provider",
            "Describe the reason",
            "Leave room",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Ignore user"), "{out}");
    }

    #[test]
    fn report_user_fixture_offers_to_ignore() {
        // The title "Report user" is drawn by the app's modal, not by the body.
        let out = dump("report_user");
        for wanted in ["Report this user to your account provider.", "Ignore user"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Leave room"), "{out}");
        assert!(!out.contains("does not support"), "{out}");
    }

    #[test]
    fn report_user_unsupported_fixture_says_the_server_lacks_it() {
        let out = dump("report_user_unsupported");
        assert!(
            out.contains("Your server does not support reporting users."),
            "{out}"
        );
        assert!(!out.contains("Failed to send the report"), "{out}");
    }

    #[test]
    fn report_error_queues_the_report_once() {
        let mut page = build("report_error");
        let log = page.take_log();
        assert_eq!(
            log.iter()
                .filter(|line| line.starts_with("cmd: Timeline(Report"))
                .count(),
            1,
            "{log:?}"
        );
    }
}
