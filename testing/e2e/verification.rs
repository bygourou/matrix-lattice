//! Two devices of one account verify each other with emoji (SAS), and both end up verified.

use lattice_core::api::crypto::{SasEmoji, VerificationFlow, VerificationPhase};
use lattice_core::api::{Command, CryptoCmd, CryptoEvt, Event, RequestId};

use crate::harness::Device;

/// Whether `event` is the phase `wanted` of the flow `flow`.
fn in_phase(event: &Event, flow: &VerificationFlow, wanted: &VerificationPhase) -> bool {
    matches!(event, Event::Crypto(CryptoEvt::VerificationState { flow: f, phase: p })
        if f == flow && p == wanted)
}

#[tokio::test]
#[ignore = "needs the testing/ stack: run tools/e2e"]
async fn two_devices_verify_with_emoji() {
    // Device A logs in first, then sets up the account's cross-signing identity.
    let mut device_a = Device::logged_in(4).await;
    device_a
        .bootstrap_cross_signing("the cross-signing identity of device A")
        .await;

    // Device B is a second session of the same account.
    let mut device_b = Device::logged_in(4).await;
    device_b.send(Command::Crypto(CryptoCmd::WatchVerification));

    // A asks to verify its other devices.
    let request = RequestId::next();
    device_a.send(Command::Crypto(CryptoCmd::RequestVerification {
        request,
        user: None,
        device: None,
    }));
    let Event::Crypto(CryptoEvt::VerificationStarted { flow: flow_a, .. }) = device_a
        .wait("the verification started on device A", |event| {
            matches!(event, Event::Crypto(CryptoEvt::VerificationStarted { request: r, .. }) if *r == request)
        })
        .await
    else {
        unreachable!()
    };

    // B sees the request and accepts it.
    let Event::Crypto(CryptoEvt::VerificationRequested { flow: flow_b, .. }) = device_b
        .wait("the verification request on device B", |event| {
            matches!(
                event,
                Event::Crypto(CryptoEvt::VerificationRequested { .. })
            )
        })
        .await
    else {
        unreachable!()
    };
    device_b.send(Command::Crypto(CryptoCmd::AcceptVerification {
        flow: flow_b.clone(),
    }));
    device_a
        .wait("the ready phase on device A", |event| {
            in_phase(event, &flow_a, &VerificationPhase::Ready)
        })
        .await;

    // A starts the SAS; B, the side that did not start it, accepts it.
    device_a.send(Command::Crypto(CryptoCmd::StartSas {
        flow: flow_a.clone(),
    }));
    device_b
        .wait("the SAS offer on device B", |event| {
            in_phase(event, &flow_b, &VerificationPhase::Sas)
        })
        .await;
    device_b.send(Command::Crypto(CryptoCmd::AcceptSas {
        flow: flow_b.clone(),
    }));

    // Both devices show the same emoji.
    let emojis_a = wait_emojis(&mut device_a, &flow_a).await;
    let emojis_b = wait_emojis(&mut device_b, &flow_b).await;
    assert_eq!(emojis_a.len(), 7, "a SAS shows seven emoji");
    assert_eq!(emojis_a, emojis_b, "both devices show the same emoji");

    // The user confirms on both sides: the flow ends verified.
    device_a.send(Command::Crypto(CryptoCmd::ConfirmSas {
        flow: flow_a.clone(),
    }));
    device_b.send(Command::Crypto(CryptoCmd::ConfirmSas {
        flow: flow_b.clone(),
    }));
    device_a
        .wait("the verification done on device A", |event| {
            in_phase(event, &flow_a, &VerificationPhase::Done)
        })
        .await;
    device_b
        .wait("the verification done on device B", |event| {
            in_phase(event, &flow_b, &VerificationPhase::Done)
        })
        .await;
}

/// Waits for the emoji of the SAS of `flow` on `device`.
async fn wait_emojis(device: &mut Device, flow: &VerificationFlow) -> Vec<SasEmoji> {
    let event = device
        .wait("the emoji of the SAS", |event| {
            matches!(event, Event::Crypto(CryptoEvt::SasKeys { flow: f, emojis: Some(_), .. }) if f == flow)
        })
        .await;
    let Event::Crypto(CryptoEvt::SasKeys {
        emojis: Some(emojis),
        ..
    }) = event
    else {
        unreachable!()
    };
    emojis
}
