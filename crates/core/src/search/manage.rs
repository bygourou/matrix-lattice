//! Index stats and deletion (4.11b).

use crate::api::RequestId;
use crate::ctx::CoreCtx;

/// Handles `SearchCmd::GetIndexStats`.
pub(super) async fn stats(_request: RequestId, _ctx: &CoreCtx) {}

/// Handles `SearchCmd::DeleteIndex`.
pub(super) async fn delete(_request: RequestId, _ctx: &CoreCtx) {}
