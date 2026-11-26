use super::*;

#[test]
fn thread_filter_mine_asks_the_first_page_with_mine() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        request,
        vec![thread_root("$t1", "@alice:lattice.test", "First")],
        Some("page-2"),
    );

    let _ = state.update(Message::ThreadFilter(ThreadFilter::Mine));

    assert_eq!(state.thread_filter, ThreadFilter::Mine);
    assert!(
        state.threads().rows().is_empty(),
        "rows kept on a filter change"
    );
    assert!(state.threads().loading());
    let (filter, from) = threads_command_filter(&mut state);
    assert_eq!(filter, ThreadFilter::Mine);
    assert_eq!(from, None);
}

#[test]
fn thread_filter_same_does_nothing() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        request,
        vec![thread_root("$t1", "@alice:lattice.test", "First")],
        None,
    );

    let _ = state.update(Message::ThreadFilter(ThreadFilter::All));

    assert!(state.take_outbox().is_empty());
    assert_eq!(state.threads().rows().len(), 1);
    assert!(state.threads().loaded());
}

#[test]
fn thread_filter_kept_by_load_more() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        request,
        vec![thread_root("$t1", "@alice:lattice.test", "First")],
        Some("page-2"),
    );
    let _ = state.update(Message::ThreadFilter(ThreadFilter::Mine));
    let (request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        request,
        vec![thread_root("$t2", "@bob:lattice.test", "Second")],
        Some("page-3"),
    );

    let _ = state.update(Message::LoadMoreThreads);

    let (filter, from) = threads_command_filter(&mut state);
    assert_eq!(filter, ThreadFilter::Mine);
    assert_eq!(from.as_deref(), Some("page-3"));
}

#[test]
fn open_thread_root_clears_unread() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        request,
        vec![
            ThreadRoot {
                unread: true,
                ..thread_root("$t1", "@alice:lattice.test", "First")
            },
            ThreadRoot {
                unread: true,
                ..thread_root("$t2", "@bob:lattice.test", "Second")
            },
        ],
        None,
    );

    let _ = state.update(Message::OpenThreadRoot(EventId::from("$t1")));

    let rows = state.threads().rows();
    assert!(!rows[0].unread);
    assert!(rows[1].unread, "another thread's mark cleared");
    assert_eq!(state.take_intents().len(), 1);
}

#[test]
fn room_change_resets_thread_filter() {
    let mut state = panel(sample());
    let _ = state.update(Message::ThreadFilter(ThreadFilter::Mine));
    assert_eq!(state.thread_filter, ThreadFilter::Mine);

    state.set_room(Some(RoomId::from("!b:lattice.test")), None);

    assert_eq!(state.thread_filter, ThreadFilter::All);
}

#[test]
fn threads_answer_for_other_room_ignored() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);

    state.on_event(&Event::Timeline(TimelineEvt::Threads {
        request,
        room: RoomId::from("!b:lattice.test"),
        threads: vec![thread_root("$t1", "@alice:lattice.test", "Elsewhere")],
        next: None,
    }));
    assert!(state.threads().rows().is_empty());
    assert!(state.threads().loading());

    answer_threads(
        &mut state,
        request,
        vec![thread_root("$t2", "@bob:lattice.test", "Here")],
        None,
    );
    assert_eq!(state.threads().rows().len(), 1);
}

#[test]
fn threads_pages_append_to_list() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        request,
        vec![
            thread_root("$t1", "@alice:lattice.test", "First"),
            thread_root("$t2", "@bob:lattice.test", "Second"),
        ],
        Some("tok-1"),
    );

    let _ = state.update(Message::LoadMoreThreads);
    let (next_request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        next_request,
        vec![thread_root("$t3", "@carol:lattice.test", "Third")],
        None,
    );

    let bodies: Vec<&str> = state
        .threads()
        .state()
        .items()
        .iter()
        .map(|thread| thread.body.as_deref().unwrap_or_default())
        .collect();
    assert_eq!(bodies, ["First", "Second", "Third"]);
    assert!(!state.threads().has_next());
}

#[test]
fn thread_row_click_intent_open_thread() {
    let mut state = panel(sample());

    let _ = state.update(Message::OpenThreadRoot(EventId::from("$t1")));

    match state.take_intents().as_slice() {
        [Intent::OpenThread(event)] => assert_eq!(event, &EventId::from("$t1")),
        other => panic!("expected one OpenThread, got {other:?}"),
    }
}

#[test]
fn open_threads_sends_first_page() {
    let mut state = panel(sample());

    let _ = state.update(Message::OpenThreads);

    assert_eq!(state.page, Page::Threads);
    let (_, from) = threads_command(&mut state);
    assert_eq!(from, None);
}

#[test]
fn threads_answer_fills_list_and_next() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);

    answer_threads(
        &mut state,
        request,
        vec![
            thread_root("$t1", "@alice:lattice.test", "First"),
            thread_root("$t2", "@bob:lattice.test", "Second"),
        ],
        Some("tok-1"),
    );

    assert_eq!(state.threads().rows().len(), 2);
    assert!(state.threads().loaded());
    assert!(!state.threads().loading());
    assert!(state.threads().has_next());
}

#[test]
fn threads_load_more_sends_from_token() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        request,
        vec![thread_root("$t1", "@alice:lattice.test", "First")],
        Some("tok-1"),
    );

    let _ = state.update(Message::LoadMoreThreads);

    let (next_request, from) = threads_command(&mut state);
    assert_eq!(from.as_deref(), Some("tok-1"));
    answer_threads(
        &mut state,
        next_request,
        vec![thread_root("$t2", "@bob:lattice.test", "Second")],
        None,
    );
    assert_eq!(state.threads().rows().len(), 2);
    assert!(!state.threads().has_next());
}

#[test]
fn threads_load_more_hidden_at_end() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);
    answer_threads(
        &mut state,
        request,
        vec![thread_root("$t1", "@alice:lattice.test", "First")],
        None,
    );

    let _ = state.update(Message::LoadMoreThreads);

    assert!(!state.threads().has_next());
    assert!(!state.threads().can_load_more());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn threads_answer_of_old_request_ignored() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (old, _) = threads_command(&mut state);
    // Opening again starts over: the first request is no longer the one awaited.
    let _ = state.update(Message::OpenThreads);
    let (current, _) = threads_command(&mut state);

    answer_threads(
        &mut state,
        old,
        vec![thread_root("$t1", "@alice:lattice.test", "Stale")],
        None,
    );
    assert!(state.threads().rows().is_empty());
    assert!(!state.threads().loaded());

    answer_threads(
        &mut state,
        current,
        vec![thread_root("$t2", "@bob:lattice.test", "Fresh")],
        None,
    );
    assert_eq!(state.threads().rows().len(), 1);
}

#[test]
fn threads_error_shows_failed() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenThreads);
    let (request, _) = threads_command(&mut state);

    state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(state.threads().failed());
    assert!(!state.threads().loading());
    assert!(
        !state.failed,
        "the page's own error does not set the panel's"
    );
}
