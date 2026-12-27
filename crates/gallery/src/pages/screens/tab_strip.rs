//! Gallery page of the strip of the room tabs (17.13), over a line that stands for the room. Clicks
//! show and close tabs. Fixtures are plain data; no network.

use core_api::RoomId;
use iced::widget::{Space, column, container, text};
use iced::{Element, Length};
use ui::screens::tab_strip::{self, Message, Tab};
use ui::widgets::avatar;

use crate::registry::{Page, PageMsg, PageView};

/// Width of the room pane in a narrow window.
const NARROW: f32 = 420.0;

/// Width of a room pane with no place for the avatars of 10 tabs.
const TINY: f32 = 300.0;

/// The page, with fixtures `one`, `few`, `unread` (a count, a mention, a room marked unread), `long`
/// (long names), `many` (10 tabs, the names cut), `narrow` (10 tabs that show only their avatar),
/// `scroll` (not even the avatars fit, the last tab is shown), `loading` (rooms not known yet),
/// `home` (the home of a space covers the room: no tab is shown) and `streamer` (the names hidden).
pub fn page() -> Page {
    Page {
        name: "tab_strip",
        fixtures: &[
            "few", "one", "unread", "long", "many", "narrow", "scroll", "loading", "home",
            "streamer",
        ],
        build,
    }
}

/// What a fixture tab shows.
struct Room {
    id: RoomId,
    name: Option<String>,
    unread: u64,
    highlights: u64,
    marked_unread: bool,
}

fn room(id: usize, name: &str) -> Room {
    Room {
        id: RoomId::from(format!("!room{id}:lattice.test")),
        name: Some(name.to_owned()),
        unread: 0,
        highlights: 0,
        marked_unread: false,
    }
}

const NAMES: [&str; 10] = [
    "Design",
    "Alice",
    "Release 1.1",
    "Games 🎮",
    "Family",
    "Support",
    "Bob",
    "Matrix HQ",
    "Music",
    "Off topic",
];

fn rooms(fixture: &str) -> Vec<Room> {
    let first = |count: usize| {
        let names = NAMES.iter().take(count).enumerate();
        names.map(|(id, name)| room(id, name)).collect::<Vec<_>>()
    };
    match fixture {
        "one" => first(1),
        "unread" | "many" | "narrow" | "scroll" => {
            let mut rooms = first(if fixture == "unread" { 4 } else { 10 });
            rooms[1].unread = 3;
            rooms[2].unread = 1200;
            rooms[2].highlights = 2;
            rooms[3].marked_unread = true;
            rooms
        }
        "long" => vec![
            room(0, &"A room with a very long name ".repeat(4)),
            room(1, &"Averyveryverylongname".repeat(5)),
            Room {
                unread: 42,
                ..room(2, &"Another long name ".repeat(4))
            },
        ],
        "loading" => {
            let mut rooms = first(3);
            for room in &mut rooms {
                room.name = None;
            }
            rooms
        }
        _ => first(3),
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let rooms = rooms(fixture);
    Box::new(TabStripPage {
        shown: match fixture {
            "home" => None,
            "scroll" => Some(rooms.len() - 1),
            _ => Some(0),
        },
        rooms,
        width: match fixture {
            "narrow" => Length::Fixed(NARROW),
            "scroll" => Length::Fixed(TINY),
            _ => Length::Fill,
        },
        streamer: fixture == "streamer",
        log: Vec::new(),
    })
}

struct TabStripPage {
    rooms: Vec<Room>,
    shown: Option<usize>,
    width: Length,
    streamer: bool,
    log: Vec<String>,
}

impl PageView for TabStripPage {
    fn view(&self) -> Element<'_, PageMsg> {
        avatar::set_streamer_mode(self.streamer);
        let tabs = self.rooms.iter().map(|room| Tab {
            room: &room.id,
            name: room.name.as_deref(),
            avatar: None,
            unread: room.unread,
            highlights: room.highlights,
            marked_unread: room.marked_unread,
        });
        let strip = tab_strip::view(tabs.collect(), self.shown).map(PageMsg::new);
        let below = container(text("room")).padding(16);
        let page = column![strip, below, Space::new().height(Length::Fill)];
        container(page.width(self.width))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.log.push(format!("tab: {message:?}"));
        match message {
            Message::Show(room) => self.shown = self.rooms.iter().position(|tab| tab.id == *room),
            Message::Close(room) => {
                self.rooms.retain(|tab| tab.id != *room);
                self.shown = (!self.rooms.is_empty()).then_some(0);
            }
            // The shortcuts are the app's.
            Message::CloseShown | Message::Step(_) | Message::Nth(_) => {}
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
        // It turns the streamer mode off at its end, while no other render runs.
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(out.contains("room"), "{fixture}:\n{out}");
        }
    }

    #[test]
    fn the_tabs_say_what_is_unread() {
        let out = dump("unread");
        assert!(out.contains("Alice, 3 unread messages"), "{out}");
        assert!(out.contains("Games 🎮, unread"), "{out}");
        assert!(out.contains("Design, tab shown"), "{out}");
    }

    #[test]
    fn no_tab_is_shown_under_the_home_of_a_space() {
        let out = dump("home");
        assert!(out.contains("Design"), "{out}");
        assert!(!out.contains("tab shown"), "{out}");
    }

    #[test]
    fn streamer_mode_shows_no_name() {
        let out = dump("streamer");
        for name in &NAMES[..3] {
            assert!(!out.contains(name), "{name} shown in:\n{out}");
        }
    }
}
