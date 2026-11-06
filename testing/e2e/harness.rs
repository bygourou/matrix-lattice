//! Shared helpers of the end-to-end tests: users of this run, one core per client device,
//! waiting for events. Settings come from `tools/e2e` through environment variables.

use std::time::Duration;

use lattice_core::Core;
use lattice_core::api::crypto::{CrossSigningStatus, CryptoEvt, CryptoStatus};
use lattice_core::api::rooms::SyncStatus;
use lattice_core::api::session::{Account, Password};
use lattice_core::api::{
    Command, CoreHandle, CryptoCmd, Event, ListDiff, ListStream, RequestId, RoomsCmd, RoomsEvt,
    SessionCmd, SessionEvt,
};
use lattice_core::ports::CoreConfig;
use lattice_core::test_util;
use tempfile::TempDir;
use tokio::sync::broadcast;

/// How long a step may take against the local homeserver (sync, key upload, federation-free).
pub const STEP: Duration = Duration::from_secs(30);

/// How often a status wait restarts the status watcher (see [`Device::wait_status`]).
const STATUS_POLL: Duration = Duration::from_secs(2);

/// The homeserver URL of the test stack.
pub fn homeserver() -> String {
    env("LATTICE_E2E_HS")
}

/// The user id of user `n` (1 to 6) registered for this run.
pub fn user(n: u8) -> String {
    format!("@{}u{n}:localhost", env("LATTICE_E2E_PREFIX"))
}

/// The password of every user of this run.
pub fn password() -> Password {
    Password(env("LATTICE_E2E_PASSWORD"))
}

fn env(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} is not set: run the tests with tools/e2e"))
}

/// One client device: a core on its own data directory, with its event receiver.
pub struct Device {
    pub core: CoreHandle,
    pub events: broadcast::Receiver<Event>,
    pub account: Option<Account>,
    /// Kept so that [`Device::restart`] starts the new core on the same stores and secrets.
    config: CoreConfig,
    dir: TempDir,
}

impl Device {
    /// Starts a core with fresh stores and no session.
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = test_util::test_config(dir.path());
        Self::start(config, dir)
    }

    fn start(config: CoreConfig, dir: TempDir) -> Self {
        let core = Core::start(config.clone());
        let events = core.subscribe();
        Self {
            core,
            events,
            account: None,
            config,
            dir,
        }
    }

    /// Stops this device's core and starts a new one on the same data directory and the same
    /// config, as a restarted app. The new core has no session: it must restore the saved one.
    pub async fn restart(mut self) -> Self {
        // The SDK does not stop sync when its handles go: stop it first.
        self.send(Command::Rooms(RoomsCmd::StopSync));
        self.wait("the sync stop", |event| {
            matches!(event, Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle)))
        })
        .await;
        let Self {
            core,
            mut events,
            config,
            dir,
            ..
        } = self;
        drop(core);
        // The core stops once its last handle is gone. Its event sender stops with it, so
        // the broadcast closes.
        tokio::time::timeout(STEP, async {
            while !matches!(
                events.recv().await,
                Err(broadcast::error::RecvError::Closed)
            ) {}
        })
        .await
        .expect("the core did not stop");
        Self::start(config, dir)
    }

    /// Starts a core and logs user `n` in with a password, as a new device.
    pub async fn logged_in(n: u8) -> Self {
        let mut device = Self::new();
        device.login(n).await;
        device
    }

    /// Logs user `n` in with a password and waits for `LoggedIn`.
    pub async fn login(&mut self, n: u8) {
        let request = RequestId::next();
        self.send(Command::Session(SessionCmd::LoginPassword {
            request,
            homeserver_url: homeserver(),
            username: user(n),
            password: password(),
        }));
        let event = self
            .wait("LoggedIn", |event| {
                matches!(event, Event::Session(SessionEvt::LoggedIn { request: r, .. }) if *r == request)
            })
            .await;
        let Event::Session(SessionEvt::LoggedIn { account, .. }) = event else {
            unreachable!()
        };
        self.account = Some(account);
    }

    /// Sends a command to this device's core.
    pub fn send(&self, cmd: Command) {
        self.core.send(cmd).expect("core running");
    }

    /// Waits up to [`STEP`] for the first event matching `pred`, skipping the others. Panics
    /// with `what` on timeout, and on any `Event::Error` that answers nothing in particular is
    /// not treated specially: tests that expect errors match them in `pred`.
    pub async fn wait(&mut self, what: &str, pred: impl FnMut(&Event) -> bool) -> Event {
        test_util::await_event(&mut self.events, STEP, pred)
            .await
            .unwrap_or_else(|| panic!("timed out waiting for {what}"))
    }

    /// Waits for an own crypto status (`CryptoEvt::Status`) that matches `pred`, within
    /// [`STEP`]. The core re-reads the cross-signing state only every 30 s, so the status
    /// watcher is restarted every [`STATUS_POLL`]: `WatchStatus` answers the current status at
    /// once.
    pub async fn wait_status(
        &mut self,
        what: &str,
        pred: impl Fn(&CryptoStatus) -> bool,
    ) -> CryptoStatus {
        for _ in 0..STEP.as_secs() / STATUS_POLL.as_secs() {
            self.send(Command::Crypto(CryptoCmd::WatchStatus));
            let event = test_util::await_event(
                &mut self.events,
                STATUS_POLL,
                |event| matches!(event, Event::Crypto(CryptoEvt::Status(status)) if pred(status)),
            )
            .await;
            if let Some(Event::Crypto(CryptoEvt::Status(status))) = event {
                return status;
            }
        }
        panic!("timed out waiting for {what}");
    }

    /// Waits for the cross-signing identity the first login of the account sets up
    /// (`auto_enable_cross_signing`; under MAS the first upload needs no approval).
    pub async fn bootstrap_cross_signing(&mut self, what: &str) {
        self.wait_status(what, |status| {
            status.cross_signing == CrossSigningStatus::SetUp
        })
        .await;
    }
}

/// Applies the diffs of `stream` to `items` until one item matches `pred`, and returns it.
/// Checks the items after each diff, so an item replaced in place (a decrypted message) is
/// seen as soon as its replacement arrives. Panics with `what` after [`STEP`].
pub async fn wait_item<T: Clone>(
    stream: &mut ListStream<T>,
    items: &mut Vec<T>,
    what: &str,
    pred: impl Fn(&T) -> bool,
) -> T {
    let found = tokio::time::timeout(STEP, async {
        loop {
            if let Some(item) = items.iter().find(|item| pred(item)) {
                return item.clone();
            }
            let diff: ListDiff<T> = stream
                .next()
                .await
                .unwrap_or_else(|| panic!("the list ended while waiting for {what}"));
            diff.apply(items)
                .unwrap_or_else(|err| panic!("a list diff does not apply: {err}"));
        }
    })
    .await;
    found.unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}
