//! A recovery key made on one device unlocks the account's secrets on a new device.

use lattice_core::api::crypto::{DeviceVerification, RecoveryStatus, SecretString};
use lattice_core::api::{Command, CryptoCmd, CryptoEvt, Event, RequestId};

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

    // Device B is a new session: it has no secrets until the key unlocks them.
    let mut device_b = Device::logged_in(5).await;
    device_b
        .wait_status("recovery incomplete on device B", |status| {
            status.recovery == RecoveryStatus::Incomplete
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
