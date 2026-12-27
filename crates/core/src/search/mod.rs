//! Search area (W4). The handler only dispatches; features live in sibling files.
//! The local encrypted index needs the `search-index` feature; without it only the server
//! search runs and the index commands answer "disabled".

mod error;
mod lookup;
mod merge;
mod names;
pub(crate) mod resolve;
mod server;

#[cfg(feature = "search-index")]
mod crawler;
#[cfg(feature = "search-index")]
mod filtered;
#[cfg(feature = "search-index")]
mod local;
#[cfg(feature = "search-index")]
mod manage;
#[cfg(feature = "search-index")]
mod store;

pub use error::SearchError;
#[cfg(feature = "search-index")]
pub use store::index_store;

/// The directory holding one index directory per account, in the data dir. Known to every build:
/// the erase of the accounts removes it even when this one has no index.
pub(crate) fn root_dir(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("search")
}

/// Keyring key of the index password of `user_id`.
pub(crate) fn password_key(user_id: &str) -> String {
    format!("search-index:{user_id}")
}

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
    people: lookup::People,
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
                filters,
            } if filters.is_empty() => {
                merge::search(request, query, scope, page, context, ctx).await;
            }
            #[cfg(feature = "search-index")]
            SearchCmd::Search {
                request,
                query,
                scope,
                page,
                filters,
                ..
            } => {
                if self.crawler.is_on() {
                    filtered::answer(request, &query, &scope, &filters, page.as_deref(), ctx).await;
                } else {
                    ctx.emit(Event::Search(SearchEvt::NoIndex {
                        request,
                        available: true,
                    }));
                }
            }
            #[cfg(not(feature = "search-index"))]
            SearchCmd::Search { request, .. } => ctx.emit(Event::Search(SearchEvt::NoIndex {
                request,
                available: false,
            })),
            SearchCmd::FindFilter {
                request,
                lookup,
                text,
                scope,
            } => lookup::find(&self.people, request, lookup, text, scope, ctx).await,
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

#[cfg(all(test, not(feature = "search-index")))]
mod tests {
    use super::*;
    use crate::api::RequestId;
    use crate::api::search::{HasKind, SearchFilters, SearchScope};

    #[tokio::test]
    async fn filters_say_that_this_build_has_no_index() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = tokio::sync::broadcast::channel(16);
        let ctx = CoreCtx::new(crate::test_util::test_config(dir.path()), events);
        let request = RequestId::next();
        let cmd = SearchCmd::Search {
            request,
            query: "lunch".to_owned(),
            scope: SearchScope::AllRooms,
            page: None,
            context: 1,
            filters: SearchFilters {
                has: vec![HasKind::Image],
                ..SearchFilters::default()
            },
        };

        SearchHandler::default().handle(cmd, &ctx).await;

        assert_eq!(
            rx.try_recv().ok(),
            Some(Event::Search(SearchEvt::NoIndex {
                request,
                available: false,
            }))
        );
    }
}
