//! Message tiles: the body of a message or sticker, with the sender and the time above the
//! first row of a run of messages. The rows after it keep the same left gutter and show no
//! name. The decorations (6.4c2) go around the body.

use std::collections::HashSet;

use iced::widget::image::Handle;
use iced::widget::{Space, column, container, row, text};
use iced::{Background, Color, Element, Length, Padding};
use lattice_core::api::timeline::{
    EventItem, MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};

use super::{GUTTER, decorations, state};
use crate::app;
use crate::display_prefs::DisplayPrefs;
use crate::t;
use crate::theme::Tokens;
use crate::theme::fonts;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::time::{ClockFormat, local_zone, timeline_time};

/// Diameter of the avatar of a group's first row (logical px). It sits at the top of the row,
/// level with the sender name, and is inset from the left edge by the spacing unit.
const AVATAR: f32 = 30.0;

/// Top padding of the first row of a group (logical px). The rows that continue a group have none.
const GROUP_TOP: f32 = 14.0;

/// Space above and below each line of a row (logical px), and the height of one line of body
/// text. Element's group layout.
const LINE_TOP: f32 = 1.0;
const LINE_BOTTOM: f32 = 3.0;
const LINE_HEIGHT: f32 = 22.0;

/// Width of the time shown in the gutter, centred in it (Element's timestamp column).
const TIMESTAMP_WIDTH: f32 = 46.0;

/// Longest gap between two messages of one run, in milliseconds: five minutes.
pub const RUN_GAP_MS: u64 = 5 * 60 * 1000;

/// Where a message row sits: `continuation` is whether it continues the run of its sender (no
/// sender line above it), `hovered` whether the pointer is over it, `thread_link` whether it
/// offers its thread summary link (not in the thread view).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// The row continues the run of its sender.
    pub continuation: bool,
    /// The pointer is over the row.
    pub hovered: bool,
    /// The row offers its thread summary link.
    pub thread_link: bool,
}

/// A message tile: `body` (the rich text, the picture, the file) under the sender when `place`
/// is not a continuation. The time of the first line is shown in the gutter while the row is
/// hovered, and on every row when the account shows every timestamp (`prefs`).
/// `upload` is the percent of an attachment being sent, shown under the body. `emoji` is the
/// loaded image of a custom emoji, for the reaction keys that are `mxc://` URIs.
pub fn view<'a>(
    event: &'a EventItem,
    place: Place,
    body: Element<'a, app::Message>,
    upload: Option<u32>,
    prefs: &DisplayPrefs,
    emoji: &dyn Fn(&str) -> Option<Handle>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let colours = &tokens.colors;
    let clock = if prefs.twelve_hour_timestamps {
        ClockFormat::H12
    } else {
        ClockFormat::H24
    };
    let body_row = row![body].push(decorations::inline(event, tokens));
    let mut lines = column![];
    if !place.continuation {
        // The name line is as high as the avatar beside it, so the body (and the time in the
        // gutter) start just below both.
        let head = container(
            text(state::name(event, &event.sender))
                .size(tokens.font.size_body_md)
                .font(fonts::weight(tokens.font.weight_semibold))
                .color(name_colour(event.sender.as_str(), tokens)),
        )
        .height(Length::Fixed(AVATAR))
        .align_y(iced::alignment::Vertical::Center);
        lines = lines.push(head).push(decorations::above(event, tokens));
    }
    lines = lines.push(body_row).push(decorations::below(
        event,
        upload,
        place.thread_link,
        prefs.show_read_receipts,
        emoji,
        tokens,
    ));
    let show_time = place.hovered || prefs.always_show_timestamps;
    // The gutter: the avatar beside the name line of a group's first row, then the time beside
    // the first body line, while the row is hovered or on every row when the account shows all
    // times (Element's group layout).
    let mut gutter = column![].width(Length::Fixed(GUTTER));
    if !place.continuation {
        let avatar = Avatar::new(event.sender.as_str(), event.sender_name.as_deref())
            .mxc(event.sender_avatar.as_ref().map(|media| &media.uri))
            .size(AVATAR)
            .view();
        gutter = gutter.push(container(avatar).padding(Padding::new(0.0).left(tokens.space.x2)));
    }
    if show_time {
        let time = timeline_time(event.timestamp_ms, &local_zone(), clock);
        let time = container(
            text(time)
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary),
        )
        .width(Length::Fixed(TIMESTAMP_WIDTH))
        .height(Length::Fixed(LINE_HEIGHT))
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center);
        gutter = gutter.push(time);
    } else {
        // The time's place is kept when it is hidden, so hovering a row never changes its height.
        gutter = gutter.push(Space::new().height(Length::Fixed(LINE_HEIGHT)));
    }
    // The lines are the row's own; the hover background covers them, not the group's top padding.
    let hovered_background = place
        .hovered
        .then(|| Background::Color(hover_background(tokens)));
    let radius = tokens.radius.md;
    let line = container(row![gutter, lines.width(Length::Fill)])
        .width(Length::Fill)
        .padding(Padding::new(0.0).top(LINE_TOP).bottom(LINE_BOTTOM))
        .style(move |_| container::Style {
            background: hovered_background,
            border: iced::Border {
                radius: radius.into(),
                ..iced::Border::default()
            },
            ..container::Style::default()
        });
    let top = if place.continuation { 0.0 } else { GROUP_TOP };
    container(line)
        .width(Length::Fill)
        .padding(Padding::new(0.0).top(top))
        .into()
}

/// The background of a hovered row: Element's event-selected colour.
fn hover_background(tokens: &Tokens) -> Color {
    tokens.colors.bg_subtle_secondary
}

/// The colour of a sender's name: the decorative text colour its avatar takes, by the same
/// hash of the id.
fn name_colour(id: &str, tokens: &Tokens) -> Color {
    avatar::decorative_pair(tokens, avatar::colour_index(id)).1
}

/// The rows that continue a run: the message rows that follow a message of the same sender,
/// at most [`RUN_GAP_MS`] after it, with no day divider, read marker or other event between.
/// A redacted message neither starts nor continues a run. Only the first row of a run has its
/// sender and time shown.
pub fn continuations<'a>(
    items: impl IntoIterator<Item = &'a TimelineItem>,
) -> HashSet<TimelineItemId> {
    let mut out = HashSet::new();
    let mut previous: Option<&EventItem> = None;
    for item in items {
        let current = message_of(item);
        if let (Some(previous), Some(current)) = (previous, current)
            && previous.sender == current.sender
            && current.timestamp_ms.abs_diff(previous.timestamp_ms) <= RUN_GAP_MS
        {
            out.insert(item.id.clone());
        }
        previous = current;
    }
    out
}

/// The event of a row that is a message or a sticker, and not redacted.
fn message_of(item: &TimelineItem) -> Option<&EventItem> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    match &event.content {
        TimelineContent::Message(_) | TimelineContent::Sticker { .. } => Some(event),
        _ => None,
    }
}

/// The text shown for a message: its body, or a label for media. Emotes are written as
/// `* name body`.
pub fn body(event: &EventItem) -> String {
    match &event.content {
        TimelineContent::Message(message) => match &message.kind {
            MessageKind::Emote => {
                format!("* {} {}", state::name(event, &event.sender), message.body)
            }
            MessageKind::Image(_) => t!("w6-tile-image"),
            MessageKind::File(_)
            | MessageKind::Audio(_)
            | MessageKind::Voice(_)
            | MessageKind::Video(_) => {
                t!("w6-tile-file")
            }
            _ => message.body.clone(),
        },
        TimelineContent::Sticker { body, .. } => body.clone(),
        TimelineContent::Poll(poll) => t!("w11-poll-preview", question = poll.question.as_str()),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::UserId;
    use lattice_core::api::timeline::{
        EventKey, MessageContent, MessageKind, TimelineContent, TimelineItem, TimelineItemId,
        TimelineItemKind, VirtualItem,
    };

    use super::super::testing::{item, item_with_id};
    use super::*;

    /// A text message of `sender` at `at_ms`, with the id `id`.
    fn text_at(id: &str, sender: &str, at_ms: u64) -> TimelineItem {
        let mut row = item_with_id(
            id,
            sender,
            None,
            TimelineContent::Message(MessageContent {
                body: "hi".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        );
        set_time(&mut row, at_ms);
        row
    }

    fn set_time(row: &mut TimelineItem, at_ms: u64) {
        if let TimelineItemKind::Event(event) = &mut row.kind {
            event.timestamp_ms = at_ms;
        }
    }

    fn day(id: &str) -> TimelineItem {
        TimelineItem {
            id: TimelineItemId(id.to_owned()),
            kind: TimelineItemKind::Virtual(VirtualItem::DayDivider { timestamp_ms: 0 }),
        }
    }

    fn redacted(id: &str, sender: &str, at_ms: u64) -> TimelineItem {
        let mut row = item_with_id(id, sender, None, TimelineContent::Redacted);
        set_time(&mut row, at_ms);
        row
    }

    fn ids(set: &HashSet<TimelineItemId>) -> Vec<&str> {
        let mut out: Vec<&str> = set.iter().map(|id| id.0.as_str()).collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn continuation_same_sender_within_five_minutes() {
        let items = vec![
            text_at("a", "@alice:x", 1_000),
            text_at("b", "@alice:x", 1_000 + RUN_GAP_MS),
            text_at("c", "@alice:x", 1_000 + 2 * RUN_GAP_MS),
        ];
        assert_eq!(ids(&continuations(&items)), vec!["b", "c"]);
    }

    #[test]
    fn continuation_broken_by_day_divider() {
        let items = vec![
            text_at("a", "@alice:x", 1_000),
            day("day"),
            text_at("b", "@alice:x", 2_000),
        ];
        assert!(continuations(&items).is_empty());
    }

    #[test]
    fn continuation_broken_by_other_sender() {
        let items = vec![
            text_at("a", "@alice:x", 1_000),
            text_at("b", "@bob:x", 2_000),
            text_at("c", "@alice:x", 3_000),
        ];
        assert!(continuations(&items).is_empty());
    }

    #[test]
    fn continuation_broken_after_five_minutes() {
        let items = vec![
            text_at("a", "@alice:x", 1_000),
            text_at("b", "@alice:x", 1_001 + RUN_GAP_MS),
        ];
        assert!(continuations(&items).is_empty());
    }

    #[test]
    fn a_redacted_message_neither_starts_nor_continues_a_run() {
        let items = vec![
            text_at("a", "@alice:x", 1_000),
            redacted("b", "@alice:x", 2_000),
            text_at("c", "@alice:x", 3_000),
        ];
        assert!(continuations(&items).is_empty());
    }

    #[test]
    fn emote_body_starts_with_star_and_name() {
        let row = item(
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "waves".to_owned(),
                formatted_html: None,
                kind: MessageKind::Emote,
            }),
        );
        let TimelineItemKind::Event(event) = &row.kind else {
            panic!("not an event");
        };
        assert_eq!(body(event), "* Alice waves");
    }

    #[test]
    fn body_of_a_text_message_is_its_body() {
        let row = item(
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "Hello".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        );
        let TimelineItemKind::Event(event) = &row.kind else {
            panic!("not an event");
        };
        assert_eq!(body(event), "Hello");
        assert_eq!(event.sender, UserId::from("@alice:x"));
        assert!(matches!(event.key, EventKey::Remote(_)));
    }
}
