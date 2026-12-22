//! Message tiles: the body of a message or sticker, with the sender and the time above the
//! first row of a run of messages. The rows after it keep the same left gutter and show no
//! name. The decorations (6.4c2) go around the body.

use std::collections::{HashMap, HashSet};

use crate::theme::fonts::text;
use iced::widget::{Space, column, container, row};
use iced::{Background, Color, Element, Length, Padding};
use lattice_core::api::MxcUri;
use lattice_core::api::timeline::{
    EventItem, MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};

use super::media::Custom;
use super::{GUTTER, decorations, state};
use crate::app;
use crate::display_prefs::{DisplayPrefs, MessageLayout};
use crate::t;
use crate::theme::Tokens;
use crate::theme::fonts;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::time::{ClockFormat, local_zone, timeline_time};

/// Diameter of the avatar of a group's first row (logical px). It sits at the top of the row,
/// level with the sender name, and is inset from the left edge by the spacing unit.
const AVATAR: f32 = 30.0;

/// Diameter of the avatar of a bubble's first row (logical px), Element's bubble avatar.
const BUBBLE_AVATAR: f32 = 32.0;

/// Width of the sender's name column of the IRC layout, and the size of the small avatar beside
/// the name (logical px), Element's IRC layout.
/// Wide enough for a 16-character name beside the icon; longer names are truncated.
const IRC_NAME_WIDTH: f32 = 160.0;
const IRC_ICON: f32 = 14.0;

/// The share of a bubble row a bubble may take, against the spacer on its other side (7 of 10,
/// Element's 70% maximum width), and the widest timeline column (logical px), centred in the
/// timeline pane.
const BUBBLE_PORTION: u16 = 7;
const BUBBLE_SPACE_PORTION: u16 = 3;
const TIMELINE_MAX_WIDTH: f32 = 1200.0;

/// Top padding of the first row of a group (logical px). The rows that continue a group have none.
const GROUP_TOP: f32 = 14.0;

/// The compact Modern layout (Element's compact option): the top padding of a group's first row
/// and the avatar beside its name (logical px). The time sits on the name line.
const GROUP_TOP_COMPACT: f32 = 4.0;
const AVATAR_COMPACT: f32 = 20.0;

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
    /// The row is still sending behind an earlier message of the room that failed.
    pub waiting: bool,
}

/// A message tile: `body` (the rich text, the picture, the file) in the layout the account chose
/// (`prefs.layout`). `place` tells whether the row continues a run, and whether it is hovered.
/// `upload` is the percent of an attachment being sent, shown under the body. `emoji` is the
/// image and `:shortcode:` of a custom emoji, for the reaction keys that are `mxc://` URIs.
#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    event: &'a EventItem,
    place: Place,
    body: Element<'a, app::Message>,
    upload: Option<u32>,
    prefs: &DisplayPrefs,
    emoji: &dyn Fn(&str) -> Custom,
    avatars: &HashMap<String, MxcUri>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    match prefs.layout {
        MessageLayout::Group => group(event, place, body, upload, prefs, emoji, avatars, tokens),
        MessageLayout::Irc => irc(event, place, body, upload, prefs, emoji, avatars, tokens),
        MessageLayout::Bubble => bubble(event, place, body, upload, prefs, emoji, avatars, tokens),
    }
}

/// The grouped layout (Modern): the sender and the time above the first row of a run, the rows
/// that continue it keep the same left gutter.
#[allow(clippy::too_many_arguments)]
fn group<'a>(
    event: &'a EventItem,
    place: Place,
    body: Element<'a, app::Message>,
    upload: Option<u32>,
    prefs: &DisplayPrefs,
    emoji: &dyn Fn(&str) -> Custom,
    avatars: &HashMap<String, MxcUri>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let compact = prefs.compact_layout;
    let (top, avatar_size) = group_metrics(compact, place.continuation);
    let show_time = place.hovered || prefs.always_show_timestamps;
    let body_row = row![body].push(decorations::inline(event, tokens));
    let mut lines = column![];
    if !place.continuation {
        // The name line is as high as the avatar beside it, so the body (and the time in the
        // gutter) start just below both. The compact layout puts the time on this line.
        // Cut with an ellipsis when long: a name with no space would not wrap and would run past
        // the window edge.
        let name = ellipsis(state::name(event, &event.sender))
            .width(Length::Shrink)
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(name_colour(event.sender.as_str(), tokens));
        let mut name_line = row![name]
            .spacing(tokens.space.x2)
            .align_y(iced::alignment::Vertical::Center);
        if compact && show_time {
            name_line = name_line.push(time_text(event, prefs, tokens));
        }
        let head = container(name_line)
            .height(Length::Fixed(avatar_size))
            .align_y(iced::alignment::Vertical::Center);
        lines = lines.push(head);
    }
    // The quote is drawn on every row: a reply that continues its sender's run has no name line,
    // but it is still a reply.
    lines = lines.push(decorations::above(event, tokens));
    lines = lines.push(body_row).push(decorations::below(
        event,
        upload,
        place.waiting,
        place.thread_link,
        prefs.show_read_receipts,
        emoji,
        avatars,
        tokens,
    ));
    // The gutter: the avatar beside the name line of a group's first row, then the time beside
    // the first body line, while the row is hovered or on every row when the account shows all
    // times (Element's group layout). The compact layout's first row has its time on the name line.
    let mut gutter = column![].width(Length::Fixed(GUTTER));
    if !place.continuation {
        let avatar = Avatar::new(event.sender.as_str(), event.sender_name.as_deref())
            .mxc(event.sender_avatar.as_ref().map(|media| &media.uri))
            .size(avatar_size)
            .view();
        gutter = gutter.push(container(avatar).padding(Padding::new(0.0).left(tokens.space.x2)));
    }
    if compact && !place.continuation {
        // The time is on the name line.
    } else if show_time {
        gutter = gutter.push(time_text(event, prefs, tokens));
    } else {
        // The time's place is kept when it is hidden, so hovering a row never changes its height.
        gutter = gutter.push(Space::new().height(Length::Fixed(LINE_HEIGHT)));
    }
    // The lines are the row's own; the hover background covers them, not the group's top padding.
    let line = hover_line(
        row![gutter, lines.width(Length::Fill)].into(),
        place.hovered,
        tokens,
    );
    container(line)
        .width(Length::Fill)
        .padding(Padding::new(0.0).top(top))
        .into()
}

/// The top padding and the avatar size of a group's row: the compact layout's are smaller, and
/// the rows that continue a group have no top padding.
fn group_metrics(compact: bool, continuation: bool) -> (f32, f32) {
    let top = match (continuation, compact) {
        (true, _) => 0.0,
        (false, true) => GROUP_TOP_COMPACT,
        (false, false) => GROUP_TOP,
    };
    let avatar = if compact { AVATAR_COMPACT } else { AVATAR };
    (top, avatar)
}

/// The IRC layout: one line per message, with the time, then the sender's name in a fixed column
/// on every row, then the body. The decorations go around the body as in the grouped layout.
#[allow(clippy::too_many_arguments)]
fn irc<'a>(
    event: &'a EventItem,
    place: Place,
    body: Element<'a, app::Message>,
    upload: Option<u32>,
    prefs: &DisplayPrefs,
    emoji: &dyn Fn(&str) -> Custom,
    avatars: &HashMap<String, MxcUri>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    // The time leads every row, as the IRC layout shows it.
    let time = time_text(event, prefs, tokens);
    let icon: Element<'a, app::Message> =
        Avatar::new(event.sender.as_str(), event.sender_name.as_deref())
            .mxc(event.sender_avatar.as_ref().map(|media| &media.uri))
            .size(IRC_ICON)
            .view();
    let name = ellipsis(state::name(event, &event.sender))
        .width(Length::Shrink)
        .size(tokens.font.size_body_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(name_colour(event.sender.as_str(), tokens));
    // The icon and the name sit at the right of the column: the space on their left takes the rest.
    let name_cell = container(
        row![Space::new().width(Length::Fill), icon, name]
            .spacing(tokens.space.x1)
            .align_y(iced::alignment::Vertical::Center)
            .width(Length::Fill),
    )
    .width(Length::Fixed(IRC_NAME_WIDTH))
    .padding(Padding::new(0.0).right(tokens.space.x2));
    let mut lines = column![];
    lines = lines.push(decorations::above(event, tokens));
    lines = lines.push(row![body].push(decorations::inline(event, tokens)));
    lines = lines.push(decorations::below(
        event,
        upload,
        place.waiting,
        place.thread_link,
        prefs.show_read_receipts,
        emoji,
        avatars,
        tokens,
    ));
    let content = row![time, name_cell, lines.width(Length::Fill)].width(Length::Fill);
    hover_line(content.into(), place.hovered, tokens)
}

/// The bubble layout: each message in a rounded bubble, ours on the right and the others' on the
/// left, with the sender's name above the first bubble of a run and the avatar beside it. The
/// bubbles take at most [`BUBBLE_PORTION`] of the row, and the timeline column is kept to
/// [`TIMELINE_MAX_WIDTH`], centred in the pane.
#[allow(clippy::too_many_arguments)]
fn bubble<'a>(
    event: &'a EventItem,
    place: Place,
    body: Element<'a, app::Message>,
    upload: Option<u32>,
    prefs: &DisplayPrefs,
    emoji: &dyn Fn(&str) -> Custom,
    avatars: &HashMap<String, MxcUri>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let own = event.is_own;
    let show_time = place.hovered || prefs.always_show_timestamps;
    let colours = &tokens.colors;

    let mut inside = column![];
    inside = inside.push(decorations::above(event, tokens));
    inside = inside.push(row![body].push(decorations::inline(event, tokens)));
    inside = inside.push(decorations::below(
        event,
        upload,
        place.waiting,
        place.thread_link,
        prefs.show_read_receipts,
        emoji,
        avatars,
        tokens,
    ));
    let fill = if own {
        colours.bg_accent_subtle
    } else {
        colours.bg_subtle_primary
    };
    let radius = tokens.radius.lg;
    let bubble = container(inside)
        .padding(Padding::new(tokens.space.x2))
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: iced::Border {
                radius: radius.into(),
                ..iced::Border::default()
            },
            ..container::Style::default()
        });

    // The name of the sender, above the first bubble of a run, on the others' side only.
    let mut stack = column![];
    if !own && !place.continuation {
        stack = stack.push(
            container(
                ellipsis(state::name(event, &event.sender))
                    .width(Length::Shrink)
                    .size(tokens.font.size_body_md)
                    .font(fonts::weight(tokens.font.weight_semibold))
                    .color(name_colour(event.sender.as_str(), tokens)),
            )
            .padding(Padding::new(0.0).bottom(tokens.space.x1)),
        );
    }
    stack = stack.push(bubble);
    let align = if own {
        iced::alignment::Horizontal::Right
    } else {
        iced::alignment::Horizontal::Left
    };
    let bubble_cell = container(stack)
        .width(Length::FillPortion(BUBBLE_PORTION))
        .align_x(align);

    let time: Element<'a, app::Message> = if show_time {
        time_text(event, prefs, tokens)
    } else {
        Space::new().width(Length::Fixed(TIMESTAMP_WIDTH)).into()
    };
    let mut line = row![];
    if own {
        line = line
            .push(Space::new().width(Length::FillPortion(BUBBLE_SPACE_PORTION)))
            .push(bubble_cell)
            .push(time);
    } else {
        // The avatar sits in the gutter beside the first bubble of a run, the gutter is kept by
        // the others.
        let gutter: Element<'a, app::Message> = if place.continuation {
            Space::new().width(Length::Fixed(GUTTER)).into()
        } else {
            let avatar = Avatar::new(event.sender.as_str(), event.sender_name.as_deref())
                .mxc(event.sender_avatar.as_ref().map(|media| &media.uri))
                .size(BUBBLE_AVATAR)
                .view();
            container(avatar)
                .width(Length::Fixed(GUTTER))
                .padding(Padding::new(0.0).left(tokens.space.x2))
                .into()
        };
        line = line
            .push(gutter)
            .push(bubble_cell)
            .push(time)
            .push(Space::new().width(Length::FillPortion(BUBBLE_SPACE_PORTION)));
    }
    let top = if place.continuation {
        tokens.space.x1
    } else {
        GROUP_TOP
    };
    // The capped column is centred in a full-width row: `center_x` only aligns the content
    // inside the capped box, so the box itself must sit in an outer centered container to avoid
    // being left-aligned on panes wider than TIMELINE_MAX_WIDTH.
    container(
        container(line.width(Length::Fill))
            .width(Length::Fill)
            .max_width(TIMELINE_MAX_WIDTH)
            .padding(Padding::new(0.0).top(top)),
    )
    .width(Length::Fill)
    .align_x(iced::alignment::Horizontal::Center)
    .into()
}

/// The time of a row, centred in a column of [`TIMESTAMP_WIDTH`] on the height of one line.
fn time_text<'a>(
    event: &EventItem,
    prefs: &DisplayPrefs,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let clock = if prefs.twelve_hour_timestamps {
        ClockFormat::H12
    } else {
        ClockFormat::H24
    };
    let time = timeline_time(event.timestamp_ms, &local_zone(), clock);
    container(
        text(time)
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_secondary),
    )
    .width(Length::Fixed(TIMESTAMP_WIDTH))
    .height(Length::Fixed(LINE_HEIGHT))
    .align_x(iced::alignment::Horizontal::Center)
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

/// A row's line: `content` with the hover background when `hovered`, between the line spacings.
fn hover_line<'a>(
    content: Element<'a, app::Message>,
    hovered: bool,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let hovered_background = hovered.then(|| Background::Color(hover_background(tokens)));
    let radius = tokens.radius.md;
    container(content)
        .width(Length::Fill)
        .padding(Padding::new(0.0).top(LINE_TOP).bottom(LINE_BOTTOM))
        .style(move |_| container::Style {
            background: hovered_background,
            border: iced::Border {
                radius: radius.into(),
                ..iced::Border::default()
            },
            ..container::Style::default()
        })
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
    extend_continuations(&mut out, None, items);
    out
}

/// Adds to `out` the continuation rows of `items`, which follow the row `previous` (the last
/// row shown before them, if any). Same rule as [`continuations`].
pub fn extend_continuations<'a>(
    out: &mut HashSet<TimelineItemId>,
    previous: Option<&'a TimelineItem>,
    items: impl IntoIterator<Item = &'a TimelineItem>,
) {
    let mut previous: Option<&EventItem> = previous.and_then(message_of);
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
                mentions_room: false,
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
                mentions_room: false,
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

    fn event_of_row(row: &TimelineItem) -> &EventItem {
        let TimelineItemKind::Event(event) = &row.kind else {
            panic!("not an event");
        };
        event
    }

    fn no_emoji(_: &str) -> Custom {
        Custom::default()
    }

    /// Builds the tile of `event` in `prefs` (the view is built, not drawn).
    fn render(event: &EventItem, place: Place, prefs: &DisplayPrefs) {
        let body: Element<'_, app::Message> = crate::theme::fonts::text("Hello").into();
        let _ = view(
            event,
            place,
            body,
            None,
            prefs,
            &no_emoji,
            &HashMap::new(),
            &Tokens::light(),
        );
    }

    #[test]
    fn compact_group_has_smaller_top_and_avatar() {
        let (compact_top, compact_avatar) = group_metrics(true, false);
        let (top, avatar) = group_metrics(false, false);
        assert!(compact_top < top);
        assert!(compact_avatar < avatar);
        assert_eq!(group_metrics(true, true).0, 0.0);
        assert_eq!(group_metrics(false, true).0, 0.0);
    }

    #[test]
    fn compact_group_renders_first_and_continuation_rows() {
        let row = text_at("a", "@alice:x", 0);
        let event = event_of_row(&row);
        let compact = DisplayPrefs {
            layout: MessageLayout::Group,
            compact_layout: true,
            ..DisplayPrefs::default()
        };
        let always = DisplayPrefs {
            always_show_timestamps: true,
            ..compact
        };
        for prefs in [compact, always] {
            for continuation in [false, true] {
                for hovered in [false, true] {
                    let place = Place {
                        continuation,
                        hovered,
                        thread_link: false,
                        waiting: false,
                    };
                    render(event, place, &prefs);
                }
            }
        }
        // The same row in the layout of the switch off, so the toggle changes only the metrics.
        let plain = DisplayPrefs {
            compact_layout: false,
            ..compact
        };
        render(
            event,
            Place {
                continuation: false,
                hovered: true,
                thread_link: false,
                waiting: false,
            },
            &plain,
        );
    }

    #[test]
    fn body_of_a_text_message_is_its_body() {
        let row = item(
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                mentions_room: false,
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

    /// The bounds of the body "hi" of a bubble row from `sender` (own when `own`) in a pane
    /// `width` px wide, rendered with the bubble layout.
    fn bubble_body_bounds(own: bool, width: f32) -> iced::Rectangle {
        let sender = if own { "@em:x" } else { "@alice:x" };
        let mut row = text_at("bubble", sender, 0);
        if let TimelineItemKind::Event(event) = &mut row.kind {
            event.is_own = own;
        }
        let TimelineItemKind::Event(event) = &row.kind else {
            panic!("an event row");
        };
        let prefs = DisplayPrefs {
            layout: MessageLayout::Bubble,
            ..DisplayPrefs::default()
        };
        let place = Place {
            continuation: false,
            hovered: false,
            thread_link: false,
            waiting: false,
        };
        let body: Element<'_, app::Message> = iced::widget::text("hi").into();
        let tile = view(
            event,
            place,
            body,
            None,
            &prefs,
            &no_emoji,
            &HashMap::new(),
            &Tokens::light(),
        );
        let framed: Element<'_, app::Message> = container(tile).width(Length::Fixed(width)).into();
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(width, 600.0),
            framed,
        );
        sim.find("hi").expect("the body is shown").bounds()
    }

    #[test]
    fn bubble_column_is_centered_in_a_wide_pane() {
        let own = bubble_body_bounds(true, 2000.0);
        let own_right = own.x + own.width;
        assert!(
            own_right > 1400.0,
            "own bubble right edge is {own_right}, expected past 1400 in the centred column"
        );
        let other = bubble_body_bounds(false, 2000.0);
        assert!(
            other.x > 400.0 && other.x < 500.0,
            "other bubble left edge is {}, expected near the column start at 400",
            other.x
        );
    }

    #[test]
    fn bubble_own_message_stays_at_the_right_edge_on_a_narrow_pane() {
        let own = bubble_body_bounds(true, 800.0);
        let own_right = own.x + own.width;
        assert!(
            own_right > 700.0 && own_right <= 800.0,
            "own bubble right edge is {own_right}, expected near the pane's right edge"
        );
    }

    /// A tile of a 200-character name with no space, in a column `width` px wide, rendered: the
    /// name's widget stays inside the column in every layout that shows a name line.
    fn name_bounds_width(layout: MessageLayout, width: f32) -> f32 {
        let long = "abcdefghij".repeat(20);
        let row = item("@long:x", Some(&long), TimelineContent::Redacted);
        let TimelineItemKind::Event(event) = &row.kind else {
            panic!("an event row");
        };
        let prefs = DisplayPrefs {
            layout,
            ..DisplayPrefs::default()
        };
        let place = Place {
            continuation: false,
            hovered: false,
            thread_link: false,
            waiting: false,
        };
        let tokens = Tokens::light();
        let body: Element<'_, app::Message> = iced::widget::text("hi").into();
        let tile = view(
            event,
            place,
            body,
            None,
            &prefs,
            &|_| Custom {
                image: None,
                name: None,
            },
            &HashMap::new(),
            &tokens,
        );
        let framed: Element<'_, app::Message> = container(tile).width(Length::Fixed(width)).into();
        let mut sim = iced_test::simulator(framed);
        sim.find(long.as_str())
            .expect("the name is shown")
            .bounds()
            .width
    }

    #[test]
    fn a_long_sender_name_stays_inside_the_column_in_the_group_layout() {
        let width = name_bounds_width(MessageLayout::Group, 400.0);
        assert!(width > 0.0 && width <= 400.0, "name is {width} px wide");
    }

    #[test]
    fn a_long_sender_name_stays_inside_the_column_in_the_bubble_layout() {
        let width = name_bounds_width(MessageLayout::Bubble, 400.0);
        assert!(width > 0.0 && width <= 400.0, "name is {width} px wide");
    }

    #[test]
    fn a_long_sender_name_stays_inside_the_name_column_in_the_irc_layout() {
        let width = name_bounds_width(MessageLayout::Irc, 400.0);
        assert!(
            width > 0.0 && width <= IRC_NAME_WIDTH,
            "name is {width} px wide"
        );
    }
}
