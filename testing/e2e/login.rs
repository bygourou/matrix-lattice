//! Password login through MAS's compatibility layer, and OIDC client registration with MAS.

use lattice_core::api::session::{QrGrantProgress, QrLoginProgress};
use lattice_core::api::{Command, Event, RequestId, SessionCmd, SessionEvt};

use crate::harness::{Device, homeserver, user};

#[tokio::test]
#[ignore = "needs the testing/ stack: run tools/e2e"]
async fn password_login_gives_the_account() {
    let device = Device::logged_in(1).await;
    let account = device.account.expect("account");
    assert_eq!(account.user_id.as_str(), user(1));
}

/// MAS accepts Lattice's dynamic client registration (client_uri = brand::APP_URL, loopback
/// redirect) and the browser step starts. The browser itself is not driven: the login is
/// cancelled once it waits for the user.
#[tokio::test]
#[ignore = "needs the testing/ stack: run tools/e2e"]
async fn oidc_registration_is_accepted_by_mas() {
    let mut device = Device::new();
    let request = RequestId::next();
    device.send(Command::Session(SessionCmd::LoginOidc {
        request,
        homeserver_url: homeserver(),
        sign_up: false,
    }));
    let event = device
        .wait("the browser step or an error", |event| match event {
            Event::Session(SessionEvt::LoginWaitingForBrowser { request: r }) => *r == request,
            Event::Error { request: r, .. } => *r == Some(request),
            _ => false,
        })
        .await;
    assert!(
        matches!(
            event,
            Event::Session(SessionEvt::LoginWaitingForBrowser { .. })
        ),
        "OIDC login failed before the browser step: {event:?}"
    );

    device.send(Command::Session(SessionCmd::CancelLogin { login: request }));
    device
        .wait("LoginCancelled", |event| {
            matches!(event, Event::Session(SessionEvt::LoginCancelled { request: r }) if *r == request)
        })
        .await;
}

/// A new device shows its QR code and this device scans it. This device shows the check code, the
/// user types it on the new device, and this device reaches the approval page of the grant. The
/// approval itself is not driven. SDK 0.19.1 sends `LoginProtocolAccepted` to the new device only
/// after this device's `Confirm`, and the new device shows its user code only after that message.
/// MAS asks for that user code on the approval page (the grant only has the plain
/// `verification_uri`), so the approval cannot be completed before the new device shows the code.
/// The test cancels the grant there, so the new device is not logged in and the approval, the
/// secrets transfer and `QrGrantDone` are not covered.
#[tokio::test]
#[ignore = "needs the testing/ stack: run tools/e2e"]
async fn qr_login_new_device_generates_existing_scans() {
    let mut existing = Device::logged_in(1).await;
    // The grant hands the account's cross-signing keys to the new device, so they must exist here.
    existing
        .bootstrap_cross_signing("the cross-signing identity of this device")
        .await;
    let mut new = Device::new();

    let login = RequestId::next();
    new.send(Command::Session(SessionCmd::LoginQrGenerate {
        request: login,
        homeserver_url: homeserver(),
    }));
    let event = new
        .wait("the QR code of the new device", |event| match event {
            Event::Session(SessionEvt::QrLoginProgress {
                request: r,
                progress: QrLoginProgress::QrReady { .. },
            }) => *r == login,
            Event::Error { request, .. } => *request == Some(login),
            _ => false,
        })
        .await;
    let Event::Session(SessionEvt::QrLoginProgress {
        progress: QrLoginProgress::QrReady { data },
        ..
    }) = event
    else {
        panic!("the new device shows no QR code: {event:?}");
    };

    let grant = RequestId::next();
    existing.send(Command::Session(SessionCmd::GrantQrScan {
        request: grant,
        qr: data,
    }));
    let event = existing
        .wait("the check code on this device", |event| match event {
            Event::Session(SessionEvt::QrGrantProgress {
                request: r,
                progress: QrGrantProgress::ShowCheckCode { .. },
            }) => *r == grant,
            Event::Error { request, .. } => *request == Some(grant),
            _ => false,
        })
        .await;
    let Event::Session(SessionEvt::QrGrantProgress {
        progress: QrGrantProgress::ShowCheckCode { code },
        ..
    }) = event
    else {
        panic!("the grant on this device shows no check code: {event:?}");
    };
    // The new device takes the check code only once it has seen the scan (its `QrScanned` step):
    // before that, the code is ignored.
    new.wait("the scan on the new device", |event| match event {
        Event::Session(SessionEvt::QrLoginProgress {
            request: r,
            progress: QrLoginProgress::QrScanned,
        }) => *r == login,
        Event::Error { request, .. } => *request == Some(login),
        _ => false,
    })
    .await;
    new.send(Command::Session(SessionCmd::QrLoginCheckCode {
        login,
        code,
    }));

    let event = existing
        .wait("the approval page of the grant", |event| match event {
            Event::Session(SessionEvt::QrGrantProgress {
                request: r,
                progress: QrGrantProgress::WaitingForAuth { .. },
            }) => *r == grant,
            Event::Error { request, .. } => *request == Some(grant),
            _ => false,
        })
        .await;
    let Event::Session(SessionEvt::QrGrantProgress {
        progress: QrGrantProgress::WaitingForAuth { uri },
        ..
    }) = event
    else {
        panic!("the grant on this device has no approval page: {event:?}");
    };
    assert!(!uri.is_empty(), "the approval page has no URI");
    existing.send(Command::Session(SessionCmd::GrantQrContinue {
        login: grant,
    }));
    // The approval in MAS is not driven (see the doc of this test): the grant is cancelled instead.
    existing.send(Command::Session(SessionCmd::CancelLogin { login: grant }));
    let event = existing
        .wait("LoginCancelled for the grant", |event| match event {
            Event::Session(SessionEvt::LoginCancelled { request: r }) => *r == grant,
            Event::Error { request, .. } => *request == Some(grant),
            _ => false,
        })
        .await;
    assert!(
        matches!(event, Event::Session(SessionEvt::LoginCancelled { .. })),
        "the grant on this device did not stop: {event:?}"
    );
    // The new device waits for the approval it never gets: its login is cancelled too.
    new.send(Command::Session(SessionCmd::CancelLogin { login }));
    let event = new
        .wait("LoginCancelled for the new device", |event| match event {
            Event::Session(SessionEvt::LoginCancelled { request: r }) => *r == login,
            Event::Error { request, .. } => *request == Some(login),
            _ => false,
        })
        .await;
    assert!(
        matches!(event, Event::Session(SessionEvt::LoginCancelled { .. })),
        "the login on the new device did not stop: {event:?}"
    );
}
