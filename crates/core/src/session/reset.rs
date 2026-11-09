//! Password reset by email, without a session. A link is sent to the address, then the new password
//! is set with the validated email. Nothing is logged in: the user signs in again afterwards.

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::account::{
    change_password, request_password_change_token_via_email,
};
use matrix_sdk::ruma::api::error::ErrorKind as MatrixErrorKind;
use matrix_sdk::ruma::{ClientSecret, OwnedClientSecret, OwnedSessionId, uint};

use crate::api::session::{Password, RegisterRefusal};
use crate::api::{Event, RequestId, SessionEvt};
use crate::ctx::CoreCtx;

use super::SessionError;
use super::register;

/// A reset whose link was sent: the client that sent it, and the validation the link belongs to.
#[derive(Debug)]
pub(super) struct Pending {
    client: Client,
    client_secret: OwnedClientSecret,
    sid: OwnedSessionId,
}

/// Handles `SessionCmd::RequestPasswordReset`: sends the link to `email`. A new link replaces the
/// earlier one, once the new request succeeds: a failed request keeps the earlier link. The request
/// needs no session, so it goes through a throwaway client.
pub(super) async fn request_link(
    request: RequestId,
    homeserver_url: String,
    email: String,
    ctx: &CoreCtx,
    slot: &mut Option<Pending>,
) {
    let client = match register::throwaway_client(&homeserver_url, ctx).await {
        Ok(client) => client,
        Err(err) => return register::fail(request, &err, ctx),
    };
    let client_secret = ClientSecret::new();
    let sent = client
        .send(request_password_change_token_via_email::v3::Request::new(
            client_secret.clone(),
            email,
            uint!(1),
        ))
        .await;
    match sent {
        Ok(response) => {
            *slot = Some(Pending {
                client,
                client_secret,
                sid: response.sid,
            });
            ctx.emit(Event::Session(SessionEvt::PasswordResetEmailSent {
                request,
            }));
        }
        Err(err) => {
            let err = matrix_sdk::Error::from(err);
            match err.client_api_error_kind() {
                Some(MatrixErrorKind::ThreepidNotFound) => {
                    ctx.emit(Event::Session(SessionEvt::PasswordResetRefused {
                        request,
                        reason: RegisterRefusal::EmailNotFound,
                    }));
                }
                _ => register::fail(request, &SessionError::Sdk(err), ctx),
            }
        }
    }
}

/// Handles `SessionCmd::ResetPassword`: sets the password with the validated link. Success ends the
/// reset. A refused attempt keeps the link, so the user can try another password.
pub(super) async fn set_password(
    request: RequestId,
    new_password: Password,
    logout_devices: bool,
    ctx: &CoreCtx,
    slot: &mut Option<Pending>,
) {
    let Some(pending) = slot.take() else {
        return register::fail(request, &SessionError::NoReset, ctx);
    };
    let auth = match register::email_auth(None, &pending.sid, &pending.client_secret) {
        Ok(auth) => auth,
        Err(err) => {
            *slot = Some(pending);
            return register::fail(request, &err, ctx);
        }
    };
    let mut change = change_password::v3::Request::new(new_password.0);
    change.logout_devices = logout_devices;
    change.auth = Some(auth);
    let sent = pending.client.send(change).await;
    match sent {
        Ok(_) => ctx.emit(Event::Session(SessionEvt::PasswordResetDone { request })),
        Err(err) => {
            let err = matrix_sdk::Error::from(err);
            match reset_refusal(&err) {
                Some(reason) => {
                    ctx.emit(Event::Session(SessionEvt::PasswordResetRefused {
                        request,
                        reason,
                    }));
                }
                None => register::fail(request, &SessionError::Sdk(err), ctx),
            }
            *slot = Some(pending);
        }
    }
}

/// The refusal a failed password change means, if it is one. Any UIA answer means the link was not
/// accepted: the email validation is not confirmed.
fn reset_refusal(err: &matrix_sdk::Error) -> Option<RegisterRefusal> {
    if err.as_uiaa_response().is_some() {
        return Some(RegisterRefusal::NotConfirmed);
    }
    Some(match err.client_api_error_kind()? {
        MatrixErrorKind::ThreepidAuthFailed => RegisterRefusal::NotConfirmed,
        MatrixErrorKind::WeakPassword => RegisterRefusal::WeakPassword,
        MatrixErrorKind::ThreepidNotFound => RegisterRefusal::EmailNotFound,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, ResponseTemplate};

    use crate::api::SessionCmd;
    use crate::ctx::AreaHandler;
    use crate::session::SessionHandler;
    use crate::session::account::tests::{TIMEOUT, ctx_in};
    use crate::test_util::await_event;

    use super::*;

    const TOKEN_PATH: &str = "/_matrix/client/v3/account/password/email/requestToken";
    const CHANGE_PATH: &str = "/_matrix/client/v3/account/password";
    const EMAIL: &str = "joe@example.org";

    /// A mock homeserver that answers the version check, which the SDK makes before a call.
    async fn homeserver() -> MatrixMockServer {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server
    }

    /// Runs `cmd` on `handler` and returns the event that answers it.
    async fn run(
        handler: &SessionHandler,
        ctx: &crate::ctx::CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: SessionCmd,
    ) -> Option<Event> {
        handler.handle(cmd, ctx).await;
        await_event(rx, TIMEOUT, |_| true).await
    }

    fn request_cmd(server: &MatrixMockServer, request: RequestId) -> SessionCmd {
        SessionCmd::RequestPasswordReset {
            request,
            homeserver_url: server.server().uri(),
            email: EMAIL.to_owned(),
        }
    }

    fn set_cmd(request: RequestId, password: &str) -> SessionCmd {
        SessionCmd::ResetPassword {
            request,
            new_password: Password(password.to_owned()),
            logout_devices: true,
        }
    }

    /// Mocks the token request: the address is known and the link gets the session `sid`.
    async fn mount_token(server: &MatrixMockServer, answer: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(answer)
            .mount(server.server())
            .await;
    }

    /// The client secret the token request sent. The change of password must prove the same one.
    async fn sent_client_secret(server: &MatrixMockServer) -> String {
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let token = requests
            .iter()
            .find(|req| req.url.path() == TOKEN_PATH)
            .expect("the token request was sent");
        let body: Value = serde_json::from_slice(&token.body).expect("a JSON body");
        body["client_secret"]
            .as_str()
            .expect("a client secret")
            .to_owned()
    }

    #[tokio::test]
    async fn reset_request_sends_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let server = homeserver().await;
        mount_token(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({ "sid": "42" })),
        )
        .await;
        let request = RequestId::next();

        let got = run(
            &SessionHandler::default(),
            &ctx,
            &mut rx,
            request_cmd(&server, request),
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::PasswordResetEmailSent {
                request
            }))
        );
    }

    #[tokio::test]
    async fn reset_request_for_an_unknown_email_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let server = homeserver().await;
        mount_token(
            &server,
            ResponseTemplate::new(400).set_body_json(json!({
                "errcode": "M_THREEPID_NOT_FOUND",
                "error": "Email not found"
            })),
        )
        .await;
        let request = RequestId::next();

        let got = run(
            &SessionHandler::default(),
            &ctx,
            &mut rx,
            request_cmd(&server, request),
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::PasswordResetRefused {
                request,
                reason: RegisterRefusal::EmailNotFound,
            }))
        );
    }

    #[tokio::test]
    async fn reset_set_without_a_link_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let request = RequestId::next();

        let got = run(
            &SessionHandler::default(),
            &ctx,
            &mut rx,
            set_cmd(request, "new-secret"),
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: crate::api::Area::Session,
                request: Some(request),
                kind: crate::api::ErrorKind::Other("no password reset in progress".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn reset_set_before_the_link_is_validated_is_not_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let server = homeserver().await;
        mount_token(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({ "sid": "42" })),
        )
        .await;
        Mock::given(method("POST"))
            .and(path(CHANGE_PATH))
            .respond_with(ResponseTemplate::new(401).set_body_json(json!({
                "flows": [{ "stages": ["m.login.email.identity"] }],
                "session": "uia2"
            })))
            .mount(server.server())
            .await;
        let handler = SessionHandler::default();
        let request = RequestId::next();
        run(&handler, &ctx, &mut rx, request_cmd(&server, request)).await;

        let got = run(&handler, &ctx, &mut rx, set_cmd(request, "new-secret")).await;

        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::PasswordResetRefused {
                request,
                reason: RegisterRefusal::NotConfirmed,
            }))
        );
    }

    #[tokio::test]
    async fn reset_set_with_the_validated_link_changes_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let server = homeserver().await;
        mount_token(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({ "sid": "42" })),
        )
        .await;
        let handler = SessionHandler::default();
        let request = RequestId::next();
        run(&handler, &ctx, &mut rx, request_cmd(&server, request)).await;
        let secret = sent_client_secret(&server).await;
        Mock::given(method("POST"))
            .and(path(CHANGE_PATH))
            .and(body_partial_json(json!({
                "new_password": "new-secret",
                "auth": {
                    "type": "m.login.email.identity",
                    "threepid_creds": { "sid": "42", "client_secret": secret }
                }
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;

        let got = run(&handler, &ctx, &mut rx, set_cmd(request, "new-secret")).await;
        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::PasswordResetDone { request }))
        );
        // The reset is over: a second set has no link left.
        let again = run(&handler, &ctx, &mut rx, set_cmd(request, "other")).await;
        assert!(
            matches!(again, Some(Event::Error { .. })),
            "the link must be cleared: {again:?}"
        );
        assert!(ctx.client().is_none(), "a reset must not log in");
    }

    #[tokio::test]
    async fn reset_failed_new_request_keeps_the_earlier_link() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let server = homeserver().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "sid": "42" })))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        mount_token(
            &server,
            ResponseTemplate::new(400).set_body_json(json!({
                "errcode": "M_THREEPID_NOT_FOUND",
                "error": "Email not found"
            })),
        )
        .await;
        Mock::given(method("POST"))
            .and(path(CHANGE_PATH))
            .and(body_partial_json(
                json!({ "auth": { "threepid_creds": { "sid": "42" } } }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let handler = SessionHandler::default();
        let request = RequestId::next();
        run(&handler, &ctx, &mut rx, request_cmd(&server, request)).await;
        let refused = run(&handler, &ctx, &mut rx, request_cmd(&server, request)).await;
        assert!(
            matches!(
                refused,
                Some(Event::Session(SessionEvt::PasswordResetRefused { .. }))
            ),
            "{refused:?}"
        );

        let got = run(&handler, &ctx, &mut rx, set_cmd(request, "new-secret")).await;

        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::PasswordResetDone { request }))
        );
    }

    #[tokio::test]
    async fn reset_weak_password_is_refused_and_the_link_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let server = homeserver().await;
        mount_token(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({ "sid": "42" })),
        )
        .await;
        Mock::given(method("POST"))
            .and(path(CHANGE_PATH))
            .and(body_partial_json(json!({ "new_password": "1" })))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({
                "errcode": "M_WEAK_PASSWORD",
                "error": "too weak"
            })))
            .mount(server.server())
            .await;
        let handler = SessionHandler::default();
        let request = RequestId::next();
        run(&handler, &ctx, &mut rx, request_cmd(&server, request)).await;

        let got = run(&handler, &ctx, &mut rx, set_cmd(request, "1")).await;

        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::PasswordResetRefused {
                request,
                reason: RegisterRefusal::WeakPassword,
            }))
        );
    }
}
