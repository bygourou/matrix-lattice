//! Polls: the page listing the polls of the open room sent in the past 30 days, newest first, from
//! the server, one page at a time. The "Active polls" and "Past polls" chips filter the rows loaded
//! (an ended poll is a past one). Each row names the question and the day the poll was sent; a
//! click opens the poll in the timeline. The next page comes from the "Load more polls" button at
//! the end of the list.

use crate::theme::fonts::text;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, row};
use iced::{Element, Length, Task};
use lattice_core::api::timeline::PollSummary;
use lattice_core::api::{EventId, ListDiff, RequestId};

use super::{Kind, Message, Paged, divided, is_last, paged_footer};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::rich_text::emoji;
use crate::widgets::time::{date_separator, local_zone, now_ms};
use crate::widgets::virtual_list::{self, State as ListState};

/// How many days back the poll history reads, in days.
pub const HISTORY_DAYS: u32 = 30;

/// The polls of the open room: the pages read, and the filter the rows are shown with.
#[derive(Debug)]
pub struct Polls {
    /// The pages read so far, every poll of them (active and past).
    paged: Paged<PollSummary>,
    /// Whether the rows are the past (ended) polls; `false` shows the active ones.
    past: bool,
    /// The walk reached the start of the room: the pages read are every poll there is.
    reached_start: bool,
    /// The window of the history, in days: 30 at open, widened by 30 at each "Load more polls".
    days: u32,
    /// The rows the filter keeps, on the virtualised list.
    visible: ListState<PollSummary>,
}

impl Default for Polls {
    fn default() -> Self {
        Self {
            paged: Paged::default(),
            past: false,
            reached_start: false,
            days: HISTORY_DAYS,
            visible: ListState::new(Vec::new()),
        }
    }
}

impl Polls {
    /// Starts the list again with its first page of the last 30 days, sent as `request`. The rows
    /// so far go. The filter stays.
    pub fn open(&mut self, request: RequestId) {
        self.paged.open(request);
        self.days = HISTORY_DAYS;
        self.reached_start = false;
        self.refresh();
    }

    /// Forgets the rows and the requests: the room changed, or the page closed. The filter stays.
    pub fn clear(&mut self) {
        self.paged.clear();
        self.days = HISTORY_DAYS;
        self.reached_start = false;
        self.refresh();
    }

    /// Starts the next page as `request`, from the token of the last answer. Returns the token,
    /// or `None` when no page can be asked.
    pub fn load_more(&mut self, request: RequestId) -> Option<String> {
        self.paged.load_more(request)
    }

    /// Widens the window by 30 days and starts its first page as `request`. The rows stay until
    /// that answer replaces them. Returns the new window in days, or `None` when the window is not
    /// at its end (nothing to widen).
    pub fn widen(&mut self, request: RequestId) -> Option<u32> {
        if !self.at_window_end() {
            return None;
        }
        self.days += HISTORY_DAYS;
        self.paged.reopen(request);
        Some(self.days)
    }

    /// Whether the walk stopped at the end of the window: every page read is in, nothing older is
    /// listed, and the start of the room was not reached. "Load more polls" widens the window.
    pub fn at_window_end(&self) -> bool {
        self.paged.loaded()
            && !self.paged.loading()
            && !self.paged.failed()
            && !self.paged.has_next()
            && !self.reached_start
    }

    /// The window of the history, in days.
    pub fn days(&self) -> u32 {
        self.days
    }

    /// Takes the answer to `request`: the polls of the page, the token of the next one, and
    /// whether the walk reached the start of the room. Returns whether the answer was the one
    /// awaited.
    pub fn answer(
        &mut self,
        request: RequestId,
        polls: Vec<PollSummary>,
        next: Option<String>,
        reached_start: bool,
    ) -> bool {
        if !self.paged.answer(request, polls, next) {
            return false;
        }
        self.reached_start = reached_start;
        self.refresh();
        true
    }

    /// Takes the failure of `request` when it is the one awaited. Returns whether it was.
    pub fn fail(&mut self, request: RequestId) -> bool {
        self.paged.fail(request)
    }

    /// Sets the filter: `true` shows the past polls, `false` the active ones. Client side: the
    /// pages read are not asked again.
    pub fn set_past(&mut self, past: bool) {
        if self.past != past {
            self.past = past;
            self.refresh();
        }
    }

    /// Handles a message of the rows' list (scroll, measures).
    pub fn update(&mut self, message: virtual_list::Message) -> Task<virtual_list::Message> {
        self.visible.update(message)
    }

    /// Rebuilds the rows the filter keeps, from the pages read.
    fn refresh(&mut self) {
        let past = self.past;
        let rows: Vec<PollSummary> = self
            .paged
            .rows()
            .iter()
            .filter(|poll| poll.ended == past)
            .cloned()
            .collect();
        self.visible.apply_diff(ListDiff::Reset(rows));
    }

    /// The pages read, for the footer (loading, failure, next page).
    pub fn paged(&self) -> &Paged<PollSummary> {
        &self.paged
    }

    /// Whether the rows are the past polls.
    pub fn past(&self) -> bool {
        self.past
    }

    /// Whether the walk reached the start of the room.
    pub fn reached_start(&self) -> bool {
        self.reached_start
    }

    /// The rows the filter keeps, in the server's order (newest first).
    pub fn visible_rows(&self) -> &[PollSummary] {
        self.visible.items()
    }

    /// The virtualised list of the rows, for the view.
    pub fn visible(&self) -> &ListState<PollSummary> {
        &self.visible
    }

    /// The poll sent as `event` among the pages read.
    pub fn find(&self, event: &EventId) -> Option<&PollSummary> {
        self.paged.rows().iter().find(|poll| &poll.event == event)
    }
}

/// Renders the polls page: the filter chips, the rows the filter keeps, the message of the empty
/// or loading list, and the footer of the pages.
pub fn view<'a>(polls: &'a Polls) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let mut page = column![filter_chips(polls.past())]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .height(Length::Fill);

    let rows = polls.visible_rows();
    let paged = polls.paged();
    if rows.is_empty() {
        if paged.loading() {
            page = page.push(
                text(t!("w11-polls-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        } else if paged.loaded() && !paged.failed() && !paged.has_next() {
            page = page.push(
                text(empty_text(
                    polls.past(),
                    polls.reached_start(),
                    polls.days(),
                ))
                .size(tokens.font.size_body_md)
                .color(colors.text_primary),
            );
        }
    } else {
        page = page.push(
            container(virtual_list::virtual_list(
                polls.visible(),
                move |poll| divided(row_view(poll), is_last(rows, poll)),
                |message| Message::List(Kind::Polls, message),
            ))
            .height(Length::Fill),
        );
    }

    if let Some(footer) = paged_footer(
        paged,
        t!("w11-polls-failed"),
        Message::OpenPolls,
        Message::LoadMorePolls,
    ) {
        page = page.push(footer);
    }
    if polls.at_window_end() {
        page = page.push(button::sized(
            button::Kind::Secondary,
            &t!("w11-polls-load-window"),
            Some(Message::WidenPolls),
            button::Size::Small,
        ));
    }

    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The text of an empty list. When the walk reached the start of the room, nothing older exists;
/// otherwise the window of `days` days ended, and "Load more polls" widens it.
fn empty_text(past: bool, reached_start: bool, days: u32) -> String {
    match (past, reached_start) {
        (false, true) => t!("w11-polls-empty-active"),
        (true, true) => t!("w11-polls-empty-past"),
        (false, false) => t!("w11-polls-empty-window-active", days = days),
        (true, false) => t!("w11-polls-empty-window-past", days = days),
    }
}

/// The filter chips: "Active polls" and "Past polls". The chip of the filter in use is filled; a
/// click on either one sets the filter to its value.
fn filter_chips<'a>(past: bool) -> Element<'a, Message> {
    let tokens = theme::active();
    let chip = |label: String, selected: bool, filter: bool| {
        let kind = if selected {
            button::Kind::Primary
        } else {
            button::Kind::Secondary
        };
        button::sized(
            kind,
            &label,
            Some(Message::PollsFilter(filter)),
            button::Size::Small,
        )
    };
    row![
        chip(t!("w11-polls-filter-active"), !past, false),
        chip(t!("w11-polls-filter-past"), past, true),
    ]
    .spacing(tokens.space.x1)
    .into()
}

/// One poll: the question (wrapped), and the day it was sent. The whole row opens the poll.
fn row_view<'a>(poll: &'a PollSummary) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let day = date_separator(poll.ts, now_ms(), &local_zone());
    let details = column![
        emoji::text(poll.question.as_str())
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary)
            .width(Length::Fill),
        text(day.clone())
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .wrapping(Wrapping::None),
    ]
    .spacing(tokens.space.x1)
    .width(Length::Fill);

    let label = t!(
        "w11-polls-row-label",
        question = poll.question.as_str(),
        date = day.as_str()
    );
    button::labelled(
        button::content(details, Some(Message::OpenPoll(poll.event.clone()))),
        &label,
    )
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{
        Area, Command, ErrorKind, Event, RoomId, TimelineCmd, TimelineEvt, UserId,
    };

    use super::super::{Intent, Message, Page, State};
    use super::*;

    /// A poll sent in the room, active or ended. `thread` is the root of its thread, if it is in one.
    fn poll(event: &str, ended: bool, thread: Option<&str>) -> PollSummary {
        PollSummary {
            event: EventId::from(event),
            sender: UserId::from("@alice:lattice.test"),
            question: format!("Question {event}"),
            ts: 1_700_000_000_000,
            ended,
            thread: thread.map(EventId::from),
        }
    }

    /// A panel with the room `!a:lattice.test` open.
    fn panel() -> State {
        let mut state = State::default();
        state.set_room(Some(RoomId::from("!a:lattice.test")), None);
        state
    }

    /// The request of the `GetPollHistory` in the outbox.
    fn history_request(state: &mut State) -> RequestId {
        match state.take_outbox().as_slice() {
            [Command::Timeline(TimelineCmd::GetPollHistory { request, .. })] => *request,
            other => panic!("expected one GetPollHistory, got {other:?}"),
        }
    }

    /// Opens the polls page; returns the request of its first page.
    fn open(state: &mut State) -> RequestId {
        let _ = state.update(Message::OpenPolls);
        history_request(state)
    }

    /// Answers `request` with `polls`.
    fn answer(
        state: &mut State,
        request: RequestId,
        polls: Vec<PollSummary>,
        next: Option<&str>,
        reached_start: bool,
    ) {
        state.on_event(&Event::Timeline(TimelineEvt::PollHistory {
            request,
            polls,
            next: next.map(str::to_owned),
            reached_start,
        }));
    }

    /// The events of the rows the filter keeps, in order.
    fn visible_events(state: &State) -> Vec<&str> {
        state
            .polls()
            .visible_rows()
            .iter()
            .map(|poll| poll.event.as_str())
            .collect()
    }

    #[test]
    fn open_asks_the_last_30_days_from_the_live_end() {
        let mut state = panel();
        let _ = state.update(Message::OpenPolls);
        assert_eq!(state.page(), &Page::Polls);
        match state.take_outbox().as_slice() {
            [
                Command::Timeline(TimelineCmd::GetPollHistory {
                    room, days, from, ..
                }),
            ] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(*days, 30);
                assert_eq!(from, &None);
            }
            other => panic!("expected one GetPollHistory, got {other:?}"),
        }
    }

    #[test]
    fn loading_until_the_first_page_is_answered() {
        let mut state = panel();
        let _ = open(&mut state);
        assert!(state.polls().paged().loading());
        assert!(state.polls().visible_rows().is_empty());
    }

    #[test]
    fn active_filter_keeps_the_active_polls_newest_first() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![
                poll("$new", false, None),
                poll("$ended", true, None),
                poll("$old", false, None),
            ],
            None,
            true,
        );
        assert_eq!(visible_events(&state), ["$new", "$old"]);

        let _ = state.update(Message::PollsFilter(true));
        assert_eq!(visible_events(&state), ["$ended"]);
        assert!(state.polls().past());
    }

    #[test]
    fn empty_walk_to_the_start_says_there_are_no_polls() {
        let mut state = panel();
        let request = open(&mut state);
        answer(&mut state, request, Vec::new(), None, true);
        assert!(state.polls().visible_rows().is_empty());
        assert!(state.polls().reached_start());
        assert!(state.polls().paged().loaded());
        assert!(!state.polls().paged().has_next());
    }

    #[test]
    fn empty_window_without_the_start_says_so() {
        let mut state = panel();
        let request = open(&mut state);
        answer(&mut state, request, Vec::new(), None, false);
        assert!(state.polls().visible_rows().is_empty());
        assert!(!state.polls().reached_start());
        assert!(state.polls().paged().loaded());
        assert!(!state.polls().paged().has_next());
    }

    #[test]
    fn past_filter_with_only_active_polls_is_empty_without_a_start() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            None,
            false,
        );
        let _ = state.update(Message::PollsFilter(true));
        assert!(state.polls().visible_rows().is_empty());
        assert!(!state.polls().reached_start());
        assert!(!state.polls().paged().has_next());
    }

    #[test]
    fn load_more_asks_the_next_page_from_its_token_and_appends() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            Some("tok"),
            false,
        );
        assert!(state.polls().paged().has_next());

        let _ = state.update(Message::LoadMorePolls);
        let (next_request, from) = match state.take_outbox().as_slice() {
            [
                Command::Timeline(TimelineCmd::GetPollHistory {
                    request,
                    from: Some(from),
                    ..
                }),
            ] => (*request, from.clone()),
            other => panic!("expected one GetPollHistory from a token, got {other:?}"),
        };
        assert_eq!(from, "tok");
        assert!(state.polls().paged().loading());

        answer(
            &mut state,
            next_request,
            vec![poll("$b", false, None)],
            None,
            true,
        );
        assert_eq!(visible_events(&state), ["$a", "$b"]);
        assert!(!state.polls().paged().has_next());
    }

    #[test]
    fn answer_of_another_request_is_ignored() {
        let mut state = panel();
        let _ = open(&mut state);
        answer(
            &mut state,
            RequestId::next(),
            vec![poll("$a", false, None)],
            None,
            true,
        );
        assert!(state.polls().visible_rows().is_empty());
        assert!(state.polls().paged().loading());
    }

    #[test]
    fn failed_first_page_is_shown_as_a_failure() {
        let mut state = panel();
        let request = open(&mut state);
        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.polls().paged().failed());
        assert!(!state.polls().paged().loaded());
    }

    #[test]
    fn click_on_a_main_timeline_poll_opens_it_in_the_room() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            None,
            true,
        );

        let _ = state.update(Message::OpenPoll(EventId::from("$a")));
        match state.take_intents().as_slice() {
            [Intent::OpenEvent { room, event }] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(event, &EventId::from("$a"));
            }
            other => panic!("expected one OpenEvent, got {other:?}"),
        }
    }

    #[test]
    fn click_on_a_thread_poll_opens_its_thread() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$reply", false, Some("$root"))],
            None,
            true,
        );

        let _ = state.update(Message::OpenPoll(EventId::from("$reply")));
        match state.take_intents().as_slice() {
            [Intent::OpenThread(root)] => assert_eq!(root, &EventId::from("$root")),
            other => panic!("expected one OpenThread, got {other:?}"),
        }
    }

    #[test]
    fn back_leaves_the_polls_and_forgets_the_rows() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            None,
            true,
        );

        let _ = state.update(Message::Back);
        assert_eq!(state.page(), &Page::Summary);
        assert!(state.polls().visible_rows().is_empty());
    }

    #[test]
    fn window_end_is_shown_when_the_walk_stopped_at_the_day_limit() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            None,
            false,
        );
        assert!(state.polls().at_window_end());

        let mut empty = panel();
        let request = open(&mut empty);
        answer(&mut empty, request, Vec::new(), None, false);
        assert!(empty.polls().at_window_end());
    }

    #[test]
    fn window_end_is_not_shown_at_the_start_of_the_room_or_with_a_next_page() {
        let mut at_start = panel();
        let request = open(&mut at_start);
        answer(
            &mut at_start,
            request,
            vec![poll("$a", false, None)],
            None,
            true,
        );
        assert!(!at_start.polls().at_window_end());

        let mut more = panel();
        let request = open(&mut more);
        answer(
            &mut more,
            request,
            vec![poll("$a", false, None)],
            Some("tok"),
            false,
        );
        assert!(!more.polls().at_window_end());

        let mut loading = panel();
        let _ = open(&mut loading);
        assert!(!loading.polls().at_window_end());
    }

    #[test]
    fn load_more_polls_at_the_window_end_asks_60_days_from_the_start() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            None,
            false,
        );

        let _ = state.update(Message::WidenPolls);
        match state.take_outbox().as_slice() {
            [
                Command::Timeline(TimelineCmd::GetPollHistory {
                    room, days, from, ..
                }),
            ] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(*days, 60);
                assert_eq!(from, &None);
            }
            other => panic!("expected one GetPollHistory of 60 days, got {other:?}"),
        }
        assert_eq!(state.polls().days(), 60);
        assert!(state.polls().paged().loading());
    }

    #[test]
    fn widen_answer_replaces_the_rows() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            None,
            false,
        );

        let _ = state.update(Message::WidenPolls);
        let request = match state.take_outbox().as_slice() {
            [Command::Timeline(TimelineCmd::GetPollHistory { request, .. })] => *request,
            other => panic!("expected one GetPollHistory, got {other:?}"),
        };
        assert_eq!(visible_events(&state), ["$a"]);

        answer(
            &mut state,
            request,
            vec![poll("$x", false, None), poll("$y", false, None)],
            None,
            false,
        );
        assert_eq!(visible_events(&state), ["$x", "$y"]);
        assert!(state.polls().at_window_end());
    }

    #[test]
    fn widen_does_nothing_unless_the_window_is_at_its_end() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            Some("tok"),
            false,
        );

        let _ = state.update(Message::WidenPolls);
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.polls().days(), 30);
    }

    #[test]
    fn opening_the_polls_again_goes_back_to_30_days() {
        let mut state = panel();
        let request = open(&mut state);
        answer(
            &mut state,
            request,
            vec![poll("$a", false, None)],
            None,
            false,
        );
        let _ = state.update(Message::WidenPolls);
        let _ = state.take_outbox();

        let _ = state.update(Message::OpenPolls);
        match state.take_outbox().as_slice() {
            [Command::Timeline(TimelineCmd::GetPollHistory { days, .. })] => {
                assert_eq!(*days, 30);
            }
            other => panic!("expected one GetPollHistory, got {other:?}"),
        }
        assert_eq!(state.polls().days(), 30);
    }
}
