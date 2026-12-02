//! The steps each fixture takes after it opens: the fixtures that need a change in progress are driven
//! here, after `build` has opened the page.

use super::*;

/// The fixture's Account tab after what the user did: the messages are applied as the view sends
/// them, and the answers the core gives are delivered. Only the fixtures that need a change in
/// progress are driven.
pub(super) fn drive(page: &mut SettingsPage, fixture: &str) {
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
