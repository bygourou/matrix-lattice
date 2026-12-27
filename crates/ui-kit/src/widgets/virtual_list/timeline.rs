//! Chat timeline mode of the virtualised list (W5.4b).
//!
//! - [`Anchor::Bottom`]: the list is at its newest item. Appends, measures and resets keep
//!   it there (`snap_to_end`). Scrolling away from the bottom makes it [`Anchor::Free`].
//! - [`Anchor::Free`]: the row at the top of the viewport keeps its place across a diff.
//!   Rows inserted above it shift it down by their height, so the offset moves with it.
//! - Load-more [`Edge`] requests are raised when the viewport is within
//!   [`LOAD_MORE_MARGIN`] of an end that has more items. Each edge asks once until it is
//!   answered ([`State::finish_edge`]) or the list changes.
//! - A new widget (another view took the place of the list, then went) starts at the top: the
//!   list is put back where it was ([`Message::Shown`]).
//! - A list shorter than the viewport is bottom-aligned with a spacer above the rows.

use core_api::ListDiff;

use iced::Task;
use iced::widget::operation;
use iced::widget::scrollable::AbsoluteOffset;

use super::{FALLBACK_VIEWPORT_HEIGHT, Message, Mode, State};

/// Within this distance (logical pixels) of the bottom, the list counts as at the bottom.
pub(super) const STICK_THRESHOLD: f32 = 4.0;

/// Within this distance of an end, that end raises a load-more request.
pub(super) const LOAD_MORE_MARGIN: f32 = 600.0;

/// Where the timeline's viewport is anchored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Anchor {
    /// At the newest item: a new item or a measure keeps the bottom in view.
    Bottom,
    /// Scrolled away from the bottom: the top row keeps its place.
    #[default]
    Free,
}

/// An end of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// The oldest items (top of the list).
    Start,
    /// The newest items (bottom of the list).
    End,
}

/// Load-more bookkeeping of one end.
#[derive(Debug, Default)]
pub(super) struct EdgeState {
    /// Whether items beyond this end are not loaded yet.
    pub(super) has_more: bool,
    /// A request was raised and not answered yet.
    pub(super) asked: bool,
}

/// Timeline state of a [`State`]. Unused in [`Mode::Plain`].
#[derive(Debug, Default)]
pub(super) struct Timeline {
    pub(super) anchor: Anchor,
    pub(super) start: EdgeState,
    pub(super) end: EdgeState,
    /// Requests raised and not taken yet.
    requests: Vec<Edge>,
    /// The widget was just given to the list, and its scrollable was not seen where the list is yet.
    fresh: bool,
    /// Where the next row goes of a page of older items inserted below the first row, while that
    /// row is at the top of the viewport.
    filling: Option<usize>,
}

impl Timeline {
    /// Takes one raised request.
    pub(super) fn take_request(&mut self) -> Option<Edge> {
        self.requests.pop()
    }

    /// The bookkeeping of `edge`.
    pub(super) fn edge_mut(&mut self, edge: Edge) -> &mut EdgeState {
        match edge {
            Edge::Start => &mut self.start,
            Edge::End => &mut self.end,
        }
    }

    /// Sets whether `edge` has items beyond it. Turning it off drops its queued request.
    pub(super) fn set_has_more(&mut self, edge: Edge, more: bool) {
        let state = self.edge_mut(edge);
        state.has_more = more;
        if !more {
            self.requests.retain(|queued| *queued != edge);
        }
    }

    /// Raises a request for `edge` if it has more items and has not asked yet. A request
    /// already queued for `edge` is not queued twice.
    fn request(&mut self, edge: Edge) {
        let queued = self.requests.contains(&edge);
        let state = self.edge_mut(edge);
        if !state.has_more || state.asked {
            return;
        }
        state.asked = true;
        if !queued {
            self.requests.push(edge);
        }
    }
}

/// The row that stays at the top of the viewport after `diff`, given the row `top` before
/// it. Rows past the end are clamped by the caller.
fn top_row_after<T>(diff: &ListDiff<T>, top: usize) -> usize {
    match diff {
        ListDiff::PushFront(_) => top + 1,
        ListDiff::PopFront => top.saturating_sub(1),
        ListDiff::Insert { index, .. } if *index <= top => top + 1,
        ListDiff::Remove { index } if *index < top => top - 1,
        _ => top,
    }
}

/// The load-more edges a diff touches, as `(start, end)`. A diff on an edge re-arms that
/// edge; the other edge keeps its pending request. Clear and Reset touch both.
fn edges_touched<T>(diff: &ListDiff<T>) -> (bool, bool) {
    match diff {
        ListDiff::Clear | ListDiff::Reset(_) => (true, true),
        ListDiff::PushFront(_)
        | ListDiff::PopFront
        | ListDiff::Insert { index: 0, .. }
        | ListDiff::Remove { index: 0 } => (true, false),
        ListDiff::Append(_) | ListDiff::PushBack(_) | ListDiff::PopBack => (false, true),
        _ => (false, false),
    }
}

impl<T> State<T> {
    /// Whether the timeline follows the newest item.
    pub(super) fn pinned_to_bottom(&self) -> bool {
        self.mode == Mode::Timeline && self.timeline.anchor == Anchor::Bottom
    }

    /// Viewport height used for layout: the reported one, or the fallback before the first
    /// report.
    pub(super) fn view_height(&self) -> f32 {
        if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            FALLBACK_VIEWPORT_HEIGHT
        }
    }

    /// Scroll offset of the bottom of the list (0 when the rows fit in the viewport).
    pub(super) fn bottom_offset(&self) -> f32 {
        (self.heights.total() - self.view_height()).max(0.0)
    }

    /// Height of the spacer above the rows: the part of a viewport of `height` that a short
    /// timeline leaves empty, so that it sits at the bottom. None in plain mode.
    pub(super) fn padding_in(&self, height: f32) -> f32 {
        if self.mode == Mode::Timeline {
            (height - self.heights.total()).max(0.0)
        } else {
            0.0
        }
    }

    /// Records a viewport report: `offset` and `height` of the viewport, `content` the
    /// height of the whole scrollable. In timeline mode this sets the anchor and raises
    /// load-more requests.
    pub(super) fn scrolled(&mut self, offset: f32, height: f32, content: f32) {
        self.offset = offset.max(0.0);
        self.viewport_height = height;
        if self.mode != Mode::Timeline {
            return;
        }
        let max_offset = (content - height).max(0.0);
        self.timeline.anchor = if offset >= max_offset - STICK_THRESHOLD {
            Anchor::Bottom
        } else {
            Anchor::Free
        };
        self.raise_edges();
    }

    /// The widget of the timeline is new: moves its scrollable to where the list is.
    pub(super) fn shown(&mut self) -> Task<Message> {
        if self.mode != Mode::Timeline {
            return Task::none();
        }
        self.timeline.fresh = true;
        if self.items.is_empty() {
            // Its rows are still to come: the scrollable reports once there are.
            return Task::none();
        }
        self.place()
    }

    /// Records a viewport report like [`State::scrolled`], unless its widget was just given to the
    /// list and did not reach it yet: nobody scrolled there, so the list stays where it was. There
    /// can be several of them, as the scrollable reports each time rows are loaded.
    pub(super) fn reported(&mut self, offset: f32, height: f32, content: f32) -> Task<Message> {
        let end = (content - height).max(0.0);
        let place = match self.timeline.anchor {
            Anchor::Bottom => end,
            // Never past the end: the scrollable could not get there, and would stay held.
            Anchor::Free => self.offset.min(end),
        };
        let away = (offset - place).abs() > STICK_THRESHOLD;
        self.timeline.fresh &= away;
        if self.timeline.fresh {
            self.viewport_height = height;
            return self.place();
        }
        // A frame reports its measures first, then the offset it was laid out at, cut at the end of
        // its content. The list has moved on from there, and its scroll is on its way.
        let behind = |passed: &f32| f32::min(*passed, end) == offset;
        if self.offset.min(end) != offset
            && let Some(last) = self.passed.iter().rposition(behind)
        {
            self.passed.drain(..=last);
            self.viewport_height = height;
            self.raise_edges();
            return Task::none();
        }
        self.passed.clear();
        self.scrolled(offset, height, content);
        Task::none()
    }

    /// Moves the scrollable to where the list is.
    fn place(&mut self) -> Task<Message> {
        if self.timeline.anchor == Anchor::Bottom {
            return self.follow_bottom();
        }
        operation::scroll_to(
            self.id.clone(),
            AbsoluteOffset {
                x: None,
                y: Some(self.offset),
            },
        )
    }

    /// Scrolls to the bottom and sets the offset model to match.
    pub(super) fn follow_bottom(&mut self) -> Task<Message> {
        self.offset = self.bottom_offset();
        operation::snap_to_end(self.id.clone())
    }

    /// A measure reported while pinned to the bottom: the heights change, the bottom stays.
    pub(super) fn measured_at_bottom(&mut self, index: usize, height: f32) -> Task<Message> {
        if !self.heights.set(index, height) {
            return Task::none();
        }
        self.follow_bottom()
    }

    /// Applies a diff in timeline mode and returns the task that keeps the view in place.
    pub(super) fn apply_timeline(&mut self, diff: ListDiff<T>) -> Task<Message> {
        let to_bottom = matches!(&diff, ListDiff::Clear | ListDiff::Reset(_));
        let top = self.heights.index_at(self.offset);
        let inset = self.offset - self.heights.offset_of(top);
        let next_top = top_row_after(&diff, top);
        // A page of older messages comes under the day divider they share with the first message.
        // With that divider at the top of the viewport, the rows below it are those to keep in
        // place: else the list stays at its start, and asks for page after page.
        let filled = match &diff {
            ListDiff::Insert { index, .. }
                if *index < self.items.len()
                    && (self.timeline.filling == Some(*index) || (*index == 1 && top == 0)) =>
            {
                Some((*index, self.offset - self.heights.offset_of(*index)))
            }
            _ => None,
        };
        self.timeline.filling = filled.map(|(index, _)| index + 1);
        let (touches_start, touches_end) = edges_touched(&diff);
        if !self.apply_items(diff) {
            return Task::none();
        }
        // The diff re-arms the edges it touches; the others wait for finish_edge.
        if touches_start {
            self.timeline.start.asked = false;
        }
        if touches_end {
            self.timeline.end.asked = false;
        }

        let task = if to_bottom {
            self.timeline.anchor = Anchor::Bottom;
            self.follow_bottom()
        } else if self.timeline.anchor == Anchor::Bottom {
            self.follow_bottom()
        } else if let Some((index, inset)) = filled {
            self.keep_row_at_top(index + 1, inset)
        } else {
            let row = next_top.min(self.items.len().saturating_sub(1));
            self.keep_row_at_top(row, inset)
        };
        self.raise_edges();
        task
    }

    /// Scrolls so that `row` starts `inset` pixels above the top of the viewport (below it when
    /// `inset` is negative).
    fn keep_row_at_top(&mut self, row: usize, inset: f32) -> Task<Message> {
        let offset = (self.heights.offset_of(row) + inset)
            .min(self.bottom_offset())
            .max(0.0);
        if offset == self.offset {
            return Task::none();
        }
        self.offset = offset;
        operation::scroll_to(
            self.id.clone(),
            AbsoluteOffset {
                x: None,
                y: Some(offset),
            },
        )
    }

    /// Distance from the viewport's bottom edge to the bottom of the list.
    fn end_distance(&self) -> f32 {
        (self.heights.total() - self.offset - self.view_height()).max(0.0)
    }

    /// Raises load-more requests for the ends that are near the viewport.
    fn raise_edges(&mut self) {
        if self.mode != Mode::Timeline {
            return;
        }
        if self.offset < LOAD_MORE_MARGIN {
            self.timeline.request(Edge::Start);
        }
        if self.end_distance() < LOAD_MORE_MARGIN {
            self.timeline.request(Edge::End);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A timeline of `len` items (0..len), every row measured to `height`.
    fn timeline(len: u32, height: f32) -> State<u32> {
        let mut state = State::timeline((0..len).collect());
        for index in 0..len as usize {
            state.heights.set(index, height);
        }
        state
    }

    #[test]
    fn starts_at_bottom() {
        let state = State::timeline((0..50u32).collect());
        assert_eq!(state.mode(), Mode::Timeline);
        assert_eq!(state.anchor(), Anchor::Bottom);
        // 50 unmeasured rows at the 48 px estimate: 2400 px, minus the 800 px fallback.
        assert_eq!(state.offset, 1600.0);
    }

    #[test]
    fn append_while_bottom_follows_end() {
        let mut state = timeline(10, 20.0);
        state.scrolled(100.0, 100.0, 200.0);
        assert_eq!(state.anchor(), Anchor::Bottom);
        let _task = state.apply_diff_task(ListDiff::Append(vec![10]));
        assert_eq!(state.anchor(), Anchor::Bottom);
        // 11 rows of 20 px in a 100 px viewport: 220 - 100.
        assert_eq!(state.offset, 120.0);
    }

    #[test]
    fn append_while_free_keeps_offset() {
        let mut state = timeline(10, 20.0);
        state.scrolled(20.0, 100.0, 200.0);
        assert_eq!(state.anchor(), Anchor::Free);
        let _task = state.apply_diff_task(ListDiff::Append(vec![10]));
        assert_eq!(state.anchor(), Anchor::Free);
        assert_eq!(state.offset, 20.0);
    }

    #[test]
    fn prepend_while_free_keeps_visible_row_steady() {
        let mut state = timeline(50, 20.0);
        state.scrolled(400.0, 200.0, 1000.0);
        assert_eq!(state.anchor(), Anchor::Free);
        // Row 20 (item 20) is at the top of the viewport.
        let _task = state.apply_diff_task(ListDiff::PushFront(100));
        assert_eq!(state.items()[state.heights.index_at(state.offset)], 20);
        assert_eq!(state.offset, 420.0);
        assert_eq!(state.anchor(), Anchor::Free);
    }

    #[test]
    fn a_page_under_the_first_row_leaves_the_rows_on_screen_in_place() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(true, false);
        state.scrolled(0.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), Some(Edge::Start));
        // The day divider (row 0) stays the first row: 40 older messages come under it.
        for index in 0..40 {
            let _task = state.apply_diff_task(ListDiff::Insert {
                index: 1 + index,
                value: 100 + index as u32,
            });
        }
        // Item 1 was 20 px under the top of the viewport, and still is.
        let row = state.items().iter().position(|item| *item == 1);
        assert_eq!(row, Some(41));
        assert_eq!(state.heights.offset_of(41) - state.offset, 20.0);
        // Far from the start now: no other page is asked.
        state.finish_edge(Edge::Start);
        state.scrolled(state.offset, 200.0, 1800.0);
        assert_eq!(state.take_edge_request(), None);
    }

    #[test]
    fn an_insert_elsewhere_keeps_the_top_row() {
        let mut state = timeline(50, 20.0);
        state.scrolled(0.0, 200.0, 1000.0);
        let _task = state.apply_diff_task(ListDiff::Insert {
            index: 3,
            value: 100,
        });
        assert_eq!(state.offset, 0.0);
        // A page ends with the first diff that does not go on with it.
        let _task = state.apply_diff_task(ListDiff::Insert {
            index: 1,
            value: 101,
        });
        assert_eq!(state.offset, 20.0);
        let _task = state.apply_diff_task(ListDiff::PushBack(102));
        let _task = state.apply_diff_task(ListDiff::Insert {
            index: 2,
            value: 103,
        });
        assert_eq!(state.offset, 20.0);
    }

    #[test]
    fn a_new_widget_does_not_move_the_list_to_its_top() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(true, false);
        state.scrolled(700.0, 200.0, 1000.0);
        let _task = state.update(Message::Shown);
        let _task = state.reported(0.0, 180.0, 1000.0);
        assert_eq!((state.offset, state.anchor()), (700.0, Anchor::Free));
        assert_eq!(state.viewport_height, 180.0);
        assert_eq!(state.take_edge_request(), None);
        // Once it is there, the next one is a move of the user.
        let _task = state.reported(700.0, 180.0, 1000.0);
        let _task = state.reported(0.0, 180.0, 1000.0);
        assert_eq!(state.offset, 0.0);
        // At the newest item, it stays there.
        let _task = state.scroll_to_end();
        let _task = state.update(Message::Shown);
        let _task = state.reported(0.0, 200.0, 1000.0);
        assert_eq!((state.offset, state.anchor()), (800.0, Anchor::Bottom));
    }

    #[test]
    fn a_new_widget_shorter_than_the_place_of_the_list_is_not_held() {
        let mut state = timeline(50, 20.0);
        state.scrolled(700.0, 200.0, 1000.0);
        let _task = state.update(Message::Shown);
        let _task = state.reported(400.0, 200.0, 600.0);
        let _task = state.reported(100.0, 200.0, 600.0);
        assert_eq!(state.offset, 100.0);
    }

    #[test]
    fn a_list_opens_at_its_end_whatever_its_widget_reports_first() {
        // Shown before its rows are there, in a widget another list left at 300 px.
        let mut state = State::timeline(Vec::<u32>::new());
        let _task = state.update(Message::Shown);
        let _task = state.apply_diff_task(ListDiff::Reset((0..50).collect()));
        let _task = state.reported(300.0, 200.0, 2400.0);
        assert_eq!((state.offset, state.anchor()), (2200.0, Anchor::Bottom));
        // Older rows come before it moved: it reports the same offset again.
        for item in 0..10 {
            let _task = state.apply_diff_task(ListDiff::PushFront(100 + item));
        }
        let _task = state.reported(300.0, 200.0, 2880.0);
        assert_eq!((state.offset, state.anchor()), (2680.0, Anchor::Bottom));
        // Seen at the end, it is free: from then on a report is a move.
        let _task = state.reported(2680.0, 200.0, 2880.0);
        let _task = state.reported(300.0, 200.0, 2880.0);
        assert_eq!((state.offset, state.anchor()), (300.0, Anchor::Free));
    }

    #[test]
    fn scroll_to_end_makes_bottom_again() {
        let mut state = timeline(50, 20.0);
        state.scrolled(100.0, 200.0, 1000.0);
        assert_eq!(state.anchor(), Anchor::Free);
        let _task = state.scroll_to_end();
        assert_eq!(state.anchor(), Anchor::Bottom);
        assert_eq!(state.offset, 800.0);
    }

    #[test]
    fn scroll_up_makes_free() {
        let mut state = timeline(50, 20.0);
        state.scrolled(800.0, 200.0, 1000.0);
        assert_eq!(state.anchor(), Anchor::Bottom);
        // Within the stick threshold of the bottom: still at the bottom.
        state.scrolled(797.0, 200.0, 1000.0);
        assert_eq!(state.anchor(), Anchor::Bottom);
        state.scrolled(700.0, 200.0, 1000.0);
        assert_eq!(state.anchor(), Anchor::Free);
    }

    #[test]
    fn at_bottom_follows_the_offset_not_a_stale_anchor() {
        // A short list that fits the viewport is at its bottom, whatever the anchor says.
        let mut state = timeline(3, 20.0);
        state.scrolled(0.0, 200.0, 60.0);
        state.timeline.anchor = Anchor::Free;
        assert!(state.at_bottom());
        // A long list scrolled up is not.
        let mut state = timeline(50, 20.0);
        state.scrolled(700.0, 200.0, 1000.0);
        assert!(!state.at_bottom());
        state.scrolled(800.0, 200.0, 1000.0);
        assert!(state.at_bottom());
    }

    #[test]
    fn measure_while_pinned_keeps_bottom() {
        let mut state = timeline(50, 20.0);
        state.scrolled(800.0, 200.0, 1000.0);
        let generation = state.generation;
        let _task = state.update(Message::Measured {
            generation,
            index: 49,
            height: 60.0,
        });
        assert_eq!(state.anchor(), Anchor::Bottom);
        // The last row grew by 40 px: the bottom moved with it.
        assert_eq!(state.offset, 840.0);
        assert_eq!(state.offset, state.bottom_offset());
    }

    #[test]
    fn edge_request_start_near_top_once_until_finished() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(true, false);
        state.scrolled(100.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), Some(Edge::Start));
        state.scrolled(50.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), None);
        state.finish_edge(Edge::Start);
        state.scrolled(40.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), Some(Edge::Start));
    }

    #[test]
    fn edge_request_needs_has_more() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(false, false);
        state.scrolled(0.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), None);
        state.scrolled(800.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), None);
    }

    #[test]
    fn edge_end_request_near_bottom() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(false, true);
        // 700 px between the viewport and the end: too far.
        state.scrolled(100.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), None);
        // 300 px between the viewport and the end: asks once.
        state.scrolled(500.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), Some(Edge::End));
        state.scrolled(600.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), None);
    }

    #[test]
    fn reset_returns_to_bottom() {
        let mut state = timeline(50, 20.0);
        state.scrolled(100.0, 200.0, 1000.0);
        let _task = state.apply_diff_task(ListDiff::Reset((0..30u32).collect()));
        assert_eq!(state.anchor(), Anchor::Bottom);
        assert_eq!(state.offset, state.bottom_offset());
        assert!(state.offset > 0.0);
    }

    #[test]
    fn short_list_is_bottom_aligned() {
        let mut state = timeline(2, 20.0);
        state.scrolled(0.0, 200.0, 200.0);
        assert_eq!(state.anchor(), Anchor::Bottom);
        // Two rows of 20 px in a 200 px viewport: 160 px of spacer above them.
        assert_eq!(state.padding_in(200.0), 160.0);
        assert_eq!(state.bottom_offset(), 0.0);
        assert_eq!(state.visible_range(), 0..2);
    }

    #[test]
    fn plain_mode_unchanged() {
        let mut state = State::new((0..50u32).collect());
        for index in 0..50 {
            state.heights.set(index, 20.0);
        }
        state.set_has_more(true, true);
        state.scrolled(100.0, 200.0, 1000.0);
        assert_eq!(state.mode(), Mode::Plain);
        assert_eq!(state.anchor(), Anchor::Free);
        state.scrolled(800.0, 200.0, 1000.0);
        assert_eq!(state.anchor(), Anchor::Free);
        assert_eq!(state.take_edge_request(), None);
        assert_eq!(state.padding_in(200.0), 0.0);
        // Plain lists keep the offset across a prepend.
        let _task = state.apply_diff_task(ListDiff::PushFront(100));
        assert_eq!(state.offset, 800.0);
    }

    #[test]
    fn append_while_start_request_pending_raises_no_new_request() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(true, false);
        state.scrolled(100.0, 200.0, 1000.0);
        // The append touches the End edge only: the pending Start request stays alone.
        let _task = state.apply_diff_task(ListDiff::Append(vec![50]));
        state.scrolled(90.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), Some(Edge::Start));
        assert_eq!(state.take_edge_request(), None);
    }

    #[test]
    fn top_diff_after_finish_edge_rearms_start() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(true, false);
        state.scrolled(100.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), Some(Edge::Start));
        state.finish_edge(Edge::Start);
        let _task = state.apply_diff_task(ListDiff::PushFront(100));
        assert_eq!(state.take_edge_request(), Some(Edge::Start));
        assert_eq!(state.take_edge_request(), None);
    }

    #[test]
    fn top_diff_with_pending_start_request_queues_nothing_twice() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(true, false);
        state.scrolled(100.0, 200.0, 1000.0);
        let _task = state.apply_diff_task(ListDiff::PushFront(100));
        assert_eq!(state.take_edge_request(), Some(Edge::Start));
        assert_eq!(state.take_edge_request(), None);
    }

    #[test]
    fn finish_before_take_does_not_queue_twice() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(true, false);
        state.scrolled(100.0, 200.0, 1000.0);
        state.finish_edge(Edge::Start);
        state.scrolled(90.0, 200.0, 1000.0);
        assert_eq!(state.take_edge_request(), Some(Edge::Start));
        assert_eq!(state.take_edge_request(), None);
    }

    #[test]
    fn set_has_more_false_drops_the_queued_request() {
        let mut state = timeline(50, 20.0);
        state.set_has_more(true, false);
        state.scrolled(100.0, 200.0, 1000.0);
        state.set_has_more(false, false);
        assert_eq!(state.take_edge_request(), None);
    }

    #[test]
    fn scroll_to_sets_anchor_by_target() {
        let mut state = timeline(50, 20.0);
        state.scrolled(800.0, 200.0, 1000.0);
        let _task = state.scroll_to(5);
        assert_eq!(state.anchor(), Anchor::Free);
        assert_eq!(state.offset, 100.0);
        // The last row is the bottom: scrolling to it pins the list there.
        let _task = state.scroll_to(49);
        assert_eq!(state.anchor(), Anchor::Bottom);
        assert_eq!(state.offset, 800.0);
    }

    #[test]
    fn top_row_follows_the_row_the_diff_keeps_on_top() {
        // Insert at the top row pushes it down one row; below it, it stays.
        assert_eq!(
            top_row_after(&ListDiff::<u32>::Insert { index: 3, value: 0 }, 3),
            4
        );
        assert_eq!(
            top_row_after(&ListDiff::<u32>::Insert { index: 4, value: 0 }, 3),
            3
        );
        // PopFront at row 0: the next row takes its place. Otherwise it moves up one.
        assert_eq!(top_row_after(&ListDiff::<u32>::PopFront, 0), 0);
        assert_eq!(top_row_after(&ListDiff::<u32>::PopFront, 5), 4);
        // Remove at the top row: the next row takes its place. Above it: moves up one.
        assert_eq!(top_row_after(&ListDiff::<u32>::Remove { index: 3 }, 3), 3);
        assert_eq!(top_row_after(&ListDiff::<u32>::Remove { index: 2 }, 3), 2);
        assert_eq!(top_row_after(&ListDiff::<u32>::PushFront(0), 3), 4);
    }
}
