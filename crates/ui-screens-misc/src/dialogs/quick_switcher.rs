//! Quick switcher (W6, 6.3b): the Ctrl+K "spotlight" dialog searching rooms, people and
//! public rooms.
//!
//! The dialog never talks to the core. `update` queues [`Command`]s, the app sends what
//! [`State::take_outbox`] returns, and the core's answers come back to [`State::on_event`].
//! Local rooms are searched here; people and public rooms come from the core, and only the
//! answers to the latest search count.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use core_api::extras::PreloadAggressiveness;
use core_api::rooms::{
    DirectoryRoom, Membership, RoomSummary, RoomsCmd, RoomsEvt, SpaceSummary, UserHit,
};
use core_api::{Command, Event, MxcUri, RequestId, RoomId, TimelineCmd, UserId};
use iced::alignment::{Horizontal, Vertical};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::button::{self, Status};
use iced::widget::text::Wrapping;
use iced::widget::{Space, button as button_widget, column, container, operation, row};
use iced::{Border, Element, Length, Subscription, Task, widget};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::button as kit;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::error_text::error_text;
use crate::widgets::icon::{self, Icon};
use crate::widgets::scroll;
use crate::widgets::spinner;
use crate::widgets::text_field::text_field;

/// Rooms shown at most. Joined rooms come first; the rest fill the remaining places.
const MAX_ROOMS: usize = 8;

/// People shown at most.
const MAX_PEOPLE: usize = 5;

/// Public rooms shown at most.
const MAX_PUBLIC: usize = 5;

/// Page size asked from the directory: the public rooms shown, plus the rooms that may be
/// dropped because they are already in the local list.
const DIRECTORY_LIMIT: u32 = 13;

/// Shortest query (in characters) that is sent to the core.
const MIN_SEARCH_CHARS: usize = 2;

/// Rooms shown at most in the "Recently viewed" row.
const MAX_RECENTLY_VIEWED: usize = 9;

/// Rooms shown at most in the "Recent searches" section.
const MAX_RECENT_SEARCHES: usize = 10;

/// Width of one item of the "Recently viewed" row, in logical pixels.
const RECENT_ITEM_WIDTH: f32 = 76.0;

/// Side of the spinner shown on the row being opened, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Side of the icon that leads a "Search for" shortcut row, in logical pixels.
const SEARCH_ICON_SIZE: f32 = 20.0;

/// How long a result must stay highlighted before its room is preloaded (the
/// PreloadOnHover mod, Balanced).
const PRELOAD_DWELL: Duration = Duration::from_millis(150);
/// The longer hover delay of the Light PreloadOnHover level.
const PRELOAD_DWELL_LIGHT: Duration = Duration::from_millis(400);

/// How often the dwell clock ticks while a highlighted room waits.
const PRELOAD_TICK: Duration = Duration::from_millis(50);

/// The highlighted room waiting out its preload dwell, and since when.
#[derive(Debug, Clone)]
struct Dwell {
    room: RoomId,
    since: Instant,
}

/// Stable ID of the search field, so the app can focus it (see [`State::focus_task`]).
const FIELD_ID: &str = "w6-quick-switcher-field";

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is shown.
    open: bool,
    /// The local rooms to search (spaces left out), as the room list had them at `open`.
    rooms: Vec<RoomSummary>,
    /// The spaces of the room list: never suggested as public rooms.
    spaces: HashSet<RoomId>,
    /// The text typed in the search field.
    query: String,
    /// The result the user highlighted, by identity: it stays highlighted while the results
    /// change. `None`, or a result that is gone, highlights the first row.
    highlight: Option<Choice>,
    /// Where the people search stands.
    users_search: Search,
    /// Where the public room search stands.
    directory_search: Search,
    /// The people of the last answer to the people search.
    people: Vec<UserHit>,
    /// The public rooms of the last answer to the directory search.
    public: Vec<DirectoryRoom>,
    /// The result groups shown, computed when the rooms, the query or an answer change, so
    /// that the view only walks them.
    sections: Vec<Section>,
    /// The room being opened (a DM or a join), while the core answers.
    pending: Option<Pending>,
    /// The last opening failed; the dialog shows an error line.
    failed: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, until the app takes it.
    outcome: Option<Outcome>,
    /// Whether the PreloadOnHover mod is on (set by the app from the extras).
    preload_on_hover: bool,
    /// How eagerly the PreloadOnHover mod preloads (set by the app from the extras).
    preload_aggressiveness: PreloadAggressiveness,
    /// The room open behind the dialog, set by the app: it is never preloaded.
    open_room: Option<RoomId>,
    /// The highlighted room waiting out its preload dwell, if any.
    dwell: Option<Dwell>,
    /// The last rooms opened, newest first: the "Recently viewed" row of an empty query.
    recently_viewed: Vec<RoomSummary>,
    /// The rooms last opened from the switcher, newest first: the "Recent searches" section.
    recent_searches: Vec<RoomSummary>,
    /// Whether the user cleared the recent searches since the app last took the change.
    recent_searches_cleared: bool,
}

/// The state of one search: which request is the latest, and whether its answer came.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Search {
    /// Not searched (the query is too short, or the dialog was just opened).
    #[default]
    Idle,
    /// Asked; the answer is awaited.
    Waiting(RequestId),
    /// The answer to the latest request came (or its failure: no results).
    Answered(RequestId),
}

impl Search {
    /// Whether an answer to `request` is the one awaited (or already applied). Answers to
    /// older requests are stale and do not count.
    fn accepts(self, request: RequestId) -> bool {
        matches!(self, Self::Waiting(latest) | Self::Answered(latest) if latest == request)
    }

    /// Whether the answer, or the failure, to `request` is awaited.
    fn awaits(self, request: RequestId) -> bool {
        matches!(self, Self::Waiting(latest) if latest == request)
    }

    /// Whether an answer is still awaited.
    fn is_waiting(self) -> bool {
        matches!(self, Self::Waiting(_))
    }
}

/// A room being opened: the request asked to the core and what it opens.
#[derive(Debug, Clone)]
struct Pending {
    /// The request answered by `DmReady` or `Joined` (or by an error).
    request: RequestId,
    /// The person or public room chosen.
    choice: Choice,
    /// When the wait started: the spinner turns from here.
    started: Instant,
    /// The last frame of the spinner.
    now: Instant,
}

/// A result the user can choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// A room we have: opened at once.
    Room(RoomId),
    /// A person: a DM is opened (created when there is none).
    Person(UserId),
    /// A public room we are not in: joined, then opened.
    Public(RoomId),
    /// Search the messages for the query, in the message search.
    Messages,
    /// A room of the "Recently viewed" row: opened at once.
    RecentlyViewed(RoomId),
    /// A room of the "Recent searches" list: opened at once.
    RecentSearch(RoomId),
    /// Search the public spaces in the room directory, with the query prefilled.
    SearchPublicSpaces,
    /// Search the public rooms in the room directory, with the query prefilled.
    SearchPublicRooms,
    /// Open the start-chat dialog with the query prefilled.
    SearchPeople,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed in the search field.
    QueryChanged(String),
    /// The Clear link of the "Recent searches" section was clicked.
    ClearRecentSearches,
    /// Enter in the search field: chooses the highlighted result.
    Submit,
    /// A result was clicked.
    Activate(Choice),
    /// Up arrow: highlights the result above (wraps to the last one).
    MoveUp,
    /// Down arrow: highlights the result below (wraps to the first one).
    MoveDown,
    /// Escape: closes the dialog.
    Escape,
    /// A frame of the spinner, while a room opens.
    Tick(Instant),
    /// A tick of the preload dwell clock while a room stays highlighted.
    DwellTick(Instant),
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Open this room (selected in the room list).
    OpenRoom(RoomId),
    /// Search the messages for this query (trimmed, not empty).
    SearchMessages(String),
    /// Open the room directory with this query prefilled.
    SearchDirectory(String),
    /// Open the room directory with this query prefilled, listing spaces only.
    SearchSpaces(String),
    /// Open the start-chat dialog with this query prefilled.
    SearchPeople(String),
    /// Closed without a choice (Escape).
    Closed,
}

/// A space of the space bar as a room row: the switcher opens it like a room.
fn space_as_room(space: &SpaceSummary) -> RoomSummary {
    RoomSummary {
        id: space.id.clone(),
        name: space.name.clone(),
        avatar: space.avatar.clone(),
        last_message: None,
        timestamp_ms: None,
        unread_count: space.unread_count,
        highlight_count: space.highlight_count,
        marked_unread: false,
        topic: space.topic.clone(),
        is_dm: false,
        is_encrypted: false,
        is_favourite: false,
        is_low_priority: false,
        is_space: true,
        member_count: 0,
        membership: if space.invited {
            Membership::Invited
        } else {
            Membership::Joined
        },
    }
}

/// One row of the results: what it chooses and what it shows.
#[derive(Debug, Clone)]
struct Row {
    /// What the row chooses.
    choice: Choice,
    /// The ID the avatar is coloured and labelled from.
    avatar_id: String,
    /// The picture of the avatar, `None` when unset.
    avatar: Option<MxcUri>,
    /// The icon shown instead of an avatar (the "Search for" shortcuts).
    icon: Option<Icon>,
    /// The name shown first.
    name: String,
    /// The line shown under the name (may be empty).
    detail: String,
}

/// How a section draws its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectionKind {
    /// A vertical list of rows.
    List,
    /// A horizontal row of avatars and short names.
    RecentViewed,
}

/// A group of results under one heading.
#[derive(Debug)]
struct Section {
    /// The heading, already translated.
    heading: String,
    /// The rows of the group, never empty.
    rows: Vec<Row>,
    /// How the rows are laid out.
    kind: SectionKind,
    /// An optional action of the heading: its label and the message it sends.
    action: Option<(String, Message)>,
}

impl State {
    /// Opens the dialog with an empty query; `rooms` is the room list to search locally and
    /// `spaces` the spaces of the space bar, joined and invited: they are searched like rooms
    /// (the room list holds no joined space, and its invited ones are taken from `spaces`).
    pub fn open(&mut self, rooms: &[RoomSummary], spaces: &[SpaceSummary]) {
        self.reset();
        self.recent_searches_cleared = false;
        self.spaces = rooms
            .iter()
            .filter(|room| room.is_space)
            .map(|room| room.id.clone())
            .chain(spaces.iter().map(|space| space.id.clone()))
            .collect();
        self.rooms = rooms
            .iter()
            .filter(|room| !room.is_space)
            .cloned()
            .chain(spaces.iter().map(space_as_room))
            .collect();
        self.open = true;
        self.outcome = None;
        self.refresh();
    }

    /// Closes the dialog without an outcome (the app's modal was dismissed).
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Gives the dialog the recently viewed rooms and the recent searches, newest first.
    /// They stay across openings, so they are kept apart from [`State::open`].
    pub fn set_recents(
        &mut self,
        recently_viewed: &[RoomSummary],
        recent_searches: &[RoomSummary],
    ) {
        self.recently_viewed.clear();
        self.recently_viewed
            .extend(recently_viewed.iter().take(MAX_RECENTLY_VIEWED).cloned());
        self.recent_searches.clear();
        self.recent_searches
            .extend(recent_searches.iter().take(MAX_RECENT_SEARCHES).cloned());
        if self.open {
            self.refresh();
        }
    }

    /// Whether the user cleared the recent searches since the app last took the change.
    pub fn take_recent_searches_cleared(&mut self) -> bool {
        std::mem::take(&mut self.recent_searches_cleared)
    }

    /// Applies a core event (user search and directory results, joined rooms, DMs).
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Rooms(RoomsEvt::UserSearchResults { request, users })
                if self.users_search.accepts(*request) =>
            {
                self.users_search = Search::Answered(*request);
                self.people = users.clone();
                self.refresh();
            }
            Event::Rooms(RoomsEvt::DirectoryPage { request, rooms, .. })
                if self.directory_search.accepts(*request) =>
            {
                self.directory_search = Search::Answered(*request);
                self.public = rooms.clone();
                self.refresh();
            }
            // A failed search counts as answered with no results.
            Event::Error {
                request: Some(request),
                ..
            } if self.users_search.awaits(*request) => {
                self.users_search = Search::Answered(*request);
                self.people.clear();
                self.refresh();
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.directory_search.awaits(*request) => {
                self.directory_search = Search::Answered(*request);
                self.public.clear();
                self.refresh();
            }
            Event::Rooms(RoomsEvt::DmReady { request, room, .. })
            | Event::Rooms(RoomsEvt::Joined { request, room })
                if self.is_pending(*request) =>
            {
                self.finish(Outcome::OpenRoom(room.clone()));
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.is_pending(*request) => {
                self.pending = None;
                self.failed = true;
            }
            _ => {}
        }
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the outcome once the dialog is done.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::QueryChanged(query) => self.set_query(query),
            Message::ClearRecentSearches => {
                self.recent_searches.clear();
                self.recent_searches_cleared = true;
                self.highlight = None;
                self.refresh();
            }
            Message::Submit => {
                if let Some(choice) = self.highlighted().cloned() {
                    self.activate(choice);
                }
            }
            Message::Activate(choice) => self.activate(choice),
            Message::MoveUp => self.step(false),
            Message::MoveDown => self.step(true),
            Message::Escape => self.finish(Outcome::Closed),
            Message::Tick(now) => {
                if let Some(pending) = self.pending.as_mut() {
                    pending.now = now;
                }
            }
            Message::DwellTick(now) => self.dwell_tick(now),
        }
        Task::none()
    }

    /// Renders the dialog body (search field and results). Only walks the cached sections.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;

        let placeholder = t!("w6-quick-switcher-placeholder");
        let field = text_field(None, &self.query, &placeholder, Message::QueryChanged)
            .id(field_id())
            .on_submit(Message::Submit);

        let highlighted = self.highlighted();
        let mut list = column![].spacing(tokens.space.x1);
        for section in &self.sections {
            let heading: Element<'_, Message> = text(section.heading.clone())
                .size(tokens.font.size_body_xs)
                .color(colors.text_secondary)
                .into();
            let heading: Element<'_, Message> = match &section.action {
                Some((label, message)) => row![
                    container(heading).width(Length::Fill),
                    kit::link(label.as_str(), Some(message.clone()))
                ]
                .align_y(Vertical::Center)
                .into(),
                None => heading,
            };
            // Inset like the rows, whose padding is `space.x4` on the left.
            list = list.push(container(heading).padding([0.0, tokens.space.x4]));
            if section.kind == SectionKind::RecentViewed {
                let items: Vec<Element<'_, Message>> = section
                    .rows
                    .iter()
                    .map(|entry| {
                        let selected = highlighted == Some(&entry.choice);
                        let on_press = self
                            .pending
                            .is_none()
                            .then(|| Message::Activate(entry.choice.clone()));
                        recent_view(entry.clone(), selected, on_press)
                    })
                    .collect();
                list = list.push(
                    container(row(items).spacing(tokens.space.x2).wrap())
                        .padding([0.0, tokens.space.x4]),
                );
                continue;
            }
            for entry in &section.rows {
                let selected = highlighted == Some(&entry.choice);
                let busy = self
                    .pending
                    .as_ref()
                    .filter(|pending| pending.choice == entry.choice)
                    .map(|pending| spinner::phase_at(pending.started, pending.now));
                let on_press = self
                    .pending
                    .is_none()
                    .then(|| Message::Activate(entry.choice.clone()));
                list = list.push(row_view(entry.clone(), selected, busy, on_press));
            }
        }

        if self.searching() && !self.has_matches() {
            list = list.push(
                text(t!("w11-search-quick-searching"))
                    .size(tokens.font.size_root)
                    .color(colors.text_secondary),
            );
        }
        if self.shows_no_results() {
            list = list.push(
                text(t!("w6-quick-switcher-no-results"))
                    .size(tokens.font.size_root)
                    .color(colors.text_secondary),
            );
        }
        if self.failed {
            list = list.push(error_text(t!("w6-quick-switcher-error")));
        }

        column![
            Element::from(field),
            scroll::vertical(list).width(Length::Fill)
        ]
        .spacing(tokens.space.x3)
        .into()
    }

    /// The task that gives the search field the keyboard focus. The app runs it when the
    /// dialog opens; [`State::open`] cannot return a task.
    pub fn focus_task() -> Task<Message> {
        operation::focus(field_id())
    }

    /// The keyboard of the dialog, and the spinner frames while a room opens. Nothing while
    /// the dialog is closed. Up, Down and Escape are taken even when the search field has
    /// the focus.
    pub fn subscription(&self) -> Subscription<Message> {
        if !self.open {
            return Subscription::none();
        }
        let keys = iced::event::listen_with(key_message);
        let mut subs = vec![keys];
        if self.pending.is_some() {
            subs.push(spinner::ticks().map(Message::Tick));
        }
        if self.dwell.is_some() {
            subs.push(iced::time::every(PRELOAD_TICK).map(Message::DwellTick));
        }
        Subscription::batch(subs)
    }

    /// Clears everything the dialog holds for the current query and opening.
    fn reset(&mut self) {
        self.open = false;
        self.rooms.clear();
        self.spaces.clear();
        self.query.clear();
        self.highlight = None;
        self.users_search = Search::Idle;
        self.directory_search = Search::Idle;
        self.people.clear();
        self.public.clear();
        self.sections.clear();
        self.pending = None;
        self.failed = false;
        self.dwell = None;
    }

    /// Sets whether the PreloadOnHover mod is on. Turning it off cancels a running dwell.
    pub fn set_preload_on_hover(&mut self, on: bool) {
        self.preload_on_hover = on;
        if !on {
            self.dwell = None;
        }
    }

    /// Sets how eagerly the PreloadOnHover mod preloads (its aggressiveness level).
    pub fn set_preload_aggressiveness(&mut self, level: PreloadAggressiveness) {
        self.preload_aggressiveness = level;
    }

    /// Sets the room open behind the dialog: it is never preloaded.
    pub fn set_open_room(&mut self, room: Option<RoomId>) {
        self.open_room = room;
        if self
            .dwell
            .as_ref()
            .is_some_and(|dwell| Some(&dwell.room) == self.open_room.as_ref())
        {
            self.dwell = None;
        }
    }

    /// The highlighted room to preload, if any: the mod is on, the highlighted result is
    /// a joined room we have, and it is not the open room.
    fn preloadable_room(&self) -> Option<RoomId> {
        if !self.preload_on_hover || !self.open {
            return None;
        }
        let Choice::Room(room) = self.highlighted()? else {
            return None;
        };
        if self.open_room.as_ref() == Some(room) {
            return None;
        }
        self.rooms
            .iter()
            .find(|candidate| &candidate.id == room)
            .filter(|candidate| candidate.membership == Membership::Joined)
            .map(|candidate| candidate.id.clone())
    }

    /// How long a highlighted result waits before its room is preloaded at the current level.
    fn preload_dwell(&self) -> Duration {
        match self.preload_aggressiveness {
            PreloadAggressiveness::Light => PRELOAD_DWELL_LIGHT,
            PreloadAggressiveness::Balanced => PRELOAD_DWELL,
            PreloadAggressiveness::Aggressive => Duration::ZERO,
        }
    }

    /// Queues the preload of `room` at the current aggressiveness level.
    fn queue_preload(&mut self, room: RoomId) {
        self.outbox.push(Command::Timeline(TimelineCmd::Preload {
            room,
            aggressiveness: self.preload_aggressiveness,
        }));
    }

    /// (Re)starts the preload dwell for the room highlighted now, if any. The Aggressive
    /// level preloads it at once, without a dwell.
    fn arm_dwell(&mut self) {
        self.dwell = None;
        let Some(room) = self.preloadable_room() else {
            return;
        };
        if self.preload_dwell().is_zero() {
            self.queue_preload(room);
        } else {
            self.dwell = Some(Dwell {
                room,
                since: Instant::now(),
            });
        }
    }

    /// Advances the preload dwell to `now`: once the dwell has passed on the same
    /// highlighted room, the preload is asked for once. Eligibility is checked again, so
    /// a highlight or result change meanwhile is not preloaded by mistake.
    fn dwell_tick(&mut self, now: Instant) {
        let Some(dwell) = &self.dwell else {
            return;
        };
        if now.saturating_duration_since(dwell.since) < self.preload_dwell() {
            return;
        }
        let room = dwell.room.clone();
        self.dwell = None;
        if self.preloadable_room().as_ref() == Some(&room) {
            self.queue_preload(room);
        }
    }

    /// Ends the dialog with `outcome`, which the app takes with [`State::take_outcome`].
    fn finish(&mut self, outcome: Outcome) {
        self.reset();
        self.outcome = Some(outcome);
    }

    /// Whether `request` is the one a room is being opened with.
    fn is_pending(&self, request: RequestId) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.request == request)
    }

    /// Whether a people or public room search is still awaited.
    fn searching(&self) -> bool {
        self.users_search.is_waiting() || self.directory_search.is_waiting()
    }

    /// Whether the dialog says "No results": nothing local or remote matches a query long
    /// enough to be searched, and no search is still awaited.
    fn shows_no_results(&self) -> bool {
        !self.has_matches()
            && self.query.trim().chars().count() >= MIN_SEARCH_CHARS
            && !self.searching()
    }

    /// Whether a room, a person or a public room matches (the shortcuts do not count).
    fn has_matches(&self) -> bool {
        self.rows().any(|row| {
            matches!(
                row.choice,
                Choice::Room(_) | Choice::Person(_) | Choice::Public(_)
            )
        })
    }

    /// Stores the new query and, when it is long enough, asks the core for people and public
    /// rooms. The results of the previous query are dropped, and the answers to it are stale.
    fn set_query(&mut self, query: String) {
        self.query = query;
        self.highlight = None;
        self.people.clear();
        self.public.clear();
        let term = self.query.trim().to_owned();
        if term.chars().count() < MIN_SEARCH_CHARS {
            self.users_search = Search::Idle;
            self.directory_search = Search::Idle;
        } else {
            let users = RequestId::next();
            let directory = RequestId::next();
            self.outbox.push(Command::Rooms(RoomsCmd::SearchUsers {
                request: users,
                term: term.clone(),
                limit: MAX_PEOPLE as u64,
            }));
            self.outbox.push(Command::Rooms(RoomsCmd::SearchDirectory {
                request: directory,
                server: None,
                term,
                since: None,
                limit: DIRECTORY_LIMIT,
                room_type: None,
            }));
            self.users_search = Search::Waiting(users);
            self.directory_search = Search::Waiting(directory);
        }
        self.refresh();
    }

    /// Recomputes the result groups from the room list, the query and the last answers,
    /// and restarts the preload dwell for the room highlighted in them.
    fn refresh(&mut self) {
        self.sections = self.compute_sections();
        self.arm_dwell();
    }

    /// Moves the highlight one result down (`forward`) or up, wrapping around the ends.
    fn step(&mut self, forward: bool) {
        let count = self.rows().count();
        if count == 0 {
            return;
        }
        let current = self.highlighted_index().unwrap_or(0);
        let next = if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        let chosen = self.rows().nth(next).map(|row| row.choice.clone());
        self.highlight = chosen;
        self.arm_dwell();
    }

    /// Chooses a result. A room is opened at once; a person or a public room is opened when
    /// the core answers. One opening at a time: a choice made while waiting is ignored.
    fn activate(&mut self, choice: Choice) {
        if self.pending.is_some() {
            return;
        }
        self.failed = false;
        match choice {
            Choice::Room(room) => self.finish(Outcome::OpenRoom(room)),
            Choice::Messages => {
                let query = self.query.trim().to_owned();
                self.finish(Outcome::SearchMessages(query));
            }
            Choice::RecentlyViewed(room) | Choice::RecentSearch(room) => {
                self.finish(Outcome::OpenRoom(room));
            }
            Choice::SearchPublicSpaces => {
                let query = self.query.trim().to_owned();
                self.finish(Outcome::SearchSpaces(query));
            }
            Choice::SearchPublicRooms => {
                let query = self.query.trim().to_owned();
                self.finish(Outcome::SearchDirectory(query));
            }
            Choice::SearchPeople => {
                let query = self.query.trim().to_owned();
                self.finish(Outcome::SearchPeople(query));
            }
            Choice::Person(user) => {
                let request = RequestId::next();
                self.outbox.push(Command::Rooms(RoomsCmd::CreateDm {
                    request,
                    user: user.clone(),
                }));
                self.wait(request, Choice::Person(user));
            }
            Choice::Public(room) => {
                let Some(hit) = self.public.iter().find(|hit| hit.room == room) else {
                    return;
                };
                let target = hit
                    .alias
                    .clone()
                    .unwrap_or_else(|| room.as_str().to_owned());
                let via = server_of(&target).into_iter().collect();
                let request = RequestId::next();
                self.outbox.push(Command::Rooms(RoomsCmd::JoinRoom {
                    request,
                    target,
                    via,
                }));
                self.wait(request, Choice::Public(room));
            }
        }
    }

    /// Records the opening that waits for `request`.
    fn wait(&mut self, request: RequestId, choice: Choice) {
        let started = Instant::now();
        self.pending = Some(Pending {
            request,
            choice,
            started,
            now: started,
        });
    }

    /// Every shown result, in the order of the sections: what Up and Down move through.
    fn rows(&self) -> impl Iterator<Item = &Row> {
        self.sections.iter().flat_map(|section| section.rows.iter())
    }

    /// The position of the highlighted result among [`State::rows`], `None` when the
    /// highlight is not shown (or not set).
    fn highlighted_index(&self) -> Option<usize> {
        let choice = self.highlight.as_ref()?;
        self.rows().position(|row| &row.choice == choice)
    }

    /// The result the view highlights and Enter chooses: the highlighted one while it is
    /// shown, else the first one. `None` when nothing is shown.
    fn highlighted(&self) -> Option<&Choice> {
        let index = self.highlighted_index().unwrap_or(0);
        self.rows().nth(index).map(|row| &row.choice)
    }

    /// The local rooms matching the query (case-insensitive), joined ones first, at most
    /// [`MAX_ROOMS`]. An empty query matches every room.
    fn room_hits(&self) -> Vec<&RoomSummary> {
        let term = self.query.trim().to_lowercase();
        let mut hits: Vec<&RoomSummary> = self
            .rooms
            .iter()
            .filter(|room| room.name.to_lowercase().contains(&term))
            .collect();
        hits.sort_by_key(|room| room.membership != Membership::Joined);
        hits.truncate(MAX_ROOMS);
        hits
    }

    /// The public rooms of the last answer that are neither in the local list nor a space
    /// of the room list, at most [`MAX_PUBLIC`].
    fn public_hits(&self) -> Vec<&DirectoryRoom> {
        self.public
            .iter()
            .filter(|hit| !self.spaces.contains(&hit.room))
            .filter(|hit| !self.rooms.iter().any(|room| room.id == hit.room))
            .take(MAX_PUBLIC)
            .collect()
    }

    /// The result groups, in display order; empty groups are left out. An empty query shows
    /// the recently viewed row, the recent searches and the "Search for" entries; a typed query
    /// shows the matching rooms, people and public rooms, then the same "Search for" entries.
    fn compute_sections(&self) -> Vec<Section> {
        let mut sections = Vec::new();
        let term = self.query.trim();

        if term.is_empty() {
            let viewed: Vec<Row> = self
                .recently_viewed
                .iter()
                .take(MAX_RECENTLY_VIEWED)
                .map(|room| recent_row(room, Choice::RecentlyViewed(room.id.clone())))
                .collect();
            if !viewed.is_empty() {
                sections.push(Section {
                    heading: t!("w6-quick-switcher-recently-viewed"),
                    rows: viewed,
                    kind: SectionKind::RecentViewed,
                    action: None,
                });
            }
            let searches: Vec<Row> = self
                .recent_searches
                .iter()
                .take(MAX_RECENT_SEARCHES)
                .map(|room| recent_row(room, Choice::RecentSearch(room.id.clone())))
                .collect();
            if !searches.is_empty() {
                sections.push(Section {
                    heading: t!("w6-quick-switcher-recent-searches"),
                    rows: searches,
                    kind: SectionKind::List,
                    action: Some((t!("w6-quick-switcher-clear"), Message::ClearRecentSearches)),
                });
            }
        } else {
            let rooms: Vec<Row> = self.room_hits().into_iter().map(room_row).collect();
            push_section(&mut sections, t!("w6-quick-switcher-rooms"), rooms);

            let people: Vec<Row> = self
                .people
                .iter()
                .take(MAX_PEOPLE)
                .map(person_row)
                .collect();
            push_section(&mut sections, t!("w6-quick-switcher-people"), people);

            let public: Vec<Row> = self.public_hits().into_iter().map(public_row).collect();
            push_section(&mut sections, t!("w6-quick-switcher-public"), public);
        }

        let search_rows = vec![
            search_row(
                Choice::SearchPublicSpaces,
                Icon::Space,
                t!("w6-quick-switcher-public-spaces"),
            ),
            search_row(
                Choice::SearchPublicRooms,
                Icon::Room,
                t!("w6-quick-switcher-public"),
            ),
            search_row(
                Choice::SearchPeople,
                Icon::User,
                t!("w6-quick-switcher-people"),
            ),
            search_row(
                Choice::Messages,
                Icon::Chat,
                t!("w6-quick-switcher-messages"),
            ),
        ];
        let heading = if term.is_empty() {
            t!("w6-quick-switcher-search-for")
        } else {
            t!("w6-quick-switcher-search-for-query", query = term)
        };
        sections.push(Section {
            heading,
            rows: search_rows,
            kind: SectionKind::List,
            action: None,
        });

        sections
    }
}

/// Adds a group under `heading`, unless it has no rows.
fn push_section(sections: &mut Vec<Section>, heading: String, rows: Vec<Row>) {
    if !rows.is_empty() {
        sections.push(Section {
            heading,
            rows,
            kind: SectionKind::List,
            action: None,
        });
    }
}

/// The row of a room in the "Recently viewed" row or the "Recent searches" list.
fn recent_row(room: &RoomSummary, choice: Choice) -> Row {
    Row {
        choice,
        avatar_id: room.id.as_str().to_owned(),
        avatar: room.avatar.clone(),
        icon: None,
        name: room.name.clone(),
        detail: room.last_message.clone().unwrap_or_default(),
    }
}

/// A "Search for" shortcut row.
fn search_row(choice: Choice, icon: Icon, name: String) -> Row {
    Row {
        choice,
        avatar_id: String::new(),
        avatar: None,
        icon: Some(icon),
        name,
        detail: String::new(),
    }
}

/// The row of a local room.
fn room_row(room: &RoomSummary) -> Row {
    let detail = if room.membership == Membership::Invited {
        t!("w6-room-list-invited")
    } else {
        String::new()
    };
    Row {
        choice: Choice::Room(room.id.clone()),
        avatar_id: room.id.as_str().to_owned(),
        avatar: room.avatar.clone(),
        icon: None,
        name: room.name.clone(),
        detail,
    }
}

/// The row of a person: the display name, with the user ID under it when there is a name.
fn person_row(user: &UserHit) -> Row {
    let (name, detail) = match &user.display_name {
        Some(name) => (name.clone(), user.id.as_str().to_owned()),
        None => (user.id.as_str().to_owned(), String::new()),
    };
    Row {
        choice: Choice::Person(user.id.clone()),
        avatar_id: user.id.as_str().to_owned(),
        avatar: user.avatar.clone(),
        icon: None,
        name,
        detail,
    }
}

/// The row of a public room: its name (or alias), with the alias and the member count under it.
fn public_row(room: &DirectoryRoom) -> Row {
    let members = t!("w6-quick-switcher-members", count = room.member_count);
    let (name, detail) = match (&room.name, &room.alias) {
        (Some(name), Some(alias)) => (
            name.clone(),
            t!(
                "w6-quick-switcher-alias-members",
                alias = alias.as_str(),
                members = members.as_str()
            ),
        ),
        (Some(name), None) => (name.clone(), members),
        (None, Some(alias)) => (alias.clone(), members),
        (None, None) => (room.room.as_str().to_owned(), members),
    };
    Row {
        choice: Choice::Public(room.room.clone()),
        avatar_id: room.room.as_str().to_owned(),
        avatar: room.avatar.clone(),
        icon: None,
        name,
        detail,
    }
}

/// The server part of a room ID or alias (`!id:server`, `#alias:server`), used as the
/// server to join through.
fn server_of(id: &str) -> Option<String> {
    id.split_once(':').map(|(_, server)| server.to_owned())
}

/// The stable ID of the search field.
fn field_id() -> widget::Id {
    widget::Id::new(FIELD_ID)
}

/// The keyboard shortcuts of the dialog: Up, Down and Escape, whatever widget has the focus.
fn key_message(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) = event else {
        return None;
    };
    match key {
        Key::Named(Named::ArrowUp) => Some(Message::MoveUp),
        Key::Named(Named::ArrowDown) => Some(Message::MoveDown),
        Key::Named(Named::Escape) => Some(Message::Escape),
        _ => None,
    }
}

/// One item of the "Recently viewed" row: an avatar over the room name, all clickable.
fn recent_view<'a>(entry: Row, selected: bool, on_press: Option<Message>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let avatar: Element<'a, Message> = Avatar::new(&entry.avatar_id, Some(&entry.name))
        .mxc(entry.avatar.as_ref())
        .size(avatar::LG)
        .square()
        .view();
    // Shrink so the column's centre alignment centres the label under the avatar; a name
    // wider than the tile is cut with an ellipsis at the tile's width.
    let name = ellipsis(streamer::name(&entry.name).into_owned())
        .size(tokens.font.size_body_sm)
        .color(colors.text_primary)
        .width(Length::Shrink);
    let content = column![avatar, name]
        .spacing(tokens.space.x1)
        .align_x(iced::alignment::Horizontal::Center)
        .width(Length::Fixed(RECENT_ITEM_WIDTH));
    let selected_background = selected.then_some(colors.bg_subtle_secondary);
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    button_widget(
        container(content)
            .padding([tokens.space.x1, tokens.space.x1])
            .width(Length::Fixed(RECENT_ITEM_WIDTH)),
    )
    .on_press_maybe(on_press)
    .padding(0)
    .style(move |_, status: Status| {
        let background = match status {
            Status::Pressed => Some(pressed_background),
            Status::Hovered => Some(hovered_background),
            Status::Active | Status::Disabled => selected_background,
        };
        button::Style {
            background: background.map(iced::Background::Color),
            border: Border {
                radius: tokens.radius.md.into(),
                ..Border::default()
            },
            ..button::Style::default()
        }
    })
    .into()
}

/// One result row: avatar, name and detail, and a spinner when it is being opened (`busy`
/// is its phase). The whole row is a button sending `on_press`, which is `None` while
/// another room opens.
fn row_view<'a>(
    entry: Row,
    selected: bool,
    busy: Option<f32>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let leading: Element<'a, Message> = match entry.icon {
        Some(icon) => container(icon::icon(icon, SEARCH_ICON_SIZE, colors.icon_secondary))
            .width(Length::Fixed(avatar::MD))
            .height(Length::Fixed(avatar::MD))
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center)
            .into(),
        None => Avatar::new(&entry.avatar_id, Some(&entry.name))
            .mxc(entry.avatar.as_ref())
            .view(),
    };
    let name = text(streamer::name(&entry.name).into_owned())
        .size(tokens.font.size_body_md)
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let name = container(name).width(Length::Fill).clip(true);
    // A row without a detail is one line: an empty detail would still take a line of height and
    // push the name above the avatar's centre.
    let body: Element<'a, Message> = if entry.detail.is_empty() {
        name.into()
    } else {
        let detail = text(entry.detail)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .wrapping(Wrapping::None);
        let detail = container(detail).width(Length::Fill).clip(true);
        column![name, detail]
            .spacing(tokens.space.x1)
            .width(Length::Fill)
            .into()
    };

    let trailing: Element<'a, Message> = match busy {
        Some(phase) => spinner::spinner(SPINNER_SIZE, phase),
        None => Space::new().into(),
    };
    let content = row![leading, body, trailing]
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center);

    let selected_background = selected.then_some(colors.bg_subtle_secondary);
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    let text_color = colors.text_primary;
    button_widget(
        container(content)
            .padding([tokens.space.x2, tokens.space.x4])
            .width(Length::Fill),
    )
    .on_press_maybe(on_press)
    .padding(0)
    .width(Length::Fill)
    .style(move |_, status: Status| {
        let background = match status {
            Status::Pressed => Some(pressed_background),
            Status::Hovered => Some(hovered_background),
            Status::Active | Status::Disabled => selected_background,
        };
        button::Style {
            background: background.map(iced::Background::Color),
            text_color,
            ..button::Style::default()
        }
    })
    .into()
}

#[cfg(test)]
mod tests;
