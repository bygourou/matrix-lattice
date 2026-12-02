//! Password registration. The homeserver creates the account once its user-interactive auth (UIA)
//! stages are answered one by one. The first call without auth tells which stage comes first. The
//! pending registration is kept by the handler (see `mod.rs`) between two commands.

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::account::{register, request_registration_token_via_email};
use matrix_sdk::ruma::api::client::uiaa::{
    AuthData, AuthType, Dummy, LoginTermsParams, RegistrationToken, Terms, ThirdpartyIdCredentials,
    UiaaInfo,
};
use matrix_sdk::ruma::api::error::ErrorKind as MatrixErrorKind;
use matrix_sdk::ruma::{ClientSecret, OwnedClientSecret, OwnedSessionId, UInt};
use url::Url;

use crate::api::session::{Password, RegisterAuth, RegisterRefusal, RegisterStage, TermsPolicy};
use crate::api::{Area, ErrorKind, Event, RequestId, SessionEvt};
use crate::ctx::CoreCtx;

use super::SessionError;
use super::SessionLock;
use super::login;
use super::store;

/// How many server answers one command may follow. Each answer completes a stage, so this only
/// stops a server that keeps asking for the same stage.
const MAX_STEPS: usize = 16;

/// A registration in progress: the stage the server asked for last, and what was answered so far.
#[derive(Debug)]
pub(super) struct Pending {
    /// A throwaway client. The registration logs in on it, then the account is installed.
    client: Client,
    username: String,
    password: Password,
    /// The UIA session of the server, sent back with every answer.
    session: Option<String>,
    /// The stage the server asked for last. `None` before its first answer.
    stage: Option<AuthType>,
    /// The email validation of the email stage, once its link was sent.
    email: Option<EmailAttempt>,
}

/// The email validation of the email stage: the address, and the credentials the server checks.
#[derive(Debug)]
struct EmailAttempt {
    client_secret: OwnedClientSecret,
    sid: OwnedSessionId,
    email: String,
    send_attempt: u32,
}

/// Handles `SessionCmd::Register`: starts the registration, or restarts it. Answers the first stage,
/// the account, or a refusal. The caller holds the session lock and the registration slot.
pub(super) async fn start(
    request: RequestId,
    homeserver_url: String,
    username: String,
    password: Password,
    ctx: &CoreCtx,
    lock: &SessionLock,
    slot: &mut Option<Pending>,
) {
    *slot = None;
    match new_pending(&homeserver_url, username, password, ctx).await {
        Ok(pending) => drive(request, pending, None, ctx, lock, slot).await,
        Err(err) => fail(request, &err, ctx),
    }
}

/// Handles `SessionCmd::RegisterContinue`: answers the stage the server asked for last.
pub(super) async fn continue_(
    request: RequestId,
    answer: RegisterAuth,
    ctx: &CoreCtx,
    lock: &SessionLock,
    slot: &mut Option<Pending>,
) {
    let Some(pending) = slot.take() else {
        return fail(request, &SessionError::NoRegistration, ctx);
    };
    let auth = match (pending.stage.as_ref(), answer) {
        (Some(AuthType::EmailIdentity), RegisterAuth::Email { email }) => {
            return send_email(request, pending, email, ctx, slot).await;
        }
        (Some(AuthType::Terms), RegisterAuth::AcceptTerms) => {
            Ok(terms_auth(pending.session.as_deref()))
        }
        (Some(AuthType::RegistrationToken), RegisterAuth::Token { token }) => {
            Ok(token_auth(pending.session.as_deref(), token))
        }
        // The acknowledgement names the session, so without one there is nothing to acknowledge.
        (Some(AuthType::ReCaptcha), RegisterAuth::CaptchaDone) => pending
            .session
            .clone()
            .map(AuthData::fallback_acknowledgement)
            .ok_or(SessionError::StageMismatch),
        (Some(AuthType::EmailIdentity), RegisterAuth::EmailConfirmed) => {
            match pending.email.as_ref() {
                Some(attempt) => email_auth(
                    pending.session.as_deref(),
                    &attempt.sid,
                    &attempt.client_secret,
                ),
                None => Err(SessionError::StageMismatch),
            }
        }
        _ => Err(SessionError::StageMismatch),
    };
    match auth {
        Ok(auth) => drive(request, pending, Some(auth), ctx, lock, slot).await,
        // A wrong answer keeps the stage: the user can answer it again.
        Err(err) => {
            *slot = Some(pending);
            fail(request, &err, ctx);
        }
    }
}

/// The client the unauthenticated calls of sign-up and password reset go through. It keeps no
/// store and holds no session until a registration logs in on it.
pub(super) async fn throwaway_client(
    homeserver_url: &str,
    ctx: &CoreCtx,
) -> Result<Client, SessionError> {
    Ok(store::login_client_builder(
        login::exclude_insecure_devices(ctx).await,
        ctx.config().proxy.as_deref(),
    )
    .homeserver_url(homeserver_url)
    .build()
    .await?)
}

/// The pending registration of a new start: the throwaway client, and no stage yet.
async fn new_pending(
    homeserver_url: &str,
    username: String,
    password: Password,
    ctx: &CoreCtx,
) -> Result<Pending, SessionError> {
    if ctx.client().is_some() {
        return Err(SessionError::AlreadyLoggedIn);
    }
    // Before any store is opened: finish the erases a previous logout could not do.
    store::erase_pending(&ctx.config().data_dir).await;
    let client = throwaway_client(homeserver_url, ctx).await?;
    Ok(Pending {
        client,
        username,
        password,
        session: None,
        stage: None,
        email: None,
    })
}

/// Sends the registration with `auth` (none on the first call) and answers what the server asks:
/// the next stage, the created account, or a refusal. A dummy stage needs no user: it is answered
/// at once. A refused answer or an error keeps the pending registration. A refused start drops it.
async fn drive(
    request: RequestId,
    mut pending: Pending,
    mut auth: Option<AuthData>,
    ctx: &CoreCtx,
    lock: &SessionLock,
    slot: &mut Option<Pending>,
) {
    for _ in 0..MAX_STEPS {
        let answering = auth.is_some();
        let sent = register_request(&pending, auth.take());
        let info = match pending.client.matrix_auth().register(sent).await {
            Ok(_) => return created(request, &pending.client, ctx, lock).await,
            Err(err) => match err.as_uiaa_response().cloned() {
                Some(info) => info,
                None => return refused_or_failed(request, pending, answering, err, ctx, slot),
            },
        };
        pending.session = info.session.clone();
        if answering && info.auth_error.is_some() {
            // The server refused the answer: the same stage is asked again.
            let reason = match (&pending.stage, &pending.email) {
                (Some(AuthType::EmailIdentity), Some(_)) => RegisterRefusal::NotConfirmed,
                _ => RegisterRefusal::Other,
            };
            ctx.emit(Event::Session(SessionEvt::RegisterRefused {
                request,
                reason,
            }));
            // A dummy stage is never shown to the user: its refusal ends the registration.
            if pending.stage != Some(AuthType::Dummy) {
                *slot = Some(pending);
            }
            return;
        }
        let Some(stage) = next_stage(&info) else {
            // Nothing this client can answer: the registration is over.
            let stage = RegisterStage::Unsupported;
            ctx.emit(Event::Session(SessionEvt::RegisterStage { request, stage }));
            return;
        };
        if stage == AuthType::Dummy {
            auth = Some(dummy_auth(pending.session.as_deref()));
            pending.stage = Some(stage);
            continue;
        }
        let event = stage_event(&stage, &info, &pending);
        if matches!(event, RegisterStage::Unsupported) {
            // A stage this client cannot show ends the registration, as above.
            ctx.emit(Event::Session(SessionEvt::RegisterStage {
                request,
                stage: event,
            }));
            return;
        }
        pending.stage = Some(stage);
        ctx.emit(Event::Session(SessionEvt::RegisterStage {
            request,
            stage: event,
        }));
        *slot = Some(pending);
        return;
    }
    ctx.error(
        Area::Session,
        Some(request),
        ErrorKind::Other("the server asks for too many registration stages".to_owned()),
    );
}

/// The account is created on the throwaway client: install it as the session.
async fn created(request: RequestId, client: &Client, ctx: &CoreCtx, lock: &SessionLock) {
    match login::install_login(ctx, client, lock).await {
        Ok(account) => ctx.emit(Event::Session(SessionEvt::LoggedIn { request, account })),
        Err(err) => fail(request, &err, ctx),
    }
}

/// A failed register call that is no UIA answer: a refusal the user can see, or an error.
fn refused_or_failed(
    request: RequestId,
    pending: Pending,
    answering: bool,
    err: matrix_sdk::Error,
    ctx: &CoreCtx,
    slot: &mut Option<Pending>,
) {
    let refusal = refusal_of(&err, answering);
    // A refused start, a refused dummy stage, and a refusal that ends the registration leave none.
    let keeps = answering
        && pending.stage != Some(AuthType::Dummy)
        && !refusal.as_ref().is_some_and(ends_registration);
    match refusal {
        Some(reason) => ctx.emit(Event::Session(SessionEvt::RegisterRefused {
            request,
            reason,
        })),
        None => fail(request, &SessionError::Sdk(err), ctx),
    }
    if keeps {
        *slot = Some(pending);
    }
}

/// Whether a refusal ends the registration: the user must start a new one with other values.
fn ends_registration(reason: &RegisterRefusal) -> bool {
    matches!(
        reason,
        RegisterRefusal::UserInUse
            | RegisterRefusal::InvalidUsername
            | RegisterRefusal::Exclusive
            | RegisterRefusal::WeakPassword
    )
}

/// Sends the verification link of the email stage, or sends it again. A new address gets a new
/// validation; the same address keeps its client secret and counts one more send. The request
/// needs no session, so it goes through the throwaway client. Answers `RegisterStage::EmailSent`.
async fn send_email(
    request: RequestId,
    mut pending: Pending,
    email: String,
    ctx: &CoreCtx,
    slot: &mut Option<Pending>,
) {
    let (secret, send_attempt) = match pending.email.as_ref() {
        Some(prev) if prev.email == email => (
            prev.client_secret.clone(),
            prev.send_attempt.saturating_add(1),
        ),
        _ => (ClientSecret::new(), 1),
    };
    let sent = pending
        .client
        .send(request_registration_token_via_email::v3::Request::new(
            secret.clone(),
            email.clone(),
            UInt::from(send_attempt),
        ))
        .await;
    match sent {
        Ok(response) => {
            pending.email = Some(EmailAttempt {
                client_secret: secret,
                sid: response.sid,
                email: email.clone(),
                send_attempt,
            });
            pending.stage = Some(AuthType::EmailIdentity);
            let stage = RegisterStage::EmailSent { email };
            ctx.emit(Event::Session(SessionEvt::RegisterStage { request, stage }));
        }
        Err(err) => {
            // The earlier link, if any, stays valid: the pending registration is kept as it was.
            let err = matrix_sdk::Error::from(err);
            match refusal_of(&err, true) {
                Some(reason) => {
                    if ends_registration(&reason) {
                        ctx.emit(Event::Session(SessionEvt::RegisterRefused {
                            request,
                            reason,
                        }));
                        return;
                    }
                    ctx.emit(Event::Session(SessionEvt::RegisterRefused {
                        request,
                        reason,
                    }));
                }
                None => fail(request, &SessionError::Sdk(err), ctx),
            }
        }
    }
    *slot = Some(pending);
}

/// The first stage of the first flow this client can complete, if any flow is left.
fn next_stage(info: &UiaaInfo) -> Option<AuthType> {
    info.flows.iter().find_map(|flow| {
        let remaining: Vec<&AuthType> = flow
            .stages
            .iter()
            .filter(|stage| !info.completed.contains(stage))
            .collect();
        match remaining.first() {
            Some(first) if remaining.iter().all(|stage| supported(stage)) => Some((*first).clone()),
            _ => None,
        }
    })
}

/// The stages this client answers: the ones with no user input, and the ones the contract shows.
fn supported(stage: &AuthType) -> bool {
    matches!(
        stage,
        AuthType::Dummy
            | AuthType::Terms
            | AuthType::EmailIdentity
            | AuthType::RegistrationToken
            | AuthType::ReCaptcha
    )
}

/// What the stage asks the user, as the contract shows it.
fn stage_event(stage: &AuthType, info: &UiaaInfo, pending: &Pending) -> RegisterStage {
    match stage {
        AuthType::Terms => RegisterStage::Terms {
            policies: terms_policies(info),
        },
        AuthType::EmailIdentity => match &pending.email {
            Some(attempt) => RegisterStage::EmailSent {
                email: attempt.email.clone(),
            },
            None => RegisterStage::Email,
        },
        AuthType::RegistrationToken => RegisterStage::Token,
        AuthType::ReCaptcha => {
            match captcha_url(&pending.client.homeserver(), pending.session.as_deref()) {
                Some(fallback_url) => RegisterStage::Captcha { fallback_url },
                None => RegisterStage::Unsupported,
            }
        }
        _ => RegisterStage::Unsupported,
    }
}

/// The policies of the terms stage. Each one shows its English text when there is one.
fn terms_policies(info: &UiaaInfo) -> Vec<TermsPolicy> {
    let Some(params) = info.params.as_ref() else {
        return Vec::new();
    };
    let Ok(params) = serde_json::from_str::<serde_json::Value>(params.get()) else {
        return Vec::new();
    };
    let Some(terms) = params.get("m.login.terms") else {
        return Vec::new();
    };
    let Ok(terms) = serde_json::from_value::<LoginTermsParams>(terms.clone()) else {
        return Vec::new();
    };
    terms
        .policies
        .values()
        .filter_map(|policy| {
            let (_, text) = policy
                .translations
                .iter()
                .find(|(lang, _)| lang.starts_with("en"))
                .or_else(|| policy.translations.iter().next())?;
            Some(TermsPolicy {
                name: text.name.clone(),
                url: text.url.clone(),
            })
        })
        .collect()
}

/// The page that solves the captcha of this registration, served by the homeserver.
fn captcha_url(homeserver: &Url, session: Option<&str>) -> Option<String> {
    let mut url = homeserver
        .join("_matrix/client/v3/auth/m.login.recaptcha/fallback/web")
        .ok()?;
    if let Some(session) = session {
        url.query_pairs_mut().append_pair("session", session);
    }
    Some(url.to_string())
}

/// The register call of one step: the account's name and password, and the answer of the stage.
fn register_request(pending: &Pending, auth: Option<AuthData>) -> register::v3::Request {
    let mut request = register::v3::Request::new();
    request.username = Some(pending.username.clone());
    request.password = Some(pending.password.0.clone());
    request.initial_device_display_name = Some(brand::APP_NAME.to_owned());
    request.refresh_token = true;
    request.auth = auth;
    request
}

/// The refusal a failed register call means, if it is one. `answering` tells whether the call
/// answered a stage: a `M_FORBIDDEN` on the start means sign-up is closed, on a stage a wrong answer.
fn refusal_of(err: &matrix_sdk::Error, answering: bool) -> Option<RegisterRefusal> {
    Some(match err.client_api_error_kind()? {
        MatrixErrorKind::UserInUse => RegisterRefusal::UserInUse,
        MatrixErrorKind::InvalidUsername => RegisterRefusal::InvalidUsername,
        MatrixErrorKind::Exclusive => RegisterRefusal::Exclusive,
        MatrixErrorKind::WeakPassword => RegisterRefusal::WeakPassword,
        MatrixErrorKind::ThreepidInUse => RegisterRefusal::EmailInUse,
        MatrixErrorKind::ThreepidAuthFailed => RegisterRefusal::NotConfirmed,
        MatrixErrorKind::Forbidden if answering => RegisterRefusal::Other,
        MatrixErrorKind::Forbidden => RegisterRefusal::Disabled,
        _ => return None,
    })
}

/// The answer of a dummy stage: nothing to prove, only the session.
fn dummy_auth(session: Option<&str>) -> AuthData {
    let mut dummy = Dummy::new();
    dummy.session = session.map(str::to_owned);
    AuthData::Dummy(dummy)
}

/// The answer of a terms stage.
fn terms_auth(session: Option<&str>) -> AuthData {
    let mut terms = Terms::new();
    terms.session = session.map(str::to_owned);
    AuthData::Terms(terms)
}

/// The answer of a registration token stage.
fn token_auth(session: Option<&str>, token: String) -> AuthData {
    let mut auth = RegistrationToken::new(token);
    auth.session = session.map(str::to_owned);
    AuthData::RegistrationToken(auth)
}

/// The email validation as UIA credentials: the email stage, or the password reset.
pub(super) fn email_auth(
    session: Option<&str>,
    sid: &OwnedSessionId,
    secret: &OwnedClientSecret,
) -> Result<AuthData, SessionError> {
    let creds = ThirdpartyIdCredentials::new(sid.clone(), secret.clone());
    let mut data = serde_json::Map::new();
    data.insert("threepid_creds".to_owned(), serde_json::to_value(creds)?);
    Ok(AuthData::new(
        "m.login.email.identity",
        session.map(str::to_owned),
        data,
    )?)
}

/// Reports a failed command with its category.
pub(super) fn fail(request: RequestId, err: &SessionError, ctx: &CoreCtx) {
    tracing::warn!(error = %err, "registration failed");
    ctx.error(Area::Session, Some(request), err.kind());
}

#[cfg(test)]
mod tests;
