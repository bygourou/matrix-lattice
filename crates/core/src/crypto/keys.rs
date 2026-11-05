//! Room key export and import (4.9): encrypted key file with a passphrase.

use crate::api::RequestId;
use crate::api::crypto::SecretString;
use crate::ctx::CoreCtx;

/// Handles `CryptoCmd::ExportRoomKeys`.
pub(super) async fn export(
    _request: RequestId,
    _path: String,
    _passphrase: SecretString,
    _ctx: &CoreCtx,
) {
}

/// Handles `CryptoCmd::ImportRoomKeys`.
pub(super) async fn import(
    _request: RequestId,
    _path: String,
    _passphrase: SecretString,
    _ctx: &CoreCtx,
) {
}
