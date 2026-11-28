//! Scheduled send area (W16.1): text messages queued for a later time, in any room of the account.
//!
//! A homeserver that advertises MSC4140 holds the message itself ([`ScheduleMode::Server`], see
//! `server.rs`). Otherwise this device sends it when it is due ([`ScheduleMode::Local`]): the loop
//! started by [`AreaHandler::start`] checks the list every [`TICK`]. The list is kept in
//! `accounts/<hex>/scheduled.json` (see `store.rs`), so it survives a restart, and the UI gets it
//! as a list that is re-sent in full on each change.
//!
//! The handler only dispatches; the operations are on [`Inner`]. Each operation holds the book's
//! lock for its local work only: a send to the homeserver runs without it.

mod error;
mod server;
mod store;
#[cfg(test)]
mod tests;

pub use error::ScheduledError;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::delayed_events::update_delayed_event::UpdateAction;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{OwnedRoomId, OwnedTransactionId, TransactionId};
use tokio::sync::{Mutex, MutexGuard, watch};

use crate::api::timeline::TextMessage;
use crate::api::{
    Area, ErrorKind, Event, ListDiff, ListKey, ListSubscription, RequestId, RoomId, ScheduleMode,
    ScheduledCmd, ScheduledEvt, ScheduledId, ScheduledMessage, ScheduledState, SinkState,
};
use crate::ctx::{AreaHandler, CoreCtx};
use crate::session::account_dir;
use crate::timeline::compose;

use store::Entry;

/// How often the list is checked for due messages.
const TICK: Duration = Duration::from_secs(1);

/// How often the homeserver's delayed events are read back: sent, failed, or gone.
const READ_BACK_MS: u64 = 30_000;

/// The task key of the loop, for `ctx.replace_task`.
const TASK_KEY: &str = "scheduled.loop";

/// The time the scheduler reads. The app uses the system clock; tests use a fake one.
pub trait Clock: Send + Sync + 'static {
    /// The current time, in milliseconds since the Unix epoch.
    fn now_ms(&self) -> u64;
}

/// The system clock.
#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or_default()
    }
}

/// Handles [`ScheduledCmd`] and runs the loop that sends the due messages.
pub struct ScheduledHandler {
    inner: Arc<Inner>,
}

impl Default for ScheduledHandler {
    fn default() -> Self {
        Self::with_clock(Arc::new(SystemClock))
    }
}

impl ScheduledHandler {
    /// A handler that reads the time from `clock`.
    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self {
            inner: Arc::new(Inner {
                clock,
                book: Mutex::new(None),
                view: watch::Sender::new(Arc::new(Vec::new())),
                corrupt_reported: AtomicBool::new(false),
            }),
        }
    }
}

/// The state shared by the handler, its loop and its list subscriptions.
struct Inner {
    /// The time the operations read.
    clock: Arc<dyn Clock>,
    /// The pending messages of the account whose file is loaded.
    book: Mutex<Option<Book>>,
    /// The list the subscriptions send; each change replaces it.
    view: watch::Sender<Arc<Vec<ScheduledMessage>>>,
    /// Whether a corrupt file was already reported: it is reported once, not on every pass.
    corrupt_reported: AtomicBool,
}

/// The pending messages of one account.
struct Book {
    /// The account the messages belong to (its user ID).
    user: String,
    /// The file the messages are saved to.
    path: PathBuf,
    /// The pending messages, in the order they were scheduled.
    entries: Vec<Entry>,
    /// When the homeserver's delayed events were last read back, in milliseconds.
    read_back_ms: u64,
    /// The messages an operation holds now: a due send, a cancel, a send now. Not saved: a restart
    /// ends every operation.
    in_flight: HashSet<ScheduledId>,
}

/// What happens to one scheduled message in the book.
enum Change {
    /// It is removed: it was sent, or cancelled, or the homeserver no longer holds it.
    Forget,
    /// It stays listed, as failed with this category.
    Fail(ErrorKind),
}

impl AreaHandler for ScheduledHandler {
    type Cmd = ScheduledCmd;

    async fn handle(&self, cmd: ScheduledCmd, ctx: &CoreCtx) {
        let inner = &self.inner;
        match cmd {
            ScheduledCmd::Schedule {
                request,
                room,
                message,
                send_at_ms,
            } => {
                inner
                    .schedule(ctx, request, room, message, send_at_ms)
                    .await;
            }
            ScheduledCmd::Cancel { request, id } => inner.cancel(ctx, request, id).await,
            ScheduledCmd::SendNow { request, id } => inner.send_now(ctx, request, id).await,
        }
    }

    fn start(&self, ctx: &CoreCtx) {
        let inner = Arc::clone(&self.inner);
        let loop_ctx = ctx.clone();
        let task = tokio::spawn(async move {
            loop {
                inner.tick(&loop_ctx).await;
                tokio::time::sleep(TICK).await;
            }
        });
        ctx.replace_task(TASK_KEY, task.abort_handle());
    }

    async fn subscribe_list(&self, sub: ListSubscription, ctx: &CoreCtx) {
        self.inner.spawn_list(sub, ctx);
    }
}

impl Inner {
    /// The current time, in milliseconds.
    fn now(&self) -> u64 {
        self.clock.now_ms()
    }

    /// Locks the book, and makes sure it holds the messages of the logged-in account: its file is
    /// read on first use for that account. Fails when no account is logged in.
    async fn lock_book(
        &self,
        ctx: &CoreCtx,
    ) -> Result<(MutexGuard<'_, Option<Book>>, Client), ScheduledError> {
        let client = ctx.client().ok_or(ScheduledError::NotLoggedIn)?;
        let user = client
            .user_id()
            .ok_or(ScheduledError::NotLoggedIn)?
            .to_string();
        let mut guard = self.book.lock().await;
        if !guard.as_ref().is_some_and(|book| book.user == user) {
            let path = store::path_in(&account_dir(&ctx.config().data_dir, &user));
            let entries = store::load(&path).await?;
            self.corrupt_reported.store(false, Ordering::Relaxed);
            self.publish(&entries);
            *guard = Some(Book {
                user,
                path,
                entries,
                read_back_ms: 0,
                in_flight: HashSet::new(),
            });
        }
        Ok((guard, client))
    }

    /// Saves the book's messages, then sends them to the subscribers. The subscribers get the list
    /// even when the save fails: it is what this device holds.
    async fn commit(&self, book: &Book) -> Result<(), ScheduledError> {
        let saved = store::save(&book.path, &book.entries).await;
        self.publish(&book.entries);
        saved
    }

    /// Replaces the list the subscribers see.
    fn publish(&self, entries: &[Entry]) {
        let items = entries.iter().map(|entry| entry.item.clone()).collect();
        self.view.send_replace(Arc::new(items));
    }

    /// Schedules a message, and answers with it as listed.
    async fn schedule(
        &self,
        ctx: &CoreCtx,
        request: RequestId,
        room: RoomId,
        message: TextMessage,
        send_at_ms: u64,
    ) {
        match self.schedule_message(ctx, room, message, send_at_ms).await {
            Ok(item) => ctx.emit(Event::Scheduled(ScheduledEvt::Scheduled { request, item })),
            Err(err) => ctx.error(Area::Scheduled, Some(request), err.kind()),
        }
    }

    /// Lists a message for `send_at_ms`: held by the homeserver when it supports delayed events and
    /// accepts the delay, else by this device. The time must be in the future. The homeserver is
    /// asked without the lock held, so a slow request does not stall the list.
    async fn schedule_message(
        &self,
        ctx: &CoreCtx,
        room: RoomId,
        message: TextMessage,
        send_at_ms: u64,
    ) -> Result<ScheduledMessage, ScheduledError> {
        let now = self.now();
        if send_at_ms <= now {
            return Err(ScheduledError::NotInFuture);
        }
        let (guard, client) = self.lock_book(ctx).await?;
        drop(guard);
        let room_id = OwnedRoomId::try_from(room.as_str())
            .map_err(|_| ScheduledError::RoomNotFound(room.as_str().to_owned()))?;
        if client.get_room(&room_id).is_none() {
            return Err(ScheduledError::RoomNotFound(room.as_str().to_owned()));
        }
        let txn = TransactionId::new();
        let id = ScheduledId(txn.to_string());
        let delay_id = if homeserver_holds(&client).await {
            let delay = Duration::from_millis(send_at_ms - now);
            let content = build_content(&message);
            match server::create_delayed(&client, room_id, txn, delay, &content).await {
                Ok(delay_id) => Some(delay_id),
                Err(err) => {
                    // The homeserver refused the delay: this device sends the message when it is due.
                    tracing::warn!(
                        "the homeserver refused the delayed message, this device sends it: {err}"
                    );
                    None
                }
            }
        } else {
            None
        };
        let item = ScheduledMessage {
            id,
            room,
            message,
            send_at_ms,
            mode: if delay_id.is_some() {
                ScheduleMode::Server
            } else {
                ScheduleMode::Local
            },
            state: ScheduledState::Pending,
        };
        let entry = Entry {
            item: item.clone(),
            delay_id: delay_id.clone(),
        };
        let saved = match self.lock_book(ctx).await {
            Ok((mut guard, _)) => match guard.as_mut() {
                Some(book) => {
                    book.entries.push(entry);
                    let saved = self.commit(book).await;
                    if saved.is_err() {
                        book.entries.pop();
                        self.publish(&book.entries);
                    }
                    saved
                }
                None => Err(ScheduledError::NotLoggedIn),
            },
            Err(err) => Err(err),
        };
        match saved {
            Ok(()) => Ok(item),
            Err(err) => {
                if let Some(delay_id) = delay_id {
                    cancel_quietly(&client, &delay_id).await;
                }
                Err(err)
            }
        }
    }

    /// Cancels a message, and answers `Cancelled`.
    async fn cancel(&self, ctx: &CoreCtx, request: RequestId, id: ScheduledId) {
        match self.cancel_message(ctx, &id).await {
            Ok(()) => ctx.emit(Event::Scheduled(ScheduledEvt::Cancelled { request, id })),
            Err(err) => ctx.error(Area::Scheduled, Some(request), err.kind()),
        }
    }

    /// Removes a message, and cancels its delayed event when the homeserver holds it. A message that
    /// is being sent now is refused.
    async fn cancel_message(&self, ctx: &CoreCtx, id: &ScheduledId) -> Result<(), ScheduledError> {
        let (client, entry) = self.claim(ctx, id).await?;
        let cancelled = match (&entry.delay_id, &entry.item.state) {
            (Some(delay_id), ScheduledState::Pending) => {
                server::update(&client, delay_id, UpdateAction::Cancel).await
            }
            _ => Ok(()),
        };
        match cancelled {
            Ok(()) => self.change(id, Change::Forget).await,
            Err(err) => {
                self.release(id).await;
                Err(err)
            }
        }
    }

    /// Marks `id` as in flight, so no other operation on it runs meanwhile, and returns the client
    /// with a copy of the message. Refused when the message is no longer listed, or is in flight.
    async fn claim(
        &self,
        ctx: &CoreCtx,
        id: &ScheduledId,
    ) -> Result<(Client, Entry), ScheduledError> {
        let (mut guard, client) = self.lock_book(ctx).await?;
        let book = guard.as_mut().ok_or(ScheduledError::NotLoggedIn)?;
        let index = position(&book.entries, id)?;
        if !book.in_flight.insert(id.clone()) {
            return Err(ScheduledError::InFlight);
        }
        Ok((client, book.entries[index].clone()))
    }

    /// Ends an operation on `id` that leaves the message as it is.
    async fn release(&self, id: &ScheduledId) {
        if let Some(book) = self.book.lock().await.as_mut() {
            book.in_flight.remove(id);
        }
    }

    /// Sends a message now, and answers `SentNow`.
    async fn send_now(&self, ctx: &CoreCtx, request: RequestId, id: ScheduledId) {
        match self.send_now_message(ctx, &id).await {
            Ok(()) => ctx.emit(Event::Scheduled(ScheduledEvt::SentNow { request, id })),
            Err(err) => ctx.error(Area::Scheduled, Some(request), err.kind()),
        }
    }

    /// Sends a message now. A message the homeserver holds is sent by it, and the read-back confirms
    /// it later; any other message (or a failed one) is sent by this device. A message being sent
    /// now is refused.
    async fn send_now_message(
        &self,
        ctx: &CoreCtx,
        id: &ScheduledId,
    ) -> Result<(), ScheduledError> {
        let (client, entry) = self.claim(ctx, id).await?;
        if let (Some(delay_id), ScheduledState::Pending) = (&entry.delay_id, &entry.item.state) {
            let sent = server::update(&client, delay_id, UpdateAction::Send).await;
            self.release(id).await;
            sent?;
            if let Some(book) = self.book.lock().await.as_mut() {
                book.read_back_ms = 0;
            }
            return Ok(());
        }
        let result = send_entry(&client, &entry).await;
        self.settle(id, result).await
    }

    /// Applies the result of a send from this device: a sent message is removed, a failed one stays
    /// listed as failed. A sent message is removed in memory even when the file cannot be saved, so
    /// it is never sent again; the save failure is logged. Returns the result, for the caller.
    async fn settle(
        &self,
        id: &ScheduledId,
        result: Result<(), ScheduledError>,
    ) -> Result<(), ScheduledError> {
        let change = match &result {
            Ok(()) => Change::Forget,
            Err(err) => Change::Fail(err.kind()),
        };
        if let Err(err) = self.change(id, change).await {
            tracing::warn!("cannot save the scheduled messages after a send: {err}");
        }
        result
    }

    /// Changes one message of the book, if it is still listed, releases it, and saves the book. The
    /// change is kept in memory when the save fails.
    async fn change(&self, id: &ScheduledId, change: Change) -> Result<(), ScheduledError> {
        let mut guard = self.book.lock().await;
        let Some(book) = guard.as_mut() else {
            return Ok(());
        };
        book.in_flight.remove(id);
        let Some(index) = book.entries.iter().position(|entry| &entry.item.id == id) else {
            return Ok(());
        };
        match change {
            Change::Forget => {
                book.entries.remove(index);
            }
            Change::Fail(kind) => book.entries[index].item.state = ScheduledState::Failed(kind),
        }
        self.commit(book).await
    }

    /// One pass of the loop: sends the due messages this device holds, and reads the homeserver's
    /// delayed events back every [`READ_BACK_MS`]. Without a logged-in account, forgets the list.
    async fn tick(&self, ctx: &CoreCtx) {
        let Some(client) = ctx.client() else {
            let mut guard = self.book.lock().await;
            if guard.take().is_some() {
                self.publish(&[]);
            }
            return;
        };
        let now = self.now();
        let due = match self.claim_due(ctx, now).await {
            Ok(due) => due,
            Err(err) => {
                tracing::debug!("scheduled messages not loaded: {err}");
                // A corrupt file is kept, and reported once: every pass would repeat it.
                if matches!(err, ScheduledError::Corrupt(_))
                    && !self.corrupt_reported.swap(true, Ordering::Relaxed)
                {
                    ctx.error(Area::Scheduled, None, err.kind());
                }
                return;
            }
        };
        for entry in due {
            let result = send_entry(&client, &entry).await;
            let (id, room) = (entry.item.id, entry.item.room);
            match self.settle(&id, result).await {
                Ok(()) => ctx.emit(Event::Scheduled(ScheduledEvt::Sent { id, room })),
                Err(err) => ctx.emit(Event::Scheduled(ScheduledEvt::Failed {
                    id,
                    room,
                    kind: err.kind(),
                })),
            }
        }
        self.read_back(ctx, &client).await;
    }

    /// The messages this device sends now: the pending ones due by `now` that no operation holds.
    /// They are marked in flight, so a cancel or a send now is refused until their send is settled.
    async fn claim_due(&self, ctx: &CoreCtx, now: u64) -> Result<Vec<Entry>, ScheduledError> {
        let (mut guard, _) = self.lock_book(ctx).await?;
        let Some(book) = guard.as_mut() else {
            return Ok(Vec::new());
        };
        let due: Vec<Entry> = book
            .entries
            .iter()
            .filter(|entry| {
                entry.delay_id.is_none()
                    && entry.item.state == ScheduledState::Pending
                    && entry.item.send_at_ms <= now
                    && !book.in_flight.contains(&entry.item.id)
            })
            .cloned()
            .collect();
        for entry in &due {
            book.in_flight.insert(entry.item.id.clone());
        }
        Ok(due)
    }

    /// Reads back the homeserver's delayed events, every [`READ_BACK_MS`]: a sent one leaves the
    /// list, a failed one stays listed as failed, a gone one (cancelled elsewhere) leaves it too.
    async fn read_back(&self, ctx: &CoreCtx, client: &Client) {
        let now = self.now();
        let held: Vec<(ScheduledId, RoomId, String)> = {
            let Ok((mut guard, _)) = self.lock_book(ctx).await else {
                return;
            };
            let Some(book) = guard.as_mut() else {
                return;
            };
            if now.saturating_sub(book.read_back_ms) < READ_BACK_MS {
                return;
            }
            book.read_back_ms = now;
            book.entries
                .iter()
                .filter_map(|entry| match (&entry.delay_id, &entry.item.state) {
                    (Some(delay_id), ScheduledState::Pending) => Some((
                        entry.item.id.clone(),
                        entry.item.room.clone(),
                        delay_id.clone(),
                    )),
                    _ => None,
                })
                .collect()
        };
        for (id, room, delay_id) in held {
            match server::read(client, &delay_id).await {
                Ok(response) => {
                    let data = response.delayed_event;
                    if data.event_id.is_some() {
                        self.forget_and_report(ctx, id, room).await;
                    } else if let Some(error) = data.error {
                        let kind = ErrorKind::Other(error.message);
                        if self.change(&id, Change::Fail(kind.clone())).await.is_ok() {
                            ctx.emit(Event::Scheduled(ScheduledEvt::Failed { id, room, kind }));
                        }
                    }
                }
                Err(err) if matches!(err.kind(), ErrorKind::NotFound) => {
                    if let Err(err) = self.change(&id, Change::Forget).await {
                        tracing::warn!("cannot forget a message the homeserver lost: {err}");
                    }
                }
                Err(err) => tracing::debug!("cannot read a delayed event back: {err}"),
            }
        }
    }

    /// Removes a message the homeserver sent, and reports it.
    async fn forget_and_report(&self, ctx: &CoreCtx, id: ScheduledId, room: RoomId) {
        match self.change(&id, Change::Forget).await {
            Ok(()) => ctx.emit(Event::Scheduled(ScheduledEvt::Sent { id, room })),
            Err(err) => tracing::warn!("cannot forget a sent message: {err}"),
        }
    }

    /// Serves a `ListKey::Scheduled` subscription: the list, as item changes (`ListDiff`) from the
    /// list the UI shows. A full reset goes out first, and again only when the UI falls behind.
    fn spawn_list(&self, sub: ListSubscription, ctx: &CoreCtx) {
        let mut sink = match sub.into_sink::<ScheduledMessage>() {
            Ok(sink) => sink,
            Err(sub) => {
                tracing::error!(key = ?sub.key, "scheduled list subscribed with a sink of another type");
                return;
            }
        };
        let mut view = self.view.subscribe();
        ctx.lists().spawn(ListKey::Scheduled, async move {
            let mut shown: Vec<ScheduledMessage> = Vec::new();
            loop {
                let items: Arc<Vec<ScheduledMessage>> = view.borrow_and_update().clone();
                let mut state = SinkState::Sent;
                if !sink.needs_reset() {
                    for diff in diff_items(&shown, &items) {
                        state = sink.send(diff);
                        if !matches!(state, SinkState::Sent) {
                            break;
                        }
                    }
                }
                if sink.needs_reset() || matches!(state, SinkState::NeedsReset) {
                    state = sink.reset(items.to_vec()).await;
                }
                if matches!(state, SinkState::Closed) {
                    break;
                }
                shown = items.to_vec();
                if view.changed().await.is_err() {
                    break;
                }
            }
        });
    }
}

/// Whether the homeserver holds delayed events. A failed check means this device sends the message.
async fn homeserver_holds(client: &Client) -> bool {
    match server::supported(client).await {
        Ok(supported) => supported,
        Err(err) => {
            tracing::warn!(
                "cannot read the homeserver features, the message is sent by this device: {err}"
            );
            false
        }
    }
}

/// The content of a scheduled text message: the content `SendText` sends for the same message.
fn build_content(message: &TextMessage) -> RoomMessageEventContent {
    compose::text_content(
        &message.body,
        message.format,
        message.kind,
        &message.emoticons,
    )
}

/// Sends a scheduled message from this device. The message keeps its transaction ID, so a send
/// that is repeated (due, then sent now) is the same event for the homeserver.
async fn send_entry(client: &Client, entry: &Entry) -> Result<(), ScheduledError> {
    let room_id = OwnedRoomId::try_from(entry.item.room.as_str())
        .map_err(|_| ScheduledError::RoomNotFound(entry.item.room.as_str().to_owned()))?;
    let room = client
        .get_room(&room_id)
        .ok_or_else(|| ScheduledError::RoomNotFound(entry.item.room.as_str().to_owned()))?;
    let txn = OwnedTransactionId::from(entry.item.id.0.as_str());
    room.send(build_content(&entry.item.message))
        .with_transaction_id(txn)
        .await?;
    Ok(())
}

/// Cancels a delayed event whose message could not be listed. A failure is only logged: the
/// homeserver's copy then goes out, which the read-back reports.
async fn cancel_quietly(client: &Client, delay_id: &str) {
    if let Err(err) = server::update(client, delay_id, UpdateAction::Cancel).await {
        tracing::warn!("cannot cancel a delayed event after a failed save: {err}");
    }
}

/// The item changes that turn the list `old` into `new`, as the UI applies them. The list keeps the
/// order the messages were scheduled in, so the changes are removes, inserts and sets. A list whose
/// kept messages changed order is sent again in full.
fn diff_items(
    old: &[ScheduledMessage],
    new: &[ScheduledMessage],
) -> Vec<ListDiff<ScheduledMessage>> {
    let kept: Vec<&ScheduledId> = old
        .iter()
        .map(|item| &item.id)
        .filter(|id| new.iter().any(|item| &item.id == *id))
        .collect();
    let mut wanted = new.iter();
    if !kept.iter().all(|id| wanted.any(|item| &item.id == *id)) {
        return vec![ListDiff::Reset(new.to_vec())];
    }
    let mut diffs = Vec::new();
    let mut shown = old.to_vec();
    for index in (0..shown.len()).rev() {
        if !new.iter().any(|item| item.id == shown[index].id) {
            shown.remove(index);
            diffs.push(ListDiff::Remove { index });
        }
    }
    for (index, item) in new.iter().enumerate() {
        match shown.get(index) {
            Some(current) if current.id == item.id => {
                if current != item {
                    shown[index] = item.clone();
                    diffs.push(ListDiff::Set {
                        index,
                        value: item.clone(),
                    });
                }
            }
            _ => {
                shown.insert(index, item.clone());
                diffs.push(ListDiff::Insert {
                    index,
                    value: item.clone(),
                });
            }
        }
    }
    diffs
}

/// The index of the message `id` in the book.
fn position(entries: &[Entry], id: &ScheduledId) -> Result<usize, ScheduledError> {
    entries
        .iter()
        .position(|entry| &entry.item.id == id)
        .ok_or(ScheduledError::NotFound)
}
