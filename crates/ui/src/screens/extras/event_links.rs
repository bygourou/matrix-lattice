//! Links to an event of a room (W10.11): the `matrix.to` and `matrix:` permalinks that a
//! message quotes under its body (see `room::tiles::quote_card`). The room, user and alias
//! links keep their own handling, so only the event links are read here.

use lattice_core::api::EventId;

/// A link to an event: the room as the link names it (an id or an alias), and the event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventLink {
    /// The room id (`!opaque:server`) or alias (`#alias:server`), with its sigil.
    pub room: String,
    /// The event id, with its `$`.
    pub event: EventId,
}

/// The event `url` links to: `https://matrix.to/#/<room>/<event>?via=...`, or
/// `matrix:roomid/<room>/e/<event>` and `matrix:r/<alias>/e/<event>`. `None` for any other link
/// (a room, a user, a malformed or non-matrix link).
pub fn parse(url: &str) -> Option<EventLink> {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix("https://matrix.to/#/") {
        let path = rest.split('?').next()?;
        // The parts are split on the raw `/`, then decoded: an escaped `%2F` stays in its part.
        // The `#` of an alias is part of the room; a `#` after the event starts a fragment.
        let mut parts = path.split('/');
        let room = percent_decode(parts.next()?)?;
        let event = percent_decode(parts.next()?.split('#').next()?)?;
        if parts.next().is_some() {
            return None;
        }
        return link(room, event);
    }
    let rest = url.strip_prefix("matrix:")?;
    let path = rest.split(['?', '#']).next()?;
    let mut parts = path.split('/');
    let sigil = match parts.next()? {
        "roomid" => '!',
        "r" => '#',
        _ => return None,
    };
    // The URI form has no sigil on the room id or alias, and may leave the `$` off the event.
    let id = percent_decode(parts.next()?)?;
    if id.starts_with(['!', '#', '@']) {
        return None;
    }
    let room = format!("{sigil}{id}");
    if parts.next()? != "e" {
        return None;
    }
    let event = percent_decode(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    let event = if event.starts_with('$') {
        event
    } else {
        format!("${event}")
    };
    link(room, event)
}

/// The link of a room and an event, when both are well formed: a room sigil, an event sigil, and
/// no `/` of their own. An alias (`#`) needs its server after the local part (`:`). A room id
/// (`!`) may lack the `:`: room versions 12 and later have opaque ids without a server. Both
/// `matrix.to` and `matrix:` links go through here, so a link without a room is refused by both.
fn link(room: String, event: String) -> Option<EventLink> {
    let room_ok = !room.contains('/')
        && match room.chars().next() {
            Some('!') => room.len() > 1,
            Some('#') => room.len() > 1 && room.contains(':'),
            _ => false,
        };
    let event_ok = event.starts_with('$') && event.len() > 1 && !event.contains('/');
    (room_ok && event_ok).then(|| EventLink {
        room,
        event: EventId::from(event),
    })
}

/// `text` with its `%XX` escapes decoded. `None` for an escape that is not two hex digits, or
/// for bytes that are not UTF-8.
fn percent_decode(text: &str) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn link(room: &str, event: &str) -> Option<EventLink> {
        Some(EventLink {
            room: room.to_owned(),
            event: EventId::from(event),
        })
    }

    #[test]
    fn matrix_to_with_room_id_and_event() {
        assert_eq!(
            parse("https://matrix.to/#/!abc:example.org/$ev:example.org"),
            link("!abc:example.org", "$ev:example.org")
        );
    }

    #[test]
    fn matrix_to_with_alias_and_via() {
        assert_eq!(
            parse("https://matrix.to/#/#general:example.org/$ev?via=a.org&via=b.org"),
            link("#general:example.org", "$ev")
        );
    }

    #[test]
    fn matrix_to_percent_decodes_the_parts() {
        assert_eq!(
            parse("https://matrix.to/#/%21abc%3Aexample.org/%24ev%3Aexample.org"),
            link("!abc:example.org", "$ev:example.org")
        );
    }

    #[test]
    fn escaped_slash_stays_inside_its_part() {
        assert_eq!(
            parse("https://matrix.to/#/!abc%2Fx:example.org/$ev"),
            None,
            "a room id has no `/` of its own"
        );
    }

    #[test]
    fn matrix_uri_with_room_id() {
        assert_eq!(
            parse("matrix:roomid/abc:example.org/e/ev:example.org?via=a.org"),
            link("!abc:example.org", "$ev:example.org")
        );
    }

    #[test]
    fn matrix_uri_with_alias_and_bare_event_id() {
        assert_eq!(
            parse("matrix:r/general:example.org/e/ev"),
            link("#general:example.org", "$ev")
        );
    }

    #[test]
    fn matrix_uri_event_keeps_its_sigil() {
        assert_eq!(
            parse("matrix:roomid/abc:example.org/e/%24ev"),
            link("!abc:example.org", "$ev")
        );
    }

    #[test]
    fn rooms_users_and_text_are_not_event_links() {
        for url in [
            "https://matrix.to/#/!abc:example.org",
            "https://matrix.to/#/#general:example.org?via=a.org",
            "https://matrix.to/#/@alice:example.org",
            "matrix:roomid/abc:example.org",
            "matrix:u/alice:example.org",
            "https://example.org/$ev",
            "hello",
            "",
        ] {
            assert_eq!(parse(url), None, "{url}");
        }
    }

    #[test]
    fn malformed_event_links_are_refused() {
        for url in [
            "https://matrix.to/#/!abc:example.org/ev:example.org",
            "https://matrix.to/#/!abc:example.org/$ev/extra",
            "https://matrix.to/#/!abc%:example.org/$ev",
            "https://matrix.to/#/@alice:example.org/$ev",
            "matrix:roomid/abc:example.org/x/ev",
            "matrix:roomid/abc:example.org/e/ev/extra",
            "matrix:roomid/!abc:example.org/e/ev",
        ] {
            assert_eq!(parse(url), None, "{url}");
        }
    }

    #[test]
    fn fragment_is_not_part_of_the_event_id() {
        assert_eq!(
            parse("https://matrix.to/#/!abc:example.org/$ev#frag"),
            link("!abc:example.org", "$ev")
        );
        assert_eq!(
            parse("matrix:roomid/abc:example.org/e/ev#frag"),
            link("!abc:example.org", "$ev")
        );
    }

    #[test]
    fn room_version_12_room_id_without_server_is_accepted() {
        assert_eq!(
            parse("https://matrix.to/#/!opaqueid/$ev"),
            link("!opaqueid", "$ev")
        );
        assert_eq!(
            parse("matrix:roomid/opaqueid/e/ev"),
            link("!opaqueid", "$ev")
        );
        assert_eq!(
            parse("https://matrix.to/#/#general/$ev"),
            None,
            "an alias needs a server"
        );
    }

    #[test]
    fn event_link_without_a_room_is_refused_by_both_forms() {
        for url in [
            "https://matrix.to/#/$ev:example.org",
            "matrix:e/ev",
            "matrix:roomid/e/ev",
        ] {
            assert_eq!(parse(url), None, "{url}");
        }
    }

    #[test]
    fn surrounding_space_is_ignored() {
        assert_eq!(
            parse("  https://matrix.to/#/!abc:example.org/$ev  "),
            link("!abc:example.org", "$ev")
        );
    }
}
