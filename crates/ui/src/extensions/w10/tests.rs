use super::*;
use crate::extensions::Extensions;
use crate::screens::{call, extras};
use lattice_core::api::extras::{RoomListSection, TimedMute};
use lattice_core::api::rooms::RoomListQuery;
use lattice_core::api::{Area, Command, Event, EventId, ExtrasCmd, ExtrasEvt, RoomId, UserId};

#[test]
fn settings_tab_registered_for_user_scope_only() {
    let extensions = Extensions::new();
    assert!(extensions.settings_tabs.keys().contains(&"w10.features"));

    let extras: extras::State = Default::default();
    let call: call::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let user = SettingsTarget {
        scope: SettingsScope::User,
    };
    let room = SettingsTarget {
        scope: SettingsScope::Room(RoomId::from("!room:example.org")),
    };
    let user_views = extensions.settings_tabs.views(&ctx, &user);
    let room_views = extensions.settings_tabs.views(&ctx, &room);
    assert_eq!(user_views.len(), 1);
    assert_eq!(room_views.len(), 0);
}

#[test]
fn room_menu_offers_hide_only_when_enabled() {
    let extensions = Extensions::new();
    assert!(extensions.room_menu.keys().contains(&"w10.hide-room"));
    let target = RoomTarget {
        room: RoomId::from("!room:example.org"),
    };

    let mut extras: extras::State = Default::default();
    let call: call::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.room_menu.menu_items(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::HideRoom],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.room_menu.menu_items(&ctx, &target);
    assert_eq!(items.len(), 1);
    match &items[0] {
        Item::Action {
            label,
            on_select,
            destructive,
            ..
        } => {
            assert_eq!(label, "Hide room");
            assert!(on_select.is_some());
            assert!(!destructive);
        }
        _ => panic!("expected an action"),
    }

    extras.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
        request: None,
        rooms: vec![lattice_core::api::extras::HiddenRoom {
            room: RoomId::from("!room:example.org"),
            name: "Room".to_owned(),
        }],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.room_menu.menu_items(&ctx, &target).is_empty());
}

fn pinned(room: &str) -> lattice_core::api::extras::PinnedRoom {
    lattice_core::api::extras::PinnedRoom {
        room: RoomId::from(room),
        name: "Room".to_owned(),
        avatar: None,
        unread_count: 0,
        highlight_count: 0,
    }
}

#[test]
fn room_menu_offers_pin_then_unpin_only_when_enabled() {
    let extensions = Extensions::new();
    assert!(extensions.room_menu.keys().contains(&"w10.pin-room"));
    let target = RoomTarget {
        room: RoomId::from("!room:example.org"),
    };
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.room_menu.menu_items(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::PinRooms],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.room_menu.menu_items(&ctx, &target);
    match items.as_slice() {
        [
            Item::Action {
                label,
                on_select: Some(crate::app::Message::Extras(Message::PinRoom(room))),
                destructive: false,
                ..
            },
        ] => {
            assert_eq!(label, "Pin room");
            assert_eq!(room, &target.room);
        }
        other => panic!("expected a Pin room action, got {}", other.len()),
    }

    extras.on_event(&Event::Extras(ExtrasEvt::PinnedRooms {
        request: None,
        rooms: vec![pinned("!room:example.org")],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.room_menu.menu_items(&ctx, &target);
    match items.as_slice() {
        [
            Item::Action {
                label,
                on_select: Some(crate::app::Message::Extras(Message::UnpinRoom(room))),
                ..
            },
        ] => {
            assert_eq!(label, "Unpin room");
            assert_eq!(room, &target.room);
        }
        other => panic!("expected an Unpin room action, got {}", other.len()),
    }
}

#[test]
fn space_bar_slot_registered_and_shows_pinned_rooms_only_when_enabled() {
    let extensions = Extensions::new();
    assert!(extensions.space_bar.keys().contains(&"w10.pinned-rooms"));
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    let target = SpaceBarTarget;

    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.space_bar.views(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::PinRooms],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.space_bar.views(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::PinnedRooms {
        request: None,
        rooms: vec![pinned("!a:example.org"), pinned("!b:example.org")],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.space_bar.views(&ctx, &target).len(), 1);

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.space_bar.views(&ctx, &target).is_empty());
}

fn saved(room: &str, event: &str) -> lattice_core::api::extras::SavedMessage {
    lattice_core::api::extras::SavedMessage {
        room: RoomId::from(room),
        event: EventId::from(event),
        room_name: "Room".to_owned(),
        sender: UserId::from("@someone:example.org"),
        sender_name: "Someone".to_owned(),
        sender_avatar: None,
        ts_ms: 1_700_000_000_000,
        body: "Hello".to_owned(),
        formatted_body: None,
        saved_at_ms: 1_700_000_001_000,
    }
}

#[test]
fn message_menu_offers_save_then_remove_only_when_enabled() {
    let extensions = Extensions::new();
    assert!(extensions.message_menu.keys().contains(&"w10.save-message"));
    let target = MessageTarget {
        room: RoomId::from("!room:example.org"),
        event: EventId::from("$event"),
    };
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.message_menu.menu_items(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::SaveMessage],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.message_menu.menu_items(&ctx, &target);
    match items.as_slice() {
        [
            Item::Action {
                label,
                on_select: Some(crate::app::Message::Extras(Message::SaveMessage(room, event))),
                destructive: false,
                ..
            },
        ] => {
            assert_eq!(label, "Save message");
            assert_eq!(room, &target.room);
            assert_eq!(event, &target.event);
        }
        other => panic!("expected a Save message action, got {}", other.len()),
    }

    extras.on_event(&Event::Extras(ExtrasEvt::SavedMessages {
        request: None,
        messages: vec![saved("!room:example.org", "$event")],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.message_menu.menu_items(&ctx, &target);
    match items.as_slice() {
        [
            Item::Action {
                label,
                on_select:
                    Some(crate::app::Message::Extras(Message::RemoveSavedMessage(room, event))),
                ..
            },
        ] => {
            assert_eq!(label, "Remove from saved messages");
            assert_eq!(room, &target.room);
            assert_eq!(event, &target.event);
        }
        other => panic!("expected a Remove action, got {}", other.len()),
    }
}

#[test]
fn saved_messages_button_shown_only_when_the_feature_is_on() {
    let extensions = Extensions::new();
    assert!(extensions.space_bar.keys().contains(&"w10.saved-messages"));
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    let target = SpaceBarTarget;

    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.space_bar.views(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::SaveMessage],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.space_bar.views(&ctx, &target).len(), 1);

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.space_bar.views(&ctx, &target).is_empty());
}

fn subscription(id: u64, word: &str, new: u32) -> lattice_core::api::extras::Subscription {
    lattice_core::api::extras::Subscription {
        id,
        room: RoomId::from("!room:example.org"),
        room_name: "Room".to_owned(),
        word: lattice_core::api::extras::SubscriptionWord(word.to_owned()),
        days: 7,
        total: new,
        new,
    }
}

#[test]
fn subscribe_entry_offered_only_when_the_feature_is_on() {
    let extensions = Extensions::new();
    assert!(extensions.room_menu.keys().contains(&"w10.subscribe"));
    let target = RoomTarget {
        room: RoomId::from("!room:example.org"),
    };
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.room_menu.menu_items(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::MessageSubscriptions],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.room_menu.menu_items(&ctx, &target).len(), 1);
}

#[test]
fn mute_entries_offered_only_when_the_feature_is_on() {
    let extensions = Extensions::new();
    assert!(extensions.room_menu.keys().contains(&"w10.mute"));
    let target = RoomTarget {
        room: RoomId::from("!room:example.org"),
    };
    let call: call::State = Default::default();
    let extras: extras::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.room_menu.menu_items(&ctx, &target).is_empty());

    let extras = features_on(&[FeatureId::TimedMute]);
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.room_menu.menu_items(&ctx, &target).len(), 4);
}

#[test]
fn unmute_offered_only_while_the_room_is_timed_muted() {
    let extensions = Extensions::new();
    let room = RoomId::from("!room:example.org");
    let target = RoomTarget { room: room.clone() };
    let call: call::State = Default::default();
    let mut extras = features_on(&[FeatureId::TimedMute]);
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.room_menu.menu_items(&ctx, &target).len(), 4);

    extras.on_event(&Event::Extras(ExtrasEvt::TimedMutes {
        request: None,
        mutes: vec![TimedMute {
            room: room.clone(),
            until_ms: Some(1),
        }],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.room_menu.menu_items(&ctx, &target);
    assert_eq!(items.len(), 5);
    assert!(matches!(
        items.last(),
        Some(Item::Action { label, .. }) if label.as_str() == "Unmute"
    ));
}

#[test]
fn mute_entries_send_their_duration_for_the_room() {
    let extensions = Extensions::new();
    let room = RoomId::from("!room:example.org");
    let target = RoomTarget { room: room.clone() };
    let call: call::State = Default::default();
    let extras = features_on(&[FeatureId::TimedMute]);
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.room_menu.menu_items(&ctx, &target);
    let expected = [
        MuteDuration::OneHour,
        MuteDuration::EightHours,
        MuteDuration::TwentyFourHours,
        MuteDuration::Forever,
    ];
    assert_eq!(items.len(), expected.len());
    for (item, duration) in items.iter().zip(expected) {
        assert!(matches!(
            item,
            Item::Action {
                on_select: Some(crate::app::Message::Extras(Message::MuteRoom(r, d))),
                ..
            } if *r == room && *d == duration
        ));
    }
}

#[test]
fn subscription_buttons_shown_only_when_feature_on_and_one_exists() {
    let extensions = Extensions::new();
    assert!(extensions.space_bar.keys().contains(&"w10.subscriptions"));
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    let target = SpaceBarTarget;

    extras.on_event(&Event::Extras(ExtrasEvt::Subscriptions {
        request: None,
        subscriptions: vec![subscription(1, "rust", 2)],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.space_bar.views(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::MessageSubscriptions],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.space_bar.views(&ctx, &target).len(), 1);

    extras.on_event(&Event::Extras(ExtrasEvt::Subscriptions {
        request: None,
        subscriptions: Vec::new(),
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.space_bar.views(&ctx, &target).is_empty());
}

#[test]
fn gif_button_shown_only_when_the_feature_is_on() {
    let extensions = Extensions::new();
    assert!(extensions.composer_buttons.keys().contains(&"w10.gif"));
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    let target = ComposerTarget {
        room: RoomId::from("!room:example.org"),
        thread: None,
        text: String::new(),
    };

    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.composer_buttons.views(&ctx, &target).is_empty());

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::GifPicker],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.composer_buttons.views(&ctx, &target).len(), 1);
}

#[test]
fn gif_button_message_carries_the_composer_room_and_thread() {
    let thread = EventId::from("$root:example.org");
    let target = ComposerTarget {
        room: RoomId::from("!room:example.org"),
        thread: Some(thread.clone()),
        text: String::new(),
    };
    match open_gif_picker_message(&target) {
        crate::app::Message::Extras(Message::OpenGifPicker(room, opened_thread)) => {
            assert_eq!(room, RoomId::from("!room:example.org"));
            assert_eq!(opened_thread, Some(thread));
        }
        _ => panic!("the GIF button must open the GIF picker"),
    }
}

#[test]
fn gif_button_toggles_the_popover_of_its_composer() {
    let extensions = Extensions::new();
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::GifPicker],
    }));
    let room = RoomId::from("!room:example.org");
    let target = ComposerTarget {
        room: room.clone(),
        thread: None,
        text: String::new(),
    };
    assert!(!extras.gif_picker_open_for(&room, None));
    assert!(matches!(
        gif_button_message(&target, false),
        crate::app::Message::Extras(Message::OpenGifPicker(opened, None)) if opened == room
    ));

    let _ = extras.update(Message::OpenGifPicker(room.clone(), None));
    assert!(extras.gif_picker_open_for(&room, None));
    assert!(!extras.gif_picker_open_for(&RoomId::from("!other:example.org"), None));
    assert!(matches!(
        gif_button_message(&target, true),
        crate::app::Message::Extras(Message::CloseGifPicker)
    ));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.composer_buttons.views(&ctx, &target).len(), 1);
}

#[test]
fn gif_button_is_offered_in_a_thread() {
    let extensions = Extensions::new();
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::GifPicker],
    }));
    let room = RoomId::from("!room:example.org");
    let root = EventId::from("$root:example.org");
    let target = ComposerTarget {
        room: room.clone(),
        thread: Some(root.clone()),
        text: String::new(),
    };
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.composer_buttons.views(&ctx, &target).len(), 1);
    assert!(matches!(
        gif_button_message(&target, false),
        crate::app::Message::Extras(Message::OpenGifPicker(opened, Some(opened_thread)))
            if opened == room && opened_thread == root
    ));
    let _ = extras.update(Message::OpenGifPicker(room.clone(), Some(root.clone())));
    assert!(extras.gif_picker_open_for(&room, Some(&root)));
    assert!(!extras.gif_picker_open_for(&room, None));
}

#[test]
fn latest_chip_is_shown_only_when_the_feature_is_on_and_latest_not_hidden() {
    let extensions = Extensions::new();
    assert!(extensions.room_list_sections.keys().contains(&"w10.latest"));
    let call: call::State = Default::default();
    let mut extras: extras::State = Default::default();
    let target = RoomListTarget {
        query: RoomListQuery::default(),
    };

    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(
        extensions
            .room_list_sections
            .views(&ctx, &target)
            .is_empty()
    );

    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::RoomListSections],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert_eq!(extensions.room_list_sections.views(&ctx, &target).len(), 1);

    extras.on_event(&Event::Extras(ExtrasEvt::RoomListSections {
        request: None,
        hidden: vec![RoomListSection::Latest],
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(
        extensions
            .room_list_sections
            .views(&ctx, &target)
            .is_empty()
    );
}

fn user() -> UserMenuTarget {
    UserMenuTarget {
        user: UserId::from("@me:example.org"),
    }
}

/// A state with the StatusControl feature on.
fn status_on() -> extras::State {
    let mut extras: extras::State = Default::default();
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::StatusControl],
    }));
    extras
}

#[test]
fn status_menu_registered_and_empty_while_feature_off() {
    let extensions = Extensions::new();
    assert!(extensions.user_menu.keys().contains(&"w10.status"));
    let call: call::State = Default::default();
    let extras: extras::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.user_menu.menu_items(&ctx, &user()).is_empty());
}

#[test]
fn status_menu_lists_five_modes_with_current_marked() {
    let extensions = Extensions::new();
    let call: call::State = Default::default();
    let mut extras = status_on();
    extras.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: None,
        mode: StatusMode::Away,
    }));
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.user_menu.menu_items(&ctx, &user());
    let labels: Vec<&str> = items
        .iter()
        .map(|item| match item {
            Item::Action { label, .. } => label.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(
        labels,
        [
            "Online",
            "✓ Away",
            "Busy",
            "Offline",
            "Automatic",
            "Ghost mode: off — click to turn on",
            "Streamer mode: off — click to turn on",
        ]
    );
    let selected: Vec<StatusMode> = items
        .iter()
        .filter_map(|item| match item {
            Item::Action {
                on_select: Some(crate::app::Message::Extras(Message::SetStatusMode(mode))),
                ..
            } => Some(*mode),
            _ => None,
        })
        .collect();
    assert_eq!(selected, MENU_MODES);
}

#[test]
fn status_menu_adds_failure_line_after_a_failed_change() {
    let extensions = Extensions::new();
    let call: call::State = Default::default();
    let mut extras = status_on();
    let _ = extras.update(Message::SetStatusMode(StatusMode::Busy));
    let request = match extras.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetStatusMode { request, .. })] => *request,
        other => panic!("expected SetStatusMode, got {other:?}"),
    };
    extras.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let items = extensions.user_menu.menu_items(&ctx, &user());
    // Five modes, then the failure line, then the Ghost and Streamer mode switches.
    assert_eq!(items.len(), 8);
    assert!(matches!(items.get(5), Some(Item::Header(_))));
    assert!(matches!(items.last(), Some(Item::Action { .. })));
}

/// A state whose features were read, with the given ones on.
fn features_on(enabled: &[FeatureId]) -> extras::State {
    let mut extras: extras::State = Default::default();
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: enabled.to_vec(),
    }));
    extras
}

#[test]
fn ghost_menu_registered_and_hidden_until_features_are_read() {
    let extensions = Extensions::new();
    assert!(extensions.user_menu.keys().contains(&"w10.ghost"));
    let call: call::State = Default::default();
    let extras: extras::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extensions.user_menu.menu_items(&ctx, &user()).is_empty());
}

#[test]
fn ghost_menu_label_flips_with_the_flag_and_dispatches_the_toggle() {
    let call: call::State = Default::default();
    for (enabled, label, next) in [
        (false, "Ghost mode: off — click to turn on", true),
        (true, "Ghost mode: on — click to turn off", false),
    ] {
        let extras = features_on(if enabled {
            &[FeatureId::GhostMode]
        } else {
            &[]
        });
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let items = GhostMenu.menu_items(&ctx, &user());
        match items.as_slice() {
            [
                Item::Action {
                    label: shown,
                    on_select: Some(crate::app::Message::Extras(Message::Toggle(feature, to))),
                    ..
                },
            ] => {
                assert_eq!(shown, label);
                assert_eq!((*feature, *to), (FeatureId::GhostMode, next));
            }
            other => panic!("expected one ghost action, got {}", other.len()),
        }
    }
}

#[test]
fn streamer_menu_registered_and_hidden_until_features_are_read() {
    let extensions = Extensions::new();
    assert!(extensions.user_menu.keys().contains(&"w10.streamer"));
    let call: call::State = Default::default();
    let extras: extras::State = Default::default();
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(StreamerMenu.menu_items(&ctx, &user()).is_empty());
}

#[test]
fn streamer_menu_label_flips_with_the_flag_and_dispatches_the_toggle() {
    let call: call::State = Default::default();
    for (enabled, label, next) in [
        (false, "Streamer mode: off — click to turn on", true),
        (true, "Streamer mode: on — click to turn off", false),
    ] {
        let extras = features_on(if enabled {
            &[FeatureId::StreamerMode]
        } else {
            &[]
        });
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let items = StreamerMenu.menu_items(&ctx, &user());
        match items.as_slice() {
            [
                Item::Action {
                    label: shown,
                    on_select: Some(crate::app::Message::Extras(Message::Toggle(feature, to))),
                    ..
                },
            ] => {
                assert_eq!(shown, label);
                assert_eq!((*feature, *to), (FeatureId::StreamerMode, next));
            }
            other => panic!("expected one streamer action, got {}", other.len()),
        }
    }
}

#[test]
fn status_dot_shown_for_forced_modes_only_while_feature_on() {
    let extensions = Extensions::new();
    assert!(extensions.user_avatar.keys().contains(&"w10.status-dot"));
    let call: call::State = Default::default();
    let target = user();
    let dots = |extras: &extras::State| {
        let ctx = ExtCtx {
            extras,
            call: &call,
        };
        extensions.user_avatar.views(&ctx, &target).len()
    };

    let mut extras: extras::State = Default::default();
    assert_eq!(dots(&extras), 0);
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::StatusControl],
    }));
    assert_eq!(dots(&extras), 0);
    extras.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: None,
        mode: StatusMode::Busy,
    }));
    assert_eq!(dots(&extras), 1);
    extras.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: None,
        mode: StatusMode::Automatic,
    }));
    assert_eq!(dots(&extras), 0);
}

#[test]
fn dot_colour_per_mode() {
    let tokens = theme::active();
    assert_eq!(dot_colour(StatusMode::Automatic, &tokens), None);
    assert_eq!(
        dot_colour(StatusMode::Online, &tokens),
        Some(tokens.colors.bg_success_rest)
    );
    assert_eq!(
        dot_colour(StatusMode::Away, &tokens),
        Some(tokens.colors.text_warning_primary)
    );
    assert_eq!(
        dot_colour(StatusMode::Busy, &tokens),
        Some(tokens.colors.text_critical_primary)
    );
    assert_eq!(
        dot_colour(StatusMode::Offline, &tokens),
        Some(tokens.colors.icon_tertiary)
    );
}

/// The extras state with `features` on, and `message` kept by the logger when given.
fn extras_with(features: &[FeatureId], message: Option<DeletedMessage>) -> extras::State {
    let mut extras: extras::State = Default::default();
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: features.to_vec(),
    }));
    if let Some(message) = message {
        extras.on_event(&Event::Extras(ExtrasEvt::Deleted {
            request: None,
            message,
        }));
    }
    extras
}

fn kept(room: &str, event: &str) -> DeletedMessage {
    DeletedMessage {
        room: RoomId::from(room),
        event: EventId::from(event),
        sender: UserId::from("@someone:example.org"),
        body: "The kept text".to_owned(),
        formatted_body: None,
        ts_ms: 1_700_000_000_000,
    }
}

fn tile(room: &str, event: &str, redacted: bool) -> TileTarget {
    TileTarget {
        room: RoomId::from(room),
        event: EventId::from(event),
        redacted,
    }
}

/// How many overlays the registry shows for `target`.
fn overlay_count(extras: &extras::State, target: &TileTarget) -> usize {
    let call: call::State = Default::default();
    let ctx = ExtCtx {
        extras,
        call: &call,
    };
    Extensions::new().tile_overlays.views(&ctx, target).len()
}

#[test]
fn deleted_overlay_registered() {
    assert!(
        Extensions::new()
            .tile_overlays
            .keys()
            .contains(&"w10.deleted-message")
    );
}

#[test]
fn deleted_overlay_shown_for_a_redacted_logged_message_of_the_room() {
    let room = "!room:example.org";
    let extras = extras_with(&[FeatureId::MessageLogger], Some(kept(room, "$gone")));
    assert_eq!(overlay_count(&extras, &tile(room, "$gone", true)), 1);
}

#[test]
fn deleted_overlay_hidden_when_not_redacted_not_logged_or_another_room() {
    let room = "!room:example.org";
    let extras = extras_with(&[FeatureId::MessageLogger], Some(kept(room, "$gone")));
    assert_eq!(overlay_count(&extras, &tile(room, "$gone", false)), 0);
    assert_eq!(overlay_count(&extras, &tile(room, "$other", true)), 0);
    assert_eq!(
        overlay_count(&extras, &tile("!elsewhere:example.org", "$gone", true)),
        0
    );
}

#[test]
fn deleted_overlay_hidden_while_the_feature_is_off() {
    let room = "!room:example.org";
    let extras = extras_with(&[], Some(kept(room, "$gone")));
    assert_eq!(overlay_count(&extras, &tile(room, "$gone", true)), 0);
}
