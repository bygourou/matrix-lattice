//! Password login through MAS's compatibility layer, and OIDC client registration with MAS.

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
