//! Recovery restore (4.3). Stub: the implementer replaces it.

use crate::api::RequestId;
use crate::api::crypto::SecretString;
use crate::ctx::CoreCtx;

/// Handles `CryptoCmd::RecoverWithKey`.
pub(super) async fn recover(request: RequestId, key: SecretString, ctx: &CoreCtx) {
    let _ = (request, key, ctx);
}
