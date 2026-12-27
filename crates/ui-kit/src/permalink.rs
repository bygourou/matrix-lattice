//! Matrix permalinks of rooms (`https://matrix.to/#/...`): the link a room is shared with, and the
//! servers it is joined through (`via`). Plain functions: no UI, no core.
//!
//! The link names the room by its canonical alias when it has one (an alias says where the room
//! is, so no `via`), else by its room ID with up to [`MAX_VIA`] servers. The servers come from the
//! room ID first, then from the own user, then from the members of the room, the most common first
//! (see [`via_servers`]).

use std::collections::HashMap;
use std::fmt::Write;

use core_api::rooms::{Member, MemberState};
use core_api::{EventId, RoomId, UserId};

/// The most servers a link names in `via`.
pub const MAX_VIA: usize = 3;

/// The base of every matrix.to link.
const BASE: &str = "https://matrix.to/#/";

/// The link of a room: its canonical alias when `canonical` has one (no `via`), else its room ID
/// with `via` (at most [`MAX_VIA`] servers). Like Element, the room ID or alias is written as it
/// is; only the `via` values are percent-encoded.
pub fn room_link(room: &RoomId, canonical: Option<&str>, via: &[String]) -> String {
    match canonical.filter(|alias| !alias.is_empty()) {
        Some(alias) => format!("{BASE}{alias}"),
        None => {
            let mut link = format!("{BASE}{}", room.as_str());
            for (index, server) in via.iter().take(MAX_VIA).enumerate() {
                link.push(if index == 0 { '?' } else { '&' });
                link.push_str("via=");
                link.push_str(&encode_via(server));
            }
            link
        }
    }
}

/// The `matrix.to` link of an event of a room, like Element: the room ID and the event ID are
/// written as they are.
pub fn event_link(room: &RoomId, event: &EventId) -> String {
    format!("{BASE}{}/{}", room.as_str(), event.as_str())
}

/// The servers a link to `room` names in `via`, at most [`MAX_VIA`]: the server of the room ID,
/// then the server of `own_user`, then the servers of the joined `members`, the most members
/// first (ties by name). Each server is named once.
pub fn via_servers(room: &RoomId, members: &[Member], own_user: Option<&UserId>) -> Vec<String> {
    let mut servers: Vec<String> = Vec::new();
    let mut push = |server: Option<&str>| {
        let Some(server) = server.filter(|server| !server.is_empty()) else {
            return;
        };
        if !servers.iter().any(|known| known == server) {
            servers.push(server.to_owned());
        }
    };
    push(server_name(room.as_str()));
    push(own_user.and_then(|user| server_name(user.as_str())));

    let mut population: HashMap<&str, usize> = HashMap::new();
    for member in members.iter().filter(|m| m.state == MemberState::Joined) {
        if let Some(server) = server_name(member.id.as_str()) {
            *population.entry(server).or_default() += 1;
        }
    }
    let mut ranked: Vec<(&str, usize)> = population.into_iter().collect();
    ranked.sort_by(|(name_a, count_a), (name_b, count_b)| {
        count_b.cmp(count_a).then_with(|| name_a.cmp(name_b))
    });
    for (server, _) in ranked {
        push(Some(server));
    }

    servers.truncate(MAX_VIA);
    servers
}

/// The server part of an identifier such as `!room:server` or `@user:server`.
fn server_name(id: &str) -> Option<&str> {
    id.split_once(':').map(|(_, server)| server)
}

/// Percent-encodes a `via` server for a query value, like `encodeURIComponent`: only the
/// unreserved characters stay.
fn encode_via(server: &str) -> String {
    let mut encoded = String::with_capacity(server.len());
    for byte in server.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, state: MemberState) -> Member {
        Member {
            id: UserId::from(id),
            display_name: None,
            avatar: None,
            power_level: 0,
            state,
        }
    }

    fn joined(id: &str) -> Member {
        member(id, MemberState::Joined)
    }

    #[test]
    fn alias_link_names_the_alias_without_via() {
        let room = RoomId::from("!design:lattice.test");
        let via = vec!["other.test".to_owned()];
        assert_eq!(
            room_link(&room, Some("#design:lattice.test"), &via),
            "https://matrix.to/#/#design:lattice.test"
        );
    }

    #[test]
    fn empty_alias_is_no_alias() {
        let room = RoomId::from("!design:lattice.test");
        assert_eq!(
            room_link(&room, Some(""), &["lattice.test".to_owned()]),
            "https://matrix.to/#/!design:lattice.test?via=lattice.test"
        );
    }

    #[test]
    fn room_id_link_names_the_via_servers_in_order() {
        let room = RoomId::from("!design:lattice.test");
        let via = vec!["lattice.test".to_owned(), "other.test".to_owned()];
        assert_eq!(
            room_link(&room, None, &via),
            "https://matrix.to/#/!design:lattice.test?via=lattice.test&via=other.test"
        );
    }

    #[test]
    fn room_id_link_without_servers_has_no_query() {
        let room = RoomId::from("!design:lattice.test");
        assert_eq!(
            room_link(&room, None, &[]),
            "https://matrix.to/#/!design:lattice.test"
        );
    }

    #[test]
    fn link_names_at_most_three_via_servers() {
        let room = RoomId::from("!design:lattice.test");
        let via: Vec<String> = ["a.test", "b.test", "c.test", "d.test"]
            .map(str::to_owned)
            .to_vec();
        let link = room_link(&room, None, &via);
        assert_eq!(link.matches("via=").count(), MAX_VIA);
        assert!(!link.contains("d.test"), "{link}");
    }

    #[test]
    fn ids_are_written_as_they_are() {
        assert_eq!(
            room_link(&RoomId::from("!design:lattice.test"), None, &[]),
            "https://matrix.to/#/!design:lattice.test"
        );
        assert_eq!(
            room_link(&RoomId::from("!x:y"), Some("#a-b:y"), &[]),
            "https://matrix.to/#/#a-b:y"
        );
    }

    #[test]
    fn via_servers_are_percent_encoded() {
        let room = RoomId::from("!design:lattice.test");
        assert_eq!(
            room_link(&room, None, &["ex ample:8448".to_owned()]),
            "https://matrix.to/#/!design:lattice.test?via=ex%20ample%3A8448"
        );
    }

    #[test]
    fn opaque_room_id_without_a_server_has_a_link() {
        let room = RoomId::from("!S9HXabc123");
        assert_eq!(
            room_link(&room, None, &["example.org".to_owned()]),
            "https://matrix.to/#/!S9HXabc123?via=example.org"
        );
        assert_eq!(
            event_link(&room, &EventId::from("$event")),
            "https://matrix.to/#/!S9HXabc123/$event"
        );
    }

    #[test]
    fn event_link_names_the_room_and_the_event() {
        assert_eq!(
            event_link(
                &RoomId::from("!room:example.org"),
                &EventId::from("$event:example.org")
            ),
            "https://matrix.to/#/!room:example.org/$event:example.org"
        );
    }

    #[test]
    fn via_starts_with_the_room_id_server_then_the_own_user() {
        let room = RoomId::from("!design:lattice.test");
        let own = UserId::from("@em:home.test");
        assert_eq!(
            via_servers(&room, &[], Some(&own)),
            vec!["lattice.test".to_owned(), "home.test".to_owned()]
        );
    }

    #[test]
    fn via_ranks_members_by_population_and_skips_the_others() {
        let room = RoomId::from("!design:lattice.test");
        let members = vec![
            joined("@a:small.test"),
            joined("@b:big.test"),
            joined("@c:big.test"),
            joined("@d:big.test"),
            joined("@e:mid.test"),
            joined("@f:mid.test"),
            member("@g:left.test", MemberState::Invited),
            member("@h:left.test", MemberState::Invited),
            member("@i:left.test", MemberState::Invited),
        ];
        assert_eq!(
            via_servers(&room, &members, None),
            vec![
                "lattice.test".to_owned(),
                "big.test".to_owned(),
                "mid.test".to_owned(),
            ]
        );
    }

    #[test]
    fn via_names_each_server_once() {
        let room = RoomId::from("!design:lattice.test");
        let own = UserId::from("@em:lattice.test");
        let members = vec![joined("@a:lattice.test"), joined("@b:other.test")];
        assert_eq!(
            via_servers(&room, &members, Some(&own)),
            vec!["lattice.test".to_owned(), "other.test".to_owned()]
        );
    }
}
