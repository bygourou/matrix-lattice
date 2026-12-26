//! Search area (W4). The handler only dispatches; features live in sibling files.
//! The local encrypted index needs the `search-index` feature; without it only the server
//! search runs and the index commands answer "disabled".

mod error;
mod merge;
mod names;
pub(crate) mod resolve;
mod server;

#[cfg(feature = "search-index")]
mod crawler;
#[cfg(feature = "search-index")]
mod local;
#[cfg(feature = "search-index")]
mod manage;
#[cfg(feature = "search-index")]
mod store;

pub use error::SearchError;
#[cfg(feature = "search-index")]
pub use store::index_store;

use crate::api::search::{IndexState, IndexStats, SearchHit};
use crate::api::{Event, SearchCmd, SearchEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// One page of hits of one source, and where the next page starts.
#[cfg(feature = "search-index")]
#[derive(Debug, Default)]
pub(crate) struct LocalPage {
    /// The hits, best first.
    pub hits: Vec<SearchHit>,
    /// Offset of the next page, `None` at the end.
    pub next_offset: Option<usize>,
}

/// One page of server hits, and the token of the next page.
#[derive(Debug, Default)]
pub(crate) struct ServerPage {
    /// The hits, in server order.
    pub hits: Vec<SearchHit>,
    /// The server's `next_batch`, `None` at the end.
    pub next_token: Option<String>,
}

/// Handles [`SearchCmd`].
#[derive(Debug, Default)]
pub struct SearchHandler {
    #[cfg(feature = "search-index")]
    crawler: crawler::State,
}

impl AreaHandler for SearchHandler {
    type Cmd = SearchCmd;

    async fn handle(&self, cmd: SearchCmd, ctx: &CoreCtx) {
        match cmd {
            SearchCmd::Ping { request } => ctx.emit(Event::Search(SearchEvt::Pong { request })),
            SearchCmd::Search {
                request,
                query,
                scope,
                page,
                context,
            } => merge::search(request, query, scope, page, context, ctx).await,
            #[cfg(feature = "search-index")]
            SearchCmd::SetIndexing { enabled } => {
                crawler::set_indexing(&self.crawler, enabled, ctx).await;
            }
            #[cfg(feature = "search-index")]
            SearchCmd::WatchIndex => crawler::watch(&self.crawler, ctx).await,
            #[cfg(feature = "search-index")]
            SearchCmd::GetIndexStats { request } => manage::stats(request, ctx).await,
            #[cfg(feature = "search-index")]
            SearchCmd::DeleteIndex { request } => manage::delete(request, ctx).await,
            #[cfg(not(feature = "search-index"))]
            SearchCmd::SetIndexing { .. } | SearchCmd::WatchIndex => {
                ctx.emit(Event::Search(SearchEvt::IndexStatus(IndexState::Disabled)));
            }
            #[cfg(not(feature = "search-index"))]
            SearchCmd::GetIndexStats { request } => {
                ctx.emit(Event::Search(SearchEvt::IndexStats {
                    request,
                    stats: IndexStats {
                        rooms: 0,
                        size_bytes: 0,
                    },
                }))
            }
            #[cfg(not(feature = "search-index"))]
            SearchCmd::DeleteIndex { request } => {
                ctx.emit(Event::Search(SearchEvt::IndexDeleted {
                    request,
                    restart_required: false,
                }))
            }
        }
    }
}

// Keep the contract types used by the feature-gated handlers in scope for both builds.
#[cfg(feature = "search-index")]
const _: fn() = || {
    let _ = (
        IndexState::Disabled,
        IndexStats {
            rooms: 0,
            size_bytes: 0,
        },
    );
};
