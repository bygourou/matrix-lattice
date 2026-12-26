//! Timed mutes of a room (W10 mute for a time), persisted in the extras store. A timed mute sets
//! the notification mode of the room to `Mute` and keeps the mode the room had; when the time is
//! up, that mode comes back: at the time itself, or at the first login after it. The handler in
//! `mod.rs` only dispatches here.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::{Client, Room};

use crate::api::extras::{FeatureId, MuteDuration, TimedMute};
use crate::api::rooms::NotifyMode;
use crate::api::{Area, Event, ExtrasEvt, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::{ExtrasStore, StoredMute, now_millis_u64};

/// Key of the task that restores the timed mutes of the account. One per account: each start
/// replaces the previous one.
const EXPIRY_TASK: &str = "extras-mute-expiry";
/// The longest the expiry task sleeps before it looks again, so a change of the clock is seen soon.
const MAX_WAIT: Duration = Duration::from_secs(60);
/// How long the expiry task waits before it tries again after a failure.
const RETRY_WAIT: Duration = Duration::from_secs(60);
/// Failed restores of one room in a row before its timed mute is dropped and the UI is told.
const GIVE_UP_AFTER: u32 = 5;

/// Handles `ExtrasCmd::MuteRoom`: mutes the room for `duration`, then answers with the timed mutes.
pub(super) async fn mute(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    duration: MuteDuration,
    ctx: &CoreCtx,
) {
    let _order = state.mute_order.lock().await;
    let result = mute_room(state, &room, duration, ctx).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::UnmuteRoom`: restores the mode the room had, then answers with the timed
/// mutes.
pub(super) async fn unmute(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    ctx: &CoreCtx,
) {
    let _order = state.mute_order.lock().await;
    let result = unmute_room(state, &room, ctx).await;
    answer(request, result, ctx);
}

/// Stops the expiry of the account that logs out, forgets its failed restores, and pushes that no
/// timed mute is left.
pub(super) fn logout(state: &Arc<StoreState>, ctx: &CoreCtx) {
    ctx.abort_task(EXPIRY_TASK);
    features::lock(&state.mute_failures).clear();
    ctx.emit(Event::Extras(ExtrasEvt::TimedMutes {
        request: None,
        mutes: Vec::new(),
    }));
}

/// At login: starts the expiry of the account. Its first pass restores the timed mutes that ran
/// out while logged out and pushes the timed mutes of the account. It runs in its own task, so the
/// login pushes that hold their locks are not held up by it.
pub(super) fn at_login(state: &Arc<StoreState>, ctx: &CoreCtx, owner: &str) {
    start_expiry(state, ctx, owner);
}

/// Sets the room to `Mute` after storing the mode to restore.
///
/// A room already under a timed mute keeps the mode stored first, and only its end moves. A room
/// the user had muted by hand stores `mute`: when the timed mute ends, the room is muted again, so
/// the user's own mute is kept.
async fn mute_room(
    state: &Arc<StoreState>,
    room: &RoomId,
    duration: MuteDuration,
    ctx: &CoreCtx,
) -> Result<Vec<TimedMute>, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    // The client is taken once for the whole operation: every SDK call below uses this one, and
    // it must still belong to the owner the store is for.
    let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let existing = {
        let (store, room) = (Arc::clone(&store), room.clone());
        features::blocking(move || {
            if !store.enabled_features()?.contains(&FeatureId::TimedMute) {
                return Err(ExtrasError::FeatureOff);
            }
            store.timed_mute(&room)
        })
        .await?
    };
    same_account(&client, &owner)?;
    let previous = match &existing {
        Some(stored) => stored.previous.clone(),
        None => key_of(current_mode(room, &client).await?).to_owned(),
    };
    let until_ms = duration
        .millis()
        .map(|ms| now_millis_u64().saturating_add(ms));
    {
        let (store, room) = (Arc::clone(&store), room.clone());
        features::blocking(move || store.start_timed_mute(&room, &previous, until_ms)).await?;
    }
    if let Err(err) = set_mode(room, NotifyMode::Mute, &client).await {
        match &existing {
            Some(stored) => roll_back(&store, room, stored).await,
            None => discard(&store, room).await,
        }
        start_expiry(state, ctx, &owner);
        return Err(err);
    }
    start_expiry(state, ctx, &owner);
    list(&store).await
}

/// Restores the mode a timed mute saved, and ends the mute. Does nothing for a room without a
/// timed mute. A mode the user chose since the mute is kept.
async fn unmute_room(
    state: &Arc<StoreState>,
    room: &RoomId,
    ctx: &CoreCtx,
) -> Result<Vec<TimedMute>, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
    same_account(&client, &owner)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let existing = {
        let (store, room) = (Arc::clone(&store), room.clone());
        features::blocking(move || store.timed_mute(&room)).await?
    };
    if let Some(stored) = existing {
        restore_if_muted(room, &stored.previous, &client).await?;
        remove_row(&store, room).await?;
    }
    start_expiry(state, ctx, &owner);
    list(&store).await
}

/// Starts the expiry task of `owner`, replacing the previous one.
fn start_expiry(state: &Arc<StoreState>, ctx: &CoreCtx, owner: &str) {
    let task = tokio::spawn(run_expiry(Arc::clone(state), ctx.clone(), owner.to_owned()));
    ctx.replace_task(EXPIRY_TASK, task.abort_handle());
}

/// Runs the expiry of `owner` until none of its timed mutes is left or the account changes. Each
/// pass sleeps until the next end, at most [`MAX_WAIT`], or [`RETRY_WAIT`] after a failure.
async fn run_expiry(state: Arc<StoreState>, ctx: CoreCtx, owner: String) {
    loop {
        let wait = match settle(&state, &ctx, &owner).await {
            Ok(Some(wait)) => wait,
            Ok(None) => return,
            Err(err) => {
                tracing::warn!(error = %err, "timed mutes could not be restored");
                RETRY_WAIT
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// One pass of the expiry of `owner`: restores the timed mutes that are due, then pushes the timed
/// mutes left. Returns the wait before the next pass, or `None` when no timed mute with an end is
/// left, or when `owner` is no longer the logged-in account (then nothing is touched or pushed).
///
/// A due row that fails to restore stays, and the other rows are still settled. The push is made
/// anyway, and the first failure is returned after it, so the caller retries at [`RETRY_WAIT`].
/// A row that failed [`GIVE_UP_AFTER`] times in a row is dropped and the UI is told.
async fn settle(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
) -> Result<Option<Duration>, ExtrasError> {
    let _order = state.mute_order.lock().await;
    let Some(client) = ctx.client() else {
        return Ok(None);
    };
    if same_account(&client, owner).is_err() {
        return Ok(None);
    }
    let store = features::open_for(state, owner.to_owned(), ctx).await?;
    let rows = {
        let store = Arc::clone(&store);
        features::blocking(move || store.timed_mutes()).await?
    };
    let now = now_millis_u64();
    let (mut due, waiting): (Vec<StoredMute>, Vec<StoredMute>) = rows
        .into_iter()
        .partition(|row| row.until_ms.is_some_and(|until| until <= now));
    due.sort_by_key(|row| row.until_ms);
    let next = next_wait(&waiting, now);
    let mut first_error = None;
    for row in due {
        if same_account(&client, owner).is_err() {
            return Ok(None);
        }
        let outcome = match restore_if_muted(&row.room, &row.previous, &client).await {
            Ok(()) => remove_row(&store, &row.room).await,
            Err(err) => Err(err),
        };
        match outcome {
            Ok(()) => clear_failures(state, &row.room),
            Err(err) if count_failure(state, &row.room) < GIVE_UP_AFTER => {
                first_error.get_or_insert(err);
            }
            Err(err) => {
                // The room is not named in the log: the timed mute is dropped.
                tracing::warn!(error = %err, "timed mute dropped after repeated failures");
                ctx.error(Area::Extras, None, err.kind());
                clear_failures(state, &row.room);
                if let Err(err) = remove_row(&store, &row.room).await {
                    first_error.get_or_insert(err);
                }
            }
        }
    }
    let left = list(&store).await;
    if same_account(&client, owner).is_err() {
        return Ok(None);
    }
    match (left, first_error) {
        (Ok(mutes), first) => {
            ctx.emit(Event::Extras(ExtrasEvt::TimedMutes {
                request: None,
                mutes,
            }));
            match first {
                None => Ok(next),
                Some(err) => Err(err),
            }
        }
        (Err(err), first) => Err(first.unwrap_or(err)),
    }
}

/// The wait until the end of the next of `waiting` timed mutes, at most [`MAX_WAIT`]: `None` when
/// none of them ends.
fn next_wait(waiting: &[StoredMute], now_ms: u64) -> Option<Duration> {
    waiting
        .iter()
        .filter_map(|row| row.until_ms)
        .min()
        .map(|until| remaining(until, now_ms).min(MAX_WAIT))
}

/// The time left until `until_ms`, counted from `now_ms`: zero once it has come.
fn remaining(until_ms: u64, now_ms: u64) -> Duration {
    Duration::from_millis(until_ms.saturating_sub(now_ms))
}

/// Fails when `client` is not the client of `owner`: the account changed since the owner was read.
fn same_account(client: &Client, owner: &str) -> Result<(), ExtrasError> {
    match client.user_id().map(ToString::to_string).as_deref() {
        Some(user) if user == owner => Ok(()),
        _ => Err(ExtrasError::NoAccount),
    }
}

/// Counts one more failed restore of `room` in a row, and returns the count.
fn count_failure(state: &StoreState, room: &RoomId) -> u32 {
    let mut failures = features::lock(&state.mute_failures);
    let count = failures.entry(room.as_str().to_owned()).or_insert(0);
    *count += 1;
    *count
}

/// Forgets the failed restores of `room`.
fn clear_failures(state: &StoreState, room: &RoomId) {
    features::lock(&state.mute_failures).remove(room.as_str());
}

/// Removes the timed mute row of a room.
async fn remove_row(store: &Arc<ExtrasStore>, room: &RoomId) -> Result<(), ExtrasError> {
    let (store, room) = (Arc::clone(store), room.clone());
    features::blocking(move || store.remove_timed_mute(&room)).await
}

/// Removes the timed mute row of a room whose mode could not be set. A failure here is logged:
/// the row is dropped at its end anyway.
async fn discard(store: &Arc<ExtrasStore>, room: &RoomId) {
    if let Err(err) = remove_row(store, room).await {
        tracing::warn!(error = %err, "timed mute row not removed");
    }
}

/// Puts the row of a timed mute back to what it was before a mute that could not be set. The
/// expiry is armed again by the caller.
async fn roll_back(store: &Arc<ExtrasStore>, room: &RoomId, stored: &StoredMute) {
    let (store, room) = (Arc::clone(store), room.clone());
    let (previous, until_ms) = (stored.previous.clone(), stored.until_ms);
    let restored =
        features::blocking(move || store.start_timed_mute(&room, &previous, until_ms)).await;
    if let Err(err) = restored {
        tracing::warn!(error = %err, "timed mute row not rolled back");
    }
}

/// Puts back the mode a timed mute saved, whatever the room has now. A room the client does not
/// know has no mode to put back.
async fn restore(room: &RoomId, previous: &str, client: &Client) -> Result<(), ExtrasError> {
    match set_mode(room, mode_of(previous), client).await {
        Err(ExtrasError::RoomNotFound) => Ok(()),
        other => other,
    }
}

/// Puts back the mode only while the room is still muted: a mode the user chose since is kept.
async fn restore_if_muted(
    room: &RoomId,
    previous: &str,
    client: &Client,
) -> Result<(), ExtrasError> {
    match current_mode(room, client).await {
        Ok(NotifyMode::Mute) => restore(room, previous, client).await,
        Ok(_) | Err(ExtrasError::RoomNotFound) => Ok(()),
        Err(err) => Err(err),
    }
}

/// The timed mutes of the store, in the contract's form.
async fn list(store: &Arc<ExtrasStore>) -> Result<Vec<TimedMute>, ExtrasError> {
    let store = Arc::clone(store);
    let rows = features::blocking(move || store.timed_mutes()).await?;
    Ok(to_contract(rows))
}

fn to_contract(rows: Vec<StoredMute>) -> Vec<TimedMute> {
    rows.into_iter()
        .map(|row| TimedMute {
            room: row.room,
            until_ms: row.until_ms,
        })
        .collect()
}

/// Answers a mute command with the timed mutes, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<TimedMute>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(mutes) => ctx.emit(Event::Extras(ExtrasEvt::TimedMutes {
            request: Some(request),
            mutes,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// The key of a mode in the store. `Default` is the absence of a room rule.
fn key_of(mode: NotifyMode) -> &'static str {
    match mode {
        NotifyMode::Default => "default",
        NotifyMode::AllMessages => "all",
        NotifyMode::MentionsOnly => "mentions",
        NotifyMode::Mute => "mute",
    }
}

/// The mode of a stored key. An unknown key is `Default`: it removes the room rule.
fn mode_of(key: &str) -> NotifyMode {
    match key {
        "all" => NotifyMode::AllMessages,
        "mentions" => NotifyMode::MentionsOnly,
        "mute" => NotifyMode::Mute,
        _ => NotifyMode::Default,
    }
}

/// The room, if it is known to `client`.
fn find_room(room: &RoomId, client: &Client) -> Result<Room, ExtrasError> {
    // An ID that does not parse cannot name a known room.
    let id = OwnedRoomId::try_from(room.as_str()).map_err(|_| ExtrasError::RoomNotFound)?;
    client.get_room(&id).ok_or(ExtrasError::RoomNotFound)
}

/// The mode in effect: the user-defined one, or `Default` when the room has none.
pub(super) async fn current_mode(
    room: &RoomId,
    client: &Client,
) -> Result<NotifyMode, ExtrasError> {
    let room = find_room(room, client)?;
    let settings = room.client().notification_settings().await;
    let mode = settings
        .get_user_defined_room_notification_mode(room.room_id())
        .await;
    Ok(mode.map_or(NotifyMode::Default, from_sdk))
}

/// Sets the mode of a room through the account push rules. `Default` removes the room's rules.
async fn set_mode(room: &RoomId, mode: NotifyMode, client: &Client) -> Result<(), ExtrasError> {
    let room = find_room(room, client)?;
    let settings = room.client().notification_settings().await;
    let id = room.room_id();
    let outcome = match mode {
        NotifyMode::Default => settings.delete_user_defined_room_rules(id).await,
        NotifyMode::AllMessages => {
            settings
                .set_room_notification_mode(id, RoomNotificationMode::AllMessages)
                .await
        }
        NotifyMode::MentionsOnly => {
            settings
                .set_room_notification_mode(id, RoomNotificationMode::MentionsAndKeywordsOnly)
                .await
        }
        NotifyMode::Mute => {
            settings
                .set_room_notification_mode(id, RoomNotificationMode::Mute)
                .await
        }
    };
    outcome.map_err(|err| ExtrasError::NotificationSettings(err.to_string()))?;
    // The server echoes the change back only on a later sync, and that echo fills the
    // room cache without a notable update: set the cached mode and broadcast one now,
    // so the badge follows at once (see `rooms::notification_mode`). The mode is
    // re-read from this `settings`, which applied the change locally on success; a
    // fresh one (as `room.user_defined_notification_mode` builds) starts from the sync
    // store, which does not hold the change yet.
    let mode = settings.get_user_defined_room_notification_mode(id).await;
    crate::rooms::notification_mode::set_cached_notification_mode(&room, mode).await;
    Ok(())
}

/// Maps the SDK mode to the contract's. A user-defined mode is never `Default`.
fn from_sdk(mode: RoomNotificationMode) -> NotifyMode {
    match mode {
        RoomNotificationMode::AllMessages => NotifyMode::AllMessages,
        RoomNotificationMode::MentionsAndKeywordsOnly => NotifyMode::MentionsOnly,
        RoomNotificationMode::Mute => NotifyMode::Mute,
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::ruma::push::Ruleset;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::ErrorKind;
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    /// A room that stays muted for longer than the tests run.
    const OTHER_ROOM: &str = "!other:localhost";
    /// A room whose timed mute ends before the others.
    const THIRD_ROOM: &str = "!third:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);
    const HOUR_MS: u64 = 3_600_000;

    /// A logged-in context over a mock server synced with the rooms above and the account data
    /// `account`, with its own state.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        state: Arc<StoreState>,
        owner: String,
        _dir: tempfile::TempDir,
    }

    /// A joined room with no events, carrying server unread counts so the badge reads 3.
    fn joined_room() -> Value {
        json!({
            "state": { "events": [] },
            "timeline": { "events": [], "limited": false, "prev_batch": "p" },
            "unread_notifications": { "notification_count": 3, "highlight_count": 1 }
        })
    }

    async fn harness(account: Vec<Value>) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": {
                    "join": {
                        ROOM: joined_room(),
                        OTHER_ROOM: joined_room(),
                        THIRD_ROOM: joined_room(),
                    }
                },
                "account_data": { "events": account },
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let owner = client.user_id().unwrap().to_string();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            state: Arc::new(StoreState::default()),
            owner,
            _dir: dir,
        }
    }

    /// Account data with the server's default push rules, and `rules` added to their kinds
    /// (`override` or `room`). The SDK positions the rules it adds against the default ones, so
    /// they must be there.
    fn account_with(rules: Vec<(&str, Value)>) -> Value {
        let mut global = serde_json::to_value(Ruleset::server_default(matrix_sdk::ruma::user_id!(
            "@example:localhost"
        )))
        .unwrap_or_default();
        if let Some(global) = global.as_object_mut() {
            for (kind, rule) in rules {
                // ruma omits empty kinds (`room` when the server has no default room rules), so
                // the array may be missing: create it, or the rule would be dropped.
                let list = global.entry(kind).or_insert_with(|| json!([]));
                if let Some(list) = list.as_array_mut() {
                    list.push(rule);
                }
            }
        }
        json!({ "type": "m.push_rules", "content": { "global": global } })
    }

    /// Account data with `rule` added to `kind`.
    fn account_rules(kind: &str, rule: Value) -> Value {
        account_with(vec![(kind, rule)])
    }

    /// Account data with a room rule for `ROOM` holding `actions`: `["notify"]` is all messages.
    fn room_rule(actions: Value) -> Value {
        account_rules(
            "room",
            json!({ "rule_id": ROOM, "default": false, "enabled": true, "actions": actions }),
        )
    }

    /// The mute override of `room`, as the server keeps it.
    fn override_mute(room: &str) -> Value {
        json!({
            "rule_id": room,
            "default": false,
            "enabled": true,
            "conditions": [{ "kind": "event_match", "key": "room_id", "pattern": room }],
            "actions": [],
        })
    }

    /// Account data with a mute override for `ROOM`.
    fn mute_rule() -> Value {
        account_rules("override", override_mute(ROOM))
    }

    /// Turns the TimedMute feature on for the account of `h`.
    async fn enable(h: &Harness) {
        let store = features::open_for(&h.state, h.owner.clone(), &h.ctx)
            .await
            .unwrap();
        store.set_feature(FeatureId::TimedMute, true).unwrap();
    }

    /// The store of the account of `h`.
    async fn store_of(h: &Harness) -> Arc<ExtrasStore> {
        features::open_for(&h.state, h.owner.clone(), &h.ctx)
            .await
            .unwrap()
    }

    /// The answer to `request`: the timed mutes, or the error it gave.
    async fn answer_to(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, move |evt| match evt {
            Event::Extras(ExtrasEvt::TimedMutes {
                request: Some(r), ..
            }) => *r == request,
            Event::Error {
                request: Some(r), ..
            } => *r == request,
            _ => false,
        })
        .await
    }

    /// The timed mutes of an answer to `request`, panicking on anything else.
    fn mutes_of(answer: Option<Event>) -> Vec<TimedMute> {
        match answer {
            Some(Event::Extras(ExtrasEvt::TimedMutes { mutes, .. })) => mutes,
            other => panic!("expected TimedMutes, got {other:?}"),
        }
    }

    /// Mounts a mock for `verb` on the push rules of the room, answering with an empty body.
    async fn mount_push_rules(h: &Harness, verb: &str, kind: &str) {
        Mock::given(method(verb))
            .and(path_regex(format!(
                r"^/_matrix/client/v3/pushrules/global/{kind}/.*$"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(h.server.server())
            .await;
    }

    /// Mounts a mock for `verb` on the push rules of `kind` that refuses the request.
    async fn mount_refusing(h: &Harness, verb: &str, kind: &str) {
        Mock::given(method(verb))
            .and(path_regex(format!(
                r"^/_matrix/client/v3/pushrules/global/{kind}/.*$"
            )))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "refused",
            })))
            .mount(h.server.server())
            .await;
    }

    /// The paths of the requests the mock server got for the room rules with `verb`, in order.
    async fn push_rule_paths(h: &Harness, verb: &str, kind: &str) -> Vec<String> {
        let requests = h
            .server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        requests
            .iter()
            .filter(|req| {
                req.method.as_str() == verb
                    && req
                        .url
                        .path()
                        .contains(&format!("/pushrules/global/{kind}/"))
            })
            .map(|req| req.url.path().to_owned())
            .collect()
    }

    /// The requests the mock server got for the room rules with `verb`.
    async fn push_rule_requests(h: &Harness, verb: &str, kind: &str) -> usize {
        push_rule_paths(h, verb, kind).await.len()
    }

    /// The end of the next timed mute of the store, as the expiry computes it at `now_ms`.
    async fn next_end(h: &Harness, now_ms: u64) -> Option<Duration> {
        let rows = store_of(h).await.timed_mutes().unwrap();
        next_wait(&rows, now_ms)
    }

    #[tokio::test]
    async fn mute_sets_mute_and_stores_previous_mode() {
        let mut h = harness(Vec::new()).await;
        enable(&h).await;
        mount_push_rules(&h, "PUT", "override").await;
        let request = RequestId::next();

        mute(
            &h.state,
            request,
            RoomId::from(ROOM),
            MuteDuration::OneHour,
            &h.ctx,
        )
        .await;

        let mutes = mutes_of(answer_to(&mut h.rx, request).await);
        assert_eq!(mutes.len(), 1);
        assert_eq!(mutes[0].room, RoomId::from(ROOM));
        assert!(mutes[0].until_ms.is_some());
        let stored = store_of(&h).await.timed_mute(&RoomId::from(ROOM)).unwrap();
        assert_eq!(stored.map(|row| row.previous), Some("default".to_owned()));
        assert!(push_rule_requests(&h, "PUT", "override").await >= 1);
    }

    /// Waits for a room-info notable update of `ROOM` on `updates`, within `TIMEOUT`.
    async fn notable_for_room(
        updates: &mut broadcast::Receiver<matrix_sdk_base::RoomInfoNotableUpdate>,
    ) -> bool {
        tokio::time::timeout(TIMEOUT, async {
            loop {
                match updates.recv().await {
                    Ok(update) if update.room_id.as_str() == ROOM => return true,
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return false,
                }
            }
        })
        .await
        .is_ok()
    }

    /// Muting through the timed-mute path zeroes the badge at once, with no further sync:
    /// the change fills the cached mode the badge reads and emits the room-info notable
    /// update the room list feed re-reads the room on. The mock server only answers the
    /// push-rules write, it sends no sync echo.
    #[tokio::test]
    async fn timed_mute_badge_refreshes_without_sync() {
        let mut h = harness(Vec::new()).await;
        enable(&h).await;
        mount_push_rules(&h, "PUT", "override").await;
        let client = h.ctx.client().unwrap();
        let room_id = RoomId::from(ROOM);
        let room = find_room(&room_id, &client).unwrap();
        assert_eq!(crate::rooms::unread_messages(&room), 3);
        assert_eq!(crate::rooms::unread_mentions(&room), 1);
        let mut updates = client.room_info_notable_update_receiver();

        let request = RequestId::next();
        mute(&h.state, request, room_id, MuteDuration::OneHour, &h.ctx).await;
        answer_to(&mut h.rx, request).await;

        assert_eq!(
            room.cached_user_defined_notification_mode(),
            Some(RoomNotificationMode::Mute)
        );
        assert_eq!(crate::rooms::unread_messages(&room), 0);
        assert_eq!(crate::rooms::unread_mentions(&room), 0);
        assert!(
            notable_for_room(&mut updates).await,
            "no notable update on mute"
        );
    }

    /// Unmuting a timed mute brings the badge back at once, with no further sync: the
    /// restore clears the cached mode the badge reads and emits the room-info notable
    /// update the room list feed re-reads the room on. The account data holds the mute
    /// override, as the existing unmute tests set it up, and the cached mode is preset
    /// to `Mute`, as sliding sync fills it on sync.
    #[tokio::test]
    async fn timed_unmute_badge_refreshes_without_sync() {
        let mut h = harness(vec![mute_rule()]).await;
        let room_id = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room_id, "default", None)
            .unwrap();
        mount_push_rules(&h, "DELETE", "override").await;
        mount_push_rules(&h, "DELETE", "room").await;
        let client = h.ctx.client().unwrap();
        let room = find_room(&room_id, &client).unwrap();
        room.update_cached_user_defined_notification_mode(RoomNotificationMode::Mute);
        assert_eq!(crate::rooms::unread_messages(&room), 0);
        assert_eq!(crate::rooms::unread_mentions(&room), 0);
        let mut updates = client.room_info_notable_update_receiver();

        let unmuted = RequestId::next();
        unmute(&h.state, unmuted, room_id, &h.ctx).await;
        answer_to(&mut h.rx, unmuted).await;

        assert_eq!(room.cached_user_defined_notification_mode(), None);
        assert_eq!(crate::rooms::unread_messages(&room), 3);
        assert_eq!(crate::rooms::unread_mentions(&room), 1);
        assert!(
            notable_for_room(&mut updates).await,
            "no notable update on unmute"
        );
    }

    #[tokio::test]
    async fn mute_twice_keeps_original_previous_mode() {
        let mut h = harness(vec![room_rule(json!(["notify"]))]).await;
        enable(&h).await;
        mount_push_rules(&h, "PUT", "override").await;
        // Muting deletes the room's other custom rules: the room rule goes.
        mount_push_rules(&h, "DELETE", "room").await;
        let first = RequestId::next();
        mute(
            &h.state,
            first,
            RoomId::from(ROOM),
            MuteDuration::OneHour,
            &h.ctx,
        )
        .await;
        answer_to(&mut h.rx, first).await;
        let second = RequestId::next();

        mute(
            &h.state,
            second,
            RoomId::from(ROOM),
            MuteDuration::EightHours,
            &h.ctx,
        )
        .await;

        // The mode from before the first mute is kept; only the end moves.
        let mutes = mutes_of(answer_to(&mut h.rx, second).await);
        assert_eq!(mutes.len(), 1);
        let stored = store_of(&h).await.timed_mute(&RoomId::from(ROOM)).unwrap();
        assert_eq!(stored.map(|row| row.previous), Some("all".to_owned()));
    }

    #[tokio::test]
    async fn set_mode_failure_rolls_back_row() {
        let mut h = harness(vec![room_rule(json!(["notify"]))]).await;
        enable(&h).await;
        let room = RoomId::from(ROOM);
        let far = now_millis_u64() + 8 * HOUR_MS;
        store_of(&h)
            .await
            .start_timed_mute(&room, "all", Some(far))
            .unwrap();
        mount_push_rules(&h, "DELETE", "room").await;
        mount_refusing(&h, "PUT", "override").await;
        let request = RequestId::next();

        mute(
            &h.state,
            request,
            room.clone(),
            MuteDuration::OneHour,
            &h.ctx,
        )
        .await;

        assert!(matches!(
            answer_to(&mut h.rx, request).await,
            Some(Event::Error { .. })
        ));
        // The row is as it was before the mute: same mode, same end.
        let row = store_of(&h).await.timed_mute(&room).unwrap().unwrap();
        assert_eq!((row.previous.as_str(), row.until_ms), ("all", Some(far)));
    }

    #[tokio::test]
    async fn unmute_restores_previous_mode() {
        // A timed mute of "all messages" is running: the account data holds its override. The
        // mock server does not echo the pushes back, so the account data is set up directly.
        let mut h = harness(vec![mute_rule()]).await;
        enable(&h).await;
        let room = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room, "all", None)
            .unwrap();
        mount_push_rules(&h, "DELETE", "override").await;
        mount_push_rules(&h, "PUT", "room").await;
        let unmuted = RequestId::next();

        unmute(&h.state, unmuted, room.clone(), &h.ctx).await;

        assert!(mutes_of(answer_to(&mut h.rx, unmuted).await).is_empty());
        assert!(push_rule_requests(&h, "PUT", "room").await >= 1);
        assert_eq!(store_of(&h).await.timed_mute(&room).unwrap(), None);
    }

    #[tokio::test]
    async fn unmute_after_user_changed_mode_keeps_user_mode() {
        // The user chose "all messages" after the timed mute: that mode is kept, and nothing is
        // pushed for the room.
        let mut h = harness(vec![room_rule(json!(["notify"]))]).await;
        let room = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room, "mentions", Some(now_millis_u64() + HOUR_MS))
            .unwrap();
        mount_push_rules(&h, "DELETE", "room").await;
        mount_push_rules(&h, "DELETE", "override").await;
        mount_push_rules(&h, "PUT", "room").await;
        let unmuted = RequestId::next();

        unmute(&h.state, unmuted, room.clone(), &h.ctx).await;

        assert!(mutes_of(answer_to(&mut h.rx, unmuted).await).is_empty());
        assert_eq!(push_rule_requests(&h, "PUT", "room").await, 0);
        assert_eq!(push_rule_requests(&h, "DELETE", "override").await, 0);
        assert_eq!(push_rule_requests(&h, "DELETE", "room").await, 0);
        assert_eq!(store_of(&h).await.timed_mute(&room).unwrap(), None);
    }

    #[tokio::test]
    async fn unmute_of_earliest_rearms() {
        // The earliest timed mute is waiting for 30 s; the expiry waits for it. Once it is
        // unmuted, the expiry waits for the next one, which is capped at MAX_WAIT.
        let mut h = harness(vec![mute_rule()]).await;
        let now = now_millis_u64();
        let store = store_of(&h).await;
        store
            .start_timed_mute(&RoomId::from(ROOM), "all", Some(now + 30_000))
            .unwrap();
        store
            .start_timed_mute(
                &RoomId::from(OTHER_ROOM),
                "default",
                Some(now + 2 * HOUR_MS),
            )
            .unwrap();
        assert_eq!(next_end(&h, now).await, Some(Duration::from_secs(30)));
        mount_push_rules(&h, "DELETE", "override").await;
        mount_push_rules(&h, "PUT", "room").await;
        let unmuted = RequestId::next();

        unmute(&h.state, unmuted, RoomId::from(ROOM), &h.ctx).await;

        assert_eq!(mutes_of(answer_to(&mut h.rx, unmuted).await).len(), 1);
        assert_eq!(next_end(&h, now).await, Some(MAX_WAIT));
    }

    #[tokio::test]
    async fn earlier_new_mute_rearms() {
        // A room waits for 30 s. A new mute ends later: the expiry keeps waiting for the earlier
        // end. (A duration is at least one hour, so a new mute can't end before the 30 s one.)
        let mut h = harness(Vec::new()).await;
        enable(&h).await;
        mount_push_rules(&h, "PUT", "override").await;
        let now = now_millis_u64();
        store_of(&h)
            .await
            .start_timed_mute(&RoomId::from(OTHER_ROOM), "default", Some(now + 30_000))
            .unwrap();
        let request = RequestId::next();

        mute(
            &h.state,
            request,
            RoomId::from(ROOM),
            MuteDuration::OneHour,
            &h.ctx,
        )
        .await;

        assert_eq!(mutes_of(answer_to(&mut h.rx, request).await).len(), 2);
        assert_eq!(next_end(&h, now).await, Some(Duration::from_secs(30)));
    }

    #[tokio::test]
    async fn several_rooms_expire_earliest_first_and_rearm() {
        let h = harness(vec![account_with(vec![
            ("override", override_mute(ROOM)),
            ("override", override_mute(THIRD_ROOM)),
        ])])
        .await;
        // The store is opened before `now` is read: the open is slow under load, and the wait is
        // counted from `now`.
        let store = store_of(&h).await;
        let now = now_millis_u64();
        store
            .start_timed_mute(&RoomId::from(ROOM), "default", Some(now - 1_000))
            .unwrap();
        store
            .start_timed_mute(&RoomId::from(THIRD_ROOM), "default", Some(now - 2_000))
            .unwrap();
        store
            .start_timed_mute(&RoomId::from(OTHER_ROOM), "default", Some(now + 30_000))
            .unwrap();
        mount_push_rules(&h, "DELETE", "override").await;

        let wait = settle(&h.state, &h.ctx, &h.owner).await.unwrap();
        let settled = now_millis_u64();

        // Only the room that is still waiting is left: the expiry rearms for its end. Settle read
        // the clock between `now` and `settled`, so the wait is bounded by both: no fixed tolerance.
        let wait = wait.expect("a timed mute is still running");
        let until = now + 30_000;
        assert!(
            remaining(until, settled) <= wait && wait <= remaining(until, now),
            "{wait:?}"
        );
        let rows = store_of(&h).await.timed_mutes().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].room, RoomId::from(OTHER_ROOM));
        // The earliest end was restored first.
        let deleted = push_rule_paths(&h, "DELETE", "override").await;
        let third = deleted.iter().position(|path| path.contains("third"));
        let room = deleted.iter().position(|path| path.contains("room"));
        assert!(
            matches!((third, room), (Some(a), Some(b)) if a < b),
            "{deleted:?}"
        );
    }

    #[tokio::test]
    async fn expiry_restores_only_when_still_muted() {
        // The room is still muted: its previous mode (no rule) comes back.
        let h = harness(vec![mute_rule()]).await;
        let room = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room, "default", Some(1))
            .unwrap();
        Mock::given(method("DELETE"))
            .and(path_regex(r"^/_matrix/client/v3/pushrules/global/.*$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(h.server.server())
            .await;

        let next = settle(&h.state, &h.ctx, &h.owner).await.unwrap();

        assert_eq!(next, None);
        assert_eq!(store_of(&h).await.timed_mute(&room).unwrap(), None);
        // The default mode is the absence of the room's rules: they are deleted.
        let deleted = push_rule_requests(&h, "DELETE", "override").await
            + push_rule_requests(&h, "DELETE", "room").await;
        assert!(deleted >= 1, "no rule deleted");
    }

    #[tokio::test]
    async fn expiry_keeps_a_mode_chosen_since_the_mute() {
        // The room is not muted any more: the user chose a mode, and it is kept.
        let mut h = harness(vec![room_rule(json!(["notify"]))]).await;
        let room = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room, "default", Some(1))
            .unwrap();

        let next = settle(&h.state, &h.ctx, &h.owner).await.unwrap();

        assert_eq!(next, None);
        assert_eq!(store_of(&h).await.timed_mute(&room).unwrap(), None);
        assert_eq!(push_rule_requests(&h, "DELETE", "room").await, 0);
        // The pass is pushed to the UI.
        let pushed = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::TimedMutes { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            pushed,
            Some(Event::Extras(ExtrasEvt::TimedMutes {
                request: None,
                mutes: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn feature_off_at_expiry_still_restores() {
        // The feature is off (the default): the timed mute made before still ends and restores.
        let h = harness(vec![mute_rule()]).await;
        let room = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room, "default", Some(1))
            .unwrap();
        mount_push_rules(&h, "DELETE", "override").await;

        assert_eq!(settle(&h.state, &h.ctx, &h.owner).await.unwrap(), None);

        assert_eq!(store_of(&h).await.timed_mute(&room).unwrap(), None);
        assert!(push_rule_requests(&h, "DELETE", "override").await >= 1);
    }

    #[tokio::test]
    async fn owner_switch_during_settle_keeps_row() {
        // The pass is for an account that is no longer the logged-in one: its rows are not
        // touched, and nothing is restored or pushed for it.
        let h = harness(vec![mute_rule()]).await;
        let room = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room, "default", Some(1))
            .unwrap();
        mount_push_rules(&h, "DELETE", "override").await;

        let result = settle(&h.state, &h.ctx, "@someone-else:localhost").await;

        assert!(matches!(result, Ok(None)));
        assert!(store_of(&h).await.timed_mute(&room).unwrap().is_some());
        assert_eq!(push_rule_requests(&h, "DELETE", "override").await, 0);
    }

    #[tokio::test]
    async fn restore_failure_keeps_row_then_drops_after_five() {
        let mut h = harness(vec![mute_rule()]).await;
        let room = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room, "all", Some(1))
            .unwrap();
        mount_refusing(&h, "DELETE", "override").await;

        for attempt in 1..GIVE_UP_AFTER {
            assert!(
                settle(&h.state, &h.ctx, &h.owner).await.is_err(),
                "attempt {attempt} should fail"
            );
            assert!(
                store_of(&h).await.timed_mute(&room).unwrap().is_some(),
                "the row must stay after attempt {attempt}"
            );
        }
        // The fifth failure in a row drops the row, and the UI is told.
        assert!(settle(&h.state, &h.ctx, &h.owner).await.is_ok());
        assert_eq!(store_of(&h).await.timed_mute(&room).unwrap(), None);
        let told = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Error {
                    area: Area::Extras,
                    request: None,
                    ..
                }
            )
        })
        .await;
        assert!(told.is_some(), "no error event for the dropped timed mute");
    }

    #[tokio::test]
    async fn expired_rows_are_restored_at_login() {
        let mut h = harness(vec![mute_rule()]).await;
        let room = RoomId::from(ROOM);
        store_of(&h)
            .await
            .start_timed_mute(&room, "all", Some(1))
            .unwrap();
        mount_push_rules(&h, "PUT", "room").await;
        mount_push_rules(&h, "DELETE", "override").await;

        at_login(&h.state, &h.ctx, &h.owner);

        let pushed = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::TimedMutes { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            pushed,
            Some(Event::Extras(ExtrasEvt::TimedMutes {
                request: None,
                mutes: Vec::new(),
            }))
        );
        assert!(push_rule_requests(&h, "PUT", "room").await >= 1);
        assert_eq!(store_of(&h).await.timed_mute(&room).unwrap(), None);
    }

    #[tokio::test]
    async fn forever_has_no_timer() {
        let mut h = harness(Vec::new()).await;
        enable(&h).await;
        mount_push_rules(&h, "PUT", "override").await;
        let request = RequestId::next();

        mute(
            &h.state,
            request,
            RoomId::from(ROOM),
            MuteDuration::Forever,
            &h.ctx,
        )
        .await;

        let mutes = mutes_of(answer_to(&mut h.rx, request).await);
        assert_eq!(mutes[0].until_ms, None);
        // Nothing to wait for: the expiry ends at once.
        assert_eq!(settle(&h.state, &h.ctx, &h.owner).await.unwrap(), None);
    }

    #[tokio::test]
    async fn feature_off_refuses() {
        let mut h = harness(Vec::new()).await;
        let request = RequestId::next();

        mute(
            &h.state,
            request,
            RoomId::from(ROOM),
            MuteDuration::OneHour,
            &h.ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut h.rx, request).await,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind: ErrorKind::Other("the feature is off for this account".into()),
            })
        );
        assert!(store_of(&h).await.timed_mutes().unwrap().is_empty());
    }

    #[tokio::test]
    async fn logout_stops_the_expiry() {
        let mut h = harness(Vec::new()).await;
        let room = RoomId::from(ROOM);
        let store = store_of(&h).await;
        store
            .start_timed_mute(&room, "default", Some(now_millis_u64() + 300))
            .unwrap();
        at_login(&h.state, &h.ctx, &h.owner);
        assert!(h.ctx.has_task(EXPIRY_TASK));

        logout(&h.state, &h.ctx);
        let pushed = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Extras(ExtrasEvt::TimedMutes { request: None, mutes }) if mutes.is_empty())
        })
        .await;
        assert!(pushed.is_some(), "no logout push of the timed mutes");
        // The expiry task is aborted and forgotten, so nothing restores the row after its end. No
        // sleep: the registration is the state that stops the expiry, and it is checked directly.
        assert!(!h.ctx.has_task(EXPIRY_TASK));
        assert!(store.timed_mute(&room).unwrap().is_some());
    }

    #[test]
    fn remaining_is_the_time_left() {
        assert_eq!(remaining(1_500, 1_000), Duration::from_millis(500));
        assert_eq!(remaining(1_000, 1_500), Duration::ZERO);
    }
}
