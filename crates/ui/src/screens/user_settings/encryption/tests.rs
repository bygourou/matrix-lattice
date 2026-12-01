use lattice_core::api::crypto::CrossSigningStatus;
use lattice_core::api::{Area, ErrorKind};

use super::*;

fn status(device: DeviceVerification, recovery: RecoveryStatus) -> CryptoStatus {
    CryptoStatus {
        cross_signing: CrossSigningStatus::SetUp,
        device,
        backup: BackupStatus::Enabled,
        recovery,
    }
}

/// The request of the single command of `outbox`, which must be a `DisableRecovery`.
fn disable_request(outbox: &[Command]) -> RequestId {
    match outbox {
        [Command::Crypto(CryptoCmd::DisableRecovery { request })] => *request,
        other => panic!("expected DisableRecovery, got {other:?}"),
    }
}

/// The request and the value of the single command of `outbox`, which must be a write of
/// the switch.
fn exclude_write(outbox: &[Command]) -> (RequestId, Value) {
    match outbox {
        [
            Command::Settings(SettingsCmd::Set {
                request,
                key,
                level: SettingLevel::Device,
                value,
            }),
        ] if key == EXCLUDE_INSECURE_DEVICES => (*request, value.clone()),
        other => panic!("expected the write of the switch, got {other:?}"),
    }
}

/// The request of the single command of `outbox`, which must be a read of the switch.
fn exclude_read(outbox: &[Command]) -> RequestId {
    match outbox {
        [
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level: SettingLevel::Device,
            }),
        ] if key == EXCLUDE_INSECURE_DEVICES => *request,
        other => panic!("expected the read of the switch, got {other:?}"),
    }
}

fn answer(request: RequestId, value: Option<Value>) -> Event {
    Event::Settings(SettingsEvt::Value {
        request,
        key: EXCLUDE_INSECURE_DEVICES.to_owned(),
        level: SettingLevel::Device,
        value,
    })
}

/// A tab with `status` shown and recovery on.
fn enabled_state() -> State {
    let mut state = State::default();
    state.set_status(Some(status(
        DeviceVerification::Verified,
        RecoveryStatus::Enabled,
    )));
    state
}

/// A tab whose switch is read as `stored`.
fn read_state(stored: bool) -> State {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let read = exclude_read(&outbox);
    state.on_event(&answer(read, Some(json!(stored))));
    state
}

/// A tab with the export form filled in with `passphrase`, and the save dialog open.
fn export_choosing(passphrase: &str) -> State {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.update(
        Message::ExportPassphrase(SecretString::from(passphrase)),
        &mut outbox,
    );
    state.update(
        Message::ExportConfirm(SecretString::from(passphrase)),
        &mut outbox,
    );
    assert_eq!(
        state.update(Message::ExportKeys, &mut outbox),
        Some(Intent::SaveKeysFile)
    );
    state
}

/// The export request of the single command of `outbox`.
fn export_request(outbox: &[Command]) -> RequestId {
    match outbox {
        [Command::Crypto(CryptoCmd::ExportRoomKeys { request, .. })] => *request,
        other => panic!("expected ExportRoomKeys, got {other:?}"),
    }
}

/// The import request of the single command of `outbox`.
fn import_request(outbox: &[Command]) -> RequestId {
    match outbox {
        [Command::Crypto(CryptoCmd::ImportRoomKeys { request, .. })] => *request,
        other => panic!("expected ImportRoomKeys, got {other:?}"),
    }
}

#[test]
fn encryption_backup_progress_shows_while_keys_upload() {
    let mut state = enabled_state();

    state.on_event(&Event::Crypto(CryptoEvt::BackupProgress {
        uploaded: 4,
        total: 10,
    }));
    assert_eq!(state.upload, Some((4, 10)));

    // All keys are up: the count goes away.
    state.on_event(&Event::Crypto(CryptoEvt::BackupProgress {
        uploaded: 10,
        total: 10,
    }));
    assert_eq!(state.upload, None);
}

#[test]
fn encryption_backup_progress_clears_when_the_upload_stops() {
    let mut state = enabled_state();
    state.on_event(&Event::Crypto(CryptoEvt::BackupProgress {
        uploaded: 4,
        total: 10,
    }));

    // The core sends (0, 0) when the round fails; the SDK retries by itself.
    state.on_event(&Event::Crypto(CryptoEvt::BackupProgress {
        uploaded: 0,
        total: 0,
    }));

    assert_eq!(state.upload, None);
}

#[test]
fn encryption_backup_upload_is_given_when_the_tab_opens() {
    let mut state = enabled_state();

    state.set_upload(Some((2, 5)));

    assert_eq!(state.upload, Some((2, 5)));
}

#[test]
fn upload_of_is_none_unless_keys_remain() {
    assert_eq!(upload_of(0, 3), Some((0, 3)));
    assert_eq!(upload_of(3, 3), None);
    assert_eq!(upload_of(0, 0), None);
}

#[test]
fn encryption_loading_offers_nothing() {
    let mut state = State::default();
    assert_eq!(state.crypto, None);
    assert!(
        actions(None).is_empty(),
        "nothing is offered before the status"
    );

    state.set_status(None);

    assert!(actions(state.crypto).is_empty());
}

#[test]
fn encryption_verify_button_when_unverified() {
    let unverified = status(DeviceVerification::Unverified, RecoveryStatus::Enabled);
    assert!(actions(Some(unverified)).contains(&Message::VerifyDevice));

    let verified = status(DeviceVerification::Verified, RecoveryStatus::Enabled);
    assert!(!actions(Some(verified)).contains(&Message::VerifyDevice));

    let unknown = status(DeviceVerification::Unknown, RecoveryStatus::Enabled);
    assert!(!actions(Some(unknown)).contains(&Message::VerifyDevice));

    let mut state = State::default();
    state.set_status(Some(unverified));
    let intent = state.update(Message::VerifyDevice, &mut Vec::new());
    assert_eq!(intent, Some(Intent::OpenVerification(Entry::VerifyDevice)));
}

#[test]
fn encryption_offers_set_up_without_cross_signing() {
    let mut no_cross_signing = status(DeviceVerification::Unverified, RecoveryStatus::Disabled);
    no_cross_signing.cross_signing = CrossSigningStatus::NotSetUp;

    assert_eq!(
        actions(Some(no_cross_signing)),
        vec![Message::SetUpRecovery],
        "no verification without cross-signing, set-up recovery instead"
    );

    let mut state = State::default();
    state.set_status(Some(no_cross_signing));
    let intent = state.update(Message::SetUpRecovery, &mut Vec::new());
    assert_eq!(intent, Some(Intent::OpenVerification(Entry::SetUpRecovery)));
}

#[test]
fn encryption_set_up_recovery_when_disabled() {
    let disabled = status(DeviceVerification::Verified, RecoveryStatus::Disabled);
    assert_eq!(actions(Some(disabled)), vec![Message::SetUpRecovery]);
    let enabled = status(DeviceVerification::Verified, RecoveryStatus::Enabled);
    assert!(!actions(Some(enabled)).contains(&Message::SetUpRecovery));

    let mut state = State::default();
    state.set_status(Some(disabled));
    let intent = state.update(Message::SetUpRecovery, &mut Vec::new());
    assert_eq!(intent, Some(Intent::OpenVerification(Entry::SetUpRecovery)));
}

#[test]
fn encryption_enter_key_when_incomplete() {
    let incomplete = status(DeviceVerification::Verified, RecoveryStatus::Incomplete);
    assert_eq!(actions(Some(incomplete)), vec![Message::EnterRecoveryKey]);

    let mut state = State::default();
    state.set_status(Some(incomplete));
    let intent = state.update(Message::EnterRecoveryKey, &mut Vec::new());
    assert_eq!(
        intent,
        Some(Intent::OpenVerification(Entry::EnterRecoveryKey))
    );
}

#[test]
fn encryption_change_key_when_enabled() {
    let enabled = status(DeviceVerification::Verified, RecoveryStatus::Enabled);
    assert_eq!(actions(Some(enabled)), vec![Message::ChangeRecovery]);

    let mut state = enabled_state();
    let intent = state.update(Message::ChangeRecovery, &mut Vec::new());
    assert_eq!(
        intent,
        Some(Intent::OpenVerification(Entry::ChangeRecovery))
    );
}

#[test]
fn encryption_no_recovery_action_while_unknown() {
    let unknown = status(DeviceVerification::Verified, RecoveryStatus::Unknown);
    assert!(actions(Some(unknown)).is_empty());
}

#[test]
fn encryption_turn_off_asks_confirmation() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();

    state.update(Message::AskTurnOff, &mut outbox);

    assert_eq!(state.turn_off, TurnOff::Confirming);
    assert!(outbox.is_empty(), "nothing is sent before the confirmation");

    state.update(Message::CancelTurnOff, &mut outbox);
    assert_eq!(state.turn_off, TurnOff::Idle);
    assert!(outbox.is_empty());
}

#[test]
fn encryption_turn_off_confirm_sends_disable() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.update(Message::AskTurnOff, &mut outbox);

    state.update(Message::ConfirmTurnOff, &mut outbox);
    let request = disable_request(&outbox);
    outbox.clear();

    assert_eq!(state.turn_off, TurnOff::Disabling { request });
    state.update(Message::ConfirmTurnOff, &mut outbox);
    assert!(
        outbox.is_empty(),
        "a second confirmation waits for the first"
    );

    state.on_event(&Event::Crypto(CryptoEvt::RecoveryDisabled { request }));
    assert_eq!(state.turn_off, TurnOff::Idle);
}

#[test]
fn encryption_turn_off_error_shows_line() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.update(Message::AskTurnOff, &mut outbox);
    state.update(Message::ConfirmTurnOff, &mut outbox);
    let request = disable_request(&outbox);

    // Another request's error leaves the turning off alone.
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(RequestId::next()),
        kind: ErrorKind::Crypto,
    });
    assert_eq!(state.turn_off, TurnOff::Disabling { request });

    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(request),
        kind: ErrorKind::Crypto,
    });
    assert_eq!(state.turn_off, TurnOff::Failed);
}

#[test]
fn encryption_status_clears_stale_turn_off() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.update(Message::AskTurnOff, &mut outbox);
    state.update(Message::ConfirmTurnOff, &mut outbox);
    let request = disable_request(&outbox);
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(request),
        kind: ErrorKind::Crypto,
    });
    assert_eq!(state.turn_off, TurnOff::Failed);

    state.set_status(Some(status(
        DeviceVerification::Verified,
        RecoveryStatus::Disabled,
    )));

    assert_eq!(state.turn_off, TurnOff::Idle);
}

#[test]
fn encryption_reset_identity_intent() {
    let mut state = enabled_state();

    let intent = state.update(Message::ResetIdentity, &mut Vec::new());

    assert_eq!(intent, Some(Intent::OpenVerification(Entry::ResetIdentity)));
}

#[test]
fn encryption_exclude_insecure_reads_and_sets_setting() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let read = exclude_read(&outbox);
    outbox.clear();

    state.on_event(&answer(read, Some(json!(true))));
    assert_eq!(state.exclude, Some(true));

    state.update(Message::ExcludeInsecure(false), &mut outbox);
    let (write, value) = exclude_write(&outbox);
    assert_eq!(value, json!(false));
    assert_eq!(state.exclude, Some(false), "the choice shows at once");

    state.on_event(&Event::Settings(SettingsEvt::Done { request: write }));
    assert!(state.pending.is_empty());
    assert!(!state.save_failed);
}

#[test]
fn encryption_exclude_insecure_refused_restores() {
    let mut state = read_state(true);
    let mut outbox = Vec::new();

    state.update(Message::ExcludeInsecure(false), &mut outbox);
    let (write, _) = exclude_write(&outbox);
    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(write),
        kind: ErrorKind::Forbidden,
    });

    assert_eq!(state.exclude, Some(true), "the stored value is shown again");
    assert!(state.save_failed);
    assert!(state.pending.is_empty());
}

#[test]
fn encryption_exclude_insecure_disabled_until_read() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    assert_eq!(state.exclude, None);

    state.update(Message::ExcludeInsecure(true), &mut outbox);

    assert!(
        outbox.is_empty(),
        "nothing is written before the value is read"
    );
    assert_eq!(state.exclude, None);
}

#[test]
fn encryption_exclude_insecure_read_error_shows_line() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let read = exclude_read(&outbox);

    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(read),
        kind: ErrorKind::Forbidden,
    });

    assert!(state.read_failed);
    assert!(state.loads.is_empty());
    assert_eq!(state.exclude, None);
}

#[test]
fn encryption_exclude_insecure_ignores_other_keys() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let read = exclude_read(&outbox);

    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: read,
        key: "other.key".to_owned(),
        level: SettingLevel::Device,
        value: Some(json!(true)),
    }));
    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: "other.key".to_owned(),
        level: SettingLevel::Device,
        value: Some(json!(true)),
    }));

    assert_eq!(state.exclude, None);
    assert_eq!(state.loads, vec![read], "the read is still waiting");
}

#[test]
fn encryption_exclude_insecure_changed_keeps_pending_choice() {
    let mut state = read_state(false);
    let mut outbox = Vec::new();
    state.update(Message::ExcludeInsecure(true), &mut outbox);

    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: EXCLUDE_INSECURE_DEVICES.to_owned(),
        level: SettingLevel::Device,
        value: Some(json!(false)),
    }));

    assert_eq!(state.confirmed, Some(false));
    assert_eq!(
        state.exclude,
        Some(true),
        "the write in flight keeps its choice"
    );
}

#[test]
fn encryption_exclude_insecure_choice_clears_failure() {
    let mut state = read_state(true);
    let mut outbox = Vec::new();
    state.update(Message::ExcludeInsecure(false), &mut outbox);
    let (write, _) = exclude_write(&outbox);
    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(write),
        kind: ErrorKind::Forbidden,
    });
    assert!(state.save_failed);

    // A choice that changes nothing still clears the line.
    state.update(Message::ExcludeInsecure(true), &mut outbox);

    assert!(!state.save_failed);
    assert_eq!(outbox.len(), 1, "the unchanged choice queues nothing");
}

#[test]
fn encryption_export_requires_matching_passphrases() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.update(
        Message::ExportPassphrase(SecretString::from("one")),
        &mut outbox,
    );
    state.update(
        Message::ExportConfirm(SecretString::from("two")),
        &mut outbox,
    );
    assert!(!state.export.ready());
    assert_eq!(state.update(Message::ExportKeys, &mut outbox), None);
    assert_eq!(state.export.step, ExportStep::Idle);

    state.update(
        Message::ExportConfirm(SecretString::from("one")),
        &mut outbox,
    );
    assert!(state.export.ready());
    assert_eq!(
        state.update(Message::ExportKeys, &mut outbox),
        Some(Intent::SaveKeysFile)
    );
    assert_eq!(state.export.step, ExportStep::Choosing);
    assert!(
        outbox.is_empty(),
        "nothing is sent before the file is chosen"
    );
}

#[test]
fn encryption_export_cancelled_sends_nothing() {
    let mut state = export_choosing("secret");
    let mut outbox = Vec::new();

    state.set_export_path(None, &mut outbox);

    assert!(outbox.is_empty());
    assert_eq!(state.export.step, ExportStep::Idle);
}

#[test]
fn encryption_export_sends_command_with_path() {
    let mut state = export_choosing("secret");
    let mut outbox = Vec::new();

    state.set_export_path(Some(PathBuf::from("keys/element-keys.txt")), &mut outbox);

    match outbox.as_slice() {
        [
            Command::Crypto(CryptoCmd::ExportRoomKeys {
                request,
                path,
                passphrase,
            }),
        ] => {
            assert_eq!(path, "keys/element-keys.txt");
            assert_eq!(passphrase, &SecretString::from("secret"));
            assert_eq!(state.export.step, ExportStep::Working { request: *request });
        }
        other => panic!("expected ExportRoomKeys, got {other:?}"),
    }
}

#[test]
fn encryption_export_done_clears_form() {
    let mut state = export_choosing("secret");
    let mut outbox = Vec::new();
    state.set_export_path(Some(PathBuf::from("keys.txt")), &mut outbox);
    let request = export_request(&outbox);

    state.on_event(&Event::Crypto(CryptoEvt::RoomKeysExported { request }));

    assert_eq!(state.export.step, ExportStep::Done);
    assert!(state.export.passphrase.expose().is_empty());
    assert!(state.export.confirm.expose().is_empty());
}

#[test]
fn encryption_export_error_shows_line() {
    let mut state = export_choosing("secret");
    let mut outbox = Vec::new();
    state.set_export_path(Some(PathBuf::from("keys.txt")), &mut outbox);
    let request = export_request(&outbox);

    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(request),
        kind: ErrorKind::Crypto,
    });

    assert_eq!(state.export.step, ExportStep::Failed);
    assert_eq!(
        state.export.passphrase.expose(),
        "secret",
        "kept for another try"
    );
}

#[test]
fn encryption_import_pick_then_sends_command() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();

    assert_eq!(
        state.update(Message::ChooseImportFile, &mut outbox),
        Some(Intent::PickKeysFile)
    );
    state.set_import_path(Some(PathBuf::from("backup.txt")));
    state.update(
        Message::ImportPassphrase(SecretString::from("pw")),
        &mut outbox,
    );
    assert!(outbox.is_empty());

    state.update(Message::ImportKeys, &mut outbox);

    match outbox.as_slice() {
        [
            Command::Crypto(CryptoCmd::ImportRoomKeys {
                request,
                path,
                passphrase,
            }),
        ] => {
            assert_eq!(path, "backup.txt");
            assert_eq!(passphrase, &SecretString::from("pw"));
            assert_eq!(state.import.step, ImportStep::Working { request: *request });
        }
        other => panic!("expected ImportRoomKeys, got {other:?}"),
    }
}

#[test]
fn encryption_import_done_shows_counts() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.update(Message::ChooseImportFile, &mut outbox);
    state.set_import_path(Some(PathBuf::from("backup.txt")));
    state.update(
        Message::ImportPassphrase(SecretString::from("pw")),
        &mut outbox,
    );
    state.update(Message::ImportKeys, &mut outbox);
    let request = import_request(&outbox);

    state.on_event(&Event::Crypto(CryptoEvt::RoomKeysImported {
        request,
        imported: 3,
        total: 5,
    }));

    assert_eq!(
        state.import.step,
        ImportStep::Done {
            imported: 3,
            total: 5
        }
    );
    assert!(state.import.passphrase.expose().is_empty());
    assert_eq!(state.import.path, None);
}

#[test]
fn encryption_import_error_keeps_passphrase() {
    let mut state = enabled_state();
    let mut outbox = Vec::new();
    state.update(Message::ChooseImportFile, &mut outbox);
    state.set_import_path(Some(PathBuf::from("backup.txt")));
    state.update(
        Message::ImportPassphrase(SecretString::from("wrong")),
        &mut outbox,
    );
    state.update(Message::ImportKeys, &mut outbox);
    let request = import_request(&outbox);

    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(request),
        kind: ErrorKind::Crypto,
    });

    assert_eq!(state.import.step, ImportStep::Failed);
    assert_eq!(state.import.passphrase.expose(), "wrong");
    assert_eq!(state.import.path, Some(PathBuf::from("backup.txt")));
}

#[test]
fn encryption_passphrases_stay_out_of_debug() {
    let mut state = export_choosing("hunter2");
    let mut outbox = Vec::new();
    state.update(
        Message::ExportPassphrase(SecretString::from("hunter2")),
        &mut outbox,
    );

    let debug = format!("{state:?}");

    assert!(!debug.contains("hunter2"));
    assert!(!format!("{:?}", Message::ExportKeys).contains("hunter2"));
}
