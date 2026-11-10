//! Message tiles: the body of a message or sticker, with the sender and the time above the
//! first row of a run of messages. The rows after it keep the same left gutter and show no
//! name. The decorations (6.4c2) go around the body.

use std::collections::HashSet;

use iced::widget::{column, container, row, text};
use iced::{Element, Length};
use lattice_core::api::timeline::{
    EventItem, MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};

use super::{decorations, state};
use crate::app;
use crate::display_prefs::DisplayPrefs;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::avatar::Avatar;
use crate::widgets::time::{ClockFormat, local_zone, timeline_time};

/// Side of the avatar, and of the gutter the rows after the first one keep (logical px).
const AVATAR: f32 = 32.0;

/// Longest gap between two messages of one run, in milliseconds: five minutes.
pub const RUN_GAP_MS: u64 = 5 * 60 * 1000;

/// A message tile: `body` (the rich text, the picture, the file) under the sender and the time
/// when `continuation` is false. A continuation row keeps the gutter and shows only its body,
/// or its time too when the account shows every timestamp (`prefs`).
/// `upload` is the percent of an attachment being sent, shown under the body. `thread_link` is
/// whether the row offers its thread summary link (not in the thread view).
pub fn view<'a>(
    event: &'a EventItem,
    continuation: bool,
    body: Element<'a, app::Message>,
    upload: Option<u32>,
    thread_link: bool,
    prefs: &DisplayPrefs,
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
    if !continuation {
        let time = timeline_time(event.timestamp_ms, &local_zone(), clock);
        let head = row![
            text(state::name(event, &event.sender))
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary),
            text(time)
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary),
        ]
        .spacing(tokens.space.x2);
        lines = lines.push(head).push(decorations::above(event, tokens));
    } else if prefs.always_show_timestamps {
        let time = timeline_time(event.timestamp_ms, &local_zone(), clock);
        lines = lines.push(
            text(time)
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary),
        );
    }
    lines = lines.push(body_row).push(decorations::below(
        event,
        upload,
        thread_link,
        prefs.show_read_receipts,
        tokens,
    ));
    let gutter: Element<'a, app::Message> = if continuation {
        container(iced::widget::Space::new())
            .width(Length::Fixed(AVATAR))
            .into()
    } else {
        Avatar::new(event.sender.as_str(), event.sender_name.as_deref())
            .size(AVATAR)
            .view()
    };
    row![gutter, lines.width(Length::Fill)]
        .spacing(tokens.space.x2)
        .into()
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
            MessageKind::File(_) | MessageKind::Audio(_) | MessageKind::Video(_) => {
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
