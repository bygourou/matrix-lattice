//! The iced application: holds every screen, routes messages, and bridges the core's
//! events into the UI as subscriptions.

use std::hash::{Hash, Hasher};

use futures_util::stream::{self, Stream};
use iced::{Element, Subscription, Task};
use lattice_core::api::{Command, CoreHandle, Event};
use tokio::sync::broadcast::error::RecvError;

use crate::extensions::Extensions;
use crate::screens;

/// The screens of the app. Each variant has a module of the same name under `screens`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    /// Server information (`screens::server_info`).
    ServerInfo,
    /// Login, registration, SSO (`screens::auth`). Where the app starts.
    #[default]
    Auth,
    /// Window shell and navigation (`screens::shell`).
    Shell,
    /// Room list (`screens::room_list`).
    RoomList,
    /// Room timeline (`screens::room`).
    Room,
    /// Message composer (`screens::composer`).
    Composer,
    /// Device and identity verification (`screens::verification`).
    Verification,
    /// Right-hand panel (`screens::right_panel`).
    RightPanel,
    /// Threads (`screens::thread`).
    Thread,
    /// Spaces (`screens::spaces`).
    Spaces,
    /// Dialogs (`screens::dialogs`).
    Dialogs,
    /// Room settings (`screens::room_settings`).
    RoomSettings,
    /// User settings (`screens::user_settings`).
    UserSettings,
    /// Notifications (`screens::notifications`).
    Notifications,
    /// Message search (`screens::search`).
    Search,
    /// Miscellaneous screens (`screens::misc`).
    Misc,
    /// Calls (`screens::call`).
    Call,
    /// Native mods (`screens::extras`).
    Extras,
}

/// A message for the app: a core event, the core stopping, or a message for one screen.
#[derive(Debug, Clone)]
pub enum Message {
    /// An event from the core.
    Core(Event),
    /// The core has stopped; nothing sent to it is handled any more.
    CoreStopped,
    /// A message for the server info screen.
    ServerInfo(screens::server_info::Message),
    /// A message for the auth screen.
    Auth(screens::auth::Message),
    /// A message for the shell screen.
    Shell(screens::shell::Message),
    /// A message for the room list screen.
    RoomList(screens::room_list::Message),
    /// A message for the room screen.
    Room(screens::room::Message),
    /// A message for the composer screen.
    Composer(screens::composer::Message),
    /// A message for the verification screen.
    Verification(screens::verification::Message),
    /// A message for the right panel screen.
    RightPanel(screens::right_panel::Message),
    /// A message for the thread screen.
    Thread(screens::thread::Message),
    /// A message for the spaces screen.
    Spaces(screens::spaces::Message),
    /// A message for the dialogs screen.
    Dialogs(screens::dialogs::Message),
    /// A message for the room settings screen.
    RoomSettings(screens::room_settings::Message),
    /// A message for the user settings screen.
    UserSettings(screens::user_settings::Message),
    /// A message for the notifications screen.
    Notifications(screens::notifications::Message),
    /// A message for the search screen.
    Search(screens::search::Message),
    /// A message for the misc screen.
    Misc(screens::misc::Message),
    /// A message for the call screen.
    Call(screens::call::Message),
    /// A message for the extras screen.
    Extras(screens::extras::Message),
}

/// The whole application state.
pub struct App {
    core: Option<CoreHandle>,
    core_stopped: bool,
    /// The screen currently shown.
    pub screen: Screen,
    /// Extension registries (menus, tabs, slots) filled by the workstreams.
    pub extensions: Extensions,
    /// State of the server info screen.
    pub server_info: screens::server_info::State,
    /// State of the auth screen.
    pub auth: screens::auth::State,
    /// State of the shell screen.
    pub shell: screens::shell::State,
    /// State of the room list screen.
    pub room_list: screens::room_list::State,
    /// State of the room screen.
    pub room: screens::room::State,
    /// State of the composer screen.
    pub composer: screens::composer::State,
    /// State of the verification screen.
    pub verification: screens::verification::State,
    /// State of the right panel screen.
    pub right_panel: screens::right_panel::State,
    /// State of the thread screen.
    pub thread: screens::thread::State,
    /// State of the spaces screen.
    pub spaces: screens::spaces::State,
    /// State of the dialogs screen.
    pub dialogs: screens::dialogs::State,
    /// State of the room settings screen.
    pub room_settings: screens::room_settings::State,
    /// State of the user settings screen.
    pub user_settings: screens::user_settings::State,
    /// State of the notifications screen.
    pub notifications: screens::notifications::State,
    /// State of the search screen.
    pub search: screens::search::State,
    /// State of the misc screen.
    pub misc: screens::misc::State,
    /// State of the call screen.
    pub call: screens::call::State,
    /// State of the extras screen.
    pub extras: screens::extras::State,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("screen", &self.screen)
            .field("core_stopped", &self.core_stopped)
            .finish_non_exhaustive()
    }
}

impl App {
    /// A new app on the auth screen, connected to `core` when there is one.
    pub fn new(core: Option<CoreHandle>) -> Self {
        Self {
            core,
            core_stopped: false,
            screen: Screen::default(),
            extensions: Extensions::new(),
            server_info: Default::default(),
            auth: Default::default(),
            shell: Default::default(),
            room_list: Default::default(),
            room: Default::default(),
            composer: Default::default(),
            verification: Default::default(),
            right_panel: Default::default(),
            thread: Default::default(),
            spaces: Default::default(),
            dialogs: Default::default(),
            room_settings: Default::default(),
            user_settings: Default::default(),
            notifications: Default::default(),
            search: Default::default(),
            misc: Default::default(),
            call: Default::default(),
            extras: Default::default(),
        }
    }

    /// Sends a command to the core. Does nothing (with a warning) when there is no core
    /// or the core has stopped.
    pub fn send(&self, cmd: Command) {
        match &self.core {
            Some(core) => {
                if let Err(err) = core.send(cmd) {
                    tracing::warn!(%err, "command dropped");
                }
            }
            None => tracing::warn!("command dropped: no core connected"),
        }
    }

    /// Handles a message and returns the follow-up work.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Core(event) => {
                tracing::trace!(?event, "core event");
                Task::none()
            }
            Message::CoreStopped => {
                self.core_stopped = true;
                tracing::error!("the core has stopped");
                Task::none()
            }
            Message::ServerInfo(m) => self.server_info.update(m).map(Message::ServerInfo),
            Message::Auth(m) => self.auth.update(m).map(Message::Auth),
            Message::Shell(m) => self.shell.update(m).map(Message::Shell),
            Message::RoomList(m) => self.room_list.update(m).map(Message::RoomList),
            Message::Room(m) => self.room.update(m).map(Message::Room),
            Message::Composer(m) => self.composer.update(m).map(Message::Composer),
            Message::Verification(m) => self.verification.update(m).map(Message::Verification),
            Message::RightPanel(m) => self.right_panel.update(m).map(Message::RightPanel),
            Message::Thread(m) => self.thread.update(m).map(Message::Thread),
            Message::Spaces(m) => self.spaces.update(m).map(Message::Spaces),
            Message::Dialogs(m) => self.dialogs.update(m).map(Message::Dialogs),
            Message::RoomSettings(m) => self.room_settings.update(m).map(Message::RoomSettings),
            Message::UserSettings(m) => self.user_settings.update(m).map(Message::UserSettings),
            Message::Notifications(m) => self.notifications.update(m).map(Message::Notifications),
            Message::Search(m) => self.search.update(m).map(Message::Search),
            Message::Misc(m) => self.misc.update(m).map(Message::Misc),
            Message::Call(m) => self.call.update(m).map(Message::Call),
            Message::Extras(m) => self.extras.update(m).map(Message::Extras),
        }
    }

    /// Renders the current screen.
    pub fn view(&self) -> Element<'_, Message> {
        match self.screen {
            Screen::ServerInfo => self.server_info.view().map(Message::ServerInfo),
            Screen::Auth => self.auth.view().map(Message::Auth),
            Screen::Shell => self.shell.view().map(Message::Shell),
            Screen::RoomList => self.room_list.view().map(Message::RoomList),
            Screen::Room => self.room.view().map(Message::Room),
            Screen::Composer => self.composer.view().map(Message::Composer),
            Screen::Verification => self.verification.view().map(Message::Verification),
            Screen::RightPanel => self.right_panel.view().map(Message::RightPanel),
            Screen::Thread => self.thread.view().map(Message::Thread),
            Screen::Spaces => self.spaces.view().map(Message::Spaces),
            Screen::Dialogs => self.dialogs.view().map(Message::Dialogs),
            Screen::RoomSettings => self.room_settings.view().map(Message::RoomSettings),
            Screen::UserSettings => self.user_settings.view().map(Message::UserSettings),
            Screen::Notifications => self.notifications.view().map(Message::Notifications),
            Screen::Search => self.search.view().map(Message::Search),
            Screen::Misc => self.misc.view().map(Message::Misc),
            Screen::Call => self.call.view().map(Message::Call),
            Screen::Extras => self.extras.view().map(Message::Extras),
        }
    }

    /// Core events and core shutdown, as subscriptions. None without a core.
    pub fn subscription(&self) -> Subscription<Message> {
        match &self.core {
            None => Subscription::none(),
            Some(core) => {
                let source = CoreSource(core.clone());
                Subscription::batch([
                    Subscription::run_with(source.clone(), core_events_sub),
                    Subscription::run_with(source, core_stopped_sub),
                ])
            }
        }
    }

    /// The window title.
    pub fn title(&self) -> String {
        brand::APP_NAME.to_owned()
    }
}

/// The core handle as a subscription input. Its identity is a constant: one core per app.
#[derive(Clone)]
struct CoreSource(CoreHandle);

impl Hash for CoreSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-core".hash(state);
    }
}

/// Builder for the event subscription (`run_with` needs a fn taking the data).
fn core_events_sub(source: &CoreSource) -> impl Stream<Item = Message> + use<> {
    core_events(source.0.clone())
}

/// Builder for the stop subscription (`run_with` needs a fn taking the data).
fn core_stopped_sub(source: &CoreSource) -> impl Stream<Item = Message> + use<> {
    core_stopped(source.0.clone())
}

/// Core events as messages. Subscribes at call time, so events sent afterwards are not
/// missed. Skips lagged events with a warning.
fn core_events(core: CoreHandle) -> impl Stream<Item = Message> {
    let events = core.subscribe();
    stream::unfold(events, |mut events| async move {
        loop {
            match events.recv().await {
                Ok(event) => return Some((Message::Core(event), events)),
                Err(RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "core events lagged, some were dropped");
                }
                // Effectively unreachable while a handle exists: the handle owns a
                // broadcast Sender, so the channel never closes. Kept for exhaustiveness.
                Err(RecvError::Closed) => return None,
            }
        }
    })
}

/// Yields one `CoreStopped` once the core has stopped, then ends.
fn core_stopped(core: CoreHandle) -> impl Stream<Item = Message> {
    stream::once(async move {
        core.closed().await;
        Message::CoreStopped
    })
}

/// Runs the app on `core` until the window closes.
pub fn run(core: CoreHandle) -> iced::Result {
    iced::application(move || App::new(Some(core.clone())), App::update, App::view)
        .title(App::title)
        .subscription(App::subscription)
        .run()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures_util::StreamExt;
    use lattice_core::api::{EVENT_CAPACITY, Event, RequestId, SessionCmd, SessionEvt};

    use super::*;

    const WAIT: Duration = Duration::from_secs(1);

    #[test]
    fn new_app_starts_on_auth() {
        let app = App::new(None);
        assert_eq!(app.screen, Screen::Auth);
    }

    #[test]
    fn send_without_core_does_not_panic() {
        let app = App::new(None);
        app.send(Command::Session(SessionCmd::Ping {
            request: RequestId::next(),
        }));
    }

    #[test]
    fn core_stopped_sets_flag() {
        let mut app = App::new(None);
        let _ = app.update(Message::CoreStopped);
        assert!(app.core_stopped);
    }

    #[tokio::test]
    async fn lagged_events_do_not_end_the_stream() {
        let (handle, endpoint) = CoreHandle::channel();
        let mut stream = Box::pin(core_events(handle));
        // Overflow the broadcast before the stream is polled: its first recv lags.
        let request = RequestId::next();
        for _ in 0..EVENT_CAPACITY + 10 {
            let _ = endpoint
                .events
                .send(Event::Session(SessionEvt::Pong { request }));
        }

        let next = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(matches!(next, Some(Message::Core(_))), "got {next:?}");
    }

    #[tokio::test]
    async fn core_stopped_fires_once_when_endpoint_dropped() {
        let (handle, endpoint) = CoreHandle::channel();
        let mut stream = Box::pin(core_stopped(handle));
        drop(endpoint);

        let first = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(matches!(first, Some(Message::CoreStopped)), "got {first:?}");
        let second = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(second.is_none(), "stream must end after one message");
    }
}
