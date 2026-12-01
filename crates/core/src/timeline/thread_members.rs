//! Which events are thread replies, kept across restarts. A redaction strips `m.relates_to`, so a
//! redacted reply no longer says it belongs to a thread and the SDK shows it in the main timeline
//! as "Message deleted". Every thread reply that sync delivers is remembered here (in the extras
//! store, once it is open), and the main timeline asks before it keeps a redacted event.
//!
//! Gap: replies the SDK only loads by pagination, and replies decrypted late, are not remembered.

use std::sync::{Arc, Mutex, PoisonError};

use crate::api::{EventId, RoomId};
use crate::extras::ExtrasStore;

/// Replies kept in memory while the extras store is not open yet (it opens at login, a moment
/// after sync can start). The oldest are dropped past this.
const PENDING_MAX: usize = 512;

type Reply = (RoomId, EventId, EventId);

#[derive(Debug, Default)]
struct State {
    store: Option<Arc<ExtrasStore>>,
    pending: Vec<Reply>,
}

/// The thread membership of the logged-in account. Cheap to share; one per core.
#[derive(Debug, Default)]
pub(crate) struct ThreadMembers {
    state: Mutex<State>,
}

impl ThreadMembers {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Uses `store` from now on, and writes what was seen before it was open.
    pub(crate) fn attach(&self, store: Arc<ExtrasStore>) {
        let pending = {
            let mut state = self.state();
            state.store = Some(Arc::clone(&store));
            std::mem::take(&mut state.pending)
        };
        if !pending.is_empty()
            && let Err(err) = store.remember_thread_replies(&pending)
        {
            tracing::warn!(error = %err, "thread replies not stored");
        }
    }

    /// Forgets the store and what waited for it (logout).
    pub(crate) fn detach(&self) {
        let mut state = self.state();
        state.store = None;
        state.pending.clear();
    }

    /// Remembers that `event` of `room` is a reply of thread `root`.
    pub(crate) async fn remember(&self, room: RoomId, event: EventId, root: EventId) {
        let store = {
            let mut state = self.state();
            match &state.store {
                Some(store) => Arc::clone(store),
                None => {
                    if state.pending.len() >= PENDING_MAX {
                        state.pending.remove(0);
                    }
                    state.pending.push((room, event, root));
                    return;
                }
            }
        };
        let written = tokio::task::spawn_blocking(move || {
            store.remember_thread_replies(&[(room, event, root)])
        })
        .await;
        match written {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!(error = %err, "thread reply not stored"),
            Err(err) => tracing::warn!(error = %err, "thread reply write did not finish"),
        }
    }

    /// The root of the thread `event` of `room` replied to, when it is known. Blocks briefly on
    /// the store: call it only for the rare redacted event.
    pub(crate) fn root_of(&self, room: &RoomId, event: &EventId) -> Option<EventId> {
        let store = {
            let state = self.state();
            if let Some((_, _, root)) = state
                .pending
                .iter()
                .find(|(r, e, _)| r == room && e == event)
            {
                return Some(root.clone());
            }
            state.store.clone()?
        };
        store.thread_root_of(room, event).unwrap_or_else(|err| {
            tracing::warn!(error = %err, "thread membership not read");
            None
        })
    }
}
