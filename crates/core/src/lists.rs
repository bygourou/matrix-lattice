//! Producer tasks of the live list subscriptions. A subscription is one task that pushes
//! diffs into its sink. The registry keeps at most one task per [`ListKey`]: a new
//! subscription replaces the old one, and cancel or logout aborts them.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::task::AbortHandle;

use crate::api::ListKey;

/// Running producer per key, with the generation that spawned it.
type Tasks = HashMap<ListKey, (u64, AbortHandle)>;

/// Everything the registry guards with one lock, so the generation and the shutdown
/// flag are always read and written together with the map.
#[derive(Debug, Default)]
struct State {
    tasks: Tasks,
    /// Generation given to the next producer.
    next: u64,
    /// Set by [`ListRegistry::cancel_all`]: later spawns are dropped.
    closed: bool,
}

/// Producer tasks of the live list subscriptions, one per [`ListKey`].
#[derive(Debug, Default)]
pub struct ListRegistry {
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ListRegistry {
    /// Runs `fut` as the producer of `key`, aborting the one already running for it.
    /// After [`Self::cancel_all`] the future is dropped without running.
    /// Must be called inside a tokio runtime.
    pub fn spawn<F>(&self, key: ListKey, fut: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        // Held across the spawn: a producer that finishes at once waits for the insert
        // below before it looks for its own entry.
        let mut state = lock(&self.state);
        if state.closed {
            tracing::debug!(?key, "list subscribed after shutdown, dropped");
            return;
        }
        let generation = state.next;
        state.next += 1;
        let registry = Arc::clone(&self.state);
        let cleanup_key = key.clone();
        let handle = tokio::spawn(async move {
            fut.await;
            let mut state = lock(&registry);
            // Only remove our own entry: a replaced producer must not remove its successor.
            if state
                .tasks
                .get(&cleanup_key)
                .is_some_and(|(current, _)| *current == generation)
            {
                state.tasks.remove(&cleanup_key);
            }
        });
        if let Some((_, previous)) = state.tasks.insert(key, (generation, handle.abort_handle())) {
            previous.abort();
        }
    }

    /// Aborts the producer of `key` and forgets it. `true` if one was running.
    pub fn cancel(&self, key: &ListKey) -> bool {
        let removed = lock(&self.state).tasks.remove(key);
        match removed {
            Some((_, handle)) => {
                handle.abort();
                true
            }
            None => false,
        }
    }

    /// Aborts every producer and refuses new ones (core shutdown only).
    pub fn cancel_all(&self) {
        self.abort_producers(true);
    }

    /// Aborts every producer but keeps accepting new ones (logout: a later login in the
    /// same process subscribes again).
    pub fn reset(&self) {
        self.abort_producers(false);
    }

    fn abort_producers(&self, close: bool) {
        let drained: Vec<AbortHandle> = {
            let mut state = lock(&self.state);
            state.closed |= close;
            state.tasks.drain().map(|(_, (_, handle))| handle).collect()
        };
        for handle in drained {
            handle.abort();
        }
    }

    /// Whether a producer is running for `key`.
    pub fn is_active(&self, key: &ListKey) -> bool {
        lock(&self.state).tasks.contains_key(key)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::oneshot;

    use super::*;
    use crate::api::RoomId;

    /// Yields until `done` holds, for at most one second. Never sleeps.
    async fn wait_until(mut done: impl FnMut() -> bool) {
        let wait = async {
            while !done() {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(1), wait)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn spawn_replaces_previous_producer() {
        let registry = ListRegistry::default();
        let (tx, rx) = oneshot::channel::<()>();
        registry.spawn(ListKey::RoomList, async move {
            // Dropped with the future when the producer is aborted.
            let _keep_open = tx;
            std::future::pending::<()>().await;
        });
        registry.spawn(ListKey::RoomList, std::future::pending::<()>());

        let result = tokio::time::timeout(Duration::from_secs(1), rx)
            .await
            .unwrap();
        assert!(result.is_err());
        assert!(registry.is_active(&ListKey::RoomList));
    }

    #[tokio::test]
    async fn finished_producer_is_removed() {
        let registry = ListRegistry::default();
        registry.spawn(ListKey::RoomList, async {});

        wait_until(|| !registry.is_active(&ListKey::RoomList)).await;
    }

    #[tokio::test]
    async fn old_producer_does_not_remove_replacement() {
        let registry = ListRegistry::default();
        let (release_old, gate_old) = oneshot::channel::<()>();
        let (done_tx, done_rx) = oneshot::channel::<()>();
        registry.spawn(ListKey::RoomList, async move {
            let _ = gate_old.await;
            let _ = done_tx.send(());
        });
        // A replacement under a newer generation. The real replace path aborts the old
        // producer before it can finish, so this installs the entry directly to reach
        // the generation guard.
        let replacement = tokio::spawn(std::future::pending::<()>());
        lock(&registry.state)
            .tasks
            .insert(ListKey::RoomList, (u64::MAX, replacement.abort_handle()));

        let _ = release_old.send(());
        tokio::time::timeout(Duration::from_secs(1), done_rx)
            .await
            .unwrap()
            .unwrap();

        assert!(registry.is_active(&ListKey::RoomList));
        let generation = lock(&registry.state)
            .tasks
            .get(&ListKey::RoomList)
            .map(|(generation, _)| *generation);
        assert_eq!(generation, Some(u64::MAX));
        registry.cancel_all();
    }

    #[tokio::test]
    async fn reset_aborts_producers_and_stays_open() {
        let registry = ListRegistry::default();
        let (tx, rx) = oneshot::channel::<()>();
        registry.spawn(ListKey::RoomList, async move {
            let _keep_open = tx;
            std::future::pending::<()>().await;
        });

        registry.reset();
        // The aborted producer drops its sender.
        assert!(rx.await.is_err());

        registry.spawn(ListKey::RoomList, std::future::pending::<()>());
        assert!(registry.is_active(&ListKey::RoomList));
        registry.cancel_all();
    }

    #[tokio::test]
    async fn cancel_all_aborts_everything() {
        let registry = ListRegistry::default();
        let room = ListKey::Members(RoomId::from("!room:example.org"));
        let (tx_list, rx_list) = oneshot::channel::<()>();
        let (tx_members, rx_members) = oneshot::channel::<()>();
        registry.spawn(ListKey::RoomList, async move {
            let _keep_open = tx_list;
            std::future::pending::<()>().await;
        });
        registry.spawn(room.clone(), async move {
            let _keep_open = tx_members;
            std::future::pending::<()>().await;
        });

        registry.cancel_all();

        let timeout = Duration::from_secs(1);
        assert!(
            tokio::time::timeout(timeout, rx_list)
                .await
                .unwrap()
                .is_err()
        );
        assert!(
            tokio::time::timeout(timeout, rx_members)
                .await
                .unwrap()
                .is_err()
        );
        assert!(!registry.is_active(&ListKey::RoomList));
        assert!(!registry.is_active(&room));
    }

    #[tokio::test]
    async fn spawn_after_cancel_all_is_dropped() {
        let registry = ListRegistry::default();
        registry.cancel_all();

        let (tx, rx) = oneshot::channel::<()>();
        registry.spawn(ListKey::RoomList, async move {
            let _ = tx.send(());
        });

        assert!(!registry.is_active(&ListKey::RoomList));
        // The future was dropped unrun, so its sender is gone and the receiver fails.
        let result = tokio::time::timeout(Duration::from_secs(1), rx)
            .await
            .unwrap();
        assert!(result.is_err());
    }
}
