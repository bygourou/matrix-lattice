//! Fixtures (`core_api` data, and the palette of an image built from `ui` types) for the
//! extras pages (W10).

use std::collections::BTreeSet;

use core_api::extras::{
    AUTOCORRECT_DEFAULT_LANGUAGE, AUTOCORRECT_DEFAULT_SERVER, AutocorrectIgnored,
    AutocorrectSettings, CodeHost, CommandText, ComposerText, CustomCommand, DeletedMessage, Gif,
    GifImage, GifProvider, HiddenRoom, PinnedRoom, RoomListSection, RuleText, SavedMessage,
    ServerUrl, SplitSettings, StoredTheme, Subscription, SubscriptionMatch, SubscriptionWord,
    THEME_BUNDLED, TextRule, ThemeImage, ThemeImageFormat, ThemeText, Username,
};
use core_api::{EventId, FeatureId, RoomId, UserId};

/// No feature on: an explicit off state (the user turned every default-on mod off).
pub fn none() -> BTreeSet<FeatureId> {
    BTreeSet::new()
}

/// The features on by default for a fresh account: Pinned rooms, room list sections, status
/// control, GIF picker and preload on hover.
pub fn default_on() -> BTreeSet<FeatureId> {
    [
        FeatureId::PinRooms,
        FeatureId::RoomListSections,
        FeatureId::StatusControl,
        FeatureId::GifPicker,
        FeatureId::PreloadOnHover,
    ]
    .into_iter()
    .collect()
}

/// Nine features on: hide rooms, pinned rooms, custom themes, clean URLs, anonymised uploads,
/// blur media, ghost mode, streamer mode and timed mutes.
pub fn some_enabled() -> BTreeSet<FeatureId> {
    [
        FeatureId::HideRoom,
        FeatureId::PinRooms,
        FeatureId::Themes,
        FeatureId::CleanUrls,
        FeatureId::AnonymiseUploads,
        FeatureId::BlurMedia,
        FeatureId::GhostMode,
        FeatureId::StreamerMode,
        FeatureId::TimedMute,
    ]
    .into_iter()
    .collect()
}

/// The features on for the hidden rooms pages: the HideRoom feature, so its page is listed.
pub fn hide_room_on() -> BTreeSet<FeatureId> {
    [FeatureId::HideRoom].into_iter().collect()
}

/// The features on for the room list sections page: the RoomListSections feature, so its page
/// is listed.
pub fn room_list_sections_on() -> BTreeSet<FeatureId> {
    [FeatureId::RoomListSections].into_iter().collect()
}

/// Two room list sections hidden: People and Latest.
pub fn sections_some_hidden() -> BTreeSet<RoomListSection> {
    [RoomListSection::People, RoomListSection::Latest]
        .into_iter()
        .collect()
}

/// No hidden room.
pub fn hidden_none() -> Vec<HiddenRoom> {
    Vec::new()
}

/// Three hidden rooms, in name order.
pub fn hidden_some() -> Vec<HiddenRoom> {
    [
        ("!archive:example.org", "Archive"),
        ("!random:example.org", "Random"),
        ("!team-offsite:example.org", "Team offsite"),
    ]
    .into_iter()
    .map(|(room, name)| hidden(room, name))
    .collect()
}

/// Twenty-five hidden rooms, every fifth one with a very long name.
pub fn hidden_long() -> Vec<HiddenRoom> {
    (1..=25)
        .map(|index| {
            let room = format!("!room{index:02}:example.org");
            let name = if index % 5 == 0 {
                format!(
                    "Quarterly planning with the extended working group, external partners and \
                     the regional sales teams, session {index:02}"
                )
            } else {
                format!("Room {index:02}")
            };
            hidden(&room, &name)
        })
        .collect()
}

fn hidden(room: &str, name: &str) -> HiddenRoom {
    HiddenRoom {
        room: RoomId::from(room),
        name: name.to_owned(),
    }
}

/// The features on for the pinned rooms pages: the PinRooms feature.
pub fn pin_rooms_on() -> BTreeSet<FeatureId> {
    [FeatureId::PinRooms].into_iter().collect()
}

/// No pinned room.
pub fn pinned_none() -> Vec<PinnedRoom> {
    Vec::new()
}

/// Three pinned rooms, in pin order: one without unread messages, one with unread messages, one
/// with mentions (its badge shows the mentions, not the unread count).
pub fn pinned_some() -> Vec<PinnedRoom> {
    vec![
        pinned("!general:example.org", "General", 0, 0),
        pinned("!design:example.org", "Design", 5, 0),
        pinned("!ops:example.org", "Ops alerts", 12, 2),
    ]
}

/// Twelve pinned rooms, "Room 01" to "Room 12"; room 07 has 1500 unread messages (badge 999+).
pub fn pinned_many() -> Vec<PinnedRoom> {
    (1..=12)
        .map(|index| {
            let room = format!("!room{index:02}:example.org");
            let name = format!("Room {index:02}");
            let unread = if index == 7 { 1500 } else { 0 };
            pinned(&room, &name, unread, 0)
        })
        .collect()
}

fn pinned(room: &str, name: &str, unread_count: u64, highlight_count: u64) -> PinnedRoom {
    PinnedRoom {
        room: RoomId::from(room),
        name: name.to_owned(),
        avatar: None,
        unread_count,
        highlight_count,
    }
}

/// The features on for the saved messages pages: the SaveMessage feature.
pub fn save_message_on() -> BTreeSet<FeatureId> {
    [FeatureId::SaveMessage].into_iter().collect()
}

/// No saved message.
pub fn saved_none() -> Vec<SavedMessage> {
    Vec::new()
}

/// Three saved messages, newest saved first. A search for "design" matches exactly the first
/// one (by its room) and the second one (by its body). The third one has several lines.
pub fn saved_some() -> Vec<SavedMessage> {
    vec![
        saved_message(
            "!design:example.org",
            "$moodboard",
            "Design",
            "@ines:example.org",
            "Ines",
            "Moodboard is ready for review",
            1_700_000_300_000,
        ),
        saved_message(
            "!general:example.org",
            "$final",
            "General",
            "@marc:example.org",
            "Marc",
            "Final design sent to the client",
            1_700_000_200_000,
        ),
        saved_message(
            "!ops:example.org",
            "$report",
            "Ops alerts",
            "@lea:example.org",
            "Léa",
            "Weekly report:\nbackups ran every night, with one retry on Tuesday.\n\nNext week: move the\narchive to the new bucket and check the restore procedure.",
            1_700_000_100_000,
        ),
    ]
}

fn saved_message(
    room: &str,
    event: &str,
    room_name: &str,
    sender: &str,
    sender_name: &str,
    body: &str,
    ts_ms: u64,
) -> SavedMessage {
    SavedMessage {
        room: RoomId::from(room),
        event: EventId::from(event),
        room_name: room_name.to_owned(),
        sender: UserId::from(sender),
        sender_name: sender_name.to_owned(),
        sender_avatar: None,
        ts_ms,
        body: body.to_owned(),
        formatted_body: None,
        saved_at_ms: ts_ms + 1_000,
    }
}

/// The features on for the message subscriptions pages: the MessageSubscriptions feature.
pub fn subscriptions_on() -> BTreeSet<FeatureId> {
    [FeatureId::MessageSubscriptions].into_iter().collect()
}

/// Three subscriptions, in creation order: "rust" in Design with 120 new matches (its badge
/// shows 120), "release" in General with 3 new matches, and "backup" in Ops alerts with none new.
pub fn subscriptions_some() -> Vec<Subscription> {
    vec![
        subscription(1, "!design:example.org", "Design", "rust", 7, 120, 120),
        subscription(2, "!general:example.org", "General", "release", 0, 4, 3),
        subscription(3, "!ops:example.org", "Ops alerts", "backup", 30, 1, 0),
    ]
}

fn subscription(
    id: u64,
    room: &str,
    room_name: &str,
    word: &str,
    days: u32,
    total: u32,
    new: u32,
) -> Subscription {
    Subscription {
        id,
        room: RoomId::from(room),
        room_name: room_name.to_owned(),
        word: SubscriptionWord(word.to_owned()),
        days,
        total,
        new,
    }
}

/// No match for a subscription.
pub fn subscription_matches_none() -> Vec<SubscriptionMatch> {
    Vec::new()
}

/// Three matches of the first subscription, in the order the core gives them (newest first).
/// The first one has no sender name, so its sender is shown by id. The second one has several
/// lines and a long body, which the page shows in full.
pub fn subscription_matches_some() -> Vec<SubscriptionMatch> {
    vec![
        subscription_match(
            "!design:example.org",
            "$rust3",
            "@ines:example.org",
            Some("Ines"),
            "Rust 1.90 is out, and the release notes mention the new borrow checker diagnostics.",
            1_700_000_300_000,
        ),
        subscription_match(
            "!design:example.org",
            "$rust2",
            "@marc:example.org",
            None,
            "Rust workshop notes:\nbring a laptop with the toolchain installed.\n\nWe will port the parser crate together, then review the error handling with the whole team, and agree on the naming of the public types before the end of the week.",
            1_700_000_200_000,
        ),
        subscription_match(
            "!design:example.org",
            "$rust1",
            "@lea:example.org",
            Some("Léa"),
            "rust is the answer for the new service",
            1_700_000_100_000,
        ),
    ]
}

fn subscription_match(
    room: &str,
    event: &str,
    sender: &str,
    sender_name: Option<&str>,
    body: &str,
    timestamp_ms: u64,
) -> SubscriptionMatch {
    SubscriptionMatch {
        event: EventId::from(event),
        room: RoomId::from(room),
        sender: UserId::from(sender),
        sender_name: sender_name.map(str::to_owned),
        body: body.to_owned(),
        timestamp_ms,
    }
}

/// The features on for the message logger pages: the MessageLogger feature, so its page is
/// listed and its overlay shows.
pub fn message_logger_on() -> BTreeSet<FeatureId> {
    [FeatureId::MessageLogger].into_iter().collect()
}

/// The limits the fake core stores for the message log: 2000 messages, 5000 characters each.
pub fn logger_limits() -> (u32, u32) {
    (2_000, 5_000)
}

/// Two deleted messages the logger kept, newest first. The first one, in `!ops`, has a long
/// body: the overlay draws it over its tile. The second one is in another room.
pub fn deleted_none() -> Vec<DeletedMessage> {
    Vec::new()
}

pub fn deleted_some() -> Vec<DeletedMessage> {
    vec![
        DeletedMessage {
            room: RoomId::from("!ops:example.org"),
            event: EventId::from("$deleted"),
            sender: UserId::from("@marc:example.org"),
            body:
                "Sorry, I sent the wrong file earlier. The corrected version of the design brief \
                   is attached below, with the colour notes from Monday and the revised timeline \
                   for the review on Friday."
                    .to_owned(),
            formatted_body: None,
            ts_ms: 1_700_000_300_000,
        },
        DeletedMessage {
            room: RoomId::from("!general:example.org"),
            event: EventId::from("$gone"),
            sender: UserId::from("@ines:example.org"),
            body: "See you at the review.".to_owned(),
            formatted_body: None,
            ts_ms: 1_700_000_200_000,
        },
    ]
}

/// The features on for the status pages: the StatusControl feature.
pub fn status_control_on() -> BTreeSet<FeatureId> {
    [FeatureId::StatusControl].into_iter().collect()
}

/// The features on for the status pages with the ghost mode: the StatusControl and GhostMode
/// features.
pub fn status_and_ghost_on() -> BTreeSet<FeatureId> {
    [FeatureId::StatusControl, FeatureId::GhostMode]
        .into_iter()
        .collect()
}

/// The features on for the GIF picker pages: the GifPicker feature.
pub fn gif_picker_on() -> BTreeSet<FeatureId> {
    [FeatureId::GifPicker].into_iter().collect()
}

/// No provider has a key stored.
pub fn gif_keys_none() -> Vec<GifProvider> {
    Vec::new()
}

/// Giphy has a key stored.
pub fn gif_keys_giphy() -> Vec<GifProvider> {
    vec![GifProvider::Giphy]
}

/// Three favourite GIFs, newest added first, with mixed aspect ratios and full file sizes.
pub fn gif_favourites() -> Vec<Gif> {
    vec![
        giphy_gif_sized("gf1", "Cat jumping", (320, 180), Some(1_258_291)),
        giphy_gif_sized("gf2", "Thumbs up", (200, 200), Some(412_000)),
        giphy_gif_sized("gf3", "Applause", (180, 320), Some(980_000)),
    ]
}

/// The six GIFs a search for "cat" finds, in the order Giphy gave them, with mixed aspect ratios
/// and file sizes (one without a reported size).
pub fn gif_search_hits() -> Vec<Gif> {
    [
        ("gf1", "Cat jumping", (320, 180), Some(1_258_291)),
        ("s2", "Cat wash", (200, 200), Some(512_000)),
        ("s3", "Sleepy cat", (180, 320), Some(980_000)),
        ("s4", "Cat typing", (300, 120), None),
        ("s5", "Cat dance", (240, 180), Some(1_500_000)),
        ("s6", "", (160, 90), Some(64_000)),
    ]
    .into_iter()
    .map(|(id, title, (width, height), size)| giphy_gif_sized(id, title, (width, height), size))
    .collect()
}

/// The three GIFs a urGIF search for "cat" finds (keyless provider), the full GIF also used as
/// the preview since its inline preview is a `data:` URL.
pub fn urgif_search_hits() -> Vec<Gif> {
    [
        ("ug1", "cat, typing", (320, 180)),
        ("ug2", "cat, surprised", (200, 200)),
        ("ug3", "cat, sleepy", (180, 320)),
    ]
    .into_iter()
    .map(|(id, title, (width, height))| {
        let image = GifImage {
            url: format!("https://share.urgif.com/{id}.gif"),
            width,
            height,
            mime: "image/gif".to_owned(),
            size_bytes: None,
        };
        Gif {
            provider: GifProvider::UrGif,
            id: id.to_owned(),
            title: title.to_owned(),
            preview: image.clone(),
            full: image,
        }
    })
    .collect()
}

/// Four Imgflip static image memes (keyless provider), mixed JPEG and PNG with their real sizes.
pub fn imgflip_memes() -> Vec<Gif> {
    [
        (
            "181913649",
            "Drake Hotline Bling",
            "30b1gx.jpg",
            (1200, 1200),
            "image/jpeg",
        ),
        (
            "112126428",
            "Distracted Boyfriend",
            "1ur9b0.jpg",
            (1200, 800),
            "image/jpeg",
        ),
        (
            "252600902",
            "Always Has Been",
            "46e43q.png",
            (960, 540),
            "image/png",
        ),
        (
            "222403160",
            "Bernie I Am Once Again Asking For Your Support",
            "3oevdk.jpg",
            (750, 750),
            "image/jpeg",
        ),
    ]
    .into_iter()
    .map(|(id, name, file, (width, height), mime)| {
        let image = GifImage {
            url: format!("https://i.imgflip.com/{file}"),
            width,
            height,
            mime: mime.to_owned(),
            size_bytes: None,
        };
        Gif {
            provider: GifProvider::Imgflip,
            id: id.to_owned(),
            title: name.to_owned(),
            preview: image.clone(),
            full: image,
        }
    })
    .collect()
}

/// The features on for the Autocorrect settings page: the Autocorrect feature.
pub fn autocorrect_on() -> BTreeSet<FeatureId> {
    [FeatureId::Autocorrect].into_iter().collect()
}

/// The settings of a fresh account: the default server and language, no user name, no key, no
/// rule disabled and no match ignored.
pub fn autocorrect_defaults() -> AutocorrectSettings {
    AutocorrectSettings {
        server_url: ServerUrl(AUTOCORRECT_DEFAULT_SERVER.to_owned()),
        language: AUTOCORRECT_DEFAULT_LANGUAGE.to_owned(),
        username: Username(String::new()),
        native_spellcheck_off: false,
        has_api_key: false,
        ignored: Vec::new(),
        disabled_rules: Vec::new(),
    }
}

/// The defaults, with a user name and an API key stored in the keyring.
pub fn autocorrect_with_key() -> AutocorrectSettings {
    AutocorrectSettings {
        username: Username("marc".to_owned()),
        has_api_key: true,
        ..autocorrect_defaults()
    }
}

/// A hosted server, French, the native spellcheck off, two rules disabled and two matches
/// ignored. The lists are sorted, as the core gives them.
pub fn autocorrect_disabled_rules() -> AutocorrectSettings {
    AutocorrectSettings {
        server_url: ServerUrl("https://languagetool.example.org".to_owned()),
        language: "fr".to_owned(),
        native_spellcheck_off: true,
        disabled_rules: vec![
            "COMMA_PARENTHESIS_WHITESPACE".to_owned(),
            "WHITESPACE_RULE".to_owned(),
        ],
        ignored: vec![
            autocorrect_ignored("MORFOLOGIK_RULE_FR_FR", "gaz"),
            autocorrect_ignored("UPPERCASE_SENTENCE_START", "bonjour"),
        ],
        ..autocorrect_with_key()
    }
}

/// Long values: a long server address and user name, and twelve ignored matches and disabled
/// rules.
pub fn autocorrect_long() -> AutocorrectSettings {
    AutocorrectSettings {
        server_url: ServerUrl(
            "https://languagetool.internal.example.org/a/very/long/address/of/a/server/that/keeps/\
             going/past/the/width/of/the/settings/form"
                .to_owned(),
        ),
        username: Username("marc.guerin.from.the.platform.team@example.org".to_owned()),
        ignored: (1..=12)
            .map(|index| {
                autocorrect_ignored(
                    &format!("RULE_NUMBER_{index:02}"),
                    &format!("ignored word {index:02}"),
                )
            })
            .collect(),
        disabled_rules: (1..=12)
            .map(|index| format!("DISABLED_RULE_{index:02}"))
            .collect(),
        ..autocorrect_with_key()
    }
}

fn autocorrect_ignored(rule: &str, text: &str) -> AutocorrectIgnored {
    AutocorrectIgnored {
        rule: rule.to_owned(),
        text: ComposerText(text.to_owned()),
    }
}

/// The Themes feature on, and nothing else.
pub fn themes_on() -> BTreeSet<FeatureId> {
    [FeatureId::Themes].into_iter().collect()
}

/// The TextReplace feature on, and nothing else.
pub fn text_replace_on() -> BTreeSet<FeatureId> {
    [FeatureId::TextReplace].into_iter().collect()
}

/// The SplitLongMessages feature on, and nothing else.
pub fn split_long_messages_on() -> BTreeSet<FeatureId> {
    [FeatureId::SplitLongMessages].into_iter().collect()
}

/// The CustomCommands feature on, and nothing else.
pub fn custom_commands_on() -> BTreeSet<FeatureId> {
    [FeatureId::CustomCommands].into_iter().collect()
}

/// Three custom commands: one sending at once, one inserting, one with placeholders.
pub fn custom_commands() -> Vec<CustomCommand> {
    vec![
        CustomCommand {
            id: 1,
            name: "greet".to_owned(),
            expansion: CommandText("Hi {args}, welcome to {room}!".to_owned()),
            send_immediately: true,
        },
        CustomCommand {
            id: 2,
            name: "note".to_owned(),
            expansion: CommandText("Note: {args} ({date})".to_owned()),
            send_immediately: false,
        },
    ]
}

/// Stored Split long messages settings: Discord's 2000 characters, formatting kept, counter off.
pub fn split_settings() -> SplitSettings {
    SplitSettings {
        max_chars: 2000,
        keep_formatting: true,
        show_counter: false,
    }
}

/// Three text rules in list order: a plain rule on, a regular expression on, and a plain rule off.
pub fn text_rules() -> Vec<TextRule> {
    vec![
        text_rule(1, "teh", "the", false, true),
        text_rule(2, r"\bfoo\b", "bar", true, true),
        text_rule(3, "btw", "by the way", false, false),
    ]
}

fn text_rule(id: u64, pattern: &str, replacement: &str, regex: bool, enabled: bool) -> TextRule {
    TextRule {
        id,
        pattern: RuleText(pattern.to_owned()),
        replacement: RuleText(replacement.to_owned()),
        regex,
        enabled,
    }
}

/// The BlurMedia feature on, and nothing else.
pub fn blur_media_on() -> BTreeSet<FeatureId> {
    [FeatureId::BlurMedia].into_iter().collect()
}

/// The PlaybackSpeed feature on, and nothing else.
pub fn playback_speed_on() -> BTreeSet<FeatureId> {
    [FeatureId::PlaybackSpeed].into_iter().collect()
}

/// The CustomNotificationSounds feature on, and nothing else.
pub fn notification_sounds_on() -> BTreeSet<FeatureId> {
    [FeatureId::CustomNotificationSounds].into_iter().collect()
}

/// The PreloadOnHover feature on, and nothing else.
pub fn preload_on_hover_on() -> BTreeSet<FeatureId> {
    [FeatureId::PreloadOnHover].into_iter().collect()
}

/// A user theme of the account, as the core stores it: its text is the JSON of the theme.
fn user_theme(id: &str, name: &str, enabled: bool, json: &str) -> StoredTheme {
    StoredTheme {
        id: id.to_owned(),
        name: name.to_owned(),
        enabled,
        bundled: false,
        json: ThemeText(json.to_owned()),
        background: None,
    }
}

/// The three bundled themes, none enabled: the list of an account that has not chosen one.
pub fn themes_defaults() -> Vec<StoredTheme> {
    THEME_BUNDLED
        .iter()
        .map(|(id, name)| StoredTheme {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
            enabled: false,
            bundled: true,
            json: ThemeText(String::new()),
            background: None,
        })
        .collect()
}

/// The three bundled themes, with the bundled theme `id` on and the two others off: the list of an
/// account that applies one of them (a bundled theme is stored without its text).
pub fn bundled_theme_on(id: &str) -> Vec<StoredTheme> {
    let mut themes = themes_defaults();
    for theme in &mut themes {
        theme.enabled = theme.id == id;
    }
    themes
}

/// The bundled OLED theme on, then a user theme with a gradient on, then a user theme off.
pub fn themes_enabled() -> Vec<StoredTheme> {
    let mut themes = themes_defaults();
    themes[0].enabled = true;
    themes.push(user_theme(
        "user-ocean",
        "Ocean",
        true,
        r##"{"id":"user-ocean","name":"Ocean","author":"Gallery","description":"A deep blue canvas with a gradient.","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#0b2"},{"token":"cpd-color-text-primary","value":"#eef"}],"background":{"Gradient":{"from":"#0b2","to":"#136"}}}"##,
    ));
    themes.push(user_theme(
        "user-mono",
        "Mono",
        false,
        r##"{"id":"user-mono","name":"Mono","overrides":[{"token":"cpd-color-bg-subtle-primary","value":"#eee"}]}"##,
    ));
    themes
}

/// A picture as the theme editor reads it: a sunset, drawn for the gallery.
pub fn picture() -> Option<ui::theme::custom::image::EditorPicture> {
    ui::theme::custom::image::picture_of(include_bytes!("sunset.png")).ok()
}

/// The theme made from a picture, as the image import hands it to the Themes mod: a palette named
/// `Dusk`, and a background that is only a JPEG signature (the page never decodes it).
pub fn image_prepared() -> ui::theme::custom::image::Prepared {
    let token = |token: &str, value: &str| ui::theme::custom::TokenOverride {
        token: token.to_owned(),
        value: value.to_owned(),
    };
    ui::theme::custom::image::Prepared {
        theme: ui::theme::custom::CustomTheme {
            id: String::new(),
            name: "Dusk".to_owned(),
            author: String::new(),
            description: String::new(),
            overrides: vec![
                token("cpd-color-bg-canvas-default", "#112"),
                token("cpd-color-bg-subtle-primary", "#225"),
                token("cpd-color-text-primary", "#fec"),
            ],
            background: None,
            glass: true,
            blurred_background: true,
            recipe: None,
        },
        background: ThemeImage {
            bytes: std::sync::Arc::new(vec![0xff, 0xd8, 0xff]),
            format: ThemeImageFormat::Jpeg,
        },
    }
}

/// The bundled themes, then twelve user themes with long names, every other one on.
pub fn themes_long() -> Vec<StoredTheme> {
    let mut themes = themes_defaults();
    for index in 0..12 {
        let name = format!(
            "Theme {index} with a long name, to check how the row of the list wraps when the name runs on"
        );
        let json = format!(
            r##"{{"id":"user-{index}","name":"{name}","overrides":[{{"token":"cpd-color-bg-canvas-default","value":"#1a2b{index:02}"}}]}}"##
        );
        themes.push(user_theme(
            &format!("user-{index}"),
            &name,
            index % 2 == 0,
            &json,
        ));
    }
    themes
}

/// A Giphy GIF with a preview and a full image on `media.giphy.com`, at `size` pixels and with
/// `size_bytes` for the full image. An empty title is kept as it is: the picker names such a GIF
/// "GIF".
fn giphy_gif_sized(
    id: &str,
    title: &str,
    (width, height): (u32, u32),
    size_bytes: Option<u64>,
) -> Gif {
    let full_width = 480;
    let full_height =
        (u64::from(full_width) * u64::from(height.max(1)) / u64::from(width.max(1))).max(1) as u32;
    Gif {
        provider: GifProvider::Giphy,
        id: id.to_owned(),
        title: title.to_owned(),
        preview: GifImage {
            url: format!("https://media.giphy.com/media/{id}/200w.gif"),
            width,
            height,
            mime: "image/gif".to_owned(),
            size_bytes: None,
        },
        full: GifImage {
            url: format!("https://media.giphy.com/media/{id}/giphy.gif"),
            width: full_width,
            height: full_height,
            mime: "image/gif".to_owned(),
            size_bytes,
        },
    }
}

/// The UserNotes feature on, and nothing else.
pub fn user_notes_on() -> BTreeSet<FeatureId> {
    [FeatureId::UserNotes].into_iter().collect()
}

/// The features on for the Code link previews settings page: the CodeLinkPreviews feature.
pub fn code_previews_on() -> BTreeSet<FeatureId> {
    [FeatureId::CodeLinkPreviews].into_iter().collect()
}

/// The settings hosts of a new account: the two built-in hosts, no token.
pub fn code_preview_hosts_default() -> Vec<CodeHost> {
    vec![
        CodeHost {
            host: "github.com".to_owned(),
            built_in: true,
            has_token: false,
        },
        CodeHost {
            host: "gitlab.com".to_owned(),
            built_in: true,
            has_token: false,
        },
    ]
}

/// The hosts with a token on GitHub and a custom self-hosted GitLab.
pub fn code_preview_hosts_custom() -> Vec<CodeHost> {
    vec![
        CodeHost {
            host: "github.com".to_owned(),
            built_in: true,
            has_token: true,
        },
        CodeHost {
            host: "gitlab.com".to_owned(),
            built_in: true,
            has_token: false,
        },
        CodeHost {
            host: "gitlab.example.org".to_owned(),
            built_in: false,
            has_token: true,
        },
    ]
}
