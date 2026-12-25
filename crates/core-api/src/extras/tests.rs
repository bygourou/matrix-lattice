use super::*;

#[test]
fn a_theme_text_debug_shows_only_its_length() {
    let text = ThemeText("body { color: red; }".to_owned());
    let line = format!("{text:?}");
    assert!(!line.contains("color"), "{line}");
    assert!(line.contains("len: 20"), "{line}");
}

#[test]
fn a_theme_url_debug_shows_only_the_host() {
    let url = ThemeUrl("https://themes.example.org/oled.json?token=secret".to_owned());
    let line = format!("{url:?}");
    assert!(line.contains("themes.example.org"), "{line}");
    assert!(!line.contains("token"), "{line}");
    assert!(!line.contains("oled.json"), "{line}");
}

#[test]
fn a_stored_theme_debug_does_not_show_the_text() {
    let theme = StoredTheme {
        id: "0123456789abcdef".to_owned(),
        name: "Mine".to_owned(),
        enabled: true,
        bundled: false,
        json: ThemeText("secret-css-body".to_owned()),
        background: None,
    };
    let line = format!("{theme:?}");
    assert!(!line.contains("secret-css-body"), "{line}");
    assert!(line.contains("len: 15"), "{line}");
}

#[test]
fn a_stored_theme_debug_does_not_show_the_background_path() {
    let theme = StoredTheme {
        id: "0123456789abcdef".to_owned(),
        name: "Mine".to_owned(),
        enabled: true,
        bundled: false,
        json: ThemeText("body {}".to_owned()),
        background: Some(PathBuf::from("/home/someone/private/0123456789abcdef.png")),
    };
    let line = format!("{theme:?}");
    assert!(!line.contains("private"), "{line}");
    assert!(line.contains("has_background: true"), "{line}");
}

#[test]
fn a_theme_image_debug_shows_the_format_and_size_only() {
    let image = ThemeImage {
        bytes: Arc::new(vec![0x89, b'P', b'N', b'G', 1, 2, 3]),
        format: ThemeImageFormat::Png,
    };
    let line = format!("{image:?}");
    assert!(line.contains("Png"), "{line}");
    assert!(line.contains("len: 7"), "{line}");
    assert!(!line.contains("137"), "{line}");
}

#[test]
fn bundled_ids_are_recognised() {
    assert!(is_bundled_theme("bundled:oled"));
    assert!(!is_bundled_theme("0123456789abcdef"));
    assert!(!is_bundled_theme("bundled:unknown"));
}

#[test]
fn a_logged_key_command_does_not_show_the_key() {
    let command = ExtrasCmd::SetGifKey {
        request: RequestId::next(),
        provider: GifProvider::Giphy,
        key: Some(Secret("abc".to_owned())),
    };
    let line = format!("{command:?}");
    assert!(!line.contains("abc"), "{line}");
    assert!(line.contains("<redacted>"), "{line}");
}

#[test]
fn a_deleted_message_debug_does_not_show_the_body() {
    let message = DeletedMessage {
        room: RoomId::from("!room:example.org"),
        event: EventId::from("$event:example.org"),
        sender: UserId::from("@alice:example.org"),
        body: "secret words".to_owned(),
        formatted_body: Some("<b>secret words</b>".to_owned()),
        ts_ms: 1,
    };
    let line = format!("{message:?}");
    assert!(!line.contains("secret"), "{line}");
    assert!(line.contains("body_len: 12"), "{line}");
}

#[test]
fn a_subscription_debug_does_not_show_the_word() {
    let subscription = Subscription {
        id: 3,
        room: RoomId::from("!room:example.org"),
        room_name: "Room".to_owned(),
        word: SubscriptionWord("secretword".to_owned()),
        days: 7,
        total: 2,
        new: 1,
    };
    let line = format!("{subscription:?}");
    assert!(!line.contains("secretword"), "{line}");
    assert!(line.contains("word_len: 10"), "{line}");
}

#[test]
fn a_subscription_word_debug_is_redacted() {
    let word = SubscriptionWord("secretword".to_owned());
    assert_eq!(format!("{word:?}"), "<redacted>");
    let command = ExtrasCmd::AddSubscription {
        request: RequestId::next(),
        room: RoomId::from("!room:example.org"),
        word,
        days: 7,
    };
    let line = format!("{command:?}");
    assert!(!line.contains("secretword"), "{line}");
}

#[test]
fn a_text_rule_debug_does_not_show_the_texts() {
    let rule = TextRule {
        id: 4,
        pattern: RuleText("secretpattern".to_owned()),
        replacement: RuleText("secretreplace".to_owned()),
        regex: true,
        enabled: false,
    };
    let line = format!("{rule:?}");
    assert!(!line.contains("secret"), "{line}");
    assert!(line.contains("pattern_len: 13"), "{line}");
    assert!(line.contains("replacement_len: 13"), "{line}");
    let command = TextReplaceCmd::Add {
        request: RequestId::next(),
        pattern: RuleText("secretpattern".to_owned()),
        replacement: RuleText("secretreplace".to_owned()),
        regex: false,
    };
    let line = format!("{command:?}");
    assert!(!line.contains("secret"), "{line}");
    assert!(line.contains("<redacted>"), "{line}");
}

#[test]
fn a_subscription_match_debug_does_not_show_the_body() {
    let found = SubscriptionMatch {
        event: EventId::from("$event:example.org"),
        room: RoomId::from("!room:example.org"),
        sender: UserId::from("@alice:example.org"),
        sender_name: Some("Alice".to_owned()),
        body: "secret words".to_owned(),
        timestamp_ms: 1,
    };
    let line = format!("{found:?}");
    assert!(!line.contains("secret"), "{line}");
    assert!(line.contains("body_len: 12"), "{line}");
    assert!(line.contains("has_sender_name: true"), "{line}");
}

#[test]
fn a_check_text_command_does_not_show_the_text() {
    let command = ExtrasCmd::CheckText {
        request: RequestId::next(),
        text: ComposerText("my secret draft".to_owned()),
    };
    let line = format!("{command:?}");
    assert!(!line.contains("secret"), "{line}");
    assert!(line.contains("<redacted>"), "{line}");
}

#[test]
fn an_ignored_match_debug_does_not_show_the_text() {
    let ignored = AutocorrectIgnored {
        rule: "MORFOLOGIK_RULE_EN_US".to_owned(),
        text: ComposerText("secretword".to_owned()),
    };
    let line = format!("{ignored:?}");
    assert!(!line.contains("secretword"), "{line}");
    assert!(line.contains("MORFOLOGIK_RULE_EN_US"), "{line}");
}

#[test]
fn a_server_url_debug_shows_only_scheme_and_host() {
    let url = ServerUrl(
        "https://alice:secretpw@lt.example.org:8443/v2/secretpath?k=secretkey".to_owned(),
    );
    let line = format!("{url:?}");
    assert_eq!(line, "ServerUrl(https://lt.example.org:8443)");
    assert!(!line.contains("alice"), "{line}");
    assert!(!line.contains("secret"), "{line}");
}

#[test]
fn a_username_debug_shows_only_its_length() {
    let name = Username("alice secret".to_owned());
    let line = format!("{name:?}");
    assert_eq!(line, "Username(<12 chars>)");
    assert!(!line.contains("alice"), "{line}");
}

#[test]
fn an_autocorrect_match_debug_shows_no_message_or_replacement() {
    let found = AutocorrectMatch {
        start: 4,
        end: 7,
        kind: AutocorrectKind::Spelling,
        rule: "MORFOLOGIK_RULE_EN_US".to_owned(),
        message: "secret explanation".to_owned(),
        replacements: vec!["secretfix".to_owned()],
    };
    let line = format!("{found:?}");
    assert!(!line.contains("secret"), "{line}");
    assert!(line.contains("replacements: 1"), "{line}");
}

#[test]
fn mod_choice_keys_and_values() {
    for choice in ModChoice::ALL {
        assert_eq!(ModChoice::from_key(choice.key()), Some(choice));
        assert!(choice.values().contains(&choice.default_value()));
    }
    assert_eq!(ModChoice::from_key("blur-media-mode"), None);
}

#[test]
fn preload_aggressiveness_keys_round_trip() {
    assert_eq!(
        PreloadAggressiveness::default(),
        PreloadAggressiveness::Balanced
    );
    for level in PreloadAggressiveness::ALL {
        assert_eq!(PreloadAggressiveness::from_key(level.key()), Some(level));
        assert!(
            ModChoice::PreloadOnHoverAggressiveness
                .values()
                .contains(&level.key())
        );
    }
    assert_eq!(PreloadAggressiveness::from_key("turbo"), None);
}

#[test]
fn status_mode_keys_round_trip() {
    assert_eq!(StatusMode::default(), StatusMode::Automatic);
    for mode in StatusMode::ALL {
        assert_eq!(StatusMode::from_key(mode.key()), Some(mode));
    }
    assert_eq!(StatusMode::from_key("invisible"), None);
}

#[test]
fn gif_provider_keys_and_serde_stay_compatible() {
    // Stored keys, old and new, round-trip.
    for (key, provider) in [
        ("giphy", GifProvider::Giphy),
        ("klipy", GifProvider::Klipy),
        ("urgif", GifProvider::UrGif),
        ("imgflip", GifProvider::Imgflip),
        ("wikimedia", GifProvider::Wikimedia),
    ] {
        assert_eq!(provider.key(), key);
        assert_eq!(GifProvider::from_key(key), Some(provider));
    }
    assert_eq!(GifProvider::from_key("tenor"), None);

    // Providers stored serially by an earlier build keep their names.
    assert_eq!(
        serde_json::from_str::<GifProvider>("\"Giphy\"").unwrap(),
        GifProvider::Giphy
    );
    assert_eq!(
        serde_json::from_str::<GifProvider>("\"Klipy\"").unwrap(),
        GifProvider::Klipy
    );
    for provider in [
        GifProvider::UrGif,
        GifProvider::Imgflip,
        GifProvider::Wikimedia,
    ] {
        let encoded = serde_json::to_string(&provider).unwrap();
        assert_eq!(
            serde_json::from_str::<GifProvider>(&encoded).unwrap(),
            provider
        );
    }

    // A favourite stored by an earlier build (two providers, no new fields) still deserializes.
    let old = serde_json::json!({
        "provider": "Klipy",
        "id": "gif-1",
        "title": "Cat",
        "preview": {
            "url": "https://media.klipy.com/a.webp",
            "width": 160,
            "height": 90,
            "mime": "image/webp"
        },
        "full": {
            "url": "https://media.klipy.com/a.gif",
            "width": 480,
            "height": 270,
            "mime": "image/gif"
        }
    });
    let gif: Gif = serde_json::from_value(old).unwrap();
    assert_eq!(gif.provider, GifProvider::Klipy);
    assert_eq!(gif.id, "gif-1");
    assert_eq!(gif.full.mime, "image/gif");
}

#[test]
fn only_giphy_and_klipy_need_a_key() {
    for provider in GifProvider::ALL {
        assert_eq!(
            provider.needs_key(),
            matches!(provider, GifProvider::Giphy | GifProvider::Klipy),
            "{provider:?}"
        );
    }
}

#[test]
fn a_custom_command_debug_does_not_show_the_expansion() {
    let command = CustomCommand {
        id: 2,
        name: "greet".to_owned(),
        expansion: CommandText("secret expansion".to_owned()),
        send_immediately: true,
    };
    let line = format!("{command:?}");
    assert!(!line.contains("secret expansion"), "{line}");
    assert!(line.contains("expansion_len: 16"), "{line}");
    assert!(is_builtin_command("/ME"));
    assert!(!is_builtin_command("greet"));
}

/// The features as they are stored by the released builds: the serde name, the key on disk, the
/// default and the translation key of the name. A row never changes; a new feature adds one.
const STORED_FEATURES: [(&str, &str, bool, &str); 26] = [
    ("HideRoom", "hide-room", false, "w10-feature-hide-room"),
    ("PinRooms", "pin-rooms", true, "w10-feature-pin-rooms"),
    (
        "RoomListSections",
        "room-list-sections",
        true,
        "w10-feature-room-list-sections",
    ),
    (
        "StatusControl",
        "status-control",
        true,
        "w10-feature-status-control",
    ),
    (
        "UserStatus",
        "user-status",
        false,
        "w10-feature-user-status",
    ),
    (
        "MessageLogger",
        "message-logger",
        false,
        "w10-feature-message-logger",
    ),
    (
        "SaveMessage",
        "save-message",
        false,
        "w10-feature-save-message",
    ),
    (
        "MessageSubscriptions",
        "message-subscriptions",
        false,
        "w10-feature-message-subscriptions",
    ),
    ("GifPicker", "gif-picker", true, "w10-feature-gif-picker"),
    (
        "Autocorrect",
        "autocorrect",
        false,
        "w10-feature-autocorrect",
    ),
    ("Themes", "themes", false, "w10-feature-themes"),
    ("CleanUrls", "clean-urls", false, "w10-feature-clean-urls"),
    (
        "AnonymiseUploads",
        "anonymise-uploads",
        false,
        "w10-feature-anonymise-uploads",
    ),
    ("BlurMedia", "blur-media", false, "w10-feature-blur-media"),
    ("GhostMode", "ghost-mode", false, "w10-feature-ghost-mode"),
    (
        "StreamerMode",
        "streamer-mode",
        false,
        "w10-feature-streamer-mode",
    ),
    ("TimedMute", "timed-mute", false, "w10-feature-timed-mute"),
    (
        "TextReplace",
        "text-replace",
        false,
        "w10-feature-text-replace",
    ),
    (
        "MessageLinkPreviews",
        "message-link-previews",
        false,
        "w10-feature-message-link-previews",
    ),
    (
        "PreloadOnHover",
        "preload-on-hover",
        true,
        "w10-feature-preload-on-hover",
    ),
    (
        "SplitLongMessages",
        "split-long-messages",
        false,
        "w11-feature-split-long-messages",
    ),
    (
        "CustomCommands",
        "custom-commands",
        false,
        "w11-feature-custom-commands",
    ),
    (
        "PlaybackSpeed",
        "playback-speed",
        false,
        "w10-feature-playback-speed",
    ),
    (
        "CustomNotificationSounds",
        "custom-notification-sounds",
        false,
        "w10-feature-notification-sounds",
    ),
    ("UserNotes", "user-notes", false, "w10-feature-user-notes"),
    (
        "CodeLinkPreviews",
        "code-link-previews",
        false,
        "w10-feature-code-link-previews",
    ),
];

#[test]
fn stored_features_keep_their_keys_names_and_defaults() {
    let features = FeatureId::ALL.into_iter().take(STORED_FEATURES.len());
    for (feature, (variant, key, default, name)) in features.zip(STORED_FEATURES) {
        assert_eq!(format!("{feature:?}"), variant);
        assert_eq!(serde_json::to_value(feature).unwrap(), variant);
        assert_eq!(feature.key(), key);
        assert_eq!(feature.default_enabled(), default, "{key}");
        assert_eq!(feature.name_key(), name);
        assert_eq!(feature.description_key(), format!("{name}-description"));
    }
    assert!(FeatureId::ALL.len() >= STORED_FEATURES.len());
}

#[test]
fn feature_keys_are_unique_and_new_mods_are_off_by_default() {
    let keys: std::collections::BTreeSet<&str> =
        FeatureId::ALL.into_iter().map(FeatureId::key).collect();
    assert_eq!(keys.len(), FeatureId::ALL.len());
    for feature in FeatureId::ALL {
        assert_eq!(FeatureId::from_key(feature.key()), Some(feature));
    }
    for feature in FeatureId::ALL.into_iter().skip(STORED_FEATURES.len()) {
        assert!(!feature.default_enabled(), "{feature:?}");
        assert_eq!(feature.name_key(), format!("mod-{}", feature.key()));
    }
}
