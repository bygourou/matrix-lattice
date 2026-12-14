//! The hover bar of the timeline rows while a popup is open over the timeline.

use super::picker::{PICKER_ROOM, open_picker};
use super::*;
use crate::screens::room::bar_covered;
use crate::screens::room::tiles::testing::item_with_id;
use crate::screens::{call, extras};
use lattice_core::api::timeline::{MessageContent, MessageKind, TimelineContent};

/// A text message with the event id `$message`, as the reaction picker tests target it.
fn text_row() -> TimelineItem {
    item_with_id(
        "message",
        "@alice:lattice.test",
        None,
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "Hello there".to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        }),
    )
}

/// Whether the hover bar of the row is in the view, with `popup` open over the timeline. The
/// row itself must be in the view (checked), so an absent bar is not an empty timeline.
fn bar_in_view(state: &State, popup: bool) -> bool {
    let ext = Extensions::default();
    let extras = extras::State::default();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let mut sim = iced_test::simulator(state.view(&ext, &ctx, Column::new().into(), popup, None));
    assert!(sim.find("Hello there").is_ok(), "the row is in the view");
    // The React buttons of the bar are the quick reactions' glyphs.
    sim.find("👍").is_ok()
}

#[test]
fn bar_is_in_view_for_the_row_with_its_picker_open() {
    let mut state = State::default();
    let _ = open_picker(&mut state);
    let _ = state.on_diff(ListDiff::Reset(vec![text_row()]));
    assert!(bar_in_view(&state, false));
}

#[test]
fn open_popup_leaves_rows_without_a_bar() {
    let mut state = State::default();
    state.open(joined(PICKER_ROOM));
    let _ = state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![text_row()]));
    assert!(!bar_in_view(&state, true));
}

#[test]
fn an_open_popup_covers_rows_but_not_the_row_of_its_picker() {
    assert!(bar_covered(true, false));
    assert!(!bar_covered(true, true));
    assert!(!bar_covered(false, false));
    assert!(!bar_covered(false, true));
}
