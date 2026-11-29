//! Rows of the search results: the room groups of the all rooms scope, the hits, the query
//! words in bold, and the view of one row. Colours and sizes come from the active tokens
//! ([`theme::active`]).

use crate::theme::fonts::text;
use iced::font::Weight;
use iced::widget::text::Span;
use iced::widget::{column, container, rich_text, space, span};
use iced::{Element, Font, Length};
use lattice_core::api::rooms::RoomSummary;
use lattice_core::api::search::{SearchHit, SearchLine};
use lattice_core::api::{RoomId, UserId};

use super::Message;
use crate::display_prefs::DisplayPrefs;
use crate::screens::extras::streamer;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::time::{ClockFormat, full_timestamp, local_zone};

/// One row of the results: the name of a room group, or a hit (its index in the hits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// The name of a room, above its hits (all rooms scope).
    Group(String),
    /// A hit, by its index in the results.
    Hit(usize),
}

/// A part of a message body: plain text, or a word of the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// The text of the part.
    pub text: String,
    /// `true` for a word of the query (shown in bold).
    pub matched: bool,
}

/// The rows of `hits` in display order. With `grouped` (all rooms scope) the hits of a room
/// follow a group row with its name, the rooms in the order of their first hit; the order of
/// the hits inside a room is kept. The name of a room not in `rooms` is its id.
pub fn group_rows(hits: &[SearchHit], rooms: &[RoomSummary], grouped: bool) -> Vec<Row> {
    if !grouped {
        return (0..hits.len()).map(Row::Hit).collect();
    }
    let mut order: Vec<&RoomId> = Vec::new();
    for hit in hits {
        if !order.contains(&&hit.room) {
            order.push(&hit.room);
        }
    }
    let mut rows = Vec::with_capacity(hits.len() + order.len());
    for room in order {
        rows.push(Row::Group(room_name(room, rooms)));
        rows.extend(
            hits.iter()
                .enumerate()
                .filter(|(_, hit)| &hit.room == room)
                .map(|(index, _)| Row::Hit(index)),
        );
    }
    rows
}

/// The name of `id` in `rooms`, or the id itself.
fn room_name(id: &RoomId, rooms: &[RoomSummary]) -> String {
    rooms
        .iter()
        .find(|room| &room.id == id)
        .map_or_else(|| id.as_str().to_owned(), |room| room.name.clone())
}

/// Splits `body` into plain parts and the words of `query` (case-insensitive). A word of the
/// query is matched where it starts; the longest match wins. The parts add up to `body`.
pub fn highlight(body: &str, query: &str) -> Vec<Segment> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut segments: Vec<Segment> = Vec::new();
    let mut rest = body;
    while let Some(first) = rest.chars().next() {
        let longest = words.iter().filter_map(|word| match_len(rest, word)).max();
        match longest {
            Some(len) => {
                push_segment(&mut segments, &rest[..len], true);
                rest = &rest[len..];
            }
            None => {
                let len = first.len_utf8();
                push_segment(&mut segments, &rest[..len], false);
                rest = &rest[len..];
            }
        }
    }
    segments
}

/// Adds `text` to the last part when it has the same kind, or as a new part.
fn push_segment(segments: &mut Vec<Segment>, text: &str, matched: bool) {
    if let Some(last) = segments.last_mut()
        && last.matched == matched
    {
        last.text.push_str(text);
        return;
    }
    segments.push(Segment {
        text: text.to_owned(),
        matched,
    });
}

/// The byte length of the start of `text` that is `word`, when it starts with it.
fn match_len(text: &str, word: &str) -> Option<usize> {
    let count = word.chars().count();
    if count == 0 {
        return None;
    }
    let end = match text.char_indices().nth(count) {
        Some((index, _)) => index,
        None => text.len(),
    };
    let head = &text[..end];
    (head.chars().count() == count && head.to_lowercase() == word).then_some(end)
}

/// The clock format of the timestamps of the results.
fn clock(prefs: DisplayPrefs) -> ClockFormat {
    if prefs.twelve_hour_timestamps {
        ClockFormat::H12
    } else {
        ClockFormat::H24
    }
}

/// The view of one row. A hit is a button: a click sends [`Message::Open`] with its index.
pub fn row_view<'a>(
    row: &'a Row,
    hits: &'a [SearchHit],
    query: &'a str,
    prefs: DisplayPrefs,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    match row {
        Row::Group(name) => container(
            text(streamer::name(name).into_owned())
                .size(tokens.font.size_body_sm)
                .font(fonts::weight(tokens.font.weight_semibold))
                .color(colors.text_secondary),
        )
        .padding([tokens.space.x2, tokens.space.x2])
        .width(Length::Fill)
        .into(),
        Row::Hit(index) => match hits.get(*index) {
            Some(hit) => hit_view(*index, hit, query, prefs),
            None => space().height(0.0).into(),
        },
    }
}

/// The view of a hit: the sender and time, the body with the query words in bold, and the
/// messages around it.
fn hit_view<'a>(
    index: usize,
    hit: &'a SearchHit,
    query: &'a str,
    prefs: DisplayPrefs,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let when = full_timestamp(hit.ts_ms, &local_zone(), clock(prefs));
    let meta = text(format!(
        "{} · {}",
        streamer::name(sender_label(hit.sender_name.as_deref(), &hit.sender)),
        when
    ))
    .size(tokens.font.size_body_sm)
    .color(colors.text_secondary);
    let body = rich_text(highlighted(
        &streamer::preview(&hit.body),
        query,
        tokens.font.weight_semibold,
    ))
    .font(crate::theme::fonts::text_font())
    .size(tokens.font.size_body_md)
    .color(colors.text_primary);
    let before = column(hit.before.iter().map(context_line));
    let after = column(hit.after.iter().map(context_line));
    let content = column![meta, before, body, after].spacing(tokens.space.x1);
    button::content(content, Some(Message::Open(index)))
        .width(Length::Fill)
        .into()
}

/// The name shown for a sender: the display name in the room when known, else the user id.
fn sender_label<'a>(name: Option<&'a str>, id: &'a UserId) -> &'a str {
    name.unwrap_or(id.as_str())
}

/// One message around a hit: its sender and body, in the secondary colour.
fn context_line(line: &SearchLine) -> Element<'_, Message> {
    let tokens = theme::active();
    let sender = sender_label(line.sender_name.as_deref(), &line.sender);
    text(format!(
        "{}: {}",
        streamer::name(sender),
        streamer::preview(&line.body)
    ))
    .size(tokens.font.size_body_sm)
    .color(tokens.colors.text_secondary)
    .into()
}

/// The spans of a body: the query words in the semibold weight, the rest in the default one.
fn highlighted(body: &str, query: &str, weight: Weight) -> Vec<Span<'static, (), Font>> {
    let bold = fonts::weight(weight);
    highlight(body, query)
        .into_iter()
        .map(|segment| {
            let part = span::<(), Font>(segment.text);
            if segment.matched {
                part.font(bold)
            } else {
                part
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::search::{HitSource, SearchHit};
    use lattice_core::api::{EventId, RoomId, UserId};

    use super::*;

    #[test]
    fn sender_name_shown_or_user_id() {
        let id = UserId::from("@ann:example.org");
        assert_eq!(sender_label(Some("Ann"), &id), "Ann");
        assert_eq!(sender_label(None, &id), "@ann:example.org");
    }

    fn hit(room: &str, event: &str, body: &str) -> SearchHit {
        SearchHit {
            room: RoomId::from(room),
            event: EventId::from(event),
            sender: UserId::from("@ann:example.org"),
            sender_name: None,
            ts_ms: 0,
            body: body.to_owned(),
            score: None,
            source: HitSource::Local,
            before: Vec::new(),
            after: Vec::new(),
        }
    }

    fn plain(text: &str) -> Segment {
        Segment {
            text: text.to_owned(),
            matched: false,
        }
    }

    fn bold(text: &str) -> Segment {
        Segment {
            text: text.to_owned(),
            matched: true,
        }
    }

    #[test]
    fn all_rooms_groups_by_room() {
        let hits = [
            hit("!a:example.org", "$1", "one"),
            hit("!b:example.org", "$2", "two"),
            hit("!a:example.org", "$3", "three"),
        ];
        assert_eq!(
            group_rows(&hits, &[], true),
            vec![
                Row::Group("!a:example.org".to_owned()),
                Row::Hit(0),
                Row::Hit(2),
                Row::Group("!b:example.org".to_owned()),
                Row::Hit(1),
            ]
        );
        assert_eq!(
            group_rows(&hits, &[], false),
            vec![Row::Hit(0), Row::Hit(1), Row::Hit(2)]
        );
    }

    #[test]
    fn query_words_bold() {
        assert_eq!(
            highlight("Hello World, hello again", "hello wor"),
            vec![
                bold("Hello"),
                plain(" "),
                bold("Wor"),
                plain("ld, "),
                bold("hello"),
                plain(" again"),
            ]
        );
        assert_eq!(
            highlight("nothing here", "zebra"),
            vec![plain("nothing here")]
        );
        assert_eq!(highlight("abc", ""), vec![plain("abc")]);
        // Parts add up to the body, also around multi-byte characters.
        let parts = highlight("café crème", "é");
        let joined: String = parts.iter().map(|part| part.text.as_str()).collect();
        assert_eq!(joined, "café crème");
    }
}
