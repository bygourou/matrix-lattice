//! History crawler and index status (4.11a): back-paginates joined rooms so old messages get
//! indexed; live events are indexed by the SDK once the event cache is subscribed.

use crate::event_cache_ext::RoomEventCacheExt as _;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::event_cache::{EventCacheError, RoomEventCache};
use matrix_sdk::{Client, Room};
use tokio::sync::watch;

use super::SearchError;
use crate::api::search::IndexState;
use crate::api::{Area, Event, SearchEvt};
use crate::ctx::CoreCtx;

/// Abort key of the crawler task.
const CRAWLER_TASK: &str = "search.crawler";
/// Abort key of the task forwarding the status to the UI.
const STATUS_TASK: &str = "search.status";
/// Events requested per back-pagination batch.
const BATCH_SIZE: u16 = 50;
/// Events loaded per room at most: older history stays out of the index.
const MAX_EVENTS_PER_ROOM: usize = 2000;
/// Pause between two batches, so the UI keeps its frame rate.
const BATCH_PAUSE: Duration = Duration::from_millis(100);
/// Longest wait for one back-pagination batch: a stalled room is skipped instead of holding up
/// the whole crawl.
const BATCH_TIMEOUT: Duration = Duration::from_secs(30);

/// Crawler state shared by the commands (a field of the handler, never a static).
#[derive(Debug)]
pub(super) struct State {
    /// The index status. Shared with the crawler task, which updates it.
    status: Arc<watch::Sender<IndexState>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            status: Arc::new(watch::Sender::new(IndexState::Disabled)),
        }
    }
}

impl State {
    /// Whether indexing is switched on.
    pub(super) fn is_on(&self) -> bool {
        *self.status.borrow() != IndexState::Disabled
    }
}

/// Handles `SearchCmd::SetIndexing`.
pub(super) async fn set_indexing(state: &State, enabled: bool, ctx: &CoreCtx) {
    if !enabled {
        ctx.abort_task(CRAWLER_TASK);
        state.status.send_replace(IndexState::Disabled);
        return;
    }
    // Read the client through the receiver the crawler keeps: a later change ends the crawl.
    let mut changes = ctx.client_changes();
    let client = changes.borrow_and_update().clone();
    let Some(client) = client else {
        ctx.error(Area::Search, None, SearchError::NoClient.kind());
        return;
    };
    // matrix-sdk 0.20 runs the event cache from the client's creation; it is only missing on a
    // client built without it, which Lattice never does.
    if client.event_cache().is_none() {
        tracing::warn!("event cache unavailable, the search index will not fill");
        ctx.error(Area::Search, None, SearchError::NoClient.kind());
        return;
    }
    let task = tokio::spawn(run(client, Arc::clone(&state.status), changes));
    ctx.replace_task(CRAWLER_TASK, task.abort_handle());
}

/// Handles `SearchCmd::WatchIndex`: emits the current status, then each change.
pub(super) async fn watch(state: &State, ctx: &CoreCtx) {
    let mut status = state.status.subscribe();
    let forward = ctx.clone();
    let task = tokio::spawn(async move {
        loop {
            let current = *status.borrow_and_update();
            forward.emit(Event::Search(SearchEvt::IndexStatus(current)));
            if status.changed().await.is_err() {
                return;
            }
        }
    });
    ctx.replace_task(STATUS_TASK, task.abort_handle());
}

/// Crawls the history, then stays until the client changes: the status is `Idle` meanwhile.
/// A client change (logout, another login) ends the task and resets the status to `Disabled`.
async fn run(
    client: Client,
    status: Arc<watch::Sender<IndexState>>,
    mut changes: watch::Receiver<Option<Client>>,
) {
    let crawled = tokio::select! {
        () = crawl(&client, &status) => true,
        _ = changes.changed() => false,
    };
    if crawled {
        let _ = changes.changed().await;
    }
    status.send_replace(IndexState::Disabled);
}

/// Back-paginates every room joined now, one after the other, and reports each room done.
async fn crawl(client: &Client, status: &watch::Sender<IndexState>) {
    let rooms = client.joined_rooms();
    let total = rooms.len();
    status.send_replace(crawling(0, total));
    for (index, room) in rooms.iter().enumerate() {
        if let Err(err) = crawl_room(client, room).await {
            tracing::warn!(
                room = %room.room_id(),
                error = %err,
                "history crawl skipped the room"
            );
        }
        status.send_replace(crawling(index + 1, total));
    }
    status.send_replace(IndexState::Idle);
}

/// Loads the older history of one room, in batches, until its start or the cap, then indexes
/// the events the room cache holds. A batch that takes longer than [`BATCH_TIMEOUT`] skips the
/// rest of the room's history.
async fn crawl_room(client: &Client, room: &Room) -> Result<(), EventCacheError> {
    // The handles keep the room's event cache alive for the whole crawl.
    let (cache, _drop_handles) = room.event_cache().await?;
    let paged = page_history(room, &cache).await;
    // Whatever the paging gave: events cached before the SDK indexer listened, or whose update
    // it missed, would never be indexed otherwise (it only indexes updates).
    index_cached(client, room, &cache).await;
    paged
}

/// Back-paginates `room` until its start or the cap.
async fn page_history(room: &Room, cache: &RoomEventCache) -> Result<(), EventCacheError> {
    let pagination = cache.pagination();
    let mut loaded = 0;
    loop {
        let Some(batch) = bounded(pagination.run_backwards_until(BATCH_SIZE)).await else {
            tracing::warn!(
                room = %room.room_id(),
                "history batch timed out, the room is skipped"
            );
            return Ok(());
        };
        let outcome = batch?;
        loaded += outcome.events.len();
        if !keep_paging(loaded, outcome.reached_start) {
            return Ok(());
        }
        tokio::time::sleep(BATCH_PAUSE).await;
    }
}

/// Gives the SDK indexer every event of the room cache. It skips the ones already indexed, so
/// running it again is harmless. A failure is logged, the crawl goes on.
async fn index_cached(client: &Client, room: &Room, cache: &RoomEventCache) {
    let events = match cache.events().await {
        Ok(events) => events,
        Err(err) => {
            tracing::warn!(room = %room.room_id(), error = %err, "cached events not read, not indexed");
            return;
        }
    };
    if events.is_empty() {
        return;
    }
    let rules = room.clone_info().room_version_rules_or_default().redaction;
    let mut index = client.search_index().lock().await;
    if let Err(err) = index
        .bulk_handle_timeline_event(events.into_iter(), cache, room.room_id(), &rules)
        .await
    {
        tracing::warn!(room = %room.room_id(), error = %err, "cached events not indexed");
    }
}

/// Runs the crawl of one room (tests only).
#[cfg(test)]
pub(super) async fn crawl_room_for_test(client: &Client, room: &Room) {
    crawl_room(client, room).await.unwrap();
}

/// Runs `batch` for at most [`BATCH_TIMEOUT`]: `None` when it did not finish in time.
async fn bounded<T>(batch: impl Future<Output = T>) -> Option<T> {
    tokio::time::timeout(BATCH_TIMEOUT, batch).await.ok()
}

/// Whether a room's crawl goes on after a batch: until the start of its timeline or the cap.
fn keep_paging(loaded: usize, reached_start: bool) -> bool {
    !reached_start && loaded < MAX_EVENTS_PER_ROOM
}

/// The status while `done` of `total` rooms are crawled.
fn crawling(done: usize, total: usize) -> IndexState {
    IndexState::Crawling {
        rooms_done: u64::try_from(done).unwrap_or(u64::MAX),
        rooms_total: u64::try_from(total).unwrap_or(u64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::{ErrorKind, Event};
    use crate::test_util::{self, await_event};

    /// A core without client, and the receiver of its events.
    fn new_core(dir: &std::path::Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(test_util::test_config(dir), events), rx)
    }

    /// Waits for the first status event matching `wanted`.
    async fn await_index_status(rx: &mut broadcast::Receiver<Event>, wanted: IndexState) -> bool {
        let got = await_event(
            rx,
            Duration::from_secs(5),
            |evt| matches!(evt, Event::Search(SearchEvt::IndexStatus(state)) if *state == wanted),
        )
        .await;
        got.is_some()
    }

    #[test]
    fn keep_paging_stops_at_start_or_cap() {
        assert!(keep_paging(0, false));
        assert!(!keep_paging(10, true));
        assert!(keep_paging(MAX_EVENTS_PER_ROOM - 1, false));
        assert!(!keep_paging(MAX_EVENTS_PER_ROOM, false));
    }

    #[tokio::test(start_paused = true)]
    async fn bounded_gives_up_on_a_batch_that_never_ends() {
        let started = tokio::time::Instant::now();

        let got: Option<()> = bounded(std::future::pending()).await;

        assert_eq!(got, None);
        assert_eq!(started.elapsed(), BATCH_TIMEOUT);
    }

    #[tokio::test(start_paused = true)]
    async fn bounded_keeps_a_batch_that_ends_in_time() {
        let got = bounded(async {
            tokio::time::sleep(BATCH_TIMEOUT - Duration::from_secs(1)).await;
            7
        })
        .await;

        assert_eq!(got, Some(7));
    }

    #[test]
    fn crawling_reports_room_counts() {
        assert_eq!(
            crawling(2, 5),
            IndexState::Crawling {
                rooms_done: 2,
                rooms_total: 5
            }
        );
    }

    #[tokio::test]
    async fn set_indexing_without_client_is_auth_error() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_core(dir.path());

        set_indexing(&State::default(), true, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { .. })
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Search,
                request: None,
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn watch_emits_disabled_first_when_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_core(dir.path());

        watch(&State::default(), &ctx).await;

        assert!(await_index_status(&mut rx, IndexState::Disabled).await);
    }

    #[tokio::test]
    async fn set_indexing_off_resets_status_to_disabled() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_core(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let state = State::default();
        watch(&state, &ctx).await;

        set_indexing(&state, true, &ctx).await;
        assert!(
            await_index_status(&mut rx, IndexState::Idle).await,
            "no Idle"
        );
        set_indexing(&state, false, &ctx).await;

        assert_eq!(*state.status.borrow(), IndexState::Disabled);
    }

    #[tokio::test]
    async fn set_indexing_on_without_rooms_reaches_idle() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_core(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let state = State::default();
        watch(&state, &ctx).await;

        set_indexing(&state, true, &ctx).await;

        assert!(
            await_index_status(&mut rx, IndexState::Idle).await,
            "no Idle"
        );
    }
}
