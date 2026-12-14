//! Headless smoke test of the whole app: from the login form to a sent message, through
//! `iced_test`, with a fake core (`CoreHandle::channel`). Nothing touches the network.
//!
//! Interactions go through the simulator (clicks, typing, Enter). The core's answers, and
//! the room list and timeline streams, are fed as messages, as the app's subscriptions
//! would deliver them.

use iced::keyboard::{Key, key::Named};
use iced_test::Simulator;
use iced_test::selector::{self, Candidate, Selector, Target};
use lattice_core::api::rooms::{Membership, RoomSummary};
use lattice_core::api::session::{Account, LoginFlow, ServerCapabilities, ServerInfo};
use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, TimelineCmd, TimelineContent, TimelineItem,
    TimelineItemId, TimelineItemKind,
};
use lattice_core::api::{
    Command, CoreEndpoint, CoreHandle, DeviceId, Event, EventId, ListDiff, RequestId, RoomId,
    SessionCmd, SessionEvt, UserId,
};
use ui::app::accounts::AccountKey;
use ui::app::{App, Message, Screen};
use ui::widgets::composer::editor_id;

const HOMESERVER: &str = "https://matrix.example.org";
const GENERAL: &str = "!general:lattice.test";
const RANDOM: &str = "!random:lattice.test";

/// The commands the app sent to the core so far.
fn sent(endpoint: &mut CoreEndpoint) -> Vec<Command> {
    std::iter::from_fn(|| endpoint.commands.try_recv().ok()).collect()
}

/// The request of the first session command that `pick` accepts. Panics when none does.
fn request_of(commands: &[Command], pick: impl Fn(&SessionCmd) -> Option<RequestId>) -> RequestId {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Session(session) => pick(session),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no matching session command in {commands:?}"))
}

/// Unwraps a simulator result, naming the step that failed.
fn must<T, E: std::fmt::Debug>(result: Result<T, E>, step: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{step}: {error:?}"),
    }
}

/// Feeds one core event to the app, as the core subscription would.
fn feed(app: &mut App, event: Event) {
    let _ = app.update(Message::Core(AccountKey::FIRST, event));
}

/// Builds a simulator on the app's view, lets `interact` drive it, then feeds the messages it
/// produced back to the app, in order. Widget state (focus, typed text) lives in one simulator
/// only, so each burst of interaction gets its own.
fn drive(app: &mut App, interact: impl FnOnce(&mut Simulator<'_, Message>)) {
    let messages: Vec<Message> = {
        let mut sim = iced_test::simulator(app.view());
        interact(&mut sim);
        sim.into_messages().collect()
    };
    for message in messages {
        let _ = app.update(message);
    }
}

/// The text field at `index` in tree order. The login form's fields have no label or id that
/// a selector could use: 0 is the username field, 1 the password field.
fn text_input(index: usize) -> impl Selector<Output = Target> {
    let mut seen = 0;
    move |candidate: Candidate<'_>| {
        if !matches!(candidate, Candidate::TextInput { .. }) {
            return None;
        }
        seen += 1;
        (seen == index + 1).then(|| Target::from(candidate))
    }
}

/// The `index`-th text widget showing exactly `label`, in tree order. Used where the same
/// words appear twice, such as the form heading and the button: 0 is the heading.
fn nth_text(label: &'static str, index: usize) -> impl Selector<Output = Target> {
    let mut seen = 0;
    move |candidate: Candidate<'_>| {
        let shows_label = matches!(candidate, Candidate::Text { content, .. } if content == label);
        if !shows_label {
            return None;
        }
        seen += 1;
        (seen == index + 1).then(|| Target::from(candidate))
    }
}

fn server_info() -> ServerInfo {
    ServerInfo {
        homeserver_url: HOMESERVER.to_owned(),
        versions: vec!["v1.11".to_owned()],
        login_flows: vec![LoginFlow::Password],
        oidc_issuer: None,
        capabilities: ServerCapabilities::default(),
    }
}

fn account() -> Account {
    Account {
        user_id: UserId::from("@alice:lattice.test"),
        device_id: DeviceId::from("LATTICE"),
        homeserver_url: HOMESERVER.to_owned(),
    }
}

fn room_summary(id: &str, name: &str) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: name.to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        topic: None,
        is_dm: false,
        is_encrypted: true,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: Membership::Joined,
    }
}

/// A timeline item: a text message from Bob with the event ID `id`.
fn message_item(id: &str, body: &str) -> TimelineItem {
    TimelineItem {
        id: TimelineItemId(id.to_owned()),
        kind: TimelineItemKind::Event(Box::new(EventItem {
            key: EventKey::Remote(EventId::from(id)),
            sender: UserId::from("@bob:lattice.test"),
            sender_name: Some("Bob".to_owned()),
            sender_avatar: None,
            timestamp_ms: 0,
            is_own: false,
            content: TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
            reactions: Vec::new(),
            read_by: Vec::new(),
            send_state: None,
            edited: false,
            in_reply_to: None,
            thread_root: None,
            thread_summary: None,
            shield: None,
            can_edit: false,
            can_reply: true,
            redaction_pending: false,
            redaction: None,
        })),
    }
}

/// The scenario lives in a module named after the file, so `tools/check -p ui smoke` selects it.
mod smoke {
    use super::*;

    #[test]
    fn login_then_open_room_then_send_message() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        assert_eq!(app.screen, Screen::Auth);

        // Startup asks for the saved session. There is none: the core answers LoginRequired, and
        // the login form asks for the default server's information.
        let restore = request_of(&sent(&mut endpoint), |cmd| match cmd {
            SessionCmd::RestoreSession { request } => Some(*request),
            _ => None,
        });
        feed(
            &mut app,
            Event::Session(SessionEvt::LoginRequired { request: restore }),
        );
        let fetch = request_of(&sent(&mut endpoint), |cmd| match cmd {
            SessionCmd::FetchServerInfo { request, .. } => Some(*request),
            _ => None,
        });
        feed(
            &mut app,
            Event::Session(SessionEvt::ServerInfo {
                request: fetch,
                info: server_info(),
            }),
        );
        {
            let mut sim = iced_test::simulator(app.view());
            must(sim.find(HOMESERVER), "the homeserver of the login form");
        }

        // Username, password, then Sign in.
        drive(&mut app, |sim| {
            must(sim.click(text_input(0)), "the username field");
            let _ = sim.typewrite("alice");
        });
        drive(&mut app, |sim| {
            must(sim.click(text_input(1)), "the password field");
            let _ = sim.typewrite("s3cret");
        });
        drive(&mut app, |sim| {
            // The heading is also "Sign in"; the button is the second one.
            must(sim.click(nth_text("Sign in", 1)), "the sign-in button");
        });
        let login = request_of(&sent(&mut endpoint), |cmd| match cmd {
            SessionCmd::LoginPassword {
                request,
                username,
                password,
                ..
            } if username == "alice" && password.0 == "s3cret" => Some(*request),
            _ => None,
        });

        // The session is up: the shell shows the room list.
        feed(
            &mut app,
            Event::Session(SessionEvt::LoggedIn {
                request: login,
                account: account(),
            }),
        );
        assert_eq!(app.screen, Screen::Shell);
        // The features are read (none on): names and avatars are shown, not hidden as unknown.
        feed(
            &mut app,
            Event::Extras(lattice_core::api::extras::ExtrasEvt::Features {
                request: None,
                enabled: Vec::new(),
            }),
        );
        let _ = app.update(Message::RoomListDiff(
            AccountKey::FIRST,
            ListDiff::Reset(vec![
                room_summary(GENERAL, "General"),
                room_summary(RANDOM, "Random"),
            ]),
        ));
        {
            let mut sim = iced_test::simulator(app.view());
            must(sim.find("General"), "the General room in the room list");
        }

        // Opening General: the app opens it and asks the core to watch its typing.
        drive(&mut app, |sim| {
            must(sim.click("General"), "the General room");
        });
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some(GENERAL),
            "General is open"
        );
        let commands = sent(&mut endpoint);
        assert!(
            commands.iter().any(|cmd| matches!(
                cmd,
                Command::Timeline(TimelineCmd::WatchTyping { room }) if room.as_str() == GENERAL
            )),
            "{commands:?}"
        );
        let _ = app.update(Message::TimelineDiff(
            RoomId::from(GENERAL),
            ListDiff::Reset(vec![message_item("$hello", "hello")]),
        ));
        {
            let mut sim = iced_test::simulator(app.view());
            must(sim.find("hello"), "Bob's message in the timeline");
        }

        // Typing in the composer and pressing Enter sends the text to General.
        drive(&mut app, |sim| {
            must(sim.click(selector::id(editor_id())), "the composer");
            let _ = sim.typewrite("hi there");
            let _ = sim.tap_key(Key::Named(Named::Enter));
        });
        let commands = sent(&mut endpoint);
        assert!(
            commands.iter().any(|cmd| matches!(
                cmd,
                Command::Timeline(TimelineCmd::SendText { room, body, .. })
                    if room.as_str() == GENERAL && body == "hi there"
            )),
            "{commands:?}"
        );
    }
}
