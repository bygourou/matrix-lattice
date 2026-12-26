//! Message search (F16): the messages of the open room, or of all the joined rooms, from the
//! local index and the server (core search, W4). While it is open the search replaces the room
//! pane: the query and the scope on top, then the results, paged by "Load more", and the state
//! of the index. With the search filters on ([`filters`]), `from:`, `in:`, `has:`, `before:` and
//! `after:` narrow the search, which then runs on the local index only. A click on a hit closes the search and opens its room at the event.

mod filters;
mod filters_view;
mod results;
mod syntax;

use crate::theme::fonts::text;
use core_api::rooms::RoomSummary;
use core_api::search::{
    FilteredPage, IndexState, SearchCmd, SearchEvt, SearchFilters, SearchHit, SearchScope,
};
use core_api::{Area, Command, Event, EventId, ListDiff, RequestId, RoomId, UserId};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{self, Column, container, operation, row};
use iced::{Element, Length, Subscription, Task};

use self::filters::{Filters, Next, Place};
pub use self::syntax::Kind as FilterKind;
use crate::display_prefs::DisplayPrefs;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::text_field::text_field;
use crate::widgets::time::{format_day, local_zone};
use crate::widgets::virtual_list;

/// Messages before and after each hit that the search asks for.
const CONTEXT: u8 = 1;

/// Side of the close button's icon, in logical pixels.
const ICON_SIZE: f32 = 20.0;

/// Distance from the end of the results, in logical pixels, that asks the next page.
const NEAR_END: f32 = 200.0;

/// Which messages the search looks in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    /// The open room.
    #[default]
    ThisRoom,
    /// Every joined room.
    AllRooms,
}

/// What the results area shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// No query has been run.
    Idle,
    /// The first page is on its way.
    Loading,
    /// The search failed and there is nothing to show.
    Failed,
    /// The search ran and found nothing.
    NoResults,
    /// Hits are shown.
    Results,
    /// A typed filter needs a change or a choice before the search runs.
    Blocked,
    /// The filtered search looked at many messages without a hit, and can look further back.
    NothingYet,
    /// There is no local index for a filtered search. `available`: it is only switched off.
    NoIndex {
        /// Whether it can be switched on.
        available: bool,
    },
}

/// The query last run, with its scope: the "Load more" pages continue it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Run {
    query: String,
    scope: Scope,
    /// Empty: an ordinary search.
    filters: SearchFilters,
}

impl Run {
    /// The hits can come from several rooms: they are grouped.
    fn many_rooms(&self) -> bool {
        match self.filters.rooms.len() {
            0 => self.scope == Scope::AllRooms,
            count => count > 1,
        }
    }
}

/// The request in flight. `append` marks a page after the first one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pending {
    request: RequestId,
    append: bool,
}

/// Screen state.
#[derive(Debug)]
pub struct State {
    /// The search is shown in place of the room pane.
    open: bool,
    /// The query as typed.
    query: String,
    /// Where the search looks.
    scope: Scope,
    /// The open room: the anchor of the room scope. `None` when no room is open.
    room: Option<RoomId>,
    /// The joined rooms, for the group names of the all rooms scope.
    rooms: Vec<RoomSummary>,
    /// The account display settings (the clock format of the results).
    prefs: DisplayPrefs,
    /// The local index state, once reported.
    index: Option<IndexState>,
    /// The query last run.
    run: Option<Run>,
    /// The request in flight. Answers to other requests are stale and ignored.
    pending: Option<Pending>,
    /// The last run got its first answer (which may be empty).
    answered: bool,
    /// The last request failed.
    failed: bool,
    /// The hits of the last run, in display order.
    hits: Vec<SearchHit>,
    /// Token of the next page of the last run.
    next_page: Option<String>,
    /// The rows of the results (room groups and hits).
    rows: virtual_list::State<results::Row>,
    /// The filters of the query (off unless the account turned the feature on).
    filters: Filters,
    /// What the last filtered page says about itself.
    page: Option<FilteredPage>,
    /// The day the index goes back to in the room searched, from the first filtered page.
    oldest_ms: Option<u64>,
    /// The filtered search has no index to run on.
    no_index: Option<bool>,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            scope: Scope::default(),
            room: None,
            rooms: Vec::new(),
            prefs: DisplayPrefs::default(),
            index: None,
            run: None,
            pending: None,
            answered: false,
            failed: false,
            hits: Vec::new(),
            next_page: None,
            rows: virtual_list::State::new(Vec::new()),
            filters: Filters::default(),
            page: None,
            oldest_ms: None,
            no_index: None,
            outbox: Vec::new(),
            intents: Vec::new(),
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The query changed.
    Input(String),
    /// Run the query (Enter in the field).
    Submit,
    /// Choose where the search looks.
    SetScope(Scope),
    /// Fetch the next page of the results.
    LoadMore,
    /// Open the hit at this index of the results.
    Open(usize),
    /// Close the search and go back to the room.
    Close,
    /// The link under the index line: open the settings where the local index is switched on.
    OpenIndexSettings,
    /// Pick the filter suggestion at this index.
    PickFilter(usize),
    /// Move the choice of the suggestions down, or up.
    StepFilter {
        /// Down.
        down: bool,
    },
    /// Take away the filter chip at this index.
    RemoveFilter(usize),
    /// Start typing this filter (its button).
    StartFilter(FilterKind),
    /// A message of the results list (scrolling, measures).
    List(virtual_list::Message),
}

/// What the search asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Open this room at this event (a hit was clicked). The app jumps to the event, then opens
    /// the room.
    OpenEvent {
        /// The room of the hit.
        room: RoomId,
        /// The event of the hit.
        event: EventId,
    },
    /// Open the user settings at the security section, where the search index is switched on.
    /// The app closes the search first.
    OpenIndexSettings,
}

impl State {
    /// Opens the search with a new query. `anchor` is the open room: the room scope looks in it,
    /// without a room the search looks in all the rooms.
    pub fn open(&mut self, anchor: Option<RoomId>) {
        self.open = true;
        self.scope = if anchor.is_some() {
            Scope::ThisRoom
        } else {
            Scope::AllRooms
        };
        self.room = anchor;
        self.query.clear();
        self.filters.clear();
        self.clear_results();
        self.outbox.push(Command::Search(SearchCmd::WatchIndex));
    }

    /// Runs `query` in the current scope, as if it had been typed and submitted.
    pub fn run_query(&mut self, query: String) {
        self.query = query;
        self.run();
    }

    /// Closes the search. Answers still in flight are ignored.
    pub fn close(&mut self) {
        self.open = false;
        self.pending = None;
        self.filters.stop();
    }

    /// Turns the search filters on or off (the "Search filters" feature). `me` is the account.
    pub fn set_filters(&mut self, enabled: bool, me: Option<&UserId>) {
        if self.filters.set(enabled, me) {
            self.clear_results();
        }
    }

    /// Closes the filter suggestions (Escape), and gives the field its focus back: Escape took it.
    /// `None` when they were not open.
    pub fn close_suggestions(&mut self) -> Option<Task<Message>> {
        self.filters.close_menu().then(focus_field)
    }

    /// The Up and Down keys, while filter suggestions are open. They are taken even when the field
    /// has the focus.
    pub fn subscription(&self) -> Subscription<Message> {
        if self.open && self.filters.menu().is_some() {
            iced::event::listen_with(step_key)
        } else {
            Subscription::none()
        }
    }

    /// Whether the search is shown.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Keeps the joined rooms, for the group names of the all rooms scope. A room list change
    /// (a message arrived, the index may have taken it since) reruns a query that found nothing:
    /// the index gives no signal per message, so the panel would otherwise stay on "No messages
    /// found" until the query is typed again.
    pub fn set_rooms(&mut self, rooms: &[RoomSummary]) {
        self.rooms.clear();
        self.rooms.extend_from_slice(rooms);
        if self.status() == Status::NoResults && self.run.is_some() {
            self.run();
        }
    }

    /// Keeps the account display settings.
    pub fn set_prefs(&mut self, prefs: DisplayPrefs) {
        self.prefs = prefs;
    }

    /// What the results area shows.
    pub fn status(&self) -> Status {
        if !self.hits.is_empty() {
            Status::Results
        } else if self.pending.is_some() || self.filters.is_waiting() {
            Status::Loading
        } else if let Some(available) = self.no_index {
            Status::NoIndex { available }
        } else if self.is_blocked() {
            Status::Blocked
        } else if self.failed {
            Status::Failed
        } else if self.is_filtered() && self.next_page.is_some() {
            Status::NothingYet
        } else if self.answered {
            Status::NoResults
        } else {
            Status::Idle
        }
    }

    /// Whether a filter must be changed or chosen before the search runs.
    fn is_blocked(&self) -> bool {
        self.filters.problem().is_some() || self.filters.menu().is_some_and(|menu| menu.asked)
    }

    /// Whether the last run had filters.
    fn is_filtered(&self) -> bool {
        self.run.as_ref().is_some_and(|run| !run.filters.is_empty())
    }

    /// Keeps the index state. A filtered search that had no index runs once it is on, and one that
    /// found nothing runs again once the old messages are in.
    fn on_index(&mut self, index: IndexState) {
        let before = self.index.replace(index);
        let turned_on = self.no_index == Some(true) && index != IndexState::Disabled;
        let filled = self.status() == Status::NoResults
            && self.is_filtered()
            && index == IndexState::Idle
            && before != self.index;
        if self.open && (turned_on || filled) {
            self.run();
        }
    }

    /// Applies one event of the search area: the index state, and the answers to the request
    /// in flight. Other events are ignored.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        match event {
            Event::Search(SearchEvt::IndexStatus(state)) => self.on_index(*state),
            Event::Search(SearchEvt::Results {
                request,
                hits,
                next_page,
                filtered,
            }) => self.on_results(*request, hits.clone(), next_page.clone(), *filtered),
            Event::Search(SearchEvt::NoIndex { request, available })
                if self.is_pending(*request) =>
            {
                self.pending = None;
                self.no_index = Some(*available);
            }
            Event::Search(SearchEvt::FilterMatches {
                request,
                matches,
                more,
            }) => {
                let place = place(&self.room, self.scope);
                if self
                    .filters
                    .on_matches(*request, matches, *more, &mut self.query, place)
                {
                    self.run();
                }
            }
            Event::Error {
                area: Area::Search,
                request: Some(request),
                ..
            } => {
                if self.is_pending(*request) {
                    self.pending = None;
                    self.failed = true;
                } else {
                    self.filters.on_error(*request);
                }
            }
            _ => {}
        }
        Task::none()
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Input(query) => {
                self.query = query;
                let chips = self.filters.chips().len();
                let lookup = self
                    .filters
                    .typed(&mut self.query, place(&self.room, self.scope));
                self.look_up(lookup);
                // Hits of another query are stale: they go until Enter runs the new one.
                let same = self
                    .run
                    .as_ref()
                    .is_some_and(|run| run.query == self.query.trim());
                if !same || chips != self.filters.chips().len() {
                    self.clear_results();
                }
            }
            Message::Submit => match self
                .filters
                .row_for_enter(&self.query, place(&self.room, self.scope))
            {
                Some(index) => self.pick_filter(index),
                None => self.run(),
            },
            Message::PickFilter(index) => {
                self.pick_filter(index);
                return focus_field();
            }
            Message::StepFilter { down } => self.filters.step(down),
            Message::RemoveFilter(index) => {
                let ran = self.run.is_some() || self.no_index.is_some();
                if self.filters.remove(index) {
                    self.clear_results();
                    if ran {
                        self.run();
                    }
                }
            }
            Message::StartFilter(kind) => {
                let lookup =
                    self.filters
                        .start(kind, &mut self.query, place(&self.room, self.scope));
                self.look_up(lookup);
                self.clear_results();
                return focus_field();
            }
            Message::SetScope(scope) => self.set_scope(scope),
            Message::LoadMore => self.load_more(),
            Message::Open(index) => self.open_hit(index),
            Message::Close => self.close(),
            Message::OpenIndexSettings => self.intents.push(Intent::OpenIndexSettings),
            Message::List(message) => {
                if let virtual_list::Message::Scrolled(viewport) = &message {
                    self.on_scroll(
                        viewport.absolute_offset().y,
                        viewport.bounds().height,
                        viewport.content_bounds().height,
                    );
                }
                return self.rows.update(message).map(Message::List);
            }
        }
        Task::none()
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the requests to the app.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Renders the search, in place of the room pane.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;

        let title = text(t!("w11-search-title"))
            .size(tokens.font.size_heading_sm)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary);
        let field: Element<'_, Message> = text_field(
            None,
            &self.query,
            &t!("w11-search-placeholder"),
            Message::Input,
        )
        .id(field_id())
        .on_submit(Message::Submit)
        .into();
        let close = icon::icon_button_labelled(
            Icon::Close,
            ICON_SIZE,
            Some(Message::Close),
            &t!("w11-search-close"),
        );
        let top = row![title, container(field).width(Length::Fill), close]
            .spacing(tokens.space.x3)
            .align_y(iced::alignment::Vertical::Center);

        let this_room = self.room.is_some();
        let scopes = row![
            scope_button(
                t!("w11-search-scope-room"),
                Scope::ThisRoom,
                self.scope,
                this_room
            ),
            scope_button(
                t!("w11-search-scope-all"),
                Scope::AllRooms,
                self.scope,
                true
            ),
        ]
        .spacing(tokens.space.x2);

        let mut page = Column::new()
            .spacing(tokens.space.x3)
            .width(Length::Fill)
            .height(Length::Fill)
            .push(top);
        if self.filters.enabled() {
            page = page.push(filters_view::view(&self.filters, self.prefs));
        }
        // A chip that names rooms decides where the search looks.
        if !self.filters.has_rooms() {
            page = page.push(scopes);
        }
        if self.no_index.is_some() {
            // The body says all there is to say about the index.
        } else if !self.filters.chips().is_empty() {
            let oldest = self.oldest_ms.map(day_label);
            page = page.push(hint_sm(filters_view::coverage(oldest, self.index)));
        } else if let Some(line) = index_line(self.index) {
            page = page.push(index_notice(line, index_needs_settings(self.index)));
        }
        let body = match self.status() {
            Status::Idle if self.filters.enabled() => hint(t!("mod-search-filters-idle")),
            Status::Idle => hint(t!("w11-search-idle")),
            Status::Loading => hint(t!("w11-search-loading")),
            Status::Failed => hint(t!("w11-search-failed")),
            Status::NoResults if self.is_filtered() => hint(t!("mod-search-filters-no-results")),
            Status::NoResults => hint(t!("w11-search-no-results")),
            Status::Results => self.results_view(),
            Status::Blocked => match self.filters.problem() {
                Some(problem) => hint(filters_view::problem_text(problem)),
                None => widget::space().into(),
            },
            Status::NothingYet => self.nothing_yet(),
            Status::NoIndex { available: false } => hint(t!("mod-search-filters-no-index")),
            Status::NoIndex { available: true } => Column::new()
                .spacing(tokens.space.x2)
                .push(hint(t!("mod-search-filters-index-off")))
                .push(button::secondary(
                    &t!("w11-search-index-turn-on"),
                    Some(Message::OpenIndexSettings),
                ))
                .into(),
        };
        page = page.push(container(body).height(Length::Fill));

        container(page)
            .padding(tokens.space.x4)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// The results: the rows, then the footer (loading more, retry, or "Load more").
    fn results_view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let query = self.run.as_ref().map_or("", |run| run.query.as_str());
        let list = virtual_list::virtual_list(
            &self.rows,
            |row| results::row_view(row, &self.hits, query, self.prefs),
            Message::List,
        );
        let mut page = Column::new()
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .height(Length::Fill)
            .push(container(list).height(Length::Fill));
        if let Some(footer) = self.footer() {
            page = page.push(footer);
        }
        page.into()
    }

    /// A filtered page without a hit, that stopped before the end: how far it went, and the button
    /// to go on.
    fn nothing_yet(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let back = self.page.and_then(|page| page.searched_back_to_ms);
        let mut lines = Column::new().spacing(tokens.space.x2);
        if let Some(back) = back {
            lines = lines.push(hint(t!(
                "mod-search-filters-nothing-yet",
                date = day_label(back)
            )));
        }
        lines
            .push(button::secondary(
                &t!("mod-search-filters-further"),
                Some(Message::LoadMore),
            ))
            .into()
    }

    /// The line under the results: the next page, or what is happening to it.
    fn footer(&self) -> Option<Element<'_, Message>> {
        let tokens = theme::active();
        if self.pending.is_some() {
            Some(hint(t!("w11-search-loading-more")))
        } else if self.failed {
            Some(
                Column::new()
                    .spacing(tokens.space.x2)
                    .push(hint(t!("w11-search-failed")))
                    .push(button::secondary(
                        &t!("w11-search-retry"),
                        Some(Message::LoadMore),
                    ))
                    .into(),
            )
        } else if let Some(back) = self
            .page
            .filter(|_| self.next_page.is_some())
            .and_then(|page| page.searched_back_to_ms)
        {
            Some(
                Column::new()
                    .spacing(tokens.space.x2)
                    .push(hint(t!(
                        "mod-search-filters-looked-back",
                        date = day_label(back)
                    )))
                    .push(button::secondary(
                        &t!("mod-search-filters-further"),
                        Some(Message::LoadMore),
                    ))
                    .into(),
            )
        } else if self.next_page.is_some() {
            Some(button::secondary(&t!("w11-search-load-more"), Some(Message::LoadMore)).into())
        } else {
            None
        }
    }

    /// The search scope for `scope`, `None` when it has no room to look in.
    fn scope_of(&self, scope: Scope) -> Option<SearchScope> {
        match scope {
            Scope::ThisRoom => self.room.clone().map(SearchScope::Room),
            Scope::AllRooms => Some(SearchScope::AllRooms),
        }
    }

    /// Forgets the query, the hits and the request in flight.
    fn clear_results(&mut self) {
        self.run = None;
        self.pending = None;
        self.answered = false;
        self.failed = false;
        self.hits.clear();
        self.next_page = None;
        self.page = None;
        self.oldest_ms = None;
        self.no_index = None;
        self.rows.apply_diff(ListDiff::Reset(Vec::new()));
    }

    /// Sends a lookup of names for the filters.
    fn look_up(&mut self, lookup: Option<SearchCmd>) {
        self.outbox.extend(lookup.map(Command::Search));
    }

    /// Adds the suggested filter and searches with it.
    fn pick_filter(&mut self, index: usize) {
        if self.filters.pick(index, &mut self.query) {
            self.run();
        }
    }

    /// Whether `request` is the search in flight.
    fn is_pending(&self, request: RequestId) -> bool {
        self.pending
            .is_some_and(|pending| pending.request == request)
    }

    /// Runs the query from its first page, once the filters typed in it are read. A blank query
    /// without a filter only clears the results.
    fn run(&mut self) {
        self.clear_results();
        match self
            .filters
            .resolve(&mut self.query, place(&self.room, self.scope))
        {
            Next::Run => {}
            Next::Wait(lookup) => {
                self.look_up(Some(lookup));
                return;
            }
            Next::Stop => return,
        }
        let filters = self.filters.to_api();
        let query = self.query.trim().to_owned();
        if query.is_empty() && filters.is_empty() {
            return;
        }
        let Some(scope) = self.scope_of(self.scope) else {
            return;
        };
        let request = RequestId::next();
        self.pending = Some(Pending {
            request,
            append: false,
        });
        self.outbox.push(Command::Search(SearchCmd::Search {
            request,
            query: query.clone(),
            scope,
            page: None,
            context: CONTEXT,
            filters: filters.clone(),
        }));
        self.run = Some(Run {
            query,
            scope: self.scope,
            filters,
        });
    }

    /// Changes the scope. A query already run is run again in the new scope.
    fn set_scope(&mut self, scope: Scope) {
        if scope == self.scope || self.scope_of(scope).is_none() {
            return;
        }
        self.scope = scope;
        if self.run.is_some() {
            self.run();
        }
    }

    /// Asks the next page of the last run, unless a request is in flight.
    fn load_more(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (Some(token), Some(run)) = (self.next_page.clone(), self.run.clone()) else {
            return;
        };
        let Some(scope) = self.scope_of(run.scope) else {
            return;
        };
        let request = RequestId::next();
        self.pending = Some(Pending {
            request,
            append: true,
        });
        self.outbox.push(Command::Search(SearchCmd::Search {
            request,
            query: run.query,
            scope,
            page: Some(token),
            context: CONTEXT,
            filters: run.filters,
        }));
    }

    /// A scroll of the results: near their end, the next page is asked (once, since
    /// [`State::load_more`] does nothing while a page is in flight). The button stays as well.
    /// `offset`, `height` and `content` are the scroll offset, the viewport height and the
    /// height of the whole list.
    fn on_scroll(&mut self, offset: f32, height: f32, content: f32) {
        if content <= 0.0 {
            return;
        }
        if content - (offset + height) <= NEAR_END {
            self.load_more();
        }
    }

    /// Takes the answer to the request in flight. An answer to another request is stale.
    fn on_results(
        &mut self,
        request: RequestId,
        mut hits: Vec<SearchHit>,
        next_page: Option<String>,
        filtered: Option<FilteredPage>,
    ) {
        let Some(pending) = self.pending else {
            return;
        };
        if pending.request != request {
            return;
        }
        self.pending = None;
        self.answered = true;
        self.failed = false;
        self.next_page = next_page;
        self.page = filtered;
        if pending.append {
            // A message received since the page before moves the ones of a filtered search along.
            if filtered.is_some() {
                hits.retain(|hit| !self.hits.iter().any(|known| known.event == hit.event));
            }
            self.hits.extend(hits);
        } else {
            self.hits = hits;
            self.oldest_ms = filtered.and_then(|page| page.oldest_ms);
        }
        let grouped = self.run.as_ref().is_some_and(Run::many_rooms);
        let rows = results::group_rows(&self.hits, &self.rooms, grouped);
        self.rows.apply_diff(ListDiff::Reset(rows));
    }

    /// Closes the search and asks the app to open the room of the hit at `index`, at its event.
    fn open_hit(&mut self, index: usize) {
        let Some(hit) = self.hits.get(index).cloned() else {
            return;
        };
        self.close();
        self.intents.push(Intent::OpenEvent {
            room: hit.room,
            event: hit.event,
        });
    }
}

/// Where the filters are read from: the open room, and whether the search stays in it.
fn place(room: &Option<RoomId>, scope: Scope) -> Place<'_> {
    Place {
        room: room.as_ref(),
        only: scope == Scope::ThisRoom,
    }
}

/// The id of the search field.
fn field_id() -> widget::Id {
    widget::Id::new("message-search.field")
}

/// Gives the field the focus, the caret at its end: a filter was added or started there.
fn focus_field() -> Task<Message> {
    Task::batch([
        operation::focus(field_id()),
        operation::move_cursor_to_end(field_id()),
    ])
}

/// The Up and Down keys of the filter suggestions.
fn step_key(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) = event else {
        return None;
    };
    match key {
        Key::Named(Named::ArrowUp) => Some(Message::StepFilter { down: false }),
        Key::Named(Named::ArrowDown) => Some(Message::StepFilter { down: true }),
        _ => None,
    }
}

/// The local day of a time, as the filters write dates.
fn day_label(ms: u64) -> String {
    format_day(syntax::today(ms, &local_zone()))
}

/// A button of the scope toggle: the primary look when it is the current scope.
fn scope_button<'a>(
    label: String,
    scope: Scope,
    current: Scope,
    enabled: bool,
) -> Element<'a, Message> {
    let press = enabled.then_some(Message::SetScope(scope));
    if scope == current {
        button::primary(&label, press).into()
    } else {
        button::secondary(&label, press).into()
    }
}

/// A line of secondary text in place of the results.
fn hint<'a>(line: String) -> Element<'a, Message> {
    let tokens = theme::active();
    text(line)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_secondary)
        .into()
}

/// A smaller [`hint`], above the results.
fn hint_sm<'a>(line: String) -> Element<'a, Message> {
    let tokens = theme::active();
    text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .into()
}

/// The line about the local index, with a link to the settings when the index is off or
/// unreadable (`link`): the index is switched on there.
fn index_notice<'a>(line: String, link: bool) -> Element<'a, Message> {
    let tokens = theme::active();
    let line = text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary);
    if !link {
        return line.into();
    }
    row![
        line,
        button::link(
            &t!("w11-search-index-turn-on"),
            Some(Message::OpenIndexSettings)
        )
    ]
    .spacing(tokens.space.x2)
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

/// Whether the index line has the link to the settings: the index is off, or unreadable.
fn index_needs_settings(index: Option<IndexState>) -> bool {
    matches!(index, Some(IndexState::Disabled | IndexState::Unreadable))
}

/// The line about the local index, `None` until the index state is known.
fn index_line(index: Option<IndexState>) -> Option<String> {
    Some(match index? {
        IndexState::Disabled => t!("w11-search-index-disabled"),
        IndexState::Idle => t!("w11-search-index-idle"),
        IndexState::Crawling {
            rooms_done,
            rooms_total,
        } => t!(
            "w11-search-index-crawling",
            done = rooms_done.to_string(),
            total = rooms_total.to_string()
        ),
        IndexState::Unreadable => t!("w11-search-index-unreadable"),
    })
}

#[cfg(test)]
mod filter_tests;

#[cfg(test)]
mod tests {
    use core_api::search::HitSource;
    use core_api::{EventId, UserId};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:example.org")
    }

    fn hit(room: &str, event: &str) -> SearchHit {
        SearchHit {
            room: RoomId::from(room),
            event: EventId::from(event),
            sender: UserId::from("@ann:example.org"),
            sender_name: None,
            ts_ms: 0,
            body: "hello there".to_owned(),
            score: None,
            source: HitSource::Local,
            before: Vec::new(),
            after: Vec::new(),
        }
    }

    fn results(request: RequestId, hits: Vec<SearchHit>, next_page: Option<&str>) -> Event {
        Event::Search(SearchEvt::Results {
            request,
            hits,
            next_page: next_page.map(str::to_owned),
            filtered: None,
        })
    }

    /// The search commands in the outbox, in order.
    fn take_searches(state: &mut State) -> Vec<SearchCmd> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Search(cmd @ SearchCmd::Search { .. }) => Some(cmd),
                _ => None,
            })
            .collect()
    }

    /// The request of the only search command of the outbox.
    fn only_request(state: &mut State) -> RequestId {
        let searches = take_searches(state);
        assert_eq!(searches.len(), 1, "one search expected: {searches:?}");
        match &searches[0] {
            SearchCmd::Search { request, .. } => *request,
            other => panic!("not a search: {other:?}"),
        }
    }

    #[test]
    fn search_sends_query_with_scope() {
        let mut state = State::default();
        state.open(Some(room()));
        assert!(state.is_open());
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Search(SearchCmd::WatchIndex)]
        ));

        let _ = state.update(Message::Input("  hello ".to_owned()));
        let _ = state.update(Message::Submit);
        let searches = take_searches(&mut state);
        match searches.as_slice() {
            [
                SearchCmd::Search {
                    query,
                    scope,
                    page,
                    context,
                    ..
                },
            ] => {
                assert_eq!(query, "hello");
                assert_eq!(scope, &SearchScope::Room(room()));
                assert_eq!(page, &None);
                assert_eq!(*context, CONTEXT);
            }
            other => panic!("unexpected commands: {other:?}"),
        }

        state.open(None);
        let _ = state.take_outbox();
        let _ = state.update(Message::Input("hello".to_owned()));
        let _ = state.update(Message::Submit);
        match take_searches(&mut state).as_slice() {
            [SearchCmd::Search { scope, .. }] => assert_eq!(scope, &SearchScope::AllRooms),
            other => panic!("unexpected commands: {other:?}"),
        }
    }

    #[test]
    fn scope_toggle_reruns_query() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.take_outbox();
        let _ = state.update(Message::Input("hi".to_owned()));
        let _ = state.update(Message::Submit);
        let first = only_request(&mut state);

        let _ = state.update(Message::SetScope(Scope::AllRooms));
        let second = only_request(&mut state);
        assert_ne!(first, second);

        // The same scope again asks nothing.
        let _ = state.update(Message::SetScope(Scope::AllRooms));
        assert!(take_searches(&mut state).is_empty());

        let _ = state.update(Message::SetScope(Scope::ThisRoom));
        match take_searches(&mut state).as_slice() {
            [SearchCmd::Search { scope, .. }] => assert_eq!(scope, &SearchScope::Room(room())),
            other => panic!("unexpected commands: {other:?}"),
        }
    }

    #[test]
    fn scope_toggle_without_room_does_nothing() {
        let mut state = State::default();
        state.open(None);
        let _ = state.take_outbox();
        let _ = state.update(Message::Input("hi".to_owned()));
        let _ = state.update(Message::Submit);
        let _ = take_searches(&mut state);
        let _ = state.update(Message::SetScope(Scope::ThisRoom));
        assert!(take_searches(&mut state).is_empty());
    }

    #[test]
    fn stale_results_ignored() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.update(Message::Input("a".to_owned()));
        let _ = state.update(Message::Submit);
        let old = only_request(&mut state);
        let _ = state.update(Message::Input("b".to_owned()));
        let _ = state.update(Message::Submit);
        let current = only_request(&mut state);

        let _ = state.on_event(&results(old, vec![hit("!room:example.org", "$1")], None));
        assert_eq!(state.status(), Status::Loading);

        let _ = state.on_event(&results(current, Vec::new(), None));
        assert_eq!(state.status(), Status::NoResults);
    }

    #[test]
    fn next_page_appends() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.update(Message::Input("a".to_owned()));
        let _ = state.update(Message::Submit);
        let first = only_request(&mut state);
        let _ = state.on_event(&results(
            first,
            vec![hit("!room:example.org", "$1")],
            Some("page-2"),
        ));
        assert_eq!(state.status(), Status::Results);

        let _ = state.update(Message::LoadMore);
        let second = match take_searches(&mut state).as_slice() {
            [
                SearchCmd::Search {
                    request,
                    page: Some(page),
                    ..
                },
            ] if page == "page-2" => *request,
            other => panic!("unexpected commands: {other:?}"),
        };
        // A page in flight is not asked twice.
        let _ = state.update(Message::LoadMore);
        assert!(take_searches(&mut state).is_empty());

        let _ = state.on_event(&results(second, vec![hit("!room:example.org", "$2")], None));
        let events: Vec<&str> = state.hits.iter().map(|hit| hit.event.as_str()).collect();
        assert_eq!(events, ["$1", "$2"]);
        assert!(state.next_page.is_none());
        let _ = state.update(Message::LoadMore);
        assert!(take_searches(&mut state).is_empty());
    }

    #[test]
    fn no_results_shown_when_empty() {
        let mut state = State::default();
        assert_eq!(state.status(), Status::Idle);
        state.open(Some(room()));
        let _ = state.update(Message::Input("zebra".to_owned()));
        let _ = state.update(Message::Submit);
        let request = only_request(&mut state);
        let _ = state.on_event(&results(request, Vec::new(), None));
        assert_eq!(state.status(), Status::NoResults);

        let _ = state.update(Message::Input(String::new()));
        assert_eq!(state.status(), Status::Idle);
    }

    /// X1: a message sent after an empty search is found once the room list moves on, without
    /// typing the query again; a search still in flight, or none at all, is not rerun.
    #[test]
    fn a_room_change_reruns_a_query_that_found_nothing() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.update(Message::Input("stale17".to_owned()));
        assert!(take_searches(&mut state).is_empty());

        // Nothing searched yet: no rerun.
        state.set_rooms(&[]);
        assert!(take_searches(&mut state).is_empty());

        let _ = state.update(Message::Submit);
        let first = only_request(&mut state);
        // In flight: no rerun either.
        state.set_rooms(&[]);
        assert!(take_searches(&mut state).is_empty());

        let _ = state.on_event(&results(first, Vec::new(), None));
        assert_eq!(state.status(), Status::NoResults);
        state.set_rooms(&[]);
        let rerun = only_request(&mut state);
        assert_ne!(rerun, first);
        assert_eq!(state.status(), Status::Loading);

        let _ = state.on_event(&results(
            rerun,
            vec![hit("!room:example.org", "$new")],
            None,
        ));
        assert_eq!(state.status(), Status::Results);
        // Hits found: a room change leaves the results alone.
        state.set_rooms(&[]);
        assert!(take_searches(&mut state).is_empty());
    }

    #[test]
    fn editing_the_query_drops_the_stale_hits() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.update(Message::Input("polish".to_owned()));
        let _ = state.update(Message::Submit);
        let request = only_request(&mut state);
        let _ = state.on_event(&results(
            request,
            vec![hit("!room:example.org", "$1")],
            None,
        ));
        assert_eq!(state.status(), Status::Results);

        let _ = state.update(Message::Input("polishx".to_owned()));
        assert_eq!(state.status(), Status::Idle);
        assert!(state.hits.is_empty());
    }

    #[test]
    fn retyping_the_same_query_keeps_the_hits() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.update(Message::Input("polish".to_owned()));
        let _ = state.update(Message::Submit);
        let request = only_request(&mut state);
        let _ = state.on_event(&results(
            request,
            vec![hit("!room:example.org", "$1")],
            None,
        ));
        let _ = state.update(Message::Input("polish ".to_owned()));
        assert_eq!(state.status(), Status::Results);
    }

    #[test]
    fn run_query_searches_at_once() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.take_outbox();
        state.run_query("polish".to_owned());
        match take_searches(&mut state).as_slice() {
            [SearchCmd::Search { query, .. }] => assert_eq!(query, "polish"),
            other => panic!("unexpected commands: {other:?}"),
        }
    }

    #[test]
    fn hit_click_closes_and_opens_event() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.update(Message::Input("hello".to_owned()));
        let _ = state.update(Message::Submit);
        let request = only_request(&mut state);
        let _ = state.on_event(&results(
            request,
            vec![hit("!room:example.org", "$event")],
            None,
        ));

        let _ = state.update(Message::Open(0));
        assert!(!state.is_open());
        assert!(state.take_outbox().is_empty());
        assert_eq!(
            state.take_intents(),
            vec![Intent::OpenEvent {
                room: room(),
                event: EventId::from("$event"),
            }]
        );
    }

    #[test]
    fn index_settings_link_queues_the_intent() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.take_outbox();
        let _ = state.update(Message::OpenIndexSettings);
        assert_eq!(state.take_intents(), vec![Intent::OpenIndexSettings]);
    }

    #[test]
    fn index_settings_link_shows_when_the_index_is_off_or_unreadable() {
        assert!(index_needs_settings(Some(IndexState::Disabled)));
        assert!(index_needs_settings(Some(IndexState::Unreadable)));
        assert!(!index_needs_settings(Some(IndexState::Idle)));
        assert!(!index_needs_settings(Some(IndexState::Crawling {
            rooms_done: 1,
            rooms_total: 2,
        })));
        assert!(!index_needs_settings(None));
    }

    #[test]
    fn index_line_reads_each_state() {
        assert_eq!(index_line(None), None);
        assert!(index_line(Some(IndexState::Idle)).is_some());
        assert!(index_line(Some(IndexState::Disabled)).is_some());
        assert!(index_line(Some(IndexState::Unreadable)).is_some());
        assert!(
            index_line(Some(IndexState::Crawling {
                rooms_done: 2,
                rooms_total: 5,
            }))
            .is_some_and(|line| line.contains('2') && line.contains('5'))
        );
    }

    #[test]
    fn search_error_ends_loading() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.update(Message::Input("a".to_owned()));
        let _ = state.update(Message::Submit);
        let request = only_request(&mut state);
        let _ = state.on_event(&Event::Error {
            area: Area::Search,
            request: Some(request),
            kind: core_api::ErrorKind::Network,
        });
        assert_eq!(state.status(), Status::Failed);
    }

    #[test]
    fn scroll_near_end_loads_more_once() {
        let mut state = State::default();
        state.open(Some(room()));
        let _ = state.update(Message::Input("a".to_owned()));
        let _ = state.update(Message::Submit);
        let first = only_request(&mut state);
        let _ = state.on_event(&results(
            first,
            vec![hit("!room:example.org", "$1")],
            Some("page-2"),
        ));

        // Far from the end: no request.
        state.on_scroll(0.0, 400.0, 5000.0);
        assert!(take_searches(&mut state).is_empty());
        // Near the end: one request for the next page, and no second one while it is in flight.
        state.on_scroll(4500.0, 400.0, 5000.0);
        state.on_scroll(4550.0, 400.0, 5000.0);
        let searches = take_searches(&mut state);
        assert!(
            matches!(
                searches.as_slice(),
                [SearchCmd::Search { page: Some(page), .. }] if page == "page-2"
            ),
            "one page expected: {searches:?}"
        );
        // No next page: nothing to ask, wherever the scroll is.
        let second = match &searches[0] {
            SearchCmd::Search { request, .. } => *request,
            other => panic!("not a search: {other:?}"),
        };
        let _ = state.on_event(&results(second, vec![hit("!room:example.org", "$2")], None));
        state.on_scroll(4500.0, 400.0, 5000.0);
        assert!(take_searches(&mut state).is_empty());
    }
}
