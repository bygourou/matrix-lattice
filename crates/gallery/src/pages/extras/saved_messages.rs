//! Gallery page of the saved messages dialog (W10.9b). The page keeps the screen state: its
//! messages (search, Remove, Jump) are applied to it, and the commands the screen queues are
//! answered by a fake core that keeps the saved messages, as the app would answer them. The page
//! shows the dialog's body, as the app shows it in the modal. Fixtures are plain
//! `lattice_core::api` data; no network.

use std::collections::BTreeSet;

use iced::widget::container;
use iced::{Element, Length};
use lattice_core::api::extras::SavedMessage;
use lattice_core::api::{
    Area, Command, ErrorKind, Event, EventId, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, RoomId,
};
use ui::screens::extras::{Message, State, saved_messages};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// Width of the dialog's body, in logical pixels: the default width of a modal.
const DIALOG_WIDTH: f32 = 480.0;

/// The page, with fixtures `empty` (no saved message), `some` (3 messages, the third one with
/// several lines), `search` (the same, searched for "design") and `error` (a save the core
/// refuses: the failure line shows).
pub fn page() -> Page {
    Page {
        name: "extras_saved_messages",
        fixtures: &["empty", "some", "search", "error"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(new_page(fixture))
}

/// The page for `fixture`, with the screen set up as the app sets it after login.
fn new_page(fixture: &str) -> SavedMessagesPage {
    let mut page = SavedMessagesPage {
        state: State::default(),
        features: fixtures::save_message_on(),
        stored: fixtures::saved_some(),
        fail_writes: false,
        log: Vec::new(),
    };
    match fixture {
        "empty" => page.stored = fixtures::saved_none(),
        "error" => page.fail_writes = true,
        _ => {}
    }
    page.state.init();
    page.answer_outbox();
    match fixture {
        "search" => {
            let _ = page.state.update(Message::SavedSearch("design".to_owned()));
        }
        // A save the core refuses: the screen shows the failure and keeps the list.
        "error" => {
            let _ = page.state.update(Message::SaveMessage(
                RoomId::from("!ops:example.org"),
                EventId::from("$unsaved"),
            ));
        }
        _ => {}
    }
    page.answer_outbox();
    page
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct SavedMessagesPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The saved messages the fake core stores for the account, newest saved first.
    stored: Vec<SavedMessage>,
    /// Whether the fake core refuses the saves and removes.
    fail_writes: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl SavedMessagesPage {
    /// Answers the commands the screen queued, the way the core would: reads give the stored
    /// messages, a remove drops the message and answers with the list after the change. A save
    /// has no message to store here (the page has no room timeline), so it is answered with the
    /// stored list unchanged. When `fail_writes` is set, saves and removes are refused.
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
                ExtrasCmd::GetSavedMessages { request } => self.answer(request),
                ExtrasCmd::SaveMessage { request, .. } => {
                    if self.fail_writes {
                        self.refuse(request);
                    } else {
                        self.answer(request);
                    }
                }
                ExtrasCmd::RemoveSavedMessage {
                    request,
                    room,
                    event,
                } => {
                    if self.fail_writes {
                        self.refuse(request);
                    } else {
                        self.stored
                            .retain(|saved| saved.room != room || saved.event != event);
                        self.answer(request);
                    }
                }
                _ => {}
            }
        }
    }

    /// Sends the stored messages to the screen as the answer to `request`.
    fn answer(&mut self, request: RequestId) {
        self.state
            .on_event(&Event::Extras(ExtrasEvt::SavedMessages {
                request: Some(request),
                messages: self.stored.clone(),
            }));
    }

    /// Sends the core's refusal of `request` to the screen.
    fn refuse(&mut self, request: RequestId) {
        self.state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: ErrorKind::Network,
        });
    }
}

impl PageView for SavedMessagesPage {
    /// The dialog's body, in the modal's width.
    fn view(&self) -> Element<'_, PageMsg> {
        let body: Element<'_, Message> = saved_messages::view(&self.state);
        container(body.map(PageMsg::new))
            .width(Length::Fixed(DIALOG_WIDTH))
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
    use super::*;
    use crate::harness;
    use ui::screens::extras::Intent;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn empty_says_there_is_no_saved_message() {
        let out = dump("empty");
        assert!(out.contains("No saved messages."), "{out}");
        assert!(!out.contains("Jump"), "{out}");
    }

    #[test]
    fn some_lists_each_message_with_its_jump_and_remove_buttons() {
        let out = dump("some");
        for name in ["Ines", "Marc", "Léa", "Design", "Ops alerts"] {
            assert!(out.contains(name), "{name} missing from:\n{out}");
        }
        assert!(out.contains("Moodboard is ready for review"), "{out}");
        assert!(out.contains("Jump"), "{out}");
        assert!(out.contains("Remove"), "{out}");
        assert!(!out.contains("No saved"), "{out}");
    }

    #[test]
    fn search_keeps_the_messages_that_match_on_room_or_body() {
        let out = dump("search");
        assert!(out.contains("Moodboard is ready for review"), "{out}");
        assert!(out.contains("Final design sent to the client"), "{out}");
        assert!(!out.contains("Weekly report"), "{out}");
        assert!(!out.contains("Léa"), "{out}");
    }

    #[test]
    fn a_search_with_no_match_says_so() {
        let mut page = new_page("some");
        let _ = page.state.update(Message::SavedSearch("zebra".to_owned()));
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("No saved message matches."), "{out}");
        assert!(!out.contains("Marc"), "{out}");
    }

    #[test]
    fn error_shows_the_failure_and_keeps_the_list() {
        let out = dump("error");
        assert!(out.contains("Could not update the saved messages"), "{out}");
        assert!(out.contains("Marc"), "{out}");
    }

    #[test]
    fn remove_queues_the_command_and_drops_the_row() {
        let mut page = build("some");
        let msg = PageMsg::new(Message::RemoveSavedMessage(
            RoomId::from("!general:example.org"),
            EventId::from("$final"),
        ));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("RemoveSavedMessage") && line.contains("$final")),
            "{log:?}"
        );
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(!out.contains("Final design sent"), "{out}");
        assert!(out.contains("Moodboard is ready for review"), "{out}");
    }

    #[test]
    fn jump_queues_a_jump_to_the_event() {
        let mut page = new_page("some");
        let _ = page.state.update(Message::JumpToSaved(
            RoomId::from("!general:example.org"),
            EventId::from("$final"),
        ));
        assert_eq!(
            page.state.take_intents(),
            vec![Intent::JumpToEvent {
                room: RoomId::from("!general:example.org"),
                event: EventId::from("$final"),
            }]
        );
    }
}
