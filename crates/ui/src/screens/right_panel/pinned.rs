//! Pinned messages: the page listing the pinned events of the open room, and the unpin action of
//! each row. The list is loaded when the page opens. An unpin hides its row at once: the row
//! leaves the list when the core confirms it, and comes back in its pin order if the core refuses.

use iced::alignment::Vertical;
use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Length};
use lattice_core::api::rooms::{Member, PinnedEvent};
use lattice_core::api::{EventId, RequestId};

use super::{ICON_SIZE, Message, back_button, display_name};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::icon::{self, Icon};
use crate::widgets::separator;
use crate::widgets::time::{ClockFormat, local_zone, timeline_time};
use crate::widgets::tooltip::{self, Position};

/// The pinned list of the open room, and the unpins not answered yet.
#[derive(Debug, Default)]
pub struct Pinned {
    /// The request of the list, while its answer is awaited.
    request: Option<RequestId>,
    /// The list, or why it is not there. Rows stay in pin order.
    list: List,
    /// The unpins sent and not answered. Their rows are hidden, whatever order the answers come in.
    unpins: Vec<Unpin>,
}

/// The state of the list.
#[derive(Debug, Default)]
pub enum List {
    /// The answer is awaited.
    #[default]
    Loading,
    /// The core could not list the pinned events.
    Failed,
    /// The pinned events, in pin order.
    Ready(Vec<PinnedEvent>),
}

/// An unpin in flight: the request sent, and the event it unpins.
#[derive(Debug)]
struct Unpin {
    request: RequestId,
    event: EventId,
}

impl Pinned {
    /// Starts loading the list for `request`. A new request replaces the previous one, and its
    /// answer is the only one taken.
    pub fn open(&mut self, request: RequestId) {
        *self = Self {
            request: Some(request),
            ..Self::default()
        };
    }

    /// Forgets the list and the requests: the room changed, or the page closed.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Takes the answer to `request` when it is the list's. Returns whether it was.
    pub fn answer(&mut self, request: RequestId, events: Vec<PinnedEvent>) -> bool {
        if self.request != Some(request) {
            return false;
        }
        self.request = None;
        self.list = List::Ready(events);
        true
    }

    /// Takes the failure of `request` when it is the list's. Returns whether it was.
    pub fn fail(&mut self, request: RequestId) -> bool {
        if self.request != Some(request) {
            return false;
        }
        self.request = None;
        self.list = List::Failed;
        true
    }

    /// Hides the row of `event` and remembers the unpin under `request`. Returns `false` when the
    /// list is not loaded, has no such event, or the event is already being unpinned.
    pub fn unpin(&mut self, request: RequestId, event: &EventId) -> bool {
        let List::Ready(events) = &self.list else {
            return false;
        };
        if !events.iter().any(|row| &row.event == event) || self.is_unpinning(event) {
            return false;
        }
        self.unpins.push(Unpin {
            request,
            event: event.clone(),
        });
        true
    }

    /// The unpin `request` succeeded: its row leaves the list.
    pub fn unpin_done(&mut self, request: RequestId) {
        let Some(at) = self.unpin_at(request) else {
            return;
        };
        let Unpin { event, .. } = self.unpins.remove(at);
        if let List::Ready(events) = &mut self.list {
            events.retain(|row| row.event != event);
        }
    }

    /// The unpin `request` failed: its row shows again, in its pin order. Returns whether it was
    /// one of ours.
    pub fn unpin_failed(&mut self, request: RequestId) -> bool {
        match self.unpin_at(request) {
            Some(at) => {
                self.unpins.remove(at);
                true
            }
            None => false,
        }
    }

    /// The state of the list.
    pub fn list(&self) -> &List {
        &self.list
    }

    /// The rows to show, in pin order, without the ones being unpinned. `None` while the list is
    /// not loaded.
    pub fn pinned_events(&self) -> Option<Vec<&PinnedEvent>> {
        match &self.list {
            List::Ready(events) => Some(
                events
                    .iter()
                    .filter(|row| !self.is_unpinning(&row.event))
                    .collect(),
            ),
            List::Loading | List::Failed => None,
        }
    }

    /// Whether an unpin of `event` is in flight.
    fn is_unpinning(&self, event: &EventId) -> bool {
        self.unpins.iter().any(|unpin| &unpin.event == event)
    }

    /// The position of the unpin sent under `request`.
    fn unpin_at(&self, request: RequestId) -> Option<usize> {
        self.unpins
            .iter()
            .position(|unpin| unpin.request == request)
    }
}

/// Renders the pinned messages page. `members` give the display names of the senders, `failed`
/// shows that the last action (an unpin) failed.
pub fn view<'a>(pinned: &'a Pinned, members: &'a [Member], failed: bool) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let title = text(t!("w6-panel-pinned"))
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let mut page = column![back_button(), title]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .height(Length::Fill);

    let rows = pinned.pinned_events();
    if let Some(rows) = &rows {
        page = page.push(
            text(t!("w6-panel-pinned-count", count = rows.len()))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }
    if failed {
        page = page.push(
            text(t!("w6-panel-error-action"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_critical_primary),
        );
    }

    let body: Element<'a, Message> = match pinned.list() {
        List::Loading => text(t!("w6-panel-pinned-loading"))
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .into(),
        List::Failed => text(t!("w6-panel-pinned-failed"))
            .size(tokens.font.size_body_sm)
            .color(colors.text_critical_primary)
            .into(),
        List::Ready(_) => {
            let rows = rows.unwrap_or_default();
            if rows.is_empty() {
                column![
                    text(t!("w6-panel-pinned-empty"))
                        .size(tokens.font.size_body_md)
                        .color(colors.text_primary),
                    text(t!("w6-panel-pinned-empty-hint"))
                        .size(tokens.font.size_body_sm)
                        .color(colors.text_secondary),
                ]
                .spacing(tokens.space.x1)
                .into()
            } else {
                let last = rows.len() - 1;
                let mut list = column![].spacing(tokens.space.x2).width(Length::Fill);
                for (index, event) in rows.iter().copied().enumerate() {
                    list = list.push(row_view(event, members));
                    if index < last {
                        list = list.push(separator::horizontal());
                    }
                }
                scrollable(list).height(Length::Fill).into()
            }
        }
    };
    page = page.push(body);

    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// One pinned event: the sender, the text (or "Message unavailable"), the time when known, and
/// the unpin button.
fn row_view<'a>(event: &'a PinnedEvent, members: &'a [Member]) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let sender = members
        .iter()
        .find(|member| member.id == event.sender)
        .map_or(event.sender.as_str(), display_name);
    let body = event
        .body
        .clone()
        .unwrap_or_else(|| t!("w6-panel-pinned-unavailable"));

    let mut details = column![
        text(sender)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
        text(body)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
    ]
    .width(Length::Fill);
    if let Some(timestamp) = event.timestamp_ms {
        let when = timeline_time(timestamp, &local_zone(), ClockFormat::H24);
        if !when.is_empty() {
            details = details.push(
                text(when)
                    .size(tokens.font.size_body_xs)
                    .color(colors.text_secondary),
            );
        }
    }

    let unpin = tooltip::tooltip(
        icon::icon_button(
            Icon::Unpin,
            ICON_SIZE,
            Some(Message::Unpin(event.event.clone())),
        ),
        &t!("w6-panel-unpin"),
        Position::Left,
    );
    row![details, unpin]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center)
        .width(Length::Fill)
        .into()
}
