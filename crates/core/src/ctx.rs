//! What every area handler gets: the [`AreaHandler`] trait and the shared [`CoreCtx`].

use std::future::Future;
use std::sync::Arc;

use matrix_sdk::Client;
use tokio::sync::{broadcast, watch};

use crate::api::{Area, ErrorKind, Event, EventId, ListSubscription, RequestId, RoomId, UserId};
use crate::lists::ListRegistry;
use crate::ports::{CoreConfig, SecretStore, UrlOpener};

/// Capacity of the internal taps broadcast.
pub const TAP_CAPACITY: usize = 1024;

/// One area of the core (`core/src/<area>/mod.rs`). The dispatch loop runs every
/// command in its own task, so `handle` may await as long as it needs.
pub trait AreaHandler: Send + Sync + 'static {
    /// The area's command enum (`api/<area>.rs`).
    type Cmd: Send + 'static;

    /// Runs one command. Answers and failures go out through `ctx.emit`/`ctx.error`.
    fn handle(&self, cmd: Self::Cmd, ctx: &CoreCtx) -> impl Future<Output = ()> + Send;

    /// Serves a list subscription routed to this area (see `ListKey`). Return quickly:
    /// run the producer through `ctx.lists().spawn(key, …)` so logout and shutdown
    /// cancel it. The default drops the subscription, which ends the UI's stream.
    fn subscribe_list(
        &self,
        sub: ListSubscription,
        ctx: &CoreCtx,
    ) -> impl Future<Output = ()> + Send {
        let _ = ctx;
        async move {
            tracing::warn!(key = ?sub.key, "list not served by this area");
        }
    }
}

/// A decrypted event seen by sync, for core-internal consumers (W10 mods, search).
/// Published by the timeline area (W3.20); never sent to the UI.
#[derive(Clone, Debug, PartialEq)]
pub enum Tap {
    /// An `m.room.message` (edits carry the new body).
    Message {
        /// Room it was sent in.
        room: RoomId,
        /// The event (for edits: the edit event).
        event: EventId,
        /// Sender.
        sender: UserId,
        /// Plain-text body.
        body: String,
        /// `origin_server_ts`, milliseconds since the Unix epoch.
        timestamp_ms: u64,
    },
    /// An `m.room.redaction`.
    Redaction {
        /// Room it was sent in.
        room: RoomId,
        /// The redacted event.
        redacts: EventId,
        /// Who redacted it.
        by: UserId,
    },
}

/// Shared state handed to every handler. Cheap to clone.
#[derive(Clone, Debug)]
pub struct CoreCtx {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    config: CoreConfig,
    events: broadcast::Sender<Event>,
    client: watch::Sender<Option<Client>>,
    taps: broadcast::Sender<Tap>,
    lists: ListRegistry,
}

impl CoreCtx {
    /// Builds the context around the core's event sender.
    pub fn new(config: CoreConfig, events: broadcast::Sender<Event>) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                events,
                client: watch::Sender::new(None),
                taps: broadcast::Sender::new(TAP_CAPACITY),
                lists: ListRegistry::default(),
            }),
        }
    }

    /// Ports and directories the core was started with.
    pub fn config(&self) -> &CoreConfig {
        &self.inner.config
    }

    /// The keyring port.
    pub fn secrets(&self) -> &Arc<dyn SecretStore> {
        &self.inner.config.secrets
    }

    /// The URL opener port.
    pub fn url_opener(&self) -> &Arc<dyn UrlOpener> {
        &self.inner.config.url_opener
    }

    /// The logged-in client, if any.
    pub fn client(&self) -> Option<Client> {
        self.inner.client.borrow().clone()
    }

    /// Sets (login, restore) or clears (logout) the client. Only the session area calls it.
    pub fn set_client(&self, client: Option<Client>) {
        self.inner.client.send_replace(client);
    }

    /// Watches login/logout, for areas that start tasks once a client exists.
    pub fn client_changes(&self) -> watch::Receiver<Option<Client>> {
        self.inner.client.subscribe()
    }

    /// Broadcasts an event to the UI. Having no subscriber is not an error.
    pub fn emit(&self, event: Event) {
        let _ = self.inner.events.send(event);
    }

    /// Broadcasts `Event::Error`.
    pub fn error(&self, area: Area, request: Option<RequestId>, kind: ErrorKind) {
        self.emit(Event::Error {
            area,
            request,
            kind,
        });
    }

    /// Subscribes to the internal taps.
    pub fn taps(&self) -> broadcast::Receiver<Tap> {
        self.inner.taps.subscribe()
    }

    /// Publishes a tap (timeline area only).
    pub fn publish_tap(&self, tap: Tap) {
        let _ = self.inner.taps.send(tap);
    }

    /// Producer tasks of the live list subscriptions.
    pub fn lists(&self) -> &ListRegistry {
        &self.inner.lists
    }
}
