//! Tests of the search with filters: what is typed and picked, and what is asked from the core.

use core_api::ErrorKind;
use core_api::search::{
    FilterLookup, FilterMatch, FilterTarget, HasKind, HitSource, MAX_FILTER_MATCHES,
};

use super::filters::{Chip, Problem};
use super::*;

const ME: &str = "@me:example.org";

fn room() -> RoomId {
    RoomId::from("!room:example.org")
}

/// The search open in a room, with the filters on.
fn open() -> State {
    let mut state = State::default();
    state.set_filters(true, Some(&UserId::from(ME)));
    state.open(Some(room()));
    let _ = state.take_outbox();
    state
}

fn input(state: &mut State, text: &str) {
    let _ = state.update(Message::Input(text.to_owned()));
}

fn enter(state: &mut State) {
    let _ = state.update(Message::Submit);
}

/// Types `text` and presses Enter, without waiting for suggestions.
fn search(state: &mut State, text: &str) {
    input(state, text);
    let _ = state.take_outbox();
    enter(state);
}

fn commands(state: &mut State) -> Vec<SearchCmd> {
    let only_search = |command| match command {
        Command::Search(command) => command,
        other => panic!("not for the search: {other:?}"),
    };
    state.take_outbox().into_iter().map(only_search).collect()
}

/// The only command sent, a search.
fn sent(state: &mut State) -> (RequestId, String, SearchScope, SearchFilters) {
    match commands(state).as_slice() {
        [
            SearchCmd::Search {
                request,
                query,
                scope,
                filters,
                ..
            },
        ] => (*request, query.clone(), scope.clone(), filters.clone()),
        other => panic!("one search expected: {other:?}"),
    }
}

/// The only command sent, a lookup.
fn asked(state: &mut State) -> (RequestId, FilterLookup, String, SearchScope) {
    match commands(state).as_slice() {
        [
            SearchCmd::FindFilter {
                request,
                lookup,
                text,
                scope,
            },
        ] => (*request, *lookup, text.0.clone(), scope.clone()),
        other => panic!("one lookup expected: {other:?}"),
    }
}

fn person(id: &str, name: &str, exact: bool) -> FilterMatch {
    FilterMatch {
        target: FilterTarget::Person(UserId::from(id)),
        name: name.to_owned(),
        detail: Some(id.to_owned()),
        exact,
    }
}

fn answer(state: &mut State, request: RequestId, matches: Vec<FilterMatch>) {
    let more = matches.len() > MAX_FILTER_MATCHES;
    let _ = state.on_event(&Event::Search(SearchEvt::FilterMatches {
        request,
        matches,
        more,
    }));
}

fn hit(event: &str) -> SearchHit {
    SearchHit {
        room: room(),
        event: EventId::from(event),
        sender: UserId::from(ME),
        sender_name: None,
        ts_ms: 0,
        body: "hello".to_owned(),
        score: None,
        source: HitSource::Local,
        before: Vec::new(),
        after: Vec::new(),
    }
}

fn results(state: &mut State, request: RequestId, hits: &[&str], next: bool, page: FilteredPage) {
    let _ = state.on_event(&Event::Search(SearchEvt::Results {
        request,
        hits: hits.iter().map(|event| hit(event)).collect(),
        next_page: next.then(|| "next".to_owned()),
        filtered: Some(page),
    }));
}

fn problem(state: &State) -> Option<&Problem> {
    state.filters.problem()
}

#[test]
fn with_the_feature_off_operators_are_plain_words() {
    let mut state = State::default();
    state.open(Some(room()));
    let _ = state.take_outbox();
    let text = "from:me has:image before:nonsense";
    input(&mut state, text);
    assert!(state.filters.menu().is_none());
    enter(&mut state);
    let (_, query, _, filters) = sent(&mut state);
    assert_eq!(query, text);
    assert!(filters.is_empty());
}

#[test]
fn typed_filters_become_chips_and_leave_the_words() {
    let mut state = open();
    search(&mut state, "big from:me lunch has:image has:Link");
    let (_, query, scope, filters) = sent(&mut state);
    assert_eq!(query, "big lunch");
    assert_eq!(scope, SearchScope::Room(room()));
    assert_eq!(filters.from, [UserId::from(ME)]);
    assert_eq!(filters.has, [HasKind::Image, HasKind::Link]);
    assert_eq!(state.query.trim(), "big lunch");
    assert_eq!(state.filters.chips().len(), 3);

    // A query without a filter in it stays an ordinary one.
    let mut state = open();
    search(&mut state, "lunch");
    assert!(sent(&mut state).3.is_empty());
}

#[test]
fn filters_alone_are_a_search() {
    let mut state = open();
    search(&mut state, "from:@ann:example.org");
    let (_, query, _, filters) = sent(&mut state);
    assert_eq!(query, "");
    assert_eq!(filters.from, [UserId::from("@ann:example.org")]);
}

#[test]
fn a_space_turns_a_whole_filter_into_a_chip_without_searching() {
    let mut state = open();
    input(&mut state, "lunch has:image ");
    assert_eq!(state.query, "lunch ");
    assert_eq!(state.filters.chips(), [Chip::Has(HasKind::Image)]);
    assert!(commands(&mut state).is_empty());
    // Not a value yet: the text stays, nothing is said before Enter.
    input(&mut state, "lunch has:im ");
    assert_eq!(state.query, "lunch has:im ");
    assert_eq!(problem(&state), None);
}

#[test]
fn a_name_is_looked_up_then_searched() {
    let mut state = open();
    search(&mut state, "from:ann lunch");
    let (request, lookup, text, scope) = asked(&mut state);
    assert_eq!(lookup, FilterLookup::People);
    assert_eq!((text.as_str(), scope), ("ann", SearchScope::Room(room())));
    assert_eq!(state.status(), Status::Loading);

    let annie = person("@annie:x", "Annie", false);
    answer(
        &mut state,
        request,
        vec![person("@ann:x", "Ann", true), annie],
    );
    let (_, query, _, filters) = sent(&mut state);
    assert_eq!(query, "lunch");
    assert_eq!(filters.from, [UserId::from("@ann:x")]);
}

#[test]
fn a_name_of_several_people_waits_for_a_choice() {
    let mut state = open();
    search(&mut state, "from:ann lunch");
    let (request, ..) = asked(&mut state);
    let two = vec![person("@a:x", "Ann", true), person("@b:x", "Ann", true)];
    answer(&mut state, request, two);
    assert_eq!(state.status(), Status::Blocked);
    assert!(commands(&mut state).is_empty(), "it guessed");

    let _ = state.update(Message::StepFilter { down: true });
    enter(&mut state);
    let (_, query, _, filters) = sent(&mut state);
    assert_eq!(query, "lunch");
    assert_eq!(filters.from, [UserId::from("@b:x")]);
}

#[test]
fn an_unknown_name_is_said_and_never_searched() {
    let mut state = open();
    search(&mut state, "from:zoe");
    let (request, ..) = asked(&mut state);
    answer(&mut state, request, Vec::new());
    assert_eq!(state.status(), Status::Blocked);
    assert!(matches!(
        problem(&state),
        Some(Problem::Person { here: true, .. })
    ));
    assert!(commands(&mut state).is_empty());

    search(&mut state, "in:nowhere");
    let (request, lookup, ..) = asked(&mut state);
    assert_eq!(lookup, FilterLookup::Rooms);
    answer(&mut state, request, Vec::new());
    assert!(matches!(problem(&state), Some(Problem::Room(_))));

    // Typing again clears it.
    input(&mut state, "in:now");
    assert_eq!(problem(&state), None);
}

#[test]
fn an_answer_that_comes_after_more_typing_is_dropped() {
    let mut state = open();
    search(&mut state, "from:ann");
    let (request, ..) = asked(&mut state);
    input(&mut state, "from:bob");
    let _ = state.take_outbox();
    answer(&mut state, request, vec![person("@ann:x", "Ann", true)]);
    assert!(commands(&mut state).is_empty());
    assert!(state.filters.chips().is_empty());
}

#[test]
fn a_closed_search_does_not_run_when_the_name_comes() {
    let mut state = open();
    search(&mut state, "from:ann");
    let (request, ..) = asked(&mut state);
    state.close();
    answer(&mut state, request, vec![person("@ann:x", "Ann", true)]);
    assert!(commands(&mut state).is_empty());
}

#[test]
fn suggestions_follow_the_typing_and_enter_picks_one() {
    let mut state = open();
    input(&mut state, "lunch from:an");
    let (request, _, text, _) = asked(&mut state);
    assert_eq!(text, "an");
    let both = vec![
        person("@ann:x", "Ann", false),
        person("@dan:x", "Dan", false),
    ];
    answer(&mut state, request, both);
    assert_eq!(state.filters.menu().map(|menu| menu.rows.len()), Some(2));
    let _ = state.update(Message::StepFilter { down: false });
    enter(&mut state);
    let (_, query, _, filters) = sent(&mut state);
    assert_eq!(query, "lunch");
    assert_eq!(filters.from, [UserId::from("@dan:x")]);
    assert!(state.filters.menu().is_none());
}

#[test]
fn enter_keeps_a_whole_id_over_a_longer_suggestion() {
    let mut state = open();
    input(&mut state, "from:@ann:x.org");
    let (request, ..) = asked(&mut state);
    let longer = person("@ann:x.org.uk", "Ann", false);
    answer(&mut state, request, vec![longer]);
    enter(&mut state);
    assert_eq!(sent(&mut state).3.from, [UserId::from("@ann:x.org")]);
}

#[test]
fn a_button_starts_a_filter_and_a_click_ends_it() {
    let mut state = open();
    input(&mut state, "lunch");
    let _ = state.update(Message::StartFilter(FilterKind::Before));
    let _ = state.update(Message::StartFilter(FilterKind::Has));
    assert_eq!(state.query, "lunch has:");
    assert_eq!(state.filters.menu().map(|menu| menu.rows.len()), Some(5));
    let _ = state.update(Message::PickFilter(2));
    let (_, query, _, filters) = sent(&mut state);
    assert_eq!(
        (query.as_str(), filters.has),
        ("lunch", vec![HasKind::Video])
    );
}

#[test]
fn escape_closes_the_suggestions_first() {
    let mut state = open();
    input(&mut state, "has:");
    assert!(state.close_suggestions().is_some());
    assert!(state.close_suggestions().is_none());
}

#[test]
fn rooms_come_from_this_or_a_name() {
    let mut state = open();
    let _ = state.update(Message::SetScope(Scope::AllRooms));
    search(&mut state, "in:this lunch");
    let (request, _, _, filters) = sent(&mut state);
    assert_eq!(filters.rooms, [room()]);
    // One room only: its hits need no group row.
    results(&mut state, request, &["$1"], false, FilteredPage::default());
    assert_eq!(state.run.as_ref().map(Run::many_rooms), Some(false));

    state.open(None);
    let _ = state.take_outbox();
    search(&mut state, "in:this");
    assert_eq!(problem(&state), Some(&Problem::NoOpenRoom));
}

#[test]
fn days_are_local_and_a_second_date_replaces_the_first() {
    let mut state = open();
    search(
        &mut state,
        "after:2026-03-09 before:2026-03-10 before:2026-03-11",
    );
    let filters = sent(&mut state).3;
    let day = |day| {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 3, day)?;
        syntax::day_start_ms(day, &chrono::Local)
    };
    assert_eq!((filters.after_ms, filters.before_ms), (day(9), day(11)));
    assert_eq!(state.filters.chips().len(), 2);
}

#[test]
fn wrong_values_say_what_is_wrong() {
    let cases = [
        ("from: ann", Problem::NoValue(FilterKind::From)),
        ("before:2026-02-30", Problem::Date("2026-02-30".to_owned())),
        ("has:cats", Problem::Has("cats".to_owned())),
        ("after:2026-03-10 before:2026-03-10", Problem::EmptyRange),
    ];
    for (text, expected) in cases {
        let mut state = open();
        search(&mut state, text);
        assert_eq!(problem(&state), Some(&expected), "{text}");
        assert_eq!(state.status(), Status::Blocked, "{text}");
        assert!(commands(&mut state).is_empty(), "{text}");
    }
}

#[test]
fn taking_a_chip_away_searches_again() {
    let mut state = open();
    search(&mut state, "lunch from:me has:image");
    let _ = sent(&mut state);
    let _ = state.update(Message::RemoveFilter(0));
    let (_, query, _, filters) = sent(&mut state);
    assert_eq!(query, "lunch");
    assert!(filters.from.is_empty());
    assert_eq!(filters.has, [HasKind::Image]);
}

#[test]
fn an_empty_page_offers_to_look_further_back() {
    let mut state = open();
    search(&mut state, "has:image");
    let (request, ..) = sent(&mut state);
    let stopped = FilteredPage {
        searched_back_to_ms: Some(1_773_100_800_000),
        oldest_ms: Some(1_700_000_000_000),
    };
    results(&mut state, request, &[], true, stopped);
    assert_eq!(state.status(), Status::NothingYet);

    let _ = state.update(Message::LoadMore);
    assert_eq!(state.status(), Status::Loading);
    let (request, _, _, filters) = sent(&mut state);
    assert_eq!(
        filters.has,
        [HasKind::Image],
        "the next page lost the filter"
    );
    results(&mut state, request, &["$1"], true, FilteredPage::default());
    assert_eq!(state.status(), Status::Results);
    assert_eq!(state.oldest_ms, Some(1_700_000_000_000));

    // The entries moved by one meanwhile: the same message comes back once.
    let _ = state.update(Message::LoadMore);
    let (request, ..) = sent(&mut state);
    results(
        &mut state,
        request,
        &["$1", "$2"],
        false,
        FilteredPage::default(),
    );
    assert_eq!(state.hits.len(), 2);
}

#[test]
fn without_an_index_the_search_says_so_and_runs_once_it_is_on() {
    let index = |state: &mut State, index| {
        let _ = state.on_event(&Event::Search(SearchEvt::IndexStatus(index)));
    };
    let mut state = open();
    index(&mut state, IndexState::Disabled);
    search(&mut state, "from:me");
    let (request, ..) = sent(&mut state);
    let _ = state.on_event(&Event::Search(SearchEvt::NoIndex {
        request,
        available: true,
    }));
    assert_eq!(state.status(), Status::NoIndex { available: true });
    index(&mut state, IndexState::Idle);
    let (request, ..) = sent(&mut state);

    // Nothing found while the old messages come in: it looks again at the end.
    index(
        &mut state,
        IndexState::Crawling {
            rooms_done: 1,
            rooms_total: 2,
        },
    );
    results(&mut state, request, &[], false, FilteredPage::default());
    assert_eq!(state.status(), Status::NoResults);
    index(&mut state, IndexState::Idle);
    let _ = sent(&mut state);
}

#[test]
fn a_failed_lookup_is_said() {
    let mut state = open();
    search(&mut state, "from:ann");
    let (request, ..) = asked(&mut state);
    let _ = state.on_event(&Event::Error {
        area: Area::Search,
        request: Some(request),
        kind: ErrorKind::Auth,
    });
    assert_eq!(problem(&state), Some(&Problem::Lookup));
}

#[test]
fn turning_the_feature_off_leaves_no_filter() {
    let mut state = open();
    search(&mut state, "lunch from:me");
    let _ = sent(&mut state);
    state.set_filters(false, None);
    assert_eq!(state.status(), Status::Idle);
    enter(&mut state);
    assert!(sent(&mut state).3.is_empty());
}
