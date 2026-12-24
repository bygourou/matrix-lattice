use core_api::FeatureId;
use core_api::extras::{
    NotificationSound, NotificationSoundSettings, NotificationSoundSlot, RoomNotificationSound,
    SoundFile,
};

use super::*;

fn sound(name: &str) -> NotificationSound {
    NotificationSound {
        name: name.to_owned(),
        path: std::path::PathBuf::from(format!("/data/{name}")),
    }
}

fn settings() -> NotificationSoundSettings {
    NotificationSoundSettings {
        enabled: true,
        volume: 75,
        default: Some(sound("default.ogg")),
        mention: Some(sound("mention.ogg")),
        rooms: vec![RoomNotificationSound {
            room: RoomId::from("!room:example.org"),
            sound: sound("room.ogg"),
        }],
    }
}

fn sounds_state() -> State {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::CustomNotificationSounds]));
    state.on_event(&Event::Extras(ExtrasEvt::NotificationSounds {
        request: None,
        settings: settings(),
    }));
    state
}

#[test]
fn sounds_settings_follow_the_latest_answer_and_pushes() {
    let mut state = sounds_state();
    assert!(state.notification_sounds_loaded());
    assert_eq!(
        state.notification_sounds_settings().map(|s| s.volume),
        Some(75)
    );
    let mut other = settings();
    other.volume = 50;
    state.on_event(&Event::Extras(ExtrasEvt::NotificationSounds {
        request: None,
        settings: other,
    }));
    assert_eq!(
        state.notification_sounds_settings().map(|s| s.volume),
        Some(50)
    );
}

#[test]
fn picking_a_sound_queues_the_import_after_the_file_check() {
    let mut state = sounds_state();
    state.take_intents();
    let _ = state.update(Message::NotificationSounds(
        notification_sounds::Message::Pick(notification_sounds::SoundTarget::default_account()),
    ));
    assert_eq!(state.take_intents(), vec![Intent::PickNotificationSound]);
    let _ = state.update(Message::NotificationSounds(
        notification_sounds::Message::FilePicked(Ok(SoundFile {
            name: "new.ogg".to_owned(),
            bytes: vec![1, 2, 3],
        })),
    ));
    match state.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::SetNotificationSound {
                slot: NotificationSoundSlot::Default,
                room: None,
                file,
                ..
            }),
        ] => {
            assert_eq!(file.name, "new.ogg");
            assert_eq!(file.bytes, vec![1, 2, 3]);
        }
        other => panic!("expected SetNotificationSound, got {other:?}"),
    }
}

#[test]
fn a_refused_pick_queues_nothing() {
    let mut state = sounds_state();
    state.take_outbox();
    let _ = state.update(Message::NotificationSounds(
        notification_sounds::Message::Pick(notification_sounds::SoundTarget::default_account()),
    ));
    let _ = state.update(Message::NotificationSounds(
        notification_sounds::Message::FilePicked(Err(notification_sounds::PickError::TooLarge)),
    ));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn resetting_a_room_sound_and_setting_volume_queue_commands() {
    let mut state = sounds_state();
    state.take_outbox();
    let target = notification_sounds::SoundTarget::room(RoomId::from("!room:example.org"));
    let _ = state.update(Message::NotificationSounds(
        notification_sounds::Message::Reset(target),
    ));
    match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::ClearNotificationSound { room: Some(r), .. })] => {
            assert_eq!(r.as_str(), "!room:example.org");
        }
        other => panic!("expected ClearNotificationSound, got {other:?}"),
    }
    let _ = state.update(Message::NotificationSounds(
        notification_sounds::Message::SetVolume(250),
    ));
    assert_eq!(
        state.notification_sounds_settings().map(|s| s.volume),
        Some(100)
    );
    match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetNotificationSoundVolume { volume: 100, .. })] => {}
        other => panic!("expected SetNotificationSoundVolume clamped to 100, got {other:?}"),
    }
}

#[test]
fn play_test_uses_the_configured_sound_and_volume() {
    let mut state = sounds_state();
    state.take_intents();
    let _ = state.update(Message::NotificationSounds(
        notification_sounds::Message::PlayTest(notification_sounds::SoundTarget::room(
            RoomId::from("!room:example.org"),
        )),
    ));
    assert_eq!(
        state.take_intents(),
        vec![Intent::PlayNotificationSound {
            path: std::path::PathBuf::from("/data/room.ogg"),
            volume: 75,
        }]
    );
}
