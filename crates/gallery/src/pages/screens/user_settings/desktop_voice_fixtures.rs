//! Fixtures for the Labs, Desktop, Voice & Video and Search tabs: the stored labs flags, the desktop
//! and voice settings, the device lists and the search index state each fixture starts from.

use super::*;

/// The stored value of a Labs switch in its fixture: developer mode as the Labs fixtures store it,
/// the dehydrated devices on in the `labs_dehydrated_*` fixtures (the key entry started it), and
/// the other switches off.
pub(super) fn labs_stored(fixture: &str, key: &str) -> bool {
    if key == DEHYDRATED_DEVICES {
        fixture.starts_with("labs_dehydrated")
    } else {
        key == DEVELOPER_MODE.key
    }
}

/// The stored value of a Desktop tab setting in its fixture. `desktop_minimal` starts minimised and
/// has spell check off; the other fixtures keep the defaults, with the spell check languages set to
/// the two dictionaries the host lists, and a proxy set.
pub(super) fn desktop_value(fixture: &str, key: &str) -> serde_json::Value {
    if key == SPELL_CHECK_LANGUAGES {
        return serde_json::json!(["en_US", "fr_FR"]);
    }
    if key == PROXY_URL {
        return serde_json::json!("http://proxy.example.org:8080");
    }
    let minimal = fixture == "desktop_minimal";
    // The other keys are the switches: only the start minimised is on in the minimal look.
    let on = if key == START_MINIMISED.key {
        minimal
    } else {
        !minimal
    };
    serde_json::json!(on)
}

/// Whether `key` is one of the settings the Desktop tab reads. The other reads a fixture queues
/// (the tabs the dialog opens with) are not answered here.
pub(super) fn is_desktop_key(key: &str) -> bool {
    [
        START_MINIMISED.key,
        MINIMISE_TO_TRAY.key,
        HARDWARE_ACCELERATION.key,
        SPELL_CHECK.key,
        APP_MENU_ENTRY.key,
        SPELL_CHECK_LANGUAGES,
        PROXY_URL,
    ]
    .contains(&key)
}

/// What the host tells the Desktop tab of `fixture`: the dictionaries of the system (English and
/// French, English active); no tray icon and no start at login in `desktop_minimal`; the start at
/// login cannot be read in `desktop_failed`.
pub(super) fn desktop_host(fixture: &str) -> DesktopHost {
    let languages = SpellLanguages {
        available: ["en_GB", "en_US", "fr_FR"].map(str::to_owned).to_vec(),
        active: vec!["en_US".to_owned()],
    };
    match fixture {
        "desktop_minimal" => DesktopHost {
            autostart: Ok(AutostartState::Unsupported),
            languages,
            // The stored value of this fixture is off (see `desktop_value`).
            hardware_acceleration: false,
            tray: false,
            app_menu: false,
        },
        "desktop_failed" => DesktopHost {
            autostart: Err("The start at login cannot be read.".to_owned()),
            languages,
            hardware_acceleration: true,
            tray: true,
            app_menu: true,
        },
        _ => DesktopHost {
            autostart: Ok(AutostartState::Disabled),
            languages,
            hardware_acceleration: true,
            tray: true,
            app_menu: true,
        },
    }
}

/// The stored device of a Voice & Video setting in its fixture: the USB headset as the microphone
/// and the integrated camera; the system default (empty) everywhere else and in
/// `voice_unsupported`.
pub(super) fn voice_value(fixture: &str, key: &str) -> serde_json::Value {
    let stored = match (fixture, key) {
        ("voice_unsupported", _) => "",
        (_, AUDIO_INPUT_DEVICE) => "mic-2",
        (_, VIDEO_INPUT_DEVICE) => "cam-1",
        _ => "",
    };
    serde_json::json!(stored)
}

/// Whether `key` is one of the device settings the Voice & Video tab reads.
pub(super) fn is_voice_key(key: &str) -> bool {
    [AUDIO_INPUT_DEVICE, AUDIO_OUTPUT_DEVICE, VIDEO_INPUT_DEVICE].contains(&key)
}

/// What the host lists for the Voice & Video tab of `fixture`: the microphones, the speakers and
/// the cameras. Nothing in `voice_unsupported`; the microphones fail in `voice_failed`.
pub(super) fn voice_lists(fixture: &str) -> (MediaList, MediaList, MediaList) {
    if fixture == "voice_unsupported" {
        return (
            MediaList::Unsupported,
            MediaList::Unsupported,
            MediaList::Unsupported,
        );
    }
    let device = |id: &str, name: &str, is_default: bool| MediaDevice {
        id: id.to_owned(),
        name: name.to_owned(),
        is_default,
    };
    let microphones = if fixture == "voice_failed" {
        MediaList::Failed("The audio server does not answer.".to_owned())
    } else {
        MediaList::Listed(vec![
            device("mic-1", "Built-in microphone", true),
            device("mic-2", "USB headset", false),
        ])
    };
    (
        microphones,
        MediaList::Listed(vec![device("spk-1", "Speakers", true)]),
        MediaList::Listed(vec![device("cam-1", "Integrated camera", true)]),
    )
}

/// Whether message search is on in the Security & Privacy fixtures: off for `security_search_off`.
pub(super) fn search_enabled(fixture: &str) -> bool {
    fixture != "security_search_off"
}

/// The state of the local index the Security & Privacy fixtures show: crawling for
/// `security_search_crawling` (two of five rooms), unreadable for `security_search_unreadable`
/// and `security_search_reset_failed`, idle otherwise.
pub(super) fn search_index(fixture: &str) -> IndexState {
    match fixture {
        "security_search_crawling" => IndexState::Crawling {
            rooms_done: 2,
            rooms_total: 5,
        },
        "security_search_unreadable" | "security_search_reset_failed" => IndexState::Unreadable,
        _ => IndexState::Idle,
    }
}
