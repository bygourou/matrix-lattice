//! The Message reminders mod: the reminders of the account in the encrypted store, and the task
//! that fires them.
//!
//! **Exactly once.** A reminder fires by a claim: one store transaction marks it fired, and the
//! `Due` event leaves in the same blocking call. The task may be aborted at any await (a login, a
//! logout, a change of the list), but not inside that call, so a claim is never left without its
//! event, and a second pass finds nothing to claim. A crash between the two is the one case where
//! the notification is lost: the reminder then stays in the list as fired.
//!
//! **Missed.** Nothing fires while the app is closed, the account signed out or the feature off.
//! The waiting reminders are kept, and the late ones fire at the next start, marked missed.
//!
//! **Previews.** The text shown comes from the message as it is now: it is read again when the
//! reminder is due, at login and when the list is read, and follows the edits and deletions of the
//! sync meanwhile. It lives in the store only, and is never logged.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{StreamExt, stream};
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId, UserId as SdkUserId};
use matrix_sdk::{Client, Room, RoomState};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::api::extras::{
    FeatureId, MessageRemindersCmd, MessageRemindersEvt, MessageRemindersSettings, REMINDERS_MAX,
    Reminder, ReminderText,
};
use crate::api::rooms::NotifyMode;
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId};
use crate::ctx::{CoreCtx, Tap};
use crate::search::resolve::{is_redacted, latest_message, message_body};

use super::super::error::ExtrasError;
use super::super::features::{self, StoreState};
use super::super::store::{
    ExtrasStore, ModSettings, feature_on, from_column, now_millis_u64, to_column,
};
use super::super::{logger, mute, status};
use super::{Account, ModHooks};

/// Where the settings are stored.
const SETTINGS: ModSettings<MessageRemindersSettings> =
    ModSettings::new("mod.message_reminders.settings");

/// Key of the task that fires the reminders. One per account: each start replaces the previous one.
const FIRE_TASK: &str = "extras-reminders-fire";
/// Key of the task that looks at the messages again.
const CHECK_TASK: &str = "extras-reminders-check";
/// Key of the task that follows the edits and deletions of the sync.
const FOLLOW_TASK: &str = "extras-reminders-follow";

/// The longest the task sleeps before it looks again: the sleep does not count the time the
/// computer is suspended, nor a change of the clock.
const MAX_WAIT: Duration = Duration::from_secs(60);
/// How long the task waits before it tries again after a failure of the store.
const RETRY_WAIT: Duration = Duration::from_secs(60);
/// A reminder fired this long after its time is a missed one.
const MISSED_AFTER_MS: u64 = 2 * 60 * 1000;
/// How long a message is looked for before a reminder is shown without its text.
const LOOK_TIMEOUT: Duration = Duration::from_secs(12);
/// How long one request of a look may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
/// How many messages are looked for at once.
const LOOKS: usize = 4;
/// Characters of the message kept as its preview.
const PREVIEW_CHARS: usize = 200;
/// The reminders that fired kept in the list: the oldest ones go.
const FIRED_KEPT: i64 = 50;
/// The furthest a reminder can be set: ten years.
const FURTHEST_MS: u64 = 10 * 366 * 24 * 3600 * 1000;

/// The columns of a [`Stored`], in order.
const COLUMNS: &str =
    "room, event, room_name, sender, sender_name, preview, gone, due_ms, fired_ms, rev";

/// The state of the mod.
#[derive(Debug, Default)]
pub(in crate::extras) struct Mod {
    /// Held across a change or a read and its answer, and across a claim and its push, so the
    /// lists leave in the order the store changed. Never held across a request. Taken before the
    /// cache lock of the state when both are needed.
    order: tokio::sync::Mutex<()>,
    /// The messages that have a reminder, so the sync only reaches the store for one of them.
    watched: Mutex<HashSet<(RoomId, EventId)>>,
}

impl ModHooks for Mod {
    const MIGRATIONS: &'static [&'static str] = &["CREATE TABLE mod_message_reminders_items (\
         room TEXT NOT NULL, event TEXT NOT NULL, room_name TEXT NOT NULL, sender TEXT NOT NULL, \
         sender_name TEXT NOT NULL, preview TEXT, gone INTEGER NOT NULL, due_ms INTEGER NOT NULL, \
         created_ms INTEGER NOT NULL, fired_ms INTEGER, rev INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (room, event))"];

    async fn login(&self, account: &Account) {
        {
            let _order = self.order.lock().await;
            if let Some(settings) = account
                .read("message reminders settings", |s| SETTINGS.read(s))
                .await
            {
                account.push(settings_event(None, settings));
            }
            if let Some(reminders) = account.read("message reminders", listed).await {
                self.watch(&reminders);
                account.push(list_event(None, reminders));
            }
        }
        start_all(&account.state, &account.ctx, &account.user);
    }

    fn logout(&self, ctx: &CoreCtx) {
        for task in [FIRE_TASK, CHECK_TASK, FOLLOW_TASK] {
            ctx.abort_task(task);
        }
        features::lock(&self.watched).clear();
        ctx.emit(settings_event(None, MessageRemindersSettings::default()));
        ctx.emit(list_event(None, Vec::new()));
    }

    /// The tasks end by themselves while the feature is off, so a switch either way starts them
    /// again. What was missed while it was off is caught by the check.
    async fn feature_changed(&self, account: &Account, feature: FeatureId) {
        if feature == FeatureId::MessageReminders {
            start_all(&account.state, &account.ctx, &account.user);
        }
    }
}

impl Mod {
    /// Remembers which messages have a reminder.
    fn watch(&self, reminders: &[Reminder]) {
        *features::lock(&self.watched) = reminders
            .iter()
            .map(|reminder| (reminder.room.clone(), reminder.event.clone()))
            .collect();
    }

    /// Whether a tap changes a message that has a reminder.
    fn wants(&self, tap: &Tap) -> bool {
        let key = match tap {
            Tap::Redaction { room, redacts, .. } => (room.clone(), redacts.clone()),
            Tap::Message {
                room,
                replaces: Some(original),
                ..
            } => (room.clone(), original.clone()),
            Tap::Message { .. } => return false,
        };
        features::lock(&self.watched).contains(&key)
    }
}

/// Handles a command of the mod.
pub(super) async fn handle(state: &Arc<StoreState>, cmd: MessageRemindersCmd, ctx: &CoreCtx) {
    match cmd {
        MessageRemindersCmd::List { request } => {
            change(state, request, ctx, |_| Ok(())).await;
            if let Some(owner) = features::logged_in_user(ctx) {
                start_check(state, ctx, &owner, None);
            }
        }
        MessageRemindersCmd::Set {
            request,
            room,
            event,
            due_ms,
        } => set(state, request, room, event, due_ms, ctx).await,
        MessageRemindersCmd::Remove {
            request,
            room,
            event,
        } => {
            change(state, request, ctx, move |store| {
                remove_in(store, &room, &event, false)
            })
            .await;
        }
        MessageRemindersCmd::Opened {
            request,
            room,
            event,
        } => {
            change(state, request, ctx, move |store| {
                remove_in(store, &room, &event, true)
            })
            .await;
        }
        MessageRemindersCmd::ClearFired { request } => {
            change(state, request, ctx, |store| {
                store.with_conn(|conn| {
                    conn.execute(
                        "DELETE FROM mod_message_reminders_items WHERE fired_ms IS NOT NULL",
                        [],
                    )
                })?;
                Ok(())
            })
            .await;
        }
        MessageRemindersCmd::GetSettings { request } => {
            let _order = state.mods.message_reminders.order.lock().await;
            let result = status::for_account(state, ctx, |store| SETTINGS.read(store)).await;
            answer_settings(request, result, ctx);
        }
        MessageRemindersCmd::SetSettings { request, settings } => {
            let _order = state.mods.message_reminders.order.lock().await;
            let result = status::for_account(state, ctx, move |store| {
                SETTINGS.write(store, &settings)?;
                Ok(settings)
            })
            .await;
            answer_settings(request, result, ctx);
        }
    }
}

/// Handles `Set`. The message is read before the store is locked. When it cannot be read (the
/// network is down), the reminder is set without its text: it is read again when it is due.
async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    event: EventId,
    due_ms: u64,
    ctx: &CoreCtx,
) {
    if let Err(err) = check_time(due_ms, now_millis_u64()) {
        ctx.error(Area::Extras, Some(request), err.kind());
        return;
    }
    let (Some(owner), Some(client)) = (features::logged_in_user(ctx), ctx.client()) else {
        ctx.error(Area::Extras, Some(request), ErrorKind::Auth);
        return;
    };
    // No request goes out while the feature is off.
    match status::for_account(state, ctx, |store| store.with_conn(is_on)).await {
        Ok(true) => {}
        Ok(false) => {
            ctx.error(Area::Extras, Some(request), ExtrasError::FeatureOff.kind());
            return;
        }
        Err(err) => {
            ctx.error(Area::Extras, Some(request), err.kind());
            return;
        }
    }
    let look = look(&client, &room, &event, false).await;
    let room_name = room_name(&client, &room);
    let now = now_millis_u64();
    let account = owner.clone();
    let during = ctx.clone();
    let (checked_room, checked_event) = (room.clone(), event.clone());
    change(state, request, ctx, move |store| {
        // The message was read for `account`: it must not land in the store of another one.
        features::still_owner(&during, &account)?;
        set_in(store, &room, &event, due_ms, now)?;
        store.with_conn(|conn| {
            // Nothing followed the message before it had a reminder: see the check below.
            if let Some(row) = one_on(conn, &room, &event)? {
                store_look(conn, &room, &event, &look, row.rev)?;
            }
            store_room_name(conn, &room, room_name.as_deref())
        })
    })
    .await;
    start(state, ctx, &owner);
    // An edit or a deletion that came while the message was read was not followed yet.
    start_check(state, ctx, &owner, Some((checked_room, checked_event)));
}

/// Changes the store with `f`, then answers `request` with the reminders after the change.
async fn change(
    state: &Arc<StoreState>,
    request: RequestId,
    ctx: &CoreCtx,
    f: impl FnOnce(&ExtrasStore) -> Result<(), ExtrasError> + Send + 'static,
) {
    let reminders = &state.mods.message_reminders;
    let _order = reminders.order.lock().await;
    let result = status::for_account(state, ctx, move |store| {
        f(store)?;
        listed(store)
    })
    .await;
    match result {
        Ok(list) => {
            reminders.watch(&list);
            ctx.emit(list_event(Some(request), list));
        }
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Starts the tasks of `owner`, replacing the previous ones. Each ends at once if the feature is
/// off.
fn start_all(state: &Arc<StoreState>, ctx: &CoreCtx, owner: &str) {
    // Subscribed first, so nothing is missed between the check and the first tap read.
    let taps = ctx.taps();
    let follow = follow(Arc::clone(state), ctx.clone(), owner.to_owned(), taps);
    ctx.replace_task(FOLLOW_TASK, tokio::spawn(follow).abort_handle());
    start(state, ctx, owner);
    start_check(state, ctx, owner, None);
}

/// Starts the task that fires the reminders of `owner`, replacing the previous one.
fn start(state: &Arc<StoreState>, ctx: &CoreCtx, owner: &str) {
    let task = tokio::spawn(run(Arc::clone(state), ctx.clone(), owner.to_owned()));
    ctx.replace_task(FIRE_TASK, task.abort_handle());
}

/// Fires the reminders of `owner` until none waits, the feature is off or the account changes.
async fn run(state: Arc<StoreState>, ctx: CoreCtx, owner: String) {
    loop {
        let wait = match pass(&state, &ctx, &owner, now_millis_u64()).await {
            Ok(Some(wait)) => wait,
            Ok(None) => return,
            Err(err) => {
                tracing::warn!(error = %err, "the reminders could not be read");
                RETRY_WAIT
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// One pass at `now_ms`: fires what is due, then pushes the list if something fired. Returns the
/// wait before the next pass, `None` when there is nothing to wait for (see [`run`]).
async fn pass(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    now_ms: u64,
) -> Result<Option<Duration>, ExtrasError> {
    let Some(client) = ctx.client() else {
        return Ok(None);
    };
    if features::still_owner(ctx, owner).is_err() {
        return Ok(None);
    }
    let store = features::open_for(state, owner.to_owned(), ctx).await?;
    let waiting = {
        let store = Arc::clone(&store);
        features::blocking(move || {
            store.with_conn(|conn| {
                Ok(if is_on(conn)? {
                    Some(waiting_on(conn)?)
                } else {
                    None
                })
            })
        })
        .await?
    };
    let Some(waiting) = waiting else {
        return Ok(None);
    };
    let (due, later): (Vec<Stored>, Vec<Stored>) =
        waiting.into_iter().partition(|row| row.due_ms <= now_ms);
    let next = next_wait(&later, now_ms);
    if due.is_empty() {
        return Ok(next);
    }
    let mut looked = stream::iter(due)
        .map(|row| {
            let client = &client;
            async move {
                let look = look(client, &row.room, &row.event, true).await;
                let silent = is_muted(client, &row.room).await;
                let name = room_name(client, &row.room);
                (row, look, silent, name)
            }
        })
        .buffered(LOOKS);
    while let Some((row, look, silent, name)) = looked.next().await {
        fire(state, ctx, owner, &store, row, look, silent, name, now_ms).await?;
    }
    Ok(next)
}

/// Claims one reminder and sends its `Due` and the new list, in one blocking call (see the module
/// doc). Does nothing when there is nothing to claim: it was removed, moved or fired meanwhile, the
/// feature was turned off, or `owner` is no longer the logged-in account.
#[allow(clippy::too_many_arguments)] // One caller, and each is a part of the reminder shown.
async fn fire(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    store: &Arc<ExtrasStore>,
    row: Stored,
    look: Look,
    silent: bool,
    name: Option<String>,
    now_ms: u64,
) -> Result<(), ExtrasError> {
    let (cx, state, store) = (ctx.clone(), Arc::clone(state), Arc::clone(store));
    let owner = owner.to_owned();
    features::blocking(move || {
        let _order = state.mods.message_reminders.order.blocking_lock();
        // The logout takes this lock to clear the cache, before it empties the list: a reminder of
        // the account that leaves cannot be sent after that.
        let _cache = features::lock(&state.cache);
        if features::still_owner(&cx, &owner).is_err() {
            return Ok(());
        }
        let settings = SETTINGS.read(&store)?;
        let claimed = store.with_transaction(|tx| {
            if !is_on(tx)? || !claim_on(tx, &row, now_ms)? {
                return Ok(None);
            }
            store_look(tx, &row.room, &row.event, &look, row.rev)?;
            store_room_name(tx, &row.room, name.as_deref())?;
            one_on(tx, &row.room, &row.event)
        })?;
        let Some(stored) = claimed else {
            return Ok(());
        };
        let mut reminder = stored.into_contract();
        if !matches!(look, Look::Found { .. }) {
            // Not checked just now: it may have been deleted or changed since it was stored.
            reminder.preview = None;
        }
        cx.emit(
            MessageRemindersEvt::Due {
                missed: now_ms.saturating_sub(row.due_ms) >= MISSED_AFTER_MS,
                reminder,
                silent,
                notify_open_room: settings.notify_open_room,
            }
            .into(),
        );
        cx.emit(list_event(None, listed(&store)?));
        Ok(())
    })
    .await
}

/// Reads the reminders and pushes them, unless the account changed.
async fn push_list(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    store: &Arc<ExtrasStore>,
) -> Result<(), ExtrasError> {
    let (cx, state, store) = (ctx.clone(), Arc::clone(state), Arc::clone(store));
    let owner = owner.to_owned();
    features::blocking(move || {
        let _order = state.mods.message_reminders.order.blocking_lock();
        let list = listed(&store)?;
        // Under the cache lock, like `fire`: the empty list of a logout comes after this one.
        let _cache = features::lock(&state.cache);
        if features::still_owner(&cx, &owner).is_ok() {
            cx.emit(list_event(None, list));
        }
        Ok(())
    })
    .await
}

/// Starts looking at the messages of the reminders again, or at the one of `only`, replacing a look
/// already running.
fn start_check(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    only: Option<(RoomId, EventId)>,
) {
    let (state, cx, owner) = (Arc::clone(state), ctx.clone(), owner.to_owned());
    let task = tokio::spawn(async move {
        if let Err(err) = check(&state, &cx, &owner, only).await {
            tracing::warn!(error = %err, "the messages of the reminders could not be checked");
        }
    });
    ctx.replace_task(CHECK_TASK, task.abort_handle());
}

/// Looks at the message of every reminder, or of `only`, stores what changed and pushes the list then.
async fn check(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    only: Option<(RoomId, EventId)>,
) -> Result<(), ExtrasError> {
    let Some(client) = ctx.client() else {
        return Ok(());
    };
    features::still_owner(ctx, owner)?;
    let store = features::open_for(state, owner.to_owned(), ctx).await?;
    let rows = {
        let store = Arc::clone(&store);
        features::blocking(move || {
            store.with_conn(|conn| {
                let mut rows = if is_on(conn)? {
                    all_on(conn)?
                } else {
                    Vec::new()
                };
                rows.retain(|row| {
                    only.as_ref()
                        .is_none_or(|(room, event)| &row.room == room && &row.event == event)
                });
                Ok(rows)
            })
        })
        .await?
    };
    if rows.is_empty() {
        return Ok(());
    }
    let looks: Vec<_> = stream::iter(rows)
        .map(|row| {
            let client = &client;
            async move {
                let look = look(client, &row.room, &row.event, true).await;
                let name = room_name(client, &row.room);
                (row, look, name)
            }
        })
        .buffered(LOOKS)
        .collect()
        .await;
    let changed = {
        let store = Arc::clone(&store);
        features::blocking(move || {
            store.with_transaction(|tx| {
                let before = all_on(tx)?;
                for (row, look, name) in &looks {
                    store_look(tx, &row.room, &row.event, look, row.rev)?;
                    store_room_name(tx, &row.room, name.as_deref())?;
                }
                Ok(all_on(tx)? != before)
            })
        })
        .await?
    };
    if changed {
        push_list(state, ctx, owner, &store).await?;
    }
    Ok(())
}

/// Follows the edits and deletions of the sync of `owner`. What it misses is caught when the
/// message is read again.
async fn follow(
    state: Arc<StoreState>,
    ctx: CoreCtx,
    owner: String,
    mut taps: broadcast::Receiver<Tap>,
) {
    match feature_is_on(&state, &ctx, &owner).await {
        Ok(true) => {}
        Ok(false) => return,
        Err(err) => tracing::warn!(error = %err, "the state of the reminders could not be read"),
    }
    loop {
        let tap = match taps.recv().await {
            Ok(tap) => tap,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        if tap.account().as_str() != owner || !state.mods.message_reminders.wants(&tap) {
            continue;
        }
        if let Err(err) = apply_tap(&state, &ctx, &owner, tap).await {
            tracing::warn!(error = %err, "a changed message could not be stored in its reminder");
        }
    }
}

async fn feature_is_on(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
) -> Result<bool, ExtrasError> {
    let store = features::open_for(state, owner.to_owned(), ctx).await?;
    features::blocking(move || store.with_conn(is_on)).await
}

/// Stores the edit or the deletion of a message that has a reminder, and pushes the list.
async fn apply_tap(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    tap: Tap,
) -> Result<(), ExtrasError> {
    let store = features::open_for(state, owner.to_owned(), ctx).await?;
    let changed = {
        let store = Arc::clone(&store);
        features::blocking(move || store.with_conn(|conn| Ok(is_on(conn)? && tap_on(conn, &tap)?)))
            .await?
    };
    if changed {
        push_list(state, ctx, owner, &store).await?;
    }
    Ok(())
}

/// The wait until the first of the `later` reminders, at most [`MAX_WAIT`]: `None` when none waits.
fn next_wait(later: &[Stored], now_ms: u64) -> Option<Duration> {
    later
        .iter()
        .map(|row| row.due_ms)
        .min()
        .map(|due| Duration::from_millis(due.saturating_sub(now_ms)).min(MAX_WAIT))
}

/// Refuses a time that is not in the future, or absurdly far.
fn check_time(due_ms: u64, now_ms: u64) -> Result<(), ExtrasError> {
    if due_ms <= now_ms {
        return Err(ExtrasError::InvalidReminder("the time has passed"));
    }
    if due_ms - now_ms > FURTHEST_MS {
        return Err(ExtrasError::InvalidReminder("the time is too far"));
    }
    Ok(())
}

/// What a message shows now.
#[derive(Clone, PartialEq)]
enum Look {
    /// The message was read.
    Found {
        /// The Matrix ID of who sent it.
        sender: String,
        /// Their name in the room.
        sender_name: String,
        /// The start of its text, `None` when it has none or cannot be decrypted.
        preview: Option<String>,
    },
    /// It was deleted, or the account cannot read it any more.
    Gone,
    /// It could not be read now (no network): what is stored may be out of date.
    Unknown,
}

/// Reads a message as it is now. `fresh` asks the server first, which knows about a deletion the
/// sync did not bring; without an answer, the local copy counts, as it does in the timeline.
async fn look(client: &Client, room: &RoomId, event: &EventId, fresh: bool) -> Look {
    tokio::time::timeout(LOOK_TIMEOUT, look_now(client, room, event, fresh))
        .await
        .unwrap_or(Look::Unknown)
}

async fn look_now(client: &Client, room: &RoomId, event: &EventId, fresh: bool) -> Look {
    let Ok(id) = OwnedEventId::try_from(event.as_str()) else {
        return Look::Gone;
    };
    // After a new sign-in, the rooms are not known before the first sync.
    let Some(room) = find_room(client, room) else {
        return Look::Unknown;
    };
    if room.state() != RoomState::Joined {
        return Look::Gone;
    }
    let config = RequestConfig::new()
        .disable_retry()
        .timeout(REQUEST_TIMEOUT);
    let mut loaded = if fresh {
        room.event(&id, Some(config)).await
    } else {
        room.load_or_fetch_event(&id, Some(config)).await
    };
    if let Err(err) = &loaded {
        if unreadable(err) {
            return Look::Gone;
        }
        if fresh {
            loaded = room.load_or_fetch_event(&id, Some(config)).await;
        }
    }
    let value = match loaded {
        Ok(loaded) => serde_json::from_str::<Value>(loaded.raw().json().get()).ok(),
        Err(err) if unreadable(&err) => return Look::Gone,
        Err(_) => None,
    };
    let Some(value) = value else {
        return Look::Unknown;
    };
    if is_redacted(&value) {
        return Look::Gone;
    }
    let Some(sender) = value
        .get("sender")
        .and_then(Value::as_str)
        .and_then(|sender| SdkUserId::parse(sender).ok())
    else {
        return Look::Gone;
    };
    // The app does not show the messages of an ignored user.
    if client.is_user_ignored(&sender).await {
        return Look::Gone;
    }
    let text = match tokio::time::timeout(REQUEST_TIMEOUT, latest_message(&room, &id)).await {
        Ok(Ok(Some(text))) => Some(text.body),
        Ok(Ok(None)) => message_body(&value),
        // Its edits cannot be read: the first text is shown only when no edit is known.
        _ if value.pointer("/unsigned/m.relations/m.replace").is_some() => None,
        _ => message_body(&value),
    };
    let member = room.get_member_no_sync(&sender).await.ok().flatten();
    let sender_name = member
        .as_ref()
        .and_then(|member| member.display_name())
        .map_or_else(|| sender.to_string(), str::to_owned);
    Look::Found {
        sender: sender.to_string(),
        sender_name,
        preview: text.as_deref().and_then(one_line),
    }
}

/// Whether the server answered that the account cannot read the event.
fn unreadable(err: &matrix_sdk::Error) -> bool {
    err.as_client_api_error()
        .is_some_and(|err| matches!(err.status_code.as_u16(), 403 | 404))
}

/// The start of a text on one line, `None` when it is blank.
fn one_line(text: &str) -> Option<String> {
    let line = text
        .chars()
        .take(PREVIEW_CHARS * 4)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cut = logger::cut_chars(&line, u32::try_from(PREVIEW_CHARS).unwrap_or(u32::MAX));
    let more = cut.len() < line.len();
    (!cut.is_empty()).then(|| format!("{cut}{}", if more { "…" } else { "" }))
}

fn find_room(client: &Client, room: &RoomId) -> Option<Room> {
    client.get_room(&OwnedRoomId::try_from(room.as_str()).ok()?)
}

/// The name of a room the client knows.
fn room_name(client: &Client, room: &RoomId) -> Option<String> {
    let name = find_room(client, room)?.cached_display_name()?;
    Some(crate::rooms::name::name_text(&name))
}

/// Whether the user muted the room: its reminders make no sound.
async fn is_muted(client: &Client, room: &RoomId) -> bool {
    matches!(mute::current_mode(room, client).await, Ok(NotifyMode::Mute))
}

/// A reminder of the store. No `Debug`: it holds the text of a message.
#[derive(Clone, PartialEq)]
struct Stored {
    room: RoomId,
    event: EventId,
    room_name: String,
    sender: String,
    sender_name: String,
    preview: Option<String>,
    gone: bool,
    due_ms: u64,
    fired_ms: Option<u64>,
    /// Counts the edits and deletions the sync brought: a look started before one is out of date.
    rev: i64,
}

impl Stored {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            room: RoomId(row.get(0)?),
            event: EventId(row.get(1)?),
            room_name: row.get(2)?,
            sender: row.get(3)?,
            sender_name: row.get(4)?,
            preview: row.get(5)?,
            gone: row.get(6)?,
            due_ms: from_column(row.get(7)?),
            fired_ms: row.get::<_, Option<i64>>(8)?.map(from_column),
            rev: row.get(9)?,
        })
    }

    fn into_contract(self) -> Reminder {
        Reminder {
            room: self.room,
            event: self.event,
            room_name: ReminderText(self.room_name),
            sender_name: ReminderText(self.sender_name),
            preview: self.preview.map(ReminderText),
            gone: self.gone,
            due_ms: self.due_ms,
            fired_ms: self.fired_ms,
        }
    }
}

/// Whether the feature is on.
fn is_on(conn: &Connection) -> rusqlite::Result<bool> {
    feature_on(conn, FeatureId::MessageReminders)
}

/// The reminders of the store, in the order of the contract.
fn listed(store: &ExtrasStore) -> Result<Vec<Reminder>, ExtrasError> {
    let rows = store.with_conn(all_on)?;
    Ok(rows.into_iter().map(Stored::into_contract).collect())
}

/// Every reminder: the waiting ones, soonest first, then the ones that fired, latest first.
fn all_on(conn: &Connection) -> rusqlite::Result<Vec<Stored>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM mod_message_reminders_items \
         ORDER BY fired_ms IS NOT NULL, CASE WHEN fired_ms IS NULL THEN due_ms ELSE -due_ms END, \
         created_ms, event"
    ))?;
    let rows = stmt.query_map([], Stored::from_row)?;
    rows.collect()
}

/// The reminders that wait, soonest first.
fn waiting_on(conn: &Connection) -> rusqlite::Result<Vec<Stored>> {
    let mut rows = all_on(conn)?;
    rows.retain(|row| row.fired_ms.is_none());
    Ok(rows)
}

/// The reminder of a message.
fn one_on(conn: &Connection, room: &RoomId, event: &EventId) -> rusqlite::Result<Option<Stored>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM mod_message_reminders_items WHERE room = ?1 AND event = ?2"
        ),
        params![room.as_str(), event.as_str()],
        Stored::from_row,
    )
    .optional()
}

/// Sets the reminder of a message, or its new time. `FeatureOff` while the feature is off.
fn set_in(
    store: &ExtrasStore,
    room: &RoomId,
    event: &EventId,
    due_ms: u64,
    now_ms: u64,
) -> Result<(), ExtrasError> {
    store.with_transaction(|tx| {
        if !is_on(tx)? {
            return Ok(Err(ExtrasError::FeatureOff));
        }
        let others: i64 = tx.query_row(
            "SELECT COUNT(*) FROM mod_message_reminders_items \
             WHERE fired_ms IS NULL AND NOT (room = ?1 AND event = ?2)",
            params![room.as_str(), event.as_str()],
            |row| row.get(0),
        )?;
        if others >= i64::from(REMINDERS_MAX) {
            return Ok(Err(ExtrasError::InvalidReminder("too many reminders")));
        }
        tx.execute(
            "INSERT INTO mod_message_reminders_items \
             (room, event, room_name, sender, sender_name, preview, gone, due_ms, created_ms) \
             VALUES (?1, ?2, '', '', '', NULL, 0, ?3, ?4) \
             ON CONFLICT (room, event) DO UPDATE SET due_ms = excluded.due_ms, fired_ms = NULL",
            params![
                room.as_str(),
                event.as_str(),
                to_column(due_ms),
                to_column(now_ms)
            ],
        )?;
        Ok(Ok(()))
    })?
}

/// Removes the reminder of a message, if there is one. With `fired_only`, a waiting one stays.
fn remove_in(
    store: &ExtrasStore,
    room: &RoomId,
    event: &EventId,
    fired_only: bool,
) -> Result<(), ExtrasError> {
    store.with_conn(|conn| {
        conn.execute(
            "DELETE FROM mod_message_reminders_items \
             WHERE room = ?1 AND event = ?2 AND (fired_ms IS NOT NULL OR NOT ?3)",
            params![room.as_str(), event.as_str(), fired_only],
        )
    })?;
    Ok(())
}

/// Marks a reminder as fired, only if it still waits for the time it was read with, and drops the
/// oldest ones that fired. Returns whether this call did it.
fn claim_on(conn: &Connection, row: &Stored, now_ms: u64) -> rusqlite::Result<bool> {
    let claimed = conn.execute(
        "UPDATE mod_message_reminders_items SET fired_ms = ?4 \
         WHERE room = ?1 AND event = ?2 AND due_ms = ?3 AND fired_ms IS NULL",
        params![
            row.room.as_str(),
            row.event.as_str(),
            to_column(row.due_ms),
            to_column(now_ms)
        ],
    )? == 1;
    if claimed {
        conn.execute(
            "DELETE FROM mod_message_reminders_items WHERE fired_ms IS NOT NULL \
             AND NOT (room = ?1 AND event = ?2) AND rowid NOT IN \
             (SELECT rowid FROM mod_message_reminders_items WHERE fired_ms IS NOT NULL \
              ORDER BY fired_ms DESC, due_ms DESC LIMIT ?3)",
            params![row.room.as_str(), row.event.as_str(), FIRED_KEPT],
        )?;
    }
    Ok(claimed)
}

/// Stores what a message shows, in its reminder if there is one. `rev` is the one the reminder had
/// before the look: an edit or a deletion that came since is newer, and stays.
fn store_look(
    conn: &Connection,
    room: &RoomId,
    event: &EventId,
    look: &Look,
    rev: i64,
) -> rusqlite::Result<()> {
    match look {
        Look::Found {
            sender,
            sender_name,
            preview,
        } => conn.execute(
            "UPDATE mod_message_reminders_items \
             SET sender = ?3, sender_name = ?4, preview = ?5, gone = 0 \
             WHERE room = ?1 AND event = ?2 AND rev = ?6",
            params![
                room.as_str(),
                event.as_str(),
                sender,
                sender_name,
                preview,
                rev
            ],
        ),
        Look::Gone => forget_text(conn, room, event),
        Look::Unknown => Ok(0),
    }?;
    Ok(())
}

/// Stores the name of a room in its reminders, when it is known.
fn store_room_name(conn: &Connection, room: &RoomId, name: Option<&str>) -> rusqlite::Result<()> {
    if let Some(name) = name {
        conn.execute(
            "UPDATE mod_message_reminders_items SET room_name = ?2 WHERE room = ?1",
            params![room.as_str(), name],
        )?;
    }
    Ok(())
}

/// Drops the text of a deleted message from its reminder.
fn forget_text(conn: &Connection, room: &RoomId, event: &EventId) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE mod_message_reminders_items SET preview = NULL, gone = 1, rev = rev + 1 \
         WHERE room = ?1 AND event = ?2 AND (gone = 0 OR preview IS NOT NULL)",
        params![room.as_str(), event.as_str()],
    )
}

/// Applies an edit or a deletion of the sync. An edit counts only from who sent the message.
/// Returns whether a reminder changed.
fn tap_on(conn: &Connection, tap: &Tap) -> rusqlite::Result<bool> {
    let changed = match tap {
        Tap::Redaction { room, redacts, .. } => forget_text(conn, room, redacts)?,
        Tap::Message {
            room,
            replaces: Some(original),
            sender,
            body,
            ..
        } => conn.execute(
            "UPDATE mod_message_reminders_items SET preview = ?4, rev = rev + 1 \
             WHERE room = ?1 AND event = ?2 AND sender = ?3 AND gone = 0",
            params![
                room.as_str(),
                original.as_str(),
                sender.as_str(),
                one_line(body)
            ],
        )?,
        Tap::Message { .. } => 0,
    };
    Ok(changed > 0)
}

/// The `List` event, answering `request` or pushed when it is `None`.
fn list_event(request: Option<RequestId>, reminders: Vec<Reminder>) -> Event {
    MessageRemindersEvt::List { request, reminders }.into()
}

/// The `Settings` event, answering `request` or pushed when it is `None`.
fn settings_event(request: Option<RequestId>, settings: MessageRemindersSettings) -> Event {
    MessageRemindersEvt::Settings { request, settings }.into()
}

/// Emits the settings after a change or a read, or the error the UI can show.
fn answer_settings(
    request: RequestId,
    result: Result<MessageRemindersSettings, ExtrasError>,
    ctx: &CoreCtx,
) {
    match result {
        Ok(settings) => ctx.emit(settings_event(Some(request), settings)),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests;
