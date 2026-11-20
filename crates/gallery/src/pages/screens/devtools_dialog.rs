//! Gallery page of the developer tools dialog (F62b). The page keeps the dialog state: its
//! messages are applied to it, and the commands it queues are answered by a fake core, as the
//! app would answer them. Each fixture plays the messages that reach its screen. Fixtures are
//! plain data; no network. Light and dark are the `--theme` of the gallery.

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::rooms::{AccountDataSource, RoomsCmd, RoomsEvt, StateEventSource};
use lattice_core::api::{Area, Command, ErrorKind, Event, EventId, RequestId, RoomId};
use serde_json::{Value, json};
use ui::screens::dialogs::devtools::{Message, Scope, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `home`, `state_types` (a long list of types), `state_empty` (a room
/// without state events), `state_error` (the room state refused), `state_keys` (the keys of one
/// type, with the empty key), `event_json` (a long event), `send_error` (the send form with the
/// core's refusal), `sent_event` (the send form after the event was sent), `account_data` (the
/// list), `account_empty`, `account_error` (the list refused), `lookup_absent` (the type looked
/// up is not set), and `loading` (the answer to the room state never comes).
pub fn page() -> Page {
    Page {
        name: "devtools_dialog",
        fixtures: &[
            "home",
            "state_types",
            "state_empty",
            "state_error",
            "state_keys",
            "event_json",
            "send_error",
            "sent_event",
            "account_data",
            "account_empty",
            "account_error",
            "lookup_absent",
            "loading",
        ],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The room explored, its name and the user who sent the events.
const ROOM: &str = "!design:lattice.test";
const ROOM_NAME: &str = "Design review";
const SENDER: &str = "@alice:lattice.test";

/// The state events of the room, in the order the core gives them (sorted by type, then key).
fn room_events() -> Vec<StateEventSource> {
    let mut events = vec![
        state_event("m.room.avatar", "", json!({})),
        state_event(
            "m.room.canonical_alias",
            "",
            json!({"alias": "#design:lattice.test"}),
        ),
        state_event(
            "m.room.create",
            "",
            json!({"creator": SENDER, "room_version": "11"}),
        ),
        state_event(
            "m.room.encryption",
            "",
            json!({"algorithm": "m.megolm.v1.aes-sha2"}),
        ),
        state_event(
            "m.room.guest_access",
            "",
            json!({"guest_access": "forbidden"}),
        ),
        state_event(
            "m.room.history_visibility",
            "",
            json!({"history_visibility": "shared"}),
        ),
        state_event("m.room.join_rules", "", json!({"join_rule": "invite"})),
        state_event(
            "m.room.member",
            "@alice:lattice.test",
            json!({"membership": "join"}),
        ),
        state_event(
            "m.room.member",
            "@bob:lattice.test",
            json!({"membership": "join"}),
        ),
        state_event(
            "m.room.member",
            "@carol:lattice.test",
            json!({"membership": "invite"}),
        ),
        state_event("m.room.name", "", json!({"name": "Design review"})),
        state_event("m.room.pinned_events", "", json!({"pinned": []})),
        state_event(
            "m.room.power_levels",
            "",
            json!({"users_default": 0, "events_default": 0}),
        ),
        state_event("m.space.child", "", json!({"via": ["lattice.test"]})),
        state_event(
            "m.space.child",
            "!child:lattice.test",
            json!({"via": ["lattice.test"]}),
        ),
        state_event("m.room.topic", "", json!({"topic": LONG_TOPIC})),
        state_event("com.example.custom", "", json!({"enabled": true})),
    ];
    events.sort_by(|a, b| (&a.event_type, &a.state_key).cmp(&(&b.event_type, &b.state_key)));
    events
}

/// A topic long enough to scroll the event JSON.
const LONG_TOPIC: &str = "Weekly design sync: the agenda is the component library, the \
    onboarding flow and the open questions about threads. Bring the mockups you want reviewed, \
    the accessibility notes from the last audit and anything blocking the next release. Notes \
    are kept in the room timeline, and decisions are pinned once they are final.";

/// The account data types of the global account data.
fn account_entries() -> Vec<AccountDataSource> {
    vec![
        account_entry(
            "m.direct",
            json!({"@bob:lattice.test": ["!dm:lattice.test"]}),
        ),
        account_entry("m.fully_read", json!({"event_id": "$last:lattice.test"})),
        account_entry(
            "m.push_rules",
            json!({"global": {"override": [], "content": []}}),
        ),
    ]
}

/// A state event, pretty-printed as the core shows it.
fn state_event(event_type: &str, state_key: &str, content: Value) -> StateEventSource {
    let event = json!({
        "type": event_type,
        "state_key": state_key,
        "sender": SENDER,
        "content": content,
    });
    StateEventSource {
        event_type: event_type.to_owned(),
        state_key: state_key.to_owned(),
        json: pretty(&event),
    }
}

/// An account data type, its content pretty-printed.
fn account_entry(event_type: &str, content: Value) -> AccountDataSource {
    AccountDataSource {
        event_type: event_type.to_owned(),
        json: pretty(&content),
    }
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

/// The messages each fixture plays, after the dialog opens.
fn script(fixture: &str) -> Vec<Message> {
    match fixture {
        "state_types" | "state_empty" | "state_error" | "loading" => {
            vec![Message::ExploreRoomState]
        }
        "state_keys" => vec![
            Message::ExploreRoomState,
            Message::PickType("m.space.child".to_owned()),
        ],
        "event_json" => vec![
            Message::ExploreRoomState,
            Message::PickType("m.room.topic".to_owned()),
        ],
        "send_error" | "sent_event" => vec![
            Message::OpenTimelineForm,
            Message::FormTypeChanged("m.test".to_owned()),
            Message::Send,
        ],
        "account_data" | "account_empty" | "account_error" => {
            vec![Message::ExploreAccountData(Scope::Global)]
        }
        "lookup_absent" => vec![
            Message::ExploreAccountData(Scope::Global),
            Message::LookupTypeChanged("m.fully_read".to_owned()),
            Message::LookUp,
        ],
        _ => Vec::new(),
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.open(RoomId::from(ROOM), ROOM_NAME.to_owned());
    let mut page = DevtoolsPage {
        state,
        fixture: fixture.to_owned(),
        log: Vec::new(),
    };
    for message in script(fixture) {
        page.apply(message);
    }
    Box::new(page)
}

/// The core's answer to a command, for `fixture`: none when the fixture leaves it unanswered.
fn answer(command: &Command, fixture: &str) -> Option<Event> {
    let Command::Rooms(command) = command else {
        return None;
    };
    match command {
        RoomsCmd::GetRoomState { request, room } => match fixture {
            "loading" => None,
            "state_error" => Some(refusal(*request, ErrorKind::Network)),
            _ => Some(Event::Rooms(RoomsEvt::RoomState {
                request: *request,
                room: room.clone(),
                events: if fixture == "state_empty" {
                    Vec::new()
                } else {
                    room_events()
                },
            })),
        },
        RoomsCmd::GetAccountData { request, room } => match fixture {
            "account_error" => Some(refusal(*request, ErrorKind::Forbidden)),
            _ => Some(Event::Rooms(RoomsEvt::AccountData {
                request: *request,
                room: room.clone(),
                entries: if fixture == "account_empty" {
                    Vec::new()
                } else {
                    account_entries()
                },
            })),
        },
        RoomsCmd::GetAccountDataEntry {
            request,
            room,
            event_type,
        } if fixture == "lookup_absent" => Some(Event::Rooms(RoomsEvt::AccountDataEntry {
            request: *request,
            room: room.clone(),
            event_type: event_type.clone(),
            json: None,
        })),
        RoomsCmd::SendCustomEvent { request, .. } => match fixture {
            "send_error" => Some(refusal(
                *request,
                ErrorKind::Other("Content must be a JSON object, not an array".to_owned()),
            )),
            "sent_event" => Some(Event::Rooms(RoomsEvt::CustomEventSent {
                request: *request,
                event_id: EventId::from("$sent:lattice.test"),
            })),
            _ => None,
        },
        _ => None,
    }
}

/// The core's refusal of the request `request`.
fn refusal(request: RequestId, kind: ErrorKind) -> Event {
    Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind,
    }
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log
/// of its commands.
struct DevtoolsPage {
    state: State,
    /// The fixture the fake core answers for.
    fixture: String,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl DevtoolsPage {
    /// Applies a dialog message, then answers the commands it queued and logs them.
    fn apply(&mut self, message: Message) {
        self.state.update(message);
        if let Some(text) = self.state.take_clipboard() {
            self.log.push(format!("clipboard: {text:?}"));
        }
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
            if let Some(event) = answer(&command, &self.fixture) {
                self.state.on_event(&event);
            }
        }
    }
}

impl PageView for DevtoolsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.apply(message.clone());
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
    fn home_fixture_lists_the_four_entries() {
        let out = dump("home");
        for wanted in [
            "Developer tools",
            "Design review",
            "Explore room state",
            "Send custom timeline event",
            "Explore room account data",
            "Explore account data",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn state_types_fixture_counts_each_type() {
        let out = dump("state_types");
        assert!(out.contains("m.room.member (3)"), "{out}");
        assert!(out.contains("m.space.child (2)"), "{out}");
        assert!(out.contains("Send custom state event"), "{out}");
    }

    #[test]
    fn state_keys_fixture_names_the_empty_key() {
        let out = dump("state_keys");
        assert!(out.contains("(empty)"), "{out}");
        assert!(out.contains("!child:lattice.test"), "{out}");
    }

    #[test]
    fn event_json_fixture_shows_the_event_with_copy_and_edit() {
        let out = dump("event_json");
        assert!(out.contains("topic"), "{out}");
        assert!(out.contains("Weekly design sync"), "{out}");
        assert!(out.contains("Copy"), "{out}");
        assert!(out.contains("Edit"), "{out}");
    }

    #[test]
    fn send_error_fixture_keeps_the_form_and_shows_the_refusal() {
        let out = dump("send_error");
        assert!(out.contains("Send custom timeline event"), "{out}");
        assert!(out.contains("Content must be a JSON object"), "{out}");
    }

    #[test]
    fn account_data_fixture_lists_the_types() {
        let out = dump("account_data");
        for wanted in ["m.direct", "m.fully_read", "m.push_rules", "Look up"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn account_empty_fixture_says_nothing_is_set() {
        let out = dump("account_empty");
        assert!(out.contains("No account data is set."), "{out}");
    }

    #[test]
    fn loading_fixture_waits_for_the_room_state() {
        let out = dump("loading");
        assert!(out.contains("Loading…"), "{out}");
    }

    #[test]
    fn state_empty_fixture_says_the_room_has_no_state() {
        let out = dump("state_empty");
        assert!(out.contains("This room has no state events."), "{out}");
    }

    #[test]
    fn state_error_fixture_shows_the_refusal() {
        let out = dump("state_error");
        assert!(out.contains("Could not reach the server."), "{out}");
    }

    #[test]
    fn account_error_fixture_shows_the_refusal() {
        let out = dump("account_error");
        assert!(out.contains("You are not allowed to do this."), "{out}");
        assert!(!out.contains("m.fully_read"), "{out}");
    }

    #[test]
    fn lookup_absent_fixture_says_the_type_is_not_set() {
        let out = dump("lookup_absent");
        assert!(out.contains("No account data of this type"), "{out}");
    }

    #[test]
    fn sent_event_fixture_shows_the_event_id() {
        let out = dump("sent_event");
        assert!(out.contains("Event sent!"), "{out}");
        assert!(out.contains("$sent:lattice.test"), "{out}");
    }
}
