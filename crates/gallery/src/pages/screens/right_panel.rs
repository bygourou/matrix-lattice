//! Gallery page of the right panel (W6, task 6.7a). The page keeps the panel state: it opens the
//! fixture's room, feeds it the members, then applies the messages of the view to it. The
//! commands and intents the state queues are logged. Fixtures are plain `lattice_core::api`
//! data; no network.

use iced::Element;
use lattice_core::api::{Area, Command, ErrorKind, Event, ListDiff, RoomsCmd};
use ui::screens::right_panel::{Intent as PanelIntent, Message as PanelMessage, State};

use crate::fixtures::screens::right_panel as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `summary` (the room summary), `no_room` (nothing open), `long` (a
/// very long room name), `no_summary` (the room id only, no summary yet), `loading` (the summary,
/// the member list not loaded yet), `people` (the people list), `filter` (the list filtered to
/// Bob), `no_matches` (the filter matches nobody), `member` (Carol's info, Bob may remove and
/// ban), `member_no_power` (Bob's info, we have no power), `member_invited` (Dave, invited),
/// `self` (Bob's own info, no message or verify) and `error` (Carol's info, after a remove that
/// failed).
pub fn page() -> Page {
    Page {
        name: "right_panel",
        fixtures: &[
            "summary",
            "no_room",
            "long",
            "no_summary",
            "loading",
            "people",
            "filter",
            "no_matches",
            "member",
            "member_no_power",
            "member_invited",
            "self",
            "error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    let (room_id, summary) = match fixture {
        "no_room" => (None, None),
        "long" => (Some(fixtures::room_id()), Some(fixtures::long_room())),
        "no_summary" => (Some(fixtures::room_id()), None),
        _ => (Some(fixtures::room_id()), Some(fixtures::room())),
    };
    state.set_room(room_id, summary);
    if fixture != "loading" {
        state.on_members(ListDiff::Reset(fixtures::members()));
    }
    state.set_own_user(Some(fixtures::user(fixtures::BOB)));
    match fixture {
        "people" => {
            let _ = state.update(PanelMessage::OpenPeople);
        }
        "filter" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::Filter("bo".to_owned()));
        }
        "no_matches" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::Filter("zzz".to_owned()));
        }
        "member" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::CAROL)));
        }
        "member_no_power" => {
            state.set_own_user(Some(fixtures::user(fixtures::CAROL)));
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::BOB)));
        }
        "member_invited" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::DAVE)));
        }
        "self" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::BOB)));
        }
        "error" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::CAROL)));
            let _ = state.update(PanelMessage::Kick(fixtures::user(fixtures::CAROL)));
            let request = state
                .take_outbox()
                .into_iter()
                .find_map(|command| match command {
                    Command::Rooms(RoomsCmd::KickUser { request, .. }) => Some(request),
                    _ => None,
                });
            if let Some(request) = request {
                state.on_event(&Event::Error {
                    area: Area::Rooms,
                    request: Some(request),
                    kind: ErrorKind::Network,
                });
            }
        }
        _ => {}
    }
    let mut page = PanelPage {
        state,
        log: Vec::new(),
    };
    page.drain();
    Box::new(page)
}

/// The page: the panel state, and the log of the commands and intents it queues.
struct PanelPage {
    state: State,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

/// The messages of the page: the panel's own.
#[derive(Debug, Clone)]
enum Msg {
    Panel(PanelMessage),
}

impl PanelPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            let line = match intent {
                PanelIntent::Invite(room) => format!("intent: invite {}", room.as_str()),
                PanelIntent::Verify(user) => format!("intent: verify {}", user.as_str()),
            };
            self.log.push(line);
        }
    }
}

impl PageView for PanelPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state
            .view()
            .map(|message| PageMsg::new(Msg::Panel(message)))
    }

    /// Applies one of the panel's messages. The task it returns is not run (the gallery has no
    /// runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Panel(message)) = msg.downcast::<Msg>() else {
            return;
        };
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
    fn summary_contains_the_room_name_and_topic() {
        let out = dump("summary");
        assert!(out.contains(fixtures::ROOM_NAME), "{out}");
        assert!(out.contains(fixtures::TOPIC), "{out}");
        assert!(out.contains("3 members"), "{out}");
    }

    #[test]
    fn no_room_says_no_room() {
        let out = dump("no_room");
        assert!(out.contains("No room selected"), "{out}");
    }

    #[test]
    fn no_summary_shows_the_room_id_as_the_name() {
        let out = dump("no_summary");
        assert!(out.contains(fixtures::ROOM_ID), "{out}");
        assert!(!out.contains(fixtures::TOPIC), "{out}");
        assert!(!out.contains("Invite"), "{out}");
    }

    #[test]
    fn loading_hides_the_member_count() {
        let out = dump("loading");
        assert!(out.contains("People"), "{out}");
        assert!(!out.contains("members"), "{out}");
        assert!(!out.contains("1 member"), "{out}");
    }

    #[test]
    fn people_lists_joined_then_invited_and_hides_banned() {
        let out = dump("people");
        assert!(out.contains("Alice"), "{out}");
        assert!(out.contains("Dave"), "{out}");
        assert!(!out.contains("Erin"), "{out}");
        let alice = out.find("Alice").expect("Alice is listed");
        let dave = out.find("Dave").expect("Dave is listed");
        assert!(alice < dave, "{out}");
    }

    #[test]
    fn filter_keeps_the_matching_rows() {
        let out = dump("filter");
        assert!(out.contains("Bob"), "{out}");
        assert!(!out.contains("Alice"), "{out}");
    }

    #[test]
    fn no_matches_says_so() {
        let out = dump("no_matches");
        assert!(out.contains("No one matches this filter"), "{out}");
    }

    #[test]
    fn member_with_power_shows_remove_and_ban() {
        let out = dump("member");
        assert!(out.contains("Remove from room"), "{out}");
        assert!(out.contains("Ban from room"), "{out}");
    }

    #[test]
    fn member_shows_message_and_verify() {
        let out = dump("member");
        assert!(out.contains("Send message"), "{out}");
        assert!(out.contains("Verify"), "{out}");
    }

    #[test]
    fn self_hides_send_message_and_verify() {
        let out = dump("self");
        assert!(out.contains("Bob"), "{out}");
        assert!(!out.contains("Send message"), "{out}");
        assert!(!out.contains("Verify"), "{out}");
    }

    #[test]
    fn member_without_power_hides_remove_and_ban() {
        let out = dump("member_no_power");
        assert!(!out.contains("Remove from room"), "{out}");
        assert!(!out.contains("Ban from room"), "{out}");
    }

    #[test]
    fn member_invited_has_no_message_action() {
        let out = dump("member_invited");
        assert!(!out.contains("Send message"), "{out}");
    }

    #[test]
    fn error_says_the_action_failed() {
        let out = dump("error");
        assert!(out.contains("The action failed"), "{out}");
    }
}
