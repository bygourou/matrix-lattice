//! Gallery page of the start-chat dialog (F44b). The page keeps the dialog state: its messages
//! (typed text, clicks) are applied to it, and the commands it queues are answered by a fake
//! core, as the app would answer them. The search has no timer here: the pause after a typed
//! query is over at once. Fixtures are plain text typed into the dialog; no network.

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt, UserHit};
use lattice_core::api::{Area, Command, ErrorKind, Event, UserId};
use ui::screens::dialogs::start_dm::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (default: the dialog just opened), `results` (a name typed:
/// its people listed), `typed_mxid` (a Matrix ID typed: its own row), `selected` (a person
/// picked: Go enabled), `busy` (Go pressed, the core has not answered yet) and `error` (the core
/// refuses the direct message).
pub fn page() -> Page {
    Page {
        name: "start_dm",
        fixtures: &[
            "empty",
            "results",
            "typed_mxid",
            "selected",
            "busy",
            "error",
        ],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The person the fixtures pick.
const ANN: &str = "@ann:lattice.test";

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.open();
    let mut log = Vec::new();
    match fixture {
        "results" => log = search(&mut state, "ann"),
        "typed_mxid" => log = search(&mut state, "@dave:lattice.test"),
        "selected" => {
            log = search(&mut state, "ann");
            let _ = state.update(Message::Pick(UserId::from(ANN)));
        }
        "busy" => {
            log = search(&mut state, "ann");
            let _ = state.update(Message::Pick(UserId::from(ANN)));
            let _ = state.update(Message::Go);
            // The core does not answer: the direct message stays in flight.
            log.extend(settle(&mut state, false));
        }
        "error" => {
            log = search(&mut state, "ann");
            let _ = state.update(Message::Pick(UserId::from(ANN)));
            let _ = state.update(Message::Go);
            log.extend(settle(&mut state, true));
        }
        _ => {}
    }
    Box::new(StartDmPage { state, log })
}

/// Types `query` into the dialog, and answers the search it queues as the core would.
fn search(state: &mut State, query: &str) -> Vec<String> {
    let _ = state.update(Message::QueryChanged(query.to_owned()));
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    settle(state, false)
}

/// Answers the commands the dialog queued the way the core would, and returns their log.
/// With `refuse`, the core answers a direct message with an error.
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

/// The core's answer to a command: the people of the directory for a search, and an error for a
/// direct message when `refuse`. Other commands get no answer here.
fn answer(command: &Command, refuse: bool) -> Option<Event> {
    match command {
        Command::Rooms(RoomsCmd::SearchUsers { request, term, .. }) => {
            Some(Event::Rooms(RoomsEvt::UserSearchResults {
                request: *request,
                users: directory(term),
            }))
        }
        Command::Rooms(RoomsCmd::CreateDm { request, .. }) if refuse => Some(Event::Error {
            area: Area::Rooms,
            request: Some(*request),
            kind: ErrorKind::Network,
        }),
        _ => None,
    }
}

/// The people the directory knows for `term`. A Matrix ID typed is not in it: it is its own row.
fn directory(term: &str) -> Vec<UserHit> {
    if term.starts_with('@') {
        return Vec::new();
    }
    vec![
        UserHit {
            id: UserId::from(ANN),
            display_name: Some("Ann Lee".to_owned()),
            avatar: None,
        },
        UserHit {
            id: UserId::from("@bob:lattice.test"),
            display_name: Some("Bob Martin".to_owned()),
            avatar: None,
        },
        UserHit {
            id: UserId::from("@carol:lattice.test"),
            display_name: None,
            avatar: None,
        },
    ]
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log
/// of its commands.
struct StartDmPage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for StartDmPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            (!self.state.busy()).then(|| PageMsg::new(Message::Cancel)),
        )
    }

    /// Applies a dialog message, then answers the commands it queued and logs them. A typed
    /// query gets its search at once, as the pause would have run out.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let typed = matches!(message, Message::QueryChanged(_));
        let _ = self.state.update(message.clone());
        if typed {
            let generation = self.state.generation();
            let _ = self.state.update(Message::SearchDue(generation));
        }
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

    /// The whole tree of the page.
    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn empty_fixture_shows_the_search_and_no_people() {
        let out = dump("empty");
        for wanted in ["Start chat", "Search for people", "Cancel", "Go"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Ann Lee"), "{out}");
        assert!(!out.contains("No results"), "{out}");
    }

    #[test]
    fn results_fixture_lists_the_people_found() {
        let out = dump("results");
        assert!(out.contains("Ann Lee"), "{out}");
        assert!(out.contains("Bob Martin"), "{out}");
        assert!(out.contains("@carol:lattice.test"), "{out}");
        let mut page = build("results");
        let log = page.take_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].contains("SearchUsers"), "{log:?}");
    }

    #[test]
    fn typed_mxid_fixture_shows_the_id_as_a_row() {
        let out = dump("typed_mxid");
        assert!(out.contains("@dave:lattice.test"), "{out}");
        assert!(!out.contains("Ann Lee"), "{out}");
    }

    #[test]
    fn busy_fixture_shows_the_direct_message_in_flight() {
        let out = dump("busy");
        assert!(out.contains("Opening…"), "{out}");
        let mut page = build("busy");
        let log = page.take_log();
        assert!(log.iter().any(|line| line.contains("CreateDm")), "{log:?}");
    }

    #[test]
    fn error_fixture_shows_the_failure_and_keeps_the_dialog() {
        let out = dump("error");
        assert!(
            out.contains("Could not start the chat. Try again."),
            "{out}"
        );
        assert!(out.contains("Ann Lee"), "{out}");
        assert!(!out.contains("Opening…"), "{out}");
    }
}
