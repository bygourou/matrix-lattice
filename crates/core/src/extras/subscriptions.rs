//! The message subscriptions (W10 mod 10.10a): a word followed in a joined room, and the messages
//! of that room containing it (case insensitive) kept as matches. Live taps of the logged-in
//! account are matched as they arrive. A new or re-enabled subscription, and a live stream that
//! lagged, are backfilled from the event cache and the local search index, in batches. The search
//! index finds whole words only: substrings are found among the messages loaded or received live.
//! An edit is filed under its original message and only counts when the original is known (a match
//! of the room, or the original in the event cache); its sender must be the original's sender.
//! Nothing is matched while the MessageSubscriptions feature is off. The handler in `mod.rs` only
//! dispatches here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use matrix_sdk::deserialized_responses::TimelineEventKind;
use matrix_sdk::ruma::{EventId as SdkEventId, RoomId as SdkRoomId, UserId as SdkUserId};
use matrix_sdk::{Client, Room, RoomState};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::{broadcast, watch};

use crate::api::extras::{
    FeatureId, SUBSCRIPTION_WORD_MAX_CHARS, Subscription, SubscriptionMatch, SubscriptionWord,
};
use crate::api::{Area, Event, EventId, ExtrasEvt, RequestId, RoomId, UserId};
use crate::ctx::{CoreCtx, Tap};
use crate::timeline::taps::decrypted_tap;

use super::error::ExtrasError;
use super::features::{StoreState, blocking, lock, logged_in_user, open_for};
use super::logger::{cut_chars, drain, owned_by};
use super::status;
use super::store::{ExtrasStore, feature_on, from_column, now_millis_u64, to_column};

/// Key of the task that follows the taps of the logged-in account.
const WATCH_TASK: &str = "extras-subscriptions";
/// Key of the backfill task: one runs at a time, see [`Runner`].
const BACKFILL_TASK: &str = "extras-subscriptions-backfill";
/// The characters kept per match body.
const MAX_BODY_CHARS: u32 = 2000;
/// The matches kept per subscription; the oldest are dropped past it.
const MAX_MATCHES: u32 = 500;
/// The taps written in one transaction: a batch holds the store and the list only this long.
const APPLY_BATCH: usize = 200;
/// The search index hits read per word of a backfill.
#[cfg(feature = "search-index")]
const MAX_INDEX_HITS: usize = 1000;
/// Milliseconds in a day, for the look-back window.
const DAY_MS: u64 = 86_400_000;

/// The backfill of the subscriptions. One run at a time: a request for the account of the run
/// while it goes is merged into one more pass of it, so a burst of requests does not pile up
/// backfills. A request for another account cancels the run.
#[derive(Debug, Default)]
pub(super) struct Runner {
    run: Mutex<RunState>,
}

#[derive(Debug, Default)]
struct RunState {
    current: Option<Current>,
    /// A request came while `current` was running: one more pass is due.
    pending: bool,
}

#[derive(Debug)]
struct Current {
    owner: String,
    cancel: Arc<AtomicBool>,
}

impl Runner {
    /// Asks for a backfill of `owner`. Returns the cancel flag of the new run when the caller must
    /// start it. `None` when a run of `owner` goes: the request is merged into its next pass. A run
    /// of another account is cancelled.
    pub(super) fn request(&self, owner: &str) -> Option<Arc<AtomicBool>> {
        let mut guard = lock(&self.run);
        let state = &mut *guard;
        if let Some(current) = &state.current {
            if current.owner == owner {
                state.pending = true;
                return None;
            }
            current.cancel.store(true, Ordering::SeqCst);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        state.current = Some(Current {
            owner: owner.to_owned(),
            cancel: Arc::clone(&cancel),
        });
        state.pending = false;
        Some(cancel)
    }

    /// Ends a pass of the run `cancel`. Returns `true` when a request came meanwhile: the run goes
    /// on with one more pass. Returns `false` when the run is over, or was cancelled or replaced.
    pub(super) fn finish(&self, cancel: &Arc<AtomicBool>) -> bool {
        let mut guard = lock(&self.run);
        let state = &mut *guard;
        let Some(current) = &state.current else {
            return false;
        };
        if !Arc::ptr_eq(&current.cancel, cancel) {
            return false;
        }
        if state.pending && !cancel.load(Ordering::SeqCst) {
            state.pending = false;
            return true;
        }
        state.current = None;
        state.pending = false;
        false
    }

    /// Cancels the run, if any: its passes stop at their next check, and nothing is pending.
    pub(super) fn cancel(&self) {
        let mut guard = lock(&self.run);
        if let Some(current) = guard.current.take() {
            current.cancel.store(true, Ordering::SeqCst);
        }
        guard.pending = false;
    }
}

/// Starts the watcher: at each login it follows the taps of the new account, and it stops at
/// logout. The taps are subscribed here, before the task runs, so none published from now on is
/// missed.
pub(super) fn watch(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let taps = ctx.taps();
    let task = tokio::spawn(run_watch(Arc::clone(state), ctx.clone(), taps));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// Loops on login and logout. The receiver is the one subscribed by `watch`.
async fn run_watch(state: Arc<StoreState>, ctx: CoreCtx, mut taps: broadcast::Receiver<Tap>) {
    let mut changes = ctx.client_changes();
    loop {
        let owner = changes
            .borrow_and_update()
            .as_ref()
            .and_then(|client| client.user_id().map(ToString::to_string));
        match owner {
            Some(owner) => follow(&state, &ctx, owner, &mut changes, &mut taps).await,
            None => {
                if changes.changed().await.is_err() {
                    return;
                }
            }
        }
    }
}

/// Matches the taps seen while `owner` is logged in, until the client changes again. A lagged
/// stream schedules a backfill of every subscription, since some taps were missed.
async fn follow(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: String,
    changes: &mut watch::Receiver<Option<Client>>,
    taps: &mut broadcast::Receiver<Tap>,
) {
    loop {
        tokio::select! {
            _ = changes.changed() => return,
            received = taps.recv() => match received {
                Ok(tap) => {
                    let batch = drain(tap, taps);
                    record(state, ctx, &owner, batch).await;
                }
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "subscriptions lagged: a backfill is scheduled");
                    spawn_backfill(state, ctx);
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    }
}

/// Matches a batch of live taps against the subscriptions of `owner`. Nothing is written once the
/// logged-in account is no longer `owner`.
async fn record(state: &Arc<StoreState>, ctx: &CoreCtx, owner: &str, taps: Vec<Tap>) {
    let taps = owned_by(taps, owner);
    if taps.is_empty() {
        return;
    }
    let arrival = Arrival::Live(now_millis_u64());
    if let Err(err) = apply_taps(state, ctx, owner, None, taps, arrival).await {
        tracing::warn!(error = %err, "subscriptions write failed");
    }
}

/// Handles `ExtrasCmd::GetSubscriptions`: answers with the list, empty while the feature is off.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.subscription_order.lock().await;
    let owner = logged_in_user(ctx);
    let result = status::for_account(state, ctx, snapshot).await;
    answer_list(state, ctx, request, owner.as_deref(), result);
}

/// Handles `ExtrasCmd::AddSubscription`: adds the word unless the room already has it, then
/// answers with the list. A new subscription is backfilled in the background. `FeatureOff` while
/// the feature is off.
pub(super) async fn add(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    word: SubscriptionWord,
    days: u32,
    ctx: &CoreCtx,
) {
    let _order = state.subscription_order.lock().await;
    let owner = logged_in_user(ctx);
    let result = match checked_add(&room, &word.0, ctx) {
        Ok(word) => {
            status::for_account(state, ctx, move |store| {
                let now = now_millis_u64();
                let added = add_in(store, &room, &word, days, now)?;
                Ok((added, snapshot(store)?))
            })
            .await
        }
        Err(err) => Err(err),
    };
    let result = result.map(|(added, subscriptions)| {
        if added {
            spawn_backfill(state, ctx);
        }
        subscriptions
    });
    answer_list(state, ctx, request, owner.as_deref(), result);
}

/// Handles `ExtrasCmd::RemoveSubscription`: removes the subscription and its matches, then
/// answers with the list. An unknown ID (or the feature being off) is `SubscriptionNotFound`.
pub(super) async fn remove(state: &Arc<StoreState>, request: RequestId, id: u64, ctx: &CoreCtx) {
    let _order = state.subscription_order.lock().await;
    let owner = logged_in_user(ctx);
    let result = status::for_account(state, ctx, move |store| {
        if !remove_in(store, id)? {
            return Err(ExtrasError::SubscriptionNotFound);
        }
        snapshot(store)
    })
    .await;
    answer_list(state, ctx, request, owner.as_deref(), result);
}

/// Handles `ExtrasCmd::MarkSubscriptionSeen`: the matches up to now are no longer new, then
/// answers with the list.
pub(super) async fn mark_seen(state: &Arc<StoreState>, request: RequestId, id: u64, ctx: &CoreCtx) {
    let _order = state.subscription_order.lock().await;
    let owner = logged_in_user(ctx);
    let result = status::for_account(state, ctx, move |store| {
        if !mark_seen_in(store, id, now_millis_u64())? {
            return Err(ExtrasError::SubscriptionNotFound);
        }
        snapshot(store)
    })
    .await;
    answer_list(state, ctx, request, owner.as_deref(), result);
}

/// Handles `ExtrasCmd::GetSubscriptionMatches`: answers with the matches of the subscription
/// within its window, newest first, with the sender names the client knows.
pub(super) async fn matches(state: &Arc<StoreState>, request: RequestId, id: u64, ctx: &CoreCtx) {
    let owner = logged_in_user(ctx);
    let result = status::for_account(state, ctx, move |store| {
        matches_in(store, id, now_millis_u64())
    })
    .await;
    let result = match result {
        Ok(mut matches) => {
            if let Some(client) = ctx.client() {
                name_senders(&client, &mut matches).await;
            }
            Ok(matches)
        }
        Err(err) => Err(err),
    };
    let emitted = result.and_then(|matches| {
        let owner = owner.as_deref().ok_or(ExtrasError::NoAccount)?;
        emit_for(
            state,
            ctx,
            owner,
            Event::Extras(ExtrasEvt::SubscriptionMatches {
                request,
                id,
                matches,
            }),
        )
    });
    if let Err(err) = emitted {
        ctx.error(Area::Extras, Some(request), err.kind());
    }
}

/// Called when the MessageSubscriptions feature changes, after its answer. Turning it on backfills
/// the subscriptions; turning it off cancels the backfill. Either way the visible list is pushed.
pub(super) async fn feature_changed(state: &Arc<StoreState>, ctx: &CoreCtx, enabled: bool) {
    let _order = state.subscription_order.lock().await;
    if enabled {
        spawn_backfill(state, ctx);
    } else {
        state.subscriptions.cancel();
        ctx.abort_task(BACKFILL_TASK);
    }
    if let Some(owner) = logged_in_user(ctx) {
        push_list(state, ctx, owner).await;
    }
}

/// Called at logout: the backfill is cancelled and the empty list is pushed.
pub(super) fn logout(state: &Arc<StoreState>, ctx: &CoreCtx) {
    state.subscriptions.cancel();
    ctx.abort_task(BACKFILL_TASK);
    ctx.emit(Event::Extras(ExtrasEvt::Subscriptions {
        request: None,
        subscriptions: Vec::new(),
    }));
}

/// Starts the backfill of every subscription of the logged-in account, unless a run of that account
/// already goes (the request is then merged into its next pass). Nothing starts without an account.
pub(super) fn spawn_backfill(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let Some(owner) = logged_in_user(ctx) else {
        return;
    };
    let Some(cancel) = state.subscriptions.request(&owner) else {
        return;
    };
    let task = tokio::spawn(backfill(Arc::clone(state), ctx.clone(), owner, cancel));
    ctx.replace_task(BACKFILL_TASK, task.abort_handle());
}

/// The list at login, pushed with the other login pushes, and the backfill started when there is
/// a subscription. The caller holds `subscription_order`, and must not be waiting on it.
pub(super) fn emit_at_login(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    subscriptions: Vec<Subscription>,
) {
    let any = !subscriptions.is_empty();
    match emit_list(state, ctx, owner, None, subscriptions) {
        Ok(()) if any => spawn_backfill(state, ctx),
        Ok(()) => {}
        Err(err) => tracing::debug!(error = %err, "login list not pushed: the account changed"),
    }
}

/// The subscriptions of the store, within their windows, as the UI shows them. Empty while the
/// MessageSubscriptions feature is off.
pub(super) fn snapshot(store: &ExtrasStore) -> Result<Vec<Subscription>, ExtrasError> {
    store.with_conn(|conn| snapshot_on(conn, now_millis_u64()))
}

/// Checks the word and the room of an add. The word is trimmed and checked; the room must be a
/// joined room of the logged-in account.
fn checked_add(room: &RoomId, word: &str, ctx: &CoreCtx) -> Result<String, ExtrasError> {
    let word = checked_word(word)?;
    let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
    if joined_room(&client, room.as_str()).is_none() {
        return Err(ExtrasError::InvalidSubscription(
            "the room is not one of the joined rooms",
        ));
    }
    Ok(word)
}

/// The word as it is stored: trimmed, non-empty and at most [`SUBSCRIPTION_WORD_MAX_CHARS`]
/// characters. The reasons are fixed texts: they never contain the word.
pub(super) fn checked_word(word: &str) -> Result<String, ExtrasError> {
    let word = word.trim();
    if word.is_empty() {
        return Err(ExtrasError::InvalidSubscription("the word is empty"));
    }
    let max = usize::try_from(SUBSCRIPTION_WORD_MAX_CHARS).unwrap_or(usize::MAX);
    if word.chars().count() > max {
        return Err(ExtrasError::InvalidSubscription(
            "the word is longer than 100 characters",
        ));
    }
    Ok(word.to_owned())
}

/// The case fold of matching: each character lowercased on its own, with no context. Words and
/// bodies are both folded this way, so a word matches the same text on both sides.
fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// The key that makes a word unique in its room: trimmed and folded.
pub(super) fn word_key(word: &str) -> String {
    fold(word.trim())
}

/// Whether `body` contains `word`, case insensitively (the same fold on both sides). An empty body
/// or word never matches.
pub(super) fn body_matches(body: &str, word: &str) -> bool {
    let word = fold(word.trim());
    !body.is_empty() && !word.is_empty() && fold(body).contains(&word)
}

/// The start of the look-back window, in milliseconds. `0` days means no window: every match
/// counts.
pub(super) fn window_start(days: u32, now: u64) -> u64 {
    if days == 0 {
        return 0;
    }
    now.saturating_sub(u64::from(days).saturating_mul(DAY_MS))
}

/// The order a batch is applied in: an original message first, then its edits, then the
/// redactions, so a match is never removed before it is made. Edits are ordered by timestamp, then
/// by event ID.
pub(super) fn ordered(mut taps: Vec<Tap>) -> Vec<Tap> {
    taps.sort_by_key(order_key);
    taps
}

/// The sort key of [`ordered`]: the class of the tap, then its timestamp, then its event ID.
fn order_key(tap: &Tap) -> (u8, u64, String) {
    match tap {
        Tap::Message {
            event,
            replaces: None,
            timestamp_ms,
            ..
        } => (0, *timestamp_ms, event.as_str().to_owned()),
        Tap::Message {
            event,
            timestamp_ms,
            ..
        } => (1, *timestamp_ms, event.as_str().to_owned()),
        Tap::Redaction { redacts, .. } => (2, 0, redacts.as_str().to_owned()),
    }
}

/// Keeps one tap per event of a backfill. An original that an edit replaces is dropped: the edit
/// carries its text. Redactions are kept as they are.
fn one_per_event(taps: Vec<Tap>) -> Vec<Tap> {
    let replaced: HashSet<String> = taps
        .iter()
        .filter_map(|tap| match tap {
            Tap::Message {
                replaces: Some(original),
                ..
            } => Some(original.as_str().to_owned()),
            _ => None,
        })
        .collect();
    let mut seen = HashSet::new();
    taps.into_iter()
        .filter(|tap| match tap {
            Tap::Message {
                event,
                replaces: None,
                ..
            } => !replaced.contains(event.as_str()) && seen.insert(event.as_str().to_owned()),
            Tap::Message { event, .. } => seen.insert(event.as_str().to_owned()),
            Tap::Redaction { .. } => true,
        })
        .collect()
}

/// The phrase query of the search index for `word`: the word in double quotes, with `"` and `\`
/// escaped. `None` when the word has no letter or digit, which the index cannot find.
#[cfg(feature = "search-index")]
fn phrase_of(word: &str) -> Option<String> {
    if !word.chars().any(char::is_alphanumeric) {
        return None;
    }
    let mut quoted = String::with_capacity(word.len() + 2);
    quoted.push('"');
    for c in word.chars() {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    Some(quoted)
}

/// When a match is written: a live tap arrived now; a backfilled one arrived with its event.
#[derive(Clone, Copy, Debug)]
enum Arrival {
    Live(u64),
    Backfill,
}

/// The time a match arrived: now for a live tap, the event time for a backfilled one.
fn arrived_for(arrival: Arrival, ts: u64) -> u64 {
    match arrival {
        Arrival::Live(now) => now,
        Arrival::Backfill => ts,
    }
}

/// An original message, as the edits and redactions of a batch need it.
#[derive(Clone, Debug)]
struct Original {
    sender: UserId,
    ts: u64,
    body: String,
}

/// The originals a batch can refer to, by (room ID, event ID).
type Known = HashMap<(String, String), Original>;

/// The key of [`Known`].
fn key(room: &str, event: &str) -> (String, String) {
    (room.to_owned(), event.to_owned())
}

/// The originals of the messages of a batch itself.
fn batch_known(taps: &[Tap]) -> Known {
    let mut known = Known::new();
    for tap in taps {
        if let Tap::Message {
            room,
            event,
            sender,
            body,
            replaces: None,
            timestamp_ms,
            ..
        } = tap
        {
            known.insert(
                key(room.as_str(), event.as_str()),
                Original {
                    sender: sender.clone(),
                    ts: *timestamp_ms,
                    body: body.clone(),
                },
            );
        }
    }
    known
}

/// A stored subscription, as read from the store.
struct Stored {
    id: u64,
    room: String,
    word: String,
    days: u32,
    seen_ms: u64,
}

/// The subscriptions of the store. Empty while the feature is off, so nothing is listed or
/// backfilled.
fn stored_on(conn: &Connection) -> rusqlite::Result<Vec<Stored>> {
    if !feature_on(conn, FeatureId::MessageSubscriptions)? {
        return Ok(Vec::new());
    }
    let mut stmt =
        conn.prepare("SELECT id, room_id, word, days, seen_ms FROM subscriptions ORDER BY id")?;
    let rows = stmt.query_map([], |row| {
        Ok(Stored {
            id: from_column(row.get(0)?),
            room: row.get(1)?,
            word: row.get(2)?,
            days: u32::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
            seen_ms: from_column(row.get(4)?),
        })
    })?;
    rows.collect()
}

/// The list as the UI shows it: the counts of each subscription within its window. The room names
/// are the room IDs here; `emit_list` resolves them.
fn snapshot_on(conn: &Connection, now: u64) -> rusqlite::Result<Vec<Subscription>> {
    let mut subscriptions = Vec::new();
    for stored in stored_on(conn)? {
        let (total, new) = counts_on(conn, &stored, now)?;
        subscriptions.push(Subscription {
            id: stored.id,
            room: RoomId::from(stored.room.as_str()),
            room_name: stored.room,
            word: SubscriptionWord(stored.word),
            days: stored.days,
            total,
            new,
        });
    }
    Ok(subscriptions)
}

/// The matches of a subscription within its window, and those of them that arrived after it was
/// last marked seen.
fn counts_on(conn: &Connection, stored: &Stored, now: u64) -> rusqlite::Result<(u32, u32)> {
    let (total, new): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(CASE WHEN arrived_ms > ?3 THEN 1 ELSE 0 END), 0) \
         FROM subscription_matches WHERE subscription_id = ?1 AND ts >= ?2",
        params![
            to_column(stored.id),
            to_column(window_start(stored.days, now)),
            to_column(stored.seen_ms)
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok((count_u32(total), count_u32(new)))
}

/// A count as a `u32`, saturated (a count this large is not expected).
fn count_u32(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The matches of a subscription within its window, newest first. `SubscriptionNotFound` while
/// the feature is off or the subscription is unknown. Sender names are not resolved here.
fn matches_in(
    store: &ExtrasStore,
    id: u64,
    now: u64,
) -> Result<Vec<SubscriptionMatch>, ExtrasError> {
    store
        .with_conn(|conn| matches_on(conn, id, now))?
        .ok_or(ExtrasError::SubscriptionNotFound)
}

/// The matches of a subscription within its window, newest first. `None` when the feature is off
/// or the subscription is unknown.
fn matches_on(
    conn: &Connection,
    id: u64,
    now: u64,
) -> rusqlite::Result<Option<Vec<SubscriptionMatch>>> {
    if !feature_on(conn, FeatureId::MessageSubscriptions)? {
        return Ok(None);
    }
    let days: Option<i64> = conn
        .query_row(
            "SELECT days FROM subscriptions WHERE id = ?1",
            params![to_column(id)],
            |row| row.get(0),
        )
        .optional()?;
    let Some(days) = days else {
        return Ok(None);
    };
    let days = u32::try_from(days).unwrap_or(0);
    let mut stmt = conn.prepare(
        "SELECT m.event_id, s.room_id, m.sender, m.body, m.ts \
         FROM subscription_matches m JOIN subscriptions s ON s.id = m.subscription_id \
         WHERE m.subscription_id = ?1 AND m.ts >= ?2 \
         ORDER BY m.ts DESC, m.event_id DESC",
    )?;
    let rows = stmt.query_map(
        params![to_column(id), to_column(window_start(days, now))],
        |row| {
            Ok(SubscriptionMatch {
                event: EventId::from(row.get::<_, String>(0)?.as_str()),
                room: RoomId::from(row.get::<_, String>(1)?.as_str()),
                sender: UserId::from(row.get::<_, String>(2)?.as_str()),
                sender_name: None,
                body: row.get(3)?,
                timestamp_ms: from_column(row.get(4)?),
            })
        },
    )?;
    Ok(Some(rows.collect::<rusqlite::Result<Vec<_>>>()?))
}

/// Adds a subscription on a connection. Returns `false` when the room already has the word
/// (the existing subscription is kept, its look-back too).
fn add_on(
    conn: &Connection,
    room: &RoomId,
    word: &str,
    days: u32,
    now: u64,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "INSERT INTO subscriptions (room_id, word, word_key, days, seen_ms, created_ms) \
         VALUES (?1, ?2, ?3, ?4, 0, ?5) ON CONFLICT (room_id, word_key) DO NOTHING",
        params![
            room.as_str(),
            word,
            word_key(word),
            i64::from(days),
            to_column(now)
        ],
    )?;
    Ok(changed > 0)
}

/// Removes a subscription and its matches on a connection.
fn remove_on(conn: &Connection, id: u64) -> rusqlite::Result<bool> {
    conn.execute(
        "DELETE FROM subscription_matches WHERE subscription_id = ?1",
        params![to_column(id)],
    )?;
    let changed = conn.execute(
        "DELETE FROM subscriptions WHERE id = ?1",
        params![to_column(id)],
    )?;
    Ok(changed > 0)
}

/// Marks the matches of a subscription as seen at `now`, on a connection.
fn mark_seen_on(conn: &Connection, id: u64, now: u64) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE subscriptions SET seen_ms = ?2 WHERE id = ?1",
        params![to_column(id), to_column(now)],
    )?;
    Ok(changed > 0)
}

/// The subscriptions of a room, as (ID, word), on a connection.
fn subscriptions_in_room_on(
    conn: &Connection,
    room: &RoomId,
) -> rusqlite::Result<Vec<(u64, String)>> {
    let mut stmt = conn.prepare("SELECT id, word FROM subscriptions WHERE room_id = ?1")?;
    let rows = stmt.query_map(params![room.as_str()], |row| {
        Ok((from_column(row.get(0)?), row.get(1)?))
    })?;
    rows.collect()
}

/// A match to write: the message it is filed under, its text and the times it counts with.
struct Found<'a> {
    event: &'a EventId,
    sender: &'a UserId,
    body: &'a str,
    ts: u64,
    arrived: u64,
    /// The edit that gave the text, `None` for the original text.
    edit: Option<&'a EventId>,
}

/// Files a match of subscription `id`. An original text never replaces the text of an edit that is
/// already filed; an edit replaces the text, and keeps the time and sender of its original.
/// Returns whether a row was written.
fn upsert_on(conn: &Connection, id: u64, found: &Found) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "INSERT INTO subscription_matches (subscription_id, event_id, sender, body, ts, arrived_ms, edit_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (subscription_id, event_id) DO UPDATE SET body = excluded.body, edit_id = excluded.edit_id \
         WHERE subscription_matches.sender = excluded.sender \
           AND (subscription_matches.edit_id IS NULL OR excluded.edit_id IS NOT NULL)",
        params![
            to_column(id),
            found.event.as_str(),
            found.sender.as_str(),
            found.body,
            to_column(found.ts),
            to_column(found.arrived),
            found.edit.map(|edit| edit.as_str().to_owned()),
        ],
    )?;
    Ok(changed > 0)
}

/// The sender and time an edit of `original` counts with, for subscription `id`: the row of the
/// original when there is one, else the original in the batch or in the event cache. `None` when the
/// original is not known.
fn origin_on(
    conn: &Connection,
    id: u64,
    room: &RoomId,
    original: &EventId,
    known: &Known,
) -> rusqlite::Result<Option<(UserId, u64)>> {
    let row: Option<(String, i64)> = conn
        .query_row(
            "SELECT sender, ts FROM subscription_matches WHERE subscription_id = ?1 AND event_id = ?2",
            params![to_column(id), original.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((sender, ts)) = row {
        return Ok(Some((UserId::from(sender.as_str()), from_column(ts))));
    }
    Ok(known
        .get(&key(room.as_str(), original.as_str()))
        .map(|original| (original.sender.clone(), original.ts)))
}

/// Removes the match of `event` for subscription `id`. Returns whether a row was removed.
fn delete_match_on(conn: &Connection, id: u64, event: &str) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "DELETE FROM subscription_matches WHERE subscription_id = ?1 AND event_id = ?2",
        params![to_column(id), event],
    )?;
    Ok(changed > 0)
}

/// Removes the matches of a redacted event in a room, on every subscription of the room.
fn remove_redacted_on(conn: &Connection, room: &RoomId, event: &EventId) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "DELETE FROM subscription_matches WHERE event_id = ?2 AND subscription_id IN \
         (SELECT id FROM subscriptions WHERE room_id = ?1)",
        params![room.as_str(), event.as_str()],
    )?;
    Ok(changed > 0)
}

/// Re-derives the matches that show the text of a redacted edit `edit` in a room: the text goes back
/// to the original's, when the original is known and still matches; otherwise the match is removed.
fn redact_edit_on(
    conn: &Connection,
    room: &RoomId,
    edit: &EventId,
    known: &Known,
) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(
        "SELECT m.subscription_id, m.event_id, s.word \
         FROM subscription_matches m JOIN subscriptions s ON s.id = m.subscription_id \
         WHERE s.room_id = ?1 AND m.edit_id = ?2",
    )?;
    let rows: Vec<(i64, String, String)> = stmt
        .query_map(params![room.as_str(), edit.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = false;
    for (id, event, word) in rows {
        let id = from_column(id);
        let original = known
            .get(&key(room.as_str(), &event))
            .filter(|original| body_matches(&original.body, &word));
        match original {
            Some(original) => {
                let body = cut_chars(&original.body, MAX_BODY_CHARS);
                changed |= conn.execute(
                    "UPDATE subscription_matches SET body = ?3, edit_id = NULL \
                     WHERE subscription_id = ?1 AND event_id = ?2",
                    params![to_column(id), event, body],
                )? > 0;
            }
            None => {
                changed |= delete_match_on(conn, id, &event)?;
            }
        }
    }
    Ok(changed)
}

/// The originals, as (room ID, event ID), of the edits that the matches show: the edits named by
/// `edits` (as (room ID, edit event ID)).
fn edited_originals_on(
    conn: &Connection,
    edits: &[(String, String)],
) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT m.event_id FROM subscription_matches m JOIN subscriptions s ON s.id = m.subscription_id \
         WHERE s.room_id = ?1 AND m.edit_id = ?2",
    )?;
    let mut found = Vec::new();
    for (room, edit) in edits {
        let rows = stmt.query_map(params![room, edit], |row| row.get::<_, String>(0))?;
        for row in rows {
            found.push((room.clone(), row?));
        }
    }
    Ok(found)
}

/// Keeps the newest [`MAX_MATCHES`] matches of a subscription, by timestamp.
fn trim_matches_on(conn: &Connection, id: u64) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM subscription_matches WHERE subscription_id = ?1 AND event_id NOT IN \
         (SELECT event_id FROM subscription_matches WHERE subscription_id = ?1 \
          ORDER BY ts DESC, event_id DESC LIMIT ?2)",
        params![to_column(id), i64::from(MAX_MATCHES)],
    )?;
    Ok(())
}

/// Adds a subscription in the store. Returns `false` when it already exists. `FeatureOff` when the
/// feature is off (nothing is written then).
fn add_in(
    store: &ExtrasStore,
    room: &RoomId,
    word: &str,
    days: u32,
    now: u64,
) -> Result<bool, ExtrasError> {
    let added = store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::MessageSubscriptions)? {
            return Ok(None);
        }
        add_on(tx, room, word, days, now).map(Some)
    })?;
    added.ok_or(ExtrasError::FeatureOff)
}

/// Removes a subscription in the store. Returns `false` when it is unknown, or when the feature is
/// off.
fn remove_in(store: &ExtrasStore, id: u64) -> Result<bool, ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::MessageSubscriptions)? {
            return Ok(false);
        }
        remove_on(tx, id)
    })
}

/// Marks a subscription seen in the store. Returns `false` when it is unknown, or when the feature
/// is off.
fn mark_seen_in(store: &ExtrasStore, id: u64, now: u64) -> Result<bool, ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::MessageSubscriptions)? {
            return Ok(false);
        }
        mark_seen_on(tx, id, now)
    })
}

/// Applies a batch of taps, in the order given, on a connection. Returns whether a match was
/// written or removed. Nothing is written while the feature is off. The batch is applied in one
/// transaction by the caller. An edit counts only when its original is known in `known` or as a
/// match of the subscription, and only when its sender is the original's sender. Each touched
/// subscription is trimmed to its cap at the end.
fn apply_on(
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
fn is_current(ctx: &CoreCtx, owner: &str, cancel: Option<&Arc<AtomicBool>>) -> bool {
    cancel.is_none_or(|flag| !flag.load(Ordering::SeqCst))
        && logged_in_user(ctx).as_deref() == Some(owner)
}

/// Applies taps of `owner` to the store, in batches of [`APPLY_BATCH`]. Each batch resolves its
/// originals from the event cache, then writes under `subscription_order` and pushes the list when
/// something changed. Stops at the first check that fails (see [`is_current`]).
async fn apply_taps(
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
async fn known_of(store: &Arc<ExtrasStore>, ctx: &CoreCtx, owner: &str, batch: &[Tap]) -> Known {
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
async fn cached_original(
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
async fn backfill(state: Arc<StoreState>, ctx: CoreCtx, owner: String, cancel: Arc<AtomicBool>) {
    loop {
        run_backfill(&state, &ctx, &owner, &cancel).await;
        if !state.subscriptions.finish(&cancel) {
            return;
        }
    }
}

/// One pass of the backfill: for each room of the subscriptions, the messages of the event cache and
/// the messages the search index finds for each word, applied as the live taps are.
async fn run_backfill(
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
async fn backfill_taps(room: &Room, words: &[String], owner: &str) -> Vec<Tap> {
    let mut taps = cache_taps(room, owner).await;
    taps.extend(index_taps(room, words, owner).await);
    one_per_event(taps)
}

/// The taps of the messages of a room already in its event cache, decrypted or in clear. The
/// messages that could not be decrypted are skipped.
async fn cache_taps(room: &Room, owner: &str) -> Vec<Tap> {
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
async fn index_taps(room: &Room, words: &[String], owner: &str) -> Vec<Tap> {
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
        for (_score, event_id) in hits {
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
async fn index_taps(_room: &Room, _words: &[String], _owner: &str) -> Vec<Tap> {
    tracing::debug!("search index not compiled in, backfill uses the event cache only");
    Vec::new()
}

/// Pushes the list of `owner` to the UI, as a push with no request. Errors are logged only: the
/// list is pushed again at the next change.
async fn push_list(state: &Arc<StoreState>, ctx: &CoreCtx, owner: String) {
    let store = match open_for(state, owner.clone(), ctx).await {
        Ok(store) => store,
        Err(err) => {
            tracing::warn!(error = %err, "subscriptions unavailable");
            return;
        }
    };
    match blocking(move || snapshot(&store)).await {
        Ok(subscriptions) => {
            if let Err(err) = emit_list(state, ctx, &owner, None, subscriptions) {
                tracing::debug!(error = %err, "subscriptions pushed for another account");
            }
        }
        Err(err) => tracing::warn!(error = %err, "subscriptions read failed"),
    }
}

/// Answers a command with the list, or with its error.
fn answer_list(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    request: RequestId,
    owner: Option<&str>,
    result: Result<Vec<Subscription>, ExtrasError>,
) {
    let emitted = result.and_then(|subscriptions| {
        let owner = owner.ok_or(ExtrasError::NoAccount)?;
        emit_list(state, ctx, owner, Some(request), subscriptions)
    });
    if let Err(err) = emitted {
        ctx.error(Area::Extras, Some(request), err.kind());
    }
}

/// Emits the list, with the room names the client knows. Nothing is emitted once the logged-in
/// account is no longer `owner`. The check and the emit hold the cache lock, which logout takes to
/// clear the cache, so a list of a previous account cannot land after the logout.
fn emit_list(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    request: Option<RequestId>,
    mut subscriptions: Vec<Subscription>,
) -> Result<(), ExtrasError> {
    let _cache = lock(&state.cache);
    if logged_in_user(ctx).as_deref() != Some(owner) {
        return Err(ExtrasError::NoAccount);
    }
    name_rooms(ctx, &mut subscriptions);
    ctx.emit(Event::Extras(ExtrasEvt::Subscriptions {
        request,
        subscriptions,
    }));
    Ok(())
}

/// Emits one event, once the logged-in account is still `owner` (see `emit_list`).
fn emit_for(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    event: Event,
) -> Result<(), ExtrasError> {
    let _cache = lock(&state.cache);
    if logged_in_user(ctx).as_deref() != Some(owner) {
        return Err(ExtrasError::NoAccount);
    }
    ctx.emit(event);
    Ok(())
}

/// Replaces the room IDs of the list by the room names the client knows. The ID stays when the
/// client does not know the room.
fn name_rooms(ctx: &CoreCtx, subscriptions: &mut [Subscription]) {
    let Some(client) = ctx.client() else {
        return;
    };
    for subscription in subscriptions {
        if let Some(name) = room_name(&client, subscription.room.as_str()) {
            subscription.room_name = name;
        }
    }
}

/// The name of a room the client knows, `None` otherwise.
fn room_name(client: &Client, room: &str) -> Option<String> {
    let room = known_room(client, room)?;
    room.cached_display_name()
        .map(|name| crate::rooms::name::name_text(&name))
}

/// The room of the client, joined or not. `None` when it is unknown or the ID does not parse.
fn known_room(client: &Client, room: &str) -> Option<Room> {
    let id = SdkRoomId::parse(room).ok()?;
    client.get_room(&id)
}

/// The room of the client when the account has joined it. `None` otherwise.
fn joined_room(client: &Client, room: &str) -> Option<Room> {
    known_room(client, room).filter(|room| room.state() == RoomState::Joined)
}

/// Fills the sender names of the matches, from the member of the room the client knows. A name
/// is looked up once per sender and room.
async fn name_senders(client: &Client, matches: &mut [SubscriptionMatch]) {
    let mut names: HashMap<(String, String), Option<String>> = HashMap::new();
    for found in matches {
        let key = (
            found.room.as_str().to_owned(),
            found.sender.as_str().to_owned(),
        );
        let name = match names.get(&key) {
            Some(name) => name.clone(),
            None => {
                let name = member_name(client, found.room.as_str(), found.sender.as_str()).await;
                names.insert(key, name.clone());
                name
            }
        };
        found.sender_name = name;
    }
}

/// The display name of a member of a room the client knows, `None` when unknown.
async fn member_name(client: &Client, room: &str, sender: &str) -> Option<String> {
    let room = known_room(client, room)?;
    let sender = SdkUserId::parse(sender).ok()?;
    let member = room.get_member_no_sync(&sender).await.ok()??;
    member.display_name().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::{ErrorKind, ExtrasCmd};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    const KEY: &str = "correct-horse-battery";
    const ROOM: &str = "!room:example.org";
    const SENDER: &str = "@alice:example.org";
    /// The account the taps of these tests are seen on.
    const OWNER: &str = "@owner:example.org";
    /// The clock of the tests: 100 days after the epoch.
    const NOW: u64 = 100 * DAY_MS;

    /// A store in `dir` with the MessageSubscriptions feature on.
    fn store(dir: &Path) -> ExtrasStore {
        let store = ExtrasStore::open(&dir.join("extras.sqlite"), KEY).unwrap();
        store
            .set_feature(FeatureId::MessageSubscriptions, true)
            .unwrap();
        store
    }

    fn room() -> RoomId {
        RoomId::from(ROOM)
    }

    fn message(event: &str, body: &str, ts: u64) -> Tap {
        Tap::Message {
            account: UserId::from(OWNER),
            room: room(),
            event: EventId::from(event),
            sender: UserId::from(SENDER),
            body: body.to_owned(),
            formatted_body: None,
            replaces: None,
            timestamp_ms: ts,
        }
    }

    fn edit(event: &str, original: &str, body: &str, ts: u64) -> Tap {
        Tap::Message {
            account: UserId::from(OWNER),
            room: room(),
            event: EventId::from(event),
            sender: UserId::from(SENDER),
            body: body.to_owned(),
            formatted_body: None,
            replaces: Some(EventId::from(original)),
            timestamp_ms: ts,
        }
    }

    fn redaction(event: &str) -> Tap {
        Tap::Redaction {
            account: UserId::from(OWNER),
            room: room(),
            redacts: EventId::from(event),
            by: UserId::from(SENDER),
        }
    }

    /// Applies taps as the live path does: ordered, with the originals of the batch known.
    fn apply_at(store: &ExtrasStore, taps: &[Tap], arrival: Arrival) -> Result<bool, ExtrasError> {
        let taps = ordered(taps.to_vec());
        let known = batch_known(&taps);
        store.with_transaction(|tx| apply_on(tx, &taps, &known, arrival))
    }

    /// Applies live taps at `NOW`.
    fn apply(store: &ExtrasStore, taps: &[Tap]) -> Result<bool, ExtrasError> {
        apply_at(store, taps, Arrival::Live(NOW))
    }

    /// Applies taps with the given originals known (as if read from the event cache).
    fn apply_known(store: &ExtrasStore, taps: &[Tap], known: &Known) -> Result<bool, ExtrasError> {
        store.with_transaction(|tx| apply_on(tx, taps, known, Arrival::Live(NOW)))
    }

    /// The original `event` of the test room, sent by SENDER at `NOW` with `body`, as the event
    /// cache would give it.
    fn cached(event: &str, body: &str) -> Known {
        HashMap::from([(
            key(ROOM, event),
            Original {
                sender: UserId::from(SENDER),
                ts: NOW,
                body: body.to_owned(),
            },
        )])
    }

    /// Subscribes `word` in the test room. Returns whether it was added.
    fn subscribe(store: &ExtrasStore, word: &str, days: u32) -> bool {
        add_in(store, &room(), word, days, NOW).unwrap()
    }

    fn list(store: &ExtrasStore, now: u64) -> Vec<Subscription> {
        store.with_conn(|conn| snapshot_on(conn, now)).unwrap()
    }

    fn id_of(store: &ExtrasStore, word: &str) -> u64 {
        list(store, NOW)
            .into_iter()
            .find(|subscription| subscription.word.0 == word)
            .unwrap()
            .id
    }

    #[test]
    fn body_matches_port_of_test_js() {
        assert!(body_matches("hello world", "world"));
        assert!(body_matches("Hello World", "world"));
        assert!(body_matches("notidoc is here", "notidoc"));
        assert!(body_matches("minutier", "minutier"));
        assert!(!body_matches("nothing here", "notidoc"));
        assert!(!body_matches("", "notidoc"));
        assert!(!body_matches("text", ""));
    }

    #[test]
    fn body_matches_lowercases_both_sides_with_unicode() {
        assert!(body_matches("ÉCOLE du soir", "école"));
        assert!(body_matches("école du soir", "ÉCOLE"));
    }

    #[test]
    fn fold_is_context_free_for_greek_sigma() {
        // The final sigma is not special: "ΑΣ" folds to the sigma of "ΑΣΤΟ" wherever it stands.
        assert!(body_matches("ΑΣΤΟ", "ΑΣ"));
        assert!(body_matches("ΑΣΤΟ", "αστο"));
        assert_eq!(word_key("ΑΣ"), "ασ");
    }

    #[test]
    fn fold_lowercases_dotted_capital_i_to_i_and_combining_dot() {
        assert!(body_matches("İstanbul", "İ"));
        assert_eq!(word_key("İ"), word_key("i\u{307}"));
        assert!(!body_matches("istanbul", "İst"));
    }

    #[test]
    fn checked_word_trims_and_keeps_the_case() {
        assert_eq!(checked_word("  Notidoc  ").unwrap(), "Notidoc");
    }

    #[test]
    fn checked_word_rejects_blank_words() {
        assert!(matches!(
            checked_word("   "),
            Err(ExtrasError::InvalidSubscription("the word is empty"))
        ));
    }

    #[test]
    fn checked_word_limits_the_length_in_characters() {
        let hundred = "é".repeat(100);
        assert_eq!(checked_word(&hundred).unwrap(), hundred);
        let too_long = "é".repeat(101);
        assert!(matches!(
            checked_word(&too_long),
            Err(ExtrasError::InvalidSubscription(_))
        ));
    }

    #[test]
    fn adding_the_same_word_of_a_room_twice_keeps_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());

        assert!(subscribe(&store, "Notidoc", 7));
        assert!(!subscribe(&store, "notidoc ", 30));

        let subscriptions = list(&store, NOW);
        assert_eq!(subscriptions.len(), 1);
        assert_eq!(subscriptions[0].word.0, "Notidoc");
        assert_eq!(subscriptions[0].days, 7);
    }

    #[test]
    fn add_with_the_feature_off_is_feature_off_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

        assert!(matches!(
            add_in(&store, &room(), "notidoc", 7, NOW),
            Err(ExtrasError::FeatureOff)
        ));

        assert!(list(&store, NOW).is_empty());
        store
            .set_feature(FeatureId::MessageSubscriptions, true)
            .unwrap();
        assert!(list(&store, NOW).is_empty());
    }

    #[test]
    fn remove_deletes_the_subscription_and_its_matches() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();
        let id = id_of(&store, "notidoc");

        assert!(remove_in(&store, id).unwrap());

        assert!(list(&store, NOW).is_empty());
        assert!(matches_in(&store, id, NOW).is_err());
        let orphans: i64 = store
            .with_conn(|conn| {
                conn.query_row("SELECT COUNT(*) FROM subscription_matches", [], |row| {
                    row.get(0)
                })
            })
            .unwrap();
        assert_eq!(orphans, 0);
    }

    #[test]
    fn remove_of_an_unknown_id_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());

        assert!(!remove_in(&store, 42).unwrap());
        assert_eq!(
            matches_in(&store, 42, NOW).unwrap_err().kind(),
            ErrorKind::NotFound
        );
    }

    #[test]
    fn live_message_with_the_word_is_matched() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);

        let changed = apply(&store, &[message("$a", "a Notidoc here", NOW)]).unwrap();

        assert!(changed);
        let id = id_of(&store, "notidoc");
        let matches = matches_in(&store, id, NOW).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].event, EventId::from("$a"));
        assert_eq!(matches[0].body, "a Notidoc here");
    }

    #[test]
    fn message_without_the_word_is_not_matched() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);

        let changed = apply(&store, &[message("$a", "nothing here", NOW)]).unwrap();

        assert!(!changed);
        let id = id_of(&store, "notidoc");
        assert!(matches_in(&store, id, NOW).unwrap().is_empty());
    }

    #[test]
    fn edit_rematches_under_the_original_event_id_with_the_original_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);

        // The original did not match; the edit does, and its match keeps the original's time.
        let changed = apply(
            &store,
            &[
                message("$a", "nothing", NOW),
                edit("$e", "$a", "now notidoc", NOW + 1),
            ],
        )
        .unwrap();

        assert!(changed);
        let id = id_of(&store, "notidoc");
        let matches = matches_in(&store, id, NOW + 1).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].event, EventId::from("$a"));
        assert_eq!(matches[0].body, "now notidoc");
        assert_eq!(matches[0].timestamp_ms, NOW);
    }

    #[test]
    fn edit_of_a_match_keeps_its_original_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();

        apply(&store, &[edit("$e", "$a", "notidoc, edited", NOW + 5)]).unwrap();

        let id = id_of(&store, "notidoc");
        let matches = matches_in(&store, id, NOW + 5).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].body, "notidoc, edited");
        assert_eq!(matches[0].timestamp_ms, NOW);
    }

    #[test]
    fn edit_of_an_uncached_original_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);

        // The original is neither a match nor in the batch nor in the cache: the edit counts for nothing.
        let changed = apply(&store, &[edit("$e", "$a", "notidoc", NOW + 1)]).unwrap();

        assert!(!changed);
        let id = id_of(&store, "notidoc");
        assert!(matches_in(&store, id, NOW + 1).unwrap().is_empty());
    }

    #[test]
    fn edit_that_stops_matching_removes_the_match() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();

        let changed = apply(&store, &[edit("$e", "$a", "gone", NOW + 1)]).unwrap();

        assert!(changed);
        let id = id_of(&store, "notidoc");
        assert!(matches_in(&store, id, NOW + 1).unwrap().is_empty());
    }

    #[test]
    fn edit_from_another_sender_is_ignored_and_the_body_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();
        let forged = Tap::Message {
            account: UserId::from(OWNER),
            room: room(),
            event: EventId::from("$e"),
            sender: UserId::from("@mallory:example.org"),
            body: "gone".to_owned(),
            formatted_body: None,
            replaces: Some(EventId::from("$a")),
            timestamp_ms: NOW + 1,
        };

        let changed = apply(&store, &[forged]).unwrap();

        assert!(!changed);
        let id = id_of(&store, "notidoc");
        let matches = matches_in(&store, id, NOW + 1).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].body, "notidoc");
        assert_eq!(matches[0].sender.as_str(), SENDER);
        assert_eq!(matches[0].timestamp_ms, NOW);
    }

    #[test]
    fn redaction_removes_the_match() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();

        let changed = apply(&store, &[redaction("$a")]).unwrap();

        assert!(changed);
        let id = id_of(&store, "notidoc");
        assert!(matches_in(&store, id, NOW).unwrap().is_empty());
    }

    #[test]
    fn redacting_an_edit_puts_back_the_original_text() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply(&store, &[message("$a", "notidoc one", NOW)]).unwrap();
        apply(&store, &[edit("$e", "$a", "notidoc two", NOW + 1)]).unwrap();

        let changed =
            apply_known(&store, &[redaction("$e")], &cached("$a", "notidoc one")).unwrap();

        assert!(changed);
        let id = id_of(&store, "notidoc");
        let matches = matches_in(&store, id, NOW + 1).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].body, "notidoc one");
        assert_eq!(matches[0].timestamp_ms, NOW);
    }

    #[test]
    fn redacting_an_edit_removes_the_match_when_the_original_no_longer_matches() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply(&store, &[message("$a", "notidoc one", NOW)]).unwrap();
        apply(&store, &[edit("$e", "$a", "notidoc two", NOW + 1)]).unwrap();

        apply_known(&store, &[redaction("$e")], &cached("$a", "nothing here")).unwrap();

        let id = id_of(&store, "notidoc");
        assert!(matches_in(&store, id, NOW + 1).unwrap().is_empty());
    }

    #[test]
    fn redacting_an_edit_removes_the_match_when_the_original_is_not_cached() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply(&store, &[message("$a", "notidoc one", NOW)]).unwrap();
        apply(&store, &[edit("$e", "$a", "notidoc two", NOW + 1)]).unwrap();

        apply_known(&store, &[redaction("$e")], &Known::new()).unwrap();

        let id = id_of(&store, "notidoc");
        assert!(matches_in(&store, id, NOW + 1).unwrap().is_empty());
    }

    #[test]
    fn taps_of_another_account_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        let other = Tap::Message {
            account: UserId::from("@other:example.org"),
            room: room(),
            event: EventId::from("$a"),
            sender: UserId::from(SENDER),
            body: "notidoc".to_owned(),
            formatted_body: None,
            replaces: None,
            timestamp_ms: NOW,
        };

        let kept = owned_by(vec![other], OWNER);
        let changed = apply(&store, &kept).unwrap();

        assert!(!changed);
        let id = id_of(&store, "notidoc");
        assert!(matches_in(&store, id, NOW).unwrap().is_empty());
    }

    #[test]
    fn feature_off_matches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        store
            .set_feature(FeatureId::MessageSubscriptions, false)
            .unwrap();

        let changed = apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();

        assert!(!changed);
        assert!(list(&store, NOW).is_empty());
        store
            .set_feature(FeatureId::MessageSubscriptions, true)
            .unwrap();
        let id = id_of(&store, "notidoc");
        assert!(matches_in(&store, id, NOW).unwrap().is_empty());
    }

    #[test]
    fn window_filters_old_matches_and_zero_days_has_no_limit() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "alpha", 7);
        subscribe(&store, "beta", 0);
        let old = NOW - 10 * DAY_MS;

        apply(&store, &[message("$a", "alpha beta", old)]).unwrap();

        let subscriptions = list(&store, NOW);
        let alpha = subscriptions.iter().find(|s| s.word.0 == "alpha").unwrap();
        let beta = subscriptions.iter().find(|s| s.word.0 == "beta").unwrap();
        assert_eq!(alpha.total, 0);
        assert_eq!(beta.total, 1);
        assert!(matches_in(&store, alpha.id, NOW).unwrap().is_empty());
        assert_eq!(matches_in(&store, beta.id, NOW).unwrap().len(), 1);
    }

    #[test]
    fn window_start_is_zero_without_days() {
        assert_eq!(window_start(0, NOW), 0);
        assert_eq!(window_start(7, NOW), NOW - 7 * DAY_MS);
        assert_eq!(window_start(7, 1), 0);
    }

    #[test]
    fn keeps_the_500_newest_matches() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        for i in 1..=510_u64 {
            apply(&store, &[message(&format!("$e{i}"), "notidoc", i)]).unwrap();
        }

        let id = id_of(&store, "notidoc");
        let matches = matches_in(&store, id, NOW).unwrap();
        assert_eq!(matches.len(), 500);
        assert_eq!(matches[0].timestamp_ms, 510);
        assert_eq!(matches[499].timestamp_ms, 11);
    }

    #[test]
    fn body_is_cut_to_2000_characters() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        let body = format!("notidoc{}", "é".repeat(2500));

        apply(&store, &[message("$a", &body, NOW)]).unwrap();

        let id = id_of(&store, "notidoc");
        let matches = matches_in(&store, id, NOW).unwrap();
        assert_eq!(matches[0].body.chars().count(), 2000);
        assert!(matches[0].body.starts_with("notidoc"));
    }

    #[test]
    fn new_counts_follow_the_arrival_not_the_event_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        subscribe(&store, "notidoc", 0);
        apply_at(
            &store,
            &[message("$a", "notidoc", 1000)],
            Arrival::Live(1000),
        )
        .unwrap();
        apply_at(
            &store,
            &[message("$b", "notidoc", 2000)],
            Arrival::Live(2000),
        )
        .unwrap();
        let id = id_of(&store, "notidoc");
        let before = list(&store, NOW).remove(0);
        assert_eq!((before.total, before.new), (2, 2));

        assert!(mark_seen_in(&store, id, 1500).unwrap());
        let marked = list(&store, NOW).remove(0);
        assert_eq!((marked.total, marked.new), (2, 1));

        // A backfilled message arrives now, but it counts with its own time: not new.
        apply_at(&store, &[message("$c", "notidoc", 500)], Arrival::Backfill).unwrap();
        // A live message after the mark is new.
        apply_at(
            &store,
            &[message("$d", "notidoc", 3000)],
            Arrival::Live(3000),
        )
        .unwrap();
        let later = list(&store, NOW).remove(0);
        assert_eq!((later.total, later.new), (4, 2));
    }

    #[test]
    fn ordered_puts_originals_before_edits_and_redactions() {
        let original = message("$a", "notidoc", 1);
        let replacement = edit("$e", "$a", "gone", 2);
        let removal = redaction("$a");

        let sorted = ordered(vec![removal.clone(), replacement.clone(), original.clone()]);

        assert_eq!(sorted, vec![original, replacement, removal]);
    }

    #[test]
    fn ordered_sorts_edits_by_timestamp_then_event_id() {
        let original = message("$x", "notidoc", 1);
        let late = edit("$b", "$x", "late", 5);
        let early = edit("$c", "$x", "early", 4);
        let tie = edit("$a", "$x", "tie", 5);

        let sorted = ordered(vec![
            late.clone(),
            tie.clone(),
            early.clone(),
            original.clone(),
        ]);

        assert_eq!(sorted, vec![original, early, tie, late]);
    }

    #[test]
    fn one_per_event_keeps_one_copy_and_drops_what_an_edit_replaces() {
        let original = message("$a", "old", 1);
        let replacement = edit("$e", "$a", "new", 2);
        let twin = message("$b", "other", 3);

        let kept = one_per_event(vec![
            original.clone(),
            replacement.clone(),
            original,
            twin.clone(),
            twin.clone(),
        ]);

        assert_eq!(kept, vec![replacement, twin]);
    }

    #[test]
    fn runner_merges_requests_into_one_pending_pass() {
        let runner = Runner::default();

        let cancel = runner.request("@a:example.org").unwrap();
        assert!(runner.request("@a:example.org").is_none());
        assert!(runner.request("@a:example.org").is_none());

        assert!(
            runner.finish(&cancel),
            "the merged requests make one more pass"
        );
        assert!(!runner.finish(&cancel), "no request is pending any more");
        assert!(
            runner.request("@a:example.org").is_some(),
            "a new run can start"
        );
    }

    #[test]
    fn runner_cancel_stops_the_run_and_a_new_account_replaces_it() {
        let runner = Runner::default();
        let first = runner.request("@a:example.org").unwrap();

        let second = runner.request("@b:example.org").unwrap();
        assert!(
            first.load(Ordering::SeqCst),
            "the run of the other account is cancelled"
        );
        assert!(!runner.finish(&first), "the cancelled run ends");
        assert!(!second.load(Ordering::SeqCst));

        runner.cancel();
        assert!(second.load(Ordering::SeqCst));
        assert!(!runner.finish(&second));
        assert!(runner.request("@b:example.org").is_some());
    }

    #[cfg(feature = "search-index")]
    #[test]
    fn phrase_quotes_and_escapes_the_word() {
        assert_eq!(phrase_of("notidoc").as_deref(), Some("\"notidoc\""));
        assert_eq!(phrase_of(r#"a"b\c"#).as_deref(), Some(r#""a\"b\\c""#));
        assert_eq!(phrase_of("!!!"), None);
    }

    async fn logged_in(
        dir: &Path,
    ) -> (
        ExtrasHandler,
        CoreCtx,
        broadcast::Receiver<Event>,
        MatrixMockServer,
    ) {
        let server = MatrixMockServer::new().await;
        let (events, rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir), events);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(server.client_builder().build().await));
        (handler, ctx, rx, server)
    }

    #[tokio::test]
    async fn login_pushes_the_list_and_logout_empties_it() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (events, mut rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);

        ctx.set_client(Some(server.client_builder().build().await));
        crate::extras::features::warm_account_store(&handler.state, &ctx).await;
        let pushed = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::Subscriptions { request: None, .. })
            )
        })
        .await;
        assert!(pushed.is_some(), "no login push");

        ctx.set_client(None);
        let cleared = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::Subscriptions { request: None, subscriptions })
                    if subscriptions.is_empty()
            )
        })
        .await;
        assert!(cleared.is_some(), "no logout push");
    }

    #[tokio::test]
    async fn add_to_a_room_that_is_not_joined_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
        let request = RequestId::next();

        handler
            .handle(
                ExtrasCmd::AddSubscription {
                    request,
                    room: RoomId::from("!nope:localhost"),
                    word: SubscriptionWord("notidoc".to_owned()),
                    days: 7,
                },
                &ctx,
            )
            .await;

        let answer = await_event(
            &mut rx,
            Duration::from_secs(5),
            move |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request),
        )
        .await;
        match answer {
            Some(Event::Error { kind, .. }) => {
                assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
            }
            other => panic!("expected an error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn add_to_a_joined_room_answers_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let sdk_room = matrix_sdk::ruma::RoomId::parse("!a:localhost").unwrap();
        server.sync_joined_room(&client, &sdk_room).await;
        let (events, mut rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let handler = ExtrasHandler::default();
        ctx.set_client(Some(client));
        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: RequestId::next(),
                    feature: FeatureId::MessageSubscriptions,
                    enabled: true,
                },
                &ctx,
            )
            .await;
        let request = RequestId::next();

        handler
            .handle(
                ExtrasCmd::AddSubscription {
                    request,
                    room: RoomId::from("!a:localhost"),
                    word: SubscriptionWord(" notidoc ".to_owned()),
                    days: 7,
                },
                &ctx,
            )
            .await;

        let answer = await_event(&mut rx, Duration::from_secs(5), move |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::Subscriptions { request: Some(r), .. }) if *r == request
            )
        })
        .await;
        match answer {
            Some(Event::Extras(ExtrasEvt::Subscriptions { subscriptions, .. })) => {
                assert_eq!(subscriptions.len(), 1);
                assert_eq!(subscriptions[0].word.0, "notidoc");
                assert_eq!(subscriptions[0].days, 7);
            }
            other => panic!("expected the list, got {other:?}"),
        }
    }
}
