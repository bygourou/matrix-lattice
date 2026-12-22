//! Applying matched taps, and backfilling a room's history for a subscription from the caches and the index.

use super::*;
use crate::event_cache_ext::RoomEventCacheExt as _;

/// Applies a batch of taps, in the order given, on a connection. Returns whether a match was
/// written or removed. Nothing is written while the feature is off. The batch is applied in one
/// transaction by the caller. An edit counts only when its original is known in `known` or as a
/// match of the subscription, and only when its sender is the original's sender. Each touched
/// subscription is trimmed to its cap at the end.
pub(super) fn apply_on(
    conn: &Connection,
    taps: &[Tap],
    known: &Known,
    arrival: Arrival,
) -> rusqlite::Result<bool> {
    if !feature_on(conn, FeatureId::MessageSubscriptions)? {
        return Ok(false);
    }
    let mut changed = false;
    let mut touched = BTreeSet::new();
    for tap in taps {
        match tap {
            Tap::Message {
                room,
                event,
                sender,
                body,
                replaces: None,
                timestamp_ms,
                ..
            } => {
                for (id, word) in subscriptions_in_room_on(conn, room)? {
                    touched.insert(id);
                    if body_matches(body, &word) {
                        let found = Found {
                            event,
                            sender,
                            body: cut_chars(body, MAX_BODY_CHARS),
                            ts: *timestamp_ms,
                            arrived: arrived_for(arrival, *timestamp_ms),
                            edit: None,
                        };
                        changed |= upsert_on(conn, id, &found)?;
                    }
                }
            }
            Tap::Message {
                room,
                event,
                sender,
                body,
                replaces: Some(original),
                ..
            } => {
                for (id, word) in subscriptions_in_room_on(conn, room)? {
                    touched.insert(id);
                    let Some((origin_sender, origin_ts)) =
                        origin_on(conn, id, room, original, known)?
                    else {
                        continue;
                    };
                    if origin_sender != *sender {
                        continue;
                    }
                    if body_matches(body, &word) {
                        let found = Found {
                            event: original,
                            sender: &origin_sender,
                            body: cut_chars(body, MAX_BODY_CHARS),
                            ts: origin_ts,
                            arrived: arrived_for(arrival, origin_ts),
                            edit: Some(event),
                        };
                        changed |= upsert_on(conn, id, &found)?;
                    } else {
                        changed |= delete_match_on(conn, id, original.as_str())?;
                    }
                }
            }
            Tap::Redaction { room, redacts, .. } => {
                changed |= redact_edit_on(conn, room, redacts, known)?;
                changed |= remove_redacted_on(conn, room, redacts)?;
            }
        }
    }
    for id in touched {
        trim_matches_on(conn, id)?;
    }
    Ok(changed)
}

/// Whether a write may go on: the logged-in account is still `owner`, and the run of the backfill
/// (when there is one) was not cancelled. Checked on the blocking thread, right before the write.
pub(super) fn is_current(ctx: &CoreCtx, owner: &str, cancel: Option<&Arc<AtomicBool>>) -> bool {
    cancel.is_none_or(|flag| !flag.load(Ordering::SeqCst))
        && logged_in_user(ctx).as_deref() == Some(owner)
}

/// Applies taps of `owner` to the store, in batches of [`APPLY_BATCH`]. Each batch resolves its
/// originals from the event cache, then writes under `subscription_order` and pushes the list when
/// something changed. Stops at the first check that fails (see [`is_current`]).
pub(super) async fn apply_taps(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    cancel: Option<Arc<AtomicBool>>,
    taps: Vec<Tap>,
    arrival: Arrival,
) -> Result<(), ExtrasError> {
    let store = open_for(state, owner.to_owned(), ctx).await?;
    let mut rest = ordered(taps);
    while !rest.is_empty() {
        if !is_current(ctx, owner, cancel.as_ref()) {
            return Ok(());
        }
        let at = rest.len().min(APPLY_BATCH);
        let tail = rest.split_off(at);
        let batch = std::mem::replace(&mut rest, tail);
        let known = known_of(&store, ctx, owner, &batch).await;
        let _order = state.subscription_order.lock().await;
        let writer = Arc::clone(&store);
        let (ctx_w, owner_w, cancel_w) = (ctx.clone(), owner.to_owned(), cancel.clone());
        let list = blocking(move || {
            if !is_current(&ctx_w, &owner_w, cancel_w.as_ref()) {
                return Ok(None);
            }
            let changed = writer.with_transaction(|tx| apply_on(tx, &batch, &known, arrival))?;
            if !changed {
                return Ok(None);
            }
            snapshot(&writer).map(Some)
        })
        .await?;
        if let Some(subscriptions) = list
            && let Err(err) = emit_list(state, ctx, owner, None, subscriptions)
        {
            tracing::debug!(error = %err, "subscriptions changed for another account");
        }
    }
    Ok(())
}

/// The originals that a batch refers to: those of its messages, the originals of its edits and of the
/// edits its redactions remove the text of. The ones not in the batch are read from the event cache
/// of their room; the others are not known and are ignored by the batch.
pub(super) async fn known_of(
    store: &Arc<ExtrasStore>,
    ctx: &CoreCtx,
    owner: &str,
    batch: &[Tap],
) -> Known {
    let mut known = batch_known(batch);
    let mut wanted: BTreeSet<(String, String)> = BTreeSet::new();
    let mut edits: Vec<(String, String)> = Vec::new();
    for tap in batch {
        match tap {
            Tap::Message {
                room,
                replaces: Some(original),
                ..
            } => {
                wanted.insert(key(room.as_str(), original.as_str()));
            }
            Tap::Redaction { room, redacts, .. } => {
                edits.push((room.as_str().to_owned(), redacts.as_str().to_owned()));
            }
            Tap::Message { .. } => {}
        }
    }
    if !edits.is_empty() {
        let reader = Arc::clone(store);
        match blocking(move || reader.with_conn(|conn| edited_originals_on(conn, &edits))).await {
            Ok(found) => wanted.extend(found),
            Err(err) => tracing::warn!(error = %err, "subscriptions: redacted edits unavailable"),
        }
    }
    let Some(client) = ctx.client() else {
        return known;
    };
    for wanted_key in wanted {
        if known.contains_key(&wanted_key) {
            continue;
        }
        if let Some(original) = cached_original(&client, owner, &wanted_key.0, &wanted_key.1).await
        {
            known.insert(wanted_key, original);
        }
    }
    known
}

/// The original message `event` of `room`, read from the event cache only. `None` when it is not
/// cached, is not decrypted, or is itself an edit.
pub(super) async fn cached_original(
    client: &Client,
    owner: &str,
    room: &str,
    event: &str,
) -> Option<Original> {
    let room = known_room(client, room)?;
    let event_id = SdkEventId::parse(event).ok()?;
    let (cache, _drop_handles) = room.event_cache().await.ok()?;
    let cached = cache.find_event(&event_id).await.ok()??;
    if matches!(cached.kind, TimelineEventKind::UnableToDecrypt { .. }) {
        return None;
    }
    let rules = room.clone_info().room_version_rules_or_default();
    let account = UserId::from(owner);
    match decrypted_tap(room.room_id(), cached.raw(), &rules, &account)? {
        Tap::Message {
            replaces: None,
            sender,
            body,
            timestamp_ms,
            ..
        } => Some(Original {
            sender,
            ts: timestamp_ms,
            body,
        }),
        _ => None,
    }
}

/// Backfills every subscription of `owner`, one pass at a time, until no request is pending. The
/// run stops at the first check that fails.
pub(super) async fn backfill(
    state: Arc<StoreState>,
    ctx: CoreCtx,
    owner: String,
    cancel: Arc<AtomicBool>,
) {
    loop {
        run_backfill(&state, &ctx, &owner, &cancel).await;
        if !state.subscriptions.finish(&cancel) {
            return;
        }
    }
}

/// One pass of the backfill: for each room of the subscriptions, the messages of the event cache and
/// the messages the search index finds for each word, applied as the live taps are.
pub(super) async fn run_backfill(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    cancel: &Arc<AtomicBool>,
) {
    if !is_current(ctx, owner, Some(cancel)) {
        return;
    }
    let Some(client) = ctx.client() else {
        return;
    };
    let store = match open_for(state, owner.to_owned(), ctx).await {
        Ok(store) => store,
        Err(err) => {
            tracing::warn!(error = %err, "subscriptions backfill: store unavailable");
            return;
        }
    };
    let reader = Arc::clone(&store);
    let stored = match blocking(move || reader.with_conn(stored_on)).await {
        Ok(stored) => stored,
        Err(err) => {
            tracing::warn!(error = %err, "subscriptions backfill: list unavailable");
            return;
        }
    };
    let mut by_room: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for subscription in stored {
        by_room
            .entry(subscription.room)
            .or_default()
            .push(subscription.word);
    }
    for (room_id, words) in by_room {
        if !is_current(ctx, owner, Some(cancel)) {
            return;
        }
        let Some(room) = joined_room(&client, &room_id) else {
            continue;
        };
        let taps = backfill_taps(&room, &words, owner).await;
        let applied = apply_taps(
            state,
            ctx,
            owner,
            Some(Arc::clone(cancel)),
            taps,
            Arrival::Backfill,
        )
        .await;
        if let Err(err) = applied {
            tracing::warn!(error = %err, "subscriptions backfill write failed");
        }
    }
}

/// The taps of a room for a backfill: its cached messages, and the cached messages the search index
/// finds for its words, one per event.
pub(super) async fn backfill_taps(room: &Room, words: &[String], owner: &str) -> Vec<Tap> {
    let mut taps = cache_taps(room, owner).await;
    taps.extend(index_taps(room, words, owner).await);
    one_per_event(taps)
}

/// The taps of the messages of a room already in its event cache, decrypted or in clear. The
/// messages that could not be decrypted are skipped.
pub(super) async fn cache_taps(room: &Room, owner: &str) -> Vec<Tap> {
    let (cache, _drop_handles) = match room.event_cache().await {
        Ok(handles) => handles,
        Err(err) => {
            tracing::debug!(error = %err, "event cache unavailable, backfill skips the room");
            return Vec::new();
        }
    };
    let events = match cache.events().await {
        Ok(events) => events,
        Err(err) => {
            tracing::debug!(error = %err, "event cache unreadable, backfill skips the room");
            return Vec::new();
        }
    };
    let rules = room.clone_info().room_version_rules_or_default();
    let account = UserId::from(owner);
    events
        .iter()
        .filter(|event| !matches!(event.kind, TimelineEventKind::UnableToDecrypt { .. }))
        .filter_map(|event| decrypted_tap(room.room_id(), event.raw(), &rules, &account))
        .collect()
}

/// The taps of the cached messages the local search index finds for each word of a room. The hits
/// are read from the event cache only: a hit that is not cached is skipped. A word whose query
/// fails is skipped, and logged without the error text.
#[cfg(feature = "search-index")]
pub(super) async fn index_taps(room: &Room, words: &[String], owner: &str) -> Vec<Tap> {
    let mut taps = Vec::new();
    let (cache, _drop_handles) = match room.event_cache().await {
        Ok(handles) => handles,
        Err(_) => {
            tracing::debug!("event cache unavailable, the search index is not read");
            return taps;
        }
    };
    let rules = room.clone_info().room_version_rules_or_default();
    let account = UserId::from(owner);
    for word in words {
        let Some(phrase) = phrase_of(word) else {
            continue;
        };
        let Ok(hits) = room.search(&phrase, MAX_INDEX_HITS, None).await else {
            tracing::debug!("search index query failed, the word is skipped");
            continue;
        };
        for (_ts, event_id) in hits.events {
            let Ok(Some(cached)) = cache.find_event(&event_id).await else {
                continue;
            };
            if matches!(cached.kind, TimelineEventKind::UnableToDecrypt { .. }) {
                continue;
            }
            if let Some(tap) = decrypted_tap(room.room_id(), cached.raw(), &rules, &account) {
                taps.push(tap);
            }
        }
    }
    taps
}

/// Without the search index compiled in, the backfill uses the event cache only.
#[cfg(not(feature = "search-index"))]
pub(super) async fn index_taps(_room: &Room, _words: &[String], _owner: &str) -> Vec<Tap> {
    tracing::debug!("search index not compiled in, backfill uses the event cache only");
    Vec::new()
}
