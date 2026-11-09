//! The dispatch loop. [`Core::start`] creates the channels and runs [`run`], which hands
//! each [`Command`] to its area handler and each list subscription to the area that
//! serves it. Every command and every subscription runs in its own task, so the loop
//! itself never waits on a handler.

use std::sync::Arc;

use crate::api::{Area, Command, CoreEndpoint, CoreHandle, ListKey, ListSubscription};
use crate::calls::CallsHandler;
use crate::crypto::CryptoHandler;
use crate::ctx::{AreaHandler, CoreCtx};
use crate::extras::ExtrasHandler;
use crate::media::MediaHandler;
use crate::ports::CoreConfig;
use crate::rooms::RoomsHandler;
use crate::search::SearchHandler;
use crate::session::SessionHandler;
use crate::settings::SettingsHandler;
use crate::timeline::TimelineHandler;

/// Entry point of the core.
pub struct Core;

impl Core {
    /// Starts the core. Must be called inside a tokio runtime.
    pub fn start(config: CoreConfig) -> CoreHandle {
        let (handle, endpoint) = CoreHandle::channel();
        let ctx = CoreCtx::new(config, endpoint.events.clone());
        let handlers = Handlers::default();
        handlers.start(&ctx);
        tokio::spawn(run(endpoint, ctx, handlers));
        handle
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
    }
}

/// Routes commands and list subscriptions until the UI drops its handle, then aborts
/// every running list producer.
async fn run(mut endpoint: CoreEndpoint, ctx: CoreCtx, handlers: Handlers) {
    loop {
        tokio::select! {
            cmd = endpoint.commands.recv() => match cmd {
                Some(cmd) => dispatch(cmd, &handlers, &ctx),
                None => break,
            },
            sub = endpoint.lists.recv() => match sub {
                Some(sub) => route_list(sub, &handlers, &ctx),
                None => break,
            },
        }
    }
    ctx.lists().cancel_all();
    // Background tasks hold `CoreCtx` clones, so dropping the context alone would never
    // abort them: stop them here, when the last `CoreHandle` is gone.
    ctx.abort_all_tasks();
    tracing::debug!("core dispatch loop stopped");
}

fn dispatch(cmd: Command, handlers: &Handlers, ctx: &CoreCtx) {
    match cmd {
        Command::Session(cmd) => spawn_command(&handlers.session, ctx, cmd),
        Command::Rooms(cmd) => spawn_command(&handlers.rooms, ctx, cmd),
        Command::Timeline(cmd) => spawn_command(&handlers.timeline, ctx, cmd),
        Command::Media(cmd) => spawn_command(&handlers.media, ctx, cmd),
        Command::Crypto(cmd) => spawn_command(&handlers.crypto, ctx, cmd),
        Command::Search(cmd) => spawn_command(&handlers.search, ctx, cmd),
        Command::Settings(cmd) => spawn_command(&handlers.settings, ctx, cmd),
        Command::Calls(cmd) => spawn_command(&handlers.calls, ctx, cmd),
        Command::Extras(cmd) => spawn_command(&handlers.extras, ctx, cmd),
    }
}

fn spawn_command<H: AreaHandler>(handler: &Arc<H>, ctx: &CoreCtx, cmd: H::Cmd) {
    let handler = Arc::clone(handler);
    let ctx = ctx.clone();
    tokio::spawn(async move { handler.handle(cmd, &ctx).await });
}

/// The area that serves a list. Exhaustive on `ListKey` on purpose: a new key forces a
/// routing decision here.
fn list_area(key: &ListKey) -> Area {
    match key {
        ListKey::RoomList | ListKey::Members(_) | ListKey::Spaces | ListKey::SpaceChildren(_) => {
            Area::Rooms
        }
        ListKey::Timeline(_) | ListKey::Thread { .. } => Area::Timeline,
    }
}

fn route_list(sub: ListSubscription, handlers: &Handlers, ctx: &CoreCtx) {
    match list_area(&sub.key) {
        Area::Rooms => spawn_list(&handlers.rooms, ctx, sub),
        Area::Timeline => spawn_list(&handlers.timeline, ctx, sub),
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
        let loop_task = tokio::spawn(run(endpoint, ctx, Handlers::default()));
        drop(handle);
        loop_task.await.unwrap();
        assert!(task.await.unwrap_err().is_cancelled());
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
}
