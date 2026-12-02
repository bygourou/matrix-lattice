//! Fixtures for the Security and Encryption tabs: the keys and passphrases the export and import
//! fixtures type, the Link new device steps, and the crypto status each fixture starts from.

use super::*;

/// The file the keys of the Encryption fixtures are exported to or imported from.
pub(super) const KEYS_FILE: &str = "keys.txt";

/// The passphrase the export fixtures type, twice.
pub(super) const EXPORT_PASSPHRASE: &str = "export-passphrase";

/// The passphrase the import fixtures type.
pub(super) const IMPORT_PASSPHRASE: &str = "import-passphrase";

/// A password typed in a field.
pub(super) fn secret(value: &str) -> Password {
    Password(value.to_owned())
}

/// The core's step `progress` of the Link new device grant `request`.
pub(super) fn link_step(request: RequestId, progress: QrGrantProgress) -> Event {
    Event::Session(SessionEvt::QrGrantProgress { request, progress })
}

/// Starts the Link new device flow and the core answers with the QR code. Returns the request of
/// the grant.
pub(super) fn link_with_code(page: &mut SettingsPage) -> Option<RequestId> {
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
pub(super) fn link_scanned(page: &mut SettingsPage) -> Option<RequestId> {
    let request = link_with_code(page)?;
    page.answer(&link_step(request, QrGrantProgress::QrScanned));
    page.sessions(sessions::Message::LinkCheckCode(qr_link::CheckCode(
        "42".to_owned(),
    )));
    Some(request)
}

/// The check code is sent and matched: the approval page is to be opened.
pub(super) fn link_approval(page: &mut SettingsPage) -> Option<RequestId> {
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
pub(super) fn link_refused(page: &mut SettingsPage, kind: ErrorKind) {
    if let Some(request) = page.sessions(sessions::Message::StartLink) {
        page.answer(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind,
        });
    }
}

/// A passphrase typed in a field.
pub(super) fn passphrase(value: &str) -> SecretString {
    SecretString::from(value)
}

/// Types the export passphrase twice, so the export can start.
pub(super) fn export_passphrases(page: &mut SettingsPage) {
    page.encryption(encryption::Message::ExportPassphrase(passphrase(
        EXPORT_PASSPHRASE,
    )));
    page.encryption(encryption::Message::ExportConfirm(passphrase(
        EXPORT_PASSPHRASE,
    )));
}

/// Picks the keys file of the import: the file dialog is asked, then answered with the file.
pub(super) fn choose_keys_file(page: &mut SettingsPage) {
    page.encryption(encryption::Message::ChooseImportFile);
    page.import_path(Some(PathBuf::from(KEYS_FILE)));
}

/// The Updates section of the Help tab for a fixture: `None` when the host has no updates, which
/// is every fixture but the two update ones.
pub(super) fn update_status(
    fixture: &str,
) -> Option<ui::screens::user_settings::help::UpdateStatus> {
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
pub(super) fn crypto_status(fixture: &str) -> Option<CryptoStatus> {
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
