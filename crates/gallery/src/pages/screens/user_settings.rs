//! Gallery page of the user settings dialog (W6, task 6.12a). The page keeps the dialog state: it
//! opens the dialog as the fixture's user, selects the tab the fixture shows, and applies the
//! messages of the view to it. The intents the state queues are logged. Fixtures are plain
//! `core_api` data; no network.

use std::path::PathBuf;

use core_api::app_lock::{LockError, LockPolicy, Passcode};
use core_api::crypto::CryptoStatus;
use core_api::crypto::{BackupStatus, DeviceVerification, RecoveryStatus, SecretString};
use core_api::rooms::{ChatCategory, NotifyMode, RoomsCmd, RoomsEvt};
use core_api::search::{IndexState, SearchCmd, SearchEvt};
use core_api::session::{
    EmailValidation, Password, QR_GRANT_NEEDS_CROSS_SIGNING, QR_LOGIN_UNSUPPORTED, QrGrantProgress,
};
use core_api::settings::{
    APP_MENU_ENTRY, AUDIO_INPUT_DEVICE, AUDIO_OUTPUT_DEVICE, DEHYDRATED_DEVICES, DEVELOPER_MODE,
    EVENT_INDEXING, HARDWARE_ACCELERATION, MINIMISE_TO_TRAY, PROXY_URL, SEND_READ_RECEIPTS,
    SPELL_CHECK, SPELL_CHECK_LANGUAGES, START_MINIMISED, SettingLevel, VIDEO_INPUT_DEVICE,
};
use core_api::{
    Area, Command, CryptoCmd, CryptoEvt, DeviceId, ErrorKind, Event, RequestId, SessionCmd,
    SessionEvt, SettingsCmd, SettingsEvt,
};
use iced::Element;
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::host::{AutostartState, MediaDevice, MediaList, SpellLanguages};
use ui::screens::extras;
use ui::screens::user_settings::account;
use ui::screens::user_settings::app_lock;
use ui::screens::user_settings::desktop::{self, DesktopHost};
use ui::screens::user_settings::encryption;
use ui::screens::user_settings::notifications;
use ui::screens::user_settings::preferences;
use ui::screens::user_settings::qr_link;
use ui::screens::user_settings::security;
use ui::screens::user_settings::sessions;
use ui::screens::user_settings::voice;
use ui::screens::user_settings::{Intent, Message, Section, State};

use crate::fixtures::screens::user_settings as fixtures;
use crate::registry::{Page, PageMsg, PageView};

mod desktop_voice_fixtures;
mod encryption_fixtures;
mod steps;

use desktop_voice_fixtures::*;
use encryption_fixtures::*;
use steps::*;

/// The page, with fixtures `account` (the profile and the email addresses of Alice, with the copy
/// button), `account_no_user` (the user ID not known yet), `account_loading` (no answer yet),
/// `account_failed` (the reads fail), `account_no_email` (no email address on the account),
/// `account_adding_email` (the link to a new address is sent), `account_password_mismatch` (the
/// new passwords differ), `account_password_wrong` (the password is refused),
/// `account_deactivate_confirm` (the deactivation asks for the password), `account_phone_ask`
/// (the removal of the phone number is asked), `account_phone_removing` (that removal waits for
/// the answer), `account_phone_failed` (that removal is refused), `account_long` (a long
/// name and twelve addresses), the Notifications tab (`notifications`: the settings answered and
/// the addresses of the account listed; `notifications_loading`: no answer yet;
/// `notifications_failed`: the load fails; `notifications_no_email`: no address gets email
/// notifications; `notifications_long`: twelve keywords and twelve addresses;
/// `notifications_change_failed`: a default is refused, shown back as it was stored, with the
/// error line), the Labs tab (`labs`: the developer switches as stored; `labs_failed`: the reads
/// fail; `labs_dehydrated_on`: the dehydrated devices switch on, with the state the core reported
/// (started); `labs_dehydrated_unsupported`: the same with the server not supporting it;
/// `labs_dehydrated_failed`: the same with the start refused), the Help & About tab (`help`: the version and the copy button; `help_rageshake`: the same with the Bug reporting section; `help_update_available`: the Updates section with a newer version and its restart button; `help_update_failed`: the Updates section after a failed check; `help_long_homeserver`: the Advanced section with a homeserver URL too long for one line), the Security & Privacy tab (`security`: three ignored users; `security_lock`, `security_lock_off`: the app lock with and without a passcode; `security_lock_form`: a new passcode typed differently the second time; `security_lock_wrong`: the wrong passcode to turn it off;
/// `security_loading`: no answer yet; `security_empty`: no ignored user; `security_failed`: the
/// load fails; `security_long`: twelve ignored users; `security_unignoring`: the first user's
/// unignore is in flight; `security_unignore_failed`: that unignore was refused;
/// `security_search_idle`: message search on and the index up to date;
/// `security_search_crawling`: old messages being indexed; `security_search_off`: message search
/// off; `security_search_unreadable`: the index cannot be opened;
/// `security_search_load_failed`: the search setting cannot be read;
/// `security_search_save_failed`: the search switch is refused and shown back as it was stored;
/// `security_search_reset_failed`: the index cannot be reset; `security_invites`: two invites to
/// answer in bulk; `security_invites_busy`: that bulk answer is in flight; `security_invite_rules`:
/// the invite rules switch with invites allowed, `security_invite_rules_blocked`: blocked,
/// `security_invite_rules_unsupported`: the server has no such rule, `security_invite_rules_failed`:
/// the read fails), the Encryption tab
/// (`encryption`: this device verified, recovery on, key backup on; `encryption_loading`: no
/// status yet; `encryption_unverified`: this device not verified; `encryption_recovery_disabled`:
/// recovery off; `encryption_recovery_incomplete`: recovery on, keys missing;
/// `encryption_turn_off_confirm`: the turning off of recovery is asked;
/// `encryption_backing_up`: 4 of 10 room keys uploaded to the key backup; `encryption_restoring`:
/// keys being downloaded from the key backup (no counts); `encryption_turn_off_busy`: that turning
/// off is in flight; `encryption_turn_off_failed`: that turning off was refused;
/// `encryption_not_set_up`: no cross-signing yet; `encryption_dark`: the
/// dark look; `encryption_export_form`: the export passphrases typed;
/// `encryption_export_failed`: the export was refused; `encryption_import_form`: a file chosen and
/// its passphrase typed; `encryption_import_done`: the keys imported), the Sessions tab
/// (`sessions`: the current device and two others; `sessions_loading`: no answer yet;
/// `sessions_failed`: the load fails; `sessions_empty`: no other device; `sessions_long`: twelve
/// other devices, one with a long name; `sessions_sign_out_form`: one device checked and the
/// password asked; `sessions_wrong_password`: the password is refused; `sessions_rename_failed`:
/// the rename form open and its save refused; `sessions_oidc`: the account provider manages the
/// devices; `sessions_dark`: the dark look; `sessions_link_qr`: Link new device with its QR code
/// shown, `sessions_link_qr_dark`: the same in the dark look; `sessions_link_check_code`: the new
/// device scanned and the check code typed; `sessions_link_approval`: the approval page to open;
/// `sessions_link_done`: the new device signed in; `sessions_link_needs_cross_signing`: the link
/// refused for the missing cross-signing; `sessions_link_unsupported` and `sessions_link_failed`:
/// the link refused for an unsupported server or another failure, each with its `_dark` look),
/// the Appearance tab (`appearance`: the defaults;
/// `appearance_dark`: dark theme, high contrast, text at 125 %; `appearance_system_font`: the
/// system font switch on, with a font named), `keyboard` (the shortcuts), and
/// `closed` (no dialog open), the Preferences tab (`preferences`: the stored choices and the
/// defaults of the others; `preferences_loading`: no answer yet; `preferences_failed`: the read
/// fails; `preferences_set_failed`: a switch is refused and shown back as it was stored;
/// `preferences_switched`: some stored choices switched from the defaults) and the Sidebar tab
/// (`sidebar`: Home not showing all rooms; `sidebar_all_rooms_on`: it shows all rooms), and the
/// Desktop tab (`desktop`: the start at login, the tray icon, the hardware acceleration and the
/// spell check on, with the dictionaries; `desktop_minimal`: no tray icon, no start at login (the
/// host cannot set it), spell check off; `desktop_failed`: the reads fail and the start at login
/// cannot be read), and the Voice & Video tab (`voice`: the microphone, the speaker and the camera
/// listed, the microphone stored as the USB headset; `voice_unsupported`: this build cannot list
/// the devices; `voice_failed`: the reads fail and the host cannot list the microphones).
pub fn page() -> Page {
    Page {
        name: "user_settings",
        fixtures: &[
            "account",
            "account_no_user",
            "account_loading",
            "account_failed",
            "account_no_email",
            "account_adding_email",
            "account_password_mismatch",
            "account_password_wrong",
            "account_deactivate_confirm",
            "account_long",
            "account_phone_ask",
            "account_phone_removing",
            "account_phone_failed",
            "notifications",
            "notifications_loading",
            "notifications_failed",
            "notifications_no_email",
            "notifications_long",
            "notifications_change_failed",
            "labs",
            "labs_failed",
            "labs_dehydrated_on",
            "labs_dehydrated_unsupported",
            "labs_dehydrated_failed",
            "help",
            "help_rageshake",
            "help_update_available",
            "help_update_failed",
            "help_update_checking",
            "help_update_installing",
            "help_long_homeserver",
            "preferences",
            "preferences_loading",
            "preferences_failed",
            "preferences_set_failed",
            "preferences_switched",
            "sidebar",
            "sidebar_all_rooms_on",
            "desktop",
            "desktop_minimal",
            "desktop_failed",
            "voice",
            "voice_unsupported",
            "voice_failed",
            "security",
            "security_lock",
            "security_lock_off",
            "security_lock_form",
            "security_lock_wrong",
            "security_loading",
            "security_empty",
            "security_failed",
            "security_long",
            "security_unignoring",
            "security_unignore_failed",
            "security_search_idle",
            "security_search_crawling",
            "security_search_off",
            "security_search_unreadable",
            "security_search_load_failed",
            "security_search_save_failed",
            "security_search_reset_failed",
            "security_invites",
            "security_invites_busy",
            "security_invite_rules",
            "security_invite_rules_blocked",
            "security_invite_rules_unsupported",
            "security_invite_rules_failed",
            "encryption",
            "encryption_loading",
            "encryption_unverified",
            "encryption_recovery_disabled",
            "encryption_recovery_incomplete",
            "encryption_turn_off_confirm",
            "encryption_turn_off_busy",
            "encryption_turn_off_failed",
            "encryption_backing_up",
            "encryption_restoring",
            "encryption_not_set_up",
            "encryption_dark",
            "encryption_export_form",
            "encryption_export_failed",
            "encryption_import_form",
            "encryption_import_done",
            "sessions",
            "sessions_loading",
            "sessions_failed",
            "sessions_empty",
            "sessions_long",
            "sessions_sign_out_form",
            "sessions_wrong_password",
            "sessions_rename_failed",
            "sessions_oidc",
            "sessions_dark",
            "sessions_link_qr",
            "sessions_link_qr_dark",
            "sessions_link_check_code",
            "sessions_link_approval",
            "sessions_link_done",
            "sessions_link_needs_cross_signing",
            "sessions_link_unsupported",
            "sessions_link_unsupported_dark",
            "sessions_link_failed",
            "sessions_link_failed_dark",
            "appearance",
            "appearance_dark",
            "appearance_system_font",
            "keyboard",
            "closed",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    match fixture {
        "closed" => {}
        "account_no_user" => state.open(None),
        _ => state.open(Some(fixtures::own_user())),
    }
    state.set_crypto_status(crypto_status(fixture));
    // The bug reporting section shows only when a bug report server is configured.
    state.set_rageshake(fixture == "help_rageshake");
    state.set_update(update_status(fixture));
    // The Advanced section of the Help tab shows the homeserver of the account.
    if fixture.starts_with("help") {
        let homeserver = if fixture == "help_long_homeserver" {
            fixtures::LONG_HOMESERVER
        } else {
            fixtures::HOMESERVER
        };
        state.on_event(&Event::Session(SessionEvt::LoggedIn {
            request: RequestId::next(),
            account: fixtures::account(homeserver),
        }));
    }
    if matches!(fixture, "security_invites" | "security_invites_busy") {
        state.set_invites(fixtures::invites());
    }
    let section = match fixture {
        "notifications"
        | "notifications_loading"
        | "notifications_failed"
        | "notifications_no_email"
        | "notifications_long"
        | "notifications_change_failed" => Some(Section::Notifications),
        "labs"
        | "labs_failed"
        | "labs_dehydrated_on"
        | "labs_dehydrated_unsupported"
        | "labs_dehydrated_failed" => Some(Section::Labs),
        "desktop" | "desktop_minimal" | "desktop_failed" => Some(Section::Desktop),
        "voice" | "voice_unsupported" | "voice_failed" => Some(Section::Voice),
        "help"
        | "help_rageshake"
        | "help_update_available"
        | "help_update_failed"
        | "help_update_checking"
        | "help_update_installing"
        | "help_long_homeserver" => Some(Section::Help),
        "preferences"
        | "preferences_loading"
        | "preferences_failed"
        | "preferences_set_failed"
        | "preferences_switched" => Some(Section::Preferences),
        "sidebar" | "sidebar_all_rooms_on" => Some(Section::Sidebar),
        "security"
        | "security_lock"
        | "security_lock_off"
        | "security_lock_form"
        | "security_lock_wrong"
        | "security_loading"
        | "security_empty"
        | "security_failed"
        | "security_long"
        | "security_unignoring"
        | "security_unignore_failed"
        | "security_search_idle"
        | "security_search_crawling"
        | "security_search_off"
        | "security_search_unreadable"
        | "security_search_load_failed"
        | "security_search_save_failed"
        | "security_search_reset_failed"
        | "security_invites"
        | "security_invites_busy"
        | "security_invite_rules"
        | "security_invite_rules_blocked"
        | "security_invite_rules_unsupported"
        | "security_invite_rules_failed" => Some(Section::Security),
        "encryption"
        | "encryption_loading"
        | "encryption_unverified"
        | "encryption_recovery_disabled"
        | "encryption_recovery_incomplete"
        | "encryption_turn_off_confirm"
        | "encryption_turn_off_busy"
        | "encryption_turn_off_failed"
        | "encryption_backing_up"
        | "encryption_restoring"
        | "encryption_not_set_up"
        | "encryption_dark"
        | "encryption_export_form"
        | "encryption_export_failed"
        | "encryption_import_form"
        | "encryption_import_done" => Some(Section::Encryption),
        "sessions"
        | "sessions_loading"
        | "sessions_failed"
        | "sessions_empty"
        | "sessions_long"
        | "sessions_sign_out_form"
        | "sessions_wrong_password"
        | "sessions_rename_failed"
        | "sessions_oidc"
        | "sessions_dark"
        | "sessions_link_qr"
        | "sessions_link_qr_dark"
        | "sessions_link_check_code"
        | "sessions_link_approval"
        | "sessions_link_done"
        | "sessions_link_needs_cross_signing"
        | "sessions_link_unsupported"
        | "sessions_link_unsupported_dark"
        | "sessions_link_failed"
        | "sessions_link_failed_dark" => Some(Section::Sessions),
        "appearance" | "appearance_dark" | "appearance_system_font" => Some(Section::Appearance),
        "keyboard" => Some(Section::Keyboard),
        _ => None,
    };
    // Selecting the tab first: entering the Security tab queues its read, which is answered too.
    if let Some(section) = section {
        let _ = state.update(Message::Select(section));
    }
    answer_loads(&mut state, fixture);
    // The core reports the dehydrated device after the key entry: the Labs tab shows that state.
    if let Some(dehydration) = fixtures::dehydration_state(fixture) {
        state.on_event(&Event::Crypto(CryptoEvt::Dehydration {
            state: dehydration,
        }));
    }
    if matches!(fixture, "desktop" | "desktop_minimal" | "desktop_failed") {
        let _ = state.update(Message::Desktop(desktop::Message::HostLoaded(
            desktop_host(fixture),
        )));
    }
    let mut page = SettingsPage {
        state,
        ext: ui::extensions::new(),
        extras: extras::State::default(),
        listing: None,
        log: Vec::new(),
    };
    page.drain();
    if matches!(fixture, "voice" | "voice_unsupported" | "voice_failed") {
        let (microphones, speakers, cameras) = voice_lists(fixture);
        // The host answers the listing the tab asked for: the generation of its intent.
        if let Some(generation) = page.listing {
            let _ = page.state.update(Message::Voice(voice::Message::Listed {
                generation,
                microphones,
                speakers,
                cameras,
            }));
        }
        page.drain();
    }
    app_lock_fixture(&mut page.state, fixture);
    drive(&mut page, fixture);
    Box::new(page)
}

/// Sets the app lock of the `security_lock*` fixtures; the others have none.
fn app_lock_fixture(state: &mut State, fixture: &str) {
    use app_lock::{Field, FormKind};
    if !fixture.starts_with("security_lock") {
        return;
    }
    state.set_app_lock(app_lock::Info {
        supported: true,
        policy: matches!(fixture, "security_lock" | "security_lock_wrong")
            .then(LockPolicy::default),
        tray: true,
    });
    let typed = |field, text: &str| {
        Message::AppLock(app_lock::Message::Typed(
            field,
            Passcode::new(text.to_owned()),
        ))
    };
    let messages = match fixture {
        "security_lock_form" => vec![
            Message::AppLock(app_lock::Message::Open(FormKind::Set)),
            typed(Field::New, "1234"),
            typed(Field::Repeat, "1243"),
            Message::AppLock(app_lock::Message::Submit),
        ],
        "security_lock_wrong" => vec![
            Message::AppLock(app_lock::Message::Open(FormKind::Clear)),
            typed(Field::Current, "0000"),
            Message::AppLock(app_lock::Message::Submit),
        ],
        _ => Vec::new(),
    };
    for message in messages {
        let _ = state.update(message);
    }
    if fixture == "security_lock_wrong" {
        state.app_lock_answer(Err(LockError::Wrong {
            wait: std::time::Duration::ZERO,
        }));
    }
}

/// The address of the adding-an-address fixture.
const BOB: &str = "bob@example.org";

/// Answers the loads the fixture has data for: the Account tab (the profile and the addresses, or
/// with a failure for `account_failed`; nothing for `account_loading`), the Notifications tab (with
/// the fixture's data, or with a failure for `notifications_failed`), the Security tab (the ignored
/// users, none for `security_empty`, a failure for `security_failed`; nothing for
/// `security_loading`) and the appearance settings (the defaults, or the dark look for
/// `appearance_dark`, also for `encryption_dark`). The outbox is taken: the other loads are not
/// logged.
fn answer_loads(state: &mut State, fixture: &str) {
    let account = matches!(
        fixture,
        "account"
            | "account_no_user"
            | "account_no_email"
            | "account_failed"
            | "account_adding_email"
            | "account_password_mismatch"
            | "account_password_wrong"
            | "account_deactivate_confirm"
            | "account_long"
            | "account_phone_ask"
            | "account_phone_removing"
            | "account_phone_failed"
    );
    let notifications = matches!(
        fixture,
        "notifications"
            | "notifications_failed"
            | "notifications_no_email"
            | "notifications_long"
            | "notifications_change_failed"
    );
    let labs = fixture.starts_with("labs");
    let security = matches!(
        fixture,
        "security"
            | "security_lock"
            | "security_lock_off"
            | "security_lock_form"
            | "security_lock_wrong"
            | "security_empty"
            | "security_failed"
            | "security_long"
            | "security_unignoring"
            | "security_unignore_failed"
            | "security_search_idle"
            | "security_search_crawling"
            | "security_search_off"
            | "security_search_unreadable"
            | "security_search_load_failed"
            | "security_search_save_failed"
            | "security_search_reset_failed"
            | "security_invites"
            | "security_invites_busy"
            | "security_invite_rules"
            | "security_invite_rules_blocked"
            | "security_invite_rules_unsupported"
            | "security_invite_rules_failed"
    );
    // Every Security fixture shows the invite switch: answered as allowed unless the fixture says otherwise.
    let invite_rules = security;
    let appearance = matches!(
        fixture,
        "appearance" | "appearance_dark" | "appearance_system_font"
    );
    let desktop = matches!(fixture, "desktop" | "desktop_minimal" | "desktop_failed");
    let voice = matches!(fixture, "voice" | "voice_unsupported" | "voice_failed");
    let encryption = fixture.starts_with("encryption");
    let sessions = fixture.starts_with("sessions");
    let preferences = matches!(
        fixture,
        "preferences"
            | "preferences_failed"
            | "preferences_set_failed"
            | "preferences_switched"
            | "sidebar"
            | "sidebar_all_rooms_on"
    );
    let dark = matches!(
        fixture,
        "appearance_dark"
            | "encryption_dark"
            | "sessions_dark"
            | "sessions_link_qr_dark"
            | "sessions_link_unsupported_dark"
            | "sessions_link_failed_dark"
    );
    for command in state.take_outbox() {
        let event = match command {
            Command::Session(SessionCmd::GetOwnProfile { request }) if account => match fixture {
                "account_failed" => failure(Area::Session, request),
                _ => Event::Session(SessionEvt::OwnProfile {
                    request,
                    display_name: Some(
                        if fixture == "account_long" {
                            fixtures::LONG_DISPLAY_NAME
                        } else {
                            fixtures::DISPLAY_NAME
                        }
                        .to_owned(),
                    ),
                    avatar: Some(fixtures::avatar()),
                }),
            },
            Command::Session(SessionCmd::GetThreepids { request }) if account || notifications => {
                match fixture {
                    "account_failed" => failure(Area::Session, request),
                    "account_no_email" | "notifications_no_email" => {
                        Event::Session(SessionEvt::Threepids {
                            request,
                            threepids: Vec::new(),
                        })
                    }
                    "account_long" | "notifications_long" => {
                        Event::Session(SessionEvt::Threepids {
                            request,
                            threepids: fixtures::many_threepids(),
                        })
                    }
                    _ => Event::Session(SessionEvt::Threepids {
                        request,
                        threepids: fixtures::threepids(),
                    }),
                }
            }
            Command::Rooms(RoomsCmd::GetNotificationSettings { request }) if notifications => {
                match fixture {
                    "notifications_failed" => failure(Area::Rooms, request),
                    "notifications_no_email" => Event::Rooms(RoomsEvt::NotificationSettings {
                        request,
                        settings: fixtures::notification_settings_no_email(),
                    }),
                    "notifications_long" => Event::Rooms(RoomsEvt::NotificationSettings {
                        request,
                        settings: fixtures::notification_settings_long(),
                    }),
                    _ => Event::Rooms(RoomsEvt::NotificationSettings {
                        request,
                        settings: fixtures::notification_settings(),
                    }),
                }
            }
            Command::Settings(SettingsCmd::GetInviteRules { request }) if invite_rules => {
                match fixture {
                    "security_invite_rules_failed" => failure(Area::Settings, request),
                    "security_invite_rules_unsupported" => {
                        Event::Settings(SettingsEvt::InviteRules {
                            request,
                            supported: false,
                            block_all: false,
                        })
                    }
                    "security_invite_rules_blocked" => Event::Settings(SettingsEvt::InviteRules {
                        request,
                        supported: true,
                        block_all: true,
                    }),
                    _ => Event::Settings(SettingsEvt::InviteRules {
                        request,
                        supported: true,
                        block_all: false,
                    }),
                }
            }
            Command::Rooms(RoomsCmd::GetIgnoredUsers { request }) if security => match fixture {
                "security_failed" => failure(Area::Rooms, request),
                "security_empty" => Event::Rooms(RoomsEvt::IgnoredUsers {
                    request,
                    users: Vec::new(),
                }),
                "security_long" => Event::Rooms(RoomsEvt::IgnoredUsers {
                    request,
                    users: fixtures::many_ignored_users(),
                }),
                _ => Event::Rooms(RoomsEvt::IgnoredUsers {
                    request,
                    users: fixtures::ignored_users(),
                }),
            },
            Command::Session(SessionCmd::GetDevices { request })
                if sessions && fixture != "sessions_loading" =>
            {
                match fixture {
                    "sessions_failed" => failure(Area::Session, request),
                    "sessions_empty" => Event::Session(SessionEvt::Devices {
                        request,
                        devices: fixtures::devices_empty(),
                    }),
                    "sessions_long" => Event::Session(SessionEvt::Devices {
                        request,
                        devices: fixtures::devices_long(),
                    }),
                    "sessions_oidc" => Event::Session(SessionEvt::Devices {
                        request,
                        devices: fixtures::devices_oidc(),
                    }),
                    _ => Event::Session(SessionEvt::Devices {
                        request,
                        devices: fixtures::devices(),
                    }),
                }
            }
            Command::Settings(SettingsCmd::GetAll { request, level }) if preferences => {
                match fixture {
                    "preferences_failed" => failure(Area::Settings, request),
                    _ => Event::Settings(SettingsEvt::All {
                        request,
                        values: match level {
                            SettingLevel::Device => {
                                fixtures::device_settings(fixture == "preferences_switched")
                            }
                            _ => fixtures::account_settings(
                                fixture == "sidebar_all_rooms_on",
                                fixture == "preferences_switched",
                            ),
                        },
                        level,
                    }),
                }
            }
            Command::Search(SearchCmd::WatchIndex) if security => {
                Event::Search(SearchEvt::IndexStatus(search_index(fixture)))
            }
            Command::Search(SearchCmd::GetIndexStats { request }) if security => {
                Event::Search(SearchEvt::IndexStats {
                    request,
                    stats: fixtures::search_stats(),
                })
            }
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level,
            }) if security && key == EVENT_INDEXING => match fixture {
                "security_search_load_failed" => failure(Area::Settings, request),
                _ => Event::Settings(SettingsEvt::Value {
                    request,
                    key,
                    level,
                    value: Some(serde_json::json!(search_enabled(fixture))),
                }),
            },
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level,
            }) if labs => match fixture {
                "labs_failed" => failure(Area::Settings, request),
                _ => Event::Settings(SettingsEvt::Value {
                    request,
                    value: Some(serde_json::json!(labs_stored(fixture, &key))),
                    key,
                    level,
                }),
            },
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level,
            }) if desktop && is_desktop_key(&key) => match fixture {
                "desktop_failed" => failure(Area::Settings, request),
                _ => Event::Settings(SettingsEvt::Value {
                    request,
                    value: Some(desktop_value(fixture, &key)),
                    key,
                    level,
                }),
            },
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level,
            }) if voice && is_voice_key(&key) => match fixture {
                "voice_failed" => failure(Area::Settings, request),
                _ => Event::Settings(SettingsEvt::Value {
                    request,
                    value: Some(voice_value(fixture, &key)),
                    key,
                    level,
                }),
            },
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level,
            }) if appearance || encryption || sessions => {
                let value = fixtures::appearance_values(dark, fixture == "appearance_system_font")
                    .into_iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| value);
                Event::Settings(SettingsEvt::Value {
                    request,
                    key,
                    level,
                    value,
                })
            }
            _ => continue,
        };
        state.on_event(&event);
    }
}

/// The error the core answers a load with when the server cannot be reached.
fn failure(area: Area, request: RequestId) -> Event {
    Event::Error {
        area,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

/// The page: the dialog state, and the log of the intents it queues.
struct SettingsPage {
    state: State,
    ext: Extensions,
    extras: extras::State,
    /// The generation of the Voice & Video listing the tab asked for, once it asked.
    listing: Option<u64>,
    /// Intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl SettingsPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            let line = match intent {
                Intent::Copy(text) => format!("intent: copy {text}"),
                Intent::PickOwnAvatar => "intent: pick own avatar".to_owned(),
                Intent::OpenVerification(entry) => format!("intent: open verification {entry:?}"),
                Intent::PickKeysFile => "intent: pick keys file".to_owned(),
                Intent::SaveKeysFile => "intent: save keys file".to_owned(),
                Intent::LoadDesktop => "intent: load desktop".to_owned(),
                Intent::SetAutostart(on) => format!("intent: set autostart {on}"),
                Intent::ListMediaDevices(generation) => {
                    self.listing = Some(generation);
                    "intent: list media devices".to_owned()
                }
                Intent::OpenRageshake => "intent: open rageshake".to_owned(),
                Intent::CheckForUpdate => "intent: check for update".to_owned(),
                Intent::InstallUpdate(version) => format!("intent: install update {version}"),
                Intent::AppLock(request) => format!("intent: app lock {request:?}"),
                Intent::RestartApp => "intent: restart app".to_owned(),
            };
            self.log.push(line);
        }
    }
}

impl SettingsPage {
    /// Applies a message of the Account tab and logs what it queues. Returns the request of the
    /// command it queued, if any.
    fn account(&mut self, message: account::Message) -> Option<RequestId> {
        let _ = self.state.update(Message::Account(message));
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(request_of);
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Applies a message of the Notifications tab and logs what it queues. Returns the request of
    /// the change it queued, if any.
    fn notifications(&mut self, message: notifications::Message) -> Option<RequestId> {
        let _ = self.state.update(Message::Notifications(message));
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(|command| match command {
            Command::Rooms(
                RoomsCmd::SetDefaultNotifyMode { request, .. }
                | RoomsCmd::SetNotifyRule { request, .. },
            ) => Some(*request),
            _ => None,
        });
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Applies a message of the Security tab and logs what it queues. Returns the request of the
    /// unignore, the setting write or the index deletion it queued, if any.
    fn security(&mut self, message: security::Message) -> Option<RequestId> {
        let _ = self.state.update(Message::Security(message));
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(|command| match command {
            Command::Rooms(RoomsCmd::UnignoreUser { request, .. })
            | Command::Settings(SettingsCmd::Set { request, .. })
            | Command::Search(SearchCmd::DeleteIndex { request }) => Some(*request),
            _ => None,
        });
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Applies a message of the Preferences tab and logs what it queues. Returns the request of the
    /// write it queued, if any.
    fn preferences(&mut self, message: preferences::Message) -> Option<RequestId> {
        let _ = self.state.update(Message::Preferences(message));
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(|command| match command {
            Command::Settings(SettingsCmd::Set { request, .. }) => Some(*request),
            _ => None,
        });
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Applies a message of the Sessions tab and logs what it queues. Returns the request of the
    /// rename, the sign-out or the link it queued, if any.
    fn sessions(&mut self, message: sessions::Message) -> Option<RequestId> {
        let _ = self.state.update(Message::Sessions(message));
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(|command| match command {
            Command::Session(
                SessionCmd::SignOutDevices { request, .. }
                | SessionCmd::RenameDevice { request, .. }
                | SessionCmd::GrantQrGenerate { request },
            ) => Some(*request),
            _ => None,
        });
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Applies a message of the Encryption tab and logs what it queues. Returns the request of the
    /// crypto command it queued, if any (the turning off of recovery, the import).
    fn encryption(&mut self, message: encryption::Message) -> Option<RequestId> {
        let _ = self.state.update(Message::Encryption(message));
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(|command| match command {
            Command::Crypto(
                CryptoCmd::DisableRecovery { request } | CryptoCmd::ImportRoomKeys { request, .. },
            ) => Some(*request),
            _ => None,
        });
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Answers the save dialog of the export with `path` (`None` when it is cancelled). Returns the
    /// request of the export it queued, if any.
    fn export_path(&mut self, path: Option<PathBuf>) -> Option<RequestId> {
        self.state.set_export_path(path);
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(|command| match command {
            Command::Crypto(CryptoCmd::ExportRoomKeys { request, .. }) => Some(*request),
            _ => None,
        });
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Answers the file dialog of the import with `path` (`None` when it is cancelled).
    fn import_path(&mut self, path: Option<PathBuf>) {
        self.state.set_import_path(path);
        self.drain();
    }

    /// Delivers an answer of the core and logs what it queues.
    fn answer(&mut self, event: &Event) {
        self.state.on_event(event);
        self.drain();
    }
}

/// The request of a change of the Account tab, if `command` is one.
fn request_of(command: &Command) -> Option<RequestId> {
    match command {
        Command::Session(
            SessionCmd::AddEmail { request, .. }
            | SessionCmd::ChangePassword { request, .. }
            | SessionCmd::DeactivateAccount { request, .. }
            | SessionCmd::RemoveThreepid { request, .. },
        ) => Some(*request),
        _ => None,
    }
}

impl PageView for SettingsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx::new(&self.extras);
        let element: Element<'_, app::Message> =
            self.state.view(&self.ext, &ctx).map(app::Message::from);
        element.map(PageMsg::new)
    }

    /// Applies one of the dialog's messages and logs it. The task it returns is not run (the
    /// gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::UserSettings(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        self.log.push(format!("user settings: {message:?}"));
        let _ = self.state.update(message.clone());
        self.drain();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests;
