//! Recovery setup (4.2). Stub: the implementer replaces it.

use crate::api::RequestId;
use crate::api::crypto::SecretString;
use crate::ctx::CoreCtx;

/// Handles `CryptoCmd::EnableRecovery`.
pub(super) async fn enable(request: RequestId, passphrase: Option<SecretString>, ctx: &CoreCtx) {
    let _ = (request, passphrase, ctx);
}

/// Handles `CryptoCmd::ChangeRecoveryKey`.
pub(super) async fn change_key(
    request: RequestId,
    passphrase: Option<SecretString>,
    ctx: &CoreCtx,
) {
    let _ = (request, passphrase, ctx);
}

/// Handles `CryptoCmd::DisableRecovery`.
pub(super) async fn disable(request: RequestId, ctx: &CoreCtx) {
    let _ = (request, ctx);
}
