//! Builds the content of an outgoing text message (W3.2a).

use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::api::timeline::{TextFormat, TextKind};

/// The Markdown dialect: GFM-style extras on top of CommonMark.
const MARKDOWN: Options = Options::ENABLE_STRIKETHROUGH
    .union(Options::ENABLE_TABLES)
    .union(Options::ENABLE_TASKLISTS);

/// Plain, Markdown, HTML or rainbow text as a `m.text` / `m.emote` / `m.notice` content.
///
/// The body loses its trailing whitespace. Markdown with formatting gets a
/// `formatted_body` (sanitised HTML); Markdown that is one plain paragraph is sent as
/// plain text only. Raw HTML typed as Markdown is escaped, never passed through; HTML
/// typed with [`TextFormat::Html`] is sanitised and its tags removed from the body.
pub(super) fn build(
    text: &str,
    format: TextFormat,
    kind: TextKind,
) -> RoomMessageEventContentWithoutRelation {
    let text = text.trim_end();
    let (body, html) = match format {
        TextFormat::Plain => (text.to_owned(), None),
        TextFormat::Markdown => (text.to_owned(), markdown_to_html(text)),
        TextFormat::Html => (
            html_text(text).trim_end().to_owned(),
            Some(clean_html(text)),
        ),
        TextFormat::Rainbow => (text.to_owned(), Some(rainbow_html(text))),
    };
    let body = body.as_str();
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

/// User HTML sanitised, keeping the Matrix spoiler and colour attributes.
fn clean_html(html: &str) -> String {
    ammonia::Builder::default()
        .add_tag_attributes(
            "span",
            ["data-mx-spoiler", "data-mx-color", "data-mx-bg-color"],
        )
        .add_tag_attributes("font", ["color", "data-mx-color", "data-mx-bg-color"])
        .clean(html)
        .to_string()
}

/// The text of `html`: its tags removed and the basic entities unescaped.
fn html_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    // `&amp;` last, so that `&amp;lt;` becomes `&lt;` and not `<`.
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Each character of `text` in its own colour, hue turning once over the text, as Element's
/// rainbow does. Spaces are not wrapped. Characters are HTML-escaped.
fn rainbow_html(text: &str) -> String {
    let count = text.chars().count().max(1);
    let step = std::f64::consts::TAU / count as f64;
    let mut html = String::with_capacity(text.len() * 24);
    for (index, c) in text.chars().enumerate() {
        if c == ' ' {
            html.push(c);
            continue;
        }
        let hue = index as f64 * step;
        let [red, green, blue] = lab_to_rgb(75.0, 127.0 * hue.cos(), 127.0 * hue.sin());
        html.push_str(&format!("<font color=\"#{red:02x}{green:02x}{blue:02x}\">"));
        push_escaped(&mut html, c);
        html.push_str("</font>");
    }
    html
}

/// Appends `c` as HTML text.
fn push_escaped(html: &mut String, c: char) {
    match c {
        '&' => html.push_str("&amp;"),
        '<' => html.push_str("&lt;"),
        '>' => html.push_str("&gt;"),
        '"' => html.push_str("&quot;"),
        '\'' => html.push_str("&#39;"),
        _ => html.push(c),
    }
}

/// CIELAB (D65) to 8-bit sRGB, clamped, as Element's colour helper converts.
fn lab_to_rgb(l: f64, a: f64, b: f64) -> [u8; 3] {
    // https://en.wikipedia.org/wiki/CIELAB_color_space#Reverse_transformation
    let y = (l + 16.0) / 116.0;
    let x = adjust_xyz(y + a / 500.0) * 0.9505;
    let z = adjust_xyz(y - b / 200.0) * 1.089;
    let y = adjust_xyz(y);
    let red = 3.240_969_94 * x - 1.537_383_18 * y - 0.498_610_76 * z;
    let green = -0.969_243_64 * x + 1.875_967_5 * y + 0.041_555_06 * z;
    let blue = 0.055_630_08 * x - 0.203_976_96 * y + 1.056_971_51 * z;
    [adjust_rgb(red), adjust_rgb(green), adjust_rgb(blue)]
}

fn adjust_xyz(v: f64) -> f64 {
    if v > 0.2069 {
        v.powi(3)
    } else {
        0.1284 * v - 0.01771
    }
}

/// Linear light to sRGB gamma, then to 0..=255.
fn adjust_rgb(v: f64) -> u8 {
    let corrected = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (corrected.clamp(0.0, 1.0) * 255.0).round() as u8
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

    #[test]
    fn html_format_sends_clean_html_and_text_body() {
        let content = build(
            "<b>hi</b> there &lt;3 <img src=x onerror=alert(1)>",
            TextFormat::Html,
            TextKind::Text,
        );

        let (body, formatted) = parts(&content);
        assert_eq!(body, "hi there <3");
        let html = formatted.expect("formatted body");
        assert!(html.contains("<b>hi</b>"), "{html}");
        // The sanitiser keeps the image but drops the event handler.
        assert!(!html.contains("onerror"), "{html}");
    }

    #[test]
    fn html_format_keeps_spoiler_attribute() {
        let content = build(
            "<span data-mx-spoiler>secret</span>",
            TextFormat::Html,
            TextKind::Text,
        );

        let (body, formatted) = parts(&content);
        assert_eq!(body, "secret");
        let html = formatted.expect("formatted body");
        assert!(html.contains("data-mx-spoiler"), "{html}");
    }

    #[test]
    fn rainbow_format_colours_each_char() {
        let content = build("ab c", TextFormat::Rainbow, TextKind::Text);

        let (body, formatted) = parts(&content);
        assert_eq!(body, "ab c");
        let html = formatted.expect("formatted body");
        // One coloured font per char, the space left bare.
        assert_eq!(html.matches("<font color=\"#").count(), 3, "{html}");
        assert!(html.ends_with("</font>"), "{html}");
        assert!(html.contains("</font> <font"), "{html}");
        assert!(!html.contains("&nbsp;"), "{html}");

        // Markup in the text is escaped, not passed through.
        let content = build("<i>", TextFormat::Rainbow, TextKind::Text);
        let (_, formatted) = parts(&content);
        let html = formatted.expect("formatted body");
        assert!(html.contains(">&lt;</font>"), "{html}");
        assert!(!html.contains("<i>"), "{html}");
    }

    #[test]
    fn rainbow_emote() {
        let emote = build("hi", TextFormat::Rainbow, TextKind::Emote);
        assert!(matches!(emote.msgtype, MessageType::Emote(_)));
        assert!(parts(&emote).1.is_some());
    }
}
