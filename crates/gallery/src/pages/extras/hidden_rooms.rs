//! Gallery page of the Hidden rooms settings page (W10.3c). The page keeps the screen state: its
//! messages (Unhide, page tabs) are applied to it, and the commands the screen queues are
//! answered by a fake core that keeps the hidden rooms, as the app would answer them. Fixtures
//! are plain `lattice_core::api` data; no network.

use std::collections::BTreeSet;

use iced::Element;
use lattice_core::api::extras::HiddenRoom;
use lattice_core::api::{
    Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId,
};
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty`, `some` (3 rooms), `long` (25 rooms) and `error` (the read
/// of the hidden rooms fails).
pub fn page() -> Page {
    Page {
        name: "extras_hidden_rooms",
        fixtures: &["empty", "some", "long", "error"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut page = HiddenRoomsPage {
        state: State::default(),
        features: fixtures::hide_room_on(),
        stored: Vec::new(),
        fail_reads: false,
        log: Vec::new(),
    };
    match fixture {
        "some" => page.stored = fixtures::hidden_some(),
        "long" => page.stored = fixtures::hidden_long(),
        "error" => page.fail_reads = true,
        _ => page.stored = fixtures::hidden_none(),
    }
    page.state.init();
    page.answer_outbox();
    // The page is chosen after the features are read, when its tab is listed.
    let _ = page
        .state
        .update(Message::SelectPage(SettingsPage::HiddenRooms));
    Box::new(page)
}

fn failure(request: RequestId) -> Event {
    Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct HiddenRoomsPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The hidden rooms the fake core stores for the account.
    stored: Vec<HiddenRoom>,
    /// Whether the fake core refuses to read the hidden rooms.
    fail_reads: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl HiddenRoomsPage {
    /// Answers the commands the screen queued, the way the core would: reads give the stored
    /// state, an unhide removes the room and answers with the list after the change.
    fn answer_outbox(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
            let Command::Extras(command) = command else {
                continue;
            };
            match command {
                ExtrasCmd::GetFeatures { request } => {
                    self.state.on_event(&Event::Extras(ExtrasEvt::Features {
                        request: Some(request),
                        enabled: self.features.iter().copied().collect(),
                    }));
                }
                ExtrasCmd::GetHiddenRooms { request } if self.fail_reads => {
                    self.state.on_event(&failure(request));
                }
                ExtrasCmd::GetHiddenRooms { request } => self.answer(request),
                ExtrasCmd::UnhideRoom { request, room } => {
                    self.stored.retain(|hidden| hidden.room != room);
                    self.answer(request);
                }
                _ => {}
            }
        }
    }

    /// Sends the stored rooms to the screen as the answer to `request`.
    fn answer(&mut self, request: RequestId) {
        self.state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: Some(request),
            rooms: self.stored.clone(),
        }));
    }
}

impl PageView for HiddenRoomsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        self.answer_outbox();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::PoisonError;

    use lattice_core::api::RoomId;

    use super::*;
    use crate::harness::{self, ACTIVE_TOKENS};
    use ui::theme::{Tokens, set_active};

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// The Unhide buttons in a dump: each row's button also has an accessible label
    /// (`label "Unhide: <name>"`), so only the visible text is counted.
    fn unhide_buttons(out: &str) -> usize {
        out.matches("text \"Unhide\"").count()
    }

    #[test]
    fn empty_says_no_hidden_rooms() {
        let out = dump("empty");
        assert!(out.contains("No hidden rooms."), "{out}");
        assert!(out.contains("Hidden rooms don't show"), "{out}");
        assert!(!out.contains("Unhide"), "{out}");
    }

    #[test]
    fn some_lists_each_room_with_unhide() {
        let out = dump("some");
        for name in ["Archive", "Random", "Team offsite"] {
            assert!(out.contains(name), "{name} missing from:\n{out}");
        }
        assert!(out.contains("!random:example.org"), "{out}");
        assert_eq!(unhide_buttons(&out), 3, "{out}");
        assert!(!out.contains("No hidden rooms."), "{out}");
    }

    #[test]
    fn long_lists_every_room() {
        let out = dump("long");
        assert!(out.contains("Room 01"), "{out}");
        assert!(out.contains("Room 24"), "{out}");
        assert!(out.contains("session 25"), "{out}");
        assert_eq!(unhide_buttons(&out), 25, "{out}");
    }

    #[test]
    fn error_shows_the_failure_line() {
        let out = dump("error");
        assert!(
            out.contains("Could not update the hidden rooms. Try again."),
            "{out}"
        );
    }

    #[test]
    fn unhide_queues_command_and_removes_the_row() {
        let mut page = build("some");
        let msg = PageMsg::new(Message::UnhideRoom(RoomId::from("!archive:example.org")));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("UnhideRoom") && line.contains("!archive:example.org")),
            "{log:?}"
        );
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(!out.contains("Archive"), "{out}");
        assert_eq!(unhide_buttons(&out), 2, "{out}");
    }

    #[test]
    fn dark_theme_changes_shot_pixels() {
        let _serial = ACTIVE_TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
        let page = build("some");
        set_active(Tokens::light());
        let light = harness::pixels(page.as_ref());
        set_active(Tokens::dark());
        let dark = harness::pixels(page.as_ref());
        set_active(Tokens::default());
        let (light, dark) = (light.expect("light shot"), dark.expect("dark shot"));
        assert_eq!((light.0, light.1), (dark.0, dark.1));
        assert_ne!(&light.2[..4], &dark.2[..4]);
    }
}
