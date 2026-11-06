//! The iced application: holds every screen, routes messages, and bridges the core's
//! events into the UI as subscriptions.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use futures_util::stream::{self, Stream, StreamExt};
use iced::keyboard::{self, Key};
use iced::{Element, Subscription, Task};
use lattice_core::api::rooms::RoomSummary;
use lattice_core::api::timeline::TimelineItem;
use lattice_core::api::{Command, CoreHandle, Event, ListDiff, ListKey, RoomId, RoomsCmd};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::extensions::{ExtCtx, Extensions, SpaceBarTarget};
use crate::screens;
use crate::screens::auth::Outcome as AuthOutcome;
use crate::screens::dialogs::quick_switcher::Outcome as SwitcherOutcome;
use crate::t;
use crate::widgets::modal::{self, Dialog};
use crate::widgets::toast::{Kind, Toast};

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
    /// The Ctrl+K quick switcher (`screens::dialogs::quick_switcher`).
    QuickSwitcher,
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
    /// A diff of a room's timeline stream, with the room it belongs to. The app drops it unless
    /// that room is the open, joined one.
    TimelineDiff(RoomId, ListDiff<TimelineItem>),
    /// The quick switcher shortcut (Ctrl+K, Cmd+K on macOS) was pressed.
    OpenQuickSwitcher,
    /// An action of the toast with this id: the toast is dismissed, then the message routed.
    ToastAction(u64, Box<Message>),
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
    /// The id of the next toast this app raises (toasts need unique ids).
    next_toast_id: u64,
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
            next_toast_id: 0,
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
            // No intent can be queued before the first message, so the startup flush starts no task.
            let _ = app.flush();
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
        let flushed = self.flush();
        Task::batch([task, outcome, flushed])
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
                self.room.close();
                self.dialogs.quick_switcher.close();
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
        self.flush()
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
                let room = self.room.on_event(&event).map(Message::Room);
                self.dialogs.quick_switcher.on_event(&event);
                self.verification.on_event(&event);
                room
            }
            Message::ToastAction(id, message) => {
                let dismissed = self
                    .shell
                    .update(screens::shell::Message::DismissToast(id))
                    .map(Message::Shell);
                Task::batch([dismissed, self.route(*message)])
            }
            Message::CoreStopped => {
                self.core_stopped = true;
                tracing::error!("the core has stopped");
                Task::none()
            }
            Message::RoomListDiff(diff) => {
                let task = self.room_list.on_diff(diff).map(Message::RoomList);
                self.refresh_open_room();
                task
            }
            // A diff of a room that is no longer the open one can still arrive after a switch.
            Message::TimelineDiff(room, diff) => {
                if self.room.timeline_room() == Some(&room) {
                    self.room.on_diff(diff).map(Message::Room)
                } else {
                    Task::none()
                }
            }
            // Ignored while another dialog is open, so it is never replaced.
            Message::OpenQuickSwitcher if self.overlay.is_none() => {
                self.dialogs.quick_switcher.open(self.room_list.rooms());
                self.overlay = Some(Overlay::QuickSwitcher);
                screens::dialogs::quick_switcher::State::focus_task()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::QuickSwitcher(m)))
            }
            Message::OpenQuickSwitcher => Task::none(),
            Message::CloseOverlay => {
                match self.overlay {
                    Some(Overlay::QuickSwitcher) => {
                        self.dialogs.quick_switcher.close();
                        self.overlay = None;
                    }
                    // The dialog decides: it cancels the flow, and its close intent (flushed
                    // after this message) hides it. While a recovery key is shown, it stays.
                    Some(Overlay::Verification) => self.verification.dismiss(),
                    _ => self.overlay = None,
                }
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

    /// Sends the commands the screens queued and opens the dialogs they asked for. Runs after
    /// each update. The intents come first, since they may queue commands; the outboxes are
    /// drained last. Returns the tasks the intents started.
    fn flush(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        self.open_selected_room();
        for intent in self.room.take_intents() {
            tasks.push(self.room_intent(intent));
        }
        for intent in self.room_list.take_intents() {
            tracing::debug!(?intent, "room list intent: its dialogs are 6.10a");
        }
        for intent in self.shell.take_intents() {
            self.open_intent(intent);
        }
        for intent in self.composer.take_intents() {
            tasks.push(self.composer_intent(intent));
        }
        for intent in self.verification.take_intents() {
            self.verification_intent(intent);
        }
        if let Some(outcome) = self.dialogs.quick_switcher.take_outcome() {
            tasks.push(self.quick_switcher_outcome(outcome));
        }
        self.open_selected_room();
        let open = self.room.timeline_room().cloned();
        if self.composer.room() != open.as_ref() {
            self.composer.set_room(open);
        }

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
        for cmd in self.room.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.dialogs.quick_switcher.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.composer.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.verification.take_outbox() {
            self.send(cmd);
        }
        Task::batch(tasks)
    }

    /// Opens the room selected in the room list, unless it is open already. Only on the shell:
    /// after a logout the selection is left alone, and the next `enter_shell` clears it.
    fn open_selected_room(&mut self) {
        if self.screen != Screen::Shell {
            return;
        }
        let Some(selected) = self.room_list.selected() else {
            return;
        };
        if self.room.current() == Some(selected) {
            return;
        }
        let Some(summary) = self
            .room_list
            .rooms()
            .iter()
            .find(|room| &room.id == selected)
        else {
            return;
        };
        self.room.open(summary.clone());
    }

    /// Refreshes the open room's summary from the room list, when the list holds it.
    fn refresh_open_room(&mut self) {
        let Some(open) = self.room.current().cloned() else {
            return;
        };
        let Some(summary) = self.room_list.rooms().iter().find(|room| room.id == open) else {
            return;
        };
        self.room.set_summary(summary.clone());
    }

    /// Handles what the room view asks for. Its composer and upload intents are 6.5.
    fn room_intent(&mut self, intent: screens::room::Intent) -> Task<Message> {
        use screens::room::Intent;
        match intent {
            Intent::ToggleRightPanel => self
                .shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::Shell),
            Intent::UploadFiles(paths) => {
                tracing::debug!(
                    count = paths.len(),
                    "upload requested: the upload dialog is 6.5b"
                );
                Task::none()
            }
            Intent::Reply(key) => match self.room.event(&key) {
                Some(event) => self.composer.reply_to(event).map(Message::Composer),
                None => Task::none(),
            },
            Intent::Edit(key) => match self.room.event(&key) {
                Some(event) => self.composer.edit(event).map(Message::Composer),
                None => Task::none(),
            },
        }
    }

    /// Handles what the composer asks for. Clipboard files and uploads are 6.5b.
    fn composer_intent(&mut self, intent: screens::composer::Intent) -> Task<Message> {
        use screens::composer::Intent;
        match intent {
            Intent::EditLast => match self.room.last_editable() {
                Some(event) => self.composer.edit(event).map(Message::Composer),
                None => Task::none(),
            },
            Intent::ReadClipboard => {
                tracing::debug!("clipboard files requested: no clipboard file access in ui yet");
                Task::none()
            }
            // The user is told the files were not sent rather than losing them silently.
            Intent::Upload(attachments) => {
                tracing::debug!(
                    count = attachments.len(),
                    "upload requested: the upload flow is 6.5b"
                );
                self.error_toast(t!("w6-app-upload-unavailable"));
                Task::none()
            }
            Intent::Notify(text) => {
                self.error_toast(text);
                Task::none()
            }
        }
    }

    /// Shows an error toast.
    fn error_toast(&mut self, text: String) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.shell.push_toast(Toast::new(id, Kind::Error, text));
    }

    /// Opens what the shell asked for: the user settings, or a verification flow.
    fn open_intent(&mut self, intent: screens::shell::Intent) {
        use screens::shell::Intent;
        use screens::verification::Entry;
        match intent {
            Intent::OpenUserSettings => self.overlay = Some(Overlay::UserSettings),
            Intent::OpenVerification => self.open_verification(Entry::VerifyDevice),
            Intent::OpenRecoverySetup => self.open_verification(Entry::SetUpRecovery),
            Intent::OpenRecoveryEnter => self.open_verification(Entry::EnterRecoveryKey),
        }
    }

    /// Starts a verification flow at `entry` and shows its dialog.
    fn open_verification(&mut self, entry: screens::verification::Entry) {
        self.verification.start(entry);
        self.overlay = Some(Overlay::Verification);
    }

    /// Handles what the verification screen asks for.
    fn verification_intent(&mut self, intent: screens::verification::Intent) {
        use screens::verification::Intent;
        match intent {
            // Ignored while another dialog is open: it is never replaced.
            Intent::Open if matches!(self.overlay, None | Some(Overlay::Verification)) => {
                self.overlay = Some(Overlay::Verification);
            }
            Intent::Open => {}
            Intent::Close => {
                if self.overlay == Some(Overlay::Verification) {
                    self.overlay = None;
                }
            }
            Intent::IncomingRequest { flow, from } => self.push_incoming_request(flow, &from),
        }
    }

    /// Shows a toast for an incoming verification request. Its action accepts that flow; the
    /// toast's close button leaves the request waiting until it is cancelled or expires.
    fn push_incoming_request(
        &mut self,
        flow: lattice_core::api::crypto::VerificationFlow,
        from: &str,
    ) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let text = t!("w6-app-verify-request", from = from);
        let answer = |message| Message::ToastAction(id, Box::new(Message::Verification(message)));
        let accept = answer(screens::verification::Message::AcceptIncoming(flow.clone()));
        let decline = answer(screens::verification::Message::DeclineIncoming(flow));
        self.shell.push_toast(
            Toast::new(id, Kind::Info, text)
                .action(t!("w6-app-verify"), accept)
                .action(t!("w6-app-decline"), decline)
                .duration(None),
        );
    }

    /// Applies the outcome of the quick switcher: opens the chosen room, then closes the
    /// dialog whatever the outcome.
    fn quick_switcher_outcome(&mut self, outcome: SwitcherOutcome) -> Task<Message> {
        let task = match outcome {
            SwitcherOutcome::OpenRoom(room) => self
                .room_list
                .update(screens::room_list::Message::Open(room))
                .map(Message::RoomList),
            SwitcherOutcome::Closed => Task::none(),
        };
        self.dialogs.quick_switcher.close();
        if self.overlay == Some(Overlay::QuickSwitcher) {
            self.overlay = None;
        }
        task
    }

    /// The shell with its panes, and the open dialog over it.
    fn shell_view(&self) -> Element<'_, Message> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let panes = screens::shell::Panes {
            space_bar_slots: self.extensions.space_bar.views(&ctx, &SpaceBarTarget),
            room_list: self.room_list.view(&self.extensions, &ctx),
            room: self.room.view(
                &self.extensions,
                &ctx,
                self.composer.view(&self.extensions, &ctx),
            ),
            right_panel: self
                .shell
                .right_panel_open()
                .then(|| self.right_panel.view().map(Message::RightPanel)),
        };
        let base = self.shell.view(panes);
        match self.overlay {
            None => base,
            Some(overlay) => {
                let (title, body): (String, Element<'_, Message>) = match overlay {
                    Overlay::UserSettings => (
                        t!("shell-settings"),
                        self.user_settings.view().map(Message::UserSettings),
                    ),
                    Overlay::Verification => {
                        let title = self.verification.title();
                        let title = if title.is_empty() {
                            t!("shell-verify-device")
                        } else {
                            title
                        };
                        (title, self.verification.view().map(Message::Verification))
                    }
                    Overlay::QuickSwitcher => (
                        t!("w6-app-quick-switcher"),
                        self.dialogs.view().map(Message::Dialogs),
                    ),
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
            Screen::RoomList => self.room_list.view(
                &self.extensions,
                &ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                },
            ),
            Screen::Room => {
                let ctx = ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                };
                self.room.view(
                    &self.extensions,
                    &ctx,
                    self.composer.view(&self.extensions, &ctx),
                )
            }
            Screen::Composer => self.composer.view(
                &self.extensions,
                &ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                },
            ),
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
            subs.push(self.room.subscription().map(Message::Room));
            subs.push(iced::event::listen_with(quick_switcher_shortcut));
            subs.push(
                self.dialogs
                    .quick_switcher
                    .subscription()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::QuickSwitcher(m))),
            );
            if let Some(room) = self.room.timeline_room() {
                let source = TimelineSource {
                    core: core.clone(),
                    room: room.clone(),
                };
                subs.push(Subscription::run_with(source, timeline_sub));
            }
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

/// The core handle and the open room as the input of the timeline subscription. Its identity
/// is the room: switching rooms switches the stream.
#[derive(Clone)]
struct TimelineSource {
    core: CoreHandle,
    room: RoomId,
}

impl Hash for TimelineSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-timeline".hash(state);
        self.room.hash(state);
    }
}

/// Builder for the timeline subscription (`run_with` needs a fn taking the data).
fn timeline_sub(source: &TimelineSource) -> impl Stream<Item = Message> + use<> {
    let room = source.room.clone();
    source
        .core
        .subscribe_list::<TimelineItem>(ListKey::Timeline(source.room.clone()))
        .map(move |diff| Message::TimelineDiff(room.clone(), diff))
}

/// The quick switcher shortcut: Ctrl+K, or Cmd+K on macOS. The status is not checked: a
/// focused field does not take this key.
fn quick_switcher_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character(key),
            modifiers,
            ..
        }) if modifiers.command() && key.eq_ignore_ascii_case("k") => {
            Some(Message::OpenQuickSwitcher)
        }
        _ => None,
    }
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
    use lattice_core::api::rooms::Membership;
    use lattice_core::api::session::Account;
    use lattice_core::api::settings::SettingsCmd;
    use lattice_core::api::timeline::TimelineCmd;
    use lattice_core::api::{
        CryptoCmd, CryptoEvt, DeviceId, EVENT_CAPACITY, Event, EventId, RequestId, SessionCmd,
        SessionEvt, UserId,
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

    fn room_summary(id: &str, membership: Membership) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: "Design review".to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            topic: None,
            is_dm: false,
            is_encrypted: true,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            membership,
        }
    }

    /// A timeline item holding one message with the event ID `id`.
    fn message_item(id: &str) -> TimelineItem {
        use lattice_core::api::timeline::{
            EventItem, EventKey, MessageContent, MessageKind, TimelineContent, TimelineItemId,
            TimelineItemKind,
        };
        TimelineItem {
            id: TimelineItemId(id.to_owned()),
            kind: TimelineItemKind::Event(Box::new(EventItem {
                key: EventKey::Remote(EventId::from(id)),
                sender: UserId::from("@alice:lattice.test"),
                sender_name: Some("Alice".to_owned()),
                sender_avatar: None,
                timestamp_ms: 0,
                is_own: false,
                content: TimelineContent::Message(MessageContent {
                    body: "Hello".to_owned(),
                    formatted_html: None,
                    kind: MessageKind::Text,
                }),
                reactions: Vec::new(),
                read_by: Vec::new(),
                send_state: None,
                edited: false,
                in_reply_to: None,
                thread_root: None,
                thread_summary: None,
                shield: None,
                can_edit: false,
                can_reply: true,
            })),
        }
    }

    fn marks_read(commands: &[Command], room: &str) -> bool {
        commands.iter().any(|command| {
            matches!(
                command,
                Command::Timeline(TimelineCmd::MarkRead { room: marked, .. })
                    if marked.as_str() == room
            )
        })
    }

    #[test]
    fn timeline_diff_of_the_open_room_reaches_the_room() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.update(Message::TimelineDiff(
            RoomId::from("!design:lattice.test"),
            ListDiff::Reset(vec![message_item("$one")]),
        ));
        assert!(marks_read(&sent(&mut endpoint), "!design:lattice.test"));
    }

    #[test]
    fn stale_timeline_diff_is_ignored_after_switching_rooms() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        app.room
            .open(room_summary("!old:lattice.test", Membership::Joined));
        app.room
            .open(room_summary("!new:lattice.test", Membership::Joined));
        let _ = app.update(Message::TimelineDiff(
            RoomId::from("!old:lattice.test"),
            ListDiff::Reset(vec![message_item("$old")]),
        ));
        assert!(
            !marks_read(&sent(&mut endpoint), "!old:lattice.test"),
            "the diff of the old room is dropped"
        );

        let _ = app.update(Message::TimelineDiff(
            RoomId::from("!new:lattice.test"),
            ListDiff::Reset(vec![message_item("$new")]),
        ));
        assert!(
            marks_read(&sent(&mut endpoint), "!new:lattice.test"),
            "the diff of the open room is applied"
        );
    }

    #[test]
    fn logout_closes_the_open_room() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.update(Message::Core(Event::Session(SessionEvt::SoftLogout {
            request: None,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Auth);
        assert!(app.room.current().is_none());
    }

    #[test]
    fn quick_switcher_choice_opens_the_room() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
            "!design:lattice.test",
            Membership::Joined,
        )]));
        let _ = app.quick_switcher_outcome(SwitcherOutcome::OpenRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.flush();
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
    }

    #[test]
    fn ctrl_k_is_ignored_while_another_overlay_is_open() {
        let mut app = App::new(None);
        app.overlay = Some(Overlay::UserSettings);
        let _ = app.update(Message::OpenQuickSwitcher);
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
        assert!(!app.dialogs.quick_switcher.is_open());
    }

    #[test]
    fn verification_open_opens_the_dialog() {
        let mut app = App::new(None);
        app.verification_intent(screens::verification::Intent::Open);
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    #[test]
    fn verification_open_does_not_replace_user_settings() {
        let mut app = App::new(None);
        app.overlay = Some(Overlay::UserSettings);
        app.verification_intent(screens::verification::Intent::Open);
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
    }

    #[test]
    fn verification_close_closes_only_its_own_dialog() {
        let mut app = App::new(None);
        app.overlay = Some(Overlay::Verification);
        app.verification_intent(screens::verification::Intent::Close);
        assert_eq!(app.overlay, None);

        app.overlay = Some(Overlay::UserSettings);
        app.verification_intent(screens::verification::Intent::Close);
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
    }

    #[test]
    fn quick_switcher_shortcut_opens_overlay() {
        let mut app = App::new(None);
        let _ = app.update(Message::OpenQuickSwitcher);
        assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));
    }

    #[test]
    fn close_overlay_closes_quick_switcher() {
        let mut app = App::new(None);
        let _ = app.update(Message::OpenQuickSwitcher);
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.quick_switcher.is_open());
    }

    #[test]
    fn verification_banner_starts_verify_device_flow() {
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
    fn room_toggle_intent_toggles_right_panel() {
        let mut app = App::new(None);
        assert!(!app.shell.right_panel_open());
        let _ = app.room_intent(screens::room::Intent::ToggleRightPanel);
        assert!(app.shell.right_panel_open());
        let _ = app.room_intent(screens::room::Intent::ToggleRightPanel);
        assert!(!app.shell.right_panel_open());
    }

    #[test]
    fn incoming_request_intent_does_not_open_the_dialog() {
        let mut app = App::new(None);
        app.verification_intent(screens::verification::Intent::IncomingRequest {
            flow: incoming_flow(),
            from: "@bob:example.org".to_owned(),
        });
        assert_eq!(app.overlay, None);
    }

    /// The flow of the incoming request the tests raise.
    fn incoming_flow() -> lattice_core::api::crypto::VerificationFlow {
        lattice_core::api::crypto::VerificationFlow {
            user: lattice_core::api::UserId::from("@bob:example.org"),
            flow_id: "$incoming".to_owned(),
        }
    }

    #[test]
    fn accepting_an_incoming_request_opens_its_flow() {
        let mut app = App::new(None);
        let _ = app.update(Message::Core(Event::Crypto(
            CryptoEvt::VerificationRequested {
                flow: incoming_flow(),
                we_started: false,
                self_verification: false,
                other_device: None,
            },
        )));
        assert_eq!(app.overlay, None, "the request only raises a toast");
        let _ = app.update(Message::Verification(
            screens::verification::Message::AcceptIncoming(incoming_flow()),
        ));
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    #[test]
    fn close_overlay_dismisses_the_verification_dialog() {
        let mut app = App::new(None);
        app.open_verification(screens::verification::Entry::VerifyDevice);
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn close_overlay_keeps_the_verification_dialog_while_the_key_is_shown() {
        let mut app = App::new(None);
        app.open_verification(screens::verification::Entry::SetUpRecovery);
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, Some(Overlay::Verification));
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
