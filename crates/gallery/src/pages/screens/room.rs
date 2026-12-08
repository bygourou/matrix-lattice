//! Gallery page of the room view (W6, task 6.4a). The page keeps the room state: it opens the
//! fixture's room and feeds it the events, then applies the messages of the view to it. The
//! commands and intents the state queues are logged. Fixtures are plain `lattice_core::api`
//! data; no network.

use iced::Element;
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::timeline::{EventKey, TimelineCmd, TimelineEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, EventId, ListDiff, RoomId};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::room::home;
use ui::screens::room::live_share::Banner as LiveShareBanner;
use ui::screens::room::{Message as RoomMessage, State, actions, jump, tiles};

use crate::fixtures::screens::auth;
use crate::fixtures::screens::room as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// Rows of the timeline in the `typing` fixture, so that the typing line shows in the dump.
const TYPING_ROWS: usize = 4;

/// The display name of the `no_room_long_name` fixture: far longer than the greeting line.
const LONG_NAME: &str =
    "Maximilian Alexander Konstantin Van Der Berg-Hohenstaufen of the Lattice Testing Collective";

/// The page, with fixtures `no_room` (nothing open: the home page, logged out), `no_room_profile`
/// (the home page with a session and a display name: "Welcome Alice Martin", F64a), `no_room_no_name`
/// (the same session without a display name: "Welcome alice"), `no_room_long_name` (the same
/// session with a very long display name), `default` (the joined room
/// with its timeline),`typing` (the same, with two users typing), `long` (a joined room with a very long
/// name and many users typing), `invite` (the invite to a room, with its preview),
/// `invite_loading` (the invite, its preview still pending), `invite_error` (the invite, its
/// preview failed), `left` (a room we left, with the Join button) and `replaced` (the joined room
/// with its tombstone and the banner to the room that replaced it), and `date_entry_invalid` (the
/// joined room with the jump-to-date dialog open, and a day refused with its error line, F34b),
/// and `date_entry_empty` (the same dialog, empty and without an error line), and `focused` (the
/// joined room after a jump to an event above the live end: the event is highlighted and the
/// "Jump to present" button shows, F27), and `unread` (the joined room with unread messages and
/// no read marker loaded: the "Jump to first unread message" button shows, F38c), and `sharing`
/// (the joined room with the bar of the live share the user runs: its line and its Stop button,
/// W10 M5d) and `sharing_error` (the same bar, its last position failed).
pub fn page() -> Page {
    Page {
        name: "room",
        fixtures: &[
            "no_room",
            "no_room_profile",
            "no_room_no_name",
            "no_room_long_name",
            "default",
            "typing",
            "long",
            "invite",
            "invite_loading",
            "invite_error",
            "left",
            "replaced",
            "date_entry_invalid",
            "date_entry_empty",
            "focused",
            "unread",
            "sharing",
            "sharing_error",
            "react_picker",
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
        "focused" => {
            state.open(fixtures::joined_room());
            // The event is not loaded yet: the jump asks the core to focus on it, the core
            // answers, then the timeline carries the event (the order of a real jump).
            let _ = state.on_diff(ListDiff::Reset(fixtures::timeline_tail(TYPING_ROWS)));
            let room = RoomId::from(fixtures::ROOM_ID);
            let _ = state.jump_to(room.clone(), EventId::from(fixtures::JUMP_EVENT));
            let request = state
                .take_outbox()
                .into_iter()
                .find_map(|command| match command {
                    Command::Timeline(TimelineCmd::Focus { request, .. }) => Some(request),
                    _ => None,
                });
            if let Some(request) = request {
                let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused { request, room }));
            }
            let _ = state.on_diff(ListDiff::Reset(fixtures::timeline()));
        }
        "unread" => {
            state.open(fixtures::unread_room());
            let _ = state.on_diff(ListDiff::Reset(fixtures::timeline_without_marker()));
        }
        "sharing" | "sharing_error" => {
            state.open(fixtures::joined_room());
            let _ = state.on_diff(ListDiff::Reset(fixtures::timeline()));
            state.set_live_share(Some(LiveShareBanner {
                error: fixture == "sharing_error",
            }));
        }
        "no_room_profile" | "no_room_no_name" | "no_room_long_name" => {
            // The session the home page greets: the account, and the display name read from the
            // profile (none in `no_room_no_name`, so the localpart shows).
            let name = match fixture {
                "no_room_profile" => Some("Alice Martin"),
                "no_room_long_name" => Some(LONG_NAME),
                _ => None,
            };
            state.set_me(Some(home::Me {
                user_id: auth::account().user_id,
                name: name.map(str::to_owned),
                avatar: None,
            }));
        }
        "left" => state.open(fixtures::left_room()),
        "date_entry_empty" | "date_entry_invalid" => {
            state.open(fixtures::joined_room());
            let _ = state.on_diff(ListDiff::Reset(fixtures::timeline()));
            let _ = state.update(RoomMessage::Tile(tiles::Message::Jump(jump::Choice::Date)));
            if fixture == "date_entry_invalid" {
                let _ = state.update(RoomMessage::Date(jump::Message::Input(
                    "2026-02-30".to_owned(),
                )));
                let _ = state.update(RoomMessage::Date(jump::Message::Submit));
            }
        }
        "react_picker" => {
            state.open(fixtures::joined_room());
            let _ = state.on_diff(ListDiff::Reset(fixtures::timeline()));
            let _ = state.update(RoomMessage::Action(actions::Message::ReactMore(
                react_target(),
            )));
        }
        "replaced" => {
            state.open(fixtures::joined_room());
            let mut rows = fixtures::timeline();
            rows.push(fixtures::tombstone());
            let _ = state.on_diff(ListDiff::Reset(rows));
        }
        _ => {}
    }
    // The answers take the outbox, so their commands are logged here, before the page drains it.
    let log = if fixture == "replaced" {
        answer_successors(&mut state)
    } else {
        Vec::new()
    };
    let mut page = RoomPage {
        state,
        ext: Extensions::new(),
        extras: extras::State::default(),
        call: call::State,
        log,
    };
    page.drain();
    Box::new(page)
}

/// The React button of the message "Nice. I'll check the contrast of the badges." (`$8`), which is
/// in view at the default scroll, so its bar and picker are drawn.
fn react_target() -> actions::Target {
    actions::Target {
        room: RoomId::from(fixtures::ROOM_ID),
        key: EventKey::Remote(EventId::from("$8")),
    }
}

/// Answers every successor request the room queued with the fixture's successor, and returns the
/// log lines of the commands taken. The requests superseded by a later one are answered too: the
/// room ignores them.
fn answer_successors(state: &mut State) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Command::Rooms(RoomsCmd::GetSuccessor { request, room }) = command {
            let _ = state.on_event(&Event::Rooms(RoomsEvt::Successor {
                request,
                room,
                successor: Some(fixtures::successor()),
            }));
        }
    }
    log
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
            .view(
                &self.ext,
                &ctx,
                iced::widget::Column::new().into(),
                false,
                None,
            )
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

    /// The whole tree of `fixture`, with no cap: the date dialog is drawn after the timeline,
    /// past the default cap.
    fn dump_uncapped(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(!out.is_empty(), "{fixture} drew nothing");
        }
    }

    #[test]
    fn no_room_shows_the_home_page() {
        let out = dump("no_room");
        assert!(out.contains("Welcome to Lattice"), "{out}");
        assert!(out.contains("Own your conversations."), "{out}");
        assert!(out.contains("Send a Direct Message"), "{out}");
        assert!(out.contains("Explore Public Rooms"), "{out}");
        assert!(out.contains("Create a Group Chat"), "{out}");
    }

    #[test]
    fn no_room_profile_greets_the_display_name() {
        let out = dump("no_room_profile");
        assert!(out.contains("Welcome Alice Martin"), "{out}");
        assert!(!out.contains("Welcome to Lattice"), "{out}");
    }

    #[test]
    fn no_room_no_name_greets_the_localpart() {
        let out = dump("no_room_no_name");
        assert!(out.contains("Welcome alice"), "{out}");
        assert!(!out.contains("Welcome to Lattice"), "{out}");
    }

    #[test]
    fn no_room_long_name_greets_the_whole_long_name() {
        let out = dump("no_room_long_name");
        assert!(out.contains("Welcome Maximilian Alexander"), "{out}");
        assert!(!out.contains("Welcome to Lattice"), "{out}");
    }

    #[test]
    fn home_buttons_log_the_compose_intents() {
        let mut page = build("no_room");
        let _ = page.take_log();
        for (message, intent) in [
            (RoomMessage::StartChat, "intent: StartChat"),
            (RoomMessage::ExploreRooms, "intent: ExploreRooms"),
            (RoomMessage::NewRoom, "intent: NewRoom"),
        ] {
            page.update(&PageMsg::new(Msg::Room(message)));
            let log = page.take_log();
            assert_eq!(log, [intent.to_owned()], "{log:?}");
        }
    }

    #[test]
    fn sharing_shows_the_bar_with_its_stop_button() {
        let out = dump("sharing");
        for expected in ["You are sharing your live location", "Stop"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert!(!out.contains("Live location error"), "{out}");
    }

    #[test]
    fn sharing_error_shows_the_error_in_the_bar() {
        let out = dump("sharing_error");
        for expected in ["Live location error", "Stop"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert!(!out.contains("You are sharing your live location"), "{out}");
    }

    #[test]
    fn tile_stop_logs_the_stop_intent() {
        let mut page = build("sharing");
        let _ = page.take_log();
        page.update(&PageMsg::new(Msg::Room(RoomMessage::Tile(
            tiles::Message::StopLiveLocation,
        ))));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.starts_with("intent: StopLiveLocation(")),
            "{log:?}"
        );
    }

    #[test]
    fn sharing_stop_logs_the_stop_intent() {
        let mut page = build("sharing");
        let _ = page.take_log();
        page.update(&PageMsg::new(Msg::Room(RoomMessage::StopLiveLocation)));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.starts_with("intent: StopLiveLocation(")),
            "{log:?}"
        );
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
    fn date_entry_invalid_shows_the_dialog_and_its_error() {
        let out = dump_uncapped("date_entry_invalid");
        assert!(out.contains("Jump to date"), "{out}");
        assert!(out.contains("Enter a date as YYYY-MM-DD."), "{out}");
    }

    #[test]
    fn date_entry_empty_shows_the_dialog_without_an_error() {
        let out = dump_uncapped("date_entry_empty");
        assert!(out.contains("Jump to date"), "{out}");
        assert!(out.contains("YYYY-MM-DD"), "{out}");
        assert!(!out.contains("Enter a date as YYYY-MM-DD."), "{out}");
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
    fn focused_shows_the_present_button_and_the_focused_event() {
        let out = dump_uncapped("focused");
        assert!(out.contains("Jump to present"), "{out}");
        assert!(out.contains("Does the room list still fit"), "{out}");
    }

    #[test]
    fn unread_without_marker_shows_the_jump_to_unread_button() {
        let out = dump_uncapped("unread");
        assert!(out.contains("Jump to first unread message"), "{out}");
    }

    #[test]
    fn live_timeline_has_no_present_button() {
        let out = dump_uncapped("default");
        assert!(!out.contains("Jump to present"), "{out}");
    }

    #[test]
    fn left_contains_join() {
        let out = dump("left");
        assert!(out.contains("Join"), "{out}");
    }

    #[test]
    fn left_offers_forget_room() {
        let out = dump("left");
        assert!(out.contains("Forget room"), "{out}");
    }

    #[test]
    fn replaced_shows_the_banner_to_the_new_room() {
        let out = dump("replaced");
        assert!(
            out.contains("This room was replaced by an upgrade."),
            "{out}"
        );
        assert!(out.contains("Go to the new room"), "{out}");
    }

    #[test]
    fn replaced_asks_for_the_successor() {
        let mut page = build("replaced");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("GetSuccessor")),
            "{log:?}"
        );
    }

    #[test]
    fn replaced_banner_link_opens_the_new_room() {
        let mut page = build("replaced");
        let _ = page.take_log();
        page.update(&PageMsg::new(Msg::Room(RoomMessage::OpenSuccessor)));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("https://matrix.to/#/!design-v11:lattice.test")),
            "{log:?}"
        );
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

    /// Presses the React button of [`react_target`], as the room view sends it.
    fn press_react(page: &mut dyn PageView) {
        page.update(&PageMsg::new(Msg::Room(RoomMessage::Action(
            actions::Message::ReactMore(react_target()),
        ))));
    }

    #[test]
    fn react_opens_the_picker_as_a_popover_not_a_dialog() {
        let mut page = build("default");
        press_react(page.as_mut());
        let out = harness::transcript_capped(page.as_mut(), None, 0).expect("dump");
        // The search field's placeholder is not dumped (a text input dumps its value), so the
        // footer hint stands for the picker.
        assert!(out.contains("Choose an emoji"), "{out}");
        assert!(!out.contains("Add reaction"), "{out}");
    }

    #[test]
    fn react_again_closes_the_picker() {
        let mut page = build("default");
        press_react(page.as_mut());
        press_react(page.as_mut());
        let out = harness::transcript_capped(page.as_mut(), None, 0).expect("dump");
        assert!(!out.contains("Choose an emoji"), "{out}");
    }
}
