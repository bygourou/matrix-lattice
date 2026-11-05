//! Query of the local index (4.11b).

use super::{LocalPage, SearchError};
use crate::api::search::SearchScope;
use crate::ctx::CoreCtx;

/// One page of local hits, `limit` at most, starting at `offset` (hits of this source only).
pub(super) async fn search(
    _ctx: &CoreCtx,
    _query: &str,
    _scope: &SearchScope,
    _offset: usize,
    _limit: usize,
    _context: u8,
) -> Result<LocalPage, SearchError> {
    Ok(LocalPage::default())
}
