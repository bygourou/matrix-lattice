//! Fixtures of the autocomplete page (W5 5.8): the starting text of each fixture and the
//! completions the page answers with (users, rooms, commands). Plain data, no network. Emoji
//! come from the built-in provider and need no fixture.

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
}

/// The starting state of the named fixture: `users` (a `@` query with several matches), `rooms`
/// (a `#` query), `emoji` (a `:` query, answered by the built-in provider), `commands` (a `/`
/// query), `empty` (a query with no match: "No results") and `long` (a query whose answer has
/// more rows than the popup shows).
pub fn start(fixture: &str) -> Start {
    let text = match fixture {
        "rooms" => "see #ge",
        "emoji" => "ok :wa",
        "commands" => "/sh",
        "empty" => "hello @zz",
        "long" => "@",
        _ => "hello @al",
    };
    Start {
        text: text.to_owned(),
        users: users(),
        rooms: rooms(),
        commands: commands(),
    }
}

fn user(id: &str, name: &str) -> Item {
    Item::new(id, name)
        .with_detail(id)
        .with_leading(Leading::Avatar {
            id: id.to_owned(),
            name: Some(name.to_owned()),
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
