//! Fixtures for the message tile decorations page (W6, task 6.4c2). Plain
//! `lattice_core::api` rows, no network.

use lattice_core::api::crypto::{EventShield, ShieldReason};
use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, ReactionGroup, ReplyDetails, ReplyMediaKind,
    ReplyPreview, SendState, ThreadSummary, TimelineContent, TimelineItem, TimelineItemId,
    TimelineItemKind,
};
use lattice_core::api::{EventId, UserId};

/// The upload progress of the fixture `name`, when it has one: the local echo, bytes sent and
/// bytes total. The page gives it to the tile state.
pub fn upload(name: &str) -> Option<(EventKey, u64, u64)> {
    match name {
        "uploading" => Some((EventKey::Local("txn-uploading".to_owned()), 40, 100)),
        _ => None,
    }
}

/// The rows of the fixture `name`: one message with its decorations. Unknown names get the
/// plain message.
pub fn items(name: &str) -> Vec<TimelineItem> {
    if name == "reply_continued" {
        return continued_reply();
    }
    let mut event = base(name);
    match name {
        "reply_loaded" => {
            event.in_reply_to = Some(ReplyDetails {
                event: EventId::from("$original"),
                preview: Some(ReplyPreview {
                    sender: UserId::from("@bob:example.org"),
                    sender_name: Some("Bob".to_owned()),
                    sender_avatar: None,
                    body: "Shall we move the sync to Thursday? I checked the calendar and \
                           Thursday works for everyone, including the people in the other \
                           time zones who could not make it last week."
                        .to_owned(),
                    media: None,
                }),
            });
        }
        "reply_unloaded" => {
            event.in_reply_to = Some(ReplyDetails {
                event: EventId::from("$original"),
                preview: None,
            });
        }
        "edited" => event.edited = true,
        "reactions" => {
            event.reactions = vec![
                ReactionGroup {
                    key: "👍".to_owned(),
                    senders: vec![
                        UserId::from("@me:example.org"),
                        UserId::from("@bob:example.org"),
                        UserId::from("@carol:example.org"),
                    ],
                    reacted_by_me: true,
                },
                ReactionGroup {
                    key: "🎉".to_owned(),
                    senders: vec![UserId::from("@dan:example.org")],
                    reacted_by_me: false,
                },
            ];
        }
        "sending" | "uploading" => {
            event.is_own = true;
            event.key = EventKey::Local(format!("txn-{name}"));
            event.send_state = Some(SendState::Sending);
        }
        "thread_summary" | "thread_summary_bubble" => {
            event.thread_summary = Some(ThreadSummary {
                replies: 3,
                latest: Some(ReplyPreview {
                    sender: UserId::from("@bob:example.org"),
                    sender_name: Some("Bob".to_owned()),
                    sender_avatar: None,
                    body: "Agreed, the smaller avatars read better on a narrow window. \
                           Let's ship it in the next build and see what people say."
                        .to_owned(),
                    media: None,
                }),
            });
        }
        "thread_summary_media" => {
            event.thread_summary = Some(ThreadSummary {
                replies: 1,
                latest: Some(ReplyPreview {
                    sender: UserId::from("@bob:example.org"),
                    sender_name: Some("Bob".to_owned()),
                    sender_avatar: None,
                    body: "les-nuls-cite-de-la-peur.gif".to_owned(),
                    media: Some(ReplyMediaKind::Image),
                }),
            });
        }
        "failed" => {
            event.is_own = true;
            event.key = EventKey::Local("txn-failed".to_owned());
            event.send_state = Some(SendState::Failed {
                recoverable: true,
                reason: "Network unreachable. The message was not sent.".to_owned(),
            });
        }
        "receipts" => {
            event.read_by = [
                "@bob:example.org",
                "@carol:example.org",
                "@dan:example.org",
                "@erin:example.org",
                "@frank:example.org",
            ]
            .into_iter()
            .map(UserId::from)
            .collect();
        }
        "shield_warning" => {
            event.shield = Some(EventShield::Red(ShieldReason::VerificationViolation));
        }
        _ => {}
    }
    vec![TimelineItem {
        id: TimelineItemId("deco".to_owned()),
        kind: TimelineItemKind::Event(Box::new(event)),
    }]
}

/// Two rows of the user's own sender: a message, then a reply to it. The reply continues the run,
/// so its row has no sender line; its quote must still show.
fn continued_reply() -> Vec<TimelineItem> {
    let me = ("@me:example.org", "Me");
    let mut first = base("reply_continued_first");
    first.sender = UserId::from(me.0);
    first.sender_name = Some(me.1.to_owned());
    first.is_own = true;
    first.content = TimelineContent::Message(MessageContent {
        mentions_room: false,
        body: "Hello, see you there".to_owned(),
        formatted_html: None,
        kind: MessageKind::Text,
    });
    let mut reply = base("reply_continued");
    reply.sender = UserId::from(me.0);
    reply.sender_name = Some(me.1.to_owned());
    reply.is_own = true;
    reply.content = TimelineContent::Message(MessageContent {
        mentions_room: false,
        body: "Sounds good".to_owned(),
        formatted_html: None,
        kind: MessageKind::Text,
    });
    reply.in_reply_to = Some(ReplyDetails {
        event: EventId::from("$reply_continued_first"),
        preview: Some(ReplyPreview {
            sender: UserId::from(me.0),
            sender_name: Some(me.1.to_owned()),
            sender_avatar: None,
            body: "Shall we move the sync to Thursday?".to_owned(),
            media: None,
        }),
    });
    vec![
        TimelineItem {
            id: TimelineItemId("deco-first".to_owned()),
            kind: TimelineItemKind::Event(Box::new(first)),
        },
        TimelineItem {
            id: TimelineItemId("deco-reply".to_owned()),
            kind: TimelineItemKind::Event(Box::new(reply)),
        },
    ]
}

/// The message of every fixture: sent by Alice, a plain text line, nothing decorated.
fn base(name: &str) -> EventItem {
    let (sender, sender_name) = if matches!(name, "sending" | "uploading" | "failed") {
        ("@me:example.org", "Me")
    } else {
        ("@alice:example.org", "Alice")
    };
    EventItem {
        key: EventKey::Remote(EventId::from(format!("${name}"))),
        sender: UserId::from(sender),
        sender_name: Some(sender_name.to_owned()),
        sender_avatar: None,
        timestamp_ms: 1_800_000_000_000,
        is_own: false,
        content: TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "Hello, see you there".to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        }),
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
        redaction_pending: false,
        redaction: None,
    }
}
