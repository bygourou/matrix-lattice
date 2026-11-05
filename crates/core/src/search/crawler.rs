//! History crawler and index status (4.11a): back-paginates joined rooms so old messages get
//! indexed; live events are indexed by the SDK once the event cache is subscribed.

use crate::ctx::CoreCtx;

/// Handles `SearchCmd::SetIndexing`.
pub(super) async fn set_indexing(_enabled: bool, _ctx: &CoreCtx) {}

/// Handles `SearchCmd::WatchIndex`.
pub(super) async fn watch(_ctx: &CoreCtx) {}
