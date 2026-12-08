//! Gallery page of the create-a-room dialog (F44a). The page keeps the dialog state: its
//! messages (typed text, the join rule, clicks) are applied to it, and the command it queues
//! is answered by a fake core, as the app would answer it. Fixtures are plain text typed into
//! the dialog; no network.

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::rooms::RoomsCmd;
use lattice_core::api::{Area, Command, ErrorKind, Event};
use ui::screens::dialogs::create_room::{Message, Rule, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (default: the dialog just opened), `filled_private` (a name
/// typed: an invite-only room, encrypted), `public` (a public room with its address), `bad_alias`
/// (a public room whose address has a space and a capital: the field says why), `busy` (Create
/// room pressed, the core has not answered yet) and `error` (the core refuses the creation).
pub fn page() -> Page {
    Page {
        name: "create_room",
        fixtures: &[
            "empty",
            "filled_private",
            "public",
            "bad_alias",
            "busy",
            "error",
        ],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.open();
    let mut log = Vec::new();
    match fixture {
        "filled_private" => fill_private(&mut state),
        "public" => {
            fill_private(&mut state);
            state.update(Message::RuleChanged(Rule::Public));
            state.update(Message::AliasChanged("lattice-team".to_owned()));
        }
        "bad_alias" => {
            fill_private(&mut state);
            state.update(Message::RuleChanged(Rule::Public));
            state.update(Message::AliasChanged("Bad Addr!".to_owned()));
        }
        "busy" => {
            fill_private(&mut state);
            state.update(Message::Create);
            // The core does not answer: the creation stays in flight.
            log = settle(&mut state, false);
        }
        "error" => {
            fill_private(&mut state);
            state.update(Message::Create);
            log = settle(&mut state, true);
        }
        _ => {}
    }
    Box::new(CreateRoomPage { state, log })
}

/// Types a name and a topic into the dialog.
fn fill_private(state: &mut State) {
    state.update(Message::NameChanged("Team Lattice".to_owned()));
    state.update(Message::TopicChanged("Weekly planning".to_owned()));
}

/// Answers the commands the dialog queued the way the core would, and returns their log.
/// With `refuse`, the core answers a creation with an error.
fn settle(state: &mut State, refuse: bool) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Some(event) = answer(&command, refuse) {
            state.on_event(&event);
        }
    }
    log
}

/// The core's answer to a command: an error for a creation when `refuse`. Other commands get
/// no answer here.
fn answer(command: &Command, refuse: bool) -> Option<Event> {
    match command {
        Command::Rooms(RoomsCmd::CreateRoom { request, .. }) if refuse => Some(Event::Error {
            area: Area::Rooms,
            request: Some(*request),
            kind: ErrorKind::Network,
        }),
        _ => None,
    }
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log
/// of its commands.
struct CreateRoomPage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for CreateRoomPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            (!self.state.busy()).then(|| PageMsg::new(Message::Cancel)),
        )
    }

    /// Applies a dialog message, then answers the command it queued and logs it.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        let log = settle(&mut self.state, false);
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

    /// The whole tree: the dialog is deeper than the default cap of printed nodes.
    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    // The labels of the dropdown and the toggle are drawn by iced widgets the dump does not
    // list: these tests check the text fields, the texts and the buttons; the join rules and the
    // toggle are checked in the unit tests of `screens::dialogs::create_room`.
    #[test]
    fn empty_fixture_shows_the_form() {
        let out = dump("empty");
        for wanted in [
            "Create a room",
            "Name",
            "Topic (optional)",
            "Room visibility",
            "Cancel",
            "Create room",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Address"), "{out}");
    }

    #[test]
    fn filled_private_fixture_shows_the_name_and_the_encryption_warning() {
        let out = dump("filled_private");
        assert!(out.contains("Team Lattice"), "{out}");
        assert!(out.contains("You can't disable this later"), "{out}");
        assert!(!out.contains("Creating"), "{out}");
    }

    #[test]
    fn public_fixture_shows_the_address_and_no_encryption() {
        let out = dump("public");
        assert!(out.contains("Address"), "{out}");
        assert!(out.contains("lattice-team"), "{out}");
        assert!(!out.contains("You can't disable this later"), "{out}");
    }

    #[test]
    fn bad_alias_fixture_says_the_address_cannot_be_used() {
        let out = dump("bad_alias");
        assert!(out.contains("Use only lowercase letters"), "{out}");
    }

    #[test]
    fn busy_fixture_shows_the_creation_in_flight() {
        let out = dump("busy");
        assert!(out.contains("Creating…"), "{out}");
        let mut page = build("busy");
        let log = page.take_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].contains("CreateRoom"), "{log:?}");
    }

    #[test]
    fn error_fixture_shows_the_failure_and_keeps_the_form() {
        let out = dump("error");
        assert!(
            out.contains("Could not create the room. Try again."),
            "{out}"
        );
        assert!(out.contains("Create room"), "{out}");
        assert!(!out.contains("Creating…"), "{out}");
    }
}
