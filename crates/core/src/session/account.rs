//! Account commands: our own profile, third-party IDs, password and deactivation. Each command
//! answers once, with its event or with an error of the session area. The commands that change
//! the account prove the password with the homeserver's user-interactive auth (UIA).

use std::future::Future;

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::uiaa::{AuthData, AuthType, Password as UiaaPassword};
use matrix_sdk::ruma::api::error::ErrorKind as MatrixErrorKind;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::thirdparty::{Medium, ThirdPartyIdentifier};
use matrix_sdk::ruma::{ClientSecret, OwnedUserId, SessionId, UserId, uint};
use matrix_sdk::sync::{RoomUpdates, State, Timeline};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};

use crate::api::session::{AvatarImage, EmailValidation, Password, Threepid, ThreepidMedium};
use crate::api::{Area, Event, MxcUri, RequestId, SessionEvt};
use crate::ctx::CoreCtx;

use super::SessionError;
use super::login;
use super::store;

/// Key of the task that watches our own profile changes, in the core's task registry.
const PROFILE_WATCH_TASK: &str = "session.profile_watch";

/// Starts the watcher of our own profile changes: sync delivers another client's change as an
/// own `m.room.member` event; the global profile is read again and emitted as `OwnProfile`.
pub(super) fn watch_own_profile(ctx: &CoreCtx) {
    let task = tokio::spawn(run_profile_watch(ctx.clone()));
    ctx.replace_task(PROFILE_WATCH_TASK, task.abort_handle());
}

/// Follows the client, re-reading our own profile on each sync that carries our member event.
async fn run_profile_watch(ctx: CoreCtx) {
    let mut changes = ctx.client_changes();
    loop {
        let client = loop {
            let current = changes.borrow_and_update().clone();
            if let Some(client) = current {
                break client;
            }
            if changes.changed().await.is_err() {
                return;
            }
        };
        let updates = client.subscribe_to_all_room_updates();
        let followed = changes.clone();
        follow_client_profile(ctx.clone(), client, updates, followed).await;
    }
}

/// Follows one client's room updates until the client changes. A sync that carries our own member
/// event with a display name or avatar reads our global profile again and emits it when it
/// changed. Public for the tests of this module.
pub(super) async fn follow_client_profile(
    ctx: CoreCtx,
    client: Client,
    mut updates: broadcast::Receiver<RoomUpdates>,
    mut changes: watch::Receiver<Option<Client>>,
) {
    let own = client.user_id().map(ToString::to_string);
    let mut last: Option<(Option<String>, Option<MxcUri>)> = None;
    loop {
        let changed = tokio::select! {
            update = updates.recv() => match update {
                Ok(room_updates) => {
                    own_member_profile_changed(&room_updates, own.as_deref())
                }
                // A lagged receiver may have missed the member event: re-read the profile.
                Err(RecvError::Lagged(_)) => true,
                Err(RecvError::Closed) => return,
            },
            _ = changes.changed() => return,
        };
        if !changed {
            continue;
        }
        let request = RequestId::next();
        match profile_event(request, &client).await {
            Ok(SessionEvt::OwnProfile {
                display_name,
                avatar,
                ..
            }) => {
                let current = (display_name, avatar);
                if last.as_ref() == Some(&current) {
                    continue;
                }
                last = Some(current.clone());
                ctx.emit(Event::Session(SessionEvt::OwnProfile {
                    request,
                    display_name: current.0,
                    avatar: current.1,
                }));
            }
            Ok(_) => {}
            Err(err) => tracing::debug!(error = %err, "own profile refresh failed"),
        }
    }
}

/// Whether a sync response carries one of our own member events with a display name or avatar.
fn own_member_profile_changed(updates: &RoomUpdates, own: Option<&str>) -> bool {
    let Some(own) = own else {
        return false;
    };
    let changed = |state: &State, timeline: &Timeline| {
        state_has_own_member(state, own) || timeline_has_own_member(timeline, own)
    };
    updates
        .joined
        .values()
        .any(|update| changed(&update.state, &update.timeline))
        || updates
            .left
            .values()
            .any(|update| changed(&update.state, &update.timeline))
}

/// Whether a room state carries our own member profile event.
fn state_has_own_member(state: &State, own: &str) -> bool {
    let events = match state {
        State::Before(events) | State::After(events) => events,
    };
    any_own_member_profile_event(events.iter(), own)
}

/// Whether a room timeline carries our own member profile event.
fn timeline_has_own_member(timeline: &Timeline, own: &str) -> bool {
    any_own_member_profile_event(timeline.events.iter().map(|event| event.raw()), own)
}

/// Whether any of `events` is our own member event with a display name or avatar.
fn any_own_member_profile_event<'a, T: 'a>(
    events: impl Iterator<Item = &'a Raw<T>>,
    own: &str,
) -> bool {
    events
        .into_iter()
        .any(|event| is_own_member_profile_event(event, own))
}

/// Whether `event` is our own member event with a display name or avatar.
fn is_own_member_profile_event<T>(event: &Raw<T>, own: &str) -> bool {
    if event.get_field::<String>("type").ok().flatten().as_deref() != Some("m.room.member") {
        return false;
    }
    if event
        .get_field::<String>("state_key")
        .ok()
        .flatten()
        .as_deref()
        != Some(own)
    {
        return false;
    }
    match event.get_field::<serde_json::Value>("content") {
        Ok(Some(content)) => {
            content.get("displayname").is_some() || content.get("avatar_url").is_some()
        }
        _ => false,
    }
}

/// Handles `SessionCmd::GetOwnProfile`: answers `OwnProfile`.
pub(super) async fn get_own_profile(request: RequestId, ctx: &CoreCtx) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        profile_event(request, &client).await
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::SetDisplayName`: answers `OwnProfile`, read again after the write. The name
/// is trimmed; a blank name removes the display name.
pub(super) async fn set_display_name(request: RequestId, name: String, ctx: &CoreCtx) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let name = name.trim();
        client
            .account()
            .set_display_name((!name.is_empty()).then_some(name))
            .await?;
        profile_event(request, &client).await
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::SetOwnAvatar`: uploads the picture, or removes the avatar with `None`.
/// Answers `OwnProfile`, read again after the write.
pub(super) async fn set_own_avatar(request: RequestId, image: Option<AvatarImage>, ctx: &CoreCtx) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let account = client.account();
        match image {
            Some(image) => {
                let mime = image
                    .mime
                    .parse()
                    .map_err(|_| SessionError::InvalidMime(image.mime.clone()))?;
                // The upload also points the profile at the new picture.
                account.upload_avatar(&mime, image.data).await?;
            }
            None => account.set_avatar_url(None).await?,
        }
        profile_event(request, &client).await
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::GetThreepids`: answers `Threepids`.
pub(super) async fn get_threepids(request: RequestId, ctx: &CoreCtx) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let response = client.account().get_3pids().await?;
        let threepids = response.threepids.into_iter().filter_map(to_vm).collect();
        Ok(SessionEvt::Threepids { request, threepids })
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::AddEmail`: asks the server to send the validation link. Answers
/// `EmailValidationSent`, with what `ConfirmEmail` needs.
pub(super) async fn add_email(request: RequestId, email: String, ctx: &CoreCtx) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let secret = ClientSecret::new();
        let sent = client
            .account()
            .request_3pid_email_token(&secret, &email, uint!(1))
            .await?;
        Ok(SessionEvt::EmailValidationSent {
            request,
            validation: EmailValidation {
                email,
                client_secret: secret.to_string(),
                sid: sent.sid.to_string(),
            },
        })
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::ConfirmEmail`: adds the email once its link was clicked. Answers
/// `AccountDone`.
pub(super) async fn confirm_email(
    request: RequestId,
    validation: EmailValidation,
    password: Password,
    ctx: &CoreCtx,
) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let user = user_id(&client)?;
        let secret = ClientSecret::parse(&validation.client_secret)
            .map_err(|err| SessionError::InvalidValidation(err.to_string()))?;
        let sid = SessionId::parse(&validation.sid)
            .map_err(|err| SessionError::InvalidValidation(err.to_string()))?;
        let account = client.account();
        with_password(
            &user,
            &password.0,
            |auth| account.add_3pid(&secret, &sid, auth),
            validation_failure,
        )
        .await?;
        Ok(SessionEvt::AccountDone { request })
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::RemoveThreepid`: answers `AccountDone`.
pub(super) async fn remove_threepid(request: RequestId, threepid: Threepid, ctx: &CoreCtx) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let medium = medium_of(&threepid.medium);
        client
            .account()
            .delete_3pid(&threepid.address, medium, None)
            .await?;
        Ok(SessionEvt::AccountDone { request })
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::ChangePassword`: answers `AccountDone`. A refused current password is
/// `WrongPassword`.
pub(super) async fn change_password(
    request: RequestId,
    current: Password,
    new: Password,
    ctx: &CoreCtx,
) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let user = user_id(&client)?;
        let account = client.account();
        with_password(
            &user,
            &current.0,
            |auth| account.change_password(&new.0, auth),
            password_failure,
        )
        .await?;
        Ok(SessionEvt::AccountDone { request })
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::DeactivateAccount`. On success the account is gone on the server, so the
/// local session is erased like a logout, without a server logout. Answers `LoggedOut`. A refused
/// password leaves the session as it was. Runs under the session lock (see `mod.rs`).
pub(super) async fn deactivate(request: RequestId, password: Password, erase: bool, ctx: &CoreCtx) {
    let client = match running_client(ctx) {
        Ok(client) => client,
        Err(err) => return fail(request, &err, ctx),
    };
    if let Err(err) = deactivate_on(&client, &password, erase).await {
        return fail(request, &err, ctx);
    }
    // The server ended the device with the account, so there is no token left to revoke.
    login::detach(ctx);
    login::erase_client(client, ctx, store::ERASE_BACKOFF).await;
    ctx.emit(Event::Session(SessionEvt::LoggedOut {
        request: Some(request),
    }));
}

/// Deactivates the account of `client` with the password. The SDK handle is dropped on return, so
/// the caller can drop the client afterwards.
async fn deactivate_on(
    client: &Client,
    password: &Password,
    erase: bool,
) -> Result<(), SessionError> {
    let user = user_id(client)?;
    let account = client.account();
    with_password(
        &user,
        &password.0,
        |auth| account.deactivate(None, auth, erase),
        password_failure,
    )
    .await?;
    Ok(())
}

/// The client of the running session.
pub(super) fn running_client(ctx: &CoreCtx) -> Result<Client, SessionError> {
    ctx.client().ok_or(SessionError::NoClient)
}

/// The user ID of a logged-in client.
pub(super) fn user_id(client: &Client) -> Result<OwnedUserId, SessionError> {
    client
        .user_id()
        .map(ToOwned::to_owned)
        .ok_or(SessionError::NoClient)
}

/// Reads our display name and avatar, answered as `OwnProfile`.
async fn profile_event(request: RequestId, client: &Client) -> Result<SessionEvt, SessionError> {
    let account = client.account();
    let display_name = account.get_display_name().await?;
    let avatar = account
        .get_avatar_url()
        .await?
        .map(|url| MxcUri::from(url.as_str()));
    Ok(SessionEvt::OwnProfile {
        request,
        display_name,
        avatar,
    })
}

/// Emits the answer of an account command, or its error.
pub(super) fn answer(request: RequestId, result: Result<SessionEvt, SessionError>, ctx: &CoreCtx) {
    match result {
        Ok(evt) => ctx.emit(Event::Session(evt)),
        Err(err) => fail(request, &err, ctx),
    }
}

/// Reports a failed account command with its category.
fn fail(request: RequestId, err: &SessionError, ctx: &CoreCtx) {
    tracing::warn!(error = %err, "account command failed");
    ctx.error(Area::Session, Some(request), err.kind());
}

/// Runs a call that needs the password. The server first answers `call(None)` with its UIA flows
/// and session; the password is sent only if the server offers a password flow, and the call is
/// then repeated with the password and that session. A call the server accepts without a password
/// returns at once. Errors of the first call are mapped as any SDK error; only the refusal of the
/// retry, which carries the password, goes through `refused`.
pub(super) async fn with_password<T, F, Fut>(
    user: &UserId,
    password: &str,
    call: F,
    refused: fn(matrix_sdk::Error) -> SessionError,
) -> Result<T, SessionError>
where
    F: Fn(Option<AuthData>) -> Fut,
    Fut: Future<Output = Result<T, matrix_sdk::Error>>,
{
    let (offered, session) = match call(None).await {
        Ok(value) => return Ok(value),
        Err(err) => match err.as_uiaa_response() {
            Some(info) => (
                info.flows
                    .iter()
                    .any(|flow| flow.stages.contains(&AuthType::Password)),
                info.session.clone(),
            ),
            None => return Err(SessionError::Sdk(err)),
        },
    };
    if !offered {
        return Err(SessionError::PasswordAuthUnsupported);
    }
    let mut auth = UiaaPassword::new(user.to_owned().into(), password.to_owned());
    auth.session = session;
    call(Some(AuthData::Password(auth))).await.map_err(refused)
}

/// Maps the failure of a call that takes the password: a refused password is `WrongPassword`.
pub(super) fn password_failure(err: matrix_sdk::Error) -> SessionError {
    if is_wrong_password(&err) {
        SessionError::WrongPassword
    } else {
        SessionError::Sdk(err)
    }
}

/// Maps the failure of adding a third-party ID: an ID the server has not validated yet is
/// `ThreepidNotValidated`, with the server's message.
fn validation_failure(err: matrix_sdk::Error) -> SessionError {
    if matches!(
        err.client_api_error_kind(),
        Some(MatrixErrorKind::ThreepidAuthFailed)
    ) {
        return SessionError::ThreepidNotValidated(err.to_string());
    }
    password_failure(err)
}

/// The server refused the password: a UIA error body, or `M_FORBIDDEN`.
fn is_wrong_password(err: &matrix_sdk::Error) -> bool {
    err.as_uiaa_response()
        .is_some_and(|info| info.auth_error.is_some())
        || matches!(
            err.client_api_error_kind(),
            Some(MatrixErrorKind::Forbidden)
        )
}

/// The SDK medium of a third-party ID.
fn medium_of(medium: &ThreepidMedium) -> Medium {
    match medium {
        ThreepidMedium::Email => Medium::Email,
        ThreepidMedium::Msisdn => Medium::Msisdn,
    }
}

/// The view of a third-party ID. `None` for a medium the contract does not show.
fn to_vm(threepid: ThirdPartyIdentifier) -> Option<Threepid> {
    let medium = match threepid.medium {
        Medium::Email => ThreepidMedium::Email,
        Medium::Msisdn => ThreepidMedium::Msisdn,
        _ => return None,
    };
    Some(Threepid {
        medium,
        address: threepid.address,
    })
}

#[cfg(test)]
pub(super) mod tests;
