//! Gallery page of the room preview dialog (F41a). The page keeps the dialog state: its messages
//! (Join, Close) are applied to it, and the join it queues is answered by a fake core, as the app
//! would answer it. Fixtures are plain data; no network.

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomPreviewInfo, RoomsCmd};
use lattice_core::api::{Area, Command, ErrorKind, Event, RoomId};
use ui::screens::dialogs::room_preview::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `joinable` (anyone can join: Join and Close), `joining` (Join pressed,
/// the core has not answered yet), `join_error` (the core refuses the join), `invite_only` (the
/// room needs an invite: Close only), `knock_only` (the room takes knock requests only: Close
/// only) and `long_content` (a very long name, alias and topic, with Join).
pub fn page() -> Page {
    Page {
        name: "room_preview",
        fixtures: &[
            "joinable",
            "joining",
            "join_error",
            "invite_only",
            "knock_only",
            "long_content",
        ],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The alias the link names, and the room it resolves to.
const ALIAS: &str = "#design:lattice.test";
const ROOM: &str = "!design:lattice.test";

/// A name, alias and topic longer than the dialog is wide, the topic in several paragraphs.
const LONG_NAME: &str =
    "Design review and the long-running planning group for every product team in the company";
const LONG_ALIAS: &str =
    "#design-review-and-the-long-running-planning-group-for-every-product-team:lattice.test";
const LONG_TOPIC: &str = "Weekly design sync, where the open questions of the month get settled.\n\nBring the mockups you want reviewed, the open issues you are stuck on, and the decisions you need from the other teams.\n\nNotes go in the room after each meeting, and the action items stay pinned in the topic until they are done.";

/// The answer to a join.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reply {
    /// The core is still joining: the answer does not come.
    Pending,
    /// The core refuses the join with an error.
    Refused,
}

fn reply(fixture: &str) -> Reply {
    match fixture {
        "join_error" => Reply::Refused,
        _ => Reply::Pending,
    }
}

/// The room the link names, as the core previews it for `fixture`.
fn preview(fixture: &str) -> RoomPreviewInfo {
    let mut info = RoomPreviewInfo {
        room: RoomId::from(ROOM),
        name: Some("Design review".to_owned()),
        topic: Some("Weekly design sync".to_owned()),
        alias: Some(ALIAS.to_owned()),
        avatar: None,
        member_count: Some(3),
        membership: None,
        can_join: !matches!(fixture, "invite_only" | "knock_only"),
        can_knock: fixture == "knock_only",
    };
    if fixture == "long_content" {
        info.name = Some(LONG_NAME.to_owned());
        info.alias = Some(LONG_ALIAS.to_owned());
        info.topic = Some(LONG_TOPIC.to_owned());
    }
    info
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let reply = reply(fixture);
    let info = preview(fixture);
    let alias = info.alias.clone().unwrap_or_default();
    let mut state = State::default();
    state.open(info, alias, vec!["lattice.test".to_owned()]);
    let log = match fixture {
        "joining" | "join_error" => {
            state.update(Message::Join);
            settle(&mut state, reply)
        }
        _ => Vec::new(),
    };
    Box::new(RoomPreviewPage { state, reply, log })
}

/// Answers the commands the dialog queued the way the core would, and returns their log.
fn settle(state: &mut State, reply: Reply) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Some(event) = answer(&command, reply) {
            state.on_event(&event);
        }
    }
    log
}

/// The core's answer to a command: only the join is answered.
fn answer(command: &Command, reply: Reply) -> Option<Event> {
    match command {
        Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => match reply {
            Reply::Pending => None,
            Reply::Refused => Some(Event::Error {
                area: Area::Rooms,
                request: Some(*request),
                kind: ErrorKind::Forbidden,
            }),
        },
        _ => None,
    }
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log
/// of its commands.
struct RoomPreviewPage {
    state: State,
    reply: Reply,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for RoomPreviewPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    /// Applies a dialog message, then answers the commands it queued and logs them.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        let log = settle(&mut self.state, self.reply);
        self.log.extend(log);
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    /// The whole tree of the page.
    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn joinable_fixture_shows_the_room_with_join_and_close() {
        let out = dump("joinable");
        for wanted in [
            "Room preview",
            "Design review",
            "#design:lattice.test",
            "Join",
            "Close",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("You need an invite"), "{out}");
    }

    #[test]
    fn joining_fixture_shows_the_join_in_flight() {
        let out = dump("joining");
        assert!(out.contains("Joining…"), "{out}");
        let mut page = build("joining");
        let log = page.take_log();
        assert!(log.iter().any(|line| line.contains("JoinRoom")), "{log:?}");
    }

    #[test]
    fn join_error_fixture_keeps_the_dialog_with_the_failure() {
        let out = dump("join_error");
        assert!(
            out.contains("Could not join this room. Try again."),
            "{out}"
        );
        assert!(out.contains("Room preview"), "{out}");
        assert!(!out.contains("Joining…"), "{out}");
    }

    #[test]
    fn invite_only_fixture_offers_close_only() {
        let out = dump("invite_only");
        assert!(
            out.contains("You need an invite to join this room."),
            "{out}"
        );
        assert!(out.contains("Close"), "{out}");
        assert!(!out.contains("Join"), "{out}");
    }

    #[test]
    fn knock_only_fixture_offers_close_only_with_the_knock_line() {
        let out = dump("knock_only");
        assert!(
            out.contains("This room only accepts requests to join, which Lattice can't send yet"),
            "{out}"
        );
        assert!(!out.contains("You need an invite"), "{out}");
        assert!(out.contains("Close"), "{out}");
        assert!(!out.contains("Join"), "{out}");
    }

    #[test]
    fn long_content_fixture_keeps_the_name_alias_topic_and_join() {
        let out = dump("long_content");
        for wanted in [
            LONG_NAME,
            LONG_ALIAS,
            "Bring the mockups you want reviewed",
            "Notes go in the room after each meeting",
            "Join",
            "Close",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }
}
