//! Gallery page of the room list (W6, task 6.3a1). The page keeps the screen state: its
//! messages (selection moves, the list's scroll and measures) are applied to it, and the
//! commands the screen queues are logged. Fixtures are plain `lattice_core::api` data; no
//! network.

use iced::Element;
use lattice_core::api::ListDiff;
use ui::screens::room_list::{Message, State};

use crate::fixtures::screens::room_list as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `default`, `selected` (the second row selected), `long` (500
/// rows, to check that only the visible rows are drawn) and `empty` (no rows).
pub fn page() -> Page {
    Page {
        name: "room_list",
        fixtures: &["default", "selected", "long", "empty"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.init();
    // The fixture is already loaded: the first query is not logged.
    let _ = state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(fixtures::rooms(fixture)));
    if fixture == "selected" {
        let _ = state.update(Message::SelectNext);
        let _ = state.update(Message::SelectNext);
    }
    Box::new(RoomListPage {
        state,
        log: Vec::new(),
    })
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the log of its commands.
struct RoomListPage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for RoomListPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message. The commands it queued are logged; nothing answers them.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        // The list's follow-up task (scrolling) is not run: the gallery has no runtime.
        let _ = self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn default_lists_every_room_name() {
        let out = dump("default");
        for wanted in [
            "Alice Martin",
            "Team Lattice",
            "Design review",
            "Weekend plans",
            "New room",
            "Announcements",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn invite_is_styled_as_an_invite() {
        let out = dump("default");
        assert!(out.contains("Invited"), "{out}");
        assert!(!out.contains("Invitation to the design review"), "{out}");
    }

    #[test]
    fn large_unread_counts_cap_at_999_plus() {
        let out = dump("default");
        assert!(out.contains("999+"), "{out}");
    }

    #[test]
    fn long_list_draws_only_the_first_rows() {
        let out = dump("long");
        assert!(out.contains("Room 0"), "{out}");
        assert!(!out.contains("Room 499"), "{out}");
    }

    #[test]
    fn empty_list_draws_no_room() {
        let out = dump("empty");
        assert!(!out.contains("Alice Martin"), "{out}");
    }
}
