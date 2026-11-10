//! Gallery page of the Room list settings page (W10.5b1). The page keeps the screen state: its
//! messages (switches, page tabs) are applied to it, and the commands the screen queues are
//! answered by a fake core that keeps the features and the hidden sections, as the app would
//! answer them. Fixtures are plain `lattice_core::api` data; no network.

use std::collections::BTreeSet;

use iced::Element;
use lattice_core::api::extras::RoomListSection;
use lattice_core::api::{
    Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId,
};
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `default` (no section hidden), `some_hidden` (People and Latest
/// hidden) and `error` (the core refuses the change of a switch, which is shown reverted).
pub fn page() -> Page {
    Page {
        name: "extras_room_list_sections",
        fixtures: &["default", "some_hidden", "error"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(page_for(fixture))
}

/// The page of `fixture`, before the test or the dump uses it.
fn page_for(fixture: &str) -> RoomListSectionsPage {
    let mut page = RoomListSectionsPage {
        state: State::default(),
        features: fixtures::room_list_sections_on(),
        stored: BTreeSet::new(),
        fail_writes: false,
        log: Vec::new(),
    };
    match fixture {
        "some_hidden" => page.stored = fixtures::sections_some_hidden(),
        "error" => page.fail_writes = true,
        _ => {}
    }
    page.state.init();
    page.answer_outbox();
    // The page is chosen after the features are read, when its tab is listed.
    let _ = page
        .state
        .update(Message::SelectPage(SettingsPage::RoomListSections));
    if fixture == "error" {
        // The core refuses the change: the switch goes back to shown, with the failure line.
        let _ = page
            .state
            .update(Message::ToggleSection(RoomListSection::People, false));
        page.answer_outbox();
    }
    page
}

fn failure(request: RequestId) -> Event {
    Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct RoomListSectionsPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The hidden room list sections the fake core stores for the account.
    stored: BTreeSet<RoomListSection>,
    /// Whether the fake core refuses to change a section.
    fail_writes: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl RoomListSectionsPage {
    /// Answers the commands the screen queued, the way the core would, until none is left: a
    /// read gives the stored state, a change updates the stored set and answers with the set
    /// after the change, or fails. A failed change queues a refetch, answered in turn.
    fn answer_outbox(&mut self) {
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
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
                    ExtrasCmd::GetRoomListSections { request } => self.answer(request),
                    ExtrasCmd::SetRoomListSection { request, .. } if self.fail_writes => {
                        self.state.on_event(&failure(request));
                    }
                    ExtrasCmd::SetRoomListSection {
                        request,
                        section,
                        visible,
                    } => {
                        if visible {
                            self.stored.remove(&section);
                        } else {
                            self.stored.insert(section);
                        }
                        self.answer(request);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Sends the stored sections to the screen as the answer to `request`.
    fn answer(&mut self, request: RequestId) {
        self.state
            .on_event(&Event::Extras(ExtrasEvt::RoomListSections {
                request: Some(request),
                hidden: self.stored.iter().copied().collect(),
            }));
    }
}

impl PageView for RoomListSectionsPage {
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
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn default_lists_the_six_sections() {
        let out = dump("default");
        for label in [
            "Unreads", "People", "Rooms", "Mentions", "Invites", "Latest",
        ] {
            // The switches are named in the dump by their accessible label.
            let named = format!("label \"{label}\"");
            assert!(out.contains(&named), "{named} missing from:\n{out}");
        }
        assert!(!out.contains("Loading…"), "{out}");
        assert!(!out.contains("Could not save the change"), "{out}");
    }

    #[test]
    fn toggling_queues_the_command_and_the_switch_shows_off() {
        let mut page = page_for("default");
        let _ = page.take_log();
        let msg = PageMsg::new(Message::ToggleSection(RoomListSection::People, false));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("SetRoomListSection")
                && line.contains("People")
                && line.contains("visible: false")),
            "{log:?}"
        );
        assert!(!page.state.is_section_visible(RoomListSection::People));
        assert!(page.state.is_section_visible(RoomListSection::Rooms));
    }

    #[test]
    fn some_hidden_shows_the_stored_sections_off() {
        let page = page_for("some_hidden");
        assert!(!page.state.is_section_visible(RoomListSection::People));
        assert!(!page.state.is_section_visible(RoomListSection::Latest));
        assert!(page.state.is_section_visible(RoomListSection::Unreads));
    }

    #[test]
    fn error_shows_the_failure_line() {
        let out = dump("error");
        assert!(
            out.contains("Could not save the change. Try again."),
            "{out}"
        );
        assert!(out.contains("People"), "{out}");
    }
}
