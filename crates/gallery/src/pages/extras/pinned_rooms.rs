//! Gallery page of the pinned rooms of the space bar (W10.4b). The page keeps the screen state:
//! its messages (Unpin, a click on a pinned room) are applied to it, and the commands the screen
//! queues are answered by a fake core that keeps the pinned rooms, as the app would answer them.
//! The page shows the space bar's column of pinned rooms in the bar's width. Fixtures are plain
//! `lattice_core::api` data; no network.

use std::collections::BTreeSet;

use iced::widget::{column, container};
use iced::{Element, Length};
use lattice_core::api::extras::PinnedRoom;
use lattice_core::api::{Command, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId};
use ui::screens::extras::{Message, State, pinned_rooms};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// Width of the space bar, in logical pixels.
const BAR_WIDTH: f32 = 68.0;

/// The page, with fixtures `off` (the feature is off, rooms are stored: nothing shown), `empty`
/// (no pinned room), `some` (3 rooms, with badges) and `many` (12 rooms, one with 999+).
pub fn page() -> Page {
    Page {
        name: "extras_pinned_rooms",
        fixtures: &["off", "empty", "some", "many"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(new_page(fixture))
}

/// The page for `fixture`, with the screen set up as the app sets it after login.
fn new_page(fixture: &str) -> PinnedRoomsPage {
    let mut page = PinnedRoomsPage {
        state: State::default(),
        features: fixtures::pin_rooms_on(),
        stored: Vec::new(),
        log: Vec::new(),
    };
    match fixture {
        "off" => {
            page.features = fixtures::none();
            page.stored = fixtures::pinned_some();
        }
        "some" => page.stored = fixtures::pinned_some(),
        "many" => page.stored = fixtures::pinned_many(),
        _ => page.stored = fixtures::pinned_none(),
    }
    page.state.init();
    page.answer_outbox();
    page
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct PinnedRoomsPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The pinned rooms the fake core stores for the account, in pin order.
    stored: Vec<PinnedRoom>,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PinnedRoomsPage {
    /// Answers the commands the screen queued, the way the core would: reads give the stored
    /// state, an unpin removes the room and answers with the list after the change. The page has
    /// no room menu, so a pin is answered with the stored list unchanged.
    fn answer_outbox(&mut self) {
        // An answer can queue a command (a refetch): answer until nothing is left.
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            self.answer_commands(commands);
        }
    }

    /// Answers one batch of commands.
    fn answer_commands(&mut self, commands: Vec<Command>) {
        for command in commands {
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
                ExtrasCmd::GetHiddenRooms { request } => {
                    self.state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
                        request: Some(request),
                        rooms: Vec::new(),
                    }));
                }
                ExtrasCmd::GetPinnedRooms { request } | ExtrasCmd::PinRoom { request, .. } => {
                    self.answer(request);
                }
                ExtrasCmd::UnpinRoom { request, room } => {
                    self.stored.retain(|pinned| pinned.room != room);
                    self.answer(request);
                }
                _ => {}
            }
        }
    }

    /// Sends the stored rooms to the screen as the answer to `request`.
    fn answer(&mut self, request: RequestId) {
        self.state.on_event(&Event::Extras(ExtrasEvt::PinnedRooms {
            request: Some(request),
            rooms: self.stored.clone(),
        }));
    }
}

impl PageView for PinnedRoomsPage {
    /// The space bar's column of pinned rooms, in the bar's width. Nothing when there is none.
    fn view(&self) -> Element<'_, PageMsg> {
        let slot: Element<'_, Message> = match pinned_rooms::view(&self.state) {
            Some(element) => element,
            None => column![].into(),
        };
        container(slot.map(PageMsg::new))
            .width(Length::Fixed(BAR_WIDTH))
            .into()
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
    use lattice_core::api::RoomId;

    use super::*;
    use crate::harness;
    use ui::screens::extras::Intent;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn off_shows_no_pinned_room() {
        let out = dump("off");
        assert!(!out.contains("General"), "{out}");
        assert!(!out.contains("Room 01"), "{out}");
    }

    #[test]
    fn empty_shows_no_pinned_room() {
        let out = dump("empty");
        assert!(!out.contains("General"), "{out}");
        assert!(!out.contains("Room 01"), "{out}");
    }

    #[test]
    fn some_shows_each_room_with_its_badge() {
        let out = dump("some");
        for name in ["General", "Design", "Ops alerts"] {
            assert!(out.contains(name), "{name} missing from:\n{out}");
        }
        assert!(out.contains("\"5\""), "{out}");
        assert!(out.contains("\"2\""), "{out}");
        assert!(
            !out.contains("\"12\""),
            "mentions hide the unread count:\n{out}"
        );
    }

    #[test]
    fn many_caps_the_badge_at_999_plus() {
        let out = dump("many");
        assert!(out.contains("Room 01"), "{out}");
        assert!(out.contains("Room 12"), "{out}");
        assert!(out.contains("999+"), "{out}");
    }

    #[test]
    fn click_queues_open_room_intent() {
        let mut page = new_page("some");
        let _ = page
            .state
            .update(Message::OpenPinnedRoom(RoomId::from("!design:example.org")));
        assert_eq!(
            page.state.take_intents(),
            vec![Intent::OpenRoom(RoomId::from("!design:example.org"))]
        );
    }

    #[test]
    fn unpin_removes_the_room_and_queues_the_command() {
        let mut page = build("some");
        let msg = PageMsg::new(Message::UnpinRoom(RoomId::from("!design:example.org")));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("UnpinRoom") && line.contains("!design:example.org")),
            "{log:?}"
        );
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(!out.contains("Design"), "{out}");
        assert!(out.contains("General"), "{out}");
    }

    #[test]
    fn stored_rooms_are_listed_in_pin_order() {
        let page = new_page("some");
        let names: Vec<&str> = page
            .state
            .pinned_rooms()
            .iter()
            .map(|pinned: &PinnedRoom| pinned.name.as_str())
            .collect();
        assert_eq!(names, ["General", "Design", "Ops alerts"]);
    }
}
