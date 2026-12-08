use super::*;
use crate::harness;
use ui::host::MediaKind;
use ui::screens::user_settings::labs::DEHYDRATED_DEVICE;

fn dump(fixture: &str) -> String {
    let mut page = build(fixture);
    harness::transcript(page.as_mut(), None).expect("dump")
}

#[test]
fn every_fixture_renders() {
    for fixture in page().fixtures {
        let out = dump(fixture);
        assert!(!out.is_empty(), "{fixture} drew nothing");
    }
}

#[test]
fn tabs_are_listed_without_extensions() {
    let out = dump("account");
    assert!(out.contains("Account"), "{out}");
    assert!(out.contains("Notifications"), "{out}");
    assert!(out.contains("Security & Privacy"), "{out}");
    assert!(out.contains("Encryption"), "{out}");
    assert!(out.contains("Appearance"), "{out}");
    assert!(out.contains("Desktop"), "{out}");
    assert!(out.contains("Voice & Video"), "{out}");
    assert!(out.contains("Keyboard"), "{out}");
    assert!(!out.contains("Extensions"), "{out}");
}

#[test]
fn account_shows_the_user_id_and_profile() {
    let out = dump("account");
    assert!(out.contains(fixtures::USER_ID), "{out}");
    assert!(out.contains("Display name"), "{out}");
    assert!(out.contains(fixtures::DISPLAY_NAME), "{out}");
    assert!(out.contains("Remove picture"), "{out}");
    assert!(!out.contains("Loading"), "{out}");
    assert!(!out.contains("Try again"), "{out}");
}

#[test]
fn account_lists_the_email_addresses_and_phone_numbers() {
    let out = dump("account");
    assert!(out.contains(fixtures::EMAIL), "{out}");
    assert!(out.contains("+33612345678"), "{out}");
    assert!(out.contains("Add an email address"), "{out}");
    assert!(!out.contains("No email address on this account."), "{out}");
}

#[test]
fn account_has_the_password_and_deactivation() {
    let out = dump("account");
    assert!(out.contains("Change password"), "{out}");
    assert!(out.contains("Current password"), "{out}");
    assert!(out.contains("Deactivate account"), "{out}");
    assert!(!out.contains("Deactivate my account"), "{out}");
}

#[test]
fn account_no_user_shows_no_user_id() {
    let out = dump("account_no_user");
    assert!(!out.contains(fixtures::USER_ID), "{out}");
}

#[test]
fn account_loading_shows_loading() {
    let out = dump("account_loading");
    assert!(out.contains("Loading"), "{out}");
    assert!(!out.contains("Display name"), "{out}");
}

#[test]
fn account_failed_offers_retry() {
    let out = dump("account_failed");
    assert!(out.contains("Could not load your account."), "{out}");
    assert!(out.contains("Try again"), "{out}");
    assert!(!out.contains("Display name"), "{out}");
}

#[test]
fn account_no_email_says_so() {
    let out = dump("account_no_email");
    assert!(out.contains("No email address on this account."), "{out}");
    assert!(!out.contains(fixtures::EMAIL), "{out}");
}

#[test]
fn account_adding_email_shows_the_link_sent() {
    let out = dump("account_adding_email");
    assert!(out.contains("We sent a link to bob@example.org"), "{out}");
    assert!(!out.contains("Add an email address"), "{out}");
}

#[test]
fn account_password_mismatch_says_so() {
    let out = dump("account_password_mismatch");
    assert!(out.contains("The new passwords do not match."), "{out}");
}

#[test]
fn account_password_wrong_shows_incorrect() {
    let out = dump("account_password_wrong");
    assert!(out.contains("Incorrect password"), "{out}");
}

#[test]
fn account_deactivate_confirm_asks_erase() {
    let out = dump("account_deactivate_confirm");
    assert!(out.contains("Also ask the server to erase"), "{out}");
    assert!(out.contains("Deactivate my account"), "{out}");
}

#[test]
fn account_long_lists_every_address() {
    let out = dump("account_long");
    assert!(out.contains(fixtures::LONG_DISPLAY_NAME), "{out}");
    assert!(out.contains("alice12@example.org"), "{out}");
}

#[test]
fn account_phone_ask_asks_to_confirm_the_removal() {
    let out = dump("account_phone_ask");
    assert!(
        out.contains("Remove +33612345678 from this account?"),
        "{out}"
    );
    assert!(out.contains("Cancel"), "{out}");
}

#[test]
fn account_phone_removing_shows_the_wait() {
    let out = dump("account_phone_removing");
    assert!(out.contains("Removing…"), "{out}");
    assert!(!out.contains("from this account?"), "{out}");
}

#[test]
fn account_phone_failed_says_the_phone_was_not_removed() {
    let out = dump("account_phone_failed");
    assert!(
        out.contains("Could not remove this phone number. Try again."),
        "{out}"
    );
}

#[test]
fn keyboard_lists_the_shortcuts() {
    let out = dump("keyboard");
    assert!(out.contains("Quick switcher"), "{out}");
    // The combo text depends on the OS ("Ctrl + K" or "⌘ K"): compare with the keymap's own.
    for binding in ui::keymap::defaults()
        .iter()
        .filter(|binding| binding.supported)
    {
        let combo = ui::keymap::combo_text(binding.keys);
        assert!(out.contains(&combo), "{combo} missing:\n{out}");
    }
    assert!(out.contains("Navigation"), "{out}");
    assert!(!out.contains("Open user settings"), "{out}");
    assert!(!out.contains(fixtures::USER_ID), "{out}");
}

#[test]
fn notifications_shows_the_settings() {
    let out = dump("notifications");
    assert!(out.contains("Default notifications"), "{out}");
    assert!(out.contains("Direct messages"), "{out}");
    assert!(out.contains("Group chats"), "{out}");
    assert!(out.contains("Email notifications"), "{out}");
    assert!(out.contains("lattice"), "{out}");
    assert!(out.contains("release"), "{out}");
    assert!(!out.contains("Loading"), "{out}");
    assert!(!out.contains("Try again"), "{out}");
}

#[test]
fn notifications_loading_shows_loading() {
    let out = dump("notifications_loading");
    assert!(out.contains("Loading"), "{out}");
    assert!(!out.contains("Default notifications"), "{out}");
}

#[test]
fn notifications_failed_offers_retry() {
    let out = dump("notifications_failed");
    assert!(
        out.contains("Could not load notification settings."),
        "{out}"
    );
    assert!(out.contains("Try again"), "{out}");
    assert!(!out.contains("Default notifications"), "{out}");
}

#[test]
fn notifications_no_email_says_so() {
    let out = dump("notifications_no_email");
    assert!(out.contains("No email address gets notifications"), "{out}");
    assert!(!out.contains("alice@example.org"), "{out}");
}

#[test]
fn notifications_long_lists_every_keyword() {
    let out = dump("notifications_long");
    assert!(out.contains("keyword1"), "{out}");
    assert!(out.contains("keyword12"), "{out}");
    assert!(out.contains("Email notifications"), "{out}");
    assert!(!out.contains("Loading"), "{out}");
}

#[test]
fn notifications_change_failed_says_so_and_shows_the_stored_value() {
    let out = dump("notifications_change_failed");
    assert!(
        out.contains("Could not save the change. Settings were reloaded."),
        "{out}"
    );
    assert!(out.contains("Default notifications"), "{out}");
    assert!(!out.contains("Try again"), "{out}");
}

#[test]
fn labs_shows_the_developer_group() {
    let out = dump("labs");
    assert!(out.contains("Labs"), "{out}");
    assert!(out.contains("Developer"), "{out}");
    assert!(!out.contains("Could not read these settings"), "{out}");
}

#[test]
fn labs_failed_says_so() {
    let out = dump("labs_failed");
    assert!(out.contains("Could not read these settings"), "{out}");
    assert!(out.contains("Developer"), "{out}");
}

/// Applies a Labs message to the page of `fixture` as the view sends it, and returns the log
/// of what it queued (the switches have no text in the dump, so the log is what is checked).
fn labs_log(fixture: &str, message: ui::screens::user_settings::labs::Message) -> Vec<String> {
    let mut page = build(fixture);
    page.take_log();
    page.update(&PageMsg::new(app::Message::UserSettings(Message::Labs(
        message,
    ))));
    page.take_log()
}

#[test]
fn labs_developer_mode_off_writes_the_account_setting() {
    use ui::screens::user_settings::labs::Message::Toggle;
    // The fixture stores developer mode on, so turning it off is a change.
    let log = labs_log("labs", Toggle(DEVELOPER_MODE, false));
    let write = log
        .iter()
        .find(|line| line.starts_with("cmd: "))
        .expect("a write");
    assert!(write.contains("Set"), "{log:?}");
    assert!(write.contains("key: \"developerMode\""), "{log:?}");
    assert!(write.contains("level: Account"), "{log:?}");
    assert!(write.contains("value: Bool(false)"), "{log:?}");
}

#[test]
fn labs_developer_mode_on_when_stored_on_writes_nothing() {
    use ui::screens::user_settings::labs::Message::Toggle;
    let log = labs_log("labs", Toggle(DEVELOPER_MODE, true));
    assert!(!log.iter().any(|line| line.starts_with("cmd: ")), "{log:?}");
}

#[test]
fn labs_show_hidden_events_writes_the_device_setting() {
    use lattice_core::api::settings::SHOW_HIDDEN_EVENTS;
    use ui::screens::user_settings::labs::Message::Toggle;
    let log = labs_log("labs", Toggle(SHOW_HIDDEN_EVENTS, true));
    let write = log
        .iter()
        .find(|line| line.starts_with("cmd: "))
        .expect("a write");
    assert!(
        write.contains("key: \"showHiddenEventsInTimeline\""),
        "{log:?}"
    );
    assert!(write.contains("level: Device"), "{log:?}");
    assert!(write.contains("value: Bool(true)"), "{log:?}");
}

#[test]
fn labs_failed_switches_write_nothing() {
    use ui::screens::user_settings::labs::Message::Toggle;
    // The reads failed: the switches are disabled until the tab is selected again.
    let log = labs_log("labs_failed", Toggle(DEVELOPER_MODE, false));
    assert!(!log.iter().any(|line| line.starts_with("cmd: ")), "{log:?}");
    let log = labs_log("labs_failed", Toggle(DEHYDRATED_DEVICE, true));
    assert!(!log.iter().any(|line| line.starts_with("cmd: ")), "{log:?}");
}

#[test]
fn labs_dehydrated_shows_the_hint_without_a_state_until_reported() {
    let out = dump("labs");
    assert!(out.contains("Lets this account receive room keys"), "{out}");
    assert!(!out.contains("The dehydrated device is set up."), "{out}");
}

#[test]
fn labs_dehydrated_on_shows_the_started_state() {
    let out = dump("labs_dehydrated_on");
    assert!(out.contains("Lets this account receive room keys"), "{out}");
    assert!(out.contains("The dehydrated device is set up."), "{out}");
    assert!(!out.contains("does not support it"), "{out}");
}

#[test]
fn labs_dehydrated_unsupported_says_the_server_does_not_support_it() {
    let out = dump("labs_dehydrated_unsupported");
    assert!(
        out.contains("This homeserver does not support it."),
        "{out}"
    );
    assert!(!out.contains("The dehydrated device is set up."), "{out}");
}

#[test]
fn labs_dehydrated_failed_says_the_start_failed() {
    let out = dump("labs_dehydrated_failed");
    assert!(
        out.contains("Could not set up the dehydrated device."),
        "{out}"
    );
    assert!(!out.contains("does not support it"), "{out}");
}

#[test]
fn labs_dehydrated_switch_on_writes_the_device_setting() {
    use ui::screens::user_settings::labs::Message::Toggle;
    // Stored off on the Labs fixture: turning it on is the one write.
    let log = labs_log("labs", Toggle(DEHYDRATED_DEVICE, true));
    let writes: Vec<&String> = log
        .iter()
        .filter(|line| line.starts_with("cmd: "))
        .collect();
    assert_eq!(writes.len(), 1, "{log:?}");
    let write = writes[0];
    assert!(write.contains("Set"), "{log:?}");
    assert!(
        write.contains("key: \"feature_dehydrated_devices\""),
        "{log:?}"
    );
    assert!(write.contains("level: Device"), "{log:?}");
    assert!(write.contains("value: Bool(true)"), "{log:?}");
}

#[test]
fn labs_dehydrated_switch_off_writes_the_device_setting() {
    use ui::screens::user_settings::labs::Message::Toggle;
    // Stored on in the dehydrated fixtures: turning it off is the one write, and it sets false.
    let log = labs_log("labs_dehydrated_on", Toggle(DEHYDRATED_DEVICE, false));
    let writes: Vec<&String> = log
        .iter()
        .filter(|line| line.starts_with("cmd: "))
        .collect();
    assert_eq!(writes.len(), 1, "{log:?}");
    let write = writes[0];
    assert!(
        write.contains("key: \"feature_dehydrated_devices\""),
        "{log:?}"
    );
    assert!(write.contains("level: Device"), "{log:?}");
    assert!(write.contains("value: Bool(false)"), "{log:?}");
}

/// Applies a Desktop message to the page of `fixture` as the view sends it, and returns the log
/// of what it queued. The switches have no text in the dump, so the log is what is checked.
fn desktop_log(fixture: &str, message: desktop::Message) -> Vec<String> {
    let mut page = build(fixture);
    page.take_log();
    page.update(&PageMsg::new(app::Message::UserSettings(Message::Desktop(
        message,
    ))));
    page.take_log()
}

#[test]
fn desktop_shows_the_startup_and_spell_groups() {
    let out = dump("desktop");
    assert!(out.contains("Start-up and window behaviour"), "{out}");
    assert!(out.contains("Spell check"), "{out}");
    assert!(!out.contains("next time"), "no passive restart hint: {out}");
    assert!(
        !out.contains("Restart now"),
        "nothing to restart yet: {out}"
    );
    assert!(!out.contains("Could not read these settings"), "{out}");
    assert!(!out.contains("Could not read whether"), "{out}");
}

/// The Desktop tab of `fixture` after `message`, as the dump shows it.
fn desktop_dump_after(fixture: &str, message: desktop::Message) -> String {
    let mut page = build(fixture);
    page.update(&PageMsg::new(app::Message::UserSettings(Message::Desktop(
        message,
    ))));
    harness::transcript(page.as_mut(), None).expect("dump")
}

#[test]
fn desktop_offers_a_restart_when_the_renderer_would_change() {
    use lattice_core::api::settings::HARDWARE_ACCELERATION;
    let out = desktop_dump_after(
        "desktop",
        desktop::Message::Toggle(HARDWARE_ACCELERATION, false),
    );
    assert!(
        out.contains("The graphics renderer changes when Lattice restarts."),
        "{out}"
    );
    assert!(out.contains("Restart now"), "{out}");
}

#[test]
fn desktop_restart_now_asks_the_app_to_restart() {
    let log = desktop_log("desktop", desktop::Message::RestartNow);
    assert!(
        log.iter().any(|line| line == "intent: restart app"),
        "{log:?}"
    );
}

#[test]
fn desktop_shows_the_network_proxy() {
    let out = dump("desktop");
    assert!(out.contains("Network proxy"), "{out}");
    assert!(out.contains("Save proxy"), "{out}");
    assert!(
        !out.contains("once Lattice restarts"),
        "the note comes after a save: {out}"
    );
}

#[test]
fn desktop_asks_the_host_on_selection() {
    // The reads the tab queues are answered by the fixture, so only the host request is logged.
    let mut page = build("desktop");
    let log = page.take_log();
    assert!(
        log.iter().any(|line| line == "intent: load desktop"),
        "{log:?}"
    );
    assert!(!log.iter().any(|line| line.starts_with("cmd: ")), "{log:?}");
}

#[test]
fn desktop_minimal_has_no_autostart_to_set() {
    // The host cannot set the start at login here: the switch is not shown and asks nothing.
    let log = desktop_log("desktop_minimal", desktop::Message::SetAutostart(true));
    assert!(
        !log.iter()
            .any(|line| line.starts_with("intent: set autostart")),
        "{log:?}"
    );
    let out = dump("desktop_minimal");
    assert!(out.contains("Start-up and window behaviour"), "{out}");
    assert!(!out.contains("Could not read whether"), "{out}");
}

#[test]
fn desktop_autostart_switch_asks_the_host() {
    let log = desktop_log("desktop", desktop::Message::SetAutostart(true));
    assert!(
        log.iter().any(|line| line == "intent: set autostart true"),
        "{log:?}"
    );
}

#[test]
fn desktop_toggle_writes_the_device_setting() {
    use lattice_core::api::settings::START_MINIMISED;
    let log = desktop_log("desktop", desktop::Message::Toggle(START_MINIMISED, true));
    let write = log
        .iter()
        .find(|line| line.starts_with("cmd: "))
        .expect("a write");
    assert!(write.contains("key: \"Lattice.startMinimised\""), "{log:?}");
    assert!(write.contains("level: Device"), "{log:?}");
    assert!(write.contains("value: Bool(true)"), "{log:?}");
}

#[test]
fn desktop_language_toggle_writes_the_sorted_array() {
    let log = desktop_log(
        "desktop",
        desktop::Message::ToggleLanguage("en_GB".to_owned(), true),
    );
    let write = log
        .iter()
        .find(|line| line.starts_with("cmd: "))
        .expect("a write");
    assert!(
        write.contains("key: \"Lattice.spellCheckLanguages\""),
        "{log:?}"
    );
    assert!(
        write.contains("Array [String(\"en_GB\"), String(\"en_US\"), String(\"fr_FR\")]"),
        "{log:?}"
    );
}

#[test]
fn desktop_failed_says_so_and_offers_retry() {
    let out = dump("desktop_failed");
    assert!(
        out.contains("Could not read these settings. Select the tab again to retry."),
        "{out}"
    );
    assert!(
        out.contains("Could not read whether Lattice starts at login."),
        "{out}"
    );
}

#[test]
fn desktop_failed_switches_write_nothing() {
    use lattice_core::api::settings::START_MINIMISED;
    // The reads failed: the switches are disabled until the tab is selected again.
    let log = desktop_log(
        "desktop_failed",
        desktop::Message::Toggle(START_MINIMISED, true),
    );
    assert!(!log.iter().any(|line| line.starts_with("cmd: ")), "{log:?}");
}

/// Applies a Voice & Video message to the page of `fixture` as the view sends it, and returns
/// the log of what it queued.
fn voice_log(fixture: &str, message: voice::Message) -> Vec<String> {
    let mut page = build(fixture);
    page.take_log();
    page.update(&PageMsg::new(app::Message::UserSettings(Message::Voice(
        message,
    ))));
    page.take_log()
}

#[test]
fn voice_shows_the_devices_and_the_stored_choice() {
    let out = dump("voice");
    assert!(out.contains("Devices"), "{out}");
    assert!(out.contains("Microphone"), "{out}");
    assert!(out.contains("Speaker"), "{out}");
    assert!(out.contains("Camera"), "{out}");
    assert!(!out.contains("Could not"), "{out}");
}

#[test]
fn voice_asks_the_host_on_selection() {
    // The reads the tab queues are answered by the fixture, so only the host request is logged.
    let mut page = build("voice");
    let log = page.take_log();
    assert!(
        log.iter().any(|line| line == "intent: list media devices"),
        "{log:?}"
    );
    assert!(!log.iter().any(|line| line.starts_with("cmd: ")), "{log:?}");
}

#[test]
fn voice_choose_writes_the_device_setting() {
    let log = voice_log(
        "voice",
        voice::Message::Choose(MediaKind::Microphone, "mic-1".to_owned()),
    );
    assert!(
        log.iter()
            .any(|line| line.starts_with("cmd: ") && line.contains(AUDIO_INPUT_DEVICE)),
        "{log:?}"
    );
}

#[test]
fn voice_choosing_the_stored_device_writes_nothing() {
    let log = voice_log(
        "voice",
        voice::Message::Choose(MediaKind::Microphone, "mic-2".to_owned()),
    );
    assert!(!log.iter().any(|line| line.starts_with("cmd: ")), "{log:?}");
}

#[test]
fn voice_refresh_asks_the_host_again() {
    let log = voice_log("voice", voice::Message::Refresh);
    assert!(
        log.iter().any(|line| line == "intent: list media devices"),
        "{log:?}"
    );
}

#[test]
fn voice_unsupported_says_so() {
    let out = dump("voice_unsupported");
    assert!(
        out.contains("This build cannot list these devices."),
        "{out}"
    );
}

#[test]
fn voice_failed_says_so_and_offers_retry() {
    let out = dump("voice_failed");
    assert!(
        out.contains("Could not read these settings. Select the tab again to retry."),
        "{out}"
    );
    assert!(
        out.contains("Could not list the devices. Try again."),
        "{out}"
    );
}

#[test]
fn voice_failed_choose_writes_nothing() {
    // The reads failed: the stored choice is not known, so no choice is taken.
    let log = voice_log(
        "voice_failed",
        voice::Message::Choose(MediaKind::Speaker, "spk-1".to_owned()),
    );
    assert!(!log.iter().any(|line| line.starts_with("cmd: ")), "{log:?}");
}

#[test]
fn help_shows_the_version_and_the_copy_button() {
    let out = dump("help");
    assert!(
        out.contains(&ui::screens::user_settings::help::version_line()),
        "{out}"
    );
    assert!(out.contains("Copy"), "{out}");
    assert!(out.contains("Attributions"), "{out}");
}

#[test]
fn help_update_available_shows_the_restart_button() {
    let out = dump("help_update_available");
    assert!(out.contains("Version 9.9.9 is available."), "{out}");
    assert!(out.contains("Restart to update"), "{out}");
    assert!(!out.contains("Check for update"), "{out}");
}

#[test]
fn help_update_failed_shows_the_error_and_the_check_button() {
    let out = dump("help_update_failed");
    assert!(
        out.contains("Error encountered (network unreachable)."),
        "{out}"
    );
    assert!(out.contains("Check for update"), "{out}");
}

#[test]
fn help_update_checking_and_installing_show_their_status() {
    let out = dump("help_update_checking");
    assert!(out.contains("Checking for an update…"), "{out}");
    let out = dump("help_update_installing");
    assert!(out.contains("Downloading update…"), "{out}");
    assert!(!out.contains("Restart to update"), "{out}");
}

#[test]
fn help_shows_the_links_the_licence_and_the_homeserver() {
    let out = dump("help");
    assert!(out.contains("FAQ"), "{out}");
    assert!(out.contains("Source code"), "{out}");
    assert!(out.contains("Report an issue"), "{out}");
    assert!(out.contains("Keyboard shortcuts"), "{out}");
    assert!(
        out.contains("GNU Affero General Public License v3.0"),
        "{out}"
    );
    assert!(out.contains("Read the full licence"), "{out}");
    assert!(
        out.contains("Homeserver: https://matrix.example.org"),
        "{out}"
    );
}

#[test]
fn help_long_homeserver_shows_the_whole_url() {
    let out = dump("help_long_homeserver");
    assert!(out.contains(fixtures::LONG_HOMESERVER), "{out}");
    assert!(out.contains("Advanced"), "{out}");
}

#[test]
fn security_lists_the_ignored_users() {
    let out = dump("security");
    assert!(out.contains("Ignored users"), "{out}");
    assert!(out.contains("@bob:example.org"), "{out}");
    assert!(out.contains("@carol:example.org"), "{out}");
    assert!(out.contains("@spam-bot:matrix.example"), "{out}");
    assert!(out.contains("Unignore"), "{out}");
    assert!(!out.contains("Loading"), "{out}");
    assert!(!out.contains("Try again"), "{out}");
}

#[test]
fn security_loading_shows_loading() {
    let out = dump("security_loading");
    assert!(out.contains("Loading ignored users"), "{out}");
    assert!(!out.contains("@bob:example.org"), "{out}");
}

#[test]
fn security_empty_says_so() {
    let out = dump("security_empty");
    assert!(out.contains("You have no ignored users."), "{out}");
    assert!(!out.contains("Unignore"), "{out}");
}

#[test]
fn security_failed_offers_retry() {
    let out = dump("security_failed");
    assert!(
        out.contains("The ignored users could not be loaded."),
        "{out}"
    );
    assert!(out.contains("Try again"), "{out}");
    assert!(!out.contains("Unignore"), "{out}");
}

#[test]
fn security_long_lists_every_user() {
    let out = dump("security_long");
    assert!(out.contains("@user12:example.org"), "{out}");
}

#[test]
fn security_unignoring_shows_progress() {
    let out = dump("security_unignoring");
    assert!(out.contains("Unignoring…"), "{out}");
    assert!(out.contains("@carol:example.org"), "{out}");
    assert!(!out.contains("could not be unignored"), "{out}");
}

#[test]
fn security_unignore_failed_marks_the_row() {
    let out = dump("security_unignore_failed");
    assert!(
        out.contains("The user could not be unignored. Try again."),
        "{out}"
    );
    assert!(out.contains("@bob:example.org"), "{out}");
    assert!(!out.contains("Unignoring…"), "{out}");
}

#[test]
fn security_invite_rules_shows_the_switch() {
    let out = dump("security_invite_rules");
    assert!(out.contains("Allow users to invite you to rooms"), "{out}");
}

#[test]
fn security_invite_rules_unsupported_says_so() {
    let out = dump("security_invite_rules_unsupported");
    assert!(out.contains("does not offer this feature"), "{out}");
}

#[test]
fn security_invite_rules_failed_says_so() {
    let out = dump("security_invite_rules_failed");
    assert!(out.contains("could not be loaded"), "{out}");
}

#[test]
fn security_search_idle_shows_the_index() {
    let out = dump("security_search_idle");
    assert!(out.contains("Message search"), "{out}");
    assert!(out.contains("Local index up to date"), "{out}");
    assert!(!out.contains("Not currently indexing"), "{out}");
    assert!(out.contains("If disabled"), "{out}");
    assert!(
        out.contains("Indexed rooms: 4. Space used: 3.0 MB."),
        "{out}"
    );
    assert!(!out.contains("Loading"), "{out}");
}

#[test]
fn security_search_crawling_shows_progress() {
    let out = dump("security_search_crawling");
    assert!(
        out.contains("Indexing messages: 2 out of 5 rooms."),
        "{out}"
    );
    assert!(!out.contains("Not currently indexing"), "{out}");
}

#[test]
fn security_search_off_hides_the_index() {
    let out = dump("security_search_off");
    assert!(out.contains("Message search"), "{out}");
    assert!(!out.contains("If disabled"), "{out}");
    assert!(!out.contains("Indexed rooms"), "{out}");
}

#[test]
fn security_search_unreadable_offers_reset() {
    let out = dump("security_search_unreadable");
    assert!(out.contains("Reset search index"), "{out}");
}

#[test]
fn security_search_load_failed_says_so() {
    let out = dump("security_search_load_failed");
    assert!(
        out.contains("The message search status could not be loaded."),
        "{out}"
    );
    assert!(!out.contains("Reset search index"), "{out}");
}

#[test]
fn security_search_save_failed_says_so() {
    let out = dump("security_search_save_failed");
    assert!(
        out.contains("The setting could not be saved. Try again."),
        "{out}"
    );
    assert!(out.contains("Message search"), "{out}");
}

#[test]
fn security_search_reset_failed_says_so() {
    let out = dump("security_search_reset_failed");
    assert!(
        out.contains("The search index could not be reset. Try again."),
        "{out}"
    );
    assert!(out.contains("Reset search index"), "{out}");
}

#[test]
fn security_invites_offers_the_bulk_options() {
    let out = dump("security_invites");
    assert!(out.contains("Bulk options"), "{out}");
    assert!(out.contains("Accept all 2 invites"), "{out}");
    assert!(out.contains("Reject all 2 invites"), "{out}");
    assert!(!out.contains("Answering the invites…"), "{out}");
}

#[test]
fn security_invites_busy_shows_progress() {
    let out = dump("security_invites_busy");
    assert!(out.contains("Bulk options"), "{out}");
    assert!(out.contains("Answering the invites…"), "{out}");
    assert!(out.contains("Accept all 2 invites"), "{out}");
}

#[test]
fn encryption_shows_the_device_and_recovery() {
    let out = dump("encryption");
    assert!(out.contains("This device is verified."), "{out}");
    assert!(out.contains("Recovery is on."), "{out}");
    assert!(out.contains("Key backup is on."), "{out}");
    assert!(out.contains("Change recovery key"), "{out}");
    assert!(out.contains("Turn off recovery"), "{out}");
    assert!(out.contains("Reset cryptographic identity"), "{out}");
    assert!(!out.contains("Verify this device"), "{out}");
    assert!(!out.contains("Set up recovery"), "{out}");
    assert!(!out.contains("Loading encryption status"), "{out}");
}

#[test]
fn encryption_loading_shows_loading() {
    let out = dump("encryption_loading");
    assert!(out.contains("Loading encryption status…"), "{out}");
    assert!(!out.contains("This device is verified."), "{out}");
    assert!(!out.contains("Turn off recovery"), "{out}");
}

#[test]
fn encryption_unverified_offers_verification() {
    let out = dump("encryption_unverified");
    assert!(out.contains("This device is not verified."), "{out}");
    assert!(out.contains("Verify this device"), "{out}");
    assert!(!out.contains("This device is verified."), "{out}");
}

#[test]
fn encryption_recovery_disabled_offers_set_up() {
    let out = dump("encryption_recovery_disabled");
    assert!(out.contains("Recovery is off."), "{out}");
    assert!(out.contains("Set up recovery"), "{out}");
    assert!(!out.contains("Turn off recovery"), "{out}");
    assert!(!out.contains("Change recovery key"), "{out}");
}

#[test]
fn encryption_recovery_incomplete_offers_the_key() {
    let out = dump("encryption_recovery_incomplete");
    assert!(
        out.contains("does not have your encryption keys yet"),
        "{out}"
    );
    assert!(out.contains("Enter recovery key"), "{out}");
    assert!(!out.contains("Set up recovery"), "{out}");
}

#[test]
fn encryption_turn_off_asks_in_place() {
    let out = dump("encryption_turn_off_confirm");
    assert!(out.contains("Turning off recovery deletes"), "{out}");
    assert!(out.contains("Confirm"), "{out}");
    assert!(out.contains("Cancel"), "{out}");
    assert!(!out.contains("Turn off recovery"), "{out}");
}

#[test]
fn encryption_turn_off_failed_shows_the_error() {
    let out = dump("encryption_turn_off_failed");
    assert!(
        out.contains("Recovery could not be turned off. Try again."),
        "{out}"
    );
    assert!(out.contains("Turn off recovery"), "{out}");
}

#[test]
fn encryption_turn_off_busy_shows_progress() {
    let out = dump("encryption_turn_off_busy");
    assert!(out.contains("Turning off…"), "{out}");
    assert!(!out.contains("Turn off recovery"), "{out}");
    assert!(!out.contains("text \"Confirm\""), "{out}");
}

#[test]
fn encryption_backing_up_shows_the_count() {
    let out = dump("encryption_backing_up");
    assert!(out.contains("Backing up keys: 4 of 10"), "{out}");
    assert!(!out.contains("Key backup is on."), "{out}");
}

#[test]
fn encryption_restoring_shows_the_download_without_counts() {
    let out = dump("encryption_restoring");
    assert!(
        out.contains("Keys are being downloaded from the key backup…"),
        "{out}"
    );
}

#[test]
fn encryption_not_set_up_says_so_and_offers_set_up() {
    let out = dump("encryption_not_set_up");
    assert!(
        out.contains("Cross-signing is not set up for this account yet."),
        "{out}"
    );
    assert!(out.contains("Set up recovery"), "{out}");
    assert!(!out.contains("Verify this device"), "{out}");
    assert!(!out.contains("Turn off recovery"), "{out}");
}

#[test]
fn encryption_dark_shows_the_tab() {
    let out = dump("encryption_dark");
    assert!(out.contains("Export room keys"), "{out}");
    assert!(out.contains("Import room keys"), "{out}");
    assert!(!out.contains(fixtures::USER_ID), "{out}");
}

#[test]
fn encryption_export_form_shows_the_passphrases() {
    let out = dump("encryption_export_form");
    assert!(out.contains("Export room keys"), "{out}");
    assert!(out.contains("text_input \"•"), "{out}");
    assert!(!out.contains("could not be exported"), "{out}");
    assert!(!out.contains("Keys exported"), "{out}");
    assert!(!out.contains("export-passphrase"), "{out}");
}

#[test]
fn encryption_export_failed_shows_the_error() {
    let out = dump("encryption_export_failed");
    assert!(
        out.contains("The room keys could not be exported. Try again."),
        "{out}"
    );
    assert!(!out.contains("Keys exported"), "{out}");
    assert!(!out.contains("export-passphrase"), "{out}");
}

#[test]
fn encryption_import_form_shows_the_file() {
    let out = dump("encryption_import_form");
    assert!(out.contains("Import room keys"), "{out}");
    assert!(out.contains("File: keys.txt"), "{out}");
    assert!(!out.contains("could not be imported"), "{out}");
    assert!(!out.contains("import-passphrase"), "{out}");
}

#[test]
fn encryption_import_done_shows_the_counts() {
    let out = dump("encryption_import_done");
    assert!(out.contains("Imported 3 of 5 keys"), "{out}");
    assert!(!out.contains("File: keys.txt"), "{out}");
    assert!(!out.contains("could not be imported"), "{out}");
}

#[test]
fn sessions_lists_the_devices() {
    let out = dump("sessions");
    assert!(out.contains("Current device"), "{out}");
    assert!(out.contains("Lattice on Linux"), "{out}");
    assert!(out.contains("Bob's phone"), "{out}");
    assert!(out.contains("Remove all other devices (2)"), "{out}");
    assert!(out.contains("Rename"), "{out}");
    assert!(out.contains("Remove"), "{out}");
    assert!(out.contains("Last activity:"), "{out}");
    assert!(!out.contains("Loading devices"), "{out}");
    assert!(!out.contains("Manage"), "{out}");
}

#[test]
fn sessions_rename_failed_says_so() {
    let out = dump("sessions_rename_failed");
    assert!(out.contains("Failed to set device name"), "{out}");
    assert!(out.contains("Rename device"), "{out}");
    assert!(out.contains("Work phone"), "{out}");
}

#[test]
fn sessions_loading_shows_loading() {
    let out = dump("sessions_loading");
    assert!(out.contains("Loading devices…"), "{out}");
    assert!(!out.contains("Bob's phone"), "{out}");
}

#[test]
fn sessions_failed_offers_retry() {
    let out = dump("sessions_failed");
    assert!(out.contains("The devices could not be loaded."), "{out}");
    assert!(out.contains("Try again"), "{out}");
    assert!(!out.contains("Rename"), "{out}");
}

#[test]
fn sessions_empty_says_so() {
    let out = dump("sessions_empty");
    assert!(out.contains("No devices found."), "{out}");
    assert!(out.contains("Lattice on Linux"), "{out}");
    assert!(!out.contains("Remove all other devices"), "{out}");
}

#[test]
fn sessions_long_lists_every_device() {
    let out = dump("sessions_long");
    assert!(out.contains("Session 12"), "{out}");
    assert!(out.contains(fixtures::LONG_DEVICE_NAME), "{out}");
    assert!(out.contains("Remove all other devices (14)"), "{out}");
}

#[test]
fn sessions_sign_out_form_asks_the_password() {
    let out = dump("sessions_sign_out_form");
    assert!(out.contains("Confirm removing these devices"), "{out}");
    assert!(out.contains("Sign out selected (1)"), "{out}");
    assert!(!out.contains("Incorrect password"), "{out}");
}

#[test]
fn sessions_wrong_password_shows_the_error() {
    let out = dump("sessions_wrong_password");
    assert!(out.contains("Incorrect password"), "{out}");
    assert!(out.contains("Confirm removing these devices"), "{out}");
    assert!(!out.contains("wrong"), "{out}");
}

#[test]
fn sessions_oidc_offers_the_provider() {
    let out = dump("sessions_oidc");
    assert!(
        out.contains("Your account provider manages these devices."),
        "{out}"
    );
    assert!(out.contains("Manage"), "{out}");
    assert!(!out.contains("Rename"), "{out}");
}

#[test]
fn sessions_dark_shows_the_tab() {
    let out = dump("sessions_dark");
    assert!(out.contains("Current device"), "{out}");
    assert!(out.contains("Other devices"), "{out}");
}

#[test]
fn sessions_link_qr_shows_the_grant_panel() {
    let out = dump("sessions_link_qr");
    assert!(out.contains("Link new device"), "{out}");
    assert!(
        out.contains("Scan the QR code with another device"),
        "{out}"
    );
    assert!(out.contains("Cancel"), "{out}");
    assert!(!out.contains("Show QR code"), "{out}");
}

#[test]
fn sessions_link_qr_dark_shows_the_grant_panel() {
    let out = dump("sessions_link_qr_dark");
    assert!(out.contains("Link new device"), "{out}");
    assert!(
        out.contains("Scan the QR code with another device"),
        "{out}"
    );
}

#[test]
fn sessions_link_check_code_asks_for_the_number() {
    let out = dump("sessions_link_check_code");
    assert!(
        out.contains("Enter the number shown on your other device"),
        "{out}"
    );
    assert!(out.contains("Cancel"), "{out}");
}

#[test]
fn sessions_link_approval_offers_the_approval_page() {
    let out = dump("sessions_link_approval");
    assert!(
        out.contains("Approve the sign-in with your account provider"),
        "{out}"
    );
    assert!(out.contains("Open the approval page"), "{out}");
    assert!(out.contains("I approved the sign-in"), "{out}");
}

#[test]
fn sessions_link_done_says_the_device_is_signed_in() {
    let out = dump("sessions_link_done");
    assert!(out.contains("The new device is signed in."), "{out}");
    assert!(out.contains("Close"), "{out}");
    assert!(!out.contains("Cancel"), "{out}");
}

#[test]
fn sessions_link_needs_cross_signing_says_why() {
    let out = dump("sessions_link_needs_cross_signing");
    assert!(
        out.contains("Set up encryption (cross-signing) on this device first"),
        "{out}"
    );
    assert!(out.contains("Close"), "{out}");
    assert!(!out.contains("Cancel"), "{out}");
}

#[test]
fn sessions_link_unsupported_says_why() {
    for fixture in [
        "sessions_link_unsupported",
        "sessions_link_unsupported_dark",
    ] {
        let out = dump(fixture);
        assert!(
            out.contains("This homeserver does not support linking a device by QR code"),
            "{out}"
        );
        assert!(out.contains("Close"), "{out}");
    }
}

#[test]
fn sessions_link_failed_says_so() {
    for fixture in ["sessions_link_failed", "sessions_link_failed_dark"] {
        let out = dump(fixture);
        assert!(
            out.contains("The new device could not be linked. Try again."),
            "{out}"
        );
        assert!(out.contains("Close"), "{out}");
    }
}

#[test]
fn sessions_link_approve_waits_for_the_page_to_open() {
    let out = dump("sessions_link_approval");
    assert!(out.contains("I approved the sign-in"), "{out}");
    assert!(
        out.contains("Open the approval page, approve the sign-in there"),
        "{out}"
    );
}

#[test]
fn preferences_shows_the_sections() {
    let out = dump("preferences");
    // The dropdown's selected text is drawn by the renderer, so the dump shows only the label.
    assert!(out.contains("Language"), "{out}");
    assert!(out.contains("Spaces"), "{out}");
    assert!(out.contains("Presence"), "{out}");
    assert!(
        out.contains("Share your activity and status with others."),
        "{out}"
    );
    assert!(out.contains("Timeline"), "{out}");
    assert!(out.contains("Link previews"), "{out}");
    assert!(out.contains("Room directory"), "{out}");
    assert!(!out.contains("Loading preferences"), "{out}");
    assert!(!out.contains("Try again"), "{out}");
    assert!(!out.contains("Could not save"), "{out}");
}

#[test]
fn preferences_loading_shows_loading() {
    let out = dump("preferences_loading");
    assert!(out.contains("Loading preferences…"), "{out}");
    assert!(!out.contains("Presence"), "{out}");
}

#[test]
fn preferences_failed_offers_retry() {
    let out = dump("preferences_failed");
    assert!(
        out.contains("The preferences could not be loaded."),
        "{out}"
    );
    assert!(out.contains("Try again"), "{out}");
    assert!(!out.contains("Presence"), "{out}");
}

#[test]
fn preferences_set_failed_says_so() {
    let out = dump("preferences_set_failed");
    assert!(
        out.contains("Could not save the change. Try again."),
        "{out}"
    );
    assert!(out.contains("Presence"), "{out}");
}

#[test]
fn preferences_switched_shows_the_sections() {
    let out = dump("preferences_switched");
    assert!(out.contains("Composer"), "{out}");
    assert!(out.contains("Code blocks"), "{out}");
}

#[test]
fn sidebar_shows_the_spaces_to_show() {
    let out = dump("sidebar");
    assert!(out.contains("Spaces to show"), "{out}");
    assert!(
        out.contains(
            "Spaces are ways to group rooms and people. Alongside the spaces you're in, you can use some pre-built ones too."
        ),
        "{out}"
    );
    assert!(out.contains("Home"), "{out}");
    assert!(
        out.contains("Home is useful for getting an overview of everything."),
        "{out}"
    );
    assert!(!out.contains("Loading preferences"), "{out}");
}

#[test]
fn sidebar_all_rooms_on_shows_the_page() {
    let out = dump("sidebar_all_rooms_on");
    assert!(out.contains("Spaces to show"), "{out}");
    assert!(!out.contains("Could not save"), "{out}");
}

// The labels of the radio buttons, the toggle and the dropdown are drawn by iced widgets the
// dump does not list, so these tests check the tab shown; the choices are checked in the
// unit tests of `screens::user_settings::appearance`.
#[test]
fn appearance_shows_the_tab() {
    let out = dump("appearance");
    assert!(out.contains("Theme"), "{out}");
    assert!(out.contains("Text size"), "{out}");
    assert!(!out.contains(fixtures::USER_ID), "{out}");
}

#[test]
fn appearance_dark_shows_the_tab() {
    let out = dump("appearance_dark");
    assert!(out.contains("Theme"), "{out}");
    assert!(out.contains("Text size"), "{out}");
    assert!(!out.contains(fixtures::USER_ID), "{out}");
}

#[test]
fn appearance_system_font_shows_the_font_field() {
    let out = dump("appearance_system_font");
    assert!(out.contains("Font"), "{out}");
    assert!(out.contains("Atkinson Hyperlegible"), "{out}");
    assert!(!out.contains("next time"), "{out}");
    assert!(!out.contains(fixtures::USER_ID), "{out}");
}

#[test]
fn closed_dialog_draws_no_tab() {
    let out = dump("closed");
    assert!(!out.contains("Keyboard"), "{out}");
}
