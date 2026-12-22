use super::*;

#[test]
fn files_reset_on_room_change() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenFiles);
    let (request, _) = files_command(&mut state);
    answer_files(
        &mut state,
        request,
        vec![room_file("$f1", "a.pdf")],
        Some("page-2"),
    );
    assert_eq!(state.files().state().items().len(), 1);

    // Another room: the rows go with the page.
    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );
    assert!(state.files().state().items().is_empty());

    // Back in the first room, the list starts from its first page: no row is kept.
    state.set_room(
        Some(RoomId::from("!a:lattice.test")),
        Some(room("!a:lattice.test")),
    );
    let _ = state.update(Message::OpenFiles);
    let (request, _) = files_command(&mut state);
    answer_files(&mut state, request, vec![room_file("$f2", "b.png")], None);
    let names: Vec<&str> = state
        .files()
        .state()
        .items()
        .iter()
        .map(|file| file.body.as_str())
        .collect();
    assert_eq!(names, ["b.png"]);
}

#[test]
fn files_error_shows_failed() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenFiles);
    let (request, _) = files_command(&mut state);

    state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(state.files().failed());
    assert!(!state.files().loading());
}

#[test]
fn files_empty_answer_shows_empty() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenFiles);
    let (request, _) = files_command(&mut state);

    answer_files(&mut state, request, Vec::new(), None);

    assert!(state.files().loaded());
    assert!(state.files().rows().is_empty());
    assert!(!state.files().has_next());
    assert!(!state.files().failed());
}

#[test]
fn file_save_intent_carries_source() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenFiles);
    let (request, _) = files_command(&mut state);
    answer_files(
        &mut state,
        request,
        vec![room_file("$f1", "agenda.pdf")],
        None,
    );

    let _ = state.update(Message::SaveFile(EventId::from("$f1")));

    match state.take_intents().as_slice() {
        [Intent::SaveFile { source, name }] => {
            assert_eq!(name, "agenda.pdf");
            assert_eq!(source.uri.as_str(), "mxc://example.org/agenda.pdf");
        }
        other => panic!("expected one SaveFile, got {other:?}"),
    }
}

#[test]
fn open_files_sends_first_page() {
    let mut state = panel(sample());

    let _ = state.update(Message::OpenFiles);

    assert_eq!(state.page, Page::Files);
    let (_, from) = files_command(&mut state);
    assert_eq!(from, None);
}

#[test]
fn files_answer_appends_pages() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenFiles);
    let (request, _) = files_command(&mut state);
    answer_files(
        &mut state,
        request,
        vec![room_file("$f1", "a.pdf"), room_file("$f2", "b.png")],
        Some("page-2"),
    );

    let _ = state.update(Message::LoadMoreFiles);
    let (next_request, from) = files_command(&mut state);
    assert_eq!(from.as_deref(), Some("page-2"));
    answer_files(
        &mut state,
        next_request,
        vec![room_file("$f3", "c.txt")],
        None,
    );

    let names: Vec<&str> = state
        .files()
        .rows()
        .iter()
        .map(|file| file.body.as_str())
        .collect();
    assert_eq!(names, ["a.pdf", "b.png", "c.txt"]);
    assert!(!state.files().has_next());
}

#[test]
fn files_room_change_clears_list() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenFiles);
    let (request, _) = files_command(&mut state);
    answer_files(&mut state, request, vec![room_file("$f1", "a.pdf")], None);
    assert_eq!(state.files().rows().len(), 1);

    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );

    assert!(state.files().rows().is_empty());
    assert!(!state.files().loaded());
    assert_eq!(state.page, Page::Summary);
}
