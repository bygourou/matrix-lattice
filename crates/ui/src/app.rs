//! The iced application: holds every screen, routes messages, and bridges the core's
//! events into the UI as subscriptions.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use futures_util::stream::{self, Stream, StreamExt};
use iced::{Element, Subscription, Task};
use lattice_core::api::rooms::RoomSummary;
use lattice_core::api::{Command, CoreHandle, Event, ListDiff, ListKey, RoomsCmd};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::extensions::{ExtCtx, Extensions, SpaceBarTarget};
use crate::screens;
use crate::screens::auth::Outcome as AuthOutcome;
use crate::t;
use crate::widgets::modal::{self, Dialog};

/// A core event receiver subscribed when the app is built, before its first command, so that
/// the events answering the first commands are not lost. Taken once by the event stream.
type EarlyEvents = Arc<Mutex<Option<broadcast::Receiver<Event>>>>;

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

/// Dialogs opened over the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    /// User settings.
    UserSettings,
    /// Device verification.
    Verification,
}

/// A message for the app: a core event, the core stopping, or a message for one screen.
#[derive(Debug, Clone)]
pub enum Message {
    /// An event from the core.
    Core(Event),
    /// The core has stopped; nothing sent to it is handled any more.
    CoreStopped,
    /// A diff of the room list stream.
    RoomListDiff(ListDiff<RoomSummary>),
    /// The open overlay is closed (scrim, close button).
    CloseOverlay,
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
    early_events: EarlyEvents,
    core_stopped: bool,
    /// The screen currently shown.
    pub screen: Screen,
    /// The dialog open over the shell, if any.
    pub overlay: Option<Overlay>,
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
        let early_events = Arc::new(Mutex::new(core.as_ref().map(CoreHandle::subscribe)));
        let mut app = Self {
            core,
            early_events,
            core_stopped: false,
            screen: Screen::default(),
            overlay: None,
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
        };
        if app.core.is_some() {
            app.auth.init();
            app.flush();
        }
        app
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
        let task = self.route(message);
        let outcome = self.auth_outcome();
        self.flush();
        Task::batch([task, outcome])
    }

    /// Switches screen when the auth flow has ended: into the shell when signed in, back to
    /// the auth screen when the session is gone.
    fn auth_outcome(&mut self) -> Task<Message> {
        match self.auth.take_outcome() {
            Some(AuthOutcome::SignedIn(_)) => self.enter_shell(),
            Some(AuthOutcome::ShowAuth) => {
                self.screen = Screen::Auth;
                self.overlay = None;
                self.shell.reset_session();
                Task::none()
            }
            None => Task::none(),
        }
    }

    /// Enters the shell: starts the sync and asks the shell and the room list for what they
    /// need to show. Does nothing when the shell is already shown.
    pub fn enter_shell(&mut self) -> Task<Message> {
        if self.screen == Screen::Shell {
            return Task::none();
        }
        self.screen = Screen::Shell;
        self.send(Command::Rooms(RoomsCmd::StartSync));
        self.shell.init();
        self.room_list.init();
        self.flush();
        Task::none()
    }

    /// Passes a message to the screen it is for.
    fn route(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Core(event) => {
                tracing::trace!(?event, "core event");
                self.server_info.on_event(&event);
                self.auth.on_event(&event);
                self.shell.on_event(&event);
                self.room_list.on_event(&event);
                Task::none()
            }
            Message::CoreStopped => {
                self.core_stopped = true;
                tracing::error!("the core has stopped");
                Task::none()
            }
            Message::RoomListDiff(diff) => self.room_list.on_diff(diff).map(Message::RoomList),
            Message::CloseOverlay => {
                self.overlay = None;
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

    /// Sends the commands the screens queued and opens the dialogs they asked for.
    fn flush(&mut self) {
        for cmd in self.server_info.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.auth.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.shell.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.room_list.take_outbox() {
            self.send(cmd);
        }
        for intent in self.shell.take_intents() {
            self.open_intent(intent);
        }
    }

    /// Opens what the shell asked for. The recovery intents open the verification dialog
    /// until the recovery screens exist.
    fn open_intent(&mut self, intent: screens::shell::Intent) {
        use screens::shell::Intent;
        match intent {
            Intent::OpenUserSettings => self.overlay = Some(Overlay::UserSettings),
            Intent::OpenVerification | Intent::OpenRecoverySetup | Intent::OpenRecoveryEnter => {
                self.overlay = Some(Overlay::Verification);
            }
        }
    }

    /// The shell with its panes, and the open dialog over it.
    fn shell_view(&self) -> Element<'_, Message> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let panes = screens::shell::Panes {
            space_bar_slots: self.extensions.space_bar.views(&ctx, &SpaceBarTarget),
            room_list: self.room_list.view().map(Message::RoomList),
            room: self.room.view(&self.extensions, &ctx),
            right_panel: self
                .shell
                .right_panel_open()
                .then(|| self.right_panel.view().map(Message::RightPanel)),
        };
        let base = self.shell.view(panes);
        match self.overlay {
            None => base,
            Some(overlay) => {
                let title = match overlay {
                    Overlay::UserSettings => t!("shell-settings"),
                    Overlay::Verification => t!("shell-verify-device"),
                };
                let body: Element<'_, Message> = match overlay {
                    Overlay::UserSettings => self.user_settings.view().map(Message::UserSettings),
                    Overlay::Verification => self.verification.view().map(Message::Verification),
                };
                modal::modal(
                    base,
                    Dialog::new(title, body).close_button(true),
                    Some(Message::CloseOverlay),
                )
            }
        }
    }

    /// Renders the current screen.
    pub fn view(&self) -> Element<'_, Message> {
        match self.screen {
            Screen::ServerInfo => self.server_info.view().map(Message::ServerInfo),
            Screen::Auth => self.auth.view().map(Message::Auth),
            Screen::Shell => self.shell_view(),
            Screen::RoomList => self.room_list.view().map(Message::RoomList),
            Screen::Room => self.room.view(
                &self.extensions,
                &ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                },
            ),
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
        let Some(core) = &self.core else {
            return Subscription::none();
        };
        let source = CoreSource(core.clone(), self.early_events.clone());
        let mut subs = vec![
            Subscription::run_with(source.clone(), core_events_sub),
            Subscription::run_with(source, core_stopped_sub),
            Subscription::run_with(RoomListSource(core.clone()), room_list_sub),
        ];
        if self.screen == Screen::Shell {
            subs.push(self.shell.subscription().map(Message::Shell));
            subs.push(self.room_list.subscription().map(Message::RoomList));
        }
        Subscription::batch(subs)
    }

    /// The window title.
    pub fn title(&self) -> String {
        brand::APP_NAME.to_owned()
    }
}

/// The core handle, and the receiver subscribed at startup, as subscription inputs. Their
/// identity is a constant: one core per app.
#[derive(Clone)]
struct CoreSource(CoreHandle, EarlyEvents);

impl Hash for CoreSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-core".hash(state);
    }
}

/// The core handle as the input of the room list subscription. Its identity is a constant.
#[derive(Clone)]
struct RoomListSource(CoreHandle);

impl Hash for RoomListSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-room-list".hash(state);
    }
}

/// Builder for the room list subscription (`run_with` needs a fn taking the data).
fn room_list_sub(source: &RoomListSource) -> impl Stream<Item = Message> + use<> {
    source
        .0
        .subscribe_list::<RoomSummary>(ListKey::RoomList)
        .map(Message::RoomListDiff)
}

/// Builder for the event subscription (`run_with` needs a fn taking the data).
fn core_events_sub(source: &CoreSource) -> impl Stream<Item = Message> + use<> {
    core_events(source.0.clone(), source.1.clone())
}

/// Builder for the stop subscription (`run_with` needs a fn taking the data).
fn core_stopped_sub(source: &CoreSource) -> impl Stream<Item = Message> + use<> {
    core_stopped(source.0.clone())
}

/// Core events as messages. Starts from the receiver subscribed at startup (see `EarlyEvents`),
/// or subscribes now if it was already taken or its lock is poisoned. Skips lagged events
/// with a warning.
fn core_events(core: CoreHandle, early: EarlyEvents) -> impl Stream<Item = Message> {
    let taken = match early.lock() {
        Ok(mut slot) => slot.take(),
        Err(_) => None,
    };
    let events = taken.unwrap_or_else(|| core.subscribe());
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
    use lattice_core::api::crypto::{
        BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
    };
    use lattice_core::api::session::Account;
    use lattice_core::api::settings::SettingsCmd;
    use lattice_core::api::{
        CryptoCmd, CryptoEvt, DeviceId, EVENT_CAPACITY, Event, RequestId, SessionCmd, SessionEvt,
        UserId,
    };
    use screens::shell::{Banner, Message as ShellMessage};

    use super::*;

    const WAIT: Duration = Duration::from_secs(1);

    fn crypto(device: DeviceVerification, recovery: RecoveryStatus) -> CryptoStatus {
        CryptoStatus {
            cross_signing: CrossSigningStatus::SetUp,
            device,
            backup: BackupStatus::Enabled,
            recovery,
        }
    }

    /// Feeds a crypto status to the app as the core would.
    fn feed_crypto(app: &mut App, status: CryptoStatus) {
        let _ = app.update(Message::Core(Event::Crypto(CryptoEvt::Status(status))));
    }

    /// The commands the app sent to the core so far.
    fn sent(endpoint: &mut lattice_core::api::CoreEndpoint) -> Vec<Command> {
        std::iter::from_fn(|| endpoint.commands.try_recv().ok()).collect()
    }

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
        let mut stream = Box::pin(core_events(handle, EarlyEvents::default()));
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

    #[test]
    fn enter_shell_starts_sync_and_asks_for_settings_and_crypto() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = app.enter_shell();

        assert_eq!(app.screen, Screen::Shell);
        let commands = sent(&mut endpoint);
        assert!(
            commands
                .iter()
                .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::StartSync)))
        );
        assert!(
            commands
                .iter()
                .any(|cmd| matches!(cmd, Command::Crypto(CryptoCmd::WatchStatus)))
        );
        let gets = commands
            .iter()
            .filter(|cmd| matches!(cmd, Command::Settings(SettingsCmd::Get { .. })))
            .count();
        assert_eq!(gets, 3, "one get per saved shell layout setting");
    }

    #[test]
    fn core_crypto_status_reaches_the_shell_banners() {
        let mut app = App::new(None);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Unverified, RecoveryStatus::Disabled),
        );

        assert_eq!(app.shell.banners(), vec![Banner::VerifySession]);
    }

    #[test]
    fn enter_shell_twice_sends_start_sync_once() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = app.enter_shell();
        let _ = sent(&mut endpoint);
        let _ = app.enter_shell();

        let commands = sent(&mut endpoint);
        assert!(
            !commands
                .iter()
                .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::StartSync)))
        );
    }

    #[test]
    fn settings_intent_opens_user_settings() {
        let mut app = App::new(None);
        let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
    }

    #[test]
    fn verify_banner_opens_verification() {
        let mut app = App::new(None);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Unverified, RecoveryStatus::Enabled),
        );
        let _ = app.update(Message::Shell(ShellMessage::BannerAction(
            Banner::VerifySession,
        )));
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    #[test]
    fn close_overlay_clears_the_overlay() {
        let mut app = App::new(None);
        let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn recovery_banners_open_verification() {
        let mut app = App::new(None);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Verified, RecoveryStatus::Disabled),
        );
        let _ = app.update(Message::Shell(ShellMessage::BannerAction(
            Banner::SetUpRecovery,
        )));
        assert_eq!(app.overlay, Some(Overlay::Verification));

        let _ = app.update(Message::CloseOverlay);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Verified, RecoveryStatus::Incomplete),
        );
        let _ = app.update(Message::Shell(ShellMessage::BannerAction(
            Banner::EnterRecoveryKey,
        )));
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    fn account() -> Account {
        Account {
            user_id: UserId::from("@alice:example.org"),
            device_id: DeviceId::from("LATTICE"),
            homeserver_url: "https://matrix.example.org".to_owned(),
        }
    }

    /// The request the app sent to restore the session at startup.
    fn restore_request(endpoint: &mut lattice_core::api::CoreEndpoint) -> RequestId {
        sent(endpoint)
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Session(SessionCmd::RestoreSession { request }) => Some(request),
                _ => None,
            })
            .expect("startup asks the core to restore the session")
    }

    #[test]
    fn core_event_logged_in_enters_shell() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);

        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Shell);
    }

    #[test]
    fn soft_logout_event_shows_auth() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Shell);

        let _ = app.update(Message::Core(Event::Session(SessionEvt::SoftLogout {
            request: None,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Auth);
        assert_eq!(app.overlay, None);
    }

    #[tokio::test]
    async fn early_events_are_not_lost() {
        let (handle, endpoint) = CoreHandle::channel();
        let app = App::new(Some(handle.clone()));
        // Sent after the app subscribed, before any stream exists.
        let request = RequestId::next();
        let _ = endpoint
            .events
            .send(Event::Session(SessionEvt::Pong { request }));

        let mut stream = Box::pin(core_events(handle, app.early_events.clone()));
        let next = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(matches!(next, Some(Message::Core(_))), "got {next:?}");
    }
}
