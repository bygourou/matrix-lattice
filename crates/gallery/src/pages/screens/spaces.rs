//! Gallery page of the space bar and the explore page (W6, task 6.9a). The page keeps the spaces
//! state: it feeds the fixture's spaces and hierarchy, opens the menu or the explore page the
//! fixture shows, and applies the messages of the view to it. It draws the explore page while one
//! is open, the bar otherwise (as the app does). The commands and intents the state queues are
//! logged. Fixtures are plain `lattice_core::api` data; no network.

use iced::{Element, Point};
use lattice_core::api::rooms::RoomsCmd;
use lattice_core::api::{Area, Command, ErrorKind, Event, ListDiff, RoomId};
use ui::app;
use ui::screens::spaces::{Intent, Message, State};

use crate::fixtures::screens::spaces as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `bar_home` (the joined spaces, Home selected), `bar_selected` (a space
/// selected and expanded), `bar_badges` (unread counts), `bar_empty` (no joined space), `bar_long`
/// (twelve spaces with long names), `menu` (the context menu of a space), `leave_confirm` (the
/// question before leaving a space), `explore` (the hierarchy loaded), `explore_loading` (no answer
/// yet), `explore_empty` (the hierarchy holds only the space) and `explore_join_failed` (a join
/// failed).
pub fn page() -> Page {
    Page {
        name: "spaces",
        fixtures: &[
            "bar_home",
            "bar_selected",
            "bar_badges",
            "bar_empty",
            "bar_long",
            "menu",
            "leave_confirm",
            "explore",
            "explore_loading",
            "explore_empty",
            "explore_join_failed",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    match fixture {
        "bar_empty" => {}
        "bar_badges" => state.on_spaces(ListDiff::Reset(fixtures::spaces(true))),
        "bar_long" => state.on_spaces(ListDiff::Reset(fixtures::long_spaces())),
        _ => state.on_spaces(ListDiff::Reset(fixtures::spaces(false))),
    }
    let work = RoomId::from(fixtures::WORK_ID);
    match fixture {
        "bar_selected" => {
            let _ = state.update(Message::ToggleExpand(work));
            let _ = state.update(Message::SelectSpace(RoomId::from(fixtures::OPEN_ID)));
        }
        "menu" => {
            let _ = state.update(Message::OpenMenu(Some(work), Point::new(120.0, 80.0)));
        }
        "leave_confirm" => {
            let _ = state.update(Message::Leave(work));
        }
        "explore" | "explore_loading" | "explore_empty" | "explore_join_failed" => {
            let _ = state.update(Message::Explore(work.clone()));
            let children = if fixture == "explore_empty" {
                fixtures::work_children().into_iter().take(1).collect()
            } else {
                fixtures::work_children()
            };
            if fixture != "explore_loading" {
                state.on_children(&work, ListDiff::Reset(children));
            }
            if fixture == "explore_join_failed" {
                let _ = state.update(Message::Join(RoomId::from(fixtures::RANDOM_ID)));
                let request = state
                    .take_outbox()
                    .into_iter()
                    .find_map(|command| match command {
                        Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => Some(request),
                        _ => None,
                    });
                if let Some(request) = request {
                    state.on_event(&Event::Error {
                        area: Area::Rooms,
                        request: Some(request),
                        kind: ErrorKind::Forbidden,
                    });
                }
            }
        }
        _ => {}
    }
    let mut page = SpacesPage {
        state,
        log: Vec::new(),
    };
    page.drain();
    Box::new(page)
}

/// The page: the spaces state, and the log of the commands and intents it queues.
struct SpacesPage {
    state: State,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl SpacesPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            let line = match intent {
                Intent::Explore(space) => format!("intent: explore {}", space.as_str()),
                Intent::CloseExplore => "intent: close explore".to_owned(),
                Intent::OpenRoom(room) => format!("intent: open {}", room.as_str()),
                Intent::OpenSettings(space) => format!("intent: settings {}", space.as_str()),
            };
            self.log.push(line);
        }
    }
}

impl PageView for SpacesPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let element: Element<'_, Message> = if self.state.explored().is_some() {
            self.state.view_explore()
        } else {
            self.state.view_bar()
        };
        element.map(app::Message::Spaces).map(PageMsg::new)
    }

    /// Applies one of the spaces messages and logs it. The task it returns is not run (the
    /// gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::Spaces(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        self.log.push(format!("spaces: {message:?}"));
        let _ = self.state.update(message.clone());
        self.drain();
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
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(!out.is_empty(), "{fixture} drew nothing");
        }
    }

    #[test]
    fn home_shows_the_home_and_the_spaces() {
        // The bar draws avatars (initials) with the names in tooltips, which the dump leaves out.
        let out = dump("bar_home");
        assert!(out.contains("text \"W\""), "{out}");
        assert!(out.contains("text \"O\""), "{out}");
        assert!(!out.contains("text \"D\""), "{out}");
    }

    #[test]
    fn selecting_a_space_sends_its_scope() {
        let mut page = build("bar_selected");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("SetSpaceScope")),
            "{log:?}"
        );
    }

    #[test]
    fn menu_shows_the_space_actions() {
        let out = dump("menu");
        assert!(out.contains("Explore rooms"), "{out}");
        assert!(out.contains("Leave space"), "{out}");
    }

    #[test]
    fn leave_confirm_asks_before_leaving() {
        let out = dump("leave_confirm");
        assert!(out.contains("Leave Work?"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn confirm_leave_sends_the_leave_command() {
        let mut page = build("leave_confirm");
        page.take_log();
        page.update(&PageMsg::new(app::Message::Spaces(Message::ConfirmLeave)));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("cmd: Rooms(Leave")),
            "{log:?}"
        );
    }

    #[test]
    fn long_names_fill_the_bar() {
        // The names are in tooltips, which the dump leaves out: the twelve avatars show their
        // initial, "E", one per space.
        let out = dump("bar_long");
        assert_eq!(out.matches("text \"E\"").count(), 12, "{out}");
    }

    #[test]
    fn explore_lists_the_rooms_without_the_space() {
        let out = dump("explore");
        assert!(out.contains("General"), "{out}");
        assert!(out.contains("Random"), "{out}");
        assert!(out.contains("Join"), "{out}");
        assert!(!out.contains("Loading rooms"), "{out}");
    }

    #[test]
    fn explore_loading_says_the_rooms_are_loading() {
        let out = dump("explore_loading");
        assert!(out.contains("Loading rooms"), "{out}");
    }

    #[test]
    fn explore_empty_says_there_are_no_rooms() {
        let out = dump("explore_empty");
        assert!(out.contains("No rooms in this space."), "{out}");
        assert!(!out.contains("General"), "{out}");
    }

    #[test]
    fn explore_join_failed_says_the_join_failed() {
        let out = dump("explore_join_failed");
        assert!(
            out.contains("Could not join this room. Try again."),
            "{out}"
        );
    }

    #[test]
    fn explore_message_queues_the_explore_intent() {
        let mut page = build("bar_home");
        page.take_log();
        let msg = PageMsg::new(app::Message::Spaces(Message::Explore(RoomId::from(
            fixtures::WORK_ID,
        ))));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line == &format!("intent: explore {}", fixtures::WORK_ID)),
            "{log:?}"
        );
    }
}
