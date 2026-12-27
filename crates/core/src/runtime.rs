//! The dispatch loop. [`Core::start`] creates the channels and runs [`run`], which hands
//! each [`Command`] to its area handler and each list subscription to the area that
//! serves it. Every command and every subscription runs in its own task, so the loop
//! itself never waits on a handler.
//!
//! [`Core::start_with_shutdown`] adds a [`CoreShutdown`] that drains the core before it
//! stops: the queued commands still run, and the command tasks in flight get a grace period.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::{Notify, oneshot};

use crate::api::{Area, Command, CoreEndpoint, CoreHandle, ListKey, ListSubscription};
use crate::calls::CallsHandler;
use crate::crypto::CryptoHandler;
use crate::ctx::{AreaHandler, CoreCtx};
use crate::extras::ExtrasHandler;
use crate::media::MediaHandler;
use crate::ports::CoreConfig;
use crate::rooms::RoomsHandler;
use crate::scheduled::ScheduledHandler;
use crate::search::SearchHandler;
use crate::session::SessionHandler;
use crate::settings::SettingsHandler;
use crate::timeline::TimelineHandler;

/// Entry point of the core.
pub struct Core;

impl Core {
    /// Starts the core. Must be called inside a tokio runtime. The core stops when its last
    /// `CoreHandle` is dropped, without waiting for the commands in flight: use
    /// [`Core::start_with_shutdown`] to drain it first.
    pub fn start(config: CoreConfig) -> CoreHandle {
        let (handle, _shutdown) = Self::start_with_shutdown(config);
        handle
    }

    /// Starts the core like [`Core::start`], and returns the [`CoreShutdown`] that drains it.
    /// Dropping the `CoreShutdown` without draining leaves the core as `Core::start` does.
    pub fn start_with_shutdown(config: CoreConfig) -> (CoreHandle, CoreShutdown) {
        let (handle, endpoint) = CoreHandle::channel();
        let ctx = CoreCtx::with_media(
            config,
            endpoint.events.clone(),
            endpoint.video_frames.clone(),
            endpoint.camera.clone(),
            endpoint.screen.clone(),
        );
        let handlers = Handlers::default();
        handlers.start(&ctx);
        let (shutdown, drain) = shutdown_link();
        tokio::spawn(run(endpoint, ctx, handlers, drain));
        (handle, shutdown)
    }
}

/// Stops a core after draining it. Returned by [`Core::start_with_shutdown`].
#[derive(Debug)]
pub struct CoreShutdown {
    /// Carries the grace period to the dispatch loop.
    request: oneshot::Sender<Duration>,
    /// Closes once the dispatch loop has stopped.
    finished: oneshot::Receiver<()>,
}

impl CoreShutdown {
    /// Drains the core and waits until it has stopped.
    ///
    /// The commands still queued are run, and no new command is taken. The command tasks
    /// running at that point get `timeout` to finish; those still running after it are left
    /// to the runtime. Then the core stops as when its last `CoreHandle` is dropped. Returns at
    /// once when the core has already stopped.
    pub async fn drain(self, timeout: Duration) {
        if self.request.send(timeout).is_ok() {
            // The loop drops its end when it returns, so this also ends when it stopped alone.
            let _ = self.finished.await;
        }
    }
}

/// The dispatch loop's side of [`CoreShutdown`].
struct DrainLink {
    /// The drain request, `None` once it can no longer come (the `CoreShutdown` was dropped).
    request: Option<oneshot::Receiver<Duration>>,
    /// Sent to (or dropped) when the loop has stopped.
    finished: oneshot::Sender<()>,
}

/// A connected [`CoreShutdown`] and the [`DrainLink`] that `run` listens to.
fn shutdown_link() -> (CoreShutdown, DrainLink) {
    let (request, request_rx) = oneshot::channel();
    let (finished, finished_rx) = oneshot::channel();
    let shutdown = CoreShutdown {
        request,
        finished: finished_rx,
    };
    let link = DrainLink {
        request: Some(request_rx),
        finished,
    };
    (shutdown, link)
}

impl DrainLink {
    /// Resolves with the grace period once a drain is requested. Never resolves when no
    /// request can come any more.
    async fn requested(&mut self) -> Duration {
        let Some(request) = self.request.as_mut() else {
            return std::future::pending().await;
        };
        match request.await {
            Ok(timeout) => timeout,
            Err(_) => {
                self.request = None;
                std::future::pending().await
            }
        }
    }
}

/// Counts the command tasks still running, so that a drain can wait for them. Each task
/// holds an [`InFlightGuard`], so a finished task leaves nothing behind.
#[derive(Debug, Default)]
struct InFlight {
    count: AtomicUsize,
    /// Notified when the count drops to zero.
    idle: Notify,
}

/// One running command task, counted until the guard is dropped (also when the task panics).
struct InFlightGuard(Arc<InFlight>);

impl InFlight {
    /// Counts one more running task, until the returned guard is dropped.
    fn enter(self: &Arc<Self>) -> InFlightGuard {
        self.count.fetch_add(1, Ordering::SeqCst);
        InFlightGuard(Arc::clone(self))
    }

    /// The number of tasks running now.
    fn running(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    /// Resolves once no task is running. Callers bound the wait with a timeout, since a task
    /// may never finish.
    async fn wait_idle(&self) {
        loop {
            // Registered before the check, so a task that ends in between still wakes us.
            let mut idle = std::pin::pin!(self.idle.notified());
            idle.as_mut().enable();
            if self.running() == 0 {
                return;
            }
            idle.await;
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.0.count.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.idle.notify_waiters();
        }
    }
}

/// One handler per area, shared by every task spawned for that area.
#[derive(Default)]
struct Handlers {
    session: Arc<SessionHandler>,
    rooms: Arc<RoomsHandler>,
    timeline: Arc<TimelineHandler>,
    media: Arc<MediaHandler>,
    crypto: Arc<CryptoHandler>,
    search: Arc<SearchHandler>,
    settings: Arc<SettingsHandler>,
    calls: Arc<CallsHandler>,
    extras: Arc<ExtrasHandler>,
    scheduled: Arc<ScheduledHandler>,
    /// The command tasks running, for the drain.
    inflight: Arc<InFlight>,
}

impl Handlers {
    /// Runs every area's [`AreaHandler::start`] hook.
    fn start(&self, ctx: &CoreCtx) {
        self.session.start(ctx);
        self.rooms.start(ctx);
        self.timeline.start(ctx);
        self.media.start(ctx);
        self.crypto.start(ctx);
        self.search.start(ctx);
        self.settings.start(ctx);
        self.calls.start(ctx);
        self.extras.start(ctx);
        self.scheduled.start(ctx);
    }
}

/// Routes commands and list subscriptions until the UI drops its handle or a drain is
/// requested. A drain routes the queued commands, waits for the command tasks in flight, then
/// stops. Either way it cancels the list producers and aborts the registered tasks. Command
/// tasks still running at the end are left to the runtime, as before.
async fn run(mut endpoint: CoreEndpoint, ctx: CoreCtx, handlers: Handlers, mut drain: DrainLink) {
    // Runs on every exit of this function, a panic included.
    let stop = StopGuard(ctx.clone());
    let grace = loop {
        tokio::select! {
            cmd = endpoint.commands.recv() => match cmd {
                Some(cmd) => dispatch(cmd, &handlers, &ctx),
                None => break None,
            },
            sub = endpoint.lists.recv() => match sub {
                Some(sub) => route_list(sub, &handlers, &ctx),
                None => break None,
            },
            timeout = drain.requested() => break Some(timeout),
        }
    };
    // The list producers stop before the wait: nothing reads them during a drain.
    ctx.lists().cancel_all();
    if let Some(timeout) = grace {
        // Closed first, then emptied: a command sent from now on is refused, and every command
        // sent before is still in the channel and is routed here.
        endpoint.commands.close();
        while let Ok(cmd) = endpoint.commands.try_recv() {
            dispatch(cmd, &handlers, &ctx);
        }
        if tokio::time::timeout(timeout, handlers.inflight.wait_idle())
            .await
            .is_err()
        {
            tracing::warn!(
                running = handlers.inflight.running(),
                "core drain timed out, command tasks left to the runtime"
            );
        }
    }
    // Background tasks hold `CoreCtx` clones, so dropping the context alone would never
    // abort them: stop them here, when the core stops, before the drain is reported as over.
    drop(stop);
    // Refuses new commands before the drain is reported as over.
    drop(endpoint);
    let _ = drain.finished.send(());
    tracing::debug!("core dispatch loop stopped");
}

/// Stops the core's tasks and releases its account when dropped (see `CoreCtx::abort_all_tasks`).
/// The dispatch loop drops it on a normal stop, and on unwinding if a handler panics.
struct StopGuard(CoreCtx);

impl Drop for StopGuard {
    fn drop(&mut self) {
        self.0.abort_all_tasks();
    }
}

fn dispatch(cmd: Command, handlers: &Handlers, ctx: &CoreCtx) {
    match cmd {
        Command::Session(cmd) => spawn_command(&handlers.session, ctx, &handlers.inflight, cmd),
        Command::Rooms(cmd) => spawn_command(&handlers.rooms, ctx, &handlers.inflight, cmd),
        Command::Timeline(cmd) => spawn_command(&handlers.timeline, ctx, &handlers.inflight, cmd),
        Command::Media(cmd) => spawn_command(&handlers.media, ctx, &handlers.inflight, cmd),
        Command::Crypto(cmd) => spawn_command(&handlers.crypto, ctx, &handlers.inflight, cmd),
        Command::Search(cmd) => spawn_command(&handlers.search, ctx, &handlers.inflight, cmd),
        Command::Settings(cmd) => spawn_command(&handlers.settings, ctx, &handlers.inflight, cmd),
        Command::Calls(cmd) => spawn_command(&handlers.calls, ctx, &handlers.inflight, cmd),
        Command::Extras(cmd) => spawn_command(&handlers.extras, ctx, &handlers.inflight, cmd),
        Command::Scheduled(cmd) => {
            spawn_command(&handlers.scheduled, ctx, &handlers.inflight, cmd);
        }
    }
}

fn spawn_command<H: AreaHandler>(
    handler: &Arc<H>,
    ctx: &CoreCtx,
    inflight: &Arc<InFlight>,
    cmd: H::Cmd,
) {
    let handler = Arc::clone(handler);
    let ctx = ctx.clone();
    let running = inflight.enter();
    let mut turn = handler.turn(&cmd);
    tokio::spawn(async move {
        let _running = running;
        if let Some(turn) = turn.as_mut() {
            turn.come().await;
        }
        handler.handle(cmd, &ctx).await;
    });
}

/// The area that serves a list. Exhaustive on `ListKey` on purpose: a new key forces a
/// routing decision here.
fn list_area(key: &ListKey) -> Area {
    match key {
        ListKey::RoomList
        | ListKey::Members(_)
        | ListKey::Spaces
        | ListKey::UnreadThreads
        | ListKey::SpaceChildren(_) => Area::Rooms,
        ListKey::Timeline(_) | ListKey::Thread { .. } => Area::Timeline,
        ListKey::Scheduled => Area::Scheduled,
    }
}

fn route_list(sub: ListSubscription, handlers: &Handlers, ctx: &CoreCtx) {
    match list_area(&sub.key) {
        Area::Rooms => spawn_list(&handlers.rooms, ctx, sub),
        Area::Timeline => spawn_list(&handlers.timeline, ctx, sub),
        Area::Scheduled => spawn_list(&handlers.scheduled, ctx, sub),
        area => tracing::warn!(?area, key = ?sub.key, "no area serves this list"),
    }
}

fn spawn_list<H: AreaHandler>(handler: &Arc<H>, ctx: &CoreCtx, sub: ListSubscription) {
    let handler = Arc::clone(handler);
    let ctx = ctx.clone();
    tokio::spawn(async move { handler.subscribe_list(sub, &ctx).await });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::api::RoomId;
    use crate::api::{
        CallsCmd, CallsEvt, CryptoCmd, CryptoEvt, Event, ExtrasCmd, ExtrasEvt, MediaCmd, MediaEvt,
        RequestId, RoomsCmd, RoomsEvt, SearchCmd, SearchEvt, SessionCmd, SessionEvt, SettingsCmd,
        SettingsEvt, TimelineCmd, TimelineEvt,
    };
    use crate::test_util::{self, await_event};

    /// Upper bound for any wait in these tests. A passing test never comes close.
    const TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    fn list_keys_route_to_their_area() {
        let room = RoomId::from("!room:example.org");
        assert_eq!(list_area(&ListKey::RoomList), Area::Rooms);
        assert_eq!(list_area(&ListKey::Members(room.clone())), Area::Rooms);
        assert_eq!(list_area(&ListKey::Timeline(room)), Area::Timeline);
    }

    #[tokio::test]
    async fn every_area_answers_ping() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();

        let requests: [RequestId; 9] = std::array::from_fn(|_| RequestId::next());
        let [
            session,
            rooms,
            timeline,
            media,
            crypto,
            search,
            settings,
            calls,
            extras,
        ] = requests;
        let commands = [
            Command::Session(SessionCmd::Ping { request: session }),
            Command::Rooms(RoomsCmd::Ping { request: rooms }),
            Command::Timeline(TimelineCmd::Ping { request: timeline }),
            Command::Media(MediaCmd::Ping { request: media }),
            Command::Crypto(CryptoCmd::Ping { request: crypto }),
            Command::Search(SearchCmd::Ping { request: search }),
            Command::Settings(SettingsCmd::Ping { request: settings }),
            Command::Calls(CallsCmd::Ping { request: calls }),
            Command::Extras(ExtrasCmd::Ping { request: extras }),
        ];
        let expected = [
            Event::Session(SessionEvt::Pong { request: session }),
            Event::Rooms(RoomsEvt::Pong { request: rooms }),
            Event::Timeline(TimelineEvt::Pong { request: timeline }),
            Event::Media(MediaEvt::Pong { request: media }),
            Event::Crypto(CryptoEvt::Pong { request: crypto }),
            Event::Search(SearchEvt::Pong { request: search }),
            Event::Settings(SettingsEvt::Pong { request: settings }),
            Event::Calls(CallsEvt::Pong { request: calls }),
            Event::Extras(ExtrasEvt::Pong { request: extras }),
        ];

        for cmd in commands {
            handle.send(cmd).unwrap();
        }
        for want in &expected {
            let got = await_event(&mut rx, Duration::from_secs(1), |evt| evt == want).await;
            assert_eq!(got.as_ref(), Some(want));
        }
    }

    /// Takes (key, name, how long it runs), and notes the names in the order they end.
    #[derive(Default)]
    struct Slow {
        turns: crate::turns::Turns<u8>,
        ended: std::sync::Mutex<Vec<&'static str>>,
    }

    impl AreaHandler for Slow {
        type Cmd = (u8, &'static str, u64);

        fn turn(&self, cmd: &Self::Cmd) -> Option<crate::ctx::Turn> {
            Some(self.turns.take(cmd.0))
        }

        async fn handle(&self, (_, name, ms): Self::Cmd, _ctx: &CoreCtx) {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            self.ended.lock().unwrap().push(name);
        }
    }

    #[tokio::test]
    async fn the_commands_of_one_key_run_in_order_and_the_others_do_not_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (_handle, endpoint) = CoreHandle::channel();
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), endpoint.events.clone());
        let handler = Arc::new(Slow::default());
        let inflight = Arc::new(InFlight::default());
        for cmd in [(1, "save", 200), (1, "load", 0), (2, "other", 0)] {
            spawn_command(&handler, &ctx, &inflight, cmd);
        }
        tokio::time::timeout(TIMEOUT, inflight.wait_idle())
            .await
            .unwrap();
        assert_eq!(*handler.ended.lock().unwrap(), ["other", "save", "load"]);
    }

    #[tokio::test]
    async fn dropping_every_handle_aborts_registered_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let (handle, endpoint) = CoreHandle::channel();
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), endpoint.events.clone());
        // The task holds a context clone, as real watchers do.
        let held = ctx.clone();
        let task = tokio::spawn(async move {
            let _held = held;
            std::future::pending::<()>().await
        });
        ctx.replace_task("test.watch", task.abort_handle());
        let (_shutdown, drain) = shutdown_link();
        let loop_task = tokio::spawn(run(endpoint, ctx, Handlers::default(), drain));
        drop(handle);
        loop_task.await.unwrap();
        assert!(task.await.unwrap_err().is_cancelled());
    }

    #[test]
    fn stop_guard_releases_the_account_when_unwinding() {
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::shared::SharedStores::new(&dir.path().join("data"));
        let config = crate::ports::CoreConfig {
            shared: shared.clone(),
            ..test_util::test_config(dir.path())
        };
        let ctx = CoreCtx::new(config, tokio::sync::broadcast::Sender::new(8));
        ctx.set_claim(shared.claim("@alice:example.org"));

        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _stop = StopGuard(ctx.clone());
            panic!("a handler panicked");
        }));
        assert!(unwound.is_err());
        assert!(shared.claim("@alice:example.org").is_some());
    }

    #[tokio::test]
    async fn unserved_list_stream_ends() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));

        let mut stream = handle.subscribe_list::<u32>(ListKey::RoomList);
        let next = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .unwrap();
        assert_eq!(next, None);
    }

    #[tokio::test]
    async fn drain_runs_queued_commands_before_stopping() {
        let dir = tempfile::tempdir().unwrap();
        let (handle, shutdown) = Core::start_with_shutdown(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let requests: Vec<RequestId> = (0..3).map(|_| RequestId::next()).collect();
        for &request in &requests {
            handle
                .send(Command::Rooms(RoomsCmd::Ping { request }))
                .unwrap();
        }

        // The commands are queued, not yet answered: the drain must still run them.
        shutdown.drain(TIMEOUT).await;

        for request in requests {
            let want = Event::Rooms(RoomsEvt::Pong { request });
            let got = await_event(&mut rx, TIMEOUT, |evt| *evt == want).await;
            assert_eq!(got, Some(want));
        }
        // And the core refuses anything sent after the drain.
        let late = RequestId::next();
        assert_eq!(
            handle.send(Command::Rooms(RoomsCmd::Ping { request: late })),
            Err(crate::api::CoreClosed)
        );
    }

    #[tokio::test]
    async fn drain_gives_up_after_the_timeout() {
        let dir = tempfile::tempdir().unwrap();
        // The UI handle stays alive, so only the drain request stops the loop.
        let (_handle, endpoint) = CoreHandle::channel();
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), endpoint.events.clone());
        let handlers = Handlers::default();
        let inflight = Arc::clone(&handlers.inflight);
        // A command task that never finishes: the test holds the guard the dispatch would.
        let _stuck = inflight.enter();
        let (shutdown, drain) = shutdown_link();
        let loop_task = tokio::spawn(run(endpoint, ctx, handlers, drain));

        let drained = tokio::time::timeout(TIMEOUT, shutdown.drain(Duration::from_millis(10)));
        assert!(
            drained.await.is_ok(),
            "the drain must not wait for the stuck task"
        );
        loop_task.await.unwrap();
        assert_eq!(inflight.running(), 1);
    }

    #[tokio::test]
    async fn wait_idle_resolves_once_the_last_task_ends() {
        let inflight = Arc::new(InFlight::default());
        let first = inflight.enter();
        let second = inflight.enter();
        let waiter = {
            let inflight = Arc::clone(&inflight);
            tokio::spawn(async move { inflight.wait_idle().await })
        };

        drop(first);
        assert_eq!(inflight.running(), 1);
        drop(second);

        tokio::time::timeout(TIMEOUT, waiter)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(inflight.running(), 0);
    }

    #[tokio::test]
    async fn panicking_command_task_releases_its_guard() {
        let inflight = Arc::new(InFlight::default());
        let running = inflight.enter();
        let panicked = tokio::spawn(async move {
            let _running = running;
            panic!("handler failed");
        });
        assert!(panicked.await.unwrap_err().is_panic());

        tokio::time::timeout(TIMEOUT, inflight.wait_idle())
            .await
            .unwrap();
        assert_eq!(inflight.running(), 0);
    }

    #[tokio::test]
    async fn dropping_shutdown_without_drain_keeps_core_running() {
        let dir = tempfile::tempdir().unwrap();
        let (handle, endpoint) = CoreHandle::channel();
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), endpoint.events.clone());
        let mut rx = handle.subscribe();
        let (shutdown, drain) = shutdown_link();
        drop(shutdown);
        let _loop_task = tokio::spawn(run(endpoint, ctx, Handlers::default(), drain));

        let request = RequestId::next();
        handle
            .send(Command::Rooms(RoomsCmd::Ping { request }))
            .unwrap();
        let want = Event::Rooms(RoomsEvt::Pong { request });
        let got = await_event(&mut rx, TIMEOUT, |evt| *evt == want).await;
        assert_eq!(got, Some(want));
    }
}
