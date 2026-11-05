//! Trust and shields (4.7): user identity trust, pin, withdraw, timeline shield mapping.

use matrix_sdk::Client;
use matrix_sdk::encryption::identities::UserIdentity;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk_ui::timeline::{TimelineEventShieldState, TimelineEventShieldStateCode};

use crate::api::crypto::{CryptoEvt, EventShield, IdentityTrust, ShieldReason};
use crate::api::{Area, ErrorKind, Event, RequestId, UserId};
use crate::ctx::CoreCtx;

use super::CryptoError;

/// Handles `CryptoCmd::GetUserIdentity`. Other users are queried from the server.
pub(super) async fn get(request: RequestId, user: UserId, ctx: &CoreCtx) {
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let Some(owned) = parse_user(request, &user, ctx) else {
        return;
    };
    match lookup(&client, &owned).await {
        Ok(identity) => emit_trust(request, &user, trust_of_identity(identity.as_ref()), ctx),
        Err(err) => report(request, ctx, CryptoError::Sdk(err)),
    }
}

/// Handles `CryptoCmd::PinIdentity`: accepts the current identity of the user, then answers
/// with the new trust.
pub(super) async fn pin(request: RequestId, user: UserId, ctx: &CoreCtx) {
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let Some(owned) = parse_user(request, &user, ctx) else {
        return;
    };
    let Some(identity) = local_identity(request, &client, &owned, ctx).await else {
        return;
    };
    if let Err(err) = identity.pin().await {
        report(request, ctx, CryptoError::Sdk(err.into()));
        return;
    }
    emit_current(request, &client, &owned, ctx).await;
}

/// Handles `CryptoCmd::WithdrawVerification`: drops our verification of the user, then
/// answers with the new trust.
pub(super) async fn withdraw(request: RequestId, user: UserId, ctx: &CoreCtx) {
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let Some(owned) = parse_user(request, &user, ctx) else {
        return;
    };
    let Some(identity) = local_identity(request, &client, &owned, ctx).await else {
        return;
    };
    if let Err(err) = identity.withdraw_verification().await {
        report(request, ctx, CryptoError::Sdk(err.into()));
        return;
    }
    emit_current(request, &client, &owned, ctx).await;
}

/// The logged-in client, or an error event for `request` when there is none.
fn client_or_report(request: RequestId, ctx: &CoreCtx) -> Option<Client> {
    let client = ctx.client();
    if client.is_none() {
        ctx.error(Area::Crypto, Some(request), CryptoError::NoClient.kind());
    }
    client
}

/// The user id as the SDK parses it, or an error event for `request` when it is invalid.
fn parse_user(request: RequestId, user: &UserId, ctx: &CoreCtx) -> Option<OwnedUserId> {
    match matrix_sdk::ruma::UserId::parse(user.as_str()) {
        Ok(owned) => Some(owned),
        Err(err) => {
            let msg = format!("invalid user id `{user}`: {err}");
            ctx.error(Area::Crypto, Some(request), ErrorKind::Other(msg));
            None
        }
    }
}

/// The identity of `user` for a read: our own from the local store (queried from the server
/// when it is not there yet), anyone else from the server.
async fn lookup(
    client: &Client,
    user: &OwnedUserId,
) -> Result<Option<UserIdentity>, matrix_sdk::Error> {
    if client.user_id() == Some(user.as_ref()) {
        let local = client.encryption().get_user_identity(user).await?;
        if local.is_some() {
            return Ok(local);
        }
    }
    client.encryption().request_user_identity(user).await
}

/// The identity of `user` in the local store, for a write. Reports `NotFound` when there is none.
async fn local_identity(
    request: RequestId,
    client: &Client,
    user: &OwnedUserId,
    ctx: &CoreCtx,
) -> Option<UserIdentity> {
    match client.encryption().get_user_identity(user).await {
        Ok(Some(identity)) => Some(identity),
        Ok(None) => {
            tracing::warn!("no identity to change for this user");
            ctx.error(Area::Crypto, Some(request), ErrorKind::NotFound);
            None
        }
        Err(err) => {
            report(request, ctx, CryptoError::Sdk(err.into()));
            None
        }
    }
}

/// Reads the identity again from the local store and emits its trust.
async fn emit_current(request: RequestId, client: &Client, user: &OwnedUserId, ctx: &CoreCtx) {
    match client.encryption().get_user_identity(user).await {
        Ok(identity) => {
            let user = UserId::from(user.as_str());
            emit_trust(request, &user, trust_of_identity(identity.as_ref()), ctx);
        }
        Err(err) => report(request, ctx, CryptoError::Sdk(err.into())),
    }
}

/// Emits the trust of `user`.
fn emit_trust(request: RequestId, user: &UserId, trust: IdentityTrust, ctx: &CoreCtx) {
    ctx.emit(Event::Crypto(CryptoEvt::UserIdentity {
        request,
        user: user.clone(),
        trust,
    }));
}

/// Logs a failed command and tells the UI.
fn report(request: RequestId, ctx: &CoreCtx, err: CryptoError) {
    tracing::warn!(error = %err, "trust command failed");
    ctx.error(Area::Crypto, Some(request), err.kind());
}

/// The trust of an identity, or `NoIdentity` when there is none.
fn trust_of_identity(identity: Option<&UserIdentity>) -> IdentityTrust {
    match identity {
        Some(identity) => trust_of(
            identity.is_verified(),
            identity.has_verification_violation(),
        ),
        None => IdentityTrust::NoIdentity,
    }
}

/// The trust from the two SDK flags. A verification violation wins over being verified.
fn trust_of(is_verified: bool, violation: bool) -> IdentityTrust {
    match (is_verified, violation) {
        (_, true) => IdentityTrust::VerificationViolation,
        (true, false) => IdentityTrust::Verified,
        (false, false) => IdentityTrust::Unverified,
    }
}

/// Maps the shield of a timeline event to the shield the UI draws.
pub fn shield_to_vm(state: TimelineEventShieldState) -> EventShield {
    match state {
        TimelineEventShieldState::None => EventShield::None,
        TimelineEventShieldState::Grey { code } => EventShield::Grey(reason_of(code)),
        TimelineEventShieldState::Red { code } => EventShield::Red(reason_of(code)),
    }
}

/// The reason the UI words for a shield code.
fn reason_of(code: TimelineEventShieldStateCode) -> ShieldReason {
    match code {
        TimelineEventShieldStateCode::AuthenticityNotGuaranteed => {
            ShieldReason::AuthenticityNotGuaranteed
        }
        TimelineEventShieldStateCode::UnknownDevice => ShieldReason::UnknownDevice,
        TimelineEventShieldStateCode::UnsignedDevice => ShieldReason::UnsignedDevice,
        TimelineEventShieldStateCode::UnverifiedIdentity => ShieldReason::UnverifiedIdentity,
        TimelineEventShieldStateCode::VerificationViolation => ShieldReason::VerificationViolation,
        TimelineEventShieldStateCode::MismatchedSender => ShieldReason::MismatchedSender,
        TimelineEventShieldStateCode::SentInClear => ShieldReason::SentInClear,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::super::test_support::{AccountData, ctx_with_client, drain, logged_in};

    const CODES: [TimelineEventShieldStateCode; 7] = [
        TimelineEventShieldStateCode::AuthenticityNotGuaranteed,
        TimelineEventShieldStateCode::UnknownDevice,
        TimelineEventShieldStateCode::UnsignedDevice,
        TimelineEventShieldStateCode::UnverifiedIdentity,
        TimelineEventShieldStateCode::VerificationViolation,
        TimelineEventShieldStateCode::MismatchedSender,
        TimelineEventShieldStateCode::SentInClear,
    ];

    #[test]
    fn trust_of_table() {
        let table = [
            (false, false, IdentityTrust::Unverified),
            (true, false, IdentityTrust::Verified),
            (false, true, IdentityTrust::VerificationViolation),
            (true, true, IdentityTrust::VerificationViolation),
        ];
        for (verified, violation, trust) in table {
            assert_eq!(
                trust_of(verified, violation),
                trust,
                "{verified} {violation}"
            );
        }
    }

    #[test]
    fn shield_to_vm_maps_every_state() {
        assert_eq!(
            shield_to_vm(TimelineEventShieldState::None),
            EventShield::None
        );

        let reasons = [
            ShieldReason::AuthenticityNotGuaranteed,
            ShieldReason::UnknownDevice,
            ShieldReason::UnsignedDevice,
            ShieldReason::UnverifiedIdentity,
            ShieldReason::VerificationViolation,
            ShieldReason::MismatchedSender,
            ShieldReason::SentInClear,
        ];
        for (code, reason) in CODES.into_iter().zip(reasons) {
            assert_eq!(
                shield_to_vm(TimelineEventShieldState::Grey { code }),
                EventShield::Grey(reason),
                "grey {code:?}"
            );
            assert_eq!(
                shield_to_vm(TimelineEventShieldState::Red { code }),
                EventShield::Red(reason),
                "red {code:?}"
            );
        }
    }

    #[tokio::test]
    async fn get_fails_without_client() {
        assert_no_client(|request, ctx| async move {
            get(request, UserId::from("@alice:example.org"), &ctx).await;
        })
        .await;
    }

    #[tokio::test]
    async fn pin_fails_without_client() {
        assert_no_client(|request, ctx| async move {
            pin(request, UserId::from("@alice:example.org"), &ctx).await;
        })
        .await;
    }

    #[tokio::test]
    async fn withdraw_fails_without_client() {
        assert_no_client(|request, ctx| async move {
            withdraw(request, UserId::from("@alice:example.org"), &ctx).await;
        })
        .await;
    }

    #[tokio::test]
    async fn get_rejects_invalid_user_id() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        get(request, UserId::from("not a user"), &ctx).await;

        let events = drain(&mut rx);
        assert!(
            matches!(
                events.as_slice(),
                [Event::Error { area: Area::Crypto, request: Some(got), kind: ErrorKind::Other(msg) }]
                    if *got == request && msg.contains("not a user")
            ),
            "{events:?}"
        );
    }

    #[tokio::test]
    async fn get_reports_no_identity_for_unknown_user() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();
        let user = UserId::from("@unknown:localhost");

        get(request, user.clone(), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::UserIdentity {
                request,
                user,
                trust: IdentityTrust::NoIdentity,
            })]
        );
    }

    #[tokio::test]
    async fn pin_reports_not_found_without_identity() {
        assert_not_found_without_identity(|request, ctx| async move {
            pin(request, UserId::from("@unknown:localhost"), &ctx).await;
        })
        .await;
    }

    #[tokio::test]
    async fn withdraw_reports_not_found_without_identity() {
        assert_not_found_without_identity(|request, ctx| async move {
            withdraw(request, UserId::from("@unknown:localhost"), &ctx).await;
        })
        .await;
    }

    /// Runs `command` without a client and checks that it answers `Auth`.
    async fn assert_no_client<F, Fut>(command: F)
    where
        F: FnOnce(RequestId, CoreCtx) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);
        let request = RequestId::next();

        command(request, ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            }]
        );
    }

    /// Runs `command` on a logged-in client and checks that it answers `NotFound`.
    async fn assert_not_found_without_identity<F, Fut>(command: F)
    where
        F: FnOnce(RequestId, CoreCtx) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        command(request, ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::NotFound,
            }]
        );
    }
}
