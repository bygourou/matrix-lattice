//! The reading position a room tab keeps, and the glance that reads nothing.

use super::jumps::focus_requests;
use super::*;

const DESIGN: &str = "!design:lattice.test";

fn opened(position: Option<Position>) -> State {
    let mut state = State::default();
    state.open(joined(DESIGN));
    state.resume(position);
    state
}

fn at(event: &str) -> Position {
    Position {
        event: EventId::from(event),
        inset: 12.0,
        focus: None,
    }
}

fn rows(ids: &[&str]) -> ListDiff<TimelineItem> {
    ListDiff::Reset(ids.iter().map(|id| message_item(id)).collect())
}

fn marks(state: &mut State) -> usize {
    let outbox = state.take_outbox();
    let marks = outbox
        .iter()
        .filter(|cmd| matches!(cmd, Command::Timeline(TimelineCmd::MarkRead { .. })));
    marks.count()
}

#[test]
fn a_room_at_its_newest_message_has_no_position() {
    let mut state = State::default();
    assert_eq!(state.position(), None);
    state.open(joined(DESIGN));
    let _ = state.on_diff(rows(&["$one", "$two"]));
    assert_eq!(state.position(), None);
    let _ = state.jump_to(RoomId::from(DESIGN), EventId::from("$one"));
    assert!(state.position().is_some(), "it was scrolled up");
}

#[test]
fn a_loaded_position_comes_back_without_asking_the_core() {
    let mut state = opened(Some(at("$two")));
    assert_eq!(state.position(), Some(at("$two")), "kept while it loads");
    let _ = state.on_diff(rows(&["$one", "$two", "$three"]));
    let anchor = state.layout_anchor.as_ref().expect("the row is held");
    assert_eq!((anchor.row, anchor.inset), (1, 12.0));
    assert!(focus_requests(&state.take_outbox()).is_empty());
    // Older messages loaded above do not move it.
    let _ = state.on_diff(ListDiff::PushFront(message_item("$zero")));
    assert_eq!(
        state.layout_anchor.as_ref().map(|anchor| anchor.row),
        Some(2)
    );
}

#[test]
fn a_position_that_is_not_loaded_is_asked_once() {
    let mut state = opened(Some(at("$old")));
    let _ = state.on_diff(rows(&["$one", "$two"]));
    let asked = focus_requests(&state.take_outbox());
    let (request, room, event) = asked.first().cloned().expect("a focus request");
    assert_eq!(event, Some(EventId::from("$old")));
    let _ = state.on_diff(rows(&["$before", "$old", "$after"]));
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused { request, room }));
    assert_eq!(
        state.layout_anchor.as_ref().map(|anchor| anchor.row),
        Some(1)
    );
    assert!(state.resume.is_none());
    assert!(state.highlighted.is_none(), "it is no jump");
    assert!(focus_requests(&state.take_outbox()).is_empty());
}

#[test]
fn a_position_that_is_gone_says_nothing() {
    let mut state = opened(Some(at("$old")));
    let _ = state.on_diff(rows(&["$one"]));
    let (request, ..) = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .expect("a focus request");
    let _ = state.on_event(&Event::Error {
        request: Some(request),
        area: Area::Timeline,
        kind: ErrorKind::NotFound,
    });
    assert!(state.resume.is_none());
    let notices = state.take_intents();
    assert!(
        !notices
            .iter()
            .any(|intent| matches!(intent, Intent::JumpNotice(_))),
        "{notices:?}"
    );
}

#[test]
fn a_glance_reads_nothing() {
    let mut state = opened(None);
    let _ = state.on_diff(rows(&["$one"]));
    assert!(state.glancing());
    assert_eq!(marks(&mut state), 0);
    let _ = state.update(Message::Looked(0));
    assert_eq!(marks(&mut state), 0, "an older glance");
    let _ = state.update(Message::Looked(state.glances));
    assert_eq!(marks(&mut state), 1);
}
