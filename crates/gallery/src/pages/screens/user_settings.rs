//! Gallery page of the user settings dialog (W6, task 6.12a). The page keeps the dialog state: it
//! opens the dialog as the fixture's user, selects the tab the fixture shows, and applies the
//! messages of the view to it. The intents the state queues are logged. Fixtures are plain
//! `lattice_core::api` data; no network.

use std::path::PathBuf;

use iced::Element;
use lattice_core::api::crypto::CryptoStatus;
use lattice_core::api::crypto::{BackupStatus, DeviceVerification, RecoveryStatus, SecretString};
use lattice_core::api::rooms::{ChatCategory, NotifyMode, RoomsCmd, RoomsEvt};
use lattice_core::api::search::{IndexState, SearchCmd, SearchEvt};
use lattice_core::api::session::{
    EmailValidation, Password, QR_GRANT_NEEDS_CROSS_SIGNING, QR_LOGIN_UNSUPPORTED, QrGrantProgress,
};
use lattice_core::api::settings::{
    AUDIO_INPUT_DEVICE, AUDIO_OUTPUT_DEVICE, DEHYDRATED_DEVICES, DEVELOPER_MODE, EVENT_INDEXING,
    HARDWARE_ACCELERATION, MINIMISE_TO_TRAY, PROXY_URL, SEND_READ_RECEIPTS, SPELL_CHECK,
    SPELL_CHECK_LANGUAGES, START_MINIMISED, SettingLevel, VIDEO_INPUT_DEVICE,
};
use lattice_core::api::{
    Area, Command, CryptoCmd, CryptoEvt, DeviceId, ErrorKind, Event, RequestId, SessionCmd,
    SessionEvt, SettingsCmd, SettingsEvt,
};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::host::{AutostartState, MediaDevice, MediaList, SpellLanguages};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::user_settings::account;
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
/// `labs_dehydrated_failed`: the same with the start refused), the Help & About tab (`help`: the version and the copy button; `help_rageshake`: the same with the Bug reporting section; `help_update_available`: the Updates section with a newer version and its restart button; `help_update_failed`: the Updates section after a failed check; `help_long_homeserver`: the Advanced section with a homeserver URL too long for one line), the Security & Privacy tab (`security`: three ignored users;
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
        ext: Extensions::new(),
        extras: extras::State::default(),
        call: call::State,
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
    drive(&mut page, fixture);
    Box::new(page)
}

/// The fixture's Account tab after what the user did: the messages are applied as the view sends
/// them, and the answers the core gives are delivered. Only the fixtures that need a change in
/// progress are driven.
fn drive(page: &mut SettingsPage, fixture: &str) {
    match fixture {
        "account_adding_email" => {
            page.account(account::Message::EmailDraft(BOB.to_owned()));
            if let Some(request) = page.account(account::Message::AddEmail) {
                page.answer(&Event::Session(SessionEvt::EmailValidationSent {
                    request,
                    validation: EmailValidation {
                        email: BOB.to_owned(),
                        client_secret: "secret".to_owned(),
                        sid: "sid".to_owned(),
                    },
                }));
            }
        }
        "account_password_mismatch" => {
            page.account(account::Message::CurrentPassword(secret("old")));
            page.account(account::Message::NewPassword(secret("new1")));
            page.account(account::Message::RepeatPassword(secret("new2")));
            page.account(account::Message::ChangePassword);
        }
        "account_password_wrong" => {
            page.account(account::Message::CurrentPassword(secret("old")));
            page.account(account::Message::NewPassword(secret("new")));
            page.account(account::Message::RepeatPassword(secret("new")));
            if let Some(request) = page.account(account::Message::ChangePassword) {
                page.answer(&Event::Error {
                    area: Area::Session,
                    request: Some(request),
                    kind: ErrorKind::Auth,
                });
            }
        }
        // The phone number is the second row of `fixtures::threepids`, after the address.
        "account_phone_ask" => {
            page.account(account::Message::AskRemove(1));
        }
        "account_phone_removing" => {
            page.account(account::Message::AskRemove(1));
            page.account(account::Message::Remove(1));
        }
        "account_phone_failed" => {
            page.account(account::Message::AskRemove(1));
            if let Some(request) = page.account(account::Message::Remove(1)) {
                page.answer(&failure(Area::Session, request));
            }
        }
        "account_deactivate_confirm" => {
            page.account(account::Message::AskDeactivate);
            page.account(account::Message::DeactivatePassword(secret("pw")));
        }
        "preferences_set_failed" => {
            // Stored as off in this fixture: turning it on is the write that gets refused.
            if let Some(request) =
                page.preferences(preferences::Message::Toggle(SEND_READ_RECEIPTS, true))
            {
                page.answer(&failure(Area::Settings, request));
            }
        }
        "notifications_change_failed" => {
            let message = notifications::Message::SetDefault(
                ChatCategory::DirectMessages,
                NotifyMode::MentionsOnly,
            );
            if let Some(request) = page.notifications(message) {
                // The core refuses the change; the tab reads the settings again, and that read is
                // answered with the stored settings.
                page.state.on_event(&failure(Area::Rooms, request));
                answer_loads(&mut page.state, fixture);
            }
        }
        "security_unignoring" => {
            let bob = fixtures::ignored_users().remove(0);
            page.security(security::Message::Unignore(bob));
        }
        "security_unignore_failed" => {
            let bob = fixtures::ignored_users().remove(0);
            if let Some(request) = page.security(security::Message::Unignore(bob)) {
                page.answer(&failure(Area::Rooms, request));
            }
        }
        "security_invites_busy" => {
            page.security(security::Message::Bulk(security::BulkAction::Accept));
        }
        "security_search_save_failed" => {
            if let Some(request) = page.security(security::Message::SetSearch(false)) {
                page.answer(&failure(Area::Settings, request));
            }
        }
        "security_search_reset_failed" => {
            if let Some(request) = page.security(security::Message::ResetIndex) {
                page.answer(&failure(Area::Search, request));
            }
        }
        "encryption_turn_off_confirm" => {
            page.encryption(encryption::Message::AskTurnOff);
        }
        "encryption_turn_off_failed" => {
            page.encryption(encryption::Message::AskTurnOff);
            if let Some(request) = page.encryption(encryption::Message::ConfirmTurnOff) {
                page.answer(&failure(Area::Crypto, request));
            }
        }
        "encryption_turn_off_busy" => {
            page.encryption(encryption::Message::AskTurnOff);
            let _ = page.encryption(encryption::Message::ConfirmTurnOff);
        }
        "encryption_backing_up" => {
            page.answer(&Event::Crypto(CryptoEvt::BackupProgress {
                uploaded: 4,
                total: 10,
            }));
        }
        "sessions_sign_out_form" => {
            page.sessions(sessions::Message::Toggle(
                DeviceId::from(fixtures::BOB_DEVICE),
                true,
            ));
            page.sessions(sessions::Message::AskSignOut);
        }
        "sessions_rename_failed" => {
            page.sessions(sessions::Message::StartRename(DeviceId::from(
                fixtures::BOB_DEVICE,
            )));
            page.sessions(sessions::Message::RenameDraft("Work phone".to_owned()));
            if let Some(request) = page.sessions(sessions::Message::SaveRename) {
                page.answer(&failure(Area::Session, request));
            }
        }
        "sessions_wrong_password" => {
            page.sessions(sessions::Message::SignOutAll);
            page.sessions(sessions::Message::SignOutPassword(secret("wrong")));
            if let Some(request) = page.sessions(sessions::Message::ConfirmSignOut) {
                page.answer(&Event::Error {
                    area: Area::Session,
                    request: Some(request),
                    kind: ErrorKind::Auth,
                });
            }
        }
        "sessions_link_qr" | "sessions_link_qr_dark" => {
            link_with_code(page);
        }
        "sessions_link_check_code" => {
            link_scanned(page);
        }
        "sessions_link_approval" => {
            if link_approval(page).is_some() {
                page.sessions(sessions::Message::OpenLinkApproval);
            }
        }
        "sessions_link_done" => {
            if let Some(request) = link_approval(page) {
                page.sessions(sessions::Message::OpenLinkApproval);
                page.sessions(sessions::Message::LinkApproved);
                page.answer(&link_step(request, QrGrantProgress::SyncingSecrets));
                page.answer(&Event::Session(SessionEvt::QrGrantDone { request }));
            }
        }
        "sessions_link_needs_cross_signing" => {
            link_refused(
                page,
                ErrorKind::Other(QR_GRANT_NEEDS_CROSS_SIGNING.to_owned()),
            );
        }
        "sessions_link_unsupported" | "sessions_link_unsupported_dark" => {
            link_refused(page, ErrorKind::Other(QR_LOGIN_UNSUPPORTED.to_owned()));
        }
        "sessions_link_failed" | "sessions_link_failed_dark" => {
            // Any other failure: the tab says the device could not be linked.
            link_refused(page, ErrorKind::Network);
        }
        "encryption_export_form" => export_passphrases(page),
        "encryption_export_failed" => {
            export_passphrases(page);
            page.encryption(encryption::Message::ExportKeys);
            if let Some(request) = page.export_path(Some(PathBuf::from(KEYS_FILE))) {
                page.answer(&failure(Area::Crypto, request));
            }
        }
        "encryption_import_form" => {
            choose_keys_file(page);
            page.encryption(encryption::Message::ImportPassphrase(passphrase(
                IMPORT_PASSPHRASE,
            )));
        }
        "encryption_import_done" => {
            choose_keys_file(page);
            page.encryption(encryption::Message::ImportPassphrase(passphrase(
                IMPORT_PASSPHRASE,
            )));
            if let Some(request) = page.encryption(encryption::Message::ImportKeys) {
                page.answer(&Event::Crypto(CryptoEvt::RoomKeysImported {
                    request,
                    imported: 3,
                    total: 5,
                }));
            }
        }
        _ => {}
    }
}

/// The address of the adding-an-address fixture.
const BOB: &str = "bob@example.org";

/// The file the keys of the Encryption fixtures are exported to or imported from.
const KEYS_FILE: &str = "keys.txt";

/// The passphrase the export fixtures type, twice.
const EXPORT_PASSPHRASE: &str = "export-passphrase";

/// The passphrase the import fixtures type.
const IMPORT_PASSPHRASE: &str = "import-passphrase";

/// A password typed in a field.
fn secret(value: &str) -> Password {
    Password(value.to_owned())
}

/// The core's step `progress` of the Link new device grant `request`.
fn link_step(request: RequestId, progress: QrGrantProgress) -> Event {
    Event::Session(SessionEvt::QrGrantProgress { request, progress })
}

/// Starts the Link new device flow and the core answers with the QR code. Returns the request of
/// the grant.
fn link_with_code(page: &mut SettingsPage) -> Option<RequestId> {
    let request = page.sessions(sessions::Message::StartLink)?;
    page.answer(&link_step(
        request,
        QrGrantProgress::QrReady {
            data: fixtures::link_qr(),
        },
    ));
    Some(request)
}

/// The new device scanned the code and the check code `42` is typed, not sent yet.
fn link_scanned(page: &mut SettingsPage) -> Option<RequestId> {
    let request = link_with_code(page)?;
    page.answer(&link_step(request, QrGrantProgress::QrScanned));
    page.sessions(sessions::Message::LinkCheckCode(qr_link::CheckCode(
        "42".to_owned(),
    )));
    Some(request)
}

/// The check code is sent and matched: the approval page is to be opened.
fn link_approval(page: &mut SettingsPage) -> Option<RequestId> {
    let request = link_scanned(page)?;
    page.sessions(sessions::Message::SubmitLinkCode);
    page.answer(&link_step(
        request,
        QrGrantProgress::WaitingForAuth {
            uri: fixtures::LINK_APPROVAL_URI.to_owned(),
        },
    ));
    Some(request)
}

/// The core refuses the Link new device flow with `kind`, right after it started.
fn link_refused(page: &mut SettingsPage, kind: ErrorKind) {
    if let Some(request) = page.sessions(sessions::Message::StartLink) {
        page.answer(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind,
        });
    }
}

/// A passphrase typed in a field.
fn passphrase(value: &str) -> SecretString {
    SecretString::from(value)
}

/// Types the export passphrase twice, so the export can start.
fn export_passphrases(page: &mut SettingsPage) {
    page.encryption(encryption::Message::ExportPassphrase(passphrase(
        EXPORT_PASSPHRASE,
    )));
    page.encryption(encryption::Message::ExportConfirm(passphrase(
        EXPORT_PASSPHRASE,
    )));
}

/// Picks the keys file of the import: the file dialog is asked, then answered with the file.
fn choose_keys_file(page: &mut SettingsPage) {
    page.encryption(encryption::Message::ChooseImportFile);
    page.import_path(Some(PathBuf::from(KEYS_FILE)));
}

/// The Updates section of the Help tab for a fixture: `None` when the host has no updates, which
/// is every fixture but the two update ones.
fn update_status(fixture: &str) -> Option<ui::screens::user_settings::help::UpdateStatus> {
    use ui::host::UpdateOffer;
    use ui::screens::user_settings::help::UpdateStatus;
    match fixture {
        "help_update_available" => Some(UpdateStatus::Available(UpdateOffer {
            version: "9.9.9".to_owned(),
            notes: None,
        })),
        "help_update_failed" => Some(UpdateStatus::Failed("network unreachable".to_owned())),
        "help_update_checking" => Some(UpdateStatus::Checking),
        "help_update_installing" => Some(UpdateStatus::Installing),
        _ => None,
    }
}

/// The crypto state the Encryption fixtures show, `None` for the others (and for
/// `encryption_loading`).
fn crypto_status(fixture: &str) -> Option<CryptoStatus> {
    use DeviceVerification::{Unverified, Verified};
    use RecoveryStatus::{Disabled, Enabled, Incomplete};
    match fixture {
        "encryption"
        | "encryption_dark"
        | "encryption_turn_off_confirm"
        | "encryption_turn_off_busy"
        | "encryption_turn_off_failed"
        | "encryption_backing_up"
        | "encryption_export_form"
        | "encryption_export_failed"
        | "encryption_import_form"
        | "encryption_import_done" => {
            Some(fixtures::crypto(Verified, Enabled, BackupStatus::Enabled))
        }
        "encryption_restoring" => Some(fixtures::crypto(
            Verified,
            Enabled,
            BackupStatus::Downloading,
        )),
        "encryption_not_set_up" => Some(fixtures::crypto_not_set_up()),
        "encryption_unverified" => {
            Some(fixtures::crypto(Unverified, Enabled, BackupStatus::Enabled))
        }
        "encryption_recovery_disabled" => {
            Some(fixtures::crypto(Verified, Disabled, BackupStatus::Disabled))
        }
        "encryption_recovery_incomplete" => Some(fixtures::crypto(
            Verified,
            Incomplete,
            BackupStatus::Enabled,
        )),
        _ => None,
    }
}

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

/// The stored value of a Labs switch in its fixture: developer mode as the Labs fixtures store it,
/// the dehydrated devices on in the `labs_dehydrated_*` fixtures (the key entry started it), and
/// the other switches off.
fn labs_stored(fixture: &str, key: &str) -> bool {
    if key == DEHYDRATED_DEVICES {
        fixture.starts_with("labs_dehydrated")
    } else {
        key == DEVELOPER_MODE.key
    }
}

/// The stored value of a Desktop tab setting in its fixture. `desktop_minimal` starts minimised and
/// has spell check off; the other fixtures keep the defaults, with the spell check languages set to
/// the two dictionaries the host lists, and a proxy set.
fn desktop_value(fixture: &str, key: &str) -> serde_json::Value {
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
fn is_desktop_key(key: &str) -> bool {
    [
        START_MINIMISED.key,
        MINIMISE_TO_TRAY.key,
        HARDWARE_ACCELERATION.key,
        SPELL_CHECK.key,
        SPELL_CHECK_LANGUAGES,
        PROXY_URL,
    ]
    .contains(&key)
}

/// What the host tells the Desktop tab of `fixture`: the dictionaries of the system (English and
/// French, English active); no tray icon and no start at login in `desktop_minimal`; the start at
/// login cannot be read in `desktop_failed`.
fn desktop_host(fixture: &str) -> DesktopHost {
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
        },
        "desktop_failed" => DesktopHost {
            autostart: Err("The start at login cannot be read.".to_owned()),
            languages,
            hardware_acceleration: true,
            tray: true,
        },
        _ => DesktopHost {
            autostart: Ok(AutostartState::Disabled),
            languages,
            hardware_acceleration: true,
            tray: true,
        },
    }
}

/// The stored device of a Voice & Video setting in its fixture: the USB headset as the microphone
/// and the integrated camera; the system default (empty) everywhere else and in
/// `voice_unsupported`.
fn voice_value(fixture: &str, key: &str) -> serde_json::Value {
    let stored = match (fixture, key) {
        ("voice_unsupported", _) => "",
        (_, AUDIO_INPUT_DEVICE) => "mic-2",
        (_, VIDEO_INPUT_DEVICE) => "cam-1",
        _ => "",
    };
    serde_json::json!(stored)
}

/// Whether `key` is one of the device settings the Voice & Video tab reads.
fn is_voice_key(key: &str) -> bool {
    [AUDIO_INPUT_DEVICE, AUDIO_OUTPUT_DEVICE, VIDEO_INPUT_DEVICE].contains(&key)
}

/// What the host lists for the Voice & Video tab of `fixture`: the microphones, the speakers and
/// the cameras. Nothing in `voice_unsupported`; the microphones fail in `voice_failed`.
fn voice_lists(fixture: &str) -> (MediaList, MediaList, MediaList) {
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
fn search_enabled(fixture: &str) -> bool {
    fixture != "security_search_off"
}

/// The state of the local index the Security & Privacy fixtures show: crawling for
/// `security_search_crawling` (two of five rooms), unreadable for `security_search_unreadable`
/// and `security_search_reset_failed`, idle otherwise.
fn search_index(fixture: &str) -> IndexState {
    match fixture {
        "security_search_crawling" => IndexState::Crawling {
            rooms_done: 2,
            rooms_total: 5,
        },
        "security_search_unreadable" | "security_search_reset_failed" => IndexState::Unreadable,
        _ => IndexState::Idle,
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
    call: call::State,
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
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let element: Element<'_, app::Message> = self.state.view(&self.ext, &ctx);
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
