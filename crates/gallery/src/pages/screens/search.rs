//! Gallery page of the message search (W11, task F16): the search in the open room, in all the
//! rooms, and its states (idle, loading, results, no results, error, indexing). The page keeps the
//! search state: its messages are applied to it, and the commands it queues are answered by a fake
//! core, as the app would answer them (the answers come from the fixtures, filtered by scope and
//! query). Fixtures are plain `core_api` data; no network. The dark look is the gallery's
//! `--dark` flag.

use core_api::search::{
    FilterLookup, FilterMatch, FilterTarget, FilteredPage, IndexState, SearchCmd, SearchEvt,
    SearchHit, SearchScope,
};
use core_api::{Area, Command, ErrorKind, Event, UserId};
use iced::Element;
use ui::screens::search::{FilterKind, Message, State};

use crate::fixtures::screens::search as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The query the fixtures search for: it matches the lunch messages.
const QUERY: &str = "lunch";

/// The page, with fixtures `idle` (the room scope, no query yet), `loading` (the query is on its
/// way), `results_room` (the hits of the open room), `results_all_rooms` (the hits of all the
/// rooms, grouped by room), `no_results` (a query that matches nothing), `error` (the core
/// refuses the search) and `indexing` (the local index is being crawled, with results). The
/// `filters_` ones have the search filters on: suggestions, a name of several people, chips with
/// their results, and what is said when a filter or the index stops the search.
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
            "filters_idle",
            "filters_suggestions",
            "filters_dates",
            "filters_which_person",
            "filters_results",
            "filters_nothing_yet",
            "filters_no_results",
            "filters_bad_date",
            "filters_unknown_person",
            "filters_indexing",
            "filters_index_off",
            "filters_no_index",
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
        filters => {
            state.set_filters(true, Some(&UserId::from("@me:example.org")));
            state.open(Some(fixtures::team()));
            let index = match filters {
                "filters_indexing" => IndexState::Crawling {
                    rooms_done: 3,
                    rooms_total: 8,
                },
                "filters_index_off" | "filters_no_index" => IndexState::Disabled,
                _ => IndexState::Idle,
            };
            let _ = state.on_event(&Event::Search(SearchEvt::IndexStatus(index)));
            match filters {
                "filters_suggestions" => {
                    let _ = state.update(Message::Input("lunch from:a".to_owned()));
                }
                "filters_dates" => {
                    let _ = state.update(Message::StartFilter(FilterKind::Before));
                }
                "filters_which_person" => run_typed(&mut state, "from:ann lunch"),
                "filters_results" => run_typed(
                    &mut state,
                    "lunch from:@alina:example.org after:2026-01-09 before:2026-02-01 in:this",
                ),
                "filters_nothing_yet" => {
                    run_typed(&mut state, "has:image from:me");
                    answer = answer_nothing_yet;
                }
                "filters_no_results" | "filters_indexing" => {
                    run_typed(&mut state, "zebra has:image");
                }
                "filters_bad_date" => run_typed(&mut state, "lunch before:2026-02-30"),
                "filters_unknown_person" => run_typed(&mut state, "from:zoe"),
                "filters_index_off" => {
                    run_typed(&mut state, "from:me lunch");
                    answer = answer_index_off;
                }
                "filters_no_index" => {
                    run_typed(&mut state, "from:me lunch");
                    answer = answer_no_index;
                }
                _ => {}
            }
        }
    }
    let log = settle(&mut state, answer);
    Box::new(SearchPage { state, log })
}

/// Types `query` and runs it, as the user does in the field.
fn search(state: &mut State, query: &str) {
    let _ = state.update(Message::Input(query.to_owned()));
    let _ = state.update(Message::Submit);
}

/// [`search`] by a fast typist: Enter comes before the suggestions.
fn run_typed(state: &mut State, query: &str) {
    let _ = state.update(Message::Input(query.to_owned()));
    let _ = state.take_outbox();
    let _ = state.update(Message::Submit);
}

/// The answer to a filtered search without an index.
fn no_index(command: &Command, available: bool) -> Option<Event> {
    match command {
        Command::Search(SearchCmd::Search { request, .. }) => {
            Some(Event::Search(SearchEvt::NoIndex {
                request: *request,
                available,
            }))
        }
        _ => None,
    }
}

fn answer_index_off(command: &Command) -> Option<Event> {
    no_index(command, true)
}

fn answer_no_index(command: &Command) -> Option<Event> {
    no_index(command, false)
}

/// A filtered page that stopped before it found anything.
fn answer_nothing_yet(command: &Command) -> Option<Event> {
    let Command::Search(SearchCmd::Search { request, .. }) = command else {
        return None;
    };
    Some(Event::Search(SearchEvt::Results {
        request: *request,
        hits: Vec::new(),
        next_page: Some("next".to_owned()),
        filtered: Some(FilteredPage {
            searched_back_to_ms: Some(1_767_960_000_000),
            oldest_ms: Some(1_741_000_000_000),
        }),
    }))
}

/// The people a filter names: two of them are called Ann.
fn people(text: &str) -> Vec<FilterMatch> {
    [
        ("@ann:example.org", "Ann"),
        ("@ann.martin:other.example", "Ann"),
        (
            "@alina:example.org",
            "Alina with a very long display name that has to wrap",
        ),
        ("@bob:example.org", "Bob"),
    ]
    .into_iter()
    .filter(|(_, name)| name.to_lowercase().starts_with(&text.to_lowercase()))
    .map(|(id, name)| FilterMatch {
        target: FilterTarget::Person(UserId::from(id)),
        name: name.to_owned(),
        detail: Some(id.to_owned()),
        exact: name.eq_ignore_ascii_case(text),
    })
    .collect()
}

/// Answers the commands the search queued with `answer`, and returns their log.
fn settle(state: &mut State, answer: fn(&Command) -> Option<Event>) -> Vec<String> {
    let mut log = Vec::new();
    // An answer can queue a command: the search that waited for a name.
    loop {
        let commands = state.take_outbox();
        if commands.is_empty() {
            break;
        }
        for command in commands {
            log.push(format!("cmd: {command:?}"));
            if let Some(event) = answer(&command) {
                let _ = state.on_event(&event);
            }
        }
    }
    log
}

/// The core's answers when everything works: the messages in scope that match the query.
fn answer_ok(command: &Command) -> Option<Event> {
    let Command::Search(command) = command else {
        return None;
    };
    if let SearchCmd::FindFilter {
        request,
        lookup,
        text,
        ..
    } = command
    {
        return Some(Event::Search(SearchEvt::FilterMatches {
            request: *request,
            matches: match lookup {
                FilterLookup::People => people(&text.0),
                FilterLookup::Rooms => Vec::new(),
            },
            more: false,
        }));
    }
    let SearchCmd::Search {
        request,
        query,
        scope,
        filters,
        ..
    } = command
    else {
        return None;
    };
    let sent_by = |hit: &SearchHit| filters.from.is_empty() || filters.from.contains(&hit.sender);
    let mut hits: Vec<SearchHit> = fixtures::messages()
        .into_iter()
        .filter(|hit| in_scope(hit, scope) && matches_query(hit, query) && sent_by(hit))
        .collect();
    // The core gives no message around the hits of a filtered search.
    for hit in hits.iter_mut().filter(|_| !filters.is_empty()) {
        hit.before.clear();
        hit.after.clear();
    }
    Some(Event::Search(SearchEvt::Results {
        request: *request,
        hits,
        next_page: None,
        filtered: (!filters.is_empty()).then_some(FilteredPage {
            searched_back_to_ms: None,
            oldest_ms: Some(1_741_000_000_000),
        }),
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
    // the sender and date of the hits (the hour depends on the time zone) and the context lines.

    #[test]
    fn results_room_fixture_shows_the_open_room_only() {
        let out = dump("results_room");
        assert!(
            out.contains("@alina:example.org · Fri, 9 Jan 2026, "),
            "{out}"
        );
        assert!(
            out.contains("@bob:example.org · Fri, 9 Jan 2026, "),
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
            out.contains("@carol:example.org · Fri, 9 Jan 2026, "),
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
            out.contains("@alina:example.org · Fri, 9 Jan 2026, "),
            "{out}"
        );
    }

    #[test]
    fn filter_fixtures_say_what_happens() {
        for (fixture, expected) in [
            ("filters_idle", "Add filter"),
            ("filters_suggestions", "@ann.martin:other.example"),
            ("filters_dates", "yesterday"),
            ("filters_which_person", "Several people have this name"),
            ("filters_results", "@alina:example.org"),
            ("filters_nothing_yet", "Search further back"),
            ("filters_no_results", "No message on this device matches"),
            ("filters_bad_date", "is not a date"),
            ("filters_unknown_person", "knows nobody called"),
            ("filters_indexing", "still being added"),
            ("filters_index_off", "which is off"),
            ("filters_no_index", "does not have"),
        ] {
            let out = dump(fixture);
            assert!(out.contains(expected), "{fixture}: {out}");
        }
    }
}
