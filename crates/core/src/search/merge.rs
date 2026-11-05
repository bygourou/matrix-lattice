//! `SearchCmd::Search` (4.12): merges the local index and the server, one opaque page token.

use super::server;
use crate::api::RequestId;
use crate::api::search::SearchScope;
use crate::ctx::CoreCtx;

/// Handles `SearchCmd::Search`: local page (when the `search-index` feature is built), server
/// page, merged without duplicates (`local::search` and `server::search` are the sources).
pub(super) async fn search(
    _request: RequestId,
    query: String,
    scope: SearchScope,
    page: Option<String>,
    context: u8,
    ctx: &CoreCtx,
) {
    // Stub: the 4.12 task replaces this with the real merge.
    #[cfg(feature = "search-index")]
    if let Ok(local) = super::local::search(ctx, &query, &scope, 0, 20, context).await {
        tracing::debug!(
            hits = local.hits.len(),
            more = local.next_offset.is_some(),
            "local search"
        );
    }
    if let Ok(server) = server::search(ctx, &query, &scope, page.as_deref(), context).await {
        tracing::debug!(
            hits = server.hits.len(),
            more = server.next_token.is_some(),
            "server search"
        );
    }
}
