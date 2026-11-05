//! QR verification (4.5): show our code, scan theirs (bytes or image file), confirm.

use matrix_sdk::encryption::verification::QrVerification;

use crate::api::crypto::VerificationFlow;
use crate::ctx::CoreCtx;

/// Called by `verification.rs` when a request transitions to QR: follows the QR state and
/// emits `VerificationState` (`Qr`, `QrScanned`, `Done`, `Cancelled`). Spawns and returns.
pub(super) fn track(_ctx: &CoreCtx, _flow: VerificationFlow, _qr: QrVerification) {}

/// Handles `CryptoCmd::ShowQr`.
pub(super) async fn show(_flow: VerificationFlow, _ctx: &CoreCtx) {}

/// Handles `CryptoCmd::ScanQrBytes`.
pub(super) async fn scan_bytes(_flow: VerificationFlow, _data: Vec<u8>, _ctx: &CoreCtx) {}

/// Handles `CryptoCmd::ScanQrImage`.
pub(super) async fn scan_image(_flow: VerificationFlow, _path: String, _ctx: &CoreCtx) {}

/// Handles `CryptoCmd::ConfirmQr`.
pub(super) async fn confirm(_flow: VerificationFlow, _ctx: &CoreCtx) {}
