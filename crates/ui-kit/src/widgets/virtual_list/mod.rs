//! Virtualised list (W5.4a): a scrollable that lays out and draws only the rows in view
//! plus [`OVERSCAN`] rows either side, so 10k-row lists stay smooth.
//!
//! - Rows are measured lazily. Each rendered row is wrapped in iced's `sensor` widget,
//!   keyed by its index: it reports its laid-out height when it first appears and when
//!   that height changes. The reports come back as [`Message::Measured`] and feed
//!   [`Heights`]; unmeasured rows use the running mean of the measured ones.
//! - A row measured above the viewport shifts the content, so the scroll offset is
//!   corrected by the same amount (scroll anchoring) to avoid a jump.
//! - [`State::apply_diff`] applies a [`ListDiff`] to the items and mirrors it on the
//!   heights (only the changed rows lose their measure).
//! - The screen owns a [`State`], forwards [`Message`]s to [`State::update`] and renders
//!   with [`virtual_list`]; the row closure may produce the screen's own messages.
//! - [`State::timeline`] is the chat mode (W5.4b): bottom-anchored, following the newest
//!   item while the user is at the bottom, keeping the visible rows steady otherwise, and
//!   raising load-more [`Edge`] requests near both ends. See the `timeline` module.

mod heights;
mod timeline;

use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use core_api::ListDiff;
use iced::widget::operation;
use iced::widget::scrollable::{AbsoluteOffset, Viewport};
use iced::widget::{Column, Id, responsive, scrollable, sensor, space};
use iced::{Element, Length, Size, Task};

pub use heights::Heights;
pub use timeline::{Anchor, Edge};

/// Rows rendered above and below the visible ones.
pub const OVERSCAN: usize = 5;

/// Viewport height assumed until the scrollable reports its real one (first frame).
const FALLBACK_VIEWPORT_HEIGHT: f32 = 800.0;

/// Width of the vertical scrollbar (and of its scroller). Thin, and embedded: the rows are
/// laid out beside it, with `tokens.space.x1` between the two.
const SCROLLBAR_WIDTH: f32 = 6.0;

/// Distance in logical pixels within which a rendered row counts as shown, so that
/// overscan rows are measured too.
const MEASURE_MARGIN: f32 = 1000.0;

/// Messages of the list. Rows and the scrollable report through [`virtual_list`]'s `wrap`.
#[derive(Debug, Clone)]
pub enum Message {
    /// The scrollable's viewport moved or was resized.
    Scrolled(Viewport),
    /// A rendered row was laid out with this height.
    Measured {
        /// [`State`] generation the row was rendered for; older reports are dropped.
        generation: u64,
        /// Position of the row in the list.
        index: usize,
        /// Laid-out height of the row.
        height: f32,
    },
    /// A timeline was given a widget: a new one, at its top, or the one of another list, where that
    /// list was. Sent when the list is first shown, and again when another view took its place.
    Shown,
}

/// How the list follows its viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A plain list: the offset stays where the user, or [`State::scroll_to`], left it.
    Plain,
    /// A chat timeline, bottom-anchored while [`Anchor::Bottom`] (see `timeline`).
    Timeline,
}

/// State of one virtualised list: the items, their heights, and the viewport.
///
/// First frame: until the scrollable reports its viewport, the layout uses
/// [`FALLBACK_VIEWPORT_HEIGHT`] (800 px) for the visible range and the bottom offset. In
/// timeline mode the `responsive` layout passes the real height to the rows, so the first
/// frame only matters for the model offset that [`State::timeline`] sets; the screen's
/// [`State::scroll_to_end`] task corrects it once the list is shown.
#[derive(Debug)]
pub struct State<T> {
    items: Vec<T>,
    heights: Heights,
    /// Vertical scroll offset, from the last viewport report.
    offset: f32,
    /// Offsets the measures moved the list from since the scrollable last reported its own. A
    /// report of one of them was made before the scrollable followed (see `reported`).
    passed: Vec<f32>,
    /// Viewport height, from the last viewport report (0 before the first one).
    viewport_height: f32,
    /// Bumped by every diff. Rows are keyed by it, so a diff re-measures rows whose index
    /// now holds another item, and reports from before the diff are dropped.
    generation: u64,
    id: Id,
    mode: Mode,
    /// Timeline state; unused in [`Mode::Plain`].
    timeline: timeline::Timeline,
}

/// Distance between the first generations of two lists. A list bumps its generation by one per
/// diff, so it never reaches the base of the next list: a report from a dropped list cannot
/// match a row of a new one.
const GENERATION_STRIDE: u64 = 1 << 32;

/// The base of the generations of the next list built.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(0);

impl<T> State<T> {
    /// A list over `items`, nothing measured yet.
    pub fn new(items: Vec<T>) -> Self {
        Self {
            heights: Heights::with_len(items.len()),
            items,
            offset: 0.0,
            passed: Vec::new(),
            viewport_height: 0.0,
            generation: NEXT_GENERATION.fetch_add(GENERATION_STRIDE, Ordering::Relaxed),
            id: Id::unique(),
            mode: Mode::Plain,
            timeline: timeline::Timeline::default(),
        }
    }

    /// A chat timeline over `items` (oldest first), starting at the bottom. The scrollable
    /// moves there with the task of [`State::scroll_to_end`], which the screen runs once
    /// the list is shown.
    pub fn timeline(items: Vec<T>) -> Self {
        let mut state = Self::new(items);
        state.mode = Mode::Timeline;
        state.timeline.anchor = Anchor::Bottom;
        state.offset = state.bottom_offset();
        state
    }

    /// The mode the list was built in.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The timeline anchor (meaningful in [`Mode::Timeline`] only).
    pub fn anchor(&self) -> Anchor {
        self.timeline.anchor
    }

    /// Whether the viewport shows the bottom of the list, by its offset: the anchor can lag a
    /// layout change (a short list that fits), the offset does not. Always true in plain mode.
    pub fn at_bottom(&self) -> bool {
        self.mode != Mode::Timeline
            || self.offset >= self.bottom_offset() - timeline::STICK_THRESHOLD
    }

    /// The generation: bumped by every diff, and different for each list built.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The scroll offset, from the last viewport report or [`State::scroll_to`].
    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// The row at the top of the viewport, and how far above the viewport top it starts.
    pub fn top_anchor(&self) -> (usize, f32) {
        let row = self.heights.index_at(self.offset);
        (row, self.offset - self.heights.offset_of(row))
    }

    /// Whether every row on screen has its real height: until then the place of a row is a guess.
    pub fn on_screen_measured(&self) -> bool {
        let first = self.heights.index_at(self.offset);
        let last = self.heights.index_at(self.offset + self.view_height());
        (first..=last.min(self.items.len().saturating_sub(1)))
            .all(|index| self.heights.measured(index).is_some())
    }

    /// Keeps `row` at the top of the viewport (its top `inset` pixels above the viewport
    /// top), scrolled away from the bottom. Used to restore the reading position after a
    /// relayout changed the row heights. Returns the task that moves the scrollable.
    pub fn restore_anchor(&mut self, row: usize, inset: f32) -> Task<Message> {
        if self.mode != Mode::Timeline || self.items.is_empty() {
            return Task::none();
        }
        self.timeline.anchor = Anchor::Free;
        let row = row.min(self.items.len() - 1);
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

    /// The items, in list order.
    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// Applies a list diff. Items and heights stay aligned; a rejected diff (index out of
    /// bounds, pop on an empty list) is dropped and the list is left unchanged.
    /// Every diff bumps the generation, including a rejected one (harmless: rows are only
    /// re-measured).
    ///
    /// Plain lists only: in timeline mode the scroll task would be dropped, so the call
    /// asserts in debug builds. Use [`State::apply_diff_task`] there.
    pub fn apply_diff(&mut self, diff: ListDiff<T>) {
        debug_assert!(
            self.mode == Mode::Plain,
            "timeline lists must use apply_diff_task"
        );
        let _task = self.apply_diff_task(diff);
    }

    /// Applies a list diff like [`State::apply_diff`] and returns the task that keeps the
    /// view in place (timeline mode: follow the end, or keep the top row steady).
    pub fn apply_diff_task(&mut self, diff: ListDiff<T>) -> Task<Message> {
        match self.mode {
            Mode::Plain => {
                self.apply_items(diff);
                Task::none()
            }
            Mode::Timeline => self.apply_timeline(diff),
        }
    }

    /// Applies the diff to the items and the heights. Returns `false` for a rejected diff,
    /// which leaves the list unchanged.
    fn apply_items(&mut self, diff: ListDiff<T>) -> bool {
        self.generation += 1;
        let heights_diff = shape(&diff);
        if let Err(err) = diff.apply(&mut self.items) {
            tracing::warn!("virtual list: dropped diff: {err}");
            return false;
        }
        let aligned = self.heights.apply(heights_diff).is_ok();
        if !aligned || self.heights.len() != self.items.len() {
            // Not expected: the heights mirror the items. Rebuild rather than misplace measures.
            tracing::warn!("virtual list: heights out of step with items, resetting");
            self.heights = Heights::with_len(self.items.len());
        }
        true
    }

    /// Scrolls to the newest item (the bottom). Timeline mode puts the list back in
    /// [`Anchor::Bottom`]. The returned task moves the scrollable.
    pub fn scroll_to_end(&mut self) -> Task<Message> {
        self.timeline.anchor = Anchor::Bottom;
        self.follow_bottom()
    }

    /// Sets which ends of the list have older (`start`) and newer (`end`) items beyond
    /// what is loaded. Edge requests are only raised for ends that have more.
    pub fn set_has_more(&mut self, start: bool, end: bool) {
        self.timeline.set_has_more(Edge::Start, start);
        self.timeline.set_has_more(Edge::End, end);
    }

    /// Takes the next load-more request, if one was raised. Each edge asks once until
    /// [`State::finish_edge`] or the next diff.
    pub fn take_edge_request(&mut self) -> Option<Edge> {
        self.timeline.take_request()
    }

    /// Tells the list that the request for `edge` has been answered (or failed), so the
    /// edge may ask again.
    pub fn finish_edge(&mut self, edge: Edge) {
        self.timeline.edge_mut(edge).asked = false;
    }

    /// Scrolls so that row `index` starts at the top. Returns the task that moves the
    /// scrollable; does nothing past the end. In timeline mode the list becomes
    /// [`Anchor::Free`], unless `index` is the last row: then it is [`State::scroll_to_end`].
    pub fn scroll_to(&mut self, index: usize) -> Task<Message> {
        if index >= self.items.len() {
            return Task::none();
        }
        if self.mode == Mode::Timeline {
            if index + 1 == self.items.len() {
                return self.scroll_to_end();
            }
            self.timeline.anchor = Anchor::Free;
        }
        self.offset = self.heights.offset_of(index);
        operation::scroll_to(
            self.id.clone(),
            AbsoluteOffset {
                x: None,
                y: Some(self.offset),
            },
        )
    }

    /// Handles a message from the list's view.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Scrolled(viewport) => self.reported(
                viewport.absolute_offset().y,
                viewport.bounds().height,
                viewport.content_bounds().height,
            ),
            Message::Shown => self.shown(),
            Message::Measured {
                generation,
                index,
                height,
            } => {
                if generation != self.generation {
                    return Task::none();
                }
                if self.pinned_to_bottom() {
                    return self.measured_at_bottom(index, height);
                }
                // Scroll anchoring: the row at the top of the viewport keeps its place on
                // screen. Measuring can move it (a measure above it, or a new running mean
                // that changes every unmeasured row above it), so the offset follows.
                let anchor = self.heights.index_at(self.offset);
                let anchor_top = self.heights.offset_of(anchor);
                if !self.heights.set(index, height) {
                    return Task::none();
                }
                let delta = self.heights.offset_of(anchor) - anchor_top;
                if delta == 0.0 {
                    return Task::none();
                }
                self.passed.push(self.offset);
                self.offset += delta;
                // Not `scroll_by(delta)`: a frame measures many rows, and each of these scrolls
                // would be cut at the end of the content laid out before all of them.
                operation::scroll_to(
                    self.id.clone(),
                    AbsoluteOffset {
                        x: None,
                        y: Some(self.offset),
                    },
                )
            }
        }
    }

    /// Rows to render: the visible ones plus [`OVERSCAN`] on each side. Empty for an
    /// empty list; always within `0..len`.
    pub fn visible_range(&self) -> Range<usize> {
        self.range_in(self.viewport_height)
    }

    /// [`State::visible_range`] for a viewport of `height` (the fallback when it is not
    /// positive).
    fn range_in(&self, height: f32) -> Range<usize> {
        let len = self.items.len();
        if len == 0 {
            return 0..0;
        }
        let height = if height > 0.0 {
            height
        } else {
            FALLBACK_VIEWPORT_HEIGHT
        };
        let first = self.heights.index_at(self.offset);
        let last = self.heights.index_at(self.offset + height);
        first.saturating_sub(OVERSCAN)..(last + 1 + OVERSCAN).min(len)
    }
}

/// The same diff applied to the heights: every row it inserts or replaces is unmeasured.
fn shape<T>(diff: &ListDiff<T>) -> ListDiff<Option<f32>> {
    match diff {
        ListDiff::Append(items) => ListDiff::Append(vec![None; items.len()]),
        ListDiff::Clear => ListDiff::Clear,
        ListDiff::PushFront(_) => ListDiff::PushFront(None),
        ListDiff::PushBack(_) => ListDiff::PushBack(None),
        ListDiff::PopFront => ListDiff::PopFront,
        ListDiff::PopBack => ListDiff::PopBack,
        ListDiff::Insert { index, .. } => ListDiff::Insert {
            index: *index,
            value: None,
        },
        ListDiff::Set { index, .. } => ListDiff::Set {
            index: *index,
            value: None,
        },
        ListDiff::Remove { index } => ListDiff::Remove { index: *index },
        ListDiff::Truncate { length } => ListDiff::Truncate { length: *length },
        ListDiff::Reset(items) => ListDiff::Reset(vec![None; items.len()]),
    }
}

/// Renders the list. `row` builds the element of one item; `wrap` turns the list's
/// [`Message`]s into the caller's message type. Only the visible range is built.
///
/// The row element may borrow from the item (`'a`). The scrollable is `Fill` in both
/// directions: give the list a height from its parent. In timeline mode the viewport
/// height comes from the layout (`responsive`), so a short list can be bottom-aligned.
pub fn virtual_list<'a, T, M>(
    state: &'a State<T>,
    row: impl Fn(&'a T) -> Element<'a, M> + 'a,
    wrap: impl Fn(Message) -> M + 'a,
) -> Element<'a, M>
where
    M: 'a,
{
    let wrap: Rc<dyn Fn(Message) -> M + 'a> = Rc::new(wrap);
    match state.mode {
        Mode::Plain => build(state, &row, wrap, state.view_height()),
        Mode::Timeline => responsive(move |size| {
            let height = if size.height.is_finite() {
                size.height
            } else {
                0.0
            };
            build(state, &row, Rc::clone(&wrap), height)
        })
        .into(),
    }
}

/// The scrollable of [`virtual_list`] for a viewport of `height`.
fn build<'a, T, M>(
    state: &'a State<T>,
    row: &impl Fn(&'a T) -> Element<'a, M>,
    wrap: Rc<dyn Fn(Message) -> M + 'a>,
    height: f32,
) -> Element<'a, M>
where
    M: 'a,
{
    let range = state.range_in(height);
    let top = state.heights.offset_of(range.start) + state.padding_in(height);
    let bottom = (state.heights.total() - state.heights.offset_of(range.end)).max(0.0);

    let generation = state.generation;
    let mut rows = Column::new().width(Length::Fill);
    rows = rows.push(space().height(top));
    for index in range {
        let Some(item) = state.items.get(index) else {
            continue;
        };
        let on_show = Rc::clone(&wrap);
        let on_resize = Rc::clone(&wrap);
        rows = rows.push(
            sensor(row(item))
                // Keyed by generation too: a new item at the same index gets a fresh
                // sensor, so on_show fires again.
                .key((index, generation))
                .anticipate(MEASURE_MARGIN)
                .on_show(move |size: Size| {
                    (*on_show)(Message::Measured {
                        generation,
                        index,
                        height: size.height,
                    })
                })
                .on_resize(move |size: Size| {
                    (*on_resize)(Message::Measured {
                        generation,
                        index,
                        height: size.height,
                    })
                }),
        );
    }
    rows = rows.push(space().height(bottom));

    let on_scroll = Rc::clone(&wrap);
    // The scrollbar is embedded: it takes its own gutter beside the rows (only while the
    // list overflows), so trailing buttons of a row are never drawn under it.
    let tokens = crate::theme::active();
    let scrollbar = scrollable::Scrollbar::new()
        .width(SCROLLBAR_WIDTH)
        .scroller_width(SCROLLBAR_WIDTH)
        .spacing(tokens.space.x1);

    let list = scrollable::Scrollable::new(rows)
        .id(state.id.clone())
        .direction(scrollable::Direction::Vertical(scrollbar))
        .width(Length::Fill)
        .height(Length::Fill)
        .on_scroll(move |viewport| (*on_scroll)(Message::Scrolled(viewport)));
    match state.mode {
        Mode::Plain => list.into(),
        // Shown again each time its widget is built anew, before the scrollable reports its top.
        // The key is the list's: a list that takes the widget of another one finds the offset that
        // one had.
        Mode::Timeline => sensor(list)
            .key(state.id.clone())
            .anticipate(MEASURE_MARGIN)
            .on_show(move |_| (*wrap)(Message::Shown))
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list of `len` items, the first `measured` of them measured to `height`.
    fn list(len: usize, measured: usize, height: f32) -> State<u32> {
        let mut state = State::new((0..len as u32).collect());
        for index in 0..measured {
            state.heights.set(index, height);
        }
        state
    }

    #[test]
    fn offset_of_and_index_at_agree_after_measures() {
        let mut state = list(6, 0, 0.0);
        state.heights.set(1, 40.0);
        state.heights.set(4, 12.5);
        for index in 0..6 {
            let top = state.heights.offset_of(index);
            assert_eq!(state.heights.index_at(top), index);
        }
        assert_eq!(state.heights.offset_of(6), state.heights.total());
    }

    #[test]
    fn apply_diff_insert_keeps_heights_aligned() {
        let mut state = list(3, 0, 0.0);
        state.heights.set(0, 10.0);
        state.heights.set(2, 30.0);
        state.apply_diff(ListDiff::Insert { index: 1, value: 9 });
        assert_eq!(state.items, [0, 9, 1, 2]);
        assert_eq!(state.heights.len(), 4);
        assert_eq!(state.heights.measured(0), Some(10.0));
        assert_eq!(state.heights.measured(1), None);
        assert_eq!(state.heights.measured(3), Some(30.0));
    }

    #[test]
    fn apply_diff_reset_clears_heights() {
        let mut state = list(3, 3, 20.0);
        state.apply_diff(ListDiff::Reset(vec![7, 8]));
        assert_eq!(state.items, [7, 8]);
        assert_eq!(state.heights.len(), 2);
        assert_eq!(state.heights.measured(0), None);
        assert_eq!(
            state.heights.height_of(0),
            Heights::with_len(1).height_of(0)
        );
    }

    #[test]
    fn out_of_bounds_diff_is_ignored() {
        let mut state = list(2, 2, 10.0);
        state.apply_diff(ListDiff::Remove { index: 5 });
        state.apply_diff(ListDiff::Set { index: 2, value: 1 });
        state.apply_diff(ListDiff::Insert { index: 3, value: 1 });
        state.apply_diff(ListDiff::Truncate { length: 9 });
        assert_eq!(state.items, [0, 1]);
        assert_eq!(state.heights.measured(0), Some(10.0));
        assert_eq!(state.heights.measured(1), Some(10.0));
    }

    #[test]
    fn pop_on_empty_list_is_ignored() {
        let mut state = list(0, 0, 0.0);
        state.apply_diff(ListDiff::PopFront);
        state.apply_diff(ListDiff::PopBack);
        assert!(state.items.is_empty());
        assert!(state.heights.is_empty());
    }

    #[test]
    fn scroll_to_index_returns_offset_of_index() {
        let mut state = list(10, 10, 20.0);
        let _task = state.scroll_to(4);
        assert_eq!(state.offset, state.heights.offset_of(4));
        assert_eq!(state.offset, 80.0);
        let _task = state.scroll_to(99);
        assert_eq!(state.offset, 80.0);
    }

    #[test]
    fn visible_range_includes_overscan_of_5() {
        let mut state = list(100, 100, 10.0);
        state.viewport_height = 100.0;
        // Rows 0..=9 are on screen; row 10 starts exactly at the bottom edge and is
        // rendered with the overscan below it: 0..=15.
        assert_eq!(state.visible_range(), 0..16);
        state.offset = 500.0;
        // Rows 50..=59 on screen; 45..=60 is the on-screen rows plus the touching row,
        // and the 5 overscan rows above and below.
        assert_eq!(state.visible_range(), 45..66);
    }

    #[test]
    fn the_rows_on_screen_are_measured_or_not() {
        let mut state = list(100, 20, 10.0);
        state.viewport_height = 100.0;
        assert!(state.on_screen_measured());
        // Rows 15..=25 are on screen, the last ones are not measured.
        state.offset = 150.0;
        assert!(!state.on_screen_measured());
    }

    #[test]
    fn visible_range_clamped_at_ends() {
        let mut state = list(20, 20, 10.0);
        state.viewport_height = 100.0;
        state.offset = 0.0;
        assert_eq!(state.visible_range().start, 0);
        state.offset = 10_000.0;
        let range = state.visible_range();
        assert_eq!(range.end, 20);
        assert!(range.start < range.end);
    }

    #[test]
    fn empty_list_has_empty_range() {
        let state = list(0, 0, 0.0);
        assert_eq!(state.visible_range(), 0..0);
        assert_eq!(state.heights.total(), 0.0);
    }

    #[test]
    fn range_uses_fallback_viewport_before_first_report() {
        // 100 unmeasured rows at the default estimate of 48 px.
        let mut state = list(100, 0, 0.0);
        state.offset = 0.0;
        state.viewport_height = 0.0;
        // 800 px fallback: row 16 (top at 768) touches the bottom, plus 5 overscan.
        assert_eq!(state.visible_range(), 0..22);
        state.offset = 50.0;
        state.viewport_height = 200.0;
        // Row 1 at the top, row 5 touching the bottom (250 px): 0..=11 after overscan.
        assert_eq!(state.visible_range(), 0..11);
    }

    /// A measure for the current generation of `state`.
    fn measure(state: &State<u32>, index: usize, height: f32) -> Message {
        Message::Measured {
            generation: state.generation,
            index,
            height,
        }
    }

    #[test]
    fn measure_above_viewport_moves_offset_by_the_difference() {
        let mut state = list(10, 0, 0.0);
        state.viewport_height = 100.0;
        state.offset = 200.0;
        // Row 4 (top 192) holds the viewport. Measuring row 1 turns the estimate into 60,
        // so row 4 moves from 192 to 240 and the offset follows: 200 + 48 = 248.
        let _task = state.update(measure(&state, 1, 60.0));
        assert_eq!(state.heights.measured(1), Some(60.0));
        assert_eq!(state.offset, 248.0);
        assert_eq!(state.heights.offset_of(4), 240.0);
    }

    #[test]
    fn measure_below_viewport_keeps_the_anchor_on_screen() {
        let mut state = list(10, 0, 0.0);
        state.viewport_height = 100.0;
        state.offset = 200.0;
        let anchor_on_screen = state.heights.offset_of(4) - state.offset;
        // Row 8 is below the viewport, but its measure changes the estimate, which moves
        // the unmeasured rows above the viewport. The offset follows so that row 4 does
        // not move on screen: 200 + 48 = 248.
        let _task = state.update(measure(&state, 8, 60.0));
        assert_eq!(state.heights.measured(8), Some(60.0));
        assert_eq!(state.offset, 248.0);
        assert_eq!(state.heights.offset_of(4) - state.offset, anchor_on_screen);
    }

    #[test]
    fn measure_of_the_anchor_row_keeps_it_on_screen() {
        let mut state = list(10, 0, 0.0);
        state.viewport_height = 100.0;
        state.offset = 200.0;
        let anchor_on_screen = state.heights.offset_of(4) - state.offset;
        // Row 4 is the anchor. Its own measure (90) becomes the new running mean, which
        // moves the unmeasured rows above it: 4 * 90 = 360, so the offset goes to 368.
        let _task = state.update(measure(&state, 4, 90.0));
        assert_eq!(state.offset, 368.0);
        assert_eq!(state.heights.offset_of(4) - state.offset, anchor_on_screen);
    }

    #[test]
    fn a_report_from_before_a_measure_does_not_undo_it() {
        let mut state = list(10, 0, 0.0);
        let _task = state.reported(200.0, 100.0, 480.0);
        let _task = state.update(measure(&state, 1, 60.0));
        assert_eq!(state.offset, 248.0);
        // The frame that measured the row reports the offset it was laid out at.
        let _task = state.reported(200.0, 100.0, 480.0);
        assert_eq!(state.offset, 248.0);
        // The scrollable followed: from then on, 200 is a scroll of the user.
        let _task = state.reported(248.0, 100.0, 600.0);
        let _task = state.reported(200.0, 100.0, 600.0);
        assert_eq!(state.offset, 200.0);
    }

    #[test]
    fn measure_below_viewport_keeps_offset() {
        let mut state = list(10, 10, 48.0);
        state.viewport_height = 100.0;
        state.offset = 0.0;
        let _task = state.update(measure(&state, 5, 90.0));
        assert_eq!(state.heights.measured(5), Some(90.0));
        assert_eq!(state.offset, 0.0);
    }

    #[test]
    fn apply_diff_bumps_generation_for_every_variant() {
        let diffs: Vec<ListDiff<u32>> = vec![
            ListDiff::Append(vec![7]),
            ListDiff::Clear,
            ListDiff::PushFront(7),
            ListDiff::PushBack(7),
            ListDiff::PopFront,
            ListDiff::PopBack,
            ListDiff::Insert { index: 0, value: 7 },
            ListDiff::Set { index: 0, value: 7 },
            ListDiff::Remove { index: 0 },
            ListDiff::Truncate { length: 1 },
            ListDiff::Reset(vec![7, 8]),
        ];
        let mut state = list(2, 0, 0.0);
        for diff in diffs {
            let before = state.generation;
            state.apply_diff(diff);
            assert_eq!(state.generation, before + 1);
        }
    }

    #[test]
    fn stale_measure_is_dropped() {
        let mut state = list(3, 0, 0.0);
        let stale = state.generation;
        state.apply_diff(ListDiff::Set { index: 0, value: 9 });
        // Rendered before the diff: its height belongs to the previous item.
        let _task = state.update(Message::Measured {
            generation: stale,
            index: 0,
            height: 30.0,
        });
        assert_eq!(state.heights.measured(0), None);
        let _task = state.update(measure(&state, 0, 30.0));
        assert_eq!(state.heights.measured(0), Some(30.0));
    }

    #[test]
    fn measure_from_a_dropped_list_is_ignored() {
        let dropped = list(3, 0, 0.0);
        let stale = dropped.generation();
        let mut fresh = list(3, 0, 0.0);
        assert_ne!(fresh.generation(), stale);
        let _task = fresh.update(Message::Measured {
            generation: stale,
            index: 0,
            height: 30.0,
        });
        assert_eq!(fresh.heights.measured(0), None);
    }

    /// Items 0, 1, 2 measured at 10, 20, 30 px, then `diff` applied. Returns each item
    /// with the height its row now carries.
    fn after_diff(diff: ListDiff<u32>) -> Vec<(u32, Option<f32>)> {
        let mut state = State::new(vec![0, 1, 2]);
        for index in 0..3 {
            let height = 10.0 * (index as f32 + 1.0);
            let _task = state.update(measure(&state, index, height));
        }
        state.apply_diff(diff);
        state
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (*item, state.heights.measured(index)))
            .collect()
    }

    #[test]
    fn measures_follow_their_item_through_structural_diffs() {
        assert_eq!(
            after_diff(ListDiff::PushFront(9)),
            [(9, None), (0, Some(10.0)), (1, Some(20.0)), (2, Some(30.0))]
        );
        assert_eq!(
            after_diff(ListDiff::PopFront),
            [(1, Some(20.0)), (2, Some(30.0))]
        );
        assert_eq!(
            after_diff(ListDiff::Set { index: 1, value: 7 }),
            [(0, Some(10.0)), (7, None), (2, Some(30.0))]
        );
        assert_eq!(
            after_diff(ListDiff::Remove { index: 0 }),
            [(1, Some(20.0)), (2, Some(30.0))]
        );
        assert_eq!(
            after_diff(ListDiff::Truncate { length: 2 }),
            [(0, Some(10.0)), (1, Some(20.0))]
        );
        assert_eq!(
            after_diff(ListDiff::Insert { index: 3, value: 9 }),
            [(0, Some(10.0)), (1, Some(20.0)), (2, Some(30.0)), (9, None)]
        );
    }

    #[test]
    fn invalid_measure_is_ignored() {
        let mut state = list(3, 0, 0.0);
        let _task = state.update(measure(&state, 3, 10.0));
        let _task = state.update(measure(&state, 0, f32::NAN));
        assert_eq!(state.heights.measured(0), None);
        assert_eq!(state.offset, 0.0);
    }
}
#[cfg(test)]
mod frames;
#[cfg(test)]
mod perf;
