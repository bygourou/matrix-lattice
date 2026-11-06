//! Gallery page of the room view (W6, task 6.4a). The page keeps the room state: it opens the
//! fixture's room and feeds it the events, then applies the messages of the view to it. The
//! commands and intents the state queues are logged. Fixtures are plain `lattice_core::api`
//! data; no network.

use iced::Element;
use lattice_core::api::rooms::RoomsEvt;
use lattice_core::api::timeline::TimelineEvt;
use lattice_core::api::{Area, Command, ErrorKind, Event, ListDiff, RoomId};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::room::{Message as RoomMessage, State};

use crate::fixtures::screens::room as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// Rows of the timeline in the `typing` fixture, so that the typing line shows in the dump.
const TYPING_ROWS: usize = 4;

/// The page, with fixtures `no_room` (nothing open), `default` (the joined room with its
/// timeline), `typing` (the same, with two users typing), `long` (a joined room with a very long
/// name and many users typing), `invite` (the invite to a room, with its preview),
/// `invite_loading` (the invite, its preview still pending), `invite_error` (the invite, its
/// preview failed) and `left` (a room we left, with the Join button).
pub fn page() -> Page {
    Page {
        name: "room",
        fixtures: &[
            "no_room",
            "default",
            "typing",
            "long",
            "invite",
            "invite_loading",
            "invite_error",
            "left",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    match fixture {
        "default" | "typing" => {
            state.open(fixtures::joined_room());
            let rows = if fixture == "typing" {
                fixtures::timeline_tail(TYPING_ROWS)
            } else {
                fixtures::timeline()
            };
            let _ = state.on_diff(ListDiff::Reset(rows));
            if fixture == "typing" {
                let _ = state.on_event(&Event::Timeline(TimelineEvt::Typing {
                    room: RoomId::from(fixtures::ROOM_ID),
                    users: fixtures::typing_users(),
                }));
            }
        }
        "long" => {
            state.open(fixtures::long_room());
            let _ = state.on_diff(ListDiff::Reset(fixtures::timeline_tail(TYPING_ROWS)));
            let _ = state.on_event(&Event::Timeline(TimelineEvt::Typing {
                room: RoomId::from(fixtures::ROOM_ID),
                users: fixtures::many_typers(),
            }));
        }
        "invite" | "invite_loading" | "invite_error" => {
            state.open(fixtures::invited_room());
            let request = state
                .take_outbox()
                .into_iter()
                .find_map(|command| match command {
                    Command::Rooms(lattice_core::api::RoomsCmd::GetInvitePreview {
                        request,
                        ..
                    }) => Some(request),
                    _ => None,
                });
            if let Some(request) = request {
                let _ = match fixture {
                    "invite" => state.on_event(&Event::Rooms(RoomsEvt::InvitePreview {
                        request,
                        preview: fixtures::invite_preview(),
                    })),
                    "invite_error" => state.on_event(&Event::Error {
                        area: Area::Rooms,
                        request: Some(request),
                        kind: ErrorKind::Network,
                    }),
                    _ => iced::Task::none(),
                };
            }
        }
        "left" => state.open(fixtures::left_room()),
        _ => {}
    }
    let mut page = RoomPage {
        state,
        ext: Extensions::new(),
        extras: extras::State,
        call: call::State,
        log: Vec::new(),
    };
    page.drain();
    Box::new(page)
}

/// The page: the room state, and the log of the commands and intents it queues.
struct RoomPage {
    state: State,
    ext: Extensions,
    extras: extras::State,
    call: call::State,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

/// The messages of the page: the room's own, and the others the view can send (none here).
#[derive(Debug, Clone)]
enum Msg {
    Room(RoomMessage),
    Other,
}

impl RoomPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            self.log.push(format!("intent: {intent:?}"));
        }
    }
}

impl PageView for RoomPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        self.state
            .view(&self.ext, &ctx, iced::widget::Column::new().into())
            .map(map_message)
    }

    /// Applies a room message. The task it returns is not run (the gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Room(message)) = msg.downcast::<Msg>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        self.drain();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

/// Turns an app message of the page into a page message.
fn map_message(message: app::Message) -> PageMsg {
    match message {
        app::Message::Room(message) => PageMsg::new(Msg::Room(message)),
        _ => PageMsg::new(Msg::Other),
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
    fn default_contains_the_room_name() {
        let out = dump("default");
        assert!(out.contains(fixtures::ROOM_NAME), "{out}");
    }

    #[test]
    fn typing_shows_the_typing_line() {
        let out = dump("typing");
        assert!(out.contains("are typing"), "{out}");
    }

    #[test]
    fn long_shows_the_others_typing() {
        let out = dump("long");
        assert!(out.contains("others are typing"), "{out}");
    }

    #[test]
    fn invite_contains_accept() {
        let out = dump("invite");
        assert!(out.contains("Accept"), "{out}");
    }

    #[test]
    fn invite_loading_shows_the_loading_line() {
        let out = dump("invite_loading");
        assert!(out.contains("Loading the invite"), "{out}");
    }

    #[test]
    fn invite_error_shows_the_error_line() {
        let out = dump("invite_error");
        assert!(out.contains("Could not load this invite."), "{out}");
    }

    #[test]
    fn left_contains_join() {
        let out = dump("left");
        assert!(out.contains("Join"), "{out}");
    }

    #[test]
    fn opening_the_joined_room_logs_the_typing_watch() {
        let mut page = build("default");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("WatchTyping")),
            "{log:?}"
        );
    }
}
