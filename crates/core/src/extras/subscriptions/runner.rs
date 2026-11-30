//! The subscription runner: the watch over live taps and the run state of each account.

use super::*;

/// The backfill of the subscriptions. One run at a time: a request for the account of the run
/// while it goes is merged into one more pass of it, so a burst of requests does not pile up
/// backfills. A request for another account cancels the run.
#[derive(Debug, Default)]
pub(in crate::extras) struct Runner {
    run: Mutex<RunState>,
}

#[derive(Debug, Default)]
pub(super) struct RunState {
    current: Option<Current>,
    /// A request came while `current` was running: one more pass is due.
    pending: bool,
}

#[derive(Debug)]
pub(super) struct Current {
    owner: String,
    cancel: Arc<AtomicBool>,
}

impl Runner {
    /// Asks for a backfill of `owner`. Returns the cancel flag of the new run when the caller must
    /// start it. `None` when a run of `owner` goes: the request is merged into its next pass. A run
    /// of another account is cancelled.
    pub(in crate::extras) fn request(&self, owner: &str) -> Option<Arc<AtomicBool>> {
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
    pub(in crate::extras) fn finish(&self, cancel: &Arc<AtomicBool>) -> bool {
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
    pub(in crate::extras) fn cancel(&self) {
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
pub(in crate::extras) fn watch(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let taps = ctx.taps();
    let task = tokio::spawn(run_watch(Arc::clone(state), ctx.clone(), taps));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// Loops on login and logout. The receiver is the one subscribed by `watch`.
pub(super) async fn run_watch(
    state: Arc<StoreState>,
    ctx: CoreCtx,
    mut taps: broadcast::Receiver<Tap>,
) {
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
pub(super) async fn follow(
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
pub(super) async fn record(state: &Arc<StoreState>, ctx: &CoreCtx, owner: &str, taps: Vec<Tap>) {
    let taps = owned_by(taps, owner);
    if taps.is_empty() {
        return;
    }
    let arrival = Arrival::Live(now_millis_u64());
    if let Err(err) = apply_taps(state, ctx, owner, None, taps, arrival).await {
        tracing::warn!(error = %err, "subscriptions write failed");
    }
}
