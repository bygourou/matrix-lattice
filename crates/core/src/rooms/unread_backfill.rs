//! Quiet back-pagination so sliding-sync unread badges become exact.
//!
//! Synapse's simplified sliding sync always sends `notification_count` and
//! `highlight_count` of zero, so the room list falls back to the SDK's
//! client-side counts (`Room::num_unread_messages` and friends). Those counts
//! only cover the events the event cache has loaded, and after a first sync
//! that is the room list's timeline slice (one event in sliding sync): a room
//! with seven unread messages shows "1" until someone opens it.
//!
//! So, once sync has answered once for a client, this task looks for joined
//! rooms whose read receipt points at an event that is not loaded yet and
//! back-paginates their event cache (bounded: a few rooms at a time, about
//! fifty events per room) until a batch contains the receipt's target. The
//! SDK recomputes the unread counts from the loaded events then (its network
//! back-pagination conclusion post-processes the new events), saves the new
//! counts in the room info with a `READ_RECEIPT` notable update, and the room
//! list feed turns that into a `Set` diff, so the badge re-renders with the
//! exact count. Nothing here blocks sync or the UI: it runs in its own task,
//! is aborted when sync stops (logout, client change) and also stops on its
//! own when its backend is replaced. Each receipt target is attempted once
//! per session; a room that newly becomes unread with a new missing receipt
//! target is picked up from the notable-updates stream.
//!
//! Rooms whose server counts are already non-zero are skipped: the badge
//! takes the larger of the client and server counts, so those rooms already
//! show the server's (correct, in classic `/sync`) number.

use crate::event_cache_ext::RoomEventCacheExt as _;
use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::StreamExt;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
use matrix_sdk::{Client, Room, RoomState};
use matrix_sdk_base::RoomInfoNotableUpdateReasons;
use tokio::sync::Notify;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

/// Most events back-paginated for one room in one attempt.
const MAX_EVENTS_PER_ROOM: usize = 50;
/// Events requested per back-pagination batch: small, so a receipt a few
/// events back costs one small request instead of a full page.
const BATCH_EVENTS: u16 = 10;
/// Rooms back-paginated at most at once.
const CONCURRENT_ROOMS: usize = 3;

/// Receipt targets already attempted this session, one per room: a target is
/// never chased twice, however often its room is re-checked.
type Attempted = Arc<Mutex<HashSet<(OwnedRoomId, OwnedEventId)>>>;

/// Runs the backfill for one client: waits for its first sync response, makes
/// an initial pass over its rooms, then re-checks a room whenever a notable
/// room-info update says its unread state may have changed. Ends when `gone`
/// resolves (the sync backend was replaced, i.e. logout or a client change;
/// `stop` also aborts this task outright).
pub(super) async fn run<F>(client: Client, mut synced: watch::Receiver<super::Synced>, gone: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let stop = Stop::default();
    let forwarder_stop = stop.clone();
    let forwarder = tokio::spawn(async move {
        gone.await;
        forwarder_stop.cancel();
    });

    // Until the first sync response there is no receipt or slice to judge.
    loop {
        if synced.borrow_and_update().answered {
            break;
        }
        tokio::select! {
            biased;
            _ = stop.wait() => {
                forwarder.abort();
                return;
            }
            changed = synced.changed() => {
                if changed.is_err() {
                    forwarder.abort();
                    return;
                }
            }
        }
    }

    let attempted: Attempted = Arc::default();
    // Subscribed before the first pass, so a counts update produced while the
    // event cache was still processing the first sync is not missed.
    let mut notable = client.room_info_notable_update_receiver();
    backfill_pass(&client, &attempted, &stop).await;

    loop {
        if stop.is_stopped() || !synced.borrow().answered {
            break;
        }
        tokio::select! {
            biased;
            _ = stop.wait() => break,
            update = notable.recv() => {
                match update {
                    Ok(update) => {
                        // A recency-stamp-only update cannot change a count
                        // (the same case the room feed drops).
                        if update.reasons == RoomInfoNotableUpdateReasons::RECENCY_STAMP {
                            continue;
                        }
                        if let Some(room) = client.get_room(&update.room_id) {
                            backfill_room(&client, room, &attempted, &stop).await;
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        backfill_pass(&client, &attempted, &stop).await;
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        }
    }
    forwarder.abort();
}

/// One pass over every joined room of `client`, at most
/// [`CONCURRENT_ROOMS`] back-paginations at a time.
async fn backfill_pass(client: &Client, attempted: &Attempted, stop: &Stop) {
    let mut stream = futures_util::stream::iter(client.joined_rooms())
        .map(|room| {
            let client = client.clone();
            let attempted = Arc::clone(attempted);
            let stop = stop.clone();
            async move {
                backfill_room(&client, room, &attempted, &stop).await;
            }
        })
        .buffer_unordered(CONCURRENT_ROOMS);
    while stream.next().await.is_some() {
        if stop.is_stopped() {
            return;
        }
    }
}

/// Back-paginates `room` until a batch loads its missing read receipt target,
/// the timeline starts, the batch fetches nothing more, or the per-room cap
/// is reached. A room that needs nothing (or was already attempted for the
/// same targets) is left alone.
async fn backfill_room(client: &Client, room: Room, attempted: &Attempted, stop: &Stop) {
    if stop.is_stopped() || room.state() != RoomState::Joined {
        return;
    }
    // The server count already drives this badge (classic `/sync`): fetching
    // history would change nothing the badge shows.
    let server = room.unread_notification_counts();
    if server.notification_count > 0 || server.highlight_count > 0 {
        return;
    }
    // A muted room shows no badge number at all.
    if room.cached_user_defined_notification_mode() == Some(RoomNotificationMode::Mute) {
        return;
    }
    let targets = receipt_targets(client, &room).await;
    if targets.is_empty() {
        // No receipt is known anywhere client-side, so there is no target to
        // chase (the SDK's own automatic backfill has the same limit).
        return;
    }

    let (cache, _handles) = match room.event_cache().await {
        Ok(opened) => opened,
        Err(err) => {
            tracing::warn!(room = %room.room_id(), error = %err, "unread backfill: room cache not opened");
            return;
        }
    };
    let loaded = match cache.events().await {
        Ok(events) => events,
        Err(err) => {
            tracing::warn!(room = %room.room_id(), error = %err, "unread backfill: cached events not read");
            return;
        }
    };
    // Our own newest loaded event is an implicit read receipt: every unread
    // before it is read, and there is nothing loaded after it, so the count
    // is already exact.
    if loaded
        .last()
        .is_some_and(|event| event.sender().as_deref() == Some(room.own_user_id()))
    {
        return;
    }
    let loaded_ids: HashSet<OwnedEventId> = loaded
        .iter()
        .filter_map(|event| event.event_id().map(|id| id.to_owned()))
        .collect();
    let missing: Vec<OwnedEventId> = targets
        .iter()
        .filter(|target| !loaded_ids.contains(*target))
        .cloned()
        .collect();
    if missing.is_empty() {
        return;
    }
    // Once per (room, target) per session, claimed before paginating so a
    // failure or the cap does not turn into an endless retry loop.
    {
        let mut done = attempted.lock().unwrap_or_else(PoisonError::into_inner);
        let mut any_new = false;
        for target in &missing {
            any_new |= done.insert((room.room_id().to_owned(), target.clone()));
        }
        if !any_new {
            return;
        }
    }

    tracing::debug!(
        room = %room.room_id(),
        targets = ?missing,
        loaded = loaded_ids.len(),
        "unread backfill: receipt target not loaded, back-paginating"
    );
    let pagination = cache.pagination();
    let mut fetched = 0usize;
    loop {
        if stop.is_stopped() || fetched >= MAX_EVENTS_PER_ROOM {
            break;
        }
        let want = u16::try_from((MAX_EVENTS_PER_ROOM - fetched).min(usize::from(BATCH_EVENTS)))
            .unwrap_or(u16::MAX);
        let outcome = match pagination.run_backwards_once(want).await {
            Ok(outcome) => outcome,
            Err(err) => {
                tracing::warn!(room = %room.room_id(), error = %err, "unread backfill: pagination failed");
                return;
            }
        };
        fetched += outcome.events.len();
        // Batches arrive newest first, so the first target a batch contains
        // is the newest missing receipt: the count is exact from here.
        if outcome
            .events
            .iter()
            .any(|event| event.event_id().is_some_and(|id| targets.contains(id)))
        {
            tracing::debug!(
                room = %room.room_id(),
                fetched,
                unread = room.num_unread_messages(),
                "unread backfill: receipt target loaded"
            );
            break;
        }
        if outcome.reached_start || outcome.events.is_empty() {
            break;
        }
    }
    if fetched >= MAX_EVENTS_PER_ROOM {
        tracing::debug!(
            room = %room.room_id(),
            fetched,
            "unread backfill: per-room cap reached before the receipt target"
        );
    }
}

/// The event ids the user's read receipts point at and may still need loading:
/// the pending receipts the SDK has not matched to a loaded event, its latest
/// active receipt, and — when neither is known yet — the receipts it would
/// reload from the state store (private first, unthreaded before main, the
/// same order the SDK uses).
async fn receipt_targets(client: &Client, room: &Room) -> HashSet<OwnedEventId> {
    let receipts = room.read_receipts();
    let mut targets: HashSet<OwnedEventId> = receipts.pending.iter().cloned().collect();
    if let Some(active) = &receipts.latest_active {
        targets.insert(active.event_id.clone());
    }
    if !targets.is_empty() {
        return targets;
    }
    let Some(user) = client.user_id() else {
        return targets;
    };
    for receipt_type in [ReceiptType::ReadPrivate, ReceiptType::Read] {
        for thread in [ReceiptThread::Unthreaded, ReceiptThread::Main] {
            match client
                .state_store()
                .get_user_room_receipt_event(room.room_id(), receipt_type.clone(), &thread, user)
                .await
            {
                Ok(Some((event_id, _receipt))) => {
                    targets.insert(event_id);
                    break;
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::debug!(room = %room.room_id(), error = %err, "unread backfill: stored receipt not read");
                }
            }
        }
    }
    targets
}

/// Cancellation shared with the `gone` forwarder: set once, then every waiter
/// wakes. Checked between batches; the lifecycle also aborts this task, so a
/// batch already in flight on the server may still land in the cache.
#[derive(Clone, Default)]
struct Stop {
    flag: Arc<AtomicBool>,
    notified: Arc<Notify>,
}

impl Stop {
    fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.notified.notify_one();
    }

    fn is_stopped(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    async fn wait(&self) {
        self.notified.notified().await;
    }
}

#[cfg(test)]
mod tests;
