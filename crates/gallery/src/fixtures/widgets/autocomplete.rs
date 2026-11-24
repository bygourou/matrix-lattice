//! Fixtures of the autocomplete page (W5 5.8): the starting text of each fixture and the
//! completions the page answers with (users, rooms, commands). Plain data, no network. Emoji
//! come from the built-in provider and need no fixture.

use lattice_core::api::MxcUri;
use lattice_core::api::timeline::Emoticon;
use ui::widgets::autocomplete::{Item, Leading};

/// What the page starts with.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The text in the composer when the page opens; the caret is at its end.
    pub text: String,
    /// The users the page answers a `@` query with.
    pub users: Vec<Item>,
    /// The rooms the page answers a `#` query with.
    pub rooms: Vec<Item>,
    /// The commands the page answers a `/` query with.
    pub commands: Vec<Item>,
    /// The custom emoji of the room's image packs, offered after the standard emoji of a `:`
    /// query.
    pub custom: Vec<Emoticon>,
}

/// The starting state of the named fixture: `users` (a `@` query with several matches), `rooms`
/// (a `#` query), `emoji` (a `:` query, answered by the built-in provider), `commands` (a `/`
/// query), `commands_long` (a `/` alone, answered with more commands than the popup shows),
/// `empty` (a query with no match: "No results"), `long` (a query whose answer has more rows than
/// the popup shows) and `custom` (a `:` query, with custom emoji of the room's packs).
pub fn start(fixture: &str) -> Start {
    let text = match fixture {
        "rooms" => "see #ge",
        "emoji" => "ok :wa",
        "custom" => "ok :hedgehog",
        "commands" => "/sh",
        "commands_long" => "/",
        "empty" => "hello @zz",
        "long" => "@",
        _ => "hello @al",
    };
    let commands = if fixture == "commands_long" {
        long_commands()
    } else {
        commands()
    };
    let custom = if fixture == "custom" {
        vec![emoticon("hedgehogwave"), emoticon("hedgehogparty")]
    } else {
        Vec::new()
    };
    Start {
        text: text.to_owned(),
        users: users(),
        rooms: rooms(),
        commands,
        custom,
    }
}

fn emoticon(shortcode: &str) -> Emoticon {
    Emoticon {
        shortcode: shortcode.to_owned(),
        mxc: MxcUri::from(format!("mxc://example.org/{shortcode}")),
        body: None,
    }
}

fn user(id: &str, name: &str) -> Item {
    Item::new(id, name)
        .with_detail(id)
        .with_leading(Leading::Avatar {
            id: id.to_owned(),
            name: Some(name.to_owned()),
            mxc: None,
        })
}

fn users() -> Vec<Item> {
    vec![
        user("@alice:example.org", "Alice Martin"),
        user("@alfred:example.org", "Alfred Dubois"),
        user("@albert:example.org", "Albert Roux"),
        user("@bob:example.org", "Bob Keller"),
        user("@carol:example.org", "Carol Stone"),
        user("@dana:example.org", "Dana Wu"),
        user("@emil:example.org", "Emil Brandt"),
        user("@farah:example.org", "Farah Haddad"),
        user("@gaspard:example.org", "Gaspard Leroy"),
        user("@hana:example.org", "Hana Sato"),
        user("@ivan:example.org", "Ivan Petrov"),
        user("@julia:example.org", "Julia Costa"),
    ]
}

fn room(id: &str, name: &str) -> Item {
    Item::new(id, name)
        .with_detail(id)
        .with_leading(Leading::Avatar {
            id: id.to_owned(),
            name: Some(name.to_owned()),
            mxc: None,
        })
}

fn rooms() -> Vec<Item> {
    vec![
        room("#general:example.org", "General"),
        room("#geography:example.org", "Geography"),
        room("#design:example.org", "Design"),
        room("#random:example.org", "Random"),
    ]
}

fn commands() -> Vec<Item> {
    vec![
        Item::new("/shrug", "shrug").with_detail("Prepend a shrug to the message"),
        Item::new("/shout", "shout").with_detail("Send the message in capitals"),
        Item::new("/spoiler", "spoiler").with_detail("Hide the message behind a spoiler"),
        Item::new("/me", "me").with_detail("Describe an action"),
    ]
}

/// More commands than the popup shows at a time, for a `/` query with no letter typed.
fn long_commands() -> Vec<Item> {
    vec![
        Item::new("/shrug", "shrug").with_detail("Prepend a shrug to the message"),
        Item::new("/shout", "shout").with_detail("Send the message in capitals"),
        Item::new("/spoiler", "spoiler").with_detail("Hide the message behind a spoiler"),
        Item::new("/me", "me").with_detail("Describe an action"),
        Item::new("/help", "help").with_detail("Show the list of commands"),
        Item::new("/myroomnick", "myroomnick").with_detail("Set your nickname in this room"),
        Item::new("/roomavatar", "roomavatar").with_detail("Set the avatar of this room"),
        Item::new("/converttodm", "converttodm").with_detail("Mark this room as a direct chat"),
        Item::new("/converttoroom", "converttoroom")
            .with_detail("Unmark this room as a direct chat"),
        Item::new("/roomname", "roomname").with_detail("Set the name of this room"),
        Item::new("/topic", "topic").with_detail("Set the topic of this room"),
        Item::new("/invite", "invite").with_detail("Invite a user to this room"),
    ]
}
