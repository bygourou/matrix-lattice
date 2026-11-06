//! Performance budgets of the whole app (W9.5a), headless through `iced_test` with a fake core
//! (`CoreHandle::channel`), as in `tests/smoke.rs`. Public API only: `ui::app`,
//! `lattice_core::api` and `iced_test`. Nothing touches the network.
//!
//! Each scenario runs [`WARM_UP`] times, then [`SAMPLES`] timed times; the median of the timed
//! samples is printed on one `PERF` line. Budgets are warnings: the bench exits 0 when one is
//! over.
//!
//! - `room_switch` (budget 100 ms): a sample switches the open room between two rooms of 50
//!   messages, in a list of 500 joined rooms. Timed: the open messages of the target room (what
//!   a click on its row produces; the click itself runs untimed through a simulator), the
//!   timeline `Reset` of the room, and the next built frame (`iced_test::simulator(app.view())`).
//! - `timeline_frame_10k` (budget 16.7 ms, 60 fps): a sample is one wheel step over the open
//!   room of 10 000 messages (1 to 6 lines each) and the frame after it. Timed: the simulator
//!   that delivers the wheel (it builds the view, which is needed to hit-test the wheel), the
//!   wheel itself, the messages it produced fed to `app.update`, and the built frame.
//! - `timeline_open_10k` (budget 100 ms): the same timed part as a room switch, to the room of
//!   10 000 messages: the first frame after the room opens.
//!
//! Run: `tools/cargo bench -p ui --bench perf`

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use iced::Point;
use iced_test::Simulator;
use iced_test::selector::{Candidate, Selector, Target};
use lattice_core::api::rooms::{Membership, RoomSummary};
use lattice_core::api::session::{Account, LoginFlow, ServerInfo};
use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, TimelineContent, TimelineItem,
    TimelineItemId, TimelineItemKind,
};
use lattice_core::api::{
    Command, CoreEndpoint, CoreHandle, DeviceId, Event, EventId, ListDiff, RequestId, RoomId,
    SessionCmd, SessionEvt, UserId,
};
use ui::app::{App, Message, Screen};

const HOMESERVER: &str = "https://matrix.example.org";
/// Joined rooms in the room list.
const ROOMS: usize = 500;
/// Messages of the ordinary rooms.
const SHORT_TIMELINE: usize = 50;
/// Messages of the long room.
const LONG_TIMELINE: usize = 10_000;
/// Warm-up runs, not measured.
const WARM_UP: usize = 3;
/// Timed samples per scenario.
const SAMPLES: usize = 20;
/// Lines of one wheel step.
const WHEEL_LINES: f32 = 3.0;
/// Where the wheel is pointed: inside the timeline of the default 1024x768 window.
const CURSOR: Point = Point::new(640.0, 400.0);

const ROOM_SWITCH_BUDGET_MS: f64 = 100.0;
const FRAME_BUDGET_MS: f64 = 16.7;
const OPEN_10K_BUDGET_MS: f64 = 100.0;

/// The result of one scenario, printed as one `PERF` line.
struct Budget {
    name: &'static str,
    median_ms: f64,
    budget_ms: f64,
}

impl Budget {
    fn print(&self) {
        let verdict = if self.median_ms <= self.budget_ms {
            "OK"
        } else {
            "OVER"
        };
        println!(
            "PERF {} {:.2} ms (budget {} ms) {verdict}",
            self.name, self.median_ms, self.budget_ms
        );
    }
}

fn main() {
    let room_switch = Budget {
        name: "room_switch",
        median_ms: median_ms(&room_switch()),
        budget_ms: ROOM_SWITCH_BUDGET_MS,
    };
    let frame = Budget {
        name: "timeline_frame_10k",
        median_ms: median_ms(&timeline_frame_10k()),
        budget_ms: FRAME_BUDGET_MS,
    };
    let open = Budget {
        name: "timeline_open_10k",
        median_ms: median_ms(&timeline_open_10k()),
        budget_ms: OPEN_10K_BUDGET_MS,
    };
    room_switch.print();
    frame.print();
    open.print();
    println!(
        "PERF simulator_baseline {:.2} ms (info)",
        median_ms(&simulator_baseline())
    );
}

/// The commands the app sent to the core so far are dropped: only the answers matter here.
fn drain(endpoint: &mut CoreEndpoint) {
    while endpoint.commands.try_recv().is_ok() {}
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

/// The commands the app sent to the core so far.
fn sent(endpoint: &mut CoreEndpoint) -> Vec<Command> {
    std::iter::from_fn(|| endpoint.commands.try_recv().ok()).collect()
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
    let _ = app.update(Message::Core(event));
}

/// Builds a simulator on the app's view, lets `interact` drive it, then feeds the messages it
/// produced back to the app, in order.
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

/// The text field at `index` in tree order: 0 is the username field, 1 the password field.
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

/// The `index`-th text widget showing exactly `label`, in tree order: 0 is the form heading.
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
        })),
    }
}

/// A room of the list: its row name, ID and timeline (`count` messages, 1 to 6 lines each).
struct Room {
    name: String,
    id: RoomId,
    timeline: Vec<TimelineItem>,
}

impl Room {
    fn new(index: usize, count: usize) -> Self {
        let timeline = (0..count)
            .map(|i| {
                let lines = 1 + i % 6;
                let body = (1..=lines)
                    .map(|line| format!("Message {i}, line {line} of {lines}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                message_item(&format!("${index}-{i}"), &body)
            })
            .collect();
        Self {
            name: format!("Room {index:03}"),
            id: RoomId::from(format!("!room{index:03}:lattice.test").as_str()),
            timeline,
        }
    }

    /// The room list row of the room.
    fn summary(&self) -> RoomSummary {
        room_summary(self.id.as_str(), &self.name)
    }
}

/// A logged-in app on the room list of `ROOMS` joined rooms, none open. The login goes through
/// the login form, as in the smoke test.
fn logged_in() -> (App, CoreEndpoint) {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));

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

    drive(&mut app, |sim| {
        must(sim.click(text_input(0)), "the username field");
        let _ = sim.typewrite("alice");
    });
    drive(&mut app, |sim| {
        must(sim.click(text_input(1)), "the password field");
        let _ = sim.typewrite("s3cret");
    });
    drive(&mut app, |sim| {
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
    feed(
        &mut app,
        Event::Session(SessionEvt::LoggedIn {
            request: login,
            account: account(),
        }),
    );
    assert_eq!(app.screen, Screen::Shell, "the session is up");

    let rooms: Vec<RoomSummary> = (0..ROOMS)
        .map(|index| Room::new(index, 0).summary())
        .collect();
    let _ = app.update(Message::RoomListDiff(ListDiff::Reset(rooms)));
    drain(&mut endpoint);
    (app, endpoint)
}

/// Opens `room` the way a click on its row does, and builds the next frame. Returns the time
/// from the open messages to the built frame; the click that produces the open messages, and
/// the timeline's `Reset` clone, happen before the clock starts.
fn open_room(app: &mut App, endpoint: &mut CoreEndpoint, room: &Room) -> Duration {
    let opening: Vec<Message> = {
        let mut sim = iced_test::simulator(app.view());
        must(
            sim.click(room.name.as_str()),
            "the room row in the room list",
        );
        sim.into_messages().collect()
    };
    let reset = Message::TimelineDiff(room.id.clone(), ListDiff::Reset(room.timeline.clone()));
    drain(endpoint);

    let start = Instant::now();
    for message in opening {
        let _ = app.update(message);
    }
    let _ = app.update(reset);
    let frame = iced_test::simulator(app.view());
    let elapsed = start.elapsed();
    drop(frame);
    elapsed
}

/// Opens `first`, then switches between `first` and `second` for the warm-up and the timed
/// runs. Returns the timed switches only.
fn switch_samples(app: &mut App, endpoint: &mut CoreEndpoint, rooms: [&Room; 2]) -> Vec<Duration> {
    let _ = open_room(app, endpoint, rooms[0]);
    let mut timed = Vec::with_capacity(SAMPLES);
    for run in 0..WARM_UP + SAMPLES {
        let target = rooms[(run + 1) % 2];
        let elapsed = open_room(app, endpoint, target);
        if run >= WARM_UP {
            timed.push(elapsed);
        }
    }
    timed
}

/// Switches between two rooms of 50 messages in a list of 500.
fn room_switch() -> Vec<Duration> {
    let (mut app, mut endpoint) = logged_in();
    let a = Room::new(0, SHORT_TIMELINE);
    let b = Room::new(1, SHORT_TIMELINE);
    switch_samples(&mut app, &mut endpoint, [&a, &b])
}

/// Switches from a room of 50 messages to the room of 10 000 messages: the first frame after
/// the long room opens.
fn timeline_open_10k() -> Vec<Duration> {
    let (mut app, mut endpoint) = logged_in();
    let short = Room::new(0, SHORT_TIMELINE);
    let long = Room::new(2, LONG_TIMELINE);
    switch_samples(&mut app, &mut endpoint, [&short, &long])
}

/// One wheel step over the open timeline of 10 000 messages, and the frame after it. Panics when
/// the wheel reaches no timeline message: a sample must measure a scroll.
fn timeline_frame_10k() -> Vec<Duration> {
    let (mut app, mut endpoint) = logged_in();
    let long = Room::new(2, LONG_TIMELINE);
    let _ = open_room(&mut app, &mut endpoint, &long);

    // One simulator per frame: the one built at the end of a sample delivers the next wheel
    // step, then it is consumed, the messages are applied, and the next one is built.
    let mut sim = frame_of(&app);
    let mut timed = Vec::with_capacity(SAMPLES);
    for run in 0..WARM_UP + SAMPLES {
        let start = Instant::now();
        let _ = sim.simulate([wheel_step()]);
        let messages: Vec<Message> = sim.into_messages().collect();
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::Room(_))),
            "the wheel over the timeline produced no timeline message: {messages:?}"
        );
        for message in messages {
            let _ = app.update(message);
        }
        sim = frame_of(&app);
        let elapsed = start.elapsed();
        drain(&mut endpoint);
        if run >= WARM_UP {
            timed.push(elapsed);
        }
    }
    timed
}

/// A simulator on the app's view, with the cursor over the timeline.
fn frame_of(app: &App) -> Simulator<'_, Message> {
    let mut sim = iced_test::simulator(app.view());
    sim.point_at(CURSOR);
    sim
}

/// One wheel step of `WHEEL_LINES` lines.
fn wheel_step() -> iced::Event {
    iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Lines {
            x: 0.0,
            y: WHEEL_LINES,
        },
    })
}

/// The cost of building a simulator on a trivial view (one text): the headless renderer and
/// the layout of nothing. Subtract it from the frame numbers to see the app's own cost.
fn simulator_baseline() -> Vec<Duration> {
    let mut timed = Vec::with_capacity(SAMPLES);
    for run in 0..WARM_UP + SAMPLES {
        let start = Instant::now();
        let sim = iced_test::simulator(trivial_view());
        let elapsed = start.elapsed();
        drop(sim);
        if run >= WARM_UP {
            timed.push(elapsed);
        }
    }
    timed
}

fn trivial_view() -> iced::Element<'static, Message> {
    iced::widget::text("baseline").into()
}

/// The median of the samples, in milliseconds: the mean of the two middle samples when their
/// count is even.
fn median_ms(samples: &[Duration]) -> f64 {
    let mut ms: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    assert!(!ms.is_empty(), "no samples");
    ms.sort_by(f64::total_cmp);
    let middle = ms.len() / 2;
    if ms.len() % 2 == 1 {
        ms[middle]
    } else {
        (ms[middle - 1] + ms[middle]) / 2.0
    }
}
