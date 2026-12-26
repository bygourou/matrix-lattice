//! The room list pipeline shared by both sync backends (R2a of `plan/legacy-sync.md`).
//!
//! [`RoomFeed`] reproduces what the SDK's `RoomList::entries_with_dynamic_adapters`
//! does, without `RoomListService` (and therefore without sliding sync): the
//! client's rooms stream plus room-info notable updates as `Set` diffs, then the
//! caller's filter, then the SDK's sorters in the same order the SDK uses
//! (latest event, recency, name), then a page limit. It returns the same stream
//! type, so the room list producer can swap the SDK list for this feed unchanged.
//!
//! Two differences from `RoomListService`, both forced by the local-only data:
//! paging is counted on the local (filtered) rooms instead of the server's room
//! count, and there is no loading state (the producer derives `RoomListLoaded`
//! from the sync backend's first response instead).
//!
//! The pipeline runs in a task spawned by [`RoomFeed::new`], so `new` must be
//! called from inside a tokio runtime. The stream yields nothing until
//! [`RoomFeed::set_filter`] is called once; every `set_filter` restarts the
//! pipeline and yields a `VectorDiff::Reset` first, exactly like the SDK.
//! Dropping the stream ends the task.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use eyeball_im::{Vector, VectorDiff};
use eyeball_im_util::vector::VectorObserverExt;
use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk_base::{RoomInfoNotableUpdate, RoomInfoNotableUpdateReasons};
use matrix_sdk_ui::room_list_service::RoomListItem;
use matrix_sdk_ui::room_list_service::filters::BoxedFilterFn;
use matrix_sdk_ui::room_list_service::sorters::{
    new_sorter_latest_event, new_sorter_lexicographic, new_sorter_name, new_sorter_recency,
};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc, watch};
use tracing::{error, trace};

/// Rooms shown per page: the initial window, then one page per
/// [`RoomFeed::add_one_page`]. The same size the producer gave
/// `RoomList::entries_with_dynamic_adapters`.
pub const PAGE_SIZE: usize = 50;

/// The controller of a room list feed: the filter and the page window.
///
/// Mirrors `RoomListDynamicEntriesController`: [`set_filter`](Self::set_filter)
/// restarts the stream with a `VectorDiff::Reset`, [`add_one_page`](Self::add_one_page)
/// shows one page more and [`reset_to_one_page`](Self::reset_to_one_page) goes
/// back to the first page.
pub struct RoomFeed {
    /// Filter commands for the pipeline task. The task holds a clone too, so the
    /// channel stays open (and the stream keeps running) after this controller
    /// is dropped, like the SDK's cell.
    filter_tx: mpsc::UnboundedSender<BoxedFilterFn>,
    /// The current page limit, shared with the pipeline task.
    limit_tx: watch::Sender<usize>,
    /// How many rooms pass the current filter, as last reported by the task.
    /// `add_one_page` grows the limit only while it is below this count, the
    /// local counterpart of the SDK's server room count. `usize::MAX` while the
    /// count for the latest filter is not known yet (before the first pipeline
    /// runs, and between `set_filter` and the restarted pipeline reporting): a
    /// page asked for in that window grows the limit instead of being judged
    /// against the previous filter's count and lost.
    total: Arc<AtomicUsize>,
    /// The rooms to check again under the current filter, see [`RoomFeed::check_again`].
    again_tx: broadcast::Sender<OwnedRoomId>,
}

/// How many rooms can wait to be checked again. A user opens rooms one by one, and few rooms have
/// unread threads.
const AGAIN_CAPACITY: usize = 1024;

impl RoomFeed {
    /// Builds the feed over `client`'s rooms and its stream of room list diffs.
    ///
    /// Must be called from inside a tokio runtime: the pipeline runs in a task
    /// held by the returned stream. The stream yields nothing until
    /// [`set_filter`](Self::set_filter) is called.
    pub fn new(
        client: &Client,
    ) -> (
        Self,
        impl Stream<Item = Vec<VectorDiff<RoomListItem>>> + Send + 'static,
    ) {
        let (filter_tx, filter_rx) = mpsc::unbounded_channel::<BoxedFilterFn>();
        let (limit_tx, _) = watch::channel(PAGE_SIZE);
        let total = Arc::new(AtomicUsize::new(usize::MAX));
        let (out_tx, out_rx) = mpsc::unbounded_channel::<Vec<VectorDiff<RoomListItem>>>();
        let controller = Self {
            filter_tx: filter_tx.clone(),
            limit_tx: limit_tx.clone(),
            total: Arc::clone(&total),
            again_tx: broadcast::Sender::new(AGAIN_CAPACITY),
        };
        let again = controller.again_tx.clone();
        let client = client.clone();
        tokio::spawn(async move {
            run(client, filter_rx, filter_tx, limit_tx, total, again, out_tx).await;
        });
        let stream = futures_util::stream::unfold(out_rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        });
        (controller, stream)
    }

    /// Sets the filter: the stream restarts, yielding a `VectorDiff::Reset` with
    /// the rooms passing `filter`, followed by updates under that filter.
    ///
    /// Returns `false` when the associated stream has been dropped.
    pub fn set_filter(&self, filter: BoxedFilterFn) -> bool {
        // The count of the previous filter no longer describes the list being
        // built; mark it unknown until the restarted pipeline reports.
        self.total.store(usize::MAX, Ordering::SeqCst);
        self.filter_tx.send(filter).is_ok()
    }

    /// Checks `rooms` again under the current filter, for a filter that reads something else than the
    /// room. Each one joins, stays in or leaves the list by a diff: the list is not sent again.
    pub fn check_again(&self, rooms: Vec<OwnedRoomId>) {
        for room in rooms {
            // Without a pipeline there is nothing to correct: the next one checks every room.
            let _ = self.again_tx.send(room);
        }
    }

    /// Shows one page (`PAGE_SIZE`) more rooms, counted on the local rooms: the
    /// limit grows by one page while it is below the number of rooms passing
    /// the current filter (or while that number is not known yet, see the
    /// `total` field).
    pub fn add_one_page(&self) {
        let limit = *self.limit_tx.borrow();
        if limit < self.total.load(Ordering::SeqCst) {
            self.limit_tx.send_replace(limit + PAGE_SIZE);
        }
    }

    /// Forgets the extra pages and shows only the first page again.
    // Part of the controller surface mirroring the SDK's, covered by the feed
    // tests; the producer has no reset-to-one-page path (a filter change keeps
    // the current limit, like the SDK).
    #[allow(dead_code)]
    pub fn reset_to_one_page(&self) {
        self.limit_tx.send_replace(PAGE_SIZE);
    }
}

/// The pipeline task: waits for a filter, runs the adapters under it, and
/// restarts when the filter changes. Ends when the output stream is dropped.
async fn run(
    client: Client,
    mut filter_rx: mpsc::UnboundedReceiver<BoxedFilterFn>,
    filter_keepalive: mpsc::UnboundedSender<BoxedFilterFn>,
    limit_tx: watch::Sender<usize>,
    total: Arc<AtomicUsize>,
    again: broadcast::Sender<OwnedRoomId>,
    out_tx: mpsc::UnboundedSender<Vec<VectorDiff<RoomListItem>>>,
) {
    // Held for the task's whole life: dropping the controller must not close
    // the filter channel under a live stream.
    let _filter_keepalive = filter_keepalive;
    let filter = tokio::select! {
        biased;
        cmd = filter_rx.recv() => match cmd {
            Some(filter) => filter,
            // Unreachable while the keepalive above is held; end the task.
            None => return,
        },
        _ = out_tx.closed() => return,
    };
    let mut current = Some(filter);
    while let Some(filter) = current {
        current = pipeline(
            &client,
            &mut filter_rx,
            filter,
            &limit_tx,
            &total,
            &again,
            &out_tx,
        )
        .await;
    }
}

/// Runs one filter's pipeline: yields the `Reset` batch, then every adapter
/// batch, until the filter changes (returns the new filter), the stream is
/// dropped or the source ends and waits for the next filter (also the new
/// filter). Returns `None` only when the stream was dropped.
async fn pipeline(
    client: &Client,
    filter_rx: &mut mpsc::UnboundedReceiver<BoxedFilterFn>,
    filter: BoxedFilterFn,
    limit_tx: &watch::Sender<usize>,
    total: &Arc<AtomicUsize>,
    again: &broadcast::Sender<OwnedRoomId>,
    out_tx: &mpsc::UnboundedSender<Vec<VectorDiff<RoomListItem>>>,
) -> Option<BoxedFilterFn> {
    // Subscribed before the filter runs, so a room to check again meanwhile is not missed.
    let again = again.subscribe();
    let (raw_values, raw_stream) = client.rooms_stream();
    let values: Vector<RoomListItem> = raw_values.into_iter().map(RoomListItem::from).collect();
    let merged = merged_stream(
        values.clone(),
        raw_stream,
        client.room_info_notable_update_receiver(),
        again,
    );
    let (sorted_values, sorted) =
        (values, merged)
            .filter(filter)
            .sort_by(new_sorter_lexicographic(vec![
                // Sort by latest event's kind, i.e. put the rooms with a **local** latest event first.
                Box::new(new_sorter_latest_event()),
                // Sort rooms by their recency (either by looking
                // at their latest event's timestamp, or their `recency_stamp`).
                Box::new(new_sorter_recency()),
                // Finally, sort by name.
                Box::new(new_sorter_name()),
            ]));
    total.store(sorted_values.len(), Ordering::SeqCst);
    // Keep the filtered count current for `add_one_page`, by applying the
    // sorted batches to a shadow of the filtered list as they pass through.
    let mut shadow: Vector<RoomListItem> = sorted_values.clone();
    let counted_total = Arc::clone(total);
    let sorted = sorted.inspect(move |batch: &Vec<VectorDiff<RoomListItem>>| {
        for diff in batch {
            diff.clone().apply(&mut shadow);
        }
        counted_total.store(shadow.len(), Ordering::SeqCst);
    });
    let limit_rx = limit_tx.subscribe();
    let initial_limit = *limit_rx.borrow();
    let (values, mut stream) = (sorted_values, sorted)
        .dynamic_head_with_initial_value(initial_limit, limit_stream(limit_rx));

    if out_tx.send(vec![VectorDiff::Reset { values }]).is_err() {
        return None;
    }
    // Once the source ends, only a new filter (or a dropped stream) restarts
    // the pipeline, like the SDK's `switch`.
    let mut ended = false;
    loop {
        tokio::select! {
            biased;
            cmd = filter_rx.recv() => return cmd,
            _ = out_tx.closed() => return None,
            batch = stream.next(), if !ended => {
                match batch {
                    Some(batch) => {
                        if out_tx.send(batch).is_err() {
                            return None;
                        }
                    }
                    None => ended = true,
                }
            }
        }
    }
}

/// The stream of limits for the page head: every later value of the watch.
fn limit_stream(rx: watch::Receiver<usize>) -> std::pin::Pin<Box<dyn Stream<Item = usize> + Send>> {
    Box::pin(futures_util::stream::unfold(rx, |mut rx| async move {
        match rx.changed().await {
            Ok(()) => {
                let value = *rx.borrow_and_update();
                Some((value, rx))
            }
            Err(_) => None,
        }
    }))
}

/// Remembers the current state of the unfiltered room list, so it knows where
/// all rooms are. When a notable room-info update arrives (except a
/// recency-stamp-only one), a `Set` diff for that room is inserted.
///
/// This is the SDK's `merge_stream_and_receiver` with one adaptation: the
/// refreshed item is rebuilt with `RoomListItem::from`, which recomputes the
/// cached sorter data from the room, because the SDK's in-place refresh is not
/// public.
fn merged_stream<'a>(
    current_values: Vector<RoomListItem>,
    raw_stream: impl Stream<Item = Vec<VectorDiff<matrix_sdk::Room>>> + Send + 'a,
    notable: broadcast::Receiver<RoomInfoNotableUpdate>,
    again: broadcast::Receiver<OwnedRoomId>,
) -> std::pin::Pin<Box<dyn Stream<Item = Vec<VectorDiff<RoomListItem>>> + Send + 'a>> {
    struct State<'a> {
        raw: std::pin::Pin<Box<dyn Stream<Item = Vec<VectorDiff<matrix_sdk::Room>>> + Send + 'a>>,
        notable: broadcast::Receiver<RoomInfoNotableUpdate>,
        again: broadcast::Receiver<OwnedRoomId>,
        current: Vector<RoomListItem>,
    }

    impl State<'_> {
        /// The diff that makes the adapters read `id` again, `None` for an unknown room.
        fn refresh(&self, id: &RoomId) -> Option<Vec<VectorDiff<RoomListItem>>> {
            let index = self.current.iter().position(|room| room.room_id() == id)?;
            let value = RoomListItem::from(self.current[index].clone().into_inner());
            Some(vec![VectorDiff::Set { index, value }])
        }
    }
    Box::pin(futures_util::stream::unfold(
        State {
            raw: Box::pin(raw_stream),
            notable,
            again,
            current: current_values,
        },
        |mut state| async move {
            loop {
                tokio::select! {
                    // Give priority to updates from the rooms stream, as they
                    // necessarily trigger a refresh of the rooms.
                    biased;
                    diffs = state.raw.next() => {
                        match diffs {
                            Some(diffs) => {
                                let diffs = diffs
                                    .into_iter()
                                    .map(|diff| diff.map(RoomListItem::from))
                                    .collect::<Vec<_>>();
                                for diff in &diffs {
                                    diff.clone().apply(&mut state.current);
                                }
                                return Some((diffs, state));
                            }
                            None => return None,
                        }
                    }
                    update = state.notable.recv() => {
                        match update {
                            Ok(update) => {
                                // A recency-stamp-only update must not trigger
                                // the list: the recency sorter already reads
                                // the stamp, and the SDK drops exactly this case.
                                if update.reasons == RoomInfoNotableUpdateReasons::RECENCY_STAMP {
                                    continue;
                                }
                                if let Some(diffs) = state.refresh(&update.room_id) {
                                    trace!(room = %update.room_id, "notable update");
                                    return Some((diffs, state));
                                }
                            }
                            Err(RecvError::Closed) => {
                                error!("Cannot receive room info notable updates because the sender has been closed");
                                return None;
                            }
                            Err(RecvError::Lagged(n)) => {
                                error!(number_of_missed_updates = n, "Lag when receiving room info notable update");
                            }
                        }
                    }
                    // The sender lives as long as the pipeline: `Closed` cannot come.
                    Ok(room) = state.again.recv() => {
                        if let Some(diffs) = state.refresh(&room) {
                            return Some((diffs, state));
                        }
                    }
                }
            }
        },
    ))
}

#[cfg(test)]
mod tests;
