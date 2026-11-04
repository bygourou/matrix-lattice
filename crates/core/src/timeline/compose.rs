//! Builds the content of an outgoing text message (W3.2a).

use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::api::timeline::{TextFormat, TextKind};

/// The Markdown dialect: GFM-style extras on top of CommonMark.
const MARKDOWN: Options = Options::ENABLE_STRIKETHROUGH
    .union(Options::ENABLE_TABLES)
    .union(Options::ENABLE_TASKLISTS);

/// Plain or Markdown text as a `m.text` / `m.emote` / `m.notice` content.
///
/// The body loses its trailing whitespace. Markdown with formatting gets a
/// `formatted_body` (sanitised HTML); Markdown that is one plain paragraph is sent as
/// plain text only. Raw HTML typed by the user is escaped, never passed through.
pub(super) fn build(
    body: &str,
    format: TextFormat,
    kind: TextKind,
) -> RoomMessageEventContentWithoutRelation {
    let body = body.trim_end();
    let html = match format {
        TextFormat::Plain => None,
        TextFormat::Markdown => markdown_to_html(body),
    };
    match (kind, html) {
        (TextKind::Text, None) => RoomMessageEventContentWithoutRelation::text_plain(body),
        (TextKind::Text, Some(html)) => {
            RoomMessageEventContentWithoutRelation::text_html(body, html)
        }
        (TextKind::Emote, None) => RoomMessageEventContentWithoutRelation::emote_plain(body),
        (TextKind::Emote, Some(html)) => {
            RoomMessageEventContentWithoutRelation::emote_html(body, html)
        }
        (TextKind::Notice, None) => RoomMessageEventContentWithoutRelation::notice_plain(body),
        (TextKind::Notice, Some(html)) => {
            RoomMessageEventContentWithoutRelation::notice_html(body, html)
        }
    }
}

/// Renders Markdown to sanitised HTML, or `None` when the text has no markup beyond
/// one plain paragraph (the body alone is enough then).
fn markdown_to_html(text: &str) -> Option<String> {
    // Raw HTML is shown as text, and a soft line break is a visible line break.
    let events: Vec<Event<'_>> = Parser::new_ext(text, MARKDOWN)
        .map(|event| match event {
            Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
            Event::SoftBreak => Event::HardBreak,
            other => other,
        })
        .collect();
    if is_plain(&events) {
        return None;
    }
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.into_iter());
    Some(ammonia::clean(html.trim_end()))
}

/// True for text made of at most one paragraph of plain text, without any inline markup.
fn is_plain(events: &[Event<'_>]) -> bool {
    let mut paragraphs = 0;
    let plain = events.iter().all(|event| match event {
        Event::Text(_) => true,
        Event::Start(Tag::Paragraph) => {
            paragraphs += 1;
            true
        }
        Event::End(TagEnd::Paragraph)
        | Event::Start(Tag::HtmlBlock)
        | Event::End(TagEnd::HtmlBlock) => true,
        _ => false,
    });
    plain && paragraphs <= 1
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::message::MessageType;

    use super::*;

    /// The body and formatted body (HTML) of a text-like content.
    fn parts(content: &RoomMessageEventContentWithoutRelation) -> (&str, Option<&str>) {
        match &content.msgtype {
            MessageType::Text(c) => (&c.body, c.formatted.as_ref().map(|f| f.body.as_str())),
            MessageType::Emote(c) => (&c.body, c.formatted.as_ref().map(|f| f.body.as_str())),
            MessageType::Notice(c) => (&c.body, c.formatted.as_ref().map(|f| f.body.as_str())),
            other => panic!("not a text message: {other:?}"),
        }
    }

    #[test]
    fn plain_text_stays_plain_without_markup() {
        let content = build("just some words  \n", TextFormat::Markdown, TextKind::Text);
        assert_eq!(parts(&content), ("just some words", None));

        let content = build("**not bold**", TextFormat::Plain, TextKind::Text);
        assert_eq!(parts(&content), ("**not bold**", None));
    }

    #[test]
    fn markdown_bold_gets_formatted_body() {
        let content = build("hello **world**", TextFormat::Markdown, TextKind::Text);

        let (body, formatted) = parts(&content);
        assert_eq!(body, "hello **world**");
        assert_eq!(formatted, Some("<p>hello <strong>world</strong></p>"));
    }

    #[test]
    fn raw_html_is_escaped() {
        let content = build(
            "<img src=x onerror=alert(1)> **bold**",
            TextFormat::Markdown,
            TextKind::Text,
        );

        let (_, formatted) = parts(&content);
        let html = formatted.expect("formatted body");
        assert!(
            html.contains("&lt;img src=x onerror=alert(1)&gt;"),
            "{html}"
        );
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("<strong>bold</strong>"), "{html}");

        // A raw HTML block alone is plain text: nothing is sent as HTML.
        let content = build(
            "<script>alert(1)</script>",
            TextFormat::Markdown,
            TextKind::Text,
        );
        assert_eq!(parts(&content), ("<script>alert(1)</script>", None));
    }

    #[test]
    fn emote_and_notice_msgtypes() {
        let emote = build("waves **hi**", TextFormat::Markdown, TextKind::Emote);
        assert!(matches!(emote.msgtype, MessageType::Emote(_)));
        assert!(parts(&emote).1.is_some());

        let notice = build("done", TextFormat::Plain, TextKind::Notice);
        assert!(matches!(notice.msgtype, MessageType::Notice(_)));
        assert_eq!(parts(&notice), ("done", None));
    }

    #[test]
    fn newlines_become_br() {
        let content = build("line one\nline two\n", TextFormat::Markdown, TextKind::Text);

        let (body, formatted) = parts(&content);
        assert_eq!(body, "line one\nline two");
        let html = formatted.expect("formatted body");
        assert!(html.contains("line one<br"), "{html}");
        assert!(html.contains("line two"), "{html}");
    }
}
