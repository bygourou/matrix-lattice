use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use wiremock::matchers::{body_partial_json, method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::session::Account;
use crate::api::{ErrorKind, Event, SessionCmd};
use crate::ctx::AreaHandler;
use crate::session::SessionHandler;
use crate::test_util::{self, await_event};

pub(in crate::session) const TIMEOUT: Duration = Duration::from_secs(5);
/// The UIA session the mock homeserver hands out.
pub(in crate::session) const UIA_SESSION: &str = "uia1";
/// The password of the mock account.
pub(in crate::session) const PASSWORD: &str = "secret";

/// A context on a fresh temp data dir, with its event receiver.
pub(in crate::session) fn ctx_in(dir: &std::path::Path) -> (CoreCtx, broadcast::Receiver<Event>) {
    let (events, rx) = broadcast::channel(64);
    (CoreCtx::new(test_util::test_config(dir), events), rx)
}

/// A mock homeserver that answers the version check and a successful password login.
pub(in crate::session) async fn server_with_login() -> MatrixMockServer {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    server.mock_login().ok().mount().await;
    server
}

/// Logs in through the handler and returns the account of the `LoggedIn` answer.
pub(in crate::session) async fn login(
    ctx: &CoreCtx,
    rx: &mut broadcast::Receiver<Event>,
    server: &MatrixMockServer,
) -> Account {
    let request = RequestId::next();
    let cmd = SessionCmd::LoginPassword {
        request,
        homeserver_url: server.server().uri(),
        username: "joe".to_owned(),
        password: Password(PASSWORD.to_owned()),
    };
    SessionHandler::default().handle(cmd, ctx).await;
    let got = await_event(rx, TIMEOUT, |evt| {
        matches!(evt, Event::Session(SessionEvt::LoggedIn { request: r, .. }) if *r == request)
            || matches!(evt, Event::Error { request: Some(r), .. } if *r == request)
    })
    .await;
    let Some(Event::Session(SessionEvt::LoggedIn { account, .. })) = got else {
        panic!("no LoggedIn event: {got:?}");
    };
    account
}

/// Whether `evt` is the unsolicited capabilities announcement of a login: it lands
/// whenever its probe finishes, so it is not part of a command's answers.
fn is_capabilities(evt: &Event) -> bool {
    matches!(evt, Event::Session(SessionEvt::Capabilities { .. }))
}

/// Runs `cmd` through the handler and returns its answer: the one event it emits. The handler
/// finishes the command before it returns, so the answer is the next event.
pub(in crate::session) async fn answer_to(
    ctx: &CoreCtx,
    rx: &mut broadcast::Receiver<Event>,
    cmd: SessionCmd,
) -> Option<Event> {
    while rx.try_recv().is_ok() {}
    SessionHandler::default().handle(cmd, ctx).await;
    let answer = await_event(rx, TIMEOUT, |evt| !is_capabilities(evt)).await;
    // The command answers once: nothing else may be left after its answer.
    let extra: Vec<Event> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|evt| !is_capabilities(evt))
        .collect();
    assert!(extra.is_empty(), "second answer: {extra:?}");
    answer
}

/// Answers `method` requests on the paths matching `regex` with `body`.
pub(in crate::session) async fn mock_json(
    server: &MatrixMockServer,
    verb: &str,
    regex: &str,
    body: Value,
) {
    Mock::given(method(verb))
        .and(path_regex(regex))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server.server())
        .await;
}

/// Mocks a password-checked POST endpoint. The call without auth gets the UIA flows and session
/// (one call expected); the call that sends `sent` with that session gets `answer` (one call
/// expected).
pub(in crate::session) async fn mock_uia(
    server: &MatrixMockServer,
    endpoint: &str,
    sent: &str,
    answer: ResponseTemplate,
) {
    Mock::given(method("POST"))
        .and(path(endpoint))
        .and(body_partial_json(json!({
            "auth": {"type": "m.login.password", "password": sent, "session": UIA_SESSION}
        })))
        .respond_with(answer)
        .expect(1)
        .mount(server.server())
        .await;
    Mock::given(method("POST"))
        .and(path(endpoint))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "flows": [{"stages": ["m.login.password"]}],
            "session": UIA_SESSION
        })))
        .expect(1)
        .mount(server.server())
        .await;
}

/// A refused password, as the homeserver answers it.
pub(in crate::session) fn wrong_password() -> ResponseTemplate {
    ResponseTemplate::new(403).set_body_json(json!({
        "errcode": "M_FORBIDDEN",
        "error": "Invalid password"
    }))
}

/// The profile fields of the mock account, as the server reads them.
async fn mock_profile(server: &MatrixMockServer, name: Value, avatar: Value) {
    mock_json(
        server,
        "GET",
        r"^/_matrix/client/v3/profile/[^/]+/displayname$",
        name,
    )
    .await;
    mock_json(
        server,
        "GET",
        r"^/_matrix/client/v3/profile/[^/]+/avatar_url$",
        avatar,
    )
    .await;
}

#[tokio::test]
async fn own_profile_reads_name_and_avatar() {
    let server = server_with_login().await;
    mock_profile(
        &server,
        json!({"displayname": "Joe"}),
        json!({"avatar_url": "mxc://example.org/abc"}),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(&ctx, &mut rx, SessionCmd::GetOwnProfile { request }).await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::OwnProfile {
            request,
            display_name: Some("Joe".to_owned()),
            avatar: Some(MxcUri::from("mxc://example.org/abc")),
        }))
    );
}

#[tokio::test]
async fn set_display_name_empty_removes_it() {
    let server = server_with_login().await;
    // Removed by a DELETE when the server has the endpoint, else by a PUT without a name.
    mock_json(
        &server,
        "DELETE",
        r"^/_matrix/client/v3/profile/[^/]+/displayname$",
        json!({}),
    )
    .await;
    mock_json(
        &server,
        "PUT",
        r"^/_matrix/client/v3/profile/[^/]+/displayname$",
        json!({}),
    )
    .await;
    mock_profile(&server, json!({}), json!({})).await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::SetDisplayName {
            request,
            name: "   ".to_owned(),
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::OwnProfile {
            request,
            display_name: None,
            avatar: None,
        }))
    );
    let requests = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default();
    let removed = requests
        .iter()
        .any(|req| req.url.path().ends_with("/displayname") && req.method.as_str() != "GET");
    assert!(removed, "no request removed the display name");
}

#[tokio::test]
async fn set_avatar_uploads_then_rereads() {
    let server = server_with_login().await;
    Mock::given(method("POST"))
        .and(path("/_matrix/media/v3/upload"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"content_uri": "mxc://example.org/new"})),
        )
        .expect(1)
        .mount(server.server())
        .await;
    // The SDK reads the upload limit before it uploads.
    mock_json(
        &server,
        "GET",
        r"^/_matrix/client/v1/media/config$",
        json!({"m.upload.size": 50_000_000}),
    )
    .await;
    // The upload points the profile at the new picture.
    mock_json(
        &server,
        "PUT",
        r"^/_matrix/client/v3/profile/[^/]+/avatar_url$",
        json!({}),
    )
    .await;
    mock_profile(
        &server,
        json!({"displayname": "Joe"}),
        json!({"avatar_url": "mxc://example.org/new"}),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::SetOwnAvatar {
            request,
            image: Some(AvatarImage {
                mime: "image/png".to_owned(),
                data: b"\x89PNG".to_vec(),
            }),
        },
    )
    .await;
    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::OwnProfile {
            request,
            display_name: Some("Joe".to_owned()),
            avatar: Some(MxcUri::from("mxc://example.org/new")),
        }))
    );
}

#[tokio::test]
async fn threepids_lists_email_and_skips_unknown() {
    let server = server_with_login().await;
    mock_json(
        &server,
        "GET",
        r"^/_matrix/client/v3/account/3pid$",
        json!({"threepids": [
            {"medium": "email", "address": "joe@example.org", "validated_at": 1, "added_at": 1},
            {"medium": "xmpp", "address": "joe@xmpp.example.org", "validated_at": 1, "added_at": 1},
            {"medium": "msisdn", "address": "33600000000", "validated_at": 1, "added_at": 1}
        ]}),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(&ctx, &mut rx, SessionCmd::GetThreepids { request }).await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::Threepids {
            request,
            threepids: vec![
                Threepid {
                    medium: ThreepidMedium::Email,
                    address: "joe@example.org".to_owned(),
                },
                Threepid {
                    medium: ThreepidMedium::Msisdn,
                    address: "33600000000".to_owned(),
                },
            ],
        }))
    );
}

#[tokio::test]
async fn add_email_returns_validation() {
    let server = server_with_login().await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/account/3pid/email/requestToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "sid": "123abc",
            "submit_url": "https://example.org/submit"
        })))
        .expect(1)
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::AddEmail {
            request,
            email: "joe@example.org".to_owned(),
        },
    )
    .await;

    let Some(Event::Session(SessionEvt::EmailValidationSent {
        request: answered,
        validation,
    })) = got
    else {
        panic!("no EmailValidationSent event: {got:?}");
    };
    assert_eq!(answered, request);
    assert_eq!(validation.email, "joe@example.org");
    assert_eq!(validation.sid, "123abc");
    assert!(!validation.client_secret.is_empty());
    // The secret sent to the server is the one handed back for the confirmation.
    let requests = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default();
    let sent: Vec<Value> = requests
        .iter()
        .filter(|req| req.url.path().ends_with("/requestToken"))
        .map(|req| serde_json::from_slice(&req.body).unwrap())
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["client_secret"], validation.client_secret);
}

#[tokio::test]
async fn confirm_email_retries_with_password_session() {
    let server = server_with_login().await;
    mock_uia(
        &server,
        "/_matrix/client/v3/account/3pid/add",
        PASSWORD,
        ResponseTemplate::new(200).set_body_json(json!({})),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::ConfirmEmail {
            request,
            validation: EmailValidation {
                email: "joe@example.org".to_owned(),
                client_secret: "secret123".to_owned(),
                sid: "sid1".to_owned(),
            },
            password: Password(PASSWORD.to_owned()),
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::AccountDone { request }))
    );
}

#[tokio::test]
async fn remove_threepid_answers_done() {
    let server = server_with_login().await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/account/3pid/delete"))
        .and(body_partial_json(json!({
            "medium": "email",
            "address": "joe@example.org"
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"id_server_unbind_result": "no-support"})),
        )
        .expect(1)
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::RemoveThreepid {
            request,
            threepid: Threepid {
                medium: ThreepidMedium::Email,
                address: "joe@example.org".to_owned(),
            },
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::AccountDone { request }))
    );
}

#[tokio::test]
async fn change_password_wrong_current_is_auth() {
    let server = server_with_login().await;
    mock_uia(
        &server,
        "/_matrix/client/v3/account/password",
        "wrong",
        wrong_password(),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::ChangePassword {
            request,
            current: Password("wrong".to_owned()),
            new: Password("new-secret".to_owned()),
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Auth,
        })
    );
    assert!(ctx.client().is_some());
}

#[tokio::test]
async fn change_password_succeeds_after_uia() {
    let server = server_with_login().await;
    mock_uia(
        &server,
        "/_matrix/client/v3/account/password",
        PASSWORD,
        ResponseTemplate::new(200).set_body_json(json!({})),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::ChangePassword {
            request,
            current: Password(PASSWORD.to_owned()),
            new: Password("new-secret".to_owned()),
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::AccountDone { request }))
    );
}

#[tokio::test]
async fn deactivate_erases_local_session_and_logs_out() {
    let server = server_with_login().await;
    mock_uia(
        &server,
        "/_matrix/client/v3/account/deactivate",
        PASSWORD,
        ResponseTemplate::new(200).set_body_json(json!({"id_server_unbind_result": "no-support"})),
    )
    .await;
    // The account is gone: no server logout may follow.
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/logout"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let account = login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::DeactivateAccount {
            request,
            password: Password(PASSWORD.to_owned()),
            erase: false,
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::LoggedOut {
            request: Some(request)
        }))
    );
    let user = account.user_id.as_str();
    assert!(ctx.client().is_none());
    assert_eq!(ctx.secrets().get(&format!("{user}/session")).unwrap(), None);
    assert!(store::load_all(&ctx).await.unwrap().is_empty());
    assert!(!store::store_dir(&ctx.config().data_dir, user).exists());
}

#[tokio::test]
async fn deactivate_wrong_password_keeps_session() {
    let server = server_with_login().await;
    mock_uia(
        &server,
        "/_matrix/client/v3/account/deactivate",
        "wrong",
        wrong_password(),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let account = login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::DeactivateAccount {
            request,
            password: Password("wrong".to_owned()),
            erase: false,
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Auth,
        })
    );
    let user = account.user_id.as_str();
    assert!(ctx.client().is_some());
    assert!(
        ctx.secrets()
            .get(&format!("{user}/session"))
            .unwrap()
            .is_some()
    );
    assert!(store::store_dir(&ctx.config().data_dir, user).is_dir());
}

#[tokio::test]
async fn confirm_email_wrong_password_is_auth() {
    let server = server_with_login().await;
    mock_uia(
        &server,
        "/_matrix/client/v3/account/3pid/add",
        "wrong",
        wrong_password(),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::ConfirmEmail {
            request,
            validation: EmailValidation {
                email: "joe@example.org".to_owned(),
                client_secret: "secret123".to_owned(),
                sid: "sid1".to_owned(),
            },
            password: Password("wrong".to_owned()),
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Auth,
        })
    );
}

#[tokio::test]
async fn remove_threepid_failure_is_reported() {
    let server = server_with_login().await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/account/3pid/delete"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND",
            "error": "No such third-party ID"
        })))
        .expect(1)
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::RemoveThreepid {
            request,
            threepid: Threepid {
                medium: ThreepidMedium::Email,
                address: "joe@example.org".to_owned(),
            },
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::NotFound,
        })
    );
}

#[tokio::test]
async fn set_avatar_none_removes_it() {
    let server = server_with_login().await;
    // Removed by a DELETE when the server has the endpoint, else by a PUT without a picture.
    mock_json(
        &server,
        "DELETE",
        r"^/_matrix/client/v3/profile/[^/]+/avatar_url$",
        json!({}),
    )
    .await;
    mock_json(
        &server,
        "PUT",
        r"^/_matrix/client/v3/profile/[^/]+/avatar_url$",
        json!({}),
    )
    .await;
    mock_profile(&server, json!({"displayname": "Joe"}), json!({})).await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::SetOwnAvatar {
            request,
            image: None,
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::OwnProfile {
            request,
            display_name: Some("Joe".to_owned()),
            avatar: None,
        }))
    );
    let requests = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default();
    let removed = requests
        .iter()
        .any(|req| req.url.path().ends_with("/avatar_url") && req.method.as_str() != "GET");
    assert!(removed, "no request removed the avatar");
}

#[tokio::test]
async fn change_password_without_password_flow_is_unsupported() {
    let server = server_with_login().await;
    // Only a dummy stage is offered: the password must not be sent, so the server sees one
    // call only (`expect(1)` is checked when the server drops).
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/account/password"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "flows": [{"stages": ["m.login.dummy"]}],
            "session": UIA_SESSION
        })))
        .expect(1)
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::ChangePassword {
            request,
            current: Password(PASSWORD.to_owned()),
            new: Password("new-secret".to_owned()),
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Other("password auth not offered".to_owned()),
        })
    );
}

#[tokio::test]
async fn change_password_forbidden_without_uia_is_not_wrong_password() {
    let server = server_with_login().await;
    // A plain M_FORBIDDEN on the first call is not a refused password: no UIA step was asked.
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/account/password"))
        .respond_with(wrong_password())
        .expect(1)
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::ChangePassword {
            request,
            current: Password(PASSWORD.to_owned()),
            new: Password("new-secret".to_owned()),
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        })
    );
}

#[tokio::test]
async fn confirm_email_not_validated_is_other() {
    let server = server_with_login().await;
    mock_uia(
        &server,
        "/_matrix/client/v3/account/3pid/add",
        PASSWORD,
        ResponseTemplate::new(400).set_body_json(json!({
            "errcode": "M_THREEPID_AUTH_FAILED",
            "error": "Third-party identifier not validated"
        })),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::ConfirmEmail {
            request,
            validation: EmailValidation {
                email: "joe@example.org".to_owned(),
                client_secret: "secret123".to_owned(),
                sid: "sid1".to_owned(),
            },
            password: Password(PASSWORD.to_owned()),
        },
    )
    .await;

    let Some(Event::Error {
        area: Area::Session,
        request: Some(answered),
        kind: ErrorKind::Other(text),
    }) = got
    else {
        panic!("expected an Other error: {got:?}");
    };
    assert_eq!(answered, request);
    assert!(text.contains("not validated"), "{text}");
}

#[tokio::test]
async fn set_avatar_bad_mime_is_other() {
    let server = server_with_login().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    login(&ctx, &mut rx, &server).await;
    let request = RequestId::next();

    let got = answer_to(
        &ctx,
        &mut rx,
        SessionCmd::SetOwnAvatar {
            request,
            image: Some(AvatarImage {
                mime: "not a mime".to_owned(),
                data: b"\x89PNG".to_vec(),
            }),
        },
    )
    .await;

    let Some(Event::Error {
        area: Area::Session,
        request: Some(answered),
        kind: ErrorKind::Other(_),
    }) = got
    else {
        panic!("expected an Other error: {got:?}");
    };
    assert_eq!(answered, request);
    // Nothing was uploaded: the bad type is refused before the request.
    let requests = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default();
    assert!(
        requests
            .iter()
            .all(|req| !req.url.path().contains("/media/")),
        "an upload was sent"
    );
}

#[tokio::test]
async fn account_commands_without_client_fail_with_auth() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let cases: [fn(RequestId) -> SessionCmd; 9] = [
        |request| SessionCmd::GetOwnProfile { request },
        |request| SessionCmd::SetDisplayName {
            request,
            name: "Joe".to_owned(),
        },
        |request| SessionCmd::SetOwnAvatar {
            request,
            image: None,
        },
        |request| SessionCmd::GetThreepids { request },
        |request| SessionCmd::AddEmail {
            request,
            email: "joe@example.org".to_owned(),
        },
        |request| SessionCmd::ConfirmEmail {
            request,
            validation: EmailValidation {
                email: "joe@example.org".to_owned(),
                client_secret: "secret123".to_owned(),
                sid: "sid1".to_owned(),
            },
            password: Password(PASSWORD.to_owned()),
        },
        |request| SessionCmd::RemoveThreepid {
            request,
            threepid: Threepid {
                medium: ThreepidMedium::Email,
                address: "joe@example.org".to_owned(),
            },
        },
        |request| SessionCmd::ChangePassword {
            request,
            current: Password(PASSWORD.to_owned()),
            new: Password("new-secret".to_owned()),
        },
        |request| SessionCmd::DeactivateAccount {
            request,
            password: Password(PASSWORD.to_owned()),
            erase: false,
        },
    ];

    for make in cases {
        let request = RequestId::next();
        let got = answer_to(&ctx, &mut rx, make(request)).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Auth,
            }),
            "{:?}",
            make(request)
        );
    }
}

#[tokio::test]
async fn own_member_event_emits_the_changed_own_profile() {
    use matrix_sdk::ruma::events::AnySyncStateEvent;
    use matrix_sdk::ruma::{OwnedRoomId, serde::Raw};
    use matrix_sdk::sync::{JoinedRoomUpdate, RoomUpdates, State};

    let server = server_with_login().await;
    let client = server.client_builder().build().await;
    mock_profile(
        &server,
        json!({"displayname": "Joe New"}),
        json!({"avatar_url": "mxc://example.org/new"}),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let own = client
        .user_id()
        .expect("the mock client is logged in")
        .to_string();
    let event: Raw<AnySyncStateEvent> = Raw::new(&json!({
        "type": "m.room.member",
        "state_key": own,
        "content": { "membership": "join", "displayname": "Joe New" },
    }))
    .unwrap()
    .cast_unchecked();
    let joined = JoinedRoomUpdate {
        state: State::After(vec![event]),
        ..Default::default()
    };
    let mut room_updates = RoomUpdates::default();
    room_updates
        .joined
        .insert(OwnedRoomId::try_from("!room:example.org").unwrap(), joined);
    let (updates_tx, updates_rx) = broadcast::channel(8);
    let (_client_tx, changes) = tokio::sync::watch::channel(Some(client.clone()));
    let task = tokio::spawn(follow_client_profile(
        ctx.clone(),
        client,
        updates_rx,
        changes,
    ));

    updates_tx.send(room_updates).unwrap();

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(evt, Event::Session(SessionEvt::OwnProfile { display_name: Some(name), .. }) if name == "Joe New")
    })
    .await;
    let Some(Event::Session(SessionEvt::OwnProfile {
        display_name,
        avatar,
        ..
    })) = got
    else {
        panic!("expected OwnProfile, got {got:?}");
    };
    assert_eq!(display_name.as_deref(), Some("Joe New"));
    assert_eq!(avatar, Some(MxcUri::from("mxc://example.org/new")));
    task.abort();
}
