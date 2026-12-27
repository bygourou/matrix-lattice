/// A Matrix link the app understands. An alias is resolved through a room preview first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DeepLink {
    /// A room ID, `!id:server` or `!id`. An event in the link is dropped: the room opens, not the event.
    Room(String),
    /// A room alias, `#alias:server`, with the servers of the link (`via`).
    Alias(String, Vec<String>),
    /// A user ID, `@user:server`.
    User(String),
}

/// Parses a `https://matrix.to/#/…` permalink or a `matrix:` URI (MSC2312, where the sigil is
/// left out: `matrix:roomid/abc:server`). The `via=` servers of the query string are kept for an
/// alias; a room ID takes none, and event IDs are ignored. `None` for anything else.
pub(super) fn parse_deep_link(link: &str) -> Option<DeepLink> {
    let link = link.trim();
    let via = query_via(link);
    if let Some(rest) = link.strip_prefix("https://matrix.to/#/") {
        let target = percent_decode(rest.split(['?', '/']).next()?)?;
        return classify_id(&target, via);
    }
    let rest = link.strip_prefix("matrix:")?;
    let mut parts = rest.split(['?', '/']);
    let sigil = match parts.next()? {
        "roomid" => '!',
        "r" => '#',
        "u" => '@',
        _ => return None,
    };
    let id = percent_decode(parts.next()?)?;
    if id.starts_with(['!', '#', '@']) {
        return None;
    }
    classify_id(&format!("{sigil}{id}"), via)
}

/// The servers named by the `via=` parameters of the query string of `link`, decoded and in
/// order. A bad or empty value is dropped.
pub(super) fn query_via(link: &str) -> Vec<String> {
    let Some((_, query)) = link.split_once('?') else {
        return Vec::new();
    };
    query
        .split('&')
        .filter_map(|pair| pair.strip_prefix("via="))
        .filter_map(percent_decode)
        .filter(|server| !server.is_empty())
        .collect()
}

/// The kind of a Matrix identifier, from its sigil. A user and an alias need a local part and a
/// server name; a room ID may have no server part (the opaque IDs of room version 12). No ID holds
/// whitespace, and an opaque one no `/` (an alias may).
pub(super) fn classify_id(id: &str, via: Vec<String>) -> Option<DeepLink> {
    let mut chars = id.chars();
    let sigil = chars.next()?;
    let rest = chars.as_str();
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return None;
    }
    let server_parts = |rest: &str| {
        rest.split_once(':')
            .is_some_and(|(local, server)| !local.is_empty() && !server.is_empty())
    };
    match sigil {
        '!' if !rest.contains([':', '/']) || server_parts(rest) => {
            Some(DeepLink::Room(id.to_owned()))
        }
        '#' if server_parts(rest) => Some(DeepLink::Alias(id.to_owned(), via)),
        '@' if server_parts(rest) => Some(DeepLink::User(id.to_owned())),
        _ => None,
    }
}

/// Decodes the `%XX` escapes of a link part (matrix.to encodes `!` and `:`). `None` for a bad
/// escape or for bytes that are not UTF-8.
pub(super) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}
