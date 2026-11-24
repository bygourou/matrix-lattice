//! Gallery page of the message search (W11, task F16): the search in the open room, in all the
//! rooms, and its states (idle, loading, results, no results, error, indexing). The page keeps the
//! search state: its messages are applied to it, and the commands it queues are answered by a fake
//! core, as the app would answer them (the answers come from the fixtures, filtered by scope and
//! query). Fixtures are plain `lattice_core::api` data; no network. The dark look is the gallery's
//! `--dark` flag.

use iced::Element;
use lattice_core::api::search::{IndexState, SearchCmd, SearchEvt, SearchHit, SearchScope};
use lattice_core::api::{Area, Command, ErrorKind, Event};
use ui::screens::search::{Message, State};

use crate::fixtures::screens::search as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The query the fixtures search for: it matches the lunch messages.
const QUERY: &str = "lunch";

/// The page, with fixtures `idle` (the room scope, no query yet), `loading` (the query is on its
/// way), `results_room` (the hits of the open room), `results_all_rooms` (the hits of all the
/// rooms, grouped by room), `no_results` (a query that matches nothing), `error` (the core
/// refuses the search) and `indexing` (the local index is being crawled, with results).
pub fn page() -> Page {
    Page {
        name: "search",
        fixtures: &[
            "idle",
            "loading",
            "results_room",
            "results_all_rooms",
            "no_results",
            "error",
            "indexing",
            "index_off",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.set_rooms(&fixtures::rooms());
    let mut answer: fn(&Command) -> Option<Event> = answer_ok;
    match fixture {
        "idle" => state.open(Some(fixtures::team())),
        "loading" => {
            state.open(Some(fixtures::team()));
            search(&mut state, QUERY);
            answer = answer_none;
        }
        "results_room" => {
            state.open(Some(fixtures::team()));
            search(&mut state, QUERY);
        }
        "results_all_rooms" => {
            state.open(None);
            search(&mut state, QUERY);
        }
        "no_results" => {
            state.open(Some(fixtures::team()));
            search(&mut state, "zebra");
        }
        "error" => {
            state.open(Some(fixtures::team()));
            search(&mut state, QUERY);
            answer = answer_refused;
        }
        "indexing" => {
            state.open(Some(fixtures::team()));
            let _ = state.on_event(&Event::Search(SearchEvt::IndexStatus(
                IndexState::Crawling {
                    rooms_done: 3,
                    rooms_total: 8,
                },
            )));
            search(&mut state, QUERY);
        }
        "index_off" => {
            state.open(Some(fixtures::team()));
            let _ = state.on_event(&Event::Search(SearchEvt::IndexStatus(IndexState::Disabled)));
            search(&mut state, QUERY);
        }
        _ => {}
    }
    let log = settle(&mut state, answer);
    Box::new(SearchPage { state, log })
}

/// Types `query` and runs it, as the user does in the field.
fn search(state: &mut State, query: &str) {
    let _ = state.update(Message::Input(query.to_owned()));
    let _ = state.update(Message::Submit);
}

/// Answers the commands the search queued with `answer`, and returns their log.
fn settle(state: &mut State, answer: fn(&Command) -> Option<Event>) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Some(event) = answer(&command) {
            let _ = state.on_event(&event);
        }
    }
    log
}

/// The core's answers when everything works: the messages in scope that match the query.
fn answer_ok(command: &Command) -> Option<Event> {
    let Command::Search(SearchCmd::Search {
        request,
        query,
        scope,
        ..
    }) = command
    else {
        return None;
    };
    let hits: Vec<SearchHit> = fixtures::messages()
        .into_iter()
        .filter(|hit| in_scope(hit, scope) && matches_query(hit, query))
        .collect();
    Some(Event::Search(SearchEvt::Results {
        request: *request,
        hits,
        next_page: None,
    }))
}

/// Whether a message is in the scope of the search.
fn in_scope(hit: &SearchHit, scope: &SearchScope) -> bool {
    match scope {
        SearchScope::Room(room) => &hit.room == room,
        SearchScope::AllRooms => true,
    }
}

/// Whether the body of a message holds the query, ignoring case.
fn matches_query(hit: &SearchHit, query: &str) -> bool {
    hit.body.to_lowercase().contains(&query.to_lowercase())
}

/// The core's answers while the search is on its way: none.
fn answer_none(_: &Command) -> Option<Event> {
    None
}

/// The core's answers when it refuses: a network error for each search.
fn answer_refused(command: &Command) -> Option<Event> {
    match command {
        Command::Search(SearchCmd::Search { request, .. }) => Some(Event::Error {
            area: Area::Search,
            request: Some(*request),
            kind: ErrorKind::Network,
        }),
        _ => None,
    }
}

/// The page: the search, its messages wrapped as [`PageMsg`], and the log of its commands.
struct SearchPage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for SearchPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a search message, then answers the commands it queued (as the core would) and
    /// logs them.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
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
    fn idle_fixture_waits_for_a_query() {
        let out = dump("idle");
        assert!(out.contains("Type a query and press Enter"), "{out}");
    }

    #[test]
    fn loading_fixture_says_it_searches() {
        let out = dump("loading");
        assert!(out.contains("Searching"), "{out}");
        assert!(!out.contains("@alina:example.org"), "{out}");
    }

    // The bodies of the hits are rich text, which the transcript does not print: the tests read
    // the sender and time lines of the hits and the context lines around them.

    #[test]
    fn results_room_fixture_shows_the_open_room_only() {
        let out = dump("results_room");
        assert!(
            out.contains("@alina:example.org · Fri, 9 Jan 2026, 13:00:00"),
            "{out}"
        );
        assert!(
            out.contains("@bob:example.org · Fri, 9 Jan 2026, 14:00:00"),
            "{out}"
        );
        assert!(out.contains("@bob:example.org: Anyone hungry?"), "{out}");
        assert!(!out.contains("@carol:example.org"), "{out}");
    }

    #[test]
    fn results_all_rooms_fixture_groups_by_room() {
        let out = dump("results_all_rooms");
        assert!(out.contains("Team Lattice"), "{out}");
        assert!(out.contains("Design review"), "{out}");
        assert!(
            out.contains("@carol:example.org · Fri, 9 Jan 2026, 15:00:00"),
            "{out}"
        );
    }

    #[test]
    fn no_results_fixture_says_so() {
        let out = dump("no_results");
        assert!(out.contains("No messages found"), "{out}");
    }

    #[test]
    fn error_fixture_says_the_search_failed() {
        let out = dump("error");
        assert!(out.contains("The search failed"), "{out}");
    }

    #[test]
    fn indexing_fixture_shows_the_crawl() {
        let out = dump("indexing");
        assert!(out.contains("Indexing history: 3 of 8 rooms"), "{out}");
        assert!(
            out.contains("@alina:example.org · Fri, 9 Jan 2026, 13:00:00"),
            "{out}"
        );
    }
}
