//! Browser logins (SSO, OIDC): the registry of the logins waiting for the browser, and the
//! cancellable, time-limited wait that every browser login flow shares.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::oneshot;
use url::Url;

use crate::api::{Event, RequestId, SessionEvt};
use crate::ctx::CoreCtx;
use crate::ports::UrlOpener;

/// How long a browser login may wait for the user before it fails.
pub(super) const LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Opens the login page `url` in the system browser, then tells the UI to wait for the user. When
/// the browser cannot be opened, the URL is sent so the user can copy it, and the login keeps
/// waiting.
pub(super) async fn open_browser(
    ctx: &CoreCtx,
    opener: Arc<dyn UrlOpener>,
    request: RequestId,
    url: String,
) {
    if !try_open(opener, url.clone()).await {
        ctx.emit(Event::Session(SessionEvt::LoginBrowserOpenFailed {
            request,
            url,
        }));
    }
    ctx.emit(Event::Session(SessionEvt::LoginWaitingForBrowser {
        request,
    }));
}

/// Whether the system browser was started on `url`. The URL must parse; the opener may block, so
/// it runs on a blocking thread.
async fn try_open(opener: Arc<dyn UrlOpener>, url: String) -> bool {
    let url = match Url::parse(&url) {
        Ok(url) => url,
        Err(err) => {
            tracing::warn!(error = %err, "the login URL is not valid");
            return false;
        }
    };
    match tokio::task::spawn_blocking(move || opener.open(&url)).await {
        Ok(Ok(())) => true,
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "opening the browser failed");
            false
        }
        Err(err) => {
            tracing::warn!(error = %err, "opening the browser failed");
            false
        }
    }
}

/// The browser logins in flight, by request. Cheap to clone: the clones share the registry.
#[derive(Debug, Default, Clone)]
pub(super) struct PendingLogins(Arc<Mutex<HashMap<RequestId, oneshot::Sender<()>>>>);

impl PendingLogins {
    /// Registers `request` as a login in flight. The receiver completes when the login is
    /// cancelled; the guard unregisters the login when dropped.
    pub(super) fn register(&self, request: RequestId) -> (PendingGuard, oneshot::Receiver<()>) {
        let (cancel, cancelled) = oneshot::channel();
        self.map().insert(request, cancel);
        let guard = PendingGuard {
            pending: self.clone(),
            request,
        };
        (guard, cancelled)
    }

    /// Cancels the login `login`. Returns `false` when no such login is in flight (unknown or
    /// already finished), which is not an error.
    pub(super) fn cancel(&self, login: RequestId) -> bool {
        let removed = self.map().remove(&login);
        match removed {
            Some(cancel) => {
                // The login may have finished meanwhile: then nobody is left to hear it.
                let _ = cancel.send(());
                true
            }
            None => false,
        }
    }

    fn map(&self) -> MutexGuard<'_, HashMap<RequestId, oneshot::Sender<()>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Keeps a login registered in [`PendingLogins`]. Dropping it removes the login.
#[derive(Debug)]
pub(super) struct PendingGuard {
    pending: PendingLogins,
    request: RequestId,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.pending.map().remove(&self.request);
    }
}

/// How a cancellable wait ended.
#[derive(Debug)]
pub(super) enum Outcome<T> {
    /// The future finished with this value.
    Done(T),
    /// The login was cancelled; the future was dropped.
    Cancelled,
    /// The time limit passed; the future was dropped.
    TimedOut,
}

/// Runs `fut` until it finishes, the login is cancelled, or `timeout` passes. Dropping `fut`
/// (on cancel or timeout) stops what it started, such as the SDK's loopback server.
pub(super) async fn run_cancellable<T>(
    request: RequestId,
    mut cancelled: oneshot::Receiver<()>,
    timeout: Duration,
    fut: impl Future<Output = T>,
) -> Outcome<T> {
    tokio::select! {
        // Only a real cancel counts: a dropped sender (the registration is gone) must not cancel.
        Ok(()) = &mut cancelled => {
            tracing::info!(?request, "browser login cancelled");
            Outcome::Cancelled
        }
        done = tokio::time::timeout(timeout, fut) => match done {
            Ok(value) => Outcome::Done(value),
            Err(_) => {
                tracing::warn!(?request, "browser login timed out");
                Outcome::TimedOut
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use crate::api::SessionCmd;
    use crate::ctx::{AreaHandler, CoreCtx};
    use crate::session::SessionHandler;
    use crate::test_util;

    use super::*;

    #[test]
    fn pending_registry_guard_removes_entry_on_drop() {
        let pending = PendingLogins::default();
        let request = RequestId::next();

        let (guard, mut cancelled) = pending.register(request);
        drop(guard);

        assert!(!pending.cancel(request));
        assert!(cancelled.try_recv().is_err());
    }

    #[test]
    fn pending_registry_cancel_signals_the_login() {
        let pending = PendingLogins::default();
        let request = RequestId::next();

        let (_guard, mut cancelled) = pending.register(request);

        assert!(pending.cancel(request));
        assert!(cancelled.try_recv().is_ok());
        // Cancelling twice: the second one finds nothing.
        assert!(!pending.cancel(request));
    }

    #[tokio::test]
    async fn cancel_login_unknown_is_noop() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = tokio::sync::broadcast::channel(8);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let handler = SessionHandler::default();

        handler
            .handle(
                SessionCmd::CancelLogin {
                    login: RequestId::next(),
                },
                &ctx,
            )
            .await;

        assert!(rx.try_recv().is_err());
        assert!(ctx.client().is_none());
    }

    #[tokio::test]
    async fn run_cancellable_dropped_registration_does_not_cancel() {
        let pending = PendingLogins::default();
        let request = RequestId::next();
        let (guard, cancelled) = pending.register(request);
        // Dropping the guard drops the sender without sending: that is not a cancel.
        drop(guard);

        let outcome =
            run_cancellable(request, cancelled, Duration::from_secs(5), async { 7 }).await;

        assert!(matches!(outcome, Outcome::Done(7)));
    }

    #[tokio::test]
    async fn run_cancellable_returns_the_value_when_not_cancelled() {
        let pending = PendingLogins::default();
        let request = RequestId::next();
        let (_guard, cancelled) = pending.register(request);

        let outcome =
            run_cancellable(request, cancelled, Duration::from_secs(5), async { 7 }).await;

        assert!(matches!(outcome, Outcome::Done(7)));
    }
}
