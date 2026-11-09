//! Gallery page of the message dialogs (W11, task F15b): the forward, view source and report
//! dialogs of a message. The page keeps the dialogs state: its messages are applied to it, and
//! the commands it queues are answered by a fake core, as the app would answer them. Fixtures
//! are plain `lattice_core::api` data; no network. The dark look is the gallery's `--dark` flag.

use iced::Element;
use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, RoomId};
use ui::screens::message_dialogs::forward::Message as ForwardMessage;
use ui::screens::message_dialogs::report::Message as ReportMessage;
use ui::screens::message_dialogs::{Message, State};

use crate::fixtures::screens::message_dialogs as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `forward` (the rooms to forward to), `forward_sent_failed` (one copy
/// sent, one refused), `source` (the JSON of the message), `source_decrypted` (an encrypted
/// message: its stored JSON and the decrypted one), `source_loading` (no answer yet),
/// `source_unavailable` (the core has no JSON for the event), `report` (the empty form) and
/// `report_error` (a reason typed, and the core refuses the report).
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
        _ => {}
    }
    Box::new(MessageDialogsPage { state, log })
}

/// Queues the copy of the message to the room `to`, as the forward dialog's send button does.
fn send_copy(state: &mut State, to: &str) {
    state.update(Message::Forward(ForwardMessage::Send(RoomId::from(to))));
}

/// Answers the commands the dialogs queued with `answer`, and returns their log.
fn settle(state: &mut State, answer: fn(&Command) -> Option<Event>) -> Vec<String> {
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
fn answer_ok(command: &Command) -> Option<Event> {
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
        _ => None,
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
fn answer_refused(command: &Command) -> Option<Event> {
    let request = match command {
        Command::Timeline(
            TimelineCmd::Forward { request, .. }
            | TimelineCmd::Report { request, .. }
            | TimelineCmd::GetEventSource { request, .. },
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
