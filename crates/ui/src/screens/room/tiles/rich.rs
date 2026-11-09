//! Rich text of the messages: the formatted body is parsed off the UI thread and the document
//! is kept per event. A spoiler is hidden until the user reveals it. A link click opens the web
//! link in the browser; a permalink (a pill or a link to an event) goes to the room view, which
//! routes it in the app.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::widget::text;
use iced::{Element, Task};
use lattice_core::api::timeline::{
    MessageContent, MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};

use super::Message;
use crate::theme::Tokens;
use crate::widgets::rich_text::{Doc, Target, parse, rich_text};

/// The parsed documents of the messages, the spoilers the user revealed, and the parses in
/// progress.
#[derive(Debug, Default)]
pub struct Cache {
    /// The formatted body each document was parsed from, and the document.
    docs: HashMap<TimelineItemId, (String, Arc<Doc>)>,
    /// The formatted body each parse in progress is for. An answer is kept only when it still
    /// matches the body the message has.
    pending: HashMap<TimelineItemId, String>,
    /// Spoilers the user revealed, by message and spoiler id.
    revealed: HashMap<TimelineItemId, HashSet<u32>>,
}

impl Cache {
    /// Starts the parse of the formatted bodies that are not parsed yet, and forgets the
    /// messages that are gone. A body that is already parsed cancels a parse still in progress
    /// for an earlier body, so that a late answer for it is dropped.
    pub fn sync(&mut self, items: &[TimelineItem]) -> Task<Message> {
        let live: HashSet<&TimelineItemId> = items.iter().map(|item| &item.id).collect();
        self.docs.retain(|id, _| live.contains(id));
        self.pending.retain(|id, _| live.contains(id));
        self.revealed.retain(|id, _| live.contains(id));
        let mut tasks = Vec::new();
        for item in items {
            let Some(html) = formatted_html(item) else {
                continue;
            };
            let parsed = self
                .docs
                .get(&item.id)
                .is_some_and(|(seen, _)| seen == html);
            if parsed {
                self.pending.remove(&item.id);
                continue;
            }
            if self.pending.get(&item.id).is_some_and(|seen| seen == html) {
                continue;
            }
            self.pending.insert(item.id.clone(), html.to_owned());
            let id = item.id.clone();
            let source = html.to_owned();
            let answer = html.to_owned();
            tasks.push(
                Task::future(parse_off_thread(source)).then(move |doc| match doc {
                    Some(doc) => Task::done(Message::Parsed {
                        id: id.clone(),
                        html: answer.clone(),
                        doc,
                    }),
                    // The parse failed or was cancelled: the answer is dropped.
                    None => Task::none(),
                }),
            );
        }
        Task::batch(tasks)
    }

    /// Stores the parse of `html` for message `id`, unless the message has another body now.
    pub fn parsed(&mut self, id: TimelineItemId, html: String, doc: Arc<Doc>) {
        if self.pending.get(&id) != Some(&html) {
            return;
        }
        self.pending.remove(&id);
        self.docs.insert(id, (html, doc));
    }

    /// The document of message `id`, when it was parsed from `html`.
    pub fn doc(&self, id: &TimelineItemId, html: &str) -> Option<&Arc<Doc>> {
        self.docs
            .get(id)
            .filter(|(seen, _)| seen == html)
            .map(|(_, doc)| doc)
    }

    /// Marks spoiler `spoiler` of message `id` as revealed.
    pub fn reveal(&mut self, id: TimelineItemId, spoiler: u32) {
        self.revealed.entry(id).or_default().insert(spoiler);
    }

    fn is_revealed(&self, id: &TimelineItemId, spoiler: u32) -> bool {
        self.revealed
            .get(id)
            .is_some_and(|spoilers| spoilers.contains(&spoiler))
    }
}

/// Parses `source` on a blocking thread. `None` when the thread did not finish.
async fn parse_off_thread(source: String) -> Option<Arc<Doc>> {
    tokio::task::spawn_blocking(move || Arc::new(parse(&source)))
        .await
        .ok()
}

/// The formatted body of a text or notice message, when it has one.
fn formatted_html(item: &TimelineItem) -> Option<&str> {
    match message_of(item)? {
        MessageContent {
            formatted_html: Some(html),
            kind: MessageKind::Text | MessageKind::Notice,
            ..
        } => Some(html.as_str()),
        _ => None,
    }
}

/// The message content of a row, when it is a message.
fn message_of(item: &TimelineItem) -> Option<&MessageContent> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    match &event.content {
        TimelineContent::Message(message) => Some(message),
        _ => None,
    }
}

/// The body of a text or notice message: its rich text once parsed, else its plain body. A
/// notice is drawn in the secondary colour when it is plain.
pub fn body<'a>(
    cache: &'a Cache,
    id: &'a TimelineItemId,
    message: &'a MessageContent,
    tokens: &Tokens,
) -> Element<'a, Message> {
    if let (MessageKind::Text | MessageKind::Notice, Some(html)) =
        (&message.kind, message.formatted_html.as_deref())
        && let Some(doc) = cache.doc(id, html)
    {
        return rich_text(
            doc,
            move |spoiler| cache.is_revealed(id, spoiler),
            move |target| match target {
                Target::Spoiler(spoiler) => Message::RevealSpoiler(id.clone(), spoiler),
                Target::Href(url) if super::is_permalink(&url) => Message::OpenPermalink(url),
                Target::Href(url) => Message::OpenLink(url),
            },
        );
    }
    let colour = match message.kind {
        MessageKind::Notice => tokens.colors.text_secondary,
        _ => tokens.colors.text_primary,
    };
    text(message.body.as_str())
        .size(tokens.font.size_body_md)
        .color(colour)
        .into()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lattice_core::api::timeline::{TimelineItem, TimelineItemId};

    use super::super::testing::item_with_id;
    use super::*;

    fn html_item(id: &str, html: &str) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            None,
            TimelineContent::Message(MessageContent {
                body: "plain".to_owned(),
                formatted_html: Some(html.to_owned()),
                kind: MessageKind::Text,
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
            "<b>old</b>".to_owned(),
            Arc::new(parse("<b>old</b>")),
        );
        assert!(cache.doc(&id, "<b>new</b>").is_none());
        assert!(cache.doc(&id, "<b>old</b>").is_none());
        // The answer of the current body is kept.
        cache.parsed(
            id.clone(),
            "<b>new</b>".to_owned(),
            Arc::new(parse("<b>new</b>")),
        );
        assert!(cache.doc(&id, "<b>new</b>").is_some());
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
    fn revert_to_cached_html_drops_the_pending_parse() {
        let mut cache = Cache::default();
        let id = TimelineItemId("m".to_owned());
        let _ = cache.sync(&[html_item("m", "<b>old</b>")]);
        cache.parsed(
            id.clone(),
            "<b>old</b>".to_owned(),
            Arc::new(parse("<b>old</b>")),
        );
        // The body changed: a parse of the new body is started.
        let _ = cache.sync(&[html_item("m", "<b>new</b>")]);
        assert_eq!(
            cache.pending.get(&id).map(String::as_str),
            Some("<b>new</b>")
        );
        // The body is back to the cached one: the parse of the new body is no longer wanted.
        let _ = cache.sync(&[html_item("m", "<b>old</b>")]);
        assert!(!cache.pending.contains_key(&id));
        assert!(cache.doc(&id, "<b>old</b>").is_some());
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
}
