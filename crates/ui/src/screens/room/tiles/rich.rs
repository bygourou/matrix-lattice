//! Rich text of the messages: the formatted body is parsed off the UI thread and the document
//! is kept per event. A spoiler is hidden until the user reveals it. A link click opens the web
//! link in the browser; a permalink (a pill or a link to an event) goes to the room view, which
//! routes it in the app.
//!
//! A plain body with a URL in it is parsed too, so that the URL is a link. An emote is parsed as
//! `* name` and its body, so its links and pills work as in any message.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::widget::image::Handle;
use iced::{Color, Element, Task};
use lattice_core::api::timeline::{
    EventItem, MessageContent, MessageKind, TimelineContent, TimelineItem, TimelineItemId,
    TimelineItemKind,
};

use super::Message;
use super::message;
use super::state;
use crate::theme::Tokens;
use crate::widgets::rich_text::emoji;
use crate::widgets::rich_text::{
    Doc, Look, Target, has_room_mention, may_hold_url, parse_mentions, rich_text_with_look,
};

/// What a message is parsed from: its HTML, and whether its `@room` is a mention. Two sources with
/// the same HTML are two documents when only the mention differs (an edit can change it alone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source<'a> {
    pub html: Cow<'a, str>,
    pub room_mention: bool,
}

impl Source<'_> {
    /// The same source with its own copy of the HTML, as the cache keeps it.
    pub fn into_owned(self) -> Source<'static> {
        Source {
            html: Cow::Owned(self.html.into_owned()),
            room_mention: self.room_mention,
        }
    }
}

/// Whether `seen`, a source kept by the cache, is the current `source` of a message.
fn is_current(seen: &Source<'_>, source: Option<&Source<'_>>) -> bool {
    source.is_some_and(|source| source == seen)
}

/// The parsed documents of the messages, the spoilers the user revealed, and the parses in
/// progress.
#[derive(Debug, Default)]
pub struct Cache {
    /// The source each document was parsed from, and the document.
    docs: HashMap<TimelineItemId, (Source<'static>, Arc<Doc>)>,
    /// The source each parse in progress is for. An answer is kept only when it still matches
    /// the source the message has.
    pending: HashMap<TimelineItemId, Source<'static>>,
    /// Spoilers the user revealed, by message and spoiler id.
    revealed: HashMap<TimelineItemId, HashSet<u32>>,
    /// Code blocks the user toggled away from their starting state, by message and block id.
    flipped: HashMap<TimelineItemId, HashSet<u32>>,
}

impl Cache {
    /// Starts the parse of the sources that are not parsed yet, and forgets the messages that
    /// are gone. A document whose source is gone or changed is dropped, so that a row is drawn
    /// as plain text until its new source is parsed. A source that is already parsed cancels a
    /// parse still in progress for an earlier one, so that a late answer for it is dropped.
    pub fn sync(&mut self, items: &[TimelineItem]) -> Task<Message> {
        self.sync_rows(items, Some(items))
    }

    /// Like [`Rich::sync`] for `items` that only grew at the end: the rows from `from` on are new.
    /// Only they are read: nothing is gone, and the rows before are unchanged.
    pub fn append(&mut self, items: &[TimelineItem], from: usize) -> Task<Message> {
        self.sync_rows(&items[from.min(items.len())..], None)
    }

    /// Reads `rows`. `all` is every row when rows may be gone (their state is forgotten), `None`
    /// when none is.
    fn sync_rows(&mut self, rows: &[TimelineItem], all: Option<&[TimelineItem]>) -> Task<Message> {
        let items = rows;
        // Most timelines hold nothing to forget: the set of the rows is built only when needed.
        if let Some(all) = all
            && !(self.docs.is_empty()
                && self.pending.is_empty()
                && self.revealed.is_empty()
                && self.flipped.is_empty())
        {
            let live: HashSet<&TimelineItemId> = all.iter().map(|item| &item.id).collect();
            self.docs.retain(|id, _| live.contains(id));
            self.pending.retain(|id, _| live.contains(id));
            self.revealed.retain(|id, _| live.contains(id));
            self.flipped.retain(|id, _| live.contains(id));
        }
        let mut tasks = Vec::new();
        for item in items {
            let source = source(item);
            let stale = !self.docs.is_empty()
                && self
                    .docs
                    .get(&item.id)
                    .is_some_and(|(seen, _)| !is_current(seen, source.as_ref()));
            if stale {
                self.docs.remove(&item.id);
            }
            let Some(source) = source else {
                if !self.pending.is_empty() {
                    self.pending.remove(&item.id);
                }
                continue;
            };
            if self.docs.contains_key(&item.id) {
                self.pending.remove(&item.id);
                continue;
            }
            if self
                .pending
                .get(&item.id)
                .is_some_and(|seen| is_current(seen, Some(&source)))
            {
                continue;
            }
            let answer = source.clone().into_owned();
            self.pending.insert(item.id.clone(), answer.clone());
            let id = item.id.clone();
            let (html, room_mention) = (source.html.into_owned(), source.room_mention);
            tasks.push(Task::future(parse_off_thread(html, room_mention)).then(
                move |doc| match doc {
                    Some(doc) => Task::done(Message::Parsed {
                        id: id.clone(),
                        source: answer.clone(),
                        doc,
                    }),
                    // The parse failed or was cancelled: the answer is dropped.
                    None => Task::none(),
                },
            ));
        }
        Task::batch(tasks)
    }

    /// Stores the parse of `source` for message `id`, unless the message has another source now.
    pub fn parsed(&mut self, id: TimelineItemId, source: Source<'static>, doc: Arc<Doc>) {
        if self.pending.get(&id) != Some(&source) {
            return;
        }
        self.pending.remove(&id);
        self.docs.insert(id, (source, doc));
    }

    /// The document of message `id`. It is the parse of the message's current source: `sync`
    /// drops a document whose source changed.
    pub fn doc(&self, id: &TimelineItemId) -> Option<&Arc<Doc>> {
        self.docs.get(id).map(|(_, doc)| doc)
    }

    /// Marks spoiler `spoiler` of message `id` as revealed.
    pub fn reveal(&mut self, id: TimelineItemId, spoiler: u32) {
        self.revealed.entry(id).or_default().insert(spoiler);
    }

    /// Toggles code block `code` of message `id`: collapsed when it was expanded, and back.
    pub fn toggle_code(&mut self, id: TimelineItemId, code: u32) {
        let flipped = self.flipped.entry(id).or_default();
        if !flipped.remove(&code) {
            flipped.insert(code);
        }
    }

    fn is_revealed(&self, id: &TimelineItemId, spoiler: u32) -> bool {
        self.revealed
            .get(id)
            .is_some_and(|spoilers| spoilers.contains(&spoiler))
    }

    fn is_flipped(&self, id: &TimelineItemId, code: u32) -> bool {
        self.flipped
            .get(id)
            .is_some_and(|blocks| blocks.contains(&code))
    }
}

/// Parses `html` on a blocking thread. `None` when the thread did not finish.
async fn parse_off_thread(html: String, room_mention: bool) -> Option<Arc<Doc>> {
    tokio::task::spawn_blocking(move || Arc::new(parse_mentions(&html, room_mention)))
        .await
        .ok()
}

/// The HTML a row is parsed from, and keyed by: the formatted body of a text, notice or emote,
/// or its escaped plain body when that holds a URL or a whole-word `@room` mention. An emote is
/// `* name ` and its body. `None` for the other rows, and for a plain body with neither: it is
/// drawn as it is.
pub fn source(item: &TimelineItem) -> Option<Source<'_>> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    let TimelineContent::Message(message) = &event.content else {
        return None;
    };
    let room_mention = message.mentions_room;
    let html = match &message.kind {
        MessageKind::Text | MessageKind::Notice => {
            return text_source(
                &message.body,
                message.formatted_html.as_deref(),
                room_mention,
            );
        }
        MessageKind::Emote => {
            let body = match &message.formatted_html {
                Some(html) => html.clone(),
                None => plain_html(&message.body, room_mention)?,
            };
            let name = escape(&state::name(event, &event.sender));
            Cow::Owned(format!("* {name} {body}"))
        }
        _ => return None,
    };
    Some(Source { html, room_mention })
}

/// The HTML a text or notice body is parsed from: its formatted HTML when it has one, else its
/// escaped plain body when that holds a URL or, for a message that mentions the room, a
/// whole-word `@room`. `None` when a plain body has neither: it is drawn as plain text.
pub fn text_source<'a>(
    body: &'a str,
    formatted_html: Option<&'a str>,
    room_mention: bool,
) -> Option<Source<'a>> {
    let html = match formatted_html {
        Some(html) => Cow::Borrowed(html),
        None => Cow::Owned(plain_html(body, room_mention)?),
    };
    Some(Source { html, room_mention })
}

/// The escaped plain body, with its line breaks as `br` and its spaces kept, when it holds a URL
/// or, for a message that mentions the room, a whole-word `@room`. `None` otherwise.
fn plain_html(body: &str, room_mention: bool) -> Option<String> {
    let mention = room_mention && has_room_mention(body);
    (mention || has_url(body)).then(|| {
        body.split('\n')
            .map(plain_line)
            .collect::<Vec<_>>()
            .join("<br>")
    })
}

/// One line of a plain body as HTML. HTML collapses spaces, so a space at the start of the line
/// or after another blank is `&nbsp;`; the first space of a run stays a plain space.
fn plain_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    // The line start counts as a blank: its spaces are kept too.
    let mut after_blank = true;
    for ch in line.chars() {
        match ch {
            ' ' | '\t' if after_blank => out.push_str("&nbsp;"),
            ' ' | '\t' => out.push(' '),
            _ => push_escaped(&mut out, ch),
        }
        after_blank = matches!(ch, ' ' | '\t');
    }
    out
}

/// Whether `text` holds a web URL, the scheme or the `www.` prefix in any case.
fn has_url(text: &str) -> bool {
    // Without a copy of the text: this runs for every row on each diff of the timeline, so a
    // cheap scan rules the rows without a URL out first.
    if !may_hold_url(text) {
        return false;
    }
    let bytes = text.as_bytes();
    ["http://", "https://", "www."].iter().any(|needle| {
        bytes
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
    })
}

/// `text` with the characters that are special in HTML escaped.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        push_escaped(&mut out, ch);
    }
    out
}

/// Pushes `ch` to `out`, escaped when it is special in HTML.
fn push_escaped(out: &mut String, ch: char) {
    match ch {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        '\'' => out.push_str("&#39;"),
        _ => out.push(ch),
    }
}

/// The body of a text, notice or emote message: its rich text once parsed, else its plain
/// text (an emote is `* name body`). A notice is drawn in the secondary colour when it is plain.
/// `emoji` is the loaded image of a custom emoji (see `rich_text_with_emoji`). `look` says how
/// the rich text is laid out (big emoji, numbered code lines).
pub fn body<'a>(
    cache: &'a Cache,
    item: &'a TimelineItem,
    event: &'a EventItem,
    emoji: &dyn Fn(&str) -> Option<Handle>,
    look: Look,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let id = &item.id;
    if let Some(doc) = cache.doc(id) {
        let flipped = move |code| cache.is_flipped(id, code);
        return rich_text_with_look(
            doc,
            move |spoiler| cache.is_revealed(id, spoiler),
            move |target| match target {
                Target::Spoiler(spoiler) => Message::RevealSpoiler(id.clone(), spoiler),
                Target::CodeToggle(code) => Message::ToggleCode(id.clone(), code),
                Target::Href(url) if super::is_permalink(&url) => Message::OpenPermalink(url),
                Target::Href(url) => Message::OpenLink(url),
            },
            emoji,
            &flipped,
            look,
        );
    }
    let colour = match &event.content {
        TimelineContent::Message(MessageContent {
            kind: MessageKind::Notice,
            ..
        }) => tokens.colors.text_secondary,
        _ => tokens.colors.text_primary,
    };
    plain(message::body(event), tokens.font.size_body_md, colour)
}

/// The plain text of a body, with its emoji drawn in the emoji font (see `emoji::text`).
fn plain_text(content: String, size: f32, colour: Color) -> emoji::Text {
    emoji::text(&content)
        .size(size)
        .color(colour)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
}

/// The plain body of a message as one text. It breaks inside a word wider than the bubble (a
/// long unbroken string) instead of running past the bubble's edge.
fn plain<'a>(content: String, size: f32, colour: Color) -> Element<'a, Message> {
    plain_text(content, size, colour).into()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lattice_core::api::timeline::{TimelineItem, TimelineItemId};

    use super::super::testing::item_with_id;
    use super::*;
    use crate::widgets::rich_text::parse;

    /// The HTML a row is parsed from, for the tests that check its text.
    fn source_html(item: &TimelineItem) -> Option<String> {
        source(item).map(|source| source.html.into_owned())
    }

    /// The source of a formatted body with no mention, as the cache keeps it.
    fn html_source(html: &str) -> Source<'static> {
        Source {
            html: Cow::Owned(html.to_owned()),
            room_mention: false,
        }
    }

    fn html_item(id: &str, html: &str) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            None,
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: "plain".to_owned(),
                formatted_html: Some(html.to_owned()),
                kind: MessageKind::Text,
            }),
        )
    }

    fn message_item(id: &str, kind: MessageKind, body: &str, html: Option<&str>) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: body.to_owned(),
                formatted_html: html.map(str::to_owned),
                kind,
            }),
        )
    }

    #[test]
    fn parsed_doc_for_stale_html_is_dropped() {
        let items = vec![html_item("m", "<b>new</b>")];
        let mut cache = Cache::default();
        let _ = cache.sync(&items);
        let id = TimelineItemId("m".to_owned());
        // The message was edited while the parse ran: the old answer is not kept.
        cache.parsed(
            id.clone(),
            html_source("<b>old</b>"),
            Arc::new(parse("<b>old</b>")),
        );
        assert!(cache.doc(&id).is_none());
        // The answer of the current body is kept.
        cache.parsed(
            id.clone(),
            html_source("<b>new</b>"),
            Arc::new(parse("<b>new</b>")),
        );
        assert!(cache.doc(&id).is_some());
    }

    #[test]
    fn a_parse_is_started_once_per_body() {
        let items = vec![html_item("m", "<b>x</b>")];
        let mut cache = Cache::default();
        let _ = cache.sync(&items);
        assert_eq!(cache.pending.len(), 1);
        let _ = cache.sync(&items);
        assert_eq!(cache.pending.len(), 1);
    }

    #[test]
    fn a_gone_message_is_forgotten() {
        let mut cache = Cache::default();
        let _ = cache.sync(&[html_item("m", "<b>x</b>")]);
        let id = TimelineItemId("m".to_owned());
        cache.reveal(id.clone(), 0);
        let _ = cache.sync(&[]);
        assert!(cache.pending.is_empty());
        assert!(cache.revealed.is_empty());
    }

    #[test]
    fn changed_body_drops_its_old_doc_and_parses_the_new_one() {
        let mut cache = Cache::default();
        let id = TimelineItemId("m".to_owned());
        let _ = cache.sync(&[html_item("m", "<b>old</b>")]);
        cache.parsed(
            id.clone(),
            html_source("<b>old</b>"),
            Arc::new(parse("<b>old</b>")),
        );
        assert!(cache.doc(&id).is_some());
        // The body changed: the old doc is dropped and a parse of the new body is started.
        let _ = cache.sync(&[html_item("m", "<b>new</b>")]);
        assert!(cache.doc(&id).is_none());
        assert_eq!(
            cache.pending.get(&id).map(|seen| seen.html.as_ref()),
            Some("<b>new</b>")
        );
    }

    #[test]
    fn revert_to_cached_html_drops_the_pending_parse() {
        let mut cache = Cache::default();
        let id = TimelineItemId("m".to_owned());
        let _ = cache.sync(&[html_item("m", "<b>old</b>")]);
        cache.parsed(
            id.clone(),
            html_source("<b>old</b>"),
            Arc::new(parse("<b>old</b>")),
        );
        // The body changed: the old doc is dropped and a parse of the new body is started.
        let _ = cache.sync(&[html_item("m", "<b>new</b>")]);
        // The body is back to the first one: the parse of the new body is no longer wanted,
        // and the old body is parsed again since its doc was dropped.
        let _ = cache.sync(&[html_item("m", "<b>old</b>")]);
        assert_eq!(
            cache.pending.get(&id).map(|seen| seen.html.as_ref()),
            Some("<b>old</b>")
        );
        assert!(cache.doc(&id).is_none());
    }

    #[test]
    fn reveals_are_kept_per_message() {
        let mut cache = Cache::default();
        let a = TimelineItemId("a".to_owned());
        let b = TimelineItemId("b".to_owned());
        cache.reveal(a.clone(), 1);
        assert!(cache.is_revealed(&a, 1));
        assert!(!cache.is_revealed(&a, 2));
        assert!(!cache.is_revealed(&b, 1));
    }

    #[test]
    fn toggles_are_kept_per_message() {
        let mut cache = Cache::default();
        let a = TimelineItemId("a".to_owned());
        let b = TimelineItemId("b".to_owned());
        cache.toggle_code(a.clone(), 3);
        assert!(cache.is_flipped(&a, 3));
        assert!(!cache.is_flipped(&a, 4));
        assert!(!cache.is_flipped(&b, 3));
        // A second toggle gives the block back its starting state.
        cache.toggle_code(a.clone(), 3);
        assert!(!cache.is_flipped(&a, 3));
    }

    #[test]
    fn plain_body_with_url_is_parsed() {
        let item = message_item("m", MessageKind::Text, "see https://x.org", None);
        assert_eq!(source_html(&item).as_deref(), Some("see https://x.org"));
        let mut cache = Cache::default();
        let _ = cache.sync(&[item]);
        assert!(cache.pending.contains_key(&TimelineItemId("m".to_owned())));
    }

    fn mention_item(id: &str, body: &str, html: Option<&str>, room: bool) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                mentions_room: room,
                body: body.to_owned(),
                formatted_html: html.map(str::to_owned),
                kind: MessageKind::Text,
            }),
        )
    }

    #[test]
    fn a_room_mention_is_parsed_even_without_a_url() {
        let mentioned = mention_item("m", "hi @room", None, true);
        assert!(source(&mentioned).is_some_and(|source| source.room_mention));
        let plain = mention_item("n", "hi @room", None, false);
        assert!(source(&plain).is_none());
        // An `@room` inside a word is no mention: the flag alone does not parse the body.
        for body in ["hi @roomie", "mail x@room"] {
            let inside_a_word = mention_item("o", body, None, true);
            assert!(source(&inside_a_word).is_none(), "{body}");
        }
    }

    #[test]
    fn an_edit_that_only_changes_the_mention_reparses() {
        let mut cache = Cache::default();
        let id = TimelineItemId("m".to_owned());
        let plain = mention_item("m", "hi @room", Some("<p>hi @room</p>"), false);
        let _ = cache.sync(std::slice::from_ref(&plain));
        let answer = source(&plain).map(Source::into_owned);
        if let Some(answer) = answer {
            cache.parsed(
                id.clone(),
                answer,
                Arc::new(parse_mentions("<p>hi @room</p>", false)),
            );
        }
        assert!(cache.doc(&id).is_some());
        // Same HTML, now a mention: the doc without the pill is dropped and parsed again.
        let mention = mention_item("m", "hi @room", Some("<p>hi @room</p>"), true);
        let _ = cache.sync(std::slice::from_ref(&mention));
        assert!(cache.doc(&id).is_none());
        assert!(cache.pending.get(&id).is_some_and(|seen| seen.room_mention));
    }

    #[test]
    fn plain_body_without_url_is_not_parsed() {
        let item = message_item("m", MessageKind::Text, "just words", None);
        assert_eq!(source(&item), None);
        let mut cache = Cache::default();
        let _ = cache.sync(&[item]);
        assert!(cache.pending.is_empty());
    }

    #[test]
    fn emote_source_has_sender_prefix() {
        let plain = message_item("e", MessageKind::Emote, "waves https://x.org", None);
        assert_eq!(
            source_html(&plain).as_deref(),
            Some("* Alice waves https://x.org")
        );
        let formatted = message_item("f", MessageKind::Emote, "waves", Some("<b>waves</b>"));
        assert_eq!(
            source_html(&formatted).as_deref(),
            Some("* Alice <b>waves</b>")
        );
        let no_link = message_item("n", MessageKind::Emote, "waves", None);
        assert_eq!(source(&no_link), None);
    }

    /// A URL in an emote's sender name is in its source, so it is linked too.
    #[test]
    fn emote_name_url_is_linked() {
        let item = item_with_id(
            "e",
            "@bob:x",
            Some("Bob https://b.org"),
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: "waves https://x.org".to_owned(),
                formatted_html: None,
                kind: MessageKind::Emote,
            }),
        );
        assert_eq!(
            source_html(&item).as_deref(),
            Some("* Bob https://b.org waves https://x.org")
        );
    }

    /// Spaces survive the HTML: a run of spaces keeps its width, lines break with `br`.
    #[test]
    fn plain_body_keeps_spaces() {
        let item = message_item("m", MessageKind::Text, "a  b\n   c https://x", None);
        assert_eq!(
            source_html(&item).as_deref(),
            Some("a &nbsp;b<br>&nbsp;&nbsp;&nbsp;c https://x")
        );
    }

    #[test]
    fn body_html_is_escaped() {
        let item = message_item(
            "m",
            MessageKind::Text,
            "<b>x</b> & \"y\" 'z'\nhttps://a.org",
            None,
        );
        assert_eq!(
            source_html(&item).as_deref(),
            Some("&lt;b&gt;x&lt;/b&gt; &amp; &quot;y&quot; &#39;z&#39;<br>https://a.org")
        );
    }

    /// The emoji of a plain body (no parsed document) are drawn in the emoji font, as the parsed
    /// bodies are: the grey outlines of the emoji font's fallback are what this guards.
    #[test]
    fn plain_body_draws_its_emoji_in_the_emoji_font() {
        use crate::theme::fonts;
        for emoji_text in [
            "\u{1F44D}",
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
            "\u{1F1EB}\u{1F1F7}",
            "1\u{FE0F}\u{20E3}",
            "\u{2764}\u{FE0F}",
        ] {
            let content = format!("say {emoji_text} ok");
            let runs = plain_text(content, 14.0, Color::BLACK).drawn_runs();
            assert!(
                runs.contains(&(emoji_text.to_owned(), Some(fonts::EMOJI))),
                "{emoji_text:?} in the emoji font: {runs:?}"
            );
        }
    }

    /// A 200-character word with no space breaks across lines in a 200 px bubble: the text is
    /// taller than one line (a text's width is capped at its box, so the height shows the wrap).
    #[test]
    fn a_long_unbroken_word_wraps_inside_the_bubble() {
        let height_in_bubble = |content: &str| {
            let view: Element<'_, Message> =
                iced::widget::container(plain(content.to_owned(), 14.0, Color::BLACK))
                    .width(200.0)
                    .into();
            let mut sim = iced_test::simulator(view);
            sim.find(content)
                .expect("the body is shown")
                .bounds()
                .height
        };
        let word = "x".repeat(200);
        let height = height_in_bubble(&word);
        assert!(
            height > 2.0 * height_in_bubble("x"),
            "the word stays on one line: {height}"
        );
    }
}
