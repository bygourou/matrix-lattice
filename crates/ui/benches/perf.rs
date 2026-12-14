//! Performance budgets of the whole app (W9.5a), headless with a fake core
//! (`CoreHandle::channel`), as in `tests/smoke.rs`. Public API only: `ui::app`,
//! `lattice_core::api` and `iced_test`. Nothing touches the network.
//!
//! Frames are made as the windowed runtime makes them ([`Frames`]): one renderer and one widget
//! cache kept across frames; each frame builds and lays out the view, delivers the input and a
//! redraw, and draws (recording only: the GPU and the present are not measured). A fresh
//! `iced_test` simulator per frame would instead pay a new renderer and cold text caches
//! (~30 ms) every time. Simulators are only used, untimed, to click a room row.
//!
//! Each scenario runs [`WARM_UP`] times, then [`SAMPLES`] timed times; the median of the timed
//! samples is printed on one `PERF` line. Budgets are warnings: the bench exits 0 when one is
//! over.
//!
//! - `room_switch` (budget 100 ms): switch the open room between two rooms of 50 messages, in
//!   a list of 500 joined rooms. Timed: the open messages, the timeline `Reset`, the next frame.
//! - `timeline_frame_10k` (budget 16.7 ms, 60 fps): one wheel step down the open room of
//!   10 000 messages (1 to 6 lines each): the frame that takes the wheel, `app.update` on its
//!   messages, and the next frame.
//! - `timeline_new_event_10k` (budget 16.7 ms): one new message arrives (`PushBack`) in the open
//!   room of 10 000 messages, one in fifty of which holds a link: the diff and the next frame.
//! - `timeline_backfill_10k` (budget 100 ms): a page of 20 older messages arrives as 20
//!   `PushFront` diffs in that room (handled as one batch, as the subscription delivers them),
//!   then one frame.
//! - `timeline_open_10k` (budget 100 ms): a room switch to the room of 10 000 messages.
//!
//! Run: `tools/cargo bench -p ui --bench perf`

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use iced::advanced::clipboard;
use iced::advanced::renderer::{self, Headless};
use iced::{Point, mouse, window};
use iced_test::Simulator;
use iced_test::runtime::user_interface::{Cache, UserInterface};
use iced_test::selector::{Candidate, Selector, Target};
use lattice_core::api::rooms::{Membership, RoomSummary};
use lattice_core::api::session::{Account, LoginFlow, ServerCapabilities, ServerInfo};
use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, TimelineContent, TimelineItem,
    TimelineItemId, TimelineItemKind,
};
use lattice_core::api::{
    Command, CoreEndpoint, CoreHandle, DeviceId, Event, EventId, ListDiff, RequestId, RoomId,
    SessionCmd, SessionEvt, UserId,
};
use ui::app::accounts::AccountKey;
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
/// Lines of one wheel step: negative scrolls the content down, away from the top the timeline
/// opens at (a step up from the top would move nothing).
const WHEEL_LINES: f32 = -3.0;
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
    let arrive = Budget {
        name: "timeline_new_event_10k",
        median_ms: median_ms(&timeline_new_event_10k()),
        budget_ms: FRAME_BUDGET_MS,
    };
    let backfill = Budget {
        name: "timeline_backfill_10k",
        median_ms: median_ms(&timeline_backfill_10k()),
        budget_ms: OPEN_10K_BUDGET_MS,
    };
    room_switch.print();
    frame.print();
    open.print();
    arrive.print();
    backfill.print();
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
    let _ = app.update(Message::Core(AccountKey::FIRST, event));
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

    // The features are read (none on): names are shown, not hidden as unknown.
    feed(
        &mut app,
        Event::Extras(lattice_core::api::extras::ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        }),
    );
    let rooms: Vec<RoomSummary> = (0..ROOMS)
        .map(|index| Room::new(index, 0).summary())
        .collect();
    let _ = app.update(Message::RoomListDiff(
        AccountKey::FIRST,
        ListDiff::Reset(rooms),
    ));
    drain(&mut endpoint);
    (app, endpoint)
}

/// Opens `room` the way a click on its row does, and builds the next frame. Returns the time
/// from the open messages to the built frame; the click that produces the open messages, and
/// the timeline's `Reset` clone, happen before the clock starts.
fn open_room(
    app: &mut App,
    endpoint: &mut CoreEndpoint,
    room: &Room,
    frames: &mut Frames,
) -> Duration {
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
    let _ = frames.frame(app, &[]);
    start.elapsed()
}

/// Opens `first`, then switches between `first` and `second` for the warm-up and the timed
/// runs. Returns the timed switches only.
fn switch_samples(app: &mut App, endpoint: &mut CoreEndpoint, rooms: [&Room; 2]) -> Vec<Duration> {
    let mut frames = Frames::new();
    let _ = open_room(app, endpoint, rooms[0], &mut frames);
    let mut timed = Vec::with_capacity(SAMPLES);
    for run in 0..WARM_UP + SAMPLES {
        let target = rooms[(run + 1) % 2];
        let elapsed = open_room(app, endpoint, target, &mut frames);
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
    let mut frames = Frames::new();
    let _ = open_room(&mut app, &mut endpoint, &long, &mut frames);
    let mut timed = Vec::with_capacity(SAMPLES);
    for run in 0..WARM_UP + SAMPLES {
        let start = Instant::now();
        let messages = frames.frame(&app, &[wheel_step()]);
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::Room(_))),
            "the wheel over the timeline produced no timeline message: {messages:?}"
        );
        for message in messages {
            let _ = app.update(message);
        }
        let _ = frames.frame(&app, &[]);
        let elapsed = start.elapsed();
        drain(&mut endpoint);
        if run >= WARM_UP {
            timed.push(elapsed);
        }
    }
    timed
}

/// The open long room with a link in one message in fifty, and the frames it was drawn with.
fn open_long_room_with_links() -> (App, CoreEndpoint, Room, Frames) {
    let (mut app, mut endpoint) = logged_in();
    let mut long = Room::new(2, LONG_TIMELINE);
    for (i, item) in long
        .timeline
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| i % 50 == 0)
    {
        if let TimelineItemKind::Event(event) = &mut item.kind
            && let TimelineContent::Message(message) = &mut event.content
        {
            message.body = format!("Message {i}: see https://example.org/page/{i} please");
        }
    }
    let mut frames = Frames::new();
    let _ = open_room(&mut app, &mut endpoint, &long, &mut frames);
    (app, endpoint, long, frames)
}

/// One new message at the end of the open room of 10 000 messages: the diff and the next frame.
fn timeline_new_event_10k() -> Vec<Duration> {
    let (mut app, mut endpoint, long, mut frames) = open_long_room_with_links();
    let mut timed = Vec::with_capacity(SAMPLES);
    for run in 0..WARM_UP + SAMPLES {
        let item = message_item(
            &format!("$new-{run}"),
            "a new message https://example.org/new",
        );
        let start = Instant::now();
        let _ = app.update(Message::TimelineDiff(
            long.id.clone(),
            ListDiff::PushBack(item),
        ));
        let _ = frames.frame(&app, &[]);
        let elapsed = start.elapsed();
        drain(&mut endpoint);
        if run >= WARM_UP {
            timed.push(elapsed);
        }
    }
    timed
}

/// A page of 20 older messages at the start of the open room of 10 000 messages, one `PushFront`
/// each, then the next frame.
fn timeline_backfill_10k() -> Vec<Duration> {
    let (mut app, mut endpoint, long, mut frames) = open_long_room_with_links();
    let mut timed = Vec::with_capacity(SAMPLES);
    for run in 0..WARM_UP + SAMPLES {
        let start = Instant::now();
        let page: Vec<ListDiff<TimelineItem>> = (0..20)
            .map(|i| {
                ListDiff::PushFront(message_item(
                    &format!("$old-{run}-{i}"),
                    "an older message https://example.org/old",
                ))
            })
            .collect();
        let _ = app.update(Message::TimelineDiffs(long.id.clone(), page));
        let _ = frames.frame(&app, &[]);
        let elapsed = start.elapsed();
        drain(&mut endpoint);
        if run >= WARM_UP {
            timed.push(elapsed);
        }
    }
    timed
}

/// Frames as the windowed app makes them: one renderer and one widget cache kept from frame to
/// frame (text layouts, scroll offsets), unlike a fresh `iced_test` simulator per frame, which
/// pays a new renderer and cold caches every time.
struct Frames {
    renderer: iced::Renderer,
    cache: Cache,
}

impl Frames {
    fn new() -> Self {
        let renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            // The same renderer set-up as `iced_test::simulator`.
            iced::Font::with_name("Fira Sans"),
            iced::Pixels(16.0),
            None,
        ))
        .expect("headless renderer");
        Self {
            renderer,
            cache: Cache::default(),
        }
    }

    /// One frame of `app`: builds and lays out its view, delivers a redraw and `events` with
    /// the cursor over the timeline, draws, and returns the messages the events produced.
    fn frame(&mut self, app: &App, events: &[iced::Event]) -> Vec<Message> {
        let mut ui = UserInterface::build(
            app.view(),
            window::Settings::default().size,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let cursor = mouse::Cursor::Available(CURSOR);
        let mut messages = Vec::new();
        // Input first, then the redraw before drawing, as the windowed runtime does.
        let redraw =
            iced::Event::Window(window::Event::RedrawRequested(iced::time::Instant::now()));
        for batch in [events, std::slice::from_ref(&redraw)] {
            let _ = ui.update(
                batch,
                cursor,
                &mut self.renderer,
                &mut clipboard::Null,
                &mut messages,
            );
        }
        ui.draw(
            &mut self.renderer,
            &iced::Theme::Light,
            &renderer::Style {
                text_color: iced::Color::BLACK,
            },
            cursor,
        );
        self.cache = ui.into_cache();
        messages
    }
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

/// The median of the samples, in milliseconds: the mean of the two middle samples when their
/// count is even.
fn median_ms(samples: &[Duration]) -> f64 {
    // The fastest sample is the one least disturbed by other work on the machine.
    let fastest = samples
        .iter()
        .min()
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0);
    eprintln!("fastest sample {fastest:.2} ms");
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
