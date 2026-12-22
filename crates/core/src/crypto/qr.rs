//! QR verification (4.5): show our code, scan theirs (bytes or image file), confirm.

use std::path::Path;
use std::pin::pin;

use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::encryption::verification::{
    QrVerification, QrVerificationData, QrVerificationState, VerificationRequest,
};
use matrix_sdk::ruma::events::key::verification::cancel::CancelCode;
use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId, UserId};
use tokio::sync::watch;

use crate::api::crypto::{CryptoEvt, VerificationFlow, VerificationPhase};
use crate::api::{Area, ErrorKind, Event};
use crate::ctx::CoreCtx;

use super::CryptoError;
use super::verification::after_verification;

/// The account and device a client runs as: what decides whether a QR task still belongs to it.
type ClientIdent = (OwnedUserId, OwnedDeviceId);

/// Why a screenshot or photo yields no payload.
#[derive(Debug, thiserror::Error)]
enum ImageQrError {
    /// The file cannot be opened (`NotFound` when it is missing).
    #[error("cannot read the image: {0}")]
    Open(#[from] std::io::Error),
    /// The file is not a readable image, or is over the size limits.
    #[error("cannot read the image: {0}")]
    Read(#[from] image::ImageError),
    /// The image holds no QR code.
    #[error("no QR code in the image")]
    NoQr,
    /// A QR code was found but its payload cannot be read.
    #[error("the QR code cannot be read: {0}")]
    Unreadable(rqrr::DeQRError),
}

/// Called by `verification.rs` when a request transitions to QR: follows the QR state and
/// emits `VerificationState` (`Qr`, `QrScanned`, `Done`, `Cancelled`). Spawns and returns.
pub(super) fn track(ctx: &CoreCtx, flow: VerificationFlow, qr: QrVerification) {
    let ctx = ctx.clone();
    // Subscribed before reading the owner and the state: a change in between is not lost.
    let client_changes = ctx.client_changes();
    let owner = client_changes.borrow().as_ref().and_then(client_ident);
    let changes = qr.changes();
    let mut last = None;
    if emit_state(&ctx, &flow, &qr.state(), &mut last) {
        return;
    }
    tokio::spawn(follow(ctx, flow, client_changes, owner, changes, last));
}

/// The loop of `track`: follows the QR states until the flow is over, the stream ends, or the
/// client is logged out or replaced. Takes the parts of `track` so it can be driven without
/// an SDK verification.
async fn follow<S>(
    ctx: CoreCtx,
    flow: VerificationFlow,
    mut client_changes: watch::Receiver<Option<Client>>,
    owner: Option<ClientIdent>,
    changes: S,
    mut last: Option<VerificationPhase>,
) where
    S: Stream<Item = QrVerificationState>,
{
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
                if emit_state(&ctx, &flow, &state, &mut last) {
                    break;
                }
            }
        }
    }
}

/// Emits the phase of one QR state, unless it is the phase already emitted (`last`). Returns
/// `true` when the flow is over (`Done` or `Cancelled`) and no further state comes.
fn emit_state(
    ctx: &CoreCtx,
    flow: &VerificationFlow,
    state: &QrVerificationState,
    last: &mut Option<VerificationPhase>,
) -> bool {
    if let Some(phase) = phase_for(state)
        && last.as_ref() != Some(&phase)
    {
        ctx.emit(Event::Crypto(CryptoEvt::VerificationState {
            flow: flow.clone(),
            phase: phase.clone(),
        }));
        if matches!(phase, VerificationPhase::Done) {
            after_verification(ctx, flow);
        }
        *last = Some(phase);
    }
    matches!(
        state,
        QrVerificationState::Done { .. } | QrVerificationState::Cancelled(_)
    )
}

/// The phase a QR state shows. `None` for the states that only wait for the other side.
fn phase_for(state: &QrVerificationState) -> Option<VerificationPhase> {
    match state {
        QrVerificationState::Started => Some(VerificationPhase::Qr),
        QrVerificationState::Scanned => Some(VerificationPhase::QrScanned),
        QrVerificationState::Confirmed | QrVerificationState::Reciprocated => None,
        QrVerificationState::Done { .. } => Some(VerificationPhase::Done),
        QrVerificationState::Cancelled(info) => Some(cancelled_to_phase(
            info.reason(),
            info.cancelled_by_us(),
            info.cancel_code(),
        )),
    }
}

/// The phase of a cancelled QR flow. `MismatchedSas` is `Mismatched` from either side, as for
/// SAS; any other code is `Cancelled`. Takes the parts of the SDK's `CancelInfo` (its
/// constructor is private).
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

/// Handles `CryptoCmd::ShowQr`. Only produces the code: `verification.rs` tracks the QR state
/// once the request reports the transition, so this does not call `track`.
pub(super) async fn show(flow: VerificationFlow, ctx: &CoreCtx) {
    let Some(client) = client_or_report(ctx) else {
        return;
    };
    let Some(user) = user_of(&flow, ctx) else {
        return;
    };
    let Some(request) = request_of(&client, &user, &flow.flow_id).await else {
        not_found(ctx);
        return;
    };
    match request.generate_qr_code().await {
        Ok(Some(qr)) => match qr.to_bytes() {
            Ok(data) => ctx.emit(Event::Crypto(CryptoEvt::QrCode { flow, data })),
            Err(err) => {
                tracing::warn!(error = %err, "qr code encoding failed");
                ctx.error(Area::Crypto, None, ErrorKind::Crypto);
            }
        },
        Ok(None) => ctx.error(
            Area::Crypto,
            None,
            ErrorKind::Other("qr not supported".to_owned()),
        ),
        Err(err) => report(ctx, &err),
    }
}

/// Handles `CryptoCmd::ScanQrBytes`.
pub(super) async fn scan_bytes(flow: VerificationFlow, data: Vec<u8>, ctx: &CoreCtx) {
    let Some(client) = client_or_report(ctx) else {
        return;
    };
    let Some(user) = user_of(&flow, ctx) else {
        return;
    };
    scan_data(&client, &user, &flow, data, ctx).await;
}

/// Handles `CryptoCmd::ScanQrImage`: decodes the image on a blocking thread, then scans the
/// payload as `scan_bytes` does.
pub(super) async fn scan_image(flow: VerificationFlow, path: String, ctx: &CoreCtx) {
    let Some(client) = client_or_report(ctx) else {
        return;
    };
    let Some(user) = user_of(&flow, ctx) else {
        return;
    };
    let decoded = tokio::task::spawn_blocking(move || decode_qr_image(Path::new(&path))).await;
    let data = match decoded {
        Ok(Ok(data)) => data,
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "qr image not decoded");
            ctx.error(Area::Crypto, None, image_error_kind(&err));
            return;
        }
        Err(err) => {
            tracing::warn!(error = %err, "qr image decoding task failed");
            let msg = "the image could not be decoded".to_owned();
            ctx.error(Area::Crypto, None, ErrorKind::Other(msg));
            return;
        }
    };
    scan_data(&client, &user, &flow, data, ctx).await;
}

/// Parses a scanned payload and scans it into the request of `flow`.
async fn scan_data(
    client: &Client,
    user: &OwnedUserId,
    flow: &VerificationFlow,
    data: Vec<u8>,
    ctx: &CoreCtx,
) {
    let scanned = match QrVerificationData::from_bytes(&data) {
        Ok(scanned) => scanned,
        Err(err) => {
            tracing::warn!(error = %err, "scanned payload is not a verification code");
            let msg = "not a verification QR code".to_owned();
            ctx.error(Area::Crypto, None, ErrorKind::Other(msg));
            return;
        }
    };
    let Some(request) = request_of(client, user, &flow.flow_id).await else {
        not_found(ctx);
        return;
    };
    match request.scan_qr_code(scanned).await {
        // Tracking reports what follows: nothing to emit here.
        Ok(Some(_)) => {}
        Ok(None) => ctx.error(
            Area::Crypto,
            None,
            ErrorKind::Other("qr not supported".to_owned()),
        ),
        Err(err) => report(ctx, &err),
    }
}

/// Handles `CryptoCmd::ConfirmQr`.
pub(super) async fn confirm(flow: VerificationFlow, ctx: &CoreCtx) {
    let Some(client) = client_or_report(ctx) else {
        return;
    };
    let Some(user) = user_of(&flow, ctx) else {
        return;
    };
    let Some(qr) = qr_of(&client, &user, &flow.flow_id).await else {
        not_found(ctx);
        return;
    };
    if let Err(err) = qr.confirm().await {
        report(ctx, &err);
    }
}

/// The payload of a QR code in an image file: the first grid that decodes.
fn decode_qr_image(path: &Path) -> Result<Vec<u8>, ImageQrError> {
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    reader.limits(image_limits());
    let luma = reader.decode()?.to_luma8();
    let mut prepared = rqrr::PreparedImage::prepare(luma);
    let mut failure = ImageQrError::NoQr;
    for grid in prepared.detect_grids() {
        let mut out = Vec::new();
        match grid.decode_to(&mut out) {
            Ok(_) => return Ok(out),
            Err(err) => failure = ImageQrError::Unreadable(err),
        }
    }
    Err(failure)
}

/// Decoding limits for a screenshot or photo: the dimensions and the allocation of a
/// decompression bomb are refused before any pixel is decoded.
fn image_limits() -> image::Limits {
    let mut limits = image::Limits::no_limits();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits
}

/// The UI kind of an image failure: `NotFound` for a missing file, otherwise the message.
fn image_error_kind(err: &ImageQrError) -> ErrorKind {
    let missing = match err {
        ImageQrError::Open(io) | ImageQrError::Read(image::ImageError::IoError(io)) => {
            io.kind() == std::io::ErrorKind::NotFound
        }
        _ => false,
    };
    if missing {
        ErrorKind::NotFound
    } else {
        ErrorKind::Other(err.to_string())
    }
}

/// The identity of a client, or `None` when it has no session.
fn client_ident(client: &Client) -> Option<ClientIdent> {
    Some((client.user_id()?.to_owned(), client.device_id()?.to_owned()))
}

/// Whether a QR task started as `owner` must end, given the client now set: a logout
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
    match UserId::parse(flow.user.as_str()) {
        Ok(user) => Some(user),
        Err(err) => {
            tracing::warn!(error = %err, "qr command with an invalid user id");
            let msg = format!("invalid user id `{}`: {err}", flow.user);
            ctx.error(Area::Crypto, None, ErrorKind::Other(msg));
            None
        }
    }
}

/// The verification request of `flow`, if the SDK knows it.
async fn request_of(client: &Client, user: &UserId, flow_id: &str) -> Option<VerificationRequest> {
    client
        .encryption()
        .get_verification_request(user, flow_id)
        .await
}

/// The QR verification of `flow`, if the SDK knows a QR verification with that id.
async fn qr_of(client: &Client, user: &UserId, flow_id: &str) -> Option<QrVerification> {
    client
        .encryption()
        .get_verification(user, flow_id)
        .await?
        .qr()
}

/// Tells the UI that the flow is unknown.
fn not_found(ctx: &CoreCtx) {
    ctx.error(Area::Crypto, None, ErrorKind::NotFound);
}

/// Logs an SDK failure (the QR carries no secret) and tells the UI.
fn report(ctx: &CoreCtx, err: &matrix_sdk::Error) {
    tracing::warn!(error = %err, "qr command failed");
    ctx.error(Area::Crypto, None, ErrorKind::Crypto);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use image::{GrayImage, Luma};
    use matrix_sdk::encryption::verification::QrVerificationData;

    use super::super::test_support::{AccountData, ctx_with_client, drain, logged_in};
    use super::*;

    fn flow() -> VerificationFlow {
        VerificationFlow {
            user: crate::api::UserId::from("@alice:localhost"),
            flow_id: "$flow".to_owned(),
        }
    }

    fn ident(user: &str, device: &str) -> ClientIdent {
        (user.parse().unwrap(), device.into())
    }

    /// A self-verification payload without master key (the layout of the SDK's own docs).
    fn payload() -> Vec<u8> {
        let mut data = b"MATRIX".to_vec();
        data.push(2); // version
        data.push(2); // mode: self-verification without master key
        data.extend_from_slice(&7u16.to_be_bytes());
        data.extend_from_slice(b"FLOW_ID");
        data.extend_from_slice(&[0x11; 32]);
        data.extend_from_slice(&[0x22; 32]);
        data.extend_from_slice(b"SHARED_SECRET");
        data
    }

    /// Renders the QR code of `payload` as a PNG (4 px per module, 4 modules of quiet zone).
    fn qr_png(dir: &Path, payload: &[u8]) -> std::path::PathBuf {
        let code = QrVerificationData::from_bytes(payload)
            .unwrap()
            .to_qr_code()
            .unwrap();
        let modules = code.width();
        let (scale, quiet) = (4usize, 4usize);
        let side = ((modules + 2 * quiet) * scale) as u32;
        let image = GrayImage::from_fn(side, side, |x, y| {
            let mx = (x as usize / scale).checked_sub(quiet);
            let my = (y as usize / scale).checked_sub(quiet);
            let dark = match (mx, my) {
                (Some(mx), Some(my)) if mx < modules && my < modules => {
                    code[(mx, my)].select(true, false)
                }
                _ => false,
            };
            Luma([if dark { 0 } else { 255 }])
        });
        let path = dir.join("qr.png");
        image.save(&path).unwrap();
        path
    }

    fn error(kind: ErrorKind) -> Event {
        Event::Error {
            area: Area::Crypto,
            request: None,
            kind,
        }
    }

    #[test]
    fn started_shows_qr_and_scanned_shows_qr_scanned() {
        assert_eq!(
            phase_for(&QrVerificationState::Started),
            Some(VerificationPhase::Qr)
        );
        assert_eq!(
            phase_for(&QrVerificationState::Scanned),
            Some(VerificationPhase::QrScanned)
        );
    }

    #[test]
    fn confirmed_and_reciprocated_wait_and_emit_nothing() {
        assert_eq!(phase_for(&QrVerificationState::Confirmed), None);
        assert_eq!(phase_for(&QrVerificationState::Reciprocated), None);
    }

    #[test]
    fn done_shows_done() {
        let state = QrVerificationState::Done {
            verified_devices: vec![],
            verified_identities: vec![],
        };

        assert_eq!(phase_for(&state), Some(VerificationPhase::Done));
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
    fn cancelled_to_phase_mismatched_sas_code_is_mismatched() {
        assert_eq!(
            cancelled_to_phase("The SAS did not match.", false, &CancelCode::MismatchedSas),
            VerificationPhase::Mismatched
        );
    }

    #[test]
    fn cancelled_to_phase_key_mismatch_stays_cancelled() {
        assert_eq!(
            cancelled_to_phase("The keys do not match.", false, &CancelCode::KeyMismatch),
            VerificationPhase::Cancelled {
                reason: "The keys do not match.".to_owned(),
                code: "m.key_mismatch".to_owned(),
                by_us: false,
            }
        );
    }

    #[test]
    fn emit_state_dedupes_equal_phases_and_ends_on_done() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);
        let mut last = None;
        let done = QrVerificationState::Done {
            verified_devices: vec![],
            verified_identities: vec![],
        };

        assert!(!emit_state(
            &ctx,
            &flow(),
            &QrVerificationState::Started,
            &mut last
        ));
        assert!(!emit_state(
            &ctx,
            &flow(),
            &QrVerificationState::Started,
            &mut last
        ));
        assert!(!emit_state(
            &ctx,
            &flow(),
            &QrVerificationState::Scanned,
            &mut last
        ));
        assert!(emit_state(&ctx, &flow(), &done, &mut last));

        let phase = |phase| {
            Event::Crypto(CryptoEvt::VerificationState {
                flow: flow(),
                phase,
            })
        };
        assert_eq!(
            drain(&mut rx),
            vec![
                phase(VerificationPhase::Qr),
                phase(VerificationPhase::QrScanned),
                phase(VerificationPhase::Done),
            ]
        );
    }

    #[test]
    fn client_gone_on_logout_or_another_client() {
        let owner = ident("@alice:localhost", "DEV1");
        let other_device = ident("@alice:localhost", "DEV2");

        assert!(client_gone(None, Some(&owner)));
        assert!(client_gone(Some(&other_device), Some(&owner)));
        assert!(!client_gone(Some(&owner), Some(&owner)));
    }

    #[test]
    fn decode_reads_back_the_payload_of_a_rendered_code() {
        let dir = tempfile::tempdir().unwrap();
        let data = payload();
        let path = qr_png(dir.path(), &data);

        let decoded = decode_qr_image(&path).unwrap();

        assert_eq!(decoded, data);
    }

    #[test]
    fn decode_reports_an_image_without_qr_code() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blank.png");
        GrayImage::from_pixel(64, 64, Luma([255]))
            .save(&path)
            .unwrap();

        assert!(matches!(decode_qr_image(&path), Err(ImageQrError::NoQr)));
    }

    #[test]
    fn missing_file_is_not_found() {
        let missing = Path::new("/nonexistent/lattice-qr-test.png");

        let err = decode_qr_image(missing).unwrap_err();

        assert_eq!(image_error_kind(&err), ErrorKind::NotFound);
    }

    #[test]
    fn decode_refuses_an_image_over_the_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.png");
        // One row, a little over the width limit: cheap to write, refused before decoding.
        GrayImage::from_pixel(8193, 1, Luma([255]))
            .save(&path)
            .unwrap();

        assert!(matches!(
            decode_qr_image(&path),
            Err(ImageQrError::Read(image::ImageError::Limits(_)))
        ));
    }

    #[tokio::test]
    async fn scan_image_reports_a_missing_file_as_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));

        scan_image(flow(), "/nonexistent/qr.png".to_owned(), &ctx).await;

        assert_eq!(drain(&mut rx), vec![error(ErrorKind::NotFound)]);
    }

    #[tokio::test]
    async fn follow_ends_when_the_client_is_logged_out() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let owner = client_ident(&client);
        let (ctx, _rx) = ctx_with_client(dir.path(), Some(client));
        let client_changes = ctx.client_changes();
        ctx.set_client(None);
        let pending = futures_util::stream::pending::<QrVerificationState>();

        let ended = follow(ctx, flow(), client_changes, owner, pending, None);

        tokio::time::timeout(Duration::from_secs(1), ended)
            .await
            .expect("the loop ends on logout");
    }

    #[tokio::test]
    async fn follow_keeps_running_when_the_owner_logs_in_again() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let owner = client_ident(&client);
        let (ctx, _rx) = ctx_with_client(dir.path(), Some(client.clone()));
        let client_changes = ctx.client_changes();
        ctx.set_client(Some(client));
        let pending = futures_util::stream::pending::<QrVerificationState>();

        let ended = follow(ctx, flow(), client_changes, owner, pending, None);

        let outcome = tokio::time::timeout(Duration::from_millis(200), ended).await;
        assert!(
            outcome.is_err(),
            "a login as the owner must not end the loop"
        );
    }

    #[tokio::test]
    async fn qr_commands_fail_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(dir.path(), None);

        show(flow(), &ctx).await;
        scan_bytes(flow(), payload(), &ctx).await;
        scan_image(flow(), "/nonexistent/qr.png".to_owned(), &ctx).await;
        confirm(flow(), &ctx).await;

        assert_eq!(drain(&mut rx), vec![error(ErrorKind::Auth); 4]);
    }

    #[tokio::test]
    async fn qr_commands_report_not_found_for_unknown_flow() {
        let dir = tempfile::tempdir().unwrap();
        let png = qr_png(dir.path(), &payload());
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));

        show(flow(), &ctx).await;
        let after_show = drain(&mut rx);
        scan_bytes(flow(), payload(), &ctx).await;
        let after_scan_bytes = drain(&mut rx);
        scan_image(flow(), png.display().to_string(), &ctx).await;
        let after_scan_image = drain(&mut rx);
        confirm(flow(), &ctx).await;
        let after_confirm = drain(&mut rx);

        assert_eq!(after_show, vec![error(ErrorKind::NotFound)]);
        assert_eq!(after_scan_bytes, vec![error(ErrorKind::NotFound)]);
        assert_eq!(after_scan_image, vec![error(ErrorKind::NotFound)]);
        assert_eq!(after_confirm, vec![error(ErrorKind::NotFound)]);
    }

    #[tokio::test]
    async fn qr_commands_report_invalid_user_id() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let bad = VerificationFlow {
            user: crate::api::UserId::from("not a user"),
            flow_id: "$flow".to_owned(),
        };

        show(bad.clone(), &ctx).await;
        scan_bytes(bad.clone(), payload(), &ctx).await;
        scan_image(bad.clone(), "/nonexistent/qr.png".to_owned(), &ctx).await;
        confirm(bad, &ctx).await;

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

    #[tokio::test]
    async fn scan_bytes_rejects_a_payload_that_is_not_a_verification_code() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));

        scan_bytes(flow(), b"https://matrix.to/#/@bob:localhost".to_vec(), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![error(ErrorKind::Other(
                "not a verification QR code".to_owned()
            ))]
        );
    }

    #[tokio::test]
    async fn scan_image_reports_an_image_without_qr_code() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blank.png");
        GrayImage::from_pixel(64, 64, Luma([255]))
            .save(&path)
            .unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));

        scan_image(flow(), path.display().to_string(), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![error(ErrorKind::Other(
                "no QR code in the image".to_owned()
            ))]
        );
    }
}
