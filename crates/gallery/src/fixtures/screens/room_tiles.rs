//! Fixtures for the state, UTD and redacted tiles page (W6, task 6.4b2). Plain
//! `lattice_core::api` rows, no network.

use lattice_core::api::timeline::{
    EventItem, EventKey, MembershipChange, MembershipKind, MessageContent, MessageKind,
    ProfileChange, StateChange, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
    VirtualItem,
};
use lattice_core::api::{EventId, UserId};

/// Id of the first row of the membership run of the `memberships` fixtures.
pub fn group_first() -> TimelineItemId {
    TimelineItemId("membership-1".to_owned())
}

/// The rows of the fixture `name`. Unknown names get the `state` rows.
pub fn items(name: &str) -> Vec<TimelineItem> {
    match name {
        "memberships" | "memberships_expanded" => memberships(),
        "utd" => utd(),
        "redacted" => redacted(),
        "long" => long(),
        "empty" => Vec::new(),
        _ => state(),
    }
}

/// Thirteen membership changes naming many people, an undecryptable message with a long
/// reason, and a long message body.
fn long() -> Vec<TimelineItem> {
    let joined = [
        "Bob", "Carol", "Dan", "Erin", "Frank", "Grace", "Heidi", "Ivan", "Judy", "Mallory",
    ];
    let left = ["Nina", "Oscar", "Peggy"];
    let mut items = vec![day("day-1")];
    for (i, name) in joined.iter().enumerate() {
        let user = format!("@{}:example.org", name.to_lowercase());
        items.push(membership(
            &format!("long-join-{i}"),
            &user,
            name,
            MembershipKind::Joined,
        ));
    }
    for (i, name) in left.iter().enumerate() {
        let user = format!("@{}:example.org", name.to_lowercase());
        items.push(membership(
            &format!("long-left-{i}"),
            &user,
            name,
            MembershipKind::Left,
        ));
    }
    items.push(event(
        "long-utd",
        "@carol:example.org",
        Some("Carol"),
        TimelineContent::UnableToDecrypt {
            reason: "Sent from a device this session does not know, and the keys for this \
                     message were never shared with this device, so its content cannot be \
                     read until the sender shares the room keys again from a verified session"
                .to_owned(),
            cause: lattice_core::api::crypto::UtdReason::Unknown,
        },
    ));
    items.push(message(
        "long-body",
        "@alice:example.org",
        Some("Alice"),
        "This is a long message, written to check how a message body wraps across the width \
         of the timeline when it runs on for several lines: it keeps going with more words, \
         more punctuation, and more clauses, so that the placeholder has to break it into \
         lines of text instead of showing it on one single line.",
    ));
    items
}

/// Room state changes, a kick with its reason, a profile change, and messages around them.
fn state() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        event(
            "created",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::State(StateChange::Created),
        ),
        event(
            "encryption",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::State(StateChange::Encryption),
        ),
        event(
            "name",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::State(StateChange::Name(Some("Team".to_owned()))),
        ),
        event(
            "topic",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::State(StateChange::Topic(Some("Weekly sync".to_owned()))),
        ),
        message("hello", "@bob:example.org", Some("Bob"), "Hello everyone"),
        event(
            "kick",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::Membership(MembershipChange {
                user: UserId::from("@spam:example.org"),
                change: MembershipKind::Kicked,
                reason: Some("spam".to_owned()),
                user_name: None,
            }),
        ),
        message(
            "after-kick",
            "@bob:example.org",
            Some("Bob"),
            "Good riddance",
        ),
        event(
            "profile",
            "@dan:example.org",
            Some("Dan"),
            TimelineContent::ProfileChange(ProfileChange {
                user: UserId::from("@dan:example.org"),
                display_name: Some((Some("Daniel".to_owned()), Some("Dan".to_owned()))),
                avatar: None,
            }),
        ),
        event(
            "avatar",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::State(StateChange::Avatar(None)),
        ),
    ]
}

/// Five membership changes in a row, between two days' messages: the first row is the
/// group, the others are shown when it is expanded.
fn memberships() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        membership(
            "membership-1",
            "@bob:example.org",
            "Bob",
            MembershipKind::Joined,
        ),
        membership(
            "membership-2",
            "@carol:example.org",
            "Carol",
            MembershipKind::Joined,
        ),
        membership(
            "membership-3",
            "@dan:example.org",
            "Dan",
            MembershipKind::Joined,
        ),
        membership(
            "membership-4",
            "@erin:example.org",
            "Erin",
            MembershipKind::Left,
        ),
        membership(
            "membership-5",
            "@frank:example.org",
            "Frank",
            MembershipKind::Left,
        ),
        message("after", "@alice:example.org", Some("Alice"), "Welcome"),
    ]
}

/// A message, then a message that could not be decrypted (the key is missing).
fn utd() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "before",
            "@alice:example.org",
            Some("Alice"),
            "Look at this",
        ),
        event(
            "utd",
            "@carol:example.org",
            Some("Carol"),
            TimelineContent::UnableToDecrypt {
                reason: "Sent from a device this session does not know".to_owned(),
                cause: lattice_core::api::crypto::UtdReason::Unknown,
            },
        ),
        message(
            "after",
            "@alice:example.org",
            Some("Alice"),
            "Did you get it?",
        ),
    ]
}

/// A message, a deleted one and a message after it.
fn redacted() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message("before", "@bob:example.org", Some("Bob"), "Oops"),
        event(
            "deleted",
            "@bob:example.org",
            Some("Bob"),
            TimelineContent::Redacted,
        ),
        message("after", "@alice:example.org", Some("Alice"), "Never mind"),
    ]
}

fn day(id: &str) -> TimelineItem {
    TimelineItem {
        id: TimelineItemId(id.to_owned()),
        kind: TimelineItemKind::Virtual(VirtualItem::DayDivider {
            timestamp_ms: 1_800_000_000_000,
        }),
    }
}

fn membership(id: &str, sender: &str, name: &str, change: MembershipKind) -> TimelineItem {
    event(
        id,
        sender,
        Some(name),
        TimelineContent::Membership(MembershipChange {
            user: UserId::from(sender),
            change,
            reason: None,
            user_name: None,
        }),
    )
}

fn message(id: &str, sender: &str, name: Option<&str>, body: &str) -> TimelineItem {
    event(
        id,
        sender,
        name,
        TimelineContent::Message(MessageContent {
            body: body.to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        }),
    )
}

fn event(
    id: &str,
    sender: &str,
    sender_name: Option<&str>,
    content: TimelineContent,
) -> TimelineItem {
    TimelineItem {
        id: TimelineItemId(id.to_owned()),
        kind: TimelineItemKind::Event(Box::new(EventItem {
            key: EventKey::Remote(EventId::from(format!("${id}"))),
            sender: UserId::from(sender),
            sender_name: sender_name.map(str::to_owned),
            sender_avatar: None,
            timestamp_ms: 1_800_000_000_000,
            is_own: false,
            content,
            reactions: Vec::new(),
            read_by: Vec::new(),
            send_state: None,
            edited: false,
            in_reply_to: None,
            thread_root: None,
            thread_summary: None,
            shield: None,
            can_edit: false,
            can_reply: false,
        })),
    }
}
