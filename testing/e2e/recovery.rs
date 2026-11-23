//! A recovery key made on one device unlocks the account's secrets on a new device.

use lattice_core::api::crypto::{
    CrossSigningStatus, DehydrationState, DeviceVerification, RecoveryStatus, SecretString,
};
use lattice_core::api::settings::{DEHYDRATED_DEVICES, SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::{Command, CryptoCmd, CryptoEvt, Event, RequestId};
use serde_json::json;

use crate::harness::Device;

#[tokio::test]
#[ignore = "needs the testing/ stack: run tools/e2e"]
async fn recovery_key_unlocks_a_new_device() {
    // Device A sets up recovery: the account gets secret storage and a key backup.
    let mut device_a = Device::logged_in(5).await;
    device_a
        .bootstrap_cross_signing("the cross-signing identity of device A")
        .await;

    let request = RequestId::next();
    device_a.send(Command::Crypto(CryptoCmd::EnableRecovery {
        request,
        passphrase: None,
    }));
    let Event::Crypto(CryptoEvt::RecoveryKey { key, .. }) = device_a
        .wait("the recovery key of device A", |event| {
            matches!(event, Event::Crypto(CryptoEvt::RecoveryKey { request: r, .. }) if *r == request)
        })
        .await
    else {
        unreachable!()
    };
    assert!(!key.expose().is_empty(), "the recovery key is not empty");
    // Enabling recovery signs device A with the identity: the banner must not say "verify this
    // device" once the key is shown.
    device_a
        .wait_status("device A verified after enabling recovery", |status| {
            status.recovery == RecoveryStatus::Enabled
                && status.device == DeviceVerification::Verified
        })
        .await;

    // Device B is a new session: it has no secrets until the key unlocks them. The account's
    // identity is still set up, so the UI offers the recovery key, not a new recovery setup.
    let mut device_b = Device::logged_in(5).await;
    device_b
        .wait_status("recovery incomplete on device B", |status| {
            status.recovery == RecoveryStatus::Incomplete
                && status.cross_signing == CrossSigningStatus::SetUp
        })
        .await;

    let request = RequestId::next();
    device_b.send(Command::Crypto(CryptoCmd::RecoverWithKey {
        request,
        key: SecretString::from(key.expose()),
    }));
    device_b
        .wait("the recovery of device B", |event| {
            matches!(event, Event::Crypto(CryptoEvt::Recovered { request: r }) if *r == request)
        })
        .await;

    // The secrets are here: recovery is enabled and device B is verified by the identity.
    device_b
        .wait_status("recovery enabled and device B verified", |status| {
            status.recovery == RecoveryStatus::Enabled
                && status.device == DeviceVerification::Verified
        })
        .await;
}

#[tokio::test]
#[ignore = "needs the testing/ stack: run tools/e2e"]
async fn dehydrated_device_is_created_after_recovery_key_entry() {
    // Device A sets up recovery, as in the test above. User 6, not 5: both tests set up the
    // account's recovery and cross-signing, so they need their own account.
    let mut device_a = Device::logged_in(6).await;
    device_a
        .bootstrap_cross_signing("the cross-signing identity of device A")
        .await;

    let request = RequestId::next();
    device_a.send(Command::Crypto(CryptoCmd::EnableRecovery {
        request,
        passphrase: None,
    }));
    let Event::Crypto(CryptoEvt::RecoveryKey { key, .. }) = device_a
        .wait("the recovery key of device A", |event| {
            matches!(event, Event::Crypto(CryptoEvt::RecoveryKey { request: r, .. }) if *r == request)
        })
        .await
    else {
        unreachable!()
    };

    // Device B is a new session with the dehydrated devices setting on. The setting is device
    // level: it is read by the core that enters the key, so it is set on B, before the entry.
    let mut device_b = Device::logged_in(6).await;
    device_b
        .wait_status("recovery incomplete on device B", |status| {
            status.recovery == RecoveryStatus::Incomplete
        })
        .await;
    let request = RequestId::next();
    device_b.send(Command::Settings(SettingsCmd::Set {
        request,
        key: DEHYDRATED_DEVICES.to_owned(),
        level: SettingLevel::Device,
        value: json!(true),
    }));
    device_b
        .wait("the setting saved on device B", |event| {
            matches!(event, Event::Settings(SettingsEvt::Done { request: r }) if *r == request)
        })
        .await;

    // The key entry on B unlocks the secrets, then the dehydrated device starts.
    let request = RequestId::next();
    device_b.send(Command::Crypto(CryptoCmd::RecoverWithKey {
        request,
        key: SecretString::from(key.expose()),
    }));
    device_b
        .wait("the recovery of device B", |event| {
            matches!(event, Event::Crypto(CryptoEvt::Recovered { request: r }) if *r == request)
        })
        .await;
    device_b
        .wait("the dehydrated device of device B started", |event| {
            matches!(
                event,
                Event::Crypto(CryptoEvt::Dehydration {
                    state: DehydrationState::Started { device_id: Some(_) },
                })
            )
        })
        .await;

    // Turning the setting off deletes the dehydrated device.
    let request = RequestId::next();
    device_b.send(Command::Settings(SettingsCmd::Set {
        request,
        key: DEHYDRATED_DEVICES.to_owned(),
        level: SettingLevel::Device,
        value: json!(false),
    }));
    device_b
        .wait("the dehydrated device of device B stopped", |event| {
            matches!(
                event,
                Event::Crypto(CryptoEvt::Dehydration {
                    state: DehydrationState::Stopped,
                })
            )
        })
        .await;
}
