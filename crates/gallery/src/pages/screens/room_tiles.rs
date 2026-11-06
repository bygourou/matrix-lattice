//! Gallery page of the state, UTD and redacted tiles (W6, task 6.4b2). The page keeps the
//! tile state: the Expand / Collapse clicks are applied to it. Fixtures are plain
//! `lattice_core::api` rows; no network.

use iced::Element;
use iced::widget::column;
use lattice_core::api::RoomId;
use lattice_core::api::timeline::TimelineItem;
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::room;
use ui::screens::room::tiles;

use crate::fixtures::screens::room_tiles as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `state` (room events, a kick with its reason, a profile change),
/// `memberships` (five membership changes in a row, collapsed), `memberships_expanded` (the
/// same, expanded), `utd` (a message that could not be decrypted), `redacted` (a deleted
/// message), `long` (many people in one summary, a long reason, a long body) and `empty`
/// (no rows).
pub fn page() -> Page {
    Page {
        name: "room_tiles",
        fixtures: &[
            "state",
            "memberships",
            "memberships_expanded",
            "utd",
            "redacted",
            "long",
            "empty",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(tiles_page(fixture, Extensions::new()))
}

/// The page of `fixture`, with the tile state of its rows and the extensions `ext`.
fn tiles_page(fixture: &str, ext: Extensions) -> TilesPage {
    let items = fixtures::items(fixture);
    let mut state = tiles::State::default();
    state.regroup(&items);
    if fixture == "memberships_expanded" {
        state.update(tiles::Message::ToggleGroup(fixtures::group_first()));
    }
    TilesPage {
        room: RoomId::from("!room:example.org"),
        items,
        state,
        ext,
        extras: extras::State,
        call: call::State,
        log: Vec::new(),
    }
}

/// The page: the rows of the fixture drawn by the tile state, and the messages it sends.
struct TilesPage {
    room: RoomId,
    items: Vec<TimelineItem>,
    state: tiles::State,
    ext: Extensions,
    extras: extras::State,
    call: call::State,
    /// Messages received since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for TilesPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let rows: Vec<Element<'_, app::Message>> = self
            .items
            .iter()
            .map(|item| self.state.view(item, &self.room, &self.ext, &ctx))
            .collect();
        let content: Element<'_, app::Message> = column(rows).into();
        content.map(PageMsg::new)
    }

    /// Applies a tile message to the tile state and logs it.
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::Room(room::Message::Tile(message))) = msg.downcast::<app::Message>()
        else {
            return;
        };
        self.log.push(format!("tile: {message:?}"));
        self.state.update(message.clone());
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::text;
    use ui::extensions::{Extension, TileTarget};

    use super::*;
    use crate::harness;

    /// A tile overlay that draws `OVERLAY` for every target.
    struct Marker;

    impl Extension<TileTarget> for Marker {
        fn key(&self) -> &'static str {
            "test.marker"
        }

        fn view<'a>(
            &'a self,
            _ctx: &ExtCtx<'a>,
            _target: &TileTarget,
        ) -> Option<Element<'a, app::Message>> {
            Some(text("OVERLAY").into())
        }
    }

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            if *fixture == "empty" {
                continue;
            }
            let out = dump(fixture);
            assert!(!out.trim().is_empty(), "{fixture} draws nothing");
        }
    }

    #[test]
    fn empty_draws_no_rows() {
        let out = dump("empty");
        assert!(!out.contains("membership changes"), "{out}");
        assert!(!out.contains("Unable to decrypt"), "{out}");
        assert!(!out.contains("Hello"), "{out}");
    }

    #[test]
    fn long_names_many_people_and_keeps_the_long_texts() {
        let out = dump("long");
        assert!(
            out.contains("13 membership changes: Bob and 9 others joined"),
            "{out}"
        );
        assert!(out.contains("Nina and 2 others left"), "{out}");
        assert!(
            out.contains("Sent from a device this session does not know"),
            "{out}"
        );
        assert!(out.contains("it keeps going with more words"), "{out}");
    }

    #[test]
    fn state_shows_the_room_events() {
        let out = dump("state");
        for expected in [
            "changed the room name to Team",
            "changed the topic to Weekly sync",
            "Reason: spam",
            "Hello everyone",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn memberships_are_collapsed_into_a_summary() {
        let out = dump("memberships");
        assert!(out.contains("5 membership changes"), "{out}");
        assert!(out.contains("Expand"), "{out}");
        assert!(!out.contains("Bob joined the room"), "{out}");
    }

    #[test]
    fn memberships_expanded_lists_each_change() {
        let out = dump("memberships_expanded");
        assert!(out.contains("5 membership changes"), "{out}");
        assert!(out.contains("Collapse"), "{out}");
        assert!(out.contains("Bob joined the room"), "{out}");
        assert!(out.contains("Frank left the room"), "{out}");
    }

    #[test]
    fn expand_button_shows_the_rows() {
        let mut page = build("memberships");
        let msg = PageMsg::new(app::Message::Room(room::Message::Tile(
            tiles::Message::ToggleGroup(fixtures::group_first()),
        )));
        page.update(&msg);
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Bob joined the room"), "{out}");
        assert_eq!(page.take_log().len(), 1);
    }

    #[test]
    fn collapsed_group_draws_the_overlays_of_its_first_row_only() {
        // The `memberships` fixture: the collapsed group's first row and the message after
        // the group get one overlay each; the hidden rows get none.
        let mut ext = Extensions::default();
        ext.tile_overlays.register(Box::new(Marker));
        let mut page: Box<dyn PageView> = Box::new(tiles_page("memberships", ext));
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert_eq!(out.matches("OVERLAY").count(), 2, "{out}");
    }

    #[test]
    fn expanded_group_draws_the_overlays_of_every_row() {
        let mut ext = Extensions::default();
        ext.tile_overlays.register(Box::new(Marker));
        let mut page: Box<dyn PageView> = Box::new(tiles_page("memberships_expanded", ext));
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert_eq!(out.matches("OVERLAY").count(), 6, "{out}");
    }

    #[test]
    fn utd_shows_the_notice_and_its_reason() {
        let out = dump("utd");
        assert!(out.contains("Unable to decrypt"), "{out}");
        assert!(
            out.contains("Sent from a device this session does not know"),
            "{out}"
        );
    }

    #[test]
    fn redacted_shows_the_notice() {
        let out = dump("redacted");
        assert!(out.contains("Message deleted"), "{out}");
    }
}
