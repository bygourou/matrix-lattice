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

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::delayed_events::update_delayed_event::UpdateAction;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{OwnedRoomId, OwnedTransactionId, TransactionId};
use tokio::sync::{Mutex, MutexGuard, watch};

use crate::api::timeline::{TextFormat, TextKind};
use crate::api::{
    Area, ErrorKind, Event, ListKey, ListSubscription, RequestId, RoomId, ScheduleMode,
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
                body,
                format,
                send_at_ms,
            } => {
                inner
                    .schedule(ctx, request, room, body, format, send_at_ms)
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
            self.publish(&entries);
            *guard = Some(Book {
                user,
                path,
                entries,
                read_back_ms: 0,
            });
        }
        Ok((guard, client))
    }

    /// Saves the book's messages, then sends them to the subscribers.
    async fn commit(&self, book: &Book) -> Result<(), ScheduledError> {
        store::save(&book.path, &book.entries).await?;
        self.publish(&book.entries);
        Ok(())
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
        body: String,
        format: TextFormat,
        send_at_ms: u64,
    ) {
        match self
            .schedule_message(ctx, room, body, format, send_at_ms)
            .await
        {
            Ok(item) => ctx.emit(Event::Scheduled(ScheduledEvt::Scheduled { request, item })),
            Err(err) => ctx.error(Area::Scheduled, Some(request), err.kind()),
        }
    }

    /// Lists a message for `send_at_ms`: held by the homeserver when it supports delayed events and
    /// the time is still ahead, else by this device.
    async fn schedule_message(
        &self,
        ctx: &CoreCtx,
        room: RoomId,
        body: String,
        format: TextFormat,
        send_at_ms: u64,
    ) -> Result<ScheduledMessage, ScheduledError> {
        let (mut guard, client) = self.lock_book(ctx).await?;
        let book = guard.as_mut().ok_or(ScheduledError::NotLoggedIn)?;
        let room_id = OwnedRoomId::try_from(room.as_str())
            .map_err(|_| ScheduledError::RoomNotFound(room.as_str().to_owned()))?;
        if client.get_room(&room_id).is_none() {
            return Err(ScheduledError::RoomNotFound(room.as_str().to_owned()));
        }
        let txn = TransactionId::new();
        let id = ScheduledId(txn.to_string());
        let now = self.now();
        let delay_id = if send_at_ms > now && homeserver_holds(&client).await {
            let delay = Duration::from_millis(send_at_ms - now);
            let content = build_content(&body, format);
            Some(server::create_delayed(&client, room_id, txn, delay, &content).await?)
        } else {
            None
        };
        let item = ScheduledMessage {
            id,
            room,
            body,
            format,
            send_at_ms,
            mode: if delay_id.is_some() {
                ScheduleMode::Server
            } else {
                ScheduleMode::Local
            },
            state: ScheduledState::Pending,
        };
        book.entries.push(Entry {
            item: item.clone(),
            delay_id: delay_id.clone(),
        });
        if let Err(err) = self.commit(book).await {
            book.entries.pop();
            if let Some(delay_id) = delay_id {
                cancel_quietly(&client, &delay_id).await;
            }
            return Err(err);
        }
        Ok(item)
    }

    /// Cancels a message, and answers `Cancelled`.
    async fn cancel(&self, ctx: &CoreCtx, request: RequestId, id: ScheduledId) {
        match self.cancel_message(ctx, &id).await {
            Ok(()) => ctx.emit(Event::Scheduled(ScheduledEvt::Cancelled { request, id })),
            Err(err) => ctx.error(Area::Scheduled, Some(request), err.kind()),
        }
    }

    /// Removes a message, and cancels its delayed event when the homeserver holds it.
    async fn cancel_message(&self, ctx: &CoreCtx, id: &ScheduledId) -> Result<(), ScheduledError> {
        let (mut guard, client) = self.lock_book(ctx).await?;
        let book = guard.as_mut().ok_or(ScheduledError::NotLoggedIn)?;
        let index = position(&book.entries, id)?;
        let entry = &book.entries[index];
        if let (Some(delay_id), ScheduledState::Pending) = (&entry.delay_id, &entry.item.state) {
            server::update(&client, delay_id, UpdateAction::Cancel).await?;
        }
        book.entries.remove(index);
        self.commit(book).await
    }

    /// Sends a message now, and answers `SentNow`.
    async fn send_now(&self, ctx: &CoreCtx, request: RequestId, id: ScheduledId) {
        match self.send_now_message(ctx, &id).await {
            Ok(()) => ctx.emit(Event::Scheduled(ScheduledEvt::SentNow { request, id })),
            Err(err) => ctx.error(Area::Scheduled, Some(request), err.kind()),
        }
    }

    /// Sends a message now. A message the homeserver holds is sent by it, and the read-back confirms
    /// it later; any other message (or a failed one) is sent by this device.
    async fn send_now_message(
        &self,
        ctx: &CoreCtx,
        id: &ScheduledId,
    ) -> Result<(), ScheduledError> {
        let (mut guard, client) = self.lock_book(ctx).await?;
        let book = guard.as_mut().ok_or(ScheduledError::NotLoggedIn)?;
        let index = position(&book.entries, id)?;
        let entry = book.entries[index].clone();
        if let (Some(delay_id), ScheduledState::Pending) = (&entry.delay_id, &entry.item.state) {
            server::update(&client, delay_id, UpdateAction::Send).await?;
            book.read_back_ms = 0;
            return Ok(());
        }
        drop(guard);
        let result = send_entry(&client, &entry).await;
        self.settle(ctx, id, result).await
    }

    /// Applies the result of a send from this device: a sent message is removed, a failed one
    /// stays listed as failed. Returns the result, so the caller answers or reports it.
    async fn settle(
        &self,
        ctx: &CoreCtx,
        id: &ScheduledId,
        result: Result<(), ScheduledError>,
    ) -> Result<(), ScheduledError> {
        match &result {
            Ok(()) => self.change(ctx, id, Change::Forget).await?,
            Err(err) => self.change(ctx, id, Change::Fail(err.kind())).await?,
        }
        result
    }

    /// Changes one message of the book, if it is still listed, and saves the book.
    async fn change(
        &self,
        ctx: &CoreCtx,
        id: &ScheduledId,
        change: Change,
    ) -> Result<(), ScheduledError> {
        let (mut guard, _client) = self.lock_book(ctx).await?;
        let book = guard.as_mut().ok_or(ScheduledError::NotLoggedIn)?;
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
        let due: Vec<Entry> = match self.lock_book(ctx).await {
            Ok((guard, _)) => guard
                .as_ref()
                .map(|book| {
                    book.entries
                        .iter()
                        .filter(|entry| {
                            entry.delay_id.is_none()
                                && entry.item.state == ScheduledState::Pending
                                && entry.item.send_at_ms <= now
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default(),
            Err(err) => {
                tracing::debug!("scheduled messages not loaded: {err}");
                return;
            }
        };
        for entry in due {
            let result = send_entry(&client, &entry).await;
            let (id, room) = (entry.item.id, entry.item.room);
            match self.settle(ctx, &id, result).await {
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
                        if self
                            .change(ctx, &id, Change::Fail(kind.clone()))
                            .await
                            .is_ok()
                        {
                            ctx.emit(Event::Scheduled(ScheduledEvt::Failed { id, room, kind }));
                        }
                    }
                }
                Err(err) if matches!(err.kind(), ErrorKind::NotFound) => {
                    if let Err(err) = self.change(ctx, &id, Change::Forget).await {
                        tracing::warn!("cannot forget a message the homeserver lost: {err}");
                    }
                }
                Err(err) => tracing::debug!("cannot read a delayed event back: {err}"),
            }
        }
    }

    /// Removes a message the homeserver sent, and reports it.
    async fn forget_and_report(&self, ctx: &CoreCtx, id: ScheduledId, room: RoomId) {
        match self.change(ctx, &id, Change::Forget).await {
            Ok(()) => ctx.emit(Event::Scheduled(ScheduledEvt::Sent { id, room })),
            Err(err) => tracing::warn!("cannot forget a sent message: {err}"),
        }
    }

    /// Serves a `ListKey::Scheduled` subscription: the list, re-sent in full on each change.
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
            loop {
                let items: Arc<Vec<ScheduledMessage>> = view.borrow_and_update().clone();
                if matches!(sink.reset(items.to_vec()).await, SinkState::Closed) {
                    break;
                }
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

/// The content of a scheduled text message: the content the composer sends.
fn build_content(body: &str, format: TextFormat) -> RoomMessageEventContent {
    compose::build(body, format, TextKind::Text, &[]).with_relation(None)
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
    room.send(build_content(&entry.item.body, entry.item.format))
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

/// The index of the message `id` in the book.
fn position(entries: &[Entry], id: &ScheduledId) -> Result<usize, ScheduledError> {
    entries
        .iter()
        .position(|entry| &entry.item.id == id)
        .ok_or(ScheduledError::NotFound)
}
