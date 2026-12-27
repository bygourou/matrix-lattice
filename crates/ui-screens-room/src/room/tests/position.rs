//! The reading position a room tab keeps, and the glance that reads nothing.

use super::jumps::focus_requests;
use super::*;

const DESIGN: &str = "!design:lattice.test";

fn opened(mut position: Option<Position>) -> State {
    let mut state = State::default();
    state.open(joined(DESIGN));
    state.resume(&mut position);
    assert_eq!(position, None, "it is taken");
    state
}

fn at(event: &str) -> Position {
    Position {
        event: EventId::from(event),
        inset: 12.0,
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

/// The request of older messages of `outbox`, if there is one.
fn page_request(state: &mut State) -> Option<RequestId> {
    let outbox = state.take_outbox();
    assert!(focus_requests(&outbox).is_empty(), "it is no jump");
    outbox.into_iter().find_map(|command| match command {
        Command::Timeline(TimelineCmd::PaginateBackwards { request, .. }) => Some(request),
        _ => None,
    })
}

fn answer_page(state: &mut State, request: RequestId, hit_start: bool) {
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
        request,
        room: RoomId::from(DESIGN),
        hit_start,
    }));
}

/// Ends the glance that runs, if one does.
fn look(state: &mut State) {
    let _ = state.update(Message::Looked(state.glances));
}

#[test]
fn a_position_that_is_not_loaded_is_found_in_the_older_messages() {
    let mut state = opened(Some(at("$old")));
    let _ = state.on_diff(rows(&["$one", "$two"]));
    look(&mut state);
    let request = page_request(&mut state).expect("older messages are asked");
    // The answer may come before its rows.
    answer_page(&mut state, request, false);
    let _ = state.on_diff(ListDiff::PushFront(message_item("$old")));
    assert!(state.resume.is_none());
    assert_eq!(
        state.layout_anchor.as_ref().map(|anchor| anchor.row),
        Some(0)
    );
    // The normal live state: at the bottom again, it is read.
    assert!(!state.focused && state.list_live);
    assert!(state.highlighted.is_none());
    let _ = state.take_outbox();
    let _ = state.update(Message::JumpToBottom);
    assert_eq!(marks(&mut state), 1);
    assert!(state.jump_pills().is_none());
}

#[test]
fn a_position_that_is_gone_leaves_the_room_at_its_newest_message() {
    let mut state = opened(Some(at("$old")));
    let _ = state.on_diff(rows(&["$one"]));
    look(&mut state);
    let request = page_request(&mut state).expect("older messages are asked");
    answer_page(&mut state, request, true);
    assert!(state.resume.is_some(), "its rows may still come");
    look(&mut state);
    assert!(state.resume.is_none());
    assert_eq!(marks(&mut state), 1);
    assert!(state.take_intents().is_empty(), "nothing is said");
}

#[test]
fn the_search_of_a_position_ends() {
    let mut state = opened(Some(at("$old")));
    let _ = state.on_diff(rows(&["$one"]));
    let mut pages = 0;
    while let Some(request) = page_request(&mut state) {
        pages += 1;
        assert!(pages < 50, "it goes on for ever");
        answer_page(&mut state, request, false);
    }
    assert!(pages > 1);
    look(&mut state);
    assert!(state.resume.is_none());
}

#[test]
fn a_jump_cancels_the_way_back() {
    let moves = [
        Message::JumpToBottom,
        Message::JumpToPresent,
        Message::JumpToUnread,
    ];
    for message in moves {
        let mut state = opened(Some(at("$old")));
        let _ = state.on_diff(rows(&["$one", "$two"]));
        let _ = state.update(message.clone());
        assert!(state.resume.is_none(), "{message:?}");
    }
    // The row held in place does not pull a jump back either.
    let mut state = opened(Some(at("$one")));
    let _ = state.on_diff(rows(&["$one", "$two"]));
    assert!(state.layout_anchor.is_some());
    let _ = state.jump_to(RoomId::from(DESIGN), EventId::from("$two"));
    assert!(state.layout_anchor.is_none());
}

#[test]
fn a_scroll_of_the_user_cancels_the_way_back() {
    let mut state = opened(Some(at("$old")));
    let _ = state.on_diff(rows(&["$one", "$two", "$three"]));
    let _ = state.update(Message::Moved(true));
    assert!(state.resume.is_some(), "it scrolled something else");
    // The list leaves its end.
    let _ = state.list.restore_anchor(0, 0.0);
    let _ = state.update(Message::Moved(true));
    assert!(state.resume.is_none());
    let _ = state.on_diff(ListDiff::PushFront(message_item("$old")));
    assert!(state.layout_anchor.is_none(), "nothing pulls it back");
}

#[test]
fn a_scroll_of_the_user_releases_the_row_held() {
    let mut state = opened(Some(at("$one")));
    let _ = state.on_diff(rows(&["$one", "$two"]));
    let _ = state.update(Message::Moved(false));
    assert!(state.layout_anchor.is_some(), "a press is no scroll");
    let _ = state.update(Message::Moved(true));
    assert!(state.layout_anchor.is_none());
}

/// The report of a view 400 px high over `content` px, scrolled to `offset`.
fn report(content: f32, offset: f32) -> Message {
    let list = iced::widget::scrollable(
        iced::widget::column![iced::widget::space().height(content)].width(iced::Length::Fill),
    )
    .width(iced::Length::Fill)
    .height(400.0)
    .on_scroll(|viewport| viewport);
    let mut sim: iced_test::Simulator<'_, iced::widget::scrollable::Viewport> =
        iced_test::simulator(list);
    sim.point_at(iced::Point::new(50.0, 50.0));
    let _ = sim.simulate([iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -offset },
    })]);
    let viewport = sim.into_messages().last().expect("the scroll is reported");
    assert_eq!(viewport.absolute_offset().y, offset);
    Message::Timeline(virtual_list::Message::Scrolled(viewport))
}

/// A room of 40 messages that comes back to the message 20, whose rows on screen were measured:
/// 26 px each, where the list guessed 48.
fn measured_at_twenty() -> State {
    let mut state = opened(Some(Position {
        event: EventId::from("$e20"),
        inset: 0.0,
    }));
    let items = (0..40).map(|i| message_item(&format!("$e{i}")));
    let _ = state.on_diff(ListDiff::Reset(items.collect()));
    let generation = state.list.generation();
    for index in 18..38 {
        let _ = state.update(Message::Timeline(virtual_list::Message::Measured {
            generation,
            index,
            height: 26.0,
        }));
    }
    state
}

#[test]
fn a_report_older_than_the_measures_does_not_move_the_row_held() {
    let mut state = measured_at_twenty();
    // The offset of the guess: 20 rows of 48 px, far below by now.
    let _ = state.update(report(1920.0, 960.0));
    assert!(state.layout_anchor.is_some(), "still held");
    assert_eq!(state.list.offset(), 520.0);
    // The list is there: the row is let go.
    let _ = state.update(report(1040.0, 520.0));
    assert!(state.layout_anchor.is_none());
    assert_eq!(state.list.top_anchor(), (20, 0.0));
}

#[test]
fn a_drag_of_the_scrollbar_releases_the_row_held() {
    let mut state = measured_at_twenty();
    let _ = state.update(Message::Moved(false));
    let _ = state.update(report(1040.0, 130.0));
    assert!(state.layout_anchor.is_none());
    assert_eq!(state.list.offset(), 130.0);
}

#[test]
fn a_position_is_not_taken_when_the_room_opens_at_an_event() {
    let mut state = State::default();
    let _ = state.jump_to(RoomId::from(DESIGN), EventId::from("$event"));
    state.open(joined(DESIGN));
    let mut position = Some(at("$old"));
    state.resume(&mut position);
    assert_eq!(position, Some(at("$old")));
}

#[test]
fn a_room_left_after_a_jump_is_only_closed() {
    let (mut state, asked) = focus_pending("$target");
    focused(&mut state, asked);
    let _ = state.take_outbox();
    state.close();
    let outbox = state.take_outbox();
    // The core forgets the focus with it.
    assert!(focus_requests(&outbox).is_empty());
    assert!(outbox.iter().any(|command| matches!(
        command,
        Command::Timeline(TimelineCmd::Close { request, .. }) if *request > asked
    )));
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

#[test]
fn a_bar_above_the_timeline_leaves_it_where_it_is_in_the_widget_tree() {
    let mut state = opened(None);
    let _ = state.on_diff(rows(&["$one"]));
    let extras = crate::screens::extras::State::default();
    let ext = Extensions::default();
    let slots = |state: &State, call: bool| {
        let ctx = ExtCtx::new(&extras);
        let call = call.then(|| iced::widget::space().into());
        let composer = super::context_menu::composer();
        let view: Element<'_, Message> = state.view(&ext, &ctx, composer, false, call);
        // The view is a stack of layers, the room being the first.
        view.as_widget().children()[0].children.len()
    };
    let bare = slots(&state, false);
    assert_eq!(slots(&state, true), bare);
    state.successor = Some(RoomId::from("!next:lattice.test"));
    assert_eq!(slots(&state, true), bare);
}
