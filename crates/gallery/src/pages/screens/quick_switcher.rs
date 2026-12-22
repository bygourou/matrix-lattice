//! Gallery page of the quick switcher (W6, task 6.3b). The page keeps the dialog state: its
//! messages (typed text, arrows, Enter, clicks) are applied to it, and the commands it queues
//! are answered by a fake core, as the app would answer them. Fixtures are plain
//! `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, UserId};
use ui::screens::dialogs::quick_switcher::{Choice, Message, State};

use crate::fixtures::screens::quick_switcher as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty_query` (default: the switcher just opened, with recently
/// viewed rooms, recent searches and the Search for shortcuts), `rooms` (the query "design":
/// the local room, and no people or public room), `people_and_public` (the query "al": people
/// and public rooms from the fake core), `no_results` (the query "zzz", nothing found),
/// `opening` (a person chosen, her DM not created yet: the row shows a spinner), `error` (the
/// same, but the core refuses the DM) and `long` (more rooms than the switcher shows, with
/// long names).
pub fn page() -> Page {
    Page {
        name: "quick_switcher",
        fixtures: &[
            "empty_query",
            "rooms",
            "people_and_public",
            "no_results",
            "opening",
            "error",
            "long",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    let rooms = match fixture {
        "long" => fixtures::long_rooms(),
        _ => fixtures::rooms(),
    };
    if fixture == "empty_query" {
        state.set_recents(&fixtures::recently_viewed(), &fixtures::recent_searches());
    }
    state.open(&rooms, &[]);
    let query = match fixture {
        "rooms" => "design",
        "people_and_public" | "opening" | "error" => "al",
        "no_results" => "zzz",
        "long" => "part",
        _ => "",
    };
    if !query.is_empty() {
        let _ = state.update(Message::QueryChanged(query.to_owned()));
        // The fixture is already loaded: the commands of the typed query are not logged.
        let _ = settle(&mut state, false);
    }
    let mut log = Vec::new();
    match fixture {
        "opening" => {
            let _ = state.update(Message::Activate(Choice::Person(alina())));
            log = settle(&mut state, false);
        }
        "error" => {
            let _ = state.update(Message::Activate(Choice::Person(alina())));
            log = settle(&mut state, true);
        }
        _ => {}
    }
    Box::new(QuickSwitcherPage { state, log })
}

/// The person chosen by the opening fixtures.
fn alina() -> UserId {
    UserId::from("@alina:example.org")
}

/// Answers the commands the dialog queued the way the core would, and returns their log.
/// With `refuse_dm`, the core answers a DM creation with an error.
fn settle(state: &mut State, refuse_dm: bool) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Some(event) = answer(&command, refuse_dm) {
            state.on_event(&event);
        }
    }
    log
}

/// The core's answer to a command: the people and public rooms whose names match a search
/// term, or an error for a DM when `refuse_dm`. Other commands get no answer here.
fn answer(command: &Command, refuse_dm: bool) -> Option<Event> {
    match command {
        Command::Rooms(RoomsCmd::SearchUsers { request, term, .. }) => {
            Some(Event::Rooms(RoomsEvt::UserSearchResults {
                request: *request,
                users: fixtures::users(term),
            }))
        }
        Command::Rooms(RoomsCmd::SearchDirectory { request, term, .. }) => {
            Some(Event::Rooms(RoomsEvt::DirectoryPage {
                request: *request,
                rooms: fixtures::public_rooms(term),
                next_batch: None,
            }))
        }
        Command::Rooms(RoomsCmd::CreateDm { request, .. }) if refuse_dm => Some(Event::Error {
            area: Area::Rooms,
            request: Some(*request),
            kind: ErrorKind::Network,
        }),
        _ => None,
    }
}

/// The page: the dialog, its messages wrapped as [`PageMsg`], and the log of its commands.
struct QuickSwitcherPage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for QuickSwitcherPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a dialog message, then answers the commands it queued and logs them. The
    /// follow-up task (focus) is not run: the gallery has no runtime.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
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

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// Runs `script` on the default page.
    fn scripted(script: &str) -> String {
        let mut page = build("empty_query");
        harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    #[test]
    fn empty_query_shows_recents_and_search_for() {
        let out = dump("empty_query");
        for wanted in [
            "Recently viewed",
            "Recent searches",
            "Clear",
            "Search for",
            "Public spaces",
            "Public rooms",
            "People",
            "Messages",
            "Alice Martin",
            "Weekend plans",
            "Book club",
            "Team Lattice",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Design review"), "{out}");
    }

    #[test]
    fn rooms_fixture_lists_only_the_matching_rooms() {
        let out = dump("rooms");
        assert!(out.contains("Design review"), "{out}");
        assert!(!out.contains("Weekend plans"), "{out}");
        assert!(!out.contains("Alina Roux"), "{out}");
        // The public room of the same name is already in the local list: no result row for it.
        assert!(!out.contains("Alpine club"), "{out}");
    }

    #[test]
    fn people_and_public_fixture_shows_every_group() {
        let out = dump("people_and_public");
        for wanted in [
            "Rooms",
            "People",
            "Public rooms",
            "Alina Roux",
            "@alan:example.org",
            "Alpine club",
            "#lattice-alumni:example.org",
            "Search for “al”",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Bob Hart"), "{out}");
        // The space of the room list is never suggested as a public room.
        assert!(!out.contains("#design-space"), "{out}");
    }

    #[test]
    fn no_results_fixture_says_so() {
        let out = dump("no_results");
        assert!(out.contains("No results"), "{out}");
        assert!(!out.contains("Alpine club"), "{out}");
        assert!(out.contains("Search for “zzz”"), "{out}");
    }

    #[test]
    fn opening_fixture_waits_for_the_dm() {
        // The spinner is a canvas, which the dump does not show: it is checked on a screenshot.
        let mut page = build("opening");
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.starts_with("cmd: Rooms(CreateDm")),
            "{log:?}"
        );
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Alina Roux"), "{out}");
        assert!(!out.contains("Couldn't open"), "{out}");
    }

    #[test]
    fn error_fixture_says_the_opening_failed() {
        let out = dump("error");
        assert!(
            out.contains("Couldn't open this. Please try again."),
            "{out}"
        );
        // The dialog stays open with the results.
        assert!(out.contains("Alina Roux"), "{out}");
    }

    #[test]
    fn long_fixture_shows_eight_rooms() {
        let out = dump("long");
        assert!(out.contains("part 08"), "{out}");
        assert!(!out.contains("part 09"), "{out}");
        assert!(!out.contains("part 10"), "{out}");
    }

    #[test]
    fn script_typing_filters_the_rooms() {
        let out = scripted("click \"text_input\"\ntype \"design\"\n");
        assert!(out.contains("msg: QueryChanged"), "{out}");
        assert!(out.contains("cmd: Rooms(SearchUsers"), "{out}");
        assert!(out.contains("text_input \"design\""), "{out}");
    }
}
