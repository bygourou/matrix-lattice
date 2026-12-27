use super::*;

/// The prefixes a plain-text URL starts with. The scheme part is case-insensitive.
pub(super) const URL_PREFIXES: [&str; 3] = ["https://", "http://", "www."];

/// Punctuation a plain-text URL does not end with: it closes the sentence.
pub(super) const URL_TRAILING_PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"'];

/// Splits `text` into its runs: a URL is a run with its href (`www.` gets `https://`), and the
/// text between the URLs is a run without one. Empty text gives one empty run.
pub(super) fn split_links(text: &str) -> Vec<(&str, Option<String>)> {
    let mut runs = Vec::new();
    let mut plain = 0;
    for (start, _) in text.char_indices() {
        if start < plain || !is_word_start(text, start) {
            continue;
        }
        let Some((url, href)) = url_at(&text[start..]) else {
            continue;
        };
        if start > plain {
            runs.push((&text[plain..start], None));
        }
        runs.push((url, Some(href)));
        plain = start + url.len();
    }
    runs.push((&text[plain..], None));
    runs
}

/// Whether `text` may hold a plain-text URL: one byte scan, without the word-by-word parse. Most
/// bodies hold none, and the timeline asks for the links of every row on each diff.
pub fn may_hold_url(text: &str) -> bool {
    text.as_bytes()
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"www.") || window.eq_ignore_ascii_case(b"http"))
}

/// The hrefs of the URLs in `text`, in order, as [`split_links`] finds them (`www.` gets
/// `https://`). The link previews use it, so a body and its previews agree on what a link is.
pub fn find_urls(text: &str) -> Vec<String> {
    // Most bodies hold no link: one byte scan tells so, without the word-by-word parse. The
    // timeline asks for the links of every row on each diff.
    let has_prefix = text
        .as_bytes()
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"www.") || window.eq_ignore_ascii_case(b"http"));
    if !has_prefix {
        return Vec::new();
    }
    split_links(text)
        .into_iter()
        .filter_map(|(_, href)| href)
        .collect()
}

/// Whether `start` is the start of a word: the text begins there, or the char before it is not
/// a letter or a digit (in any script).
pub(super) fn is_word_start(text: &str, start: usize) -> bool {
    text[..start]
        .chars()
        .next_back()
        .is_none_or(|ch| !ch.is_alphanumeric())
}

/// The URL that `rest` starts with, as its text and its href. `None` when `rest` does not start
/// with a URL prefix, or when the URL has nothing after its prefix, or when its href is not safe.
pub(super) fn url_at(rest: &str) -> Option<(&str, String)> {
    let prefix: &str = URL_PREFIXES.into_iter().find(|prefix| {
        rest.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })?;
    let end = rest
        .find(|ch: char| ch.is_whitespace() || ch == '<')
        .unwrap_or(rest.len());
    let url = trim_url(&rest[..end], prefix.len())?;
    let href = if prefix == "www." {
        format!("https://{url}")
    } else {
        url.to_owned()
    };
    safe_href(&href).map(|href| (url, href))
}

/// `candidate` without the punctuation it ends with, and without a closing `)` or `]` that has
/// no opener in it. `None` when nothing but the `prefix_len` bytes of the prefix are left.
/// One pass from the end: the brackets are counted once, and each unmatched closer taken off
/// lowers its count.
pub(super) fn trim_url(candidate: &str, prefix_len: usize) -> Option<&str> {
    let mut parens = (
        candidate.matches('(').count(),
        candidate.matches(')').count(),
    );
    let mut brackets = (
        candidate.matches('[').count(),
        candidate.matches(']').count(),
    );
    let mut url = candidate;
    while let Some(ch) = url.chars().next_back() {
        match ch {
            ')' if parens.1 > parens.0 => parens.1 -= 1,
            ']' if brackets.1 > brackets.0 => brackets.1 -= 1,
            _ if is_trailing_url_char(ch) => {}
            _ => break,
        }
        url = &url[..url.len() - ch.len_utf8()];
    }
    (url.len() > prefix_len).then_some(url)
}

/// Whether a plain-text URL does not end with `ch`: the ASCII punctuation of
/// [`URL_TRAILING_PUNCTUATION`], a non-ASCII symbol such as an emoji, or a `>` that closes an
/// `<url>` wrapper (a URL never holds a `<`, so a `>` at its end has no opener).
pub(super) fn is_trailing_url_char(ch: char) -> bool {
    URL_TRAILING_PUNCTUATION.contains(&ch) || ch == '>' || (!ch.is_ascii() && !ch.is_alphanumeric())
}

/// The kind and target id of a matrix.to link to a user, a room or an event:
/// `https://matrix.to/#/<id>[/<event>][?via=...]`. `None` for any other link.
pub(in crate::widgets::rich_text) fn matrix_to_target(href: &str) -> Option<(PillKind, String)> {
    let rest = href.strip_prefix("https://matrix.to/#/")?;
    let path = rest.split('?').next()?;
    // The path is split on its raw `/`, then each part is decoded: an escaped `%2F` inside a
    // part stays inside it, and cannot make a new part (an event) out of the id.
    let mut parts = path.split('/');
    let id = percent_decode(parts.next()?)?;
    // A second part must decode, and it is the event when it starts with `$`.
    let event = match parts.next() {
        None => false,
        Some(part) => percent_decode(part)?.starts_with('$'),
    };
    let body = id.get(1..)?;
    if body.is_empty() || id.contains('/') {
        return None;
    }
    // A user and an alias are `sigil localpart:server`; a room id may lack the server part
    // (the opaque ids of room version 12).
    let server_parts = body
        .split_once(':')
        .is_some_and(|(local, server)| !local.is_empty() && !server.is_empty());
    let has_server = body.contains(':');
    let kind = match id.chars().next()? {
        '@' if !event && server_parts => PillKind::User,
        '#' if server_parts && event => PillKind::Event,
        '#' if server_parts => PillKind::Room,
        '!' if (!has_server || server_parts) && event => PillKind::Event,
        '!' if !has_server || server_parts => PillKind::Room,
        _ => return None,
    };
    Some((kind, id))
}

/// `text` with its `%XX` escapes decoded. `None` for an escape that is not two hex digits
/// (`%`, `%+1`, `%é`), or for bytes that are not UTF-8.
pub(super) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let digits = bytes.get(index + 1..index + 3)?;
            if !digits.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let hex = std::str::from_utf8(digits).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Splits `text` at each `@room` that is a word of its own: `(run, true)` for a mention, and
/// `(run, false)` for the text around it. An `@room` inside a word is text (`x@room`, `@roomie`,
/// `@room_1`, `@room:server`).
pub(super) fn room_mentions(text: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices(ROOM_MENTION) {
        let end = at + ROOM_MENTION.len();
        if !is_room_mention_at(text, at) {
            continue;
        }
        if at > start {
            out.push((&text[start..at], false));
        }
        out.push((&text[at..end], true));
        start = end;
    }
    if start < text.len() {
        out.push((&text[start..], false));
    }
    out
}

/// Whether `text` holds an `@room` of its own (see [`room_mentions`]). The timeline asks this of
/// every flagged row on each diff, so it scans without building the split.
pub fn has_room_mention(text: &str) -> bool {
    text.match_indices(ROOM_MENTION)
        .any(|(at, _)| is_room_mention_at(text, at))
}

/// The `@room` a message mentions the room with.
const ROOM_MENTION: &str = "@room";

/// Whether the `@room` at `at` in `text` is a word of its own: the char before it and the char
/// after it join no word. So `@room!` and `(@room)` count, while `x@room`, `@roomie` and
/// `@room:server` do not.
fn is_room_mention_at(text: &str, at: usize) -> bool {
    let word = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | ':' | '@' | '/' | '-');
    let before = text[..at].chars().next_back();
    let after = text[at + ROOM_MENTION.len()..].chars().next();
    !before.is_some_and(word) && !after.is_some_and(word)
}
