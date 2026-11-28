//! Gallery page of the scheduled messages dialog (W16.1): the open room's messages, a failed one,
//! a long one, and an action in flight. The page keeps the dialog state and the list; the commands
//! the dialog queues are logged and not answered, so an action stays in flight (the fixture `busy`
//! shows the Send now that waits). Fixture data is plain `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::timeline::{TextFormat, TextMessage};
use lattice_core::api::{
    Command, ErrorKind, RoomId, ScheduleMode, ScheduledId, ScheduledMessage, ScheduledState,
};
use ui::screens::dialogs::scheduled_list::{Message, State};

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (nothing scheduled in the room), `messages` (a pending message,
/// a failed one, a long one, and one in another room that is not listed) and `busy` (the first
/// message's Send now is queued and not answered yet).
pub fn page() -> Page {
    Page {
        name: "scheduled_list_dialog",
        fixtures: &["empty", "messages", "busy"],
        build,
    }
}

/// The room the dialog lists.
const ROOM: &str = "!design:lattice.test";

/// The time the fixtures are due at, in milliseconds since the Unix epoch.
const SEND_AT_MS: u64 = 1_780_401_600_000;

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.open(RoomId::from(ROOM), false);
    let items = match fixture {
        "empty" => Vec::new(),
        _ => items(),
    };
    let mut log = Vec::new();
    if fixture == "busy" {
        state.update(Message::SendNow(ScheduledId("txn_lunch".to_owned())));
        settle(&mut state, &mut log);
    }
    Box::new(ListPage { state, items, log })
}

/// The messages of the fixtures: two in the listed room, one long and failed, and one elsewhere.
fn items() -> Vec<ScheduledMessage> {
    vec![
        message("txn_lunch", ROOM, "Lunch at noon?", ScheduledState::Pending),
        message(
            "txn_notes",
            ROOM,
            "Meeting notes are in the shared folder",
            ScheduledState::Failed(ErrorKind::Forbidden),
        ),
        message(
            "txn_long",
            ROOM,
            &"A long message that keeps going, ".repeat(6),
            ScheduledState::Pending,
        ),
        message(
            "txn_other",
            "!other:lattice.test",
            "Not shown here",
            ScheduledState::Pending,
        ),
    ]
}

/// One scheduled message of the fixtures.
fn message(id: &str, room: &str, body: &str, state: ScheduledState) -> ScheduledMessage {
    ScheduledMessage {
        id: ScheduledId(id.to_owned()),
        room: RoomId::from(room),
        message: TextMessage {
            body: body.to_owned(),
            format: TextFormat::Plain,
            kind: Default::default(),
            emoticons: Vec::new(),
        },
        send_at_ms: SEND_AT_MS,
        mode: ScheduleMode::Local,
        state,
    }
}

/// Logs the commands the dialog queued, answering none of them.
fn settle(state: &mut State, log: &mut Vec<String>) {
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        debug_assert!(matches!(command, Command::Scheduled(_)));
    }
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log of
/// what the dialog asked and queued.
struct ListPage {
    state: State,
    /// Every room's messages, as the app holds them: the dialog lists the open room's.
    items: Vec<ScheduledMessage>,
    /// Commands since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for ListPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        ui::widgets::modal::modal(
            iced::widget::Space::new()
                .width(iced::Length::Fill)
                .height(BASE_HEIGHT)
                .into(),
            self.state.dialog(&self.items, PageMsg::new),
            None,
        )
    }

    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        settle(&mut self.state, &mut self.log);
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
    fn empty_fixture_says_nothing_is_scheduled() {
        let out = dump("empty");
        assert!(out.contains("Nothing is scheduled in this room."), "{out}");
    }

    #[test]
    fn messages_fixture_lists_the_room_and_not_the_others() {
        let out = dump("messages");
        for wanted in ["Lunch at noon?", "Could not send", "Send now", "Cancel"] {
            assert!(out.contains(wanted), "missing {wanted:?} in:\n{out}");
        }
        assert!(
            !out.contains("Not shown here"),
            "another room is listed:\n{out}"
        );
    }

    #[test]
    fn busy_fixture_renders_with_the_action_in_flight() {
        let out = dump("busy");
        assert!(out.contains("Lunch at noon?"), "{out}");
    }
}
