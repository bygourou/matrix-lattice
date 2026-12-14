use super::context_menu::{composer, settle};
use super::jumps::{design_room, fully_read_requests};
use super::*;
use crate::screens::{call, extras};
use lattice_core::api::timeline::{
    MessageContent, MessageKind, TimelineContent, TimelineItemId, VirtualItem,
};

/// The label of the divider.
const DIVIDER: &str = "New messages";

/// A message of the room with `body`, sent by the user when `own`.
fn body_item(id: &str, body: &str, own: bool) -> TimelineItem {
    let mut item = message_item(id);
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.content = TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: body.to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        });
        event.is_own = own;
    }
    item
}

/// The SDK's read marker, after the newest message as it is once the bottom is read.
fn sdk_read_marker() -> TimelineItem {
    TimelineItem {
        id: TimelineItemId("read-marker".to_owned()),
        kind: TimelineItemKind::Virtual(VirtualItem::ReadMarker),
    }
}

/// A joined room with `unread` unread messages and `items` loaded, opened as the app opens it.
/// The read marker asked on open is answered with `marker` when given.
fn opened(items: Vec<TimelineItem>, unread: u64, marker: Option<&str>) -> State {
    let mut state = State::default();
    let mut room = joined("!design:lattice.test");
    room.unread_count = unread;
    state.open(room);
    let _ = state.on_diff(ListDiff::Reset(items));
    let requests = fully_read_requests(&state.take_outbox());
    if let Some(event) = marker {
        let request = requests
            .first()
            .expect("the read marker is asked on open")
            .0;
        let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
            request,
            room: design_room(),
            event: Some(EventId::from(event)),
        }));
    }
    state
}

/// The vertical position of the text `text` in the settled room, `None` when it is not drawn.
fn y_of(state: &mut State, text: &str) -> Option<f32> {
    let ext = Extensions::new();
    let extras = extras::State::default();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    settle(state, &ext, &ctx);
    let mut sim = iced_test::simulator(state.view(&ext, &ctx, composer(), false, None));
    sim.find(text).ok().map(|target| target.bounds().y)
}

#[test]
fn unread_divider_sits_above_the_first_unread_message() {
    let mut state = opened(
        vec![
            body_item("$one", "Read one", false),
            body_item("$two", "Unread two", false),
            body_item("$three", "Unread three", false),
        ],
        2,
        Some("$one"),
    );
    let read = y_of(&mut state, "Read one").expect("the read message is drawn");
    let divider = y_of(&mut state, DIVIDER).expect("the divider is drawn");
    let unread = y_of(&mut state, "Unread two").expect("the first unread message is drawn");
    assert!(
        read < divider && divider < unread,
        "read {read}, divider {divider}, unread {unread}"
    );
}

#[test]
fn unread_divider_skips_the_users_own_messages_after_the_marker() {
    let mut state = opened(
        vec![
            body_item("$one", "Read one", false),
            body_item("$mine", "Own words", true),
            body_item("$two", "Unread two", false),
        ],
        1,
        Some("$one"),
    );
    let own = y_of(&mut state, "Own words").expect("the own message is drawn");
    let divider = y_of(&mut state, DIVIDER).expect("the divider is drawn");
    let unread = y_of(&mut state, "Unread two").expect("the first unread message is drawn");
    assert!(
        own < divider && divider < unread,
        "own {own}, divider {divider}, unread {unread}"
    );
}

#[test]
fn no_unread_divider_without_unread_messages() {
    let mut state = opened(
        vec![
            body_item("$one", "Read one", false),
            body_item("$two", "Read two", false),
        ],
        0,
        None,
    );
    assert!(y_of(&mut state, DIVIDER).is_none());
}

#[test]
fn no_unread_divider_when_the_marker_is_the_newest_message() {
    let mut state = opened(
        vec![
            body_item("$one", "Read one", false),
            body_item("$two", "Read two", false),
        ],
        2,
        Some("$two"),
    );
    assert!(y_of(&mut state, DIVIDER).is_none());
}

#[test]
fn unread_divider_is_gone_on_the_next_open_without_unread_messages() {
    let mut state = opened(
        vec![
            body_item("$one", "Read one", false),
            body_item("$two", "Unread two", false),
        ],
        1,
        Some("$one"),
    );
    assert!(y_of(&mut state, DIVIDER).is_some());
    state.close();
    let mut room = joined("!design:lattice.test");
    room.unread_count = 0;
    state.open(room);
    let _ = state.on_diff(ListDiff::Reset(vec![
        body_item("$one", "Read one", false),
        body_item("$two", "Read two", false),
    ]));
    assert!(y_of(&mut state, DIVIDER).is_none());
}

#[test]
fn sdk_read_marker_draws_no_divider_in_the_main_timeline() {
    // `find` returns one match, so a second divider cannot be counted. Without the SDK marker
    // drawn at all, the only divider the room can show is the one of the snapshot.
    let mut state = opened(
        vec![
            body_item("$one", "Read one", false),
            body_item("$two", "Read two", false),
            sdk_read_marker(),
        ],
        0,
        None,
    );
    assert!(y_of(&mut state, DIVIDER).is_none());
}

/// The SDK marker sits below the snapshot's divider. It is not drawn, so the divider above the
/// unread message is the only label; `find` returns one match, so this checks the order, and
/// `sdk_read_marker_draws_no_divider_in_the_main_timeline` checks that the marker draws nothing.
#[test]
fn sdk_read_marker_after_the_snapshot_adds_no_second_divider() {
    let mut state = opened(
        vec![
            body_item("$one", "Read one", false),
            body_item("$two", "Unread two", false),
            sdk_read_marker(),
        ],
        1,
        Some("$one"),
    );
    let divider = y_of(&mut state, DIVIDER).expect("the divider of the snapshot is drawn");
    let unread = y_of(&mut state, "Unread two").expect("the first unread message is drawn");
    assert!(divider < unread, "divider {divider}, unread {unread}");
}

#[test]
fn no_divider_for_messages_arriving_after_a_room_opened_at_its_newest_message() {
    // The marker is the newest message at open (the room's unread count is stale): nothing is
    // unread, so the marker follows the user at the bottom and no divider appears in this visit,
    // not even for arrivals.
    let mut state = opened(
        vec![
            body_item("$one", "Read one", false),
            body_item("$two", "Read two", false),
        ],
        1,
        Some("$two"),
    );
    let _ = state.on_diff(ListDiff::PushBack(body_item("$three", "Arrived", false)));
    assert!(y_of(&mut state, "Arrived").is_some());
    assert!(y_of(&mut state, DIVIDER).is_none());
}
