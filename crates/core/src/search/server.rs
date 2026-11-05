//! Server-side search, `POST /search` (4.12): unencrypted rooms only.

use super::{SearchError, ServerPage};
use crate::api::search::SearchScope;
use crate::ctx::CoreCtx;

/// One page of server hits; `token` is the previous page's `next_token`.
pub(super) async fn search(
    _ctx: &CoreCtx,
    _query: &str,
    _scope: &SearchScope,
    _token: Option<&str>,
    _context: u8,
) -> Result<ServerPage, SearchError> {
    Ok(ServerPage::default())
}
