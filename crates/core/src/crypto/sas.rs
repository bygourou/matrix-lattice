//! SAS verification (4.4b): start/accept, emoji and decimals, confirm, mismatch.

use std::pin::pin;

use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::encryption::verification::{
    Emoji, SasState, SasVerification, VerificationRequest, VerificationRequestState,
};
use matrix_sdk::ruma::events::key::verification::cancel::CancelCode;
use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};

use crate::api::crypto::{CryptoEvt, SasEmoji, VerificationFlow, VerificationPhase};
use crate::api::{Area, ErrorKind, Event};
use crate::ctx::CoreCtx;

use super::verification::after_verification;
use super::{CryptoError, wake};

/// The account and device a client runs as: what decides whether a SAS task still belongs to it.
type ClientIdent = (OwnedUserId, OwnedDeviceId);

/// Called by `verification.rs` when a request transitions to SAS (the SAS of `start` is
/// tracked there too): follows the SAS state and emits `SasKeys` and `VerificationState`
/// (`Done`/`Mismatched`/`Cancelled`). Spawns and returns at once.
pub(super) fn track(ctx: &CoreCtx, flow: VerificationFlow, sas: SasVerification) {
    let ctx = ctx.clone();
    // Subscribed before reading the owner and the state: a change in between is not lost.
    let mut client_changes = ctx.client_changes();
    let owner = client_changes.borrow().as_ref().and_then(client_ident);
    let changes = sas.changes();
    // Whatever the SDK answered on its own to this state leaves now, not at the next poll.
    wake::flush_soon(&ctx);
    if emit_state(&ctx, &flow, &sas.state()) {
        return;
    }
    tokio::spawn(async move {
        let mut changes = pin!(changes);
        loop {
            tokio::select! {
                _ = client_changes.changed() => {
                    let current = client_changes.borrow().as_ref().and_then(client_ident);
                    if client_gone(current.as_ref(), owner.as_ref()) {
                        break;
                    }
                }
                state = changes.next() => {
                    let Some(state) = state else { break };
                    wake::flush_soon(&ctx);
                    if emit_state(&ctx, &flow, &state) {
                        break;
                    }
                }
            }
        }
    });
}

/// Emits the event of one SAS state, if any. Returns `true` when the flow is over
/// (`Done` or `Cancelled`) and no further state comes.
fn emit_state(ctx: &CoreCtx, flow: &VerificationFlow, state: &SasState) -> bool {
    if let Some(event) = event_for(flow, state) {
        ctx.emit(event);
    }
    if matches!(state, SasState::Done { .. }) {
        after_verification(ctx, flow);
    }
    matches!(state, SasState::Done { .. } | SasState::Cancelled(_))
}

/// Handles `CryptoCmd::StartSas`. Starts the SAS only when the request is `Ready`: the peer
/// may have started it first (the request is then `Transitioned`), and a second SAS for the
/// same flow makes the SDK cancel both. `verification.rs` tracks the SAS once the request
/// reports the transition, so this does not call `track`.
pub(super) async fn start(flow: VerificationFlow, ctx: &CoreCtx) {
    let Some(client) = client_or_report(ctx) else {
        return;
    };
    let Some(user) = user_of(&flow, ctx) else {
        return;
    };
    let Some(request) = request_of(&client, &user, &flow.flow_id).await else {
        not_found(&flow, ctx);
        return;
    };
    // Re-checked right before starting: the peer's start may have won the race since the UI
    // sent the command, and that SAS is already tracked.
    match request.state() {
        VerificationRequestState::Ready { .. } => {}
        VerificationRequestState::Transitioned { .. } => {
            tracing::debug!(
                user = %flow.user,
                flow_id = %flow.flow_id,
                "sas start skipped: the other side already started the SAS"
            );
            return;
        }
        state => {
            tracing::debug!(
                user = %flow.user,
                flow_id = %flow.flow_id,
                ?state,
                "sas start skipped: the request is not ready"
            );
            return;
        }
    }
    match request.start_sas().await {
        Ok(Some(_)) => {}
        Ok(None) => ctx.error(
            Area::Crypto,
            None,
            ErrorKind::Other("sas not supported".to_owned()),
        ),
        Err(err) => report(ctx, &err),
    }
}

/// Handles `CryptoCmd::AcceptSas`.
pub(super) async fn accept(flow: VerificationFlow, ctx: &CoreCtx) {
    let Some(client) = client_or_report(ctx) else {
        return;
    };
    let Some(user) = user_of(&flow, ctx) else {
        return;
    };
    let Some(sas) = sas_of(&client, &user, &flow.flow_id).await else {
        not_found(&flow, ctx);
        return;
    };
    if let Err(err) = sas.accept().await {
        report(ctx, &err);
    }
}

/// Handles `CryptoCmd::ConfirmSas`.
pub(super) async fn confirm(flow: VerificationFlow, ctx: &CoreCtx) {
    let Some(client) = client_or_report(ctx) else {
        return;
    };
    let Some(user) = user_of(&flow, ctx) else {
        return;
    };
    let Some(sas) = sas_of(&client, &user, &flow.flow_id).await else {
        not_found(&flow, ctx);
        return;
    };
    if let Err(err) = sas.confirm().await {
        report(ctx, &err);
    }
}

/// Handles `CryptoCmd::SasMismatch`.
pub(super) async fn mismatch(flow: VerificationFlow, ctx: &CoreCtx) {
    let Some(client) = client_or_report(ctx) else {
        return;
    };
    let Some(user) = user_of(&flow, ctx) else {
        return;
    };
    let Some(sas) = sas_of(&client, &user, &flow.flow_id).await else {
        not_found(&flow, ctx);
        return;
    };
    if let Err(err) = sas.mismatch().await {
        report(ctx, &err);
    }
}

/// The event to emit for one SAS state, if any. The emoji are shown as soon as the SDK
/// reports `KeysExchanged`: that state is the presentable one.
fn event_for(flow: &VerificationFlow, state: &SasState) -> Option<Event> {
    let phase = match state {
        SasState::KeysExchanged { emojis, decimals } => {
            return Some(Event::Crypto(CryptoEvt::SasKeys {
                flow: flow.clone(),
                emojis: emojis.as_ref().map(|short| emojis_to_vm(&short.emojis)),
                decimals: *decimals,
            }));
        }
        SasState::Done { .. } => VerificationPhase::Done,
        SasState::Cancelled(info) => {
            cancelled_to_phase(info.reason(), info.cancelled_by_us(), info.cancel_code())
        }
        // The other side started the SAS: the UI offers `AcceptSas` (our own start is `Created`).
        SasState::Started { .. } => VerificationPhase::Sas,
        SasState::Created { .. } | SasState::Accepted { .. } | SasState::Confirmed => return None,
    };
    Some(Event::Crypto(CryptoEvt::VerificationState {
        flow: flow.clone(),
        phase,
    }))
}

/// The seven SDK emoji as view-models, in order.
fn emojis_to_vm(emojis: &[Emoji]) -> Vec<SasEmoji> {
    emojis
        .iter()
        .map(|emoji| SasEmoji {
            symbol: emoji.symbol.to_owned(),
            description: emoji.description.to_owned(),
        })
        .collect()
}

/// The phase of a cancelled SAS. `MismatchedSas` is `Mismatched` from either side; any other
/// code is `Cancelled`. Takes the parts of the SDK's `CancelInfo` (its constructor is private).
fn cancelled_to_phase(reason: &str, by_us: bool, code: &CancelCode) -> VerificationPhase {
    if matches!(code, CancelCode::MismatchedSas) {
        return VerificationPhase::Mismatched;
    }
    VerificationPhase::Cancelled {
        reason: reason.to_owned(),
        code: code.as_str().to_owned(),
        by_us,
    }
}

/// The identity of a client, or `None` when it has no session.
fn client_ident(client: &Client) -> Option<ClientIdent> {
    Some((client.user_id()?.to_owned(), client.device_id()?.to_owned()))
}

/// Whether a SAS task started as `owner` must end, given the client now set: a logout
/// (`None`) or another account or device ends it. A login as `owner` does not.
fn client_gone(current: Option<&ClientIdent>, owner: Option<&ClientIdent>) -> bool {
    match current {
        None => true,
        Some(current) => Some(current) != owner,
    }
}

/// The logged-in client, or an error event (no request id) when there is none.
fn client_or_report(ctx: &CoreCtx) -> Option<Client> {
    let client = ctx.client();
    if client.is_none() {
        ctx.error(Area::Crypto, None, CryptoError::NoClient.kind());
    }
    client
}

/// The flow's user id, or an error event (and a log line) when it is not a valid id.
fn user_of(flow: &VerificationFlow, ctx: &CoreCtx) -> Option<OwnedUserId> {
    match matrix_sdk::ruma::UserId::parse(flow.user.as_str()) {
        Ok(user) => Some(user),
        Err(err) => {
            tracing::warn!(error = %err, "sas command with an invalid user id");
            let msg = format!("invalid user id `{}`: {err}", flow.user);
            ctx.error(Area::Crypto, None, ErrorKind::Other(msg));
            None
        }
    }
}

/// The verification request of `flow`, if the SDK knows it.
async fn request_of(
    client: &Client,
    user: &matrix_sdk::ruma::UserId,
    flow_id: &str,
) -> Option<VerificationRequest> {
    client
        .encryption()
        .get_verification_request(user, flow_id)
        .await
}

/// The SAS of `flow`, if the SDK knows a SAS verification with that id.
async fn sas_of(
    client: &Client,
    user: &matrix_sdk::ruma::UserId,
    flow_id: &str,
) -> Option<SasVerification> {
    client
        .encryption()
        .get_verification(user, flow_id)
        .await?
        .sas()
}

/// Tells the UI that the flow is unknown.
fn not_found(flow: &VerificationFlow, ctx: &CoreCtx) {
    tracing::warn!(
        user = %flow.user,
        flow_id = %flow.flow_id,
        "sas command: verification flow not found"
    );
    ctx.error(Area::Crypto, None, ErrorKind::NotFound);
}

/// Logs an SDK failure (the SAS carries no secret) and tells the UI.
fn report(ctx: &CoreCtx, err: &matrix_sdk::Error) {
    tracing::warn!(error = %err, "sas command failed");
    ctx.error(Area::Crypto, None, ErrorKind::Crypto);
}

#[cfg(test)]
mod tests {
    use matrix_sdk::encryption::verification::{Emoji, EmojiShortAuthString, SasState};
    use matrix_sdk::ruma::events::key::verification::cancel::CancelCode;

    use super::super::test_support::{AccountData, ctx_with_client, drain, logged_in};
    use super::*;
    use crate::api::UserId;

    fn flow() -> VerificationFlow {
        VerificationFlow {
            user: UserId::from("@alice:localhost"),
            flow_id: "$flow".to_owned(),
        }
    }

    fn seven_emojis() -> [Emoji; 7] {
        [
            Emoji {
                symbol: "🐶",
                description: "Dog",
            },
            Emoji {
                symbol: "🐱",
                description: "Cat",
            },
            Emoji {
                symbol: "🦁",
                description: "Lion",
            },
            Emoji {
                symbol: "🐎",
                description: "Horse",
            },
            Emoji {
                symbol: "🦄",
                description: "Unicorn",
            },
            Emoji {
                symbol: "🐷",
                description: "Pig",
            },
            Emoji {
                symbol: "🐘",
                description: "Elephant",
            },
        ]
    }

    fn ident(user: &str, device: &str) -> ClientIdent {
        (user.parse().unwrap(), device.into())
    }

    #[test]
    fn emojis_to_vm_keeps_symbol_and_description_in_order() {
        let emojis = seven_emojis();

        let vm = emojis_to_vm(&emojis);

        assert_eq!(vm.len(), 7);
        assert_eq!(
            vm[0],
            SasEmoji {
                symbol: "🐶".to_owned(),
                description: "Dog".to_owned(),
            }
        );
        assert_eq!(vm[6].description, "Elephant");
    }

    #[test]
    fn keys_exchanged_emits_emojis_and_decimals() {
        let state = SasState::KeysExchanged {
            emojis: Some(EmojiShortAuthString {
                indices: [0; 7],
                emojis: seven_emojis(),
            }),
            decimals: (1234, 5678, 9012),
        };

        let event = event_for(&flow(), &state);

        let Some(Event::Crypto(CryptoEvt::SasKeys {
            flow: got_flow,
            emojis: Some(emojis),
            decimals,
        })) = event
        else {
            panic!("expected SasKeys with emoji, got {event:?}");
        };
        assert_eq!(got_flow, flow());
        assert_eq!(emojis.len(), 7);
        assert_eq!(emojis[1].symbol, "🐱");
        assert_eq!(decimals, (1234, 5678, 9012));
    }

    #[test]
    fn keys_exchanged_without_emoji_emits_decimals_only() {
        let state = SasState::KeysExchanged {
            emojis: None,
            decimals: (1, 2, 3),
        };

        let event = event_for(&flow(), &state);

        assert_eq!(
            event,
            Some(Event::Crypto(CryptoEvt::SasKeys {
                flow: flow(),
                emojis: None,
                decimals: (1, 2, 3),
            }))
        );
    }

    #[test]
    fn done_emits_done_phase() {
        let state = SasState::Done {
            verified_devices: vec![],
            verified_identities: vec![],
        };

        assert_eq!(
            event_for(&flow(), &state),
            Some(Event::Crypto(CryptoEvt::VerificationState {
                flow: flow(),
                phase: VerificationPhase::Done,
            }))
        );
    }

    #[test]
    fn confirmed_waits_for_the_other_side_and_emits_nothing() {
        assert_eq!(event_for(&flow(), &SasState::Confirmed), None);
    }

    #[test]
    fn cancelled_to_phase_keeps_reason_and_side() {
        assert_eq!(
            cancelled_to_phase("User cancelled the verification", true, &CancelCode::User),
            VerificationPhase::Cancelled {
                reason: "User cancelled the verification".to_owned(),
                code: "m.user".to_owned(),
                by_us: true,
            }
        );
    }

    #[test]
    fn cancelled_to_phase_mismatched_code_is_mismatched_from_either_side() {
        let mismatched = VerificationPhase::Mismatched;

        assert_eq!(
            cancelled_to_phase("The SAS did not match.", true, &CancelCode::MismatchedSas),
            mismatched
        );
        assert_eq!(
            cancelled_to_phase("The SAS did not match.", false, &CancelCode::MismatchedSas),
            mismatched
        );
    }

    #[test]
    fn client_gone_on_logout() {
        let owner = ident("@alice:localhost", "DEV1");

        assert!(client_gone(None, Some(&owner)));
    }

    #[test]
    fn client_gone_on_another_device_or_account() {
        let owner = ident("@alice:localhost", "DEV1");
        let other_device = ident("@alice:localhost", "DEV2");
        let other_account = ident("@bob:localhost", "DEV1");

        assert!(client_gone(Some(&other_device), Some(&owner)));
        assert!(client_gone(Some(&other_account), Some(&owner)));
    }

    #[test]
    fn client_kept_when_the_same_client_is_set_again() {
        let owner = ident("@alice:localhost", "DEV1");

        assert!(!client_gone(Some(&owner), Some(&owner)));
    }

    #[tokio::test]
    async fn sas_commands_fail_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);

        start(flow(), &ctx).await;
        accept(flow(), &ctx).await;
        confirm(flow(), &ctx).await;
        mismatch(flow(), &ctx).await;

        let auth = Event::Error {
            area: Area::Crypto,
            request: None,
            kind: ErrorKind::Auth,
        };
        assert_eq!(drain(&mut rx), vec![auth.clone(); 4]);
    }

    #[tokio::test]
    async fn sas_commands_report_not_found_for_unknown_flow() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));

        start(flow(), &ctx).await;
        let after_start = drain(&mut rx);
        accept(flow(), &ctx).await;
        let after_accept = drain(&mut rx);
        confirm(flow(), &ctx).await;
        let after_confirm = drain(&mut rx);
        mismatch(flow(), &ctx).await;
        let after_mismatch = drain(&mut rx);

        let not_found = Event::Error {
            area: Area::Crypto,
            request: None,
            kind: ErrorKind::NotFound,
        };
        assert_eq!(after_start, vec![not_found.clone()]);
        assert_eq!(after_accept, vec![not_found.clone()]);
        assert_eq!(after_confirm, vec![not_found.clone()]);
        assert_eq!(after_mismatch, vec![not_found]);
    }

    #[tokio::test]
    async fn sas_commands_report_invalid_user_id() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let bad = VerificationFlow {
            user: UserId::from("not a user"),
            flow_id: "$flow".to_owned(),
        };

        start(bad.clone(), &ctx).await;
        accept(bad.clone(), &ctx).await;
        confirm(bad.clone(), &ctx).await;
        mismatch(bad, &ctx).await;

        let events = drain(&mut rx);
        assert_eq!(events.len(), 4, "{events:?}");
        for event in events {
            assert!(
                matches!(
                    &event,
                    Event::Error { area: Area::Crypto, request: None, kind: ErrorKind::Other(msg) }
                        if msg.contains("invalid user id")
                ),
                "{event:?}"
            );
        }
    }
}
