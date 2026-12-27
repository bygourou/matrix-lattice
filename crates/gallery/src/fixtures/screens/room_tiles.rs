//! Fixtures for the tiles page (W6, tasks 6.4b1 and 6.4b2, F30c): messages, state, UTD and
//! redacted rows, and the rows with links and their previews. Plain `core_api` rows, no
//! network.

use core_api::extras::{
    CodePlatform, CodePreview, CodeState, CommitPreview, IssuePreview, RepoPreview,
};
use core_api::media::{MediaRef, UrlPreview};
use core_api::timeline::{
    Emoticon, EventItem, EventKey, FileInfo, ImageInfo, ImagePack, LiveLocationInfo,
    MembershipChange, MembershipKind, MessageContent, MessageKind, Poll, PollAnswer, PollKind,
    ProfileChange, QuotePreview, ReactionGroup, StateChange, TimelineContent, TimelineItem,
    TimelineItemId, TimelineItemKind, VideoInfo, VirtualItem,
};
use core_api::{EventId, MxcUri, RoomId, UserId};

/// A blurhash of a small gradient, for the picture placeholder.
const BLURHASH: &str = "LEHV6nWB2yk8pyo0adR*.7kCMdnj";

/// The custom emoji of the `custom_emoji` fixture whose image is loaded (the others stay text).
const LOADED_EMOJI: &[&str] = &["mxc://example.org/party"];

/// The custom emoji URIs whose image the page answers with, as the core would after a fetch.
pub fn loaded_emoji() -> &'static [&'static str] {
    LOADED_EMOJI
}

/// The room's image pack of the `custom_emoji` fixture: `party` (loaded) and `missing` (not), so
/// a reaction whose image does not load shows its `:missing:` shortcode.
pub fn emoji_packs() -> Vec<ImagePack> {
    let emoticon = |shortcode: &str| Emoticon {
        shortcode: shortcode.to_owned(),
        mxc: MxcUri::from(format!("mxc://example.org/{shortcode}")),
        body: None,
    };
    vec![ImagePack {
        id: "room".to_owned(),
        name: "Party".to_owned(),
        avatar: None,
        emoticons: vec![emoticon("party"), emoticon("missing")],
    }]
}

/// Id of the first row of the membership run of the `memberships` fixtures.
pub fn group_first() -> TimelineItemId {
    TimelineItemId("membership-1".to_owned())
}

/// Id of the first row of the creation run of the `creation` fixtures.
pub fn creation_first() -> TimelineItemId {
    TimelineItemId("created".to_owned())
}

/// The rows of the fixture `name`. Unknown names get the `state` rows.
pub fn items(name: &str) -> Vec<TimelineItem> {
    match name {
        "messages" => messages(),
        "creation" | "creation_expanded" => creation(),
        "memberships" | "memberships_expanded" => memberships(),
        "utd" => utd(),
        "redacted" => redacted(),
        "redacted_removed" => redacted_removed(),
        "redacted_irc" | "redacted_bubble" | "redacted_compact" => redacted_layouts(),
        "long" => long(),
        "room_tiles_prefs_hidden" => prefs_hidden(),
        "room_tiles_twelve_hour_always" => twelve_hour_always(),
        "room_tiles_irc"
        | "room_tiles_bubble"
        | "room_tiles_irc_streamer"
        | "room_tiles_bubble_streamer"
        | "room_tiles_compact" => layouts(),
        "selection" => selection(),
        "link_previews" | "link_previews_disabled" => link_previews(),
        "link_previews_image" => link_previews_image(),
        "code_previews" => code_previews(),
        "code_previews_more" => code_previews_more(),
        "link_quotes" | "link_quotes_loading" => link_quotes(),
        "locations" | "locations_map" | "locations_map_loading" | "locations_map_failed" => {
            locations()
        }
        "live_location_active"
        | "live_location_ended"
        | "live_location_loading"
        | "live_location_own"
        | "live_location_expired" => live_locations(name),
        "custom_emoji" => custom_emoji(),
        "blur_media" => blur_media(),
        "gif" | "gif_autoplay" => gif_image(),
        "apng" | "apng_autoplay" => apng_image(),
        "poll_disclosed"
        | "poll_disclosed_voted"
        | "poll_undisclosed"
        | "poll_ended"
        | "poll_multi"
        | "poll_pending_move" => polls(name),
        "empty" => Vec::new(),
        _ => state(),
    }
}

/// The key of the poll of the `polls` fixtures.
pub fn poll_key() -> EventKey {
    EventKey::Remote(EventId::from("$poll"))
}

/// A poll of Alice between two messages (W11, F33b). The fixture `name` picks its kind, its
/// state and the answers of the user.
fn polls(name: &str) -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message("before", "@alice:example.org", Some("Alice"), "Lunch?"),
        event(
            "poll",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::Poll(poll_of(name)),
        ),
        message("after", "@bob:example.org", Some("Bob"), "Pizza, obviously"),
    ]
}

/// The poll of the fixture `name`: three answers, two votes for the first one. The variants are
/// the undisclosed poll, the ended one, the one the user already voted in, and the one with
/// two answers allowed.
fn poll_of(name: &str) -> Poll {
    let answer = |id: &str, text: &str, votes: u64| PollAnswer {
        id: id.to_owned(),
        text: text.to_owned(),
        votes,
    };
    let mut poll = Poll {
        question: "Where do we eat?".to_owned(),
        kind: PollKind::Disclosed,
        max_selections: 1,
        answers: vec![
            answer("a", "Pizza", 2),
            answer("b", "Sushi", 1),
            answer("c", "Ramen", 0),
        ],
        total_votes: 3,
        own_votes: Vec::new(),
        ended: false,
        edited: false,
    };
    match name {
        "poll_disclosed_voted" => poll.own_votes = vec!["a".to_owned()],
        // The user voted for Pizza; the page moves the vote to Sushi (F37b).
        "poll_pending_move" => poll.own_votes = vec!["a".to_owned()],
        "poll_undisclosed" => poll.kind = PollKind::Undisclosed,
        "poll_ended" => {
            poll.ended = true;
            poll.own_votes = vec!["b".to_owned()];
        }
        "poll_multi" => {
            poll.max_selections = 2;
            poll.answers[2].votes = 1;
            poll.total_votes = 2;
            poll.own_votes = vec!["a".to_owned(), "c".to_owned()];
        }
        _ => {}
    }
    poll
}

/// The message kinds: plain and formatted text, plain text with a link, a plain `@room` mention
/// (its `@room` drawn as a pill) and a typed `@room` with no mention flag (drawn as text), an
/// emote, an emote with a link, a notice, a picture with a blurhash and no bytes yet, a file, a
/// video, and a run of three messages of one sender before a message of another one.
fn messages() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "plain",
            "@alice:example.org",
            Some("Alice"),
            "Plain text message",
        ),
        formatted(
            "formatted",
            "@alice:example.org",
            Some("Alice"),
            "Bold and italic",
            "<p><strong>Bold</strong> and <em>italic</em></p>",
        ),
        message(
            "plain-link",
            "@alice:example.org",
            Some("Alice"),
            "Docs at https://example.org/docs, or www.example.org.",
        ),
        room_mention(message(
            "mention-room",
            "@alice:example.org",
            Some("Alice"),
            "Look @room, this one mentions the room",
        )),
        message(
            "mention-typed",
            "@alice:example.org",
            Some("Alice"),
            "A typed @room, with no mention flag",
        ),
        message("run-1", "@bob:example.org", Some("Bob"), "First of a run"),
        message(
            "run-2",
            "@bob:example.org",
            Some("Bob"),
            "Second of the run",
        ),
        message("run-3", "@bob:example.org", Some("Bob"), "Third of the run"),
        message_kind(
            "emote",
            "@carol:example.org",
            Some("Carol"),
            "waves",
            MessageKind::Emote,
        ),
        message_kind(
            "emote-link",
            "@carol:example.org",
            Some("Carol"),
            "shares https://example.org/news",
            MessageKind::Emote,
        ),
        message_kind(
            "notice",
            "@carol:example.org",
            Some("Carol"),
            "Automated notice",
            MessageKind::Notice,
        ),
        message_kind(
            "picture",
            "@carol:example.org",
            Some("Carol"),
            "photo.png",
            MessageKind::Image(ImageInfo {
                source: media("photo"),
                thumbnail: None,
                width: Some(640),
                height: Some(480),
                blurhash: Some(BLURHASH.to_owned()),
                mimetype: Some("image/png".to_owned()),
                is_animated: None,
            }),
        ),
        message_kind(
            "file",
            "@carol:example.org",
            Some("Carol"),
            "report.pdf",
            MessageKind::File(FileInfo {
                source: media("report"),
                filename: Some("report.pdf".to_owned()),
                size: Some(2_340_000),
                mimetype: Some("application/pdf".to_owned()),
            }),
        ),
        message_kind(
            "video",
            "@alice:example.org",
            Some("Alice"),
            "clip.mp4",
            MessageKind::Video(VideoInfo {
                file: FileInfo {
                    source: media("clip"),
                    filename: Some("clip.mp4".to_owned()),
                    size: Some(15_000_000),
                    mimetype: Some("video/mp4".to_owned()),
                },
                thumbnail: None,
                width: Some(1280),
                height: Some(720),
                blurhash: None,
                duration_ms: Some(83_000),
            }),
        ),
    ]
}

/// Locations (W11, F53): a pin with a description, a pin without one, and a `geo:` URI that is
/// not a place, which shows its fallback text. `locations_map` and `locations_map_loading` are
/// the same rows with the tile server set (the page answers the tiles of the first, not of the
/// second).
fn locations() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message_kind(
            "location",
            "@alice:example.org",
            Some("Alice"),
            "Location at geo:48.85660,2.35220",
            MessageKind::Location {
                geo_uri: "geo:48.85660,2.35220".to_owned(),
                description: Some("Lunch spot".to_owned()),
            },
        ),
        message_kind(
            "location-bare",
            "@bob:example.org",
            Some("Bob"),
            "Location at geo:-33.86880,151.20930",
            MessageKind::Location {
                geo_uri: "geo:-33.86880,151.20930".to_owned(),
                description: None,
            },
        ),
        message_kind(
            "location-invalid",
            "@carol:example.org",
            Some("Carol"),
            "Location at geo:91,0",
            MessageKind::Location {
                geo_uri: "geo:91,0".to_owned(),
                description: None,
            },
        ),
    ]
}

/// The live location of Alice of the `live_location_*` fixtures: an hour-long share that runs
/// (`active`, with its latest position), that ended (`ended`, with its last position), that has
/// no position yet (`loading`), that is the user's own and runs (`own`, with a Stop), or whose
/// `live` flag is still set but whose hour has passed (`expired`, drawn as ended).
fn live_locations(name: &str) -> Vec<TimelineItem> {
    let (live, latest) = match name {
        "live_location_ended" => (false, Some("geo:48.85660,2.35220")),
        "live_location_loading" => (true, None),
        _ => (true, Some("geo:48.85660,2.35220")),
    };
    // A running share started a minute ago; an expired one two hours ago. The clock decides.
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(DAY_MS, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(DAY_MS)
        });
    let started_ms = match name {
        "live_location_ended" => DAY_MS,
        "live_location_expired" => now_ms.saturating_sub(7_200_000),
        _ => now_ms.saturating_sub(60_000),
    };
    let row = message_kind(
        "live-location",
        "@alice:example.org",
        Some("Alice"),
        "Alice started sharing her live location",
        MessageKind::LiveLocation(LiveLocationInfo {
            live,
            description: None,
            started_ms,
            timeout_ms: 3_600_000,
            latest_geo_uri: latest.map(str::to_owned),
            latest_ms: latest.map(|_| started_ms),
        }),
    );
    let row = if name == "live_location_own" {
        own(row)
    } else {
        row
    };
    vec![day("day-1"), row]
}

/// An `mxc://` reference to `name`, with no encryption info.
fn media(name: &str) -> MediaRef {
    let uri = format!("mxc://example.org/{name}");
    MediaRef {
        uri: MxcUri::from(uri.as_str()),
        source_json: "{}".to_owned(),
    }
}

/// A message of the given kind, with the body as its plain text.
fn message_kind(
    id: &str,
    sender: &str,
    name: Option<&str>,
    body: &str,
    kind: MessageKind,
) -> TimelineItem {
    event(
        id,
        sender,
        name,
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: body.to_owned(),
            formatted_html: None,
            kind,
        }),
    )
}

/// A text message with a formatted body.
fn formatted(id: &str, sender: &str, name: Option<&str>, body: &str, html: &str) -> TimelineItem {
    event(
        id,
        sender,
        name,
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: body.to_owned(),
            formatted_html: Some(html.to_owned()),
            kind: MessageKind::Text,
        }),
    )
}

/// Custom emoji: one between words, two alone (drawn big), one whose image does not load (its
/// text shows), and a message with reactions by a custom emoji (loaded), by a missing one and by
/// a Unicode emoji.
fn custom_emoji() -> Vec<TimelineItem> {
    let party = "<img data-mx-emoticon src=\"mxc://example.org/party\" alt=\":party:\">";
    let missing = "<img data-mx-emoticon src=\"mxc://example.org/missing\" alt=\":missing:\">";
    let mut reacted = message("reacted", "@alice:example.org", Some("Alice"), "Nice work");
    with_reactions(
        &mut reacted,
        &[
            "mxc://example.org/party",
            "mxc://example.org/missing",
            "\u{1F44D}",
        ],
    );
    vec![
        formatted(
            "inline",
            "@alice:example.org",
            Some("Alice"),
            ":party: hi there",
            &format!("<p>Hi {party} there</p>"),
        ),
        formatted(
            "big",
            "@bob:example.org",
            None,
            ":party::party:",
            &format!("<p>{party}{party}</p>"),
        ),
        formatted(
            "unloaded",
            "@bob:example.org",
            None,
            ":missing: text",
            &format!("<p>Text {missing} stays</p>"),
        ),
        reacted,
    ]
}

/// The rows of the Blur media mod (`blur_media`, the page sets the blur on): a picture with its
/// blurhash, a sticker and a text message. The picture and the sticker are blurred, the text is not.
fn blur_media() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message_kind(
            "blur-picture",
            "@alice:example.org",
            Some("Alice"),
            "photo.png",
            MessageKind::Image(ImageInfo {
                source: media("photo"),
                thumbnail: None,
                width: Some(640),
                height: Some(480),
                blurhash: Some(BLURHASH.to_owned()),
                mimetype: Some("image/png".to_owned()),
                is_animated: None,
            }),
        ),
        event(
            "blur-sticker",
            "@bob:example.org",
            Some("Bob"),
            TimelineContent::Sticker {
                body: "wave".to_owned(),
                source: media("wave"),
            },
        ),
        message(
            "blur-text",
            "@carol:example.org",
            Some("Carol"),
            "Just text",
        ),
    ]
}

/// Sets the reactions of `item`: one group per key, by Alice, not by the user.
fn with_reactions(item: &mut TimelineItem, keys: &[&str]) {
    let TimelineItemKind::Event(event) = &mut item.kind else {
        return;
    };
    event.reactions = keys
        .iter()
        .map(|key| ReactionGroup {
            key: (*key).to_owned(),
            senders: vec![UserId::from("@alice:example.org")],
            reacted_by_me: false,
        })
        .collect();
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
            cause: core_api::crypto::UtdReason::Unknown,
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

/// A new room: its creator creates it, enables the encryption, names and topics it and joins
/// it, then another user welcomes the room. The creator's events are one run (`creation`).
fn creation() -> Vec<TimelineItem> {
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
        membership(
            "creator-join",
            "@alice:example.org",
            "Alice",
            MembershipKind::Joined,
        ),
        message(
            "welcome",
            "@bob:example.org",
            Some("Bob"),
            "Welcome to Team",
        ),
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
                cause: core_api::crypto::UtdReason::Unknown,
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

/// The rows of the redacted layout fixtures (`redacted_irc`, `redacted_bubble`,
/// `redacted_compact`): a message, a deleted one of its run, a message of Bob's and a deleted
/// one of the user's own. Each placeholder must line up with the bodies around it.
fn redacted_layouts() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "first",
            "@alice:example.org",
            Some("Alice"),
            "First of a run",
        ),
        event(
            "gone-alice",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::Redacted,
        ),
        message("bob", "@bob:example.org", Some("Bob"), "Hello from Bob"),
        own(event(
            "gone-mine",
            "@me:example.org",
            Some("Me"),
            TimelineContent::Redacted,
        )),
    ]
}

/// A removed message with its reason: one a moderator removed, one the sender removed.
fn redacted_removed() -> Vec<TimelineItem> {
    let mut by_moderator = event(
        "removed",
        "@bob:example.org",
        Some("Bob"),
        TimelineContent::Redacted,
    );
    let mut by_sender = event(
        "own",
        "@alice:example.org",
        Some("Alice"),
        TimelineContent::Redacted,
    );
    for (row, by, by_name, reason) in [
        (
            &mut by_moderator,
            "@mod:example.org",
            "Moderator",
            "Off topic",
        ),
        (
            &mut by_sender,
            "@alice:example.org",
            "Alice",
            "Sent by mistake",
        ),
    ] {
        if let TimelineItemKind::Event(event) = &mut row.kind {
            event.redaction = Some(core_api::timeline::Redaction {
                by: UserId::from(by),
                by_name: Some(by_name.to_owned()),
                reason: Some(reason.to_owned()),
            });
        }
    }
    vec![
        day("day-1"),
        message("before", "@bob:example.org", Some("Bob"), "Oops"),
        by_moderator,
        by_sender,
        message("after", "@alice:example.org", Some("Alice"), "Never mind"),
    ]
}

/// Rows the account settings of `room_tiles_prefs_hidden` hide (join and leave, a removed
/// message, a display name change), around a kick and messages that stay.
fn prefs_hidden() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        membership("joined", "@bob:example.org", "Bob", MembershipKind::Joined),
        membership("left", "@carol:example.org", "Carol", MembershipKind::Left),
        message(
            "visible",
            "@alice:example.org",
            Some("Alice"),
            "Visible message",
        ),
        event(
            "deleted",
            "@bob:example.org",
            Some("Bob"),
            TimelineContent::Redacted,
        ),
        event(
            "renamed",
            "@dan:example.org",
            Some("Dan"),
            TimelineContent::ProfileChange(ProfileChange {
                user: UserId::from("@dan:example.org"),
                display_name: Some((Some("Daniel".to_owned()), Some("Dan".to_owned()))),
                avatar: None,
            }),
        ),
        event(
            "kicked",
            "@alice:example.org",
            Some("Alice"),
            TimelineContent::Membership(MembershipChange {
                user: UserId::from("@spam:example.org"),
                change: MembershipKind::Kicked,
                reason: Some("spam".to_owned()),
                user_name: None,
            }),
        ),
        message("after", "@alice:example.org", Some("Alice"), "Still here"),
    ]
}

/// Two messages of one sender a minute apart: a run whose second row has no sender, and shows
/// its time only when every timestamp is shown.
fn twelve_hour_always() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        at(
            message("first", "@alice:example.org", Some("Alice"), "First"),
            1_800_000_000_000,
        ),
        at(
            message("second", "@alice:example.org", Some("Alice"), "Second"),
            1_800_000_060_000,
        ),
    ]
}

/// The rows of the layout fixtures (`room_tiles_irc`, `room_tiles_bubble`): a run of two of
/// Alice's messages, a message of Bob's, and one of the user's own, which the bubble layout puts
/// on the right.
fn layouts() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "first",
            "@alice:example.org",
            Some("Alice"),
            "First of a run",
        ),
        message(
            "second",
            "@alice:example.org",
            Some("Alice"),
            "Second of the run",
        ),
        message("bob", "@bob:example.org", Some("Bob"), "Hello from Bob"),
        own(message("mine", "@me:example.org", Some("Me"), "My reply")),
    ]
}

/// The row with its sender set to the user.
fn own(mut item: TimelineItem) -> TimelineItem {
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.is_own = true;
    }
    item
}

/// Text rows with links: two links (two cards), three links (two cards and the button that shows
/// the third), a link without a preview (no card) and a permalink pill (never previewed).
fn link_previews() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "two",
            "@alice:example.org",
            Some("Alice"),
            "Two links: https://example.org/design and https://example.org/roadmap.",
        ),
        message(
            "three",
            "@bob:example.org",
            Some("Bob"),
            "Three: https://example.org/one https://example.org/two https://example.org/three",
        ),
        message(
            "bare",
            "@carol:example.org",
            Some("Carol"),
            "No preview for https://example.org/bare",
        ),
        message(
            "pill",
            "@carol:example.org",
            Some("Carol"),
            "A pill, not a preview: https://matrix.to/#/@alice:example.org",
        ),
    ]
}

/// The rows of the code link previews (`code_previews`): a GitHub repository, an issue, a pull
/// request, a commit, a GitLab merge request and a plain link.
fn code_previews() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "repo",
            "@alice:example.org",
            Some("Alice"),
            "Look at https://github.com/rust-lang/rust",
        ),
        message(
            "issue",
            "@bob:example.org",
            Some("Bob"),
            "Bug report: https://github.com/rust-lang/rust/issues/42",
        ),
        message(
            "pull",
            "@alice:example.org",
            Some("Alice"),
            "The fix: https://github.com/rust-lang/rust/pull/7",
        ),
    ]
}

/// The rows of `code_previews_more`: a commit, a GitLab merge request and a plain link that is
/// not a code link.
fn code_previews_more() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "commit",
            "@bob:example.org",
            Some("Bob"),
            "Commit https://github.com/rust-lang/rust/commit/abc1234",
        ),
        message(
            "mr",
            "@carol:example.org",
            Some("Carol"),
            "Merge request https://gitlab.com/group/project/-/merge_requests/12",
        ),
        message(
            "plain",
            "@carol:example.org",
            Some("Carol"),
            "A normal page https://example.org/page",
        ),
    ]
}

/// The code preview the fixtures answer for `url`.
pub fn code_preview_of(url: &str) -> Option<CodePreview> {
    if !url.starts_with("https://github.com/") && !url.starts_with("https://gitlab.com/") {
        return None;
    }
    if url.ends_with("/rust") || url.ends_with("/project") {
        return Some(CodePreview::Repo(RepoPreview {
            platform: if url.contains("gitlab.com") {
                CodePlatform::GitLab
            } else {
                CodePlatform::GitHub
            },
            url: url.to_owned(),
            name: if url.contains("gitlab.com") {
                "group/project".to_owned()
            } else {
                "rust-lang/rust".to_owned()
            },
            description: Some("A systems programming language.".to_owned()),
            stars: 98_765,
            language: Some("Rust".to_owned()),
        }));
    }
    if url.contains("/issues/") {
        return Some(CodePreview::Issue(IssuePreview {
            platform: CodePlatform::GitHub,
            url: url.to_owned(),
            repo: "rust-lang/rust".to_owned(),
            number: 42,
            title: "A compiler bug in type inference".to_owned(),
            state: CodeState::Open,
            author: "alice".to_owned(),
            labels: vec!["bug".to_owned(), "C-bug".to_owned()],
        }));
    }
    if url.contains("/pull/") {
        return Some(CodePreview::PullRequest(IssuePreview {
            platform: CodePlatform::GitHub,
            url: url.to_owned(),
            repo: "rust-lang/rust".to_owned(),
            number: 7,
            title: "Fix the inference regression".to_owned(),
            state: CodeState::Merged,
            author: "bob".to_owned(),
            labels: vec!["merged".to_owned()],
        }));
    }
    if url.contains("/commit/") {
        return Some(CodePreview::Commit(CommitPreview {
            platform: CodePlatform::GitHub,
            url: url.to_owned(),
            repo: "rust-lang/rust".to_owned(),
            sha: "abc1234".to_owned(),
            title: "Fix the borrow checker crash".to_owned(),
            author: "Carol".to_owned(),
        }));
    }
    if url.contains("/merge_requests/") {
        return Some(CodePreview::PullRequest(IssuePreview {
            platform: CodePlatform::GitLab,
            url: url.to_owned(),
            repo: "group/project".to_owned(),
            number: 12,
            title: "Add the new endpoint".to_owned(),
            state: CodeState::Open,
            author: "carol".to_owned(),
            labels: vec!["backend".to_owned()],
        }));
    }
    None
}

/// The rows of `link_previews_image`: a message whose page has a picture. The fixtures answer its
/// preview with the picture reference, and no fetch answers it: the card keeps its placeholder.
fn link_previews_image() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "picture",
            "@alice:example.org",
            Some("Alice"),
            "A page with a picture: https://example.org/image",
        ),
    ]
}

/// Messages of different senders and body kinds for the selection test: a plain message, a
/// formatted one, and one of the user's own (all one-word bodies, so a script can target them).
fn selection() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message("plain", "@alice:example.org", Some("Alice"), "Plain"),
        formatted(
            "formatted",
            "@bob:example.org",
            Some("Bob"),
            "Formatted",
            "<p><strong>Formatted</strong></p>",
        ),
        own(message("mine", "@me:example.org", Some("Me"), "Mine")),
    ]
}

/// The rows of the quote cards (`link_quotes`, and `link_quotes_loading` with the fetches still in
/// flight): a message that links to a message of this room, one that links to a message of
/// another room, and one that links to a message the core cannot read.
fn link_quotes() -> Vec<TimelineItem> {
    vec![
        day("day-1"),
        message(
            "quote-here",
            "@alice:example.org",
            Some("Alice"),
            "Same room: https://matrix.to/#/!room:example.org/$quoted",
        ),
        message(
            "quote-elsewhere",
            "@bob:example.org",
            Some("Bob"),
            "Other room: https://matrix.to/#/!other:example.org/$elsewhere",
        ),
        message(
            "quote-gone",
            "@carol:example.org",
            Some("Carol"),
            "Gone: https://matrix.to/#/!room:example.org/$gone",
        ),
    ]
}

/// The answer the fixtures give to the fetch of the event `event` of the link to `room`: the
/// messages `$quoted` and `$elsewhere`. `None` for any other event, which the core cannot read.
pub fn quote_of(room: &str, event: &EventId) -> Option<QuotePreview> {
    let (sender, name, body) = match event.as_str() {
        "$quoted" => (
            "@dave:example.org",
            "Dave",
            "The message quoted in this room.",
        ),
        "$elsewhere" => (
            "@erin:example.org",
            "Erin",
            "The message quoted from another room.",
        ),
        _ => return None,
    };
    Some(QuotePreview {
        room: RoomId::from(room),
        room_name: "Other room".to_owned(),
        sender: UserId::from(sender),
        sender_name: name.to_owned(),
        body: body.to_owned(),
        event: event.clone(),
    })
}

/// The preview the fixtures answer for `url`: a title, a site name and a description for the
/// example.org pages, none for `bare` and for the other links. The `image` page has a picture
/// (fetched by nothing in the fixtures: its card shows the loading placeholder).
pub fn preview_of(url: &str) -> Option<UrlPreview> {
    let page = url.strip_prefix("https://example.org/")?;
    if page == "bare" {
        return None;
    }
    let (image, image_width, image_height) = if page == "image" {
        let image = MediaRef {
            uri: MxcUri::from("mxc://example.org/page-picture"),
            source_json: "{}".to_owned(),
        };
        (Some(image), Some(800), Some(600))
    } else {
        (None, None, None)
    };
    Some(UrlPreview {
        url: url.to_owned(),
        title: Some(format!("Page {page}")),
        description: Some(format!("A short description of the {page} page.")),
        site_name: Some("Example".to_owned()),
        image,
        image_width,
        image_height,
    })
}

/// The row with its timestamp set to `timestamp_ms`.
fn at(mut item: TimelineItem, timestamp_ms: u64) -> TimelineItem {
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.timestamp_ms = timestamp_ms;
    }
    item
}

/// The timestamp of the day separators of the fixtures.
pub const DAY_MS: u64 = 1_800_000_000_000;

fn day(id: &str) -> TimelineItem {
    TimelineItem {
        id: TimelineItemId(id.to_owned()),
        kind: TimelineItemKind::Virtual(VirtualItem::DayDivider {
            timestamp_ms: DAY_MS,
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
            mentions_room: false,
            body: body.to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        }),
    )
}

/// The row as a message that mentions the room (`m.mentions.room` set on it).
fn room_mention(mut item: TimelineItem) -> TimelineItem {
    if let TimelineItemKind::Event(event) = &mut item.kind
        && let TimelineContent::Message(message) = &mut event.content
    {
        message.mentions_room = true;
    }
    item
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
            redaction_pending: false,
            redaction: None,
        })),
    }
}

/// An APNG image message: the thumbnail is `mxc://example.org/apng-thumb`, the full file
/// `mxc://example.org/apng`. The gallery page loads a still or an animated picture into it.
fn apng_image() -> Vec<TimelineItem> {
    vec![event(
        "apng",
        "@alice:example.org",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "party.png".to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(ImageInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://example.org/apng"),
                    source_json: "{}".to_owned(),
                },
                thumbnail: Some(MediaRef {
                    uri: MxcUri::from("mxc://example.org/apng-thumb"),
                    source_json: "{}".to_owned(),
                }),
                width: Some(160),
                height: Some(120),
                blurhash: Some(BLURHASH.to_owned()),
                mimetype: Some("image/png".to_owned()),
                is_animated: None,
            }),
        }),
    )]
}

/// A GIF image message: the thumbnail is `mxc://example.org/gif-thumb`, the full file
/// `mxc://example.org/gif`. The gallery page loads a still or an animated picture into it.
fn gif_image() -> Vec<TimelineItem> {
    vec![event(
        "gif",
        "@alice:example.org",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "party.gif".to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(ImageInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://example.org/gif"),
                    source_json: "{}".to_owned(),
                },
                thumbnail: Some(MediaRef {
                    uri: MxcUri::from("mxc://example.org/gif-thumb"),
                    source_json: "{}".to_owned(),
                }),
                width: Some(160),
                height: Some(120),
                blurhash: Some(BLURHASH.to_owned()),
                mimetype: Some("image/gif".to_owned()),
                is_animated: None,
            }),
        }),
    )]
}
