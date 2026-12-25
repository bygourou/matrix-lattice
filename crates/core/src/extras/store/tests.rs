use super::*;
use crate::api::extras::GifImage;
use crate::test_util::MemorySecrets;

const KEY: &str = "correct-horse-battery";

/// The `user_version` of an open store.
fn schema_version(store: &ExtrasStore) -> i64 {
    store
        .with_conn(|conn| conn.pragma_query_value(None, "user_version", |row| row.get(0)))
        .unwrap()
}

/// The features on by default, in [`FeatureId::ALL`] order.
fn defaults() -> Vec<FeatureId> {
    FeatureId::ALL
        .into_iter()
        .filter(|feature| feature.default_enabled())
        .collect()
}

#[test]
fn open_migrates_new_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(schema_version(&store), 16);
}

#[test]
fn open_refuses_store_from_newer_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .with_conn(|conn| conn.pragma_update(None, "user_version", 99))
        .unwrap();
    drop(store);

    let err = ExtrasStore::open(&path, KEY).err();

    assert!(
        matches!(err, Some(ExtrasError::Unreadable(_))),
        "newer schema was not refused: {err:?}"
    );
}

#[test]
fn store_file_is_encrypted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store.set_feature(FeatureId::Themes, true).unwrap();
    drop(store);

    let head = fs::read(&path).unwrap();

    assert_ne!(head.get(..16), Some(&b"SQLite format 3\0"[..]));
}

#[test]
fn open_fails_with_wrong_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    drop(ExtrasStore::open(&path, KEY).unwrap());

    let err = ExtrasStore::open(&path, "another-passphrase").err();

    assert!(
        matches!(err, Some(ExtrasError::Unreadable(_))),
        "wrong key was not reported as unreadable: {err:?}"
    );
}

#[test]
fn set_feature_round_trips_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store.set_feature(FeatureId::PinRooms, true).unwrap();
    store.set_feature(FeatureId::Themes, true).unwrap();
    store.set_feature(FeatureId::Themes, false).unwrap();
    drop(store);

    let reopened = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(reopened.enabled_features().unwrap(), defaults());
}

#[test]
fn explicit_choice_overrides_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

    assert!(
        store
            .enabled_features()
            .unwrap()
            .contains(&FeatureId::GifPicker)
    );
    store.set_feature(FeatureId::GifPicker, false).unwrap();
    store.set_feature(FeatureId::HideRoom, true).unwrap();

    let enabled = store.enabled_features().unwrap();
    assert!(!enabled.contains(&FeatureId::GifPicker));
    assert!(enabled.contains(&FeatureId::HideRoom));
    assert!(enabled.contains(&FeatureId::PinRooms));
}

#[test]
fn enabled_features_ignores_unknown_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store.set_feature(FeatureId::Themes, true).unwrap();
    store.set_feature(FeatureId::GifPicker, true).unwrap();
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO features (id, enabled) VALUES ('removed-mod', 1)",
                [],
            )
        })
        .unwrap();

    let enabled = store.enabled_features().unwrap();

    // Known keys only, in ALL order (GifPicker comes before Themes).
    let mut expected = defaults();
    expected.insert(
        expected
            .iter()
            .position(|feature| *feature == FeatureId::PreloadOnHover)
            .unwrap_or(expected.len()),
        FeatureId::Themes,
    );
    assert_eq!(enabled, expected);
}

#[test]
fn passphrase_is_created_once() {
    let secrets = MemorySecrets::default();

    let first = passphrase(&secrets, "@alice:example.org", false).unwrap();
    let second = passphrase(&secrets, "@alice:example.org", false).unwrap();

    assert!(!first.is_empty());
    assert_eq!(first, second);
}

#[test]
fn passphrase_missing_for_existing_store_is_refused() {
    let secrets = MemorySecrets::default();

    let result = passphrase(&secrets, "@alice:example.org", true);

    assert!(
        matches!(result, Err(ExtrasError::KeyMissing)),
        "a new passphrase was minted for an existing store"
    );
    assert_eq!(
        secrets.get("@alice:example.org/extras-passphrase").unwrap(),
        None,
        "a passphrase was written"
    );
}

#[test]
fn hide_room_again_updates_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let room = RoomId::from("!general:example.org");

    store.hide_room(&room, "General").unwrap();
    store.hide_room(&room, "Renamed").unwrap();

    assert_eq!(
        store.hidden_rooms().unwrap(),
        vec![HiddenRoom {
            room,
            name: "Renamed".to_owned(),
        }]
    );
}

#[test]
fn migration_v1_to_v2_keeps_features() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the first version: the features table only.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO features (id, enabled) VALUES (?1, 1)",
            params![FeatureId::PinRooms.key()],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(store.enabled_features().unwrap(), defaults());
    let room = RoomId::from("!general:example.org");
    store.hide_room(&room, "General").unwrap();
    assert_eq!(store.hidden_rooms().unwrap().len(), 1);
}

#[test]
fn migration_v2_to_v3_keeps_hidden_rooms() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the second version: the features and hidden rooms tables.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute_batch(MIGRATIONS[1]).unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
        conn.execute(
            "INSERT INTO hidden_rooms (room_id, name, hidden_at) VALUES (?1, 'General', 0)",
            params!["!general:example.org"],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(
        store.hidden_rooms().unwrap(),
        vec![HiddenRoom {
            room: RoomId::from("!general:example.org"),
            name: "General".to_owned(),
        }]
    );
    assert!(store.pinned_rooms().unwrap().is_empty());
    store.pin_room(&RoomId::from("!a:example.org")).unwrap();
    assert_eq!(store.pinned_rooms().unwrap().len(), 1);
}

#[test]
fn migration_v3_to_v4_keeps_pinned_rooms() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the third version: the features, hidden and pinned rooms tables.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute_batch(MIGRATIONS[1]).unwrap();
        conn.execute_batch(MIGRATIONS[2]).unwrap();
        conn.pragma_update(None, "user_version", 3).unwrap();
        conn.execute(
            "INSERT INTO pinned_rooms (room_id, position) VALUES ('!a:example.org', 0)",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(
        store.pinned_rooms().unwrap(),
        vec![RoomId::from("!a:example.org")]
    );
    assert!(store.hidden_sections().unwrap().is_empty());
    store
        .set_section_visible(RoomListSection::Unreads, false)
        .unwrap();
    assert_eq!(
        store.hidden_sections().unwrap(),
        vec![RoomListSection::Unreads]
    );
}

#[test]
fn migration_v4_to_v5_keeps_hidden_sections() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the fourth version: every table but saved messages.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..4] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 4).unwrap();
        conn.execute(
            "INSERT INTO hidden_sections (section) VALUES ('unreads')",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(
        store.hidden_sections().unwrap(),
        vec![RoomListSection::Unreads]
    );
    assert!(store.saved_messages().unwrap().is_empty());
    store
        .save_message(&saved("!a:example.org", "$a", 1))
        .unwrap();
    assert_eq!(store.saved_messages().unwrap().len(), 1);
}

/// A saved text message of `event` in `room`, saved at `saved_at_ms`.
fn saved(room: &str, event: &str, saved_at_ms: u64) -> SavedMessage {
    SavedMessage {
        room: RoomId::from(room),
        event: EventId::from(event),
        room_name: "General".to_owned(),
        sender: UserId::from("@alice:example.org"),
        sender_name: "Alice".to_owned(),
        sender_avatar: None,
        ts_ms: 1_000,
        body: format!("body of {event}"),
        formatted_body: None,
        saved_at_ms,
    }
}

#[test]
fn saved_messages_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .save_message(&saved("!r:example.org", "$a", 1))
        .unwrap();
    store
        .save_message(&saved("!r:example.org", "$b", 3))
        .unwrap();
    store
        .save_message(&saved("!r:example.org", "$c", 2))
        .unwrap();

    let events: Vec<EventId> = store
        .saved_messages()
        .unwrap()
        .into_iter()
        .map(|message| message.event)
        .collect();

    assert_eq!(
        events,
        vec![
            EventId::from("$b"),
            EventId::from("$c"),
            EventId::from("$a"),
        ]
    );
}

#[test]
fn save_again_updates_and_moves_to_top() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let mut first = saved("!r:example.org", "$a", 1);
    first.formatted_body = Some("<i>old</i>".to_owned());
    store.save_message(&first).unwrap();
    store
        .save_message(&saved("!r:example.org", "$b", 2))
        .unwrap();
    let mut edited = saved("!r:example.org", "$a", 3);
    edited.body = "edited snapshot".to_owned();
    edited.sender_avatar = Some(MxcUri::from("mxc://example.org/avatar"));
    // The new snapshot has no HTML: the old formatted body must not survive the update.
    edited.formatted_body = None;

    store.save_message(&edited).unwrap();

    assert_eq!(
        store.saved_messages().unwrap(),
        vec![edited, saved("!r:example.org", "$b", 2)]
    );
}

#[test]
fn remove_saved_message_deletes_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let (room, a) = (RoomId::from("!r:example.org"), EventId::from("$a"));
    store
        .save_message(&saved("!r:example.org", "$a", 1))
        .unwrap();
    store
        .save_message(&saved("!r:example.org", "$b", 2))
        .unwrap();

    store.remove_saved_message(&room, &a).unwrap();
    store.remove_saved_message(&room, &a).unwrap();

    assert_eq!(
        store.saved_messages().unwrap(),
        vec![saved("!r:example.org", "$b", 2)]
    );
}

#[test]
fn sections_all_visible_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert!(store.hidden_sections().unwrap().is_empty());
}

#[test]
fn hide_then_show_section() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();

    store
        .set_section_visible(RoomListSection::Unreads, false)
        .unwrap();
    store
        .set_section_visible(RoomListSection::Unreads, false)
        .unwrap();
    assert_eq!(
        store.hidden_sections().unwrap(),
        vec![RoomListSection::Unreads]
    );

    store
        .set_section_visible(RoomListSection::Unreads, true)
        .unwrap();
    assert!(store.hidden_sections().unwrap().is_empty());
}

#[test]
fn hidden_sections_in_all_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .set_section_visible(RoomListSection::Latest, false)
        .unwrap();
    store
        .set_section_visible(RoomListSection::Unreads, false)
        .unwrap();
    store
        .set_section_visible(RoomListSection::Invites, false)
        .unwrap();
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO hidden_sections (section) VALUES ('removed-chip')",
                [],
            )
        })
        .unwrap();

    let hidden = store.hidden_sections().unwrap();

    // ALL order (Unreads before Invites before Latest), unknown keys ignored.
    assert_eq!(
        hidden,
        vec![
            RoomListSection::Unreads,
            RoomListSection::Invites,
            RoomListSection::Latest,
        ]
    );
}

#[test]
fn pin_rooms_keep_pin_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let (b, a, c) = (
        RoomId::from("!b:example.org"),
        RoomId::from("!a:example.org"),
        RoomId::from("!c:example.org"),
    );

    store.pin_room(&b).unwrap();
    store.pin_room(&a).unwrap();
    store.pin_room(&c).unwrap();
    drop(store);
    let reopened = ExtrasStore::open(&path, KEY).unwrap();

    // Pin order, not ID order, and kept after a reopen.
    assert_eq!(reopened.pinned_rooms().unwrap(), vec![b, a, c]);
}

#[test]
fn pin_twice_keeps_position() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let (a, b) = (
        RoomId::from("!a:example.org"),
        RoomId::from("!b:example.org"),
    );

    store.pin_room(&a).unwrap();
    store.pin_room(&b).unwrap();
    store.pin_room(&a).unwrap();

    assert_eq!(store.pinned_rooms().unwrap(), vec![a, b]);
}

#[test]
fn unpin_removes_room() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let (a, b) = (
        RoomId::from("!a:example.org"),
        RoomId::from("!b:example.org"),
    );
    store.pin_room(&a).unwrap();
    store.pin_room(&b).unwrap();

    store.unpin_room(&a).unwrap();
    store.unpin_room(&a).unwrap();

    assert_eq!(store.pinned_rooms().unwrap(), vec![b]);
}

#[test]
fn migration_v8_to_v9_keeps_settings_and_status() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the eighth version: the settings table is there, no logger table.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..8] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 8).unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('status_mode', 'away')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO features (id, enabled) VALUES ('message-logger', 1)",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(store.status_mode().unwrap(), StatusMode::Away);
    let mut expected = defaults();
    expected.insert(3, FeatureId::MessageLogger);
    assert_eq!(store.enabled_features().unwrap(), expected);
    assert!(store.deleted_logged_messages().unwrap().is_empty());
}

#[test]
fn migration_v9_to_v10_keeps_logged_messages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the ninth version: the logger table is there, no subscriptions.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..9] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 9).unwrap();
        conn.execute(
            "INSERT INTO logged_messages (event_id, room, sender, body, formatted_body, ts, seq) \
                 VALUES ('$old', '!room:example.org', '@alice:example.org', 'kept', NULL, 5, 1)",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    let logged: i64 = store
        .with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM logged_messages", [], |row| row.get(0))
        })
        .unwrap();
    assert_eq!(logged, 1);
    let subscriptions: i64 = store
        .with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM subscriptions", [], |row| row.get(0))
        })
        .unwrap();
    assert_eq!(subscriptions, 0);
}

#[test]
fn migration_v10_to_v11_keeps_subscriptions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the tenth version: the subscriptions are there, no Autocorrect tables.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..10] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 10).unwrap();
        conn.execute(
            "INSERT INTO subscriptions (room_id, word, word_key, days, created_ms) \
                 VALUES ('!room:example.org', 'Rust', 'rust', 7, 1)",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    let subscriptions: i64 = store
        .with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM subscriptions", [], |row| row.get(0))
        })
        .unwrap();
    assert_eq!(subscriptions, 1);
    assert!(store.autocorrect_ignored().unwrap().is_empty());
    assert!(store.autocorrect_disabled_rules().unwrap().is_empty());
}

#[test]
fn migration_v13_to_v14_keeps_the_timed_mutes_and_adds_text_rules() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the thirteenth version: the timed mutes are there, no text rules.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..13] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 13).unwrap();
        conn.execute(
                "INSERT INTO timed_mutes (room, previous_mode, until_ms) VALUES ('!room:example.org', 'all', NULL)",
                [],
            )
            .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    let mutes: i64 = store
        .with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM timed_mutes", [], |row| row.get(0)))
        .unwrap();
    assert_eq!(mutes, 1);
    let rules: i64 = store
        .with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM text_rules", [], |row| row.get(0)))
        .unwrap();
    assert_eq!(rules, 0);
}

#[test]
fn migration_v15_to_v16_keeps_existing_data_and_adds_custom_commands() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the fifteenth version: all earlier tables are there, no custom commands.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..15] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 15).unwrap();
        conn.execute(
            "INSERT INTO features (id, enabled) VALUES ('hide-room', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('status_mode', 'away')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO thread_members (event_id, room_id, root_id) \
             VALUES ('$reply', '!room:example.org', '$root')",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(schema_version(&store), 16);
    assert!(
        store
            .enabled_features()
            .unwrap()
            .contains(&FeatureId::HideRoom)
    );
    assert_eq!(store.status_mode().unwrap(), StatusMode::Away);
    let replies: i64 = store
        .with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM thread_members", [], |row| row.get(0))
        })
        .unwrap();
    assert_eq!(replies, 1);
    let commands: i64 = store
        .with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM custom_commands", [], |row| row.get(0))
        })
        .unwrap();
    assert_eq!(commands, 0);
}

#[test]
fn autocorrect_ignores_and_disabled_rules_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

    store.ignore_autocorrect("R1", "foo").unwrap();
    store.ignore_autocorrect("R1", "foo").unwrap();
    store.ignore_autocorrect("R0", "bar").unwrap();
    assert_eq!(
        store.autocorrect_ignored().unwrap(),
        vec![
            ("R0".to_owned(), "bar".to_owned()),
            ("R1".to_owned(), "foo".to_owned()),
        ]
    );

    store
        .set_autocorrect_rule_disabled("WHITESPACE", true)
        .unwrap();
    store
        .set_autocorrect_rule_disabled("WHITESPACE", true)
        .unwrap();
    store.set_autocorrect_rule_disabled("UPPER", true).unwrap();
    store.set_autocorrect_rule_disabled("UPPER", false).unwrap();
    assert_eq!(
        store.autocorrect_disabled_rules().unwrap(),
        vec!["WHITESPACE".to_owned()]
    );

    store.clear_autocorrect_ignored().unwrap();
    assert!(store.autocorrect_ignored().unwrap().is_empty());
}

#[test]
fn autocorrect_setting_round_trips_and_is_none_when_unset() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

    assert_eq!(
        store.autocorrect_setting("autocorrect.language").unwrap(),
        None
    );
    store
        .set_autocorrect_settings(&[("autocorrect.language", "fr")])
        .unwrap();
    store
        .set_autocorrect_settings(&[("autocorrect.language", "de")])
        .unwrap();
    assert_eq!(
        store.autocorrect_setting("autocorrect.language").unwrap(),
        Some("de".to_owned())
    );
}

#[test]
fn autocorrect_settings_are_written_together_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

    store
        .set_autocorrect_settings(&[
            ("autocorrect.language", "fr"),
            ("autocorrect.username", "alice"),
        ])
        .unwrap();

    assert_eq!(
        store.autocorrect_setting("autocorrect.language").unwrap(),
        Some("fr".to_owned())
    );
    assert_eq!(
        store.autocorrect_setting("autocorrect.username").unwrap(),
        Some("alice".to_owned())
    );
}

/// Logs a text message `event` sent in `room`, on the store connection.
fn log(store: &ExtrasStore, room: &str, event: &str, body: &str) {
    let message = LoggedMessage {
        room: RoomId::from(room),
        event: EventId::from(event),
        sender: UserId::from("@alice:example.org"),
        body: body.to_owned(),
        formatted_body: None,
        ts_ms: 7,
    };
    store
        .with_conn(|conn| log_message_on(conn, &message))
        .unwrap();
}

/// Marks `event` of `room` as deleted, on the store connection.
fn mark_deleted(store: &ExtrasStore, room: &str, event: &str) -> Option<DeletedMessage> {
    let (room, event) = (RoomId::from(room), EventId::from(event));
    store
        .with_conn(|conn| mark_deleted_on(conn, &room, &event))
        .unwrap()
}

#[test]
fn redacted_logged_message_is_returned_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    let event = EventId::from("$one:example.org");
    log(&store, "!a:example.org", "$one:example.org", "hello");

    let first = mark_deleted(&store, "!a:example.org", "$one:example.org");
    let second = mark_deleted(&store, "!a:example.org", "$one:example.org");

    assert_eq!(first.map(|message| message.body), Some("hello".to_owned()));
    assert_eq!(second, None);
    assert_eq!(store.deleted_logged_messages().unwrap().len(), 1);
    assert!(store.dismiss_logged(&event).unwrap());
    assert!(store.deleted_logged_messages().unwrap().is_empty());
}

#[test]
fn trim_counts_live_messages_only() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    for i in 0..102 {
        log(&store, "!a:example.org", &format!("${i}"), "text");
    }
    // $0 is deleted before the trim: it is kept (it waits to be shown) and not counted.
    assert!(mark_deleted(&store, "!a:example.org", "$0").is_some());

    store.trim_message_log(100).unwrap();

    // Live: $1..=$101 (101 rows), so the oldest live row, $1, is trimmed.
    let shown: Vec<EventId> = store
        .deleted_logged_messages()
        .unwrap()
        .into_iter()
        .map(|message| message.event)
        .collect();
    assert_eq!(shown, vec![EventId::from("$0")]);
    assert_eq!(mark_deleted(&store, "!a:example.org", "$1"), None);
    assert!(mark_deleted(&store, "!a:example.org", "$2").is_some());
}

/// A GIF of `provider` with `id`, with the same images for the preview and the full size.
fn gif(provider: GifProvider, id: &str) -> Gif {
    let image = GifImage {
        url: format!("https://media.example.org/{id}.gif"),
        width: 320,
        height: 240,
        mime: "image/gif".to_owned(),
        size_bytes: None,
    };
    Gif {
        provider,
        id: id.to_owned(),
        title: format!("title of {id}"),
        preview: image.clone(),
        full: image,
    }
}

#[test]
fn gif_provider_defaults_to_giphy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(store.gif_provider().unwrap(), GifProvider::Giphy);
}

#[test]
fn gif_provider_persists_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store.set_gif_provider(GifProvider::Klipy).unwrap();
    store.set_gif_provider(GifProvider::Giphy).unwrap();
    store.set_gif_provider(GifProvider::Klipy).unwrap();
    drop(store);

    let reopened = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(reopened.gif_provider().unwrap(), GifProvider::Klipy);
}

#[test]
fn gif_provider_unknown_key_defaults_to_giphy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO gif_settings (key, value) VALUES ('provider', 'removed-provider')",
                [],
            )
        })
        .unwrap();

    assert_eq!(store.gif_provider().unwrap(), GifProvider::Giphy);
}

#[test]
fn gif_favourites_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    // Several adds may share a millisecond: `added_at` is monotonic, so the order stays the call order.
    store
        .add_gif_favourite(&gif(GifProvider::Giphy, "a"))
        .unwrap();
    store
        .add_gif_favourite(&gif(GifProvider::Klipy, "b"))
        .unwrap();
    store
        .add_gif_favourite(&gif(GifProvider::Giphy, "c"))
        .unwrap();

    let ids: Vec<String> = store
        .gif_favourites()
        .unwrap()
        .into_iter()
        .map(|gif| gif.id)
        .collect();

    assert_eq!(ids, vec!["c", "b", "a"]);
}

#[test]
fn gif_favourite_added_again_moves_to_top() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .add_gif_favourite(&gif(GifProvider::Giphy, "a"))
        .unwrap();
    store
        .add_gif_favourite(&gif(GifProvider::Giphy, "b"))
        .unwrap();
    let mut again = gif(GifProvider::Giphy, "a");
    again.title = "renamed".to_owned();

    store.add_gif_favourite(&again).unwrap();

    // One row per (provider, id): the newest copy, on top.
    assert_eq!(
        store.gif_favourites().unwrap(),
        vec![again, gif(GifProvider::Giphy, "b")]
    );
}

#[test]
fn same_id_of_two_providers_is_two_favourites() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();

    store
        .add_gif_favourite(&gif(GifProvider::Giphy, "same"))
        .unwrap();
    store
        .add_gif_favourite(&gif(GifProvider::Klipy, "same"))
        .unwrap();

    assert_eq!(store.gif_favourites().unwrap().len(), 2);
}

#[test]
fn remove_gif_favourite_deletes_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .add_gif_favourite(&gif(GifProvider::Giphy, "a"))
        .unwrap();
    store
        .add_gif_favourite(&gif(GifProvider::Giphy, "b"))
        .unwrap();

    store.remove_gif_favourite(GifProvider::Giphy, "a").unwrap();
    store.remove_gif_favourite(GifProvider::Giphy, "a").unwrap();
    // Same ID, other provider: not removed.
    store.remove_gif_favourite(GifProvider::Klipy, "b").unwrap();

    assert_eq!(
        store.gif_favourites().unwrap(),
        vec![gif(GifProvider::Giphy, "b")]
    );
}

#[test]
fn gif_favourites_skip_unreadable_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .add_gif_favourite(&gif(GifProvider::Giphy, "a"))
        .unwrap();
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO gif_favourites (provider, id, gif, added_at) \
                     VALUES ('giphy', 'broken', 'not json', 0)",
                [],
            )
        })
        .unwrap();

    assert_eq!(
        store.gif_favourites().unwrap(),
        vec![gif(GifProvider::Giphy, "a")]
    );
}

#[test]
fn migration_v5_to_v7_keeps_saved_messages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the fifth version: every table but the GIF ones.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..5] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 5).unwrap();
        conn.execute(
            "INSERT INTO saved_messages (room_id, event_id, room_name, sender, sender_name, \
                 sender_avatar, ts, body, formatted_body, saved_at) \
                 VALUES ('!r:example.org', '$a', 'General', '@alice:example.org', 'Alice', NULL, \
                 1, 'hello', NULL, 1)",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(store.saved_messages().unwrap().len(), 1);
    assert_eq!(store.gif_provider().unwrap(), GifProvider::Giphy);
    store
        .add_gif_favourite(&gif(GifProvider::Klipy, "a"))
        .unwrap();
    assert_eq!(store.gif_favourites().unwrap().len(), 1);
}

#[test]
fn migration_v7_to_v8_keeps_gif_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the seventh version: every table but the generic settings one.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..7] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 7).unwrap();
        conn.execute(
            "INSERT INTO gif_settings (key, value) VALUES ('provider', 'klipy')",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(store.gif_provider().unwrap(), GifProvider::Klipy);
    assert_eq!(store.status_mode().unwrap(), StatusMode::Automatic);
    store.set_status_mode(StatusMode::Away).unwrap();
    assert_eq!(store.status_mode().unwrap(), StatusMode::Away);
}

#[test]
fn status_mode_defaults_to_automatic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(store.status_mode().unwrap(), StatusMode::Automatic);
}

#[test]
fn status_mode_persists_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store.set_status_mode(StatusMode::Offline).unwrap();
    store.set_status_mode(StatusMode::Busy).unwrap();
    drop(store);

    let reopened = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(reopened.status_mode().unwrap(), StatusMode::Busy);
}

#[test]
fn status_mode_unknown_key_defaults_to_automatic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('status_mode', 'invisible')",
                [],
            )
        })
        .unwrap();

    assert_eq!(store.status_mode().unwrap(), StatusMode::Automatic);
}

#[test]
fn choice_defaults_then_keeps_the_stored_value() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let choice = ModChoice::BlurMediaScope;
    assert_eq!(store.choice(choice).unwrap(), "everywhere");

    store.set_choice(choice, "non-dm").unwrap();
    drop(store);
    let reopened = ExtrasStore::open(&path, KEY).unwrap();
    assert_eq!(reopened.choice(choice).unwrap(), "non-dm");
}

#[test]
fn choice_refuses_a_value_it_does_not_allow() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    let choice = ModChoice::BlurMediaScope;
    store.set_choice(choice, "non-dm").unwrap();

    let err = store.set_choice(choice, "nowhere").unwrap_err();
    assert!(matches!(err, ExtrasError::InvalidChoice(_)), "{err:?}");
    assert_eq!(store.choice(choice).unwrap(), "non-dm");
}

#[test]
fn choice_with_a_stale_stored_value_gives_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('choice.blur-media-scope', 'nowhere')",
                [],
            )
        })
        .unwrap();

    assert_eq!(
        store.choice(ModChoice::BlurMediaScope).unwrap(),
        "everywhere"
    );
}

/// The IDs of the themes, in list order.
fn theme_ids_of(store: &ExtrasStore) -> Vec<String> {
    store.themes().unwrap().into_iter().map(|t| t.id).collect()
}

#[test]
fn themes_start_with_the_bundled_ones_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

    let themes = store.themes().unwrap();

    let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "bundled:oled",
            "bundled:tokyo-night",
            "bundled:vibrant-glass"
        ]
    );
    assert!(themes.iter().all(|t| t.bundled && !t.enabled));
    assert!(themes.iter().all(|t| t.json.0.is_empty()));
}

#[test]
fn bundled_themes_are_added_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

    store.themes().unwrap();
    let again = store.themes().unwrap();

    assert_eq!(again.len(), 3);
}

#[test]
fn added_theme_goes_after_the_others_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    store.themes().unwrap();

    store.add_theme("aaaa", "Mine", "body {}").unwrap();

    let themes = store.themes().unwrap();
    let last = themes.last().unwrap();
    assert_eq!(last.id, "aaaa");
    assert_eq!(last.name, "Mine");
    assert_eq!(last.json.0, "body {}");
    assert!(!last.enabled);
    assert!(!last.bundled);
}

#[test]
fn move_theme_puts_it_at_the_position_and_keeps_the_others_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    store.themes().unwrap();
    store.add_theme("aaaa", "A", "a").unwrap();

    store.move_theme("aaaa", 1).unwrap();

    assert_eq!(
        theme_ids_of(&store),
        [
            "bundled:oled",
            "aaaa",
            "bundled:tokyo-night",
            "bundled:vibrant-glass"
        ]
    );
}

#[test]
fn move_theme_past_the_end_puts_it_last() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    store.themes().unwrap();

    store.move_theme("bundled:oled", 99).unwrap();

    assert_eq!(theme_ids_of(&store).last().unwrap(), "bundled:oled");
}

#[test]
fn delete_theme_closes_the_gap_in_the_positions() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    store.themes().unwrap();
    store.add_theme("aaaa", "A", "a").unwrap();
    store.add_theme("bbbb", "B", "b").unwrap();

    store.delete_theme("aaaa").unwrap();
    store.add_theme("cccc", "C", "c").unwrap();

    let positions: Vec<i64> = store
        .with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT position FROM themes ORDER BY position")?;
            let rows = stmt.query_map([], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap();
    assert_eq!(positions, [0, 1, 2, 3, 4]);
    assert_eq!(
        theme_ids_of(&store),
        [
            "bundled:oled",
            "bundled:tokyo-night",
            "bundled:vibrant-glass",
            "bbbb",
            "cccc"
        ]
    );
}

#[test]
fn unknown_theme_is_not_found_by_every_change() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    store.themes().unwrap();

    assert!(matches!(
        store.set_theme_enabled("nope", true),
        Err(ExtrasError::ThemeNotFound)
    ));
    assert!(matches!(
        store.rename_theme("nope", "x"),
        Err(ExtrasError::ThemeNotFound)
    ));
    assert!(matches!(
        store.update_theme_json("nope", "x"),
        Err(ExtrasError::ThemeNotFound)
    ));
    assert!(matches!(
        store.move_theme("nope", 0),
        Err(ExtrasError::ThemeNotFound)
    ));
    assert!(matches!(
        store.delete_theme("nope"),
        Err(ExtrasError::ThemeNotFound)
    ));
}

#[test]
fn has_theme_is_true_only_for_stored_themes() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    store.themes().unwrap();
    store.add_theme("aaaa", "A", "a").unwrap();

    assert!(store.has_theme("aaaa").unwrap());
    assert!(store.has_theme("bundled:oled").unwrap());
    assert!(!store.has_theme("nope").unwrap());
}

#[test]
fn bundled_theme_is_refused_by_rename_update_and_delete() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

    for result in [
        store.rename_theme("bundled:oled", "Other"),
        store.update_theme_json("bundled:oled", "x"),
        store.delete_theme("bundled:oled"),
    ] {
        assert!(matches!(result, Err(ExtrasError::InvalidTheme(_))));
    }
    assert_eq!(theme_ids_of(&store).len(), 3);
}

#[test]
fn theme_changes_survive_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store.add_theme("aaaa", "A", "a").unwrap();
        store.set_theme_enabled("aaaa", true).unwrap();
        store.rename_theme("aaaa", "Renamed").unwrap();
        store.update_theme_json("aaaa", "new text").unwrap();
        store.move_theme("aaaa", 0).unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    let themes = store.themes().unwrap();
    assert_eq!(themes[0].id, "aaaa");
    assert_eq!(themes[0].name, "Renamed");
    assert_eq!(themes[0].json.0, "new text");
    assert!(themes[0].enabled);
}

#[test]
fn migration_v11_to_v12_keeps_settings_and_adds_themes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the eleventh version: the Autocorrect settings are there, no themes.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..11] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 11).unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('autocorrect.language', 'fr')",
            [],
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(
        store.autocorrect_setting("autocorrect.language").unwrap(),
        Some("fr".to_owned())
    );
    assert_eq!(store.themes().unwrap().len(), 3);
}

#[test]
fn migration_v12_to_v13_keeps_themes_and_adds_timed_mutes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        // A store written by the twelfth version: the themes are there, no timed mutes.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in &MIGRATIONS[..12] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 12).unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        schema_version(&store),
        i64::try_from(MIGRATIONS.len()).unwrap()
    );
    assert_eq!(store.themes().unwrap().len(), 3);
    assert!(store.timed_mutes().unwrap().is_empty());
}

fn stored_mute(room: &str, previous: &str, until_ms: Option<u64>) -> StoredMute {
    StoredMute {
        room: RoomId::from(room),
        previous: previous.to_owned(),
        until_ms,
    }
}

#[test]
fn timed_mute_is_stored_and_kept_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let room = RoomId::from("!a:example.org");
    let store = ExtrasStore::open(&path, KEY).unwrap();

    store
        .start_timed_mute(&room, "mentions", Some(1_000))
        .unwrap();
    drop(store);
    let reopened = ExtrasStore::open(&path, KEY).unwrap();

    assert_eq!(
        reopened.timed_mute(&room).unwrap(),
        Some(stored_mute("!a:example.org", "mentions", Some(1_000)))
    );
}

#[test]
fn muting_again_keeps_the_first_previous_mode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let room = RoomId::from("!a:example.org");

    store.start_timed_mute(&room, "all", Some(1_000)).unwrap();
    store
        .start_timed_mute(&room, "mentions", Some(2_000))
        .unwrap();

    // The mode from before the first mute is kept; only the end moves.
    assert_eq!(
        store.timed_mute(&room).unwrap(),
        Some(stored_mute("!a:example.org", "all", Some(2_000)))
    );
}

#[test]
fn forever_mute_has_no_end() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let room = RoomId::from("!a:example.org");

    store.start_timed_mute(&room, "all", None).unwrap();

    assert_eq!(
        store.timed_mute(&room).unwrap(),
        Some(stored_mute("!a:example.org", "all", None))
    );
}

#[test]
fn remove_timed_mute_deletes_it_and_unknown_room_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    let room = RoomId::from("!a:example.org");
    store.start_timed_mute(&room, "all", Some(1_000)).unwrap();

    store.remove_timed_mute(&room).unwrap();
    store.remove_timed_mute(&room).unwrap();

    assert_eq!(store.timed_mute(&room).unwrap(), None);
    assert!(store.timed_mutes().unwrap().is_empty());
}

#[test]
fn timed_mutes_are_listed_by_room() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let store = ExtrasStore::open(&path, KEY).unwrap();
    store
        .start_timed_mute(&RoomId::from("!b:example.org"), "all", None)
        .unwrap();
    store
        .start_timed_mute(&RoomId::from("!a:example.org"), "mentions", Some(5))
        .unwrap();

    assert_eq!(
        store.timed_mutes().unwrap(),
        vec![
            stored_mute("!a:example.org", "mentions", Some(5)),
            stored_mute("!b:example.org", "all", None),
        ]
    );
}

#[test]
fn thread_replies_are_remembered_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    let (room, event, root) = (
        RoomId::from("!r:localhost"),
        EventId::from("$reply:localhost"),
        EventId::from("$root:localhost"),
    );
    let store = ExtrasStore::open(&path, "key").unwrap();
    assert_eq!(store.thread_root_of(&room, &event).unwrap(), None);
    store
        .remember_thread_replies(&[(room.clone(), event.clone(), root.clone())])
        .unwrap();
    drop(store);

    let store = ExtrasStore::open(&path, "key").unwrap();
    assert_eq!(store.thread_root_of(&room, &event).unwrap(), Some(root));
    assert_eq!(
        store
            .thread_root_of(&RoomId::from("!other:localhost"), &event)
            .unwrap(),
        None
    );
}

/// The version of a mod in `mod_schema`, `None` without a row.
fn mod_version(conn: &Connection, module: &str) -> Option<i64> {
    conn.query_row(
        "SELECT version FROM mod_schema WHERE module = ?1",
        params![module],
        |row| row.get(0),
    )
    .optional()
    .unwrap()
}

#[test]
fn a_released_store_opens_unchanged_and_an_older_build_can_still_open_it() {
    // A store as Lattice 1.0 left it: the sixteen shared migrations, no `mod_schema`.
    assert_eq!(MIGRATIONS.len(), 16, "the list is closed: see ModHooks");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.sqlite");
    {
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "key", KEY).unwrap();
        for sql in MIGRATIONS {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 16).unwrap();
        conn.execute_batch(
            "INSERT INTO features (id, enabled) VALUES ('text-replace', 1), ('gif-picker', 0); \
             INSERT INTO settings (key, value) VALUES ('choice.blur-media-scope', 'non-dm'), \
             ('mod.code_previews.hosts', '[\"git.example.org\"]'); \
             INSERT INTO text_rules (position, pattern, replacement, is_regex, enabled) \
             VALUES (0, 'teh', 'the', 0, 1); \
             INSERT INTO gif_settings (key, value) VALUES ('provider', 'klipy')",
        )
        .unwrap();
    }

    let store = ExtrasStore::open(&path, KEY).unwrap();

    let enabled = store.enabled_features().unwrap();
    assert!(enabled.contains(&FeatureId::TextReplace));
    assert!(!enabled.contains(&FeatureId::GifPicker));
    assert_eq!(store.choice(ModChoice::BlurMediaScope).unwrap(), "non-dm");
    assert_eq!(store.code_preview_hosts().unwrap(), ["git.example.org"]);
    assert_eq!(store.gif_provider().unwrap(), GifProvider::Klipy);
    let rules: i64 = store
        .with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM text_rules", [], |row| row.get(0)))
        .unwrap();
    assert_eq!(rules, 1);
    // The older build refuses a `user_version` it does not know: the mods never raise it.
    assert_eq!(schema_version(&store), 16);
}

#[test]
fn mod_migrations_are_applied_once_each_and_apart_from_the_other_mods() {
    let mut conn = Connection::open_in_memory().unwrap();
    let first: &[&str] = &["CREATE TABLE mod_a (id INTEGER)"];
    migrate_mods(&mut conn, &[("a", first), ("none", &[])]).unwrap();
    assert_eq!(mod_version(&conn, "a"), Some(1));
    assert_eq!(mod_version(&conn, "none"), None);

    // The next release: `a` has a second migration, and `b` is new. `CREATE TABLE mod_a` would
    // fail if it ran again.
    let second: &[&str] = &[
        "CREATE TABLE mod_a (id INTEGER)",
        "ALTER TABLE mod_a ADD COLUMN name TEXT",
    ];
    let schemas: &[(&str, &[&str])] = &[("b", &["CREATE TABLE mod_b (id INTEGER)"]), ("a", second)];
    migrate_mods(&mut conn, schemas).unwrap();
    migrate_mods(&mut conn, schemas).unwrap();
    assert_eq!(mod_version(&conn, "a"), Some(2));
    assert_eq!(mod_version(&conn, "b"), Some(1));

    // An older build leaves the newer schema alone.
    migrate_mods(&mut conn, &[("a", first)]).unwrap();
    assert_eq!(mod_version(&conn, "a"), Some(2));
}

#[test]
fn a_failed_mod_migration_is_rolled_back_and_not_recorded() {
    let mut conn = Connection::open_in_memory().unwrap();
    let broken: &[&str] = &["CREATE TABLE mod_a (id INTEGER); NOT SQL"];

    assert!(migrate_mods(&mut conn, &[("a", broken)]).is_err());

    assert_eq!(mod_version(&conn, "a"), None);
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'mod_a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0);
}

#[test]
fn mod_settings_round_trip_and_fall_back_to_the_defaults() {
    #[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    #[serde(default)]
    struct Sample {
        name: String,
        added_later: u32,
    }
    const SAMPLE: ModSettings<Sample> = ModSettings::new("mod.sample.settings");
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
    assert_eq!(SAMPLE.read(&store).unwrap(), Sample::default());

    let value = Sample {
        name: "a".to_owned(),
        added_later: 3,
    };
    SAMPLE.write(&store, &value).unwrap();
    assert_eq!(SAMPLE.read(&store).unwrap(), value);

    store
        .set_setting("mod.sample.settings", r#"{"name": "old"}"#)
        .unwrap();
    assert_eq!(SAMPLE.read(&store).unwrap().name, "old");

    store
        .set_setting("mod.sample.settings", "not json")
        .unwrap();
    assert_eq!(SAMPLE.read(&store).unwrap(), Sample::default());
}
