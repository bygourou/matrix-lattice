use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::api::SessionCmd;
use crate::ctx::AreaHandler;
use crate::session::SessionHandler;
use crate::session::account::tests::{PASSWORD, TIMEOUT, ctx_in};
use crate::test_util::await_event;

use super::*;

const REGISTER_PATH: &str = "/_matrix/client/v3/register";
const EMAIL_TOKEN_PATH: &str = "/_matrix/client/v3/register/email/requestToken";
const SESSION: &str = "uia1";
const EMAIL: &str = "joe@example.org";

/// A mock homeserver that answers the version check, which the SDK makes before a register call.
async fn homeserver() -> MatrixMockServer {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    server
}

/// A 401 answer of the register call: one flow per given stage.
fn uia(stages: &[&str]) -> ResponseTemplate {
    let flows: Vec<Value> = stages
        .iter()
        .map(|stage| json!({ "stages": [stage] }))
        .collect();
    ResponseTemplate::new(401).set_body_json(json!({ "flows": flows, "session": SESSION }))
}

/// The account the register call answers with.
fn created_body() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "user_id": "@joe:localhost",
        "access_token": "tok",
        "device_id": "DEV1"
    }))
}

/// A register call with the given answer body: the answer goes first, so it wins over the
/// catch-all mount that answers the first call.
async fn mount_answer(server: &MatrixMockServer, auth: Value, answer: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(REGISTER_PATH))
        .and(body_partial_json(json!({ "auth": auth })))
        .respond_with(answer)
        .expect(1)
        .mount(server.server())
        .await;
}

/// Mocks the first register call, the one without auth: `first` answers it. It answers once, so
/// the answers mounted after it are the ones that match the later calls.
async fn mount_first(server: &MatrixMockServer, first: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(REGISTER_PATH))
        .respond_with(first)
        .up_to_n_times(1)
        .mount(server.server())
        .await;
}

/// Mocks the email validation request: the link gets the session `sid`.
async fn mount_email_token(server: &MatrixMockServer, answer: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(EMAIL_TOKEN_PATH))
        .respond_with(answer)
        .mount(server.server())
        .await;
}

/// The client secret the email validation request sent. The register call must prove the same.
async fn sent_secret(server: &MatrixMockServer) -> String {
    let requests = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default();
    let sent = requests
        .iter()
        .find(|req| req.url.path() == EMAIL_TOKEN_PATH)
        .expect("the validation request was sent");
    let body: Value = serde_json::from_slice(&sent.body).expect("a JSON body");
    body["client_secret"]
        .as_str()
        .expect("a client secret")
        .to_owned()
}

fn email_answer(request: RequestId, email: &str) -> SessionCmd {
    SessionCmd::RegisterContinue {
        request,
        auth: RegisterAuth::Email {
            email: email.to_owned(),
        },
    }
}

/// Runs `cmd` on `handler` and returns the event that answers it.
async fn run(
    handler: &SessionHandler,
    ctx: &CoreCtx,
    rx: &mut broadcast::Receiver<Event>,
    cmd: SessionCmd,
) -> Option<Event> {
    handler.handle(cmd, ctx).await;
    await_event(rx, TIMEOUT, |_| true).await
}

fn start(server: &MatrixMockServer, request: RequestId) -> SessionCmd {
    SessionCmd::Register {
        request,
        homeserver_url: server.server().uri(),
        username: "joe".to_owned(),
        password: Password(PASSWORD.to_owned()),
    }
}

#[tokio::test]
async fn register_terms_stage_lists_the_policies() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    Mock::given(method("POST"))
        .and(path(REGISTER_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "flows": [{ "stages": ["m.login.terms"] }],
            "session": SESSION,
            "params": { "m.login.terms": { "policies": {
                "privacy": {
                    "version": "1.0",
                    "en": { "name": "Privacy policy", "url": "https://example.org/privacy" },
                    "fr": { "name": "Politique", "url": "https://example.org/fr" }
                }
            } } }
        })))
        .mount(server.server())
        .await;
    let request = RequestId::next();

    let got = run(
        &SessionHandler::default(),
        &ctx,
        &mut rx,
        start(&server, request),
    )
    .await;

    let expected = SessionEvt::RegisterStage {
        request,
        stage: RegisterStage::Terms {
            policies: vec![TermsPolicy {
                name: "Privacy policy".to_owned(),
                url: "https://example.org/privacy".to_owned(),
            }],
        },
    };
    assert_eq!(got, Some(Event::Session(expected)));
}

#[tokio::test]
async fn register_terms_accepted_creates_the_account() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_answer(
        &server,
        json!({ "type": "m.login.terms", "session": SESSION }),
        created_body(),
    )
    .await;
    mount_first(&server, uia(&["m.login.terms"])).await;
    let request = RequestId::next();
    let handler = SessionHandler::default();
    run(&handler, &ctx, &mut rx, start(&server, request)).await;
    let answer = SessionCmd::RegisterContinue {
        request,
        auth: RegisterAuth::AcceptTerms,
    };

    let got = run(&handler, &ctx, &mut rx, answer).await;

    let Some(Event::Session(SessionEvt::LoggedIn { account, .. })) = got else {
        panic!("no LoggedIn event: {got:?}");
    };
    assert_eq!(account.user_id.as_str(), "@joe:localhost");
    assert_eq!(account.device_id.as_str(), "DEV1");
    assert!(ctx.client().is_some());
}

#[tokio::test]
async fn register_dummy_stage_is_answered_without_asking() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_answer(
        &server,
        json!({ "type": "m.login.dummy", "session": SESSION }),
        created_body(),
    )
    .await;
    mount_first(&server, uia(&["m.login.dummy"])).await;
    let request = RequestId::next();

    let got = run(
        &SessionHandler::default(),
        &ctx,
        &mut rx,
        start(&server, request),
    )
    .await;

    assert!(
        matches!(got, Some(Event::Session(SessionEvt::LoggedIn { request: r, .. })) if r == request),
        "{got:?}"
    );
}

#[tokio::test]
async fn register_user_in_use_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(
        &server,
        ResponseTemplate::new(400).set_body_json(json!({
            "errcode": "M_USER_IN_USE",
            "error": "taken"
        })),
    )
    .await;
    let request = RequestId::next();

    let got = run(
        &SessionHandler::default(),
        &ctx,
        &mut rx,
        start(&server, request),
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::RegisterRefused {
            request,
            reason: RegisterRefusal::UserInUse,
        }))
    );
}

#[tokio::test]
async fn register_forbidden_start_means_sign_up_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(
        &server,
        ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "Registration is disabled"
        })),
    )
    .await;
    let request = RequestId::next();

    let got = run(
        &SessionHandler::default(),
        &ctx,
        &mut rx,
        start(&server, request),
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::RegisterRefused {
            request,
            reason: RegisterRefusal::Disabled,
        }))
    );
}

#[tokio::test]
async fn register_continue_without_registration_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let request = RequestId::next();
    let cmd = SessionCmd::RegisterContinue {
        request,
        auth: RegisterAuth::AcceptTerms,
    };

    let got = run(&SessionHandler::default(), &ctx, &mut rx, cmd).await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Other("no registration in progress".to_owned()),
        })
    );
}

#[tokio::test]
async fn register_answer_for_another_stage_is_a_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(&server, uia(&["m.login.terms"])).await;
    let request = RequestId::next();
    let handler = SessionHandler::default();
    run(&handler, &ctx, &mut rx, start(&server, request)).await;
    let answer = SessionCmd::RegisterContinue {
        request,
        auth: RegisterAuth::Token {
            token: "abc".to_owned(),
        },
    };

    let got = run(&handler, &ctx, &mut rx, answer).await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Other("the answer does not match the registration stage".to_owned()),
        })
    );
}

#[tokio::test]
async fn register_email_stage_sends_the_link_and_creates_the_account() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(&server, uia(&["m.login.email.identity"])).await;
    mount_email_token(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({ "sid": "7" })),
    )
    .await;
    let request = RequestId::next();
    let handler = SessionHandler::default();

    let asked = run(&handler, &ctx, &mut rx, start(&server, request)).await;
    assert_eq!(
        asked,
        Some(Event::Session(SessionEvt::RegisterStage {
            request,
            stage: RegisterStage::Email,
        }))
    );
    let sent = run(&handler, &ctx, &mut rx, email_answer(request, EMAIL)).await;
    assert_eq!(
        sent,
        Some(Event::Session(SessionEvt::RegisterStage {
            request,
            stage: RegisterStage::EmailSent {
                email: EMAIL.to_owned(),
            },
        }))
    );
    let secret = sent_secret(&server).await;
    mount_answer(
        &server,
        json!({
            "type": "m.login.email.identity",
            "session": SESSION,
            "threepid_creds": { "sid": "7", "client_secret": secret }
        }),
        created_body(),
    )
    .await;

    let got = run(
        &handler,
        &ctx,
        &mut rx,
        SessionCmd::RegisterContinue {
            request,
            auth: RegisterAuth::EmailConfirmed,
        },
    )
    .await;

    assert!(
        matches!(got, Some(Event::Session(SessionEvt::LoggedIn { request: r, .. })) if r == request),
        "{got:?}"
    );
}

#[tokio::test]
async fn register_email_not_confirmed_is_refused_and_asks_again() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(&server, uia(&["m.login.email.identity"])).await;
    mount_email_token(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({ "sid": "7" })),
    )
    .await;
    let request = RequestId::next();
    let handler = SessionHandler::default();
    run(&handler, &ctx, &mut rx, start(&server, request)).await;
    run(&handler, &ctx, &mut rx, email_answer(request, EMAIL)).await;
    let secret = sent_secret(&server).await;
    // The first answer is not confirmed: the server gives a new session.
    mount_answer(
        &server,
        json!({
            "type": "m.login.email.identity",
            "session": SESSION,
            "threepid_creds": { "sid": "7", "client_secret": secret }
        }),
        ResponseTemplate::new(401).set_body_json(json!({
            "flows": [{ "stages": ["m.login.email.identity"] }],
            "session": "uia2",
            "errcode": "M_UNAUTHORIZED",
            "error": "Email not confirmed"
        })),
    )
    .await;
    let confirm = || SessionCmd::RegisterContinue {
        request,
        auth: RegisterAuth::EmailConfirmed,
    };

    let refused = run(&handler, &ctx, &mut rx, confirm()).await;
    assert_eq!(
        refused,
        Some(Event::Session(SessionEvt::RegisterRefused {
            request,
            reason: RegisterRefusal::NotConfirmed,
        }))
    );
    mount_answer(
        &server,
        json!({
            "type": "m.login.email.identity",
            "session": "uia2",
            "threepid_creds": { "sid": "7", "client_secret": secret }
        }),
        created_body(),
    )
    .await;

    let got = run(&handler, &ctx, &mut rx, confirm()).await;

    assert!(
        matches!(got, Some(Event::Session(SessionEvt::LoggedIn { request: r, .. })) if r == request),
        "{got:?}"
    );
}

#[tokio::test]
async fn register_email_already_in_use_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(&server, uia(&["m.login.email.identity"])).await;
    mount_email_token(
        &server,
        ResponseTemplate::new(400).set_body_json(json!({
            "errcode": "M_THREEPID_IN_USE",
            "error": "Email in use"
        })),
    )
    .await;
    let request = RequestId::next();
    let handler = SessionHandler::default();
    run(&handler, &ctx, &mut rx, start(&server, request)).await;

    let got = run(&handler, &ctx, &mut rx, email_answer(request, EMAIL)).await;

    assert_eq!(
        got,
        Some(Event::Session(SessionEvt::RegisterRefused {
            request,
            reason: RegisterRefusal::EmailInUse,
        }))
    );
}

#[tokio::test]
async fn register_token_stage_creates_the_account() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(&server, uia(&["m.login.registration_token"])).await;
    mount_answer(
        &server,
        json!({
            "type": "m.login.registration_token",
            "session": SESSION,
            "token": "abc"
        }),
        created_body(),
    )
    .await;
    let request = RequestId::next();
    let handler = SessionHandler::default();

    let asked = run(&handler, &ctx, &mut rx, start(&server, request)).await;
    assert_eq!(
        asked,
        Some(Event::Session(SessionEvt::RegisterStage {
            request,
            stage: RegisterStage::Token,
        }))
    );
    let got = run(
        &handler,
        &ctx,
        &mut rx,
        SessionCmd::RegisterContinue {
            request,
            auth: RegisterAuth::Token {
                token: "abc".to_owned(),
            },
        },
    )
    .await;

    assert!(
        matches!(got, Some(Event::Session(SessionEvt::LoggedIn { request: r, .. })) if r == request),
        "{got:?}"
    );
}

#[tokio::test]
async fn register_captcha_stage_gives_the_fallback_page_and_creates_the_account() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(&server, uia(&["m.login.recaptcha"])).await;
    mount_answer(&server, json!({ "session": SESSION }), created_body()).await;
    let request = RequestId::next();
    let handler = SessionHandler::default();

    let asked = run(&handler, &ctx, &mut rx, start(&server, request)).await;
    let fallback_url = format!(
        "{}/_matrix/client/v3/auth/m.login.recaptcha/fallback/web?session={SESSION}",
        server.server().uri()
    );
    assert_eq!(
        asked,
        Some(Event::Session(SessionEvt::RegisterStage {
            request,
            stage: RegisterStage::Captcha { fallback_url },
        }))
    );
    let got = run(
        &handler,
        &ctx,
        &mut rx,
        SessionCmd::RegisterContinue {
            request,
            auth: RegisterAuth::CaptchaDone,
        },
    )
    .await;

    assert!(
        matches!(got, Some(Event::Session(SessionEvt::LoggedIn { request: r, .. })) if r == request),
        "{got:?}"
    );
}

#[tokio::test]
async fn register_sso_only_is_unsupported_and_keeps_no_registration() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(&server, uia(&["m.login.sso"])).await;
    let request = RequestId::next();
    let handler = SessionHandler::default();

    let asked = run(&handler, &ctx, &mut rx, start(&server, request)).await;
    assert_eq!(
        asked,
        Some(Event::Session(SessionEvt::RegisterStage {
            request,
            stage: RegisterStage::Unsupported,
        }))
    );
    let got = run(
        &handler,
        &ctx,
        &mut rx,
        SessionCmd::RegisterContinue {
            request,
            auth: RegisterAuth::AcceptTerms,
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Other("no registration in progress".to_owned()),
        })
    );
}

#[tokio::test]
async fn register_cancel_then_continue_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_first(&server, uia(&["m.login.terms"])).await;
    let request = RequestId::next();
    let handler = SessionHandler::default();
    run(&handler, &ctx, &mut rx, start(&server, request)).await;
    handler.handle(SessionCmd::RegisterCancel, &ctx).await;

    let got = run(
        &handler,
        &ctx,
        &mut rx,
        SessionCmd::RegisterContinue {
            request,
            auth: RegisterAuth::AcceptTerms,
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Other("no registration in progress".to_owned()),
        })
    );
}

#[tokio::test]
async fn register_refused_dummy_stage_drops_the_registration() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_in(dir.path());
    let server = homeserver().await;
    mount_answer(
        &server,
        json!({ "type": "m.login.dummy", "session": SESSION }),
        ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "Refused"
        })),
    )
    .await;
    mount_first(&server, uia(&["m.login.dummy"])).await;
    let request = RequestId::next();
    let handler = SessionHandler::default();

    let refused = run(&handler, &ctx, &mut rx, start(&server, request)).await;
    assert_eq!(
        refused,
        Some(Event::Session(SessionEvt::RegisterRefused {
            request,
            reason: RegisterRefusal::Other,
        }))
    );
    let got = run(
        &handler,
        &ctx,
        &mut rx,
        SessionCmd::RegisterContinue {
            request,
            auth: RegisterAuth::AcceptTerms,
        },
    )
    .await;

    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Other("no registration in progress".to_owned()),
        })
    );
}

#[test]
fn captcha_url_without_a_session_has_no_session_query() {
    let homeserver = Url::parse("https://example.org").unwrap();

    let url = captcha_url(&homeserver, None).unwrap();

    assert_eq!(
        url,
        "https://example.org/_matrix/client/v3/auth/m.login.recaptcha/fallback/web"
    );
}

#[test]
fn next_stage_skips_flows_with_stages_this_client_cannot_answer() {
    let info = UiaaInfo::new(vec![
        matrix_sdk::ruma::api::client::uiaa::AuthFlow::new(vec![AuthType::Sso]),
        matrix_sdk::ruma::api::client::uiaa::AuthFlow::new(vec![AuthType::Dummy, AuthType::Terms]),
    ]);

    assert_eq!(next_stage(&info), Some(AuthType::Dummy));
}

#[test]
fn next_stage_is_none_without_a_flow_this_client_can_complete() {
    let info = UiaaInfo::new(vec![matrix_sdk::ruma::api::client::uiaa::AuthFlow::new(
        vec![AuthType::Sso],
    )]);

    assert_eq!(next_stage(&info), None);
}

#[test]
fn captcha_url_points_at_the_fallback_page_of_the_session() {
    let homeserver = Url::parse("https://example.org").unwrap();

    let url = captcha_url(&homeserver, Some("a b")).unwrap();

    assert_eq!(
        url,
        "https://example.org/_matrix/client/v3/auth/m.login.recaptcha/fallback/web?session=a+b"
    );
}
