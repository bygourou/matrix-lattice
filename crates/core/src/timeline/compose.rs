//! Builds the content of an outgoing text message (W3.2a).

use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::events::room::message::{
    RoomMessageEventContent, RoomMessageEventContentWithoutRelation,
};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::api::timeline::{Emoticon, TextFormat, TextKind};

use super::sanitize;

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
/// User pills (links to `matrix.to/#/@user`) of Markdown and HTML text are listed in
/// `m.mentions`, and a Markdown pill is written as its plain label in the body.
///
/// `emoticons` are the custom emoji the text uses: a message with any gets an HTML body, where
/// each `:shortcode:` is an image (see [`insert_emoticons`]). The body keeps the shortcodes.
pub(crate) fn build(
    text: &str,
    format: TextFormat,
    kind: TextKind,
    emoticons: &[Emoticon],
) -> RoomMessageEventContentWithoutRelation {
    let text = text.trim_end();
    let has_emoticons = !emoticons.is_empty();
    let (body, html) = match format {
        TextFormat::Plain if has_emoticons => (text.to_owned(), Some(plain_html(text))),
        TextFormat::Plain => (text.to_owned(), None),
        TextFormat::Markdown => (pill_labels(text), markdown_to_html(text, has_emoticons)),
        TextFormat::Html => (
            html_text(text).trim_end().to_owned(),
            Some(sanitize::sanitize(text)),
        ),
        TextFormat::Rainbow => (text.to_owned(), Some(rainbow_html(text))),
    };
    let html = html.map(|html| insert_emoticons(&html, emoticons));
    let mentions = match format {
        TextFormat::Markdown | TextFormat::Html => {
            html.as_deref().map(mentioned_users).unwrap_or_default()
        }
        TextFormat::Plain | TextFormat::Rainbow => Vec::new(),
    };
    let body = body.as_str();
    let mut content = match (kind, html) {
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
    };
    if !mentions.is_empty() {
        content.mentions = Some(Mentions::with_user_ids(mentions));
    }
    content
}

/// The content of a text message as `TimelineCmd::SendText` sends it: [`build`] with no relation.
/// A scheduled message is sent with this too, so a due message matches an immediate send.
pub(crate) fn text_content(
    text: &str,
    format: TextFormat,
    kind: TextKind,
    emoticons: &[Emoticon],
) -> RoomMessageEventContent {
    build(text, format, kind, emoticons).with_relation(None)
}

/// The href prefix of a matrix.to link, as the HTML of a pill writes it.
const PILL_HREF: &str = "href=\"https://matrix.to/#/";

/// The Markdown prefix of a matrix.to link, after the label's closing bracket.
const PILL_LINK: &str = "](https://matrix.to/#/";

/// The user IDs of the matrix.to user links in `html`, in order, without repeats. Room and
/// event links are not mentions.
fn mentioned_users(html: &str) -> Vec<OwnedUserId> {
    let mut users: Vec<OwnedUserId> = Vec::new();
    for (index, _) in html.match_indices(PILL_HREF) {
        let rest = &html[index + PILL_HREF.len()..];
        let target = rest.split('"').next().unwrap_or_default();
        if let Some(user) = pill_user(target).filter(|user| !users.contains(user)) {
            users.push(user);
        }
    }
    users
}

/// The user ID of a matrix.to link target (`@user%3Aserver?via=…`), `None` for anything else.
fn pill_user(target: &str) -> Option<OwnedUserId> {
    let decoded = percent_decode(target);
    let id = decoded.split('?').next()?.split('/').next()?;
    if !id.starts_with('@') || !id.contains(':') {
        return None;
    }
    OwnedUserId::try_from(id).ok()
}

/// `text` with its `%XX` escapes decoded; a malformed escape is kept as it is.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escape = bytes
            .get(index + 1..index + 3)
            .filter(|_| bytes[index] == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escape {
            Some(byte) => {
                out.push(byte);
                index += 3;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `markdown` with each link to a matrix.to link (`[label](https://matrix.to/#/…)`) replaced by
/// its label, unescaped. Other text is kept as it is.
fn pill_labels(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        // An odd number of backslashes before the bracket escapes it.
        let trailing = out.len() - out.trim_end_matches('\\').len();
        match pill_link(after).filter(|_| trailing.is_multiple_of(2)) {
            Some((label, len)) => {
                out.push_str(&label);
                rest = &after[len..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The label of the matrix.to link at the start of `after` (the text following a `[`), and
/// how many bytes of `after` it spans.
fn pill_link(after: &str) -> Option<(String, usize)> {
    let mut escaped = false;
    let mut end = None;
    for (index, c) in after.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == ']' {
            end = Some(index);
            break;
        }
    }
    let end = end?;
    let tail = after[end..].strip_prefix(PILL_LINK)?;
    let close = tail.find(')')?;
    let len = end + PILL_LINK.len() + close + 1;
    Some((unescape_label(&after[..end]), len))
}

/// A Markdown label with its `\[`, `\]` and `\\` escapes removed.
fn unescape_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some('[' | ']' | '\\')) => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// The text of `html`: its tags removed and the basic entities unescaped.
fn html_text(html: &str) -> String {
    // A new paragraph starts a line, as a line break does.
    let html = html.replace("</p><p>", "<br>");
    let mut text = String::with_capacity(html.len());
    let mut tag = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                if is_line_break(&tag) {
                    text.push('\n');
                }
            }
            _ if in_tag => tag.push(c),
            _ => text.push(c),
        }
    }
    // `&amp;` last, so that `&amp;lt;` becomes `&lt;` and not `<`.
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Whether a tag, without its brackets, is a line break: `br` in any of its spellings.
fn is_line_break(tag: &str) -> bool {
    let name = tag.trim().trim_end_matches('/').trim();
    name.eq_ignore_ascii_case("br")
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
/// one plain paragraph (the body alone is enough then). `always_html` renders plain text too.
fn markdown_to_html(text: &str, always_html: bool) -> Option<String> {
    // Raw HTML is shown as text, and a soft line break is a visible line break.
    let events: Vec<Event<'_>> = Parser::new_ext(text, MARKDOWN)
        .map(|event| match event {
            Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
            Event::SoftBreak => Event::HardBreak,
            other => other,
        })
        .collect();
    if !always_html && is_plain(&events) {
        return None;
    }
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.into_iter());
    Some(sanitize::sanitize(html.trim_end()))
}

/// `text` as HTML: escaped, its line breaks kept as `<br>`.
fn plain_html(text: &str) -> String {
    let mut html = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\n' {
            html.push_str("<br>");
        } else {
            push_escaped(&mut html, c);
        }
    }
    html
}

/// `html` with each `:shortcode:` of `emoticons` written as text replaced by the emoji's image.
/// Only text is changed: tags with their attributes, and the text of `code` and `pre` elements,
/// are kept as they are.
pub(super) fn insert_emoticons(html: &str, emoticons: &[Emoticon]) -> String {
    let mut out = String::with_capacity(html.len());
    let mut code_depth: usize = 0;
    let mut rest = html;
    while !rest.is_empty() {
        if rest.starts_with('<') {
            let end = tag_end(rest);
            let tag = &rest[..end];
            if let Some((closing, name)) = tag_name(tag)
                && (name == "code" || name == "pre")
            {
                code_depth = if closing {
                    code_depth.saturating_sub(1)
                } else {
                    code_depth + 1
                };
            }
            out.push_str(tag);
            rest = &rest[end..];
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = &rest[..end];
            if code_depth == 0 {
                out.push_str(&replace_shortcodes(text, emoticons));
            } else {
                out.push_str(text);
            }
            rest = &rest[end..];
        }
    }
    out
}

/// The length of the tag at the start of `html` (which starts with `<`), up to and including its
/// `>`. A `>` inside a quoted attribute value does not end it. An unclosed tag runs to the end.
fn tag_end(html: &str) -> usize {
    let mut quote: Option<char> = None;
    for (index, c) in html.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return index + 1,
            None => {}
        }
    }
    html.len()
}

/// Whether a tag is closing, and its lowercased name; `None` for a tag without a name
/// (a comment, a doctype).
fn tag_name(tag: &str) -> Option<(bool, String)> {
    let inner = tag.strip_prefix('<')?;
    let (closing, name) = match inner.strip_prefix('/') {
        Some(name) => (true, name),
        None => (false, inner),
    };
    let name: String = name
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (!name.is_empty()).then_some((closing, name))
}

/// `text` (HTML text, not a tag) with each `:shortcode:` of `emoticons` replaced by its image.
fn replace_shortcodes(text: &str, emoticons: &[Emoticon]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(':') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let found = after.find(':').and_then(|end| {
            let name = &after[..end];
            emoticons
                .iter()
                .find(|emoticon| escaped(&emoticon.shortcode) == name)
                .map(|emoticon| (emoticon, end))
        });
        match found {
            Some((emoticon, end)) => {
                out.push_str(&image_tag(emoticon));
                rest = &after[end + 1..];
            }
            None => {
                out.push(':');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The image of a custom emoji in a formatted body (MSC2545), its text alternative the shortcode.
fn image_tag(emoticon: &Emoticon) -> String {
    let name = escaped(&format!(":{}:", emoticon.shortcode));
    format!(
        "<img data-mx-emoticon src=\"{}\" alt=\"{name}\" title=\"{name}\" height=\"32\" />",
        escaped(emoticon.mxc.as_str()),
    )
}

/// `text` with its HTML special characters escaped.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        push_escaped(&mut out, c);
    }
    out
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
    use crate::api::MxcUri;

    /// `super::build` without custom emoji.
    fn build(
        text: &str,
        format: TextFormat,
        kind: TextKind,
    ) -> RoomMessageEventContentWithoutRelation {
        super::build(text, format, kind, &[])
    }

    /// A custom emoji `a` at `mxc://x/y`.
    fn emoticon_a() -> Emoticon {
        Emoticon {
            shortcode: "a".to_owned(),
            mxc: MxcUri::from("mxc://x/y"),
            body: None,
        }
    }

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
    fn markdown_code_block_keeps_its_language() {
        let content = build(
            "```python\ndef hello():\n    return\n```",
            TextFormat::Markdown,
            TextKind::Text,
        );

        let (_, formatted) = parts(&content);
        let html = formatted.expect("a code block has html");
        assert!(html.contains(r#"<code class="language-python">"#), "{html}");
    }

    #[test]
    fn rainbow_emote() {
        let emote = build("hi", TextFormat::Rainbow, TextKind::Emote);
        assert!(matches!(emote.msgtype, MessageType::Emote(_)));
        assert!(parts(&emote).1.is_some());
    }

    /// The user IDs in `m.mentions`, as strings; empty when there is no `m.mentions`.
    fn mentioned(content: &RoomMessageEventContentWithoutRelation) -> Vec<String> {
        content
            .mentions
            .as_ref()
            .map(|mentions| mentions.user_ids.iter().map(ToString::to_string).collect())
            .unwrap_or_default()
    }

    #[test]
    fn markdown_pill_sets_mentions_and_plain_label() {
        let content = build(
            "hi [Al\\[ice\\]](https://matrix.to/#/@alice:example.org) there",
            TextFormat::Markdown,
            TextKind::Text,
        );

        let (body, formatted) = parts(&content);
        assert_eq!(body, "hi Al[ice] there");
        let html = formatted.expect("formatted body");
        assert!(
            html.contains("href=\"https://matrix.to/#/@alice:example.org\""),
            "{html}"
        );
        assert_eq!(mentioned(&content), vec!["@alice:example.org".to_owned()]);
    }

    #[test]
    fn html_pill_sets_mentions() {
        let content = build(
            "<a href=\"https://matrix.to/#/%40carol%3Aexample.org?via=example.org\">Carol</a> \
             and <a href=\"https://matrix.to/#/@carol:example.org\">Carol</a>",
            TextFormat::Html,
            TextKind::Text,
        );

        let (body, formatted) = parts(&content);
        assert_eq!(body, "Carol and Carol");
        assert!(formatted.is_some());
        assert_eq!(mentioned(&content), vec!["@carol:example.org".to_owned()]);
    }

    #[test]
    fn plain_text_has_no_mentions() {
        let content = build(
            "@alice:example.org https://matrix.to/#/@alice:example.org",
            TextFormat::Plain,
            TextKind::Text,
        );

        assert!(content.mentions.is_none());
    }

    #[test]
    fn html_body_keeps_line_breaks() {
        let content = build(
            "line one<br>line <a href=\"https://matrix.to/#/@a:x\">A</a>",
            TextFormat::Html,
            TextKind::Text,
        );
        let (body, _) = parts(&content);
        assert_eq!(body, "line one\nline A");
        let content = build(
            "<p>one</p><p>two<br />three</p>",
            TextFormat::Html,
            TextKind::Text,
        );
        let (body, _) = parts(&content);
        assert_eq!(body, "one\ntwo\nthree");
    }

    #[test]
    fn room_link_is_not_a_mention() {
        let content = build(
            "see [the room](https://matrix.to/#/#room:example.org)",
            TextFormat::Markdown,
            TextKind::Text,
        );

        // The label is the body; a room is not a user, so no mentions at all.
        let (body, _) = parts(&content);
        assert_eq!(body, "see the room");
        assert!(content.mentions.is_none());
    }

    #[test]
    fn send_text_with_emoticon_has_formatted_img() {
        let content = super::build(
            "hi :a: there",
            TextFormat::Plain,
            TextKind::Text,
            &[emoticon_a()],
        );

        let (body, formatted) = parts(&content);
        assert_eq!(body, "hi :a: there");
        let html = formatted.expect("formatted body");
        assert_eq!(
            html,
            "hi <img data-mx-emoticon src=\"mxc://x/y\" alt=\":a:\" title=\":a:\" height=\"32\" /> there"
        );
    }

    #[test]
    fn markdown_with_emoticon_keeps_img() {
        let content = super::build(
            "**hi** :a:",
            TextFormat::Markdown,
            TextKind::Text,
            &[emoticon_a()],
        );

        let (body, formatted) = parts(&content);
        assert_eq!(body, "**hi** :a:");
        let html = formatted.expect("formatted body");
        assert!(html.contains("<strong>hi</strong>"), "{html}");
        assert!(
            html.contains("<img data-mx-emoticon src=\"mxc://x/y\""),
            "{html}"
        );

        // Plain Markdown with a custom emoji still gets its HTML body.
        let content = super::build(
            "hi :a:",
            TextFormat::Markdown,
            TextKind::Text,
            &[emoticon_a()],
        );
        let (_, formatted) = parts(&content);
        let html = formatted.expect("formatted body");
        assert!(html.starts_with("<p>hi <img data-mx-emoticon"), "{html}");
    }

    #[test]
    fn insert_emoticons_replaces_text_only() {
        let html = insert_emoticons(
            "<p title=\":a:\">:a: and <a href=\"x\">:a:</a> :b:</p>",
            &[emoticon_a()],
        );

        assert!(html.starts_with("<p title=\":a:\">"), "{html}");
        assert_eq!(html.matches("<img data-mx-emoticon").count(), 2, "{html}");
        assert!(html.contains("</a> :b:</p>"), "{html}");
    }

    #[test]
    fn insert_emoticons_skips_code_and_attributes() {
        let html = insert_emoticons(
            "<code>:a:</code> <pre>x :a:</pre> <span title=\"a>:a:\">:a:</span>",
            &[emoticon_a()],
        );

        assert!(
            html.starts_with("<code>:a:</code> <pre>x :a:</pre> "),
            "{html}"
        );
        assert_eq!(html.matches("<img data-mx-emoticon").count(), 1, "{html}");
        assert!(html.contains("title=\"a>:a:\""), "{html}");
        assert!(html.ends_with("</span>"), "{html}");
    }
}
