//! 2.8 Room directory (stub, W2.8 fills it).

use crate::api::RequestId;
use crate::ctx::CoreCtx;

/// Searches the public directory; answers `RoomsEvt::DirectoryPage`.
pub(super) async fn search(
    _request: RequestId,
    _server: Option<String>,
    _term: String,
    _since: Option<String>,
    _limit: u32,
    _ctx: &CoreCtx,
) {
}
