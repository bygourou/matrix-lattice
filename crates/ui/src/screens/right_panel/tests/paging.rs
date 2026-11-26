use super::*;

#[test]
fn load_more_refused_while_in_flight() {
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
    let _ = threads_command(&mut state);
    let _ = state.update(Message::LoadMoreThreads);

    assert!(state.take_outbox().is_empty());
}

#[test]
fn retry_after_failed_next_page_resends_token() {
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
    let (next_request, _) = threads_command(&mut state);

    state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(next_request),
        kind: ErrorKind::Network,
    });
    assert!(state.threads().failed());
    assert_eq!(state.threads().rows().len(), 1, "the rows so far are kept");

    let _ = state.update(Message::LoadMoreThreads);
    let (_, from) = threads_command(&mut state);
    assert_eq!(from.as_deref(), Some("tok-1"));
}
