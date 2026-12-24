//! The completions the composer's autocomplete shows (W6 6.5b): the joined members of the open
//! room for `@`, the joined rooms for `#`, and the commands for `/`. Emoji need no answer: the
//! widget answers them itself.

use core_api::extras::{CustomCommand, is_builtin_command};
use core_api::rooms::{Member, MemberState, Membership, RoomSummary};

use crate::t;
use crate::widgets::autocomplete::{Item, Leading, MAX_ROWS};

/// The commands offered after `/`, without the slash, in element-web's order.
pub(crate) const COMMANDS: [&str; 35] = [
    "me",
    "shrug",
    "tableflip",
    "unflip",
    "lenny",
    "plain",
    "html",
    "rainbow",
    "rainbowme",
    "confetti",
    "fireworks",
    "rainfall",
    "snowfall",
    "spaceinvaders",
    "hearts",
    "spoiler",
    "join",
    "part",
    "invite",
    "kick",
    "ban",
    "unban",
    "op",
    "deop",
    "nick",
    "topic",
    "roomname",
    "ignore",
    "unignore",
    "help",
    "devtools",
    "myroomnick",
    "roomavatar",
    "converttodm",
    "converttoroom",
];

/// The mention value of the `@room` row. A user ID always starts with `@`, so no member has it: the
/// popup tells the row apart by it and inserts the at-room pill.
pub(crate) const AT_ROOM: &str = "room";

/// The `@room` row, when `needle` (lowercase) is empty or the start of "room". It is always
/// offered: `Permissions` does not carry the `notifications.room` level, so the composer cannot tell
/// whether the user may notify the room. The server refuses the send when they may not.
fn at_room_row(needle: &str) -> Option<Item> {
    "room".starts_with(needle).then(|| {
        Item::new("@room", "@room")
            .with_detail(t!("w11-autocomplete-at-room"))
            .with_mention(AT_ROOM)
    })
}

/// The joined members whose display name or ID contains `query` (any case), names starting with
/// the query first, after the `@room` row when it applies. At most [`MAX_ROWS`] rows.
pub fn users(query: &str, members: &[Member]) -> Vec<Item> {
    let needle = query.to_lowercase();
    let mut hits: Vec<(bool, Item)> = members
        .iter()
        .filter(|member| matches!(member.state, MemberState::Joined))
        .filter_map(|member| {
            let id = member.id.as_str().to_lowercase();
            let name = member
                .display_name
                .as_deref()
                .unwrap_or_default()
                .to_lowercase();
            let prefix = id.starts_with(&needle) || name.starts_with(&needle);
            let contains = prefix || id.contains(&needle) || name.contains(&needle);
            contains.then(|| (prefix, user_item(member)))
        })
        .collect();
    // A stable sort keeps the member order inside each group.
    hits.sort_by_key(|(prefix, _)| !prefix);
    let mut items: Vec<Item> = at_room_row(&needle).into_iter().collect();
    let room_rows = items.len();
    items.extend(
        hits.into_iter()
            .map(|(_, item)| item)
            .take(MAX_ROWS - room_rows),
    );
    items
}

/// The row of a member: the display name (or the ID when there is none) is inserted and shown,
/// as a mention of the member.
fn user_item(member: &Member) -> Item {
    let id = member.id.as_str();
    let name = member.display_name.clone().filter(|name| !name.is_empty());
    let label = name.clone().unwrap_or_else(|| id.to_owned());
    let detail = if label == id {
        String::new()
    } else {
        id.to_owned()
    };
    Item::new(label.as_str(), label.as_str())
        .with_detail(detail)
        .with_mention(id)
        .with_leading(Leading::Avatar {
            id: id.to_owned(),
            name,
            mxc: member.avatar.clone(),
        })
}

/// The joined rooms whose name contains `query` (any case), names starting with the query first.
/// At most [`MAX_ROWS`] rows. A row inserts the room ID: a room has no alias in the contract yet.
pub fn rooms(query: &str, rooms: &[RoomSummary]) -> Vec<Item> {
    let needle = query.to_lowercase();
    let mut hits: Vec<(bool, Item)> = rooms
        .iter()
        .filter(|room| room.membership == Membership::Joined)
        .filter_map(|room| {
            let name = room.name.to_lowercase();
            let contains = name.contains(&needle);
            contains.then(|| (name.starts_with(&needle), room_item(room)))
        })
        .collect();
    hits.sort_by_key(|(prefix, _)| !prefix);
    hits.into_iter()
        .map(|(_, item)| item)
        .take(MAX_ROWS)
        .collect()
}

/// The row of a room: its ID is inserted, its name is the label. No detail: the ID is not shown,
/// and the contract has no canonical alias to show in its place.
fn room_item(room: &RoomSummary) -> Item {
    let id = room.id.as_str();
    // The name is inserted as a pill that links the room ID, as a user row links the user.
    Item::new(room.name.as_str(), room.name.as_str())
        .with_mention(id)
        .with_leading(Leading::Avatar {
            id: id.to_owned(),
            name: Some(room.name.clone()),
            mxc: room.avatar.clone(),
        })
}

/// The commands `/` offers that start with `query`, in element-web's order, each with its
/// description.
#[cfg(test)]
pub fn commands(query: &str) -> Vec<Item> {
    commands_with(query, &[])
}

/// The commands `/` offers that start with `query`: built-in ones in element-web's order, then
/// the account's custom commands (with a `custom` tag). A built-in command wins on a name clash.
pub fn commands_with(query: &str, custom: &[CustomCommand]) -> Vec<Item> {
    let needle = query.to_lowercase();
    let mut items: Vec<Item> = COMMANDS
        .iter()
        .filter(|name| name.starts_with(&needle))
        .map(|name| Item::new(format!("/{name}"), *name).with_detail(description(name)))
        .collect();
    let tag = t!("w11-custom-commands-tag");
    for command in custom {
        if is_builtin_command(&command.name) || !command.name.starts_with(&needle) {
            continue;
        }
        items.push(
            Item::new(format!("/{}", command.name), command.name.as_str()).with_detail(tag.clone()),
        );
    }
    items
}

/// The description of the command `name`, translated.
pub(crate) fn description(name: &str) -> String {
    match name {
        "me" => t!("w6-composer-cmd-me"),
        "shrug" => t!("w11-slash-shrug"),
        "tableflip" => t!("w11-slash-tableflip"),
        "unflip" => t!("w11-slash-unflip"),
        "lenny" => t!("w11-slash-lenny"),
        "plain" => t!("w11-slash-plain"),
        "html" => t!("w11-slash-html"),
        "rainbow" => t!("w11-slash-rainbow"),
        "rainbowme" => t!("w11-slash-rainbowme"),
        "confetti" => t!("w11-slash-confetti"),
        "fireworks" => t!("w11-slash-fireworks"),
        "rainfall" => t!("w11-slash-rainfall"),
        "snowfall" => t!("w11-slash-snowfall"),
        "spaceinvaders" => t!("w11-slash-spaceinvaders"),
        "hearts" => t!("w11-slash-hearts"),
        "spoiler" => t!("w11-slash-spoiler"),
        "join" => t!("w11-slash-join"),
        "part" => t!("w11-slash-part"),
        "invite" => t!("w11-slash-invite"),
        "kick" => t!("w11-slash-kick"),
        "ban" => t!("w11-slash-ban"),
        "unban" => t!("w11-slash-unban"),
        "op" => t!("w11-slash-op"),
        "deop" => t!("w11-slash-deop"),
        "nick" => t!("w11-slash-nick"),
        "topic" => t!("w11-slash-topic"),
        "roomname" => t!("w11-slash-roomname"),
        "ignore" => t!("w11-slash-ignore"),
        "help" => t!("w11-slash-help"),
        "devtools" => t!("w11-slash-devtools"),
        "myroomnick" => t!("w11-slash-myroomnick"),
        "roomavatar" => t!("w11-slash-roomavatar"),
        "converttodm" => t!("w11-slash-converttodm"),
        "converttoroom" => t!("w11-slash-converttoroom"),
        _ => t!("w11-slash-unignore"),
    }
}

#[cfg(test)]
mod tests {
    use core_api::RoomId;
    use core_api::UserId;
    use core_api::rooms::MemberState;

    use super::*;
    use crate::widgets::effects::Kind;

    fn member(id: &str, name: Option<&str>, state: MemberState) -> Member {
        Member {
            id: UserId::from(id),
            display_name: name.map(str::to_owned),
            avatar: None,
            power_level: 0,
            state,
        }
    }

    fn room(id: &str, name: &str, membership: Membership) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: name.to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            is_dm: false,
            is_encrypted: false,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            member_count: 2,
            membership,
            topic: None,
        }
    }

    #[test]
    fn users_matches_display_name_and_id() {
        let members = [
            member("@alice:example.org", Some("Alice"), MemberState::Joined),
            member("@bob:example.org", Some("Robert"), MemberState::Joined),
            member("@alfred:example.org", None, MemberState::Joined),
            member("@carol:example.org", Some("Carol"), MemberState::Invited),
        ];
        let by_name: Vec<String> = users("ali", &members)
            .into_iter()
            .map(|item| item.text)
            .collect();
        assert_eq!(by_name, ["Alice"]);

        let by_id: Vec<String> = users("alf", &members)
            .into_iter()
            .map(|item| item.text)
            .collect();
        assert_eq!(by_id, ["@alfred:example.org"]);

        // Invited members are not offered.
        assert!(users("carol", &members).is_empty());

        // The name is the label and the ID the detail, unless they are the same.
        let items = users("bob", &members);
        assert_eq!(items[0].label, "Robert");
        assert_eq!(items[0].detail, "@bob:example.org");
        let items = users("alf", &members);
        assert_eq!(items[0].label, "@alfred:example.org");
        assert!(items[0].detail.is_empty());
    }

    #[test]
    fn users_insert_the_name_and_mention_the_id() {
        let members = [member(
            "@alice:example.org",
            Some("Alice"),
            MemberState::Joined,
        )];
        let items = users("ali", &members);
        assert_eq!(items[0].text, "Alice");
        assert_eq!(items[0].mention.as_deref(), Some("@alice:example.org"));
    }

    #[test]
    fn users_caps_at_max_rows() {
        let members: Vec<Member> = (0..20)
            .map(|i| member(&format!("@user{i}:example.org"), None, MemberState::Joined))
            .collect();
        assert_eq!(users("user", &members).len(), MAX_ROWS);
        assert_eq!(users("", &members).len(), MAX_ROWS);
    }

    #[test]
    fn rooms_matches_name() {
        let rooms = [
            room("!general:example.org", "General", Membership::Joined),
            room("!random:example.org", "Random", Membership::Joined),
            room("!gen-old:example.org", "Old general", Membership::Left),
        ];
        let items = rooms_items("gen", &rooms);
        assert_eq!(items.len(), 1, "a left room is not offered");
        assert_eq!(items[0].label, "General");
        assert_eq!(items[0].text, "General", "the name is inserted, as a pill");
        assert_eq!(
            items[0].mention.as_deref(),
            Some("!general:example.org"),
            "the pill links the room ID"
        );
        assert!(
            items[0].detail.is_empty(),
            "the ID is not shown: {:?}",
            items[0].detail
        );
        assert!(rooms_items("zzz", &rooms).is_empty());
    }

    fn rooms_items(query: &str, rooms: &[RoomSummary]) -> Vec<Item> {
        super::rooms(query, rooms)
    }

    #[test]
    fn commands_offers_me() {
        let items = commands("");
        assert_eq!(items.len(), COMMANDS.len());
        assert_eq!(items[0].text, "/me");
        assert_eq!(items[0].label, "me");
        assert_eq!(commands("m").len(), 2, "/me and /myroomnick");
        assert_eq!(commands("me").len(), 1);
        assert!(commands("mex").is_empty());
        assert!(commands("zzz").is_empty());
    }

    #[test]
    fn commands_lists_all_matches() {
        // The empty query lists every command, none is cut off.
        assert_eq!(commands("").len(), 35);
        let texts = |query: &str| -> Vec<String> {
            commands(query).into_iter().map(|item| item.text).collect()
        };
        assert_eq!(texts("room"), ["/roomname", "/roomavatar"]);
        assert_eq!(texts("converttodm"), ["/converttodm"]);
    }

    #[test]
    fn commands_offers_the_effects() {
        // Every chat effect is offered, with its own description, as the other commands are.
        let items = commands("");
        for kind in Kind::ALL {
            let text = format!("/{}", kind.command());
            let item = items
                .iter()
                .find(|item| item.text == text)
                .unwrap_or_else(|| panic!("{text} not offered"));
            assert_eq!(item.detail, description(kind.command()), "{text}");
            assert!(!item.detail.is_empty(), "{text}");
        }
        let texts = |query: &str| -> Vec<String> {
            commands(query).into_iter().map(|item| item.text).collect()
        };
        assert_eq!(texts("snow"), ["/snowfall"]);
        assert_eq!(texts("space"), ["/spaceinvaders"]);
        assert_eq!(texts("fire"), ["/fireworks"]);
    }

    #[test]
    fn commands_lists_matching() {
        let texts = |query: &str| -> Vec<String> {
            commands(query).into_iter().map(|item| item.text).collect()
        };
        assert_eq!(texts("un"), ["/unflip", "/unban", "/unignore"]);
        assert_eq!(texts("rainbow"), ["/rainbow", "/rainbowme"]);
        assert_eq!(texts("shrug"), ["/shrug"]);
        // Every command has a description.
        for item in commands("") {
            assert!(!item.detail.is_empty(), "{}", item.text);
        }
    }
}
