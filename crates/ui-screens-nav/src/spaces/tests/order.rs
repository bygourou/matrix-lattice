use super::*;

/// The top-level state with three spaces, `!a`, `!b` and `!c`, in that order.
pub(super) fn three_roots() -> State {
    let mut state = State::default();
    state.on_spaces(ListDiff::Reset(vec![
        space("!a:x", &[]),
        space("!b:x", &[]),
        space("!c:x", &[]),
    ]));
    state.take_outbox();
    state
}

/// The `MoveSpace` commands in `outbox`: the request, the space and the index.
pub(super) fn move_requests(outbox: &[Command]) -> Vec<(RequestId, RoomId, usize)> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::MoveSpace { request, space, to }) => {
                Some((*request, space.clone(), *to))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn move_sends_the_move_with_its_index() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    let moves = move_requests(&state.take_outbox());
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].1, RoomId::from("!a:x"));
    assert_eq!(moves[0].2, 2);
    assert_eq!(
        state.root_ids(),
        vec![
            RoomId::from("!b:x"),
            RoomId::from("!c:x"),
            RoomId::from("!a:x")
        ]
    );
}

#[test]
fn move_to_its_own_place_sends_nothing() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!b:x"), 1));
    assert!(move_requests(&state.take_outbox()).is_empty());
}

#[test]
fn a_second_move_waits_for_the_first() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    let _ = state.update(Message::Move(RoomId::from("!b:x"), 0));
    assert_eq!(move_requests(&state.take_outbox()).len(), 1);
}

#[test]
fn space_moved_clears_the_pending_move() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
    state.on_event(&Event::Rooms(RoomsEvt::SpaceMoved { request }));
    // The shown order is now b, c, a: c moves up, which the pending move would have blocked.
    let _ = state.update(Message::Move(RoomId::from("!c:x"), 0));
    assert_eq!(move_requests(&state.take_outbox()).len(), 1);
}

#[test]
fn refused_move_reverts_the_shown_order() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(
        state.root_ids(),
        vec![
            RoomId::from("!a:x"),
            RoomId::from("!b:x"),
            RoomId::from("!c:x")
        ]
    );
}

#[test]
fn a_core_order_matching_the_shown_one_clears_it() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    state.take_outbox();
    state.on_spaces(ListDiff::Reset(vec![
        space("!b:x", &[]),
        space("!c:x", &[]),
        space("!a:x", &[]),
    ]));
    assert!(state.root_order.is_none());
}

#[test]
fn dragging_a_top_level_space_moves_it_to_the_slot() {
    let mut state = three_roots();
    let _ = state.update(Message::DragStart(RoomId::from("!a:x")));
    let _ = state.update(Message::DragOver(3));
    let _ = state.update(Message::DragDrop);
    let moves = move_requests(&state.take_outbox());
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].1, RoomId::from("!a:x"));
    assert_eq!(moves[0].2, 2);
}

#[test]
fn dropping_on_its_own_place_sends_nothing() {
    let mut state = three_roots();
    let _ = state.update(Message::DragStart(RoomId::from("!b:x")));
    let _ = state.update(Message::DragOver(1));
    let _ = state.update(Message::DragOver(2));
    let _ = state.update(Message::DragDrop);
    assert!(move_requests(&state.take_outbox()).is_empty());
    assert!(state.drag.is_none());
}

#[test]
fn cancelled_drag_sends_nothing() {
    let mut state = three_roots();
    let _ = state.update(Message::DragStart(RoomId::from("!a:x")));
    let _ = state.update(Message::DragOver(3));
    let _ = state.update(Message::DragCancel);
    assert!(state.drag.is_none());
    let _ = state.update(Message::DragDrop);
    assert!(move_requests(&state.take_outbox()).is_empty());
}

/// The top-level space ids of the cached rows, in the order the bar shows them.
pub(super) fn shown_roots(state: &State) -> Vec<RoomId> {
    state
        .rows
        .iter()
        .filter(|shown| shown.depth == 0)
        .map(|shown| shown.id.clone())
        .collect()
}

#[test]
fn a_move_shows_the_new_order_in_the_rows_at_once() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    assert_eq!(
        shown_roots(&state),
        vec![
            RoomId::from("!b:x"),
            RoomId::from("!c:x"),
            RoomId::from("!a:x")
        ]
    );
}

#[test]
fn a_refused_move_reverts_the_rows() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(
        shown_roots(&state),
        vec![
            RoomId::from("!a:x"),
            RoomId::from("!b:x"),
            RoomId::from("!c:x")
        ]
    );
}

#[test]
fn space_moved_resyncs_to_the_core_list() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
    // A space joins while the move runs: the core's list has it, the indices follow it.
    state.on_spaces(ListDiff::Append(vec![space("!d:x", &[])]));
    state.on_event(&Event::Rooms(RoomsEvt::SpaceMoved { request }));
    assert!(state.root_order.is_none());
    let _ = state.update(Message::Move(RoomId::from("!d:x"), 0));
    let moves = move_requests(&state.take_outbox());
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].2, 0);
}

#[test]
fn a_slot_after_a_root_drops_the_space_after_it() {
    // A child row of `!a` sends the slot after `!a` (the row computes it, the state takes it).
    let mut state = three_roots();
    let _ = state.update(Message::DragStart(RoomId::from("!c:x")));
    let _ = state.update(Message::DragOver(1));
    let _ = state.update(Message::DragDrop);
    let moves = move_requests(&state.take_outbox());
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].2, 1);
}

#[test]
fn a_second_drag_start_keeps_the_slot_already_sent() {
    let mut state = three_roots();
    let _ = state.update(Message::DragStart(RoomId::from("!a:x")));
    let _ = state.update(Message::DragOver(3));
    let _ = state.update(Message::DragStart(RoomId::from("!a:x")));
    assert_eq!(state.drag.as_ref().map(|drag| drag.slot), Some(3));
}
