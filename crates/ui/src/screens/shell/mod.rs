//! Main layout: space bar, room list, room, right panel (W6, task 6.2).
//!
//! The shell lays out the panes the app passes in ([`Panes`]). It owns the splitter widths
//! (kept on this device through `SettingsCmd`), the right panel's visibility, the banners
//! that follow the sync and crypto state, and the toasts. It never talks to the core:
//! `update` and `on_event` queue [`Command`]s, the app sends what [`State::take_outbox`]
//! returns, and it opens the dialogs the shell asks for from [`State::take_intents`].

mod view;

use std::fmt;
use std::time::Instant;

use iced::{Element, Subscription, Task, mouse};
use lattice_core::api::crypto::{
    CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use lattice_core::api::rooms::{RoomsEvt, SyncStatus};
use lattice_core::api::settings::{SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::{Command, CryptoCmd, CryptoEvt, Event, MxcUri, RequestId};

use crate::app;
use crate::app::accounts::AccountSummary;
use crate::extensions::MenuItem;
use crate::screens::user_settings::Section as SettingsSection;
use crate::widgets::toast::{self, Toast, Toasts};

/// Settings key of the room list width (this device).
const ROOM_LIST_KEY: &str = "shell.room_list_width";
/// Settings key of the right panel width (this device).
const RIGHT_PANEL_KEY: &str = "shell.right_panel_width";
/// Settings key of the right panel's open state (this device, a bool).
const RIGHT_PANEL_OPEN_KEY: &str = "lattice_right_panel_open";

/// Room list width at first use, and its limits, in logical pixels.
const ROOM_LIST_DEFAULT: f32 = 320.0;
const ROOM_LIST_MIN: f32 = 220.0;
const ROOM_LIST_MAX: f32 = 480.0;
/// Right panel width at first use, and its limits, in logical pixels.
const RIGHT_PANEL_DEFAULT: f32 = 320.0;
const RIGHT_PANEL_MIN: f32 = 264.0;
const RIGHT_PANEL_MAX: f32 = 600.0;

/// Screen state.
pub struct State {
    room_list_width: f32,
    right_panel_width: f32,
    right_panel_open: bool,
    /// Whether the user menu of the space bar is open.
    user_menu_open: bool,
    /// The splitter being dragged, if any.
    drag: Option<Drag>,
    /// Whether the sync is offline.
    offline: bool,
    /// The own crypto state, once the core has sent it.
    crypto: Option<CryptoStatus>,
    toasts: Toasts<app::Message>,
    /// The crypto banners dismissed with "Later", for the rest of this run.
    dismissed: Vec<Banner>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Dialogs asked for, waiting for the app to open them.
    intents: Vec<Intent>,
}

/// A splitter drag in progress.
#[derive(Debug, Clone, Copy)]
struct Drag {
    splitter: Splitter,
    /// The cursor x of the last move, `None` until the first move of the drag.
    last_x: Option<f32>,
}

/// The vertical bars between the panes that resize them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Splitter {
    /// Between the room list and the room: resizes the room list.
    RoomList,
    /// Between the room and the right panel: resizes the right panel.
    RightPanel,
}

/// A banner of the shell: the offline bar over the panes, or a card floating over them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Banner {
    /// The sync is offline. No action.
    Offline,
    /// This device is not verified.
    VerifySession,
    /// Recovery is not set up.
    SetUpRecovery,
    /// Recovery is set up, but this device lacks the secrets.
    EnterRecoveryKey,
}

/// A dialog the shell asks the app to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// The user settings.
    OpenUserSettings,
    /// Device verification.
    OpenVerification,
    /// Setting up recovery.
    OpenRecoverySetup,
    /// Entering the recovery key.
    OpenRecoveryEnter,
    /// The user settings, on the tab of the section.
    OpenUserSettingsAt(SettingsSection),
    /// The feedback dialog (F64b).
    OpenFeedback,
    /// The sign-out confirmation (F64b).
    OpenSignOut,
}

/// The panes the app fills in for the shell. Each pane is a screen rendered by the app.
pub struct Panes<'a> {
    /// The user menu (see [`State::user_menu`]), first in the space bar.
    pub user_menu: Element<'a, app::Message>,
    /// Slots of the space bar, from the extension registry, above the settings button.
    pub space_bar_slots: Vec<Element<'a, app::Message>>,
    /// The room list.
    pub room_list: Element<'a, app::Message>,
    /// The room timeline.
    pub room: Element<'a, app::Message>,
    /// The right panel, `None` while it is closed (the app does not build it then).
    pub right_panel: Option<Element<'a, app::Message>>,
}

/// The accounts of the user menu, as the app gives them. The default has none.
#[derive(Default)]
pub struct AccountsMenu<'a> {
    /// The accounts the app runs, the one shown included.
    pub list: &'a [AccountSummary],
    /// Whether another account can be added (the host starts a core for it).
    pub can_add: bool,
    /// Whether switching and adding wait: the account shown is in a call or a live location share.
    pub blocked: bool,
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user pressed a splitter.
    DragStart(Splitter),
    /// The cursor moved to this x, while a drag is running.
    CursorMoved(f32),
    /// The left button was released: the drag, if any, ends.
    DragEnd,
    /// The right panel was opened or closed.
    ToggleRightPanel,
    /// The settings button was pressed.
    OpenSettings,
    /// The feedback entry of the user menu was chosen.
    OpenFeedback,
    /// The sign-out entry of the user menu was chosen.
    OpenSignOut,
    /// The user menu was opened or closed.
    UserMenu(bool),
    /// A settings entry of the user menu was chosen: the user settings open on its section.
    OpenSettingsAt(SettingsSection),
    /// The button of a banner was pressed.
    BannerAction(Banner),
    /// The "Later" button of a crypto banner was pressed: it stays hidden until the next launch.
    DismissBanner(Banner),
    /// The close button of a toast was pressed.
    DismissToast(u64),
    /// A tick of the toasts' timers.
    Tick(Instant),
}

impl Default for State {
    fn default() -> Self {
        Self {
            room_list_width: ROOM_LIST_DEFAULT,
            right_panel_width: RIGHT_PANEL_DEFAULT,
            right_panel_open: false,
            user_menu_open: false,
            drag: None,
            offline: false,
            crypto: None,
            toasts: Toasts::new(|id| app::Message::Shell(Message::DismissToast(id))),
            dismissed: Vec::new(),
            outbox: Vec::new(),
            intents: Vec::new(),
        }
    }
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("State")
            .field("room_list_width", &self.room_list_width)
            .field("right_panel_width", &self.right_panel_width)
            .field("right_panel_open", &self.right_panel_open)
            .field("user_menu_open", &self.user_menu_open)
            .field("drag", &self.drag)
            .field("offline", &self.offline)
            .field("crypto", &self.crypto)
            .finish_non_exhaustive()
    }
}

impl Banner {
    /// The dialog the button of this banner opens, if it has a button.
    fn intent(self) -> Option<Intent> {
        match self {
            Banner::Offline => None,
            Banner::VerifySession => Some(Intent::OpenVerification),
            Banner::SetUpRecovery => Some(Intent::OpenRecoverySetup),
            Banner::EnterRecoveryKey => Some(Intent::OpenRecoveryEnter),
        }
    }
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::DragStart(splitter) => {
                self.drag = Some(Drag {
                    splitter,
                    last_x: None,
                });
            }
            Message::CursorMoved(x) => self.move_drag(x),
            Message::DragEnd => self.end_drag(),
            Message::ToggleRightPanel => {
                self.right_panel_open = !self.right_panel_open;
                self.outbox.push(Command::Settings(SettingsCmd::Set {
                    request: RequestId::next(),
                    key: RIGHT_PANEL_OPEN_KEY.to_owned(),
                    level: SettingLevel::Device,
                    value: serde_json::json!(self.right_panel_open),
                }));
            }
            Message::OpenSettings => self.intents.push(Intent::OpenUserSettings),
            Message::OpenFeedback => self.intents.push(Intent::OpenFeedback),
            Message::OpenSignOut => self.intents.push(Intent::OpenSignOut),
            Message::UserMenu(open) => self.user_menu_open = open,
            Message::OpenSettingsAt(section) => {
                self.intents.push(Intent::OpenUserSettingsAt(section));
            }
            Message::BannerAction(banner) => {
                if let Some(intent) = banner.intent() {
                    self.intents.push(intent);
                }
            }
            Message::DismissBanner(banner) => {
                if !self.dismissed.contains(&banner) {
                    self.dismissed.push(banner);
                }
            }
            Message::DismissToast(id) => self.toasts.dismiss(id),
            Message::Tick(now) => self.toasts.tick(now),
        }
        Task::none()
    }

    /// Queues what the shell needs when it is entered: the saved splitter widths, the saved
    /// right panel state and the crypto status watcher. The app calls it, then sends what
    /// [`State::take_outbox`] returns.
    pub fn init(&mut self) {
        for key in [ROOM_LIST_KEY, RIGHT_PANEL_KEY, RIGHT_PANEL_OPEN_KEY] {
            self.outbox.push(Command::Settings(SettingsCmd::Get {
                request: RequestId::next(),
                key: key.to_owned(),
                level: SettingLevel::Device,
            }));
        }
        self.outbox.push(Command::Crypto(CryptoCmd::WatchStatus));
        // Without it core never registers the incoming verification handlers: no request from
        // another device or user is seen (X2, X3).
        self.outbox
            .push(Command::Crypto(CryptoCmd::WatchVerification));
        // The upload progress of the key backup (`CryptoEvt::BackupProgress`) is only emitted
        // once this watcher runs: nothing else starts it.
        self.outbox
            .push(Command::Crypto(CryptoCmd::WatchBackupProgress));
    }

    /// Moves the splitter being dragged by the distance of the cursor since its last move.
    /// The first move of a drag only sets the origin.
    fn move_drag(&mut self, x: f32) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let Some(last) = drag.last_x.replace(x) else {
            return;
        };
        let delta = x - last;
        match drag.splitter {
            Splitter::RoomList => {
                self.room_list_width =
                    (self.room_list_width + delta).clamp(ROOM_LIST_MIN, ROOM_LIST_MAX);
            }
            // The right panel grows when the splitter moves left.
            Splitter::RightPanel => {
                self.right_panel_width =
                    (self.right_panel_width - delta).clamp(RIGHT_PANEL_MIN, RIGHT_PANEL_MAX);
            }
        }
    }

    /// Ends the drag and saves the width of the splitter that was dragged.
    fn end_drag(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let (key, width) = match drag.splitter {
            Splitter::RoomList => (ROOM_LIST_KEY, self.room_list_width),
            Splitter::RightPanel => (RIGHT_PANEL_KEY, self.right_panel_width),
        };
        self.outbox.push(Command::Settings(SettingsCmd::Set {
            request: RequestId::next(),
            key: key.to_owned(),
            level: SettingLevel::Device,
            value: serde_json::json!(width),
        }));
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the dialogs asked for since the last call. The app opens them.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// The own crypto state, `None` until the core has sent it.
    pub fn crypto(&self) -> Option<CryptoStatus> {
        self.crypto
    }

    /// Applies a core event: the saved settings (widths, right panel), the sync state and
    /// the crypto status.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Settings(
                SettingsEvt::Value {
                    key,
                    level: SettingLevel::Device,
                    value: Some(value),
                    ..
                }
                | SettingsEvt::Changed {
                    key,
                    level: SettingLevel::Device,
                    value: Some(value),
                },
            ) => self.restore_setting(key, value),
            Event::Rooms(RoomsEvt::SyncState(status)) => {
                self.offline = matches!(status, SyncStatus::Offline | SyncStatus::Error { .. });
            }
            Event::Crypto(CryptoEvt::Status(status)) => self.crypto = Some(*status),
            _ => {}
        }
    }

    /// Applies the saved value under `key`: a width (clamped to its limits) or the right
    /// panel state. Other keys, and values of the wrong type, are ignored.
    fn restore_setting(&mut self, key: &str, value: &serde_json::Value) {
        match key {
            ROOM_LIST_KEY => {
                if let Some(width) = value.as_f64() {
                    self.room_list_width = (width as f32).clamp(ROOM_LIST_MIN, ROOM_LIST_MAX);
                }
            }
            RIGHT_PANEL_KEY => {
                if let Some(width) = value.as_f64() {
                    self.right_panel_width = (width as f32).clamp(RIGHT_PANEL_MIN, RIGHT_PANEL_MAX);
                }
            }
            RIGHT_PANEL_OPEN_KEY => {
                if let Some(open) = value.as_bool() {
                    self.right_panel_open = open;
                }
            }
            _ => {}
        }
    }

    /// The banners to show, top to bottom: offline, then at most one crypto banner. The crypto
    /// banner is the first that applies: verify this device, set up recovery, enter the key.
    pub fn banners(&self) -> Vec<Banner> {
        let mut banners = Vec::new();
        if self.offline {
            banners.push(Banner::Offline);
        }
        if let Some(crypto) = self
            .crypto
            .filter(|c| c.device != DeviceVerification::Unknown)
        {
            if crypto.device == DeviceVerification::Unverified {
                banners.push(Banner::VerifySession);
            } else if crypto.cross_signing == CrossSigningStatus::NotSetUp
                || crypto.recovery == RecoveryStatus::Disabled
            {
                banners.push(Banner::SetUpRecovery);
            } else if crypto.recovery == RecoveryStatus::Incomplete {
                banners.push(Banner::EnterRecoveryKey);
            }
        }
        banners.retain(|banner| !self.dismissed.contains(banner));
        banners
    }

    /// Adds a toast at the end of the queue. The screen that raises it chooses its id.
    pub fn push_toast(&mut self, toast: Toast<app::Message>) {
        self.toasts.push(toast);
    }

    /// The toast timers, and the cursor and release events while a splitter is dragged.
    pub fn subscription(&self) -> Subscription<Message> {
        let ticks = self.toasts.subscription().map(Message::Tick);
        let drag = if self.drag.is_some() {
            iced::event::listen_with(drag_event)
        } else {
            Subscription::none()
        };
        Subscription::batch([ticks, drag])
    }

    /// Renders the shell: the banners, the panes and the toasts over them.
    pub fn view<'a>(&'a self, panes: Panes<'a>) -> Element<'a, app::Message> {
        toast::overlay(view::layout(self, panes), &self.toasts)
    }

    /// The user menu, for [`Panes::user_menu`]: the own avatar (`avatar` picture, else `name` or
    /// user ID) as its trigger, `badges` drawn over it at the bottom right, and the account's
    /// entries, then `extra_items` after a separator. Its open state is this screen's.
    pub fn user_menu<'a>(
        &self,
        user_id: &str,
        name: Option<&str>,
        avatar: Option<&MxcUri>,
        accounts: AccountsMenu<'_>,
        extra_items: Vec<MenuItem>,
        badges: Vec<Element<'a, app::Message>>,
    ) -> Element<'a, app::Message> {
        view::user_menu(
            self.user_menu_open,
            user_id,
            name,
            avatar,
            accounts,
            extra_items,
            badges,
        )
    }

    /// Whether the right panel is open.
    pub fn right_panel_open(&self) -> bool {
        self.right_panel_open
    }

    /// Forgets what belongs to the session (offline, crypto, drag, toasts, queued commands
    /// and dialogs). The widths and the right panel state stay on this device.
    pub fn reset_session(&mut self) {
        self.offline = false;
        self.crypto = None;
        self.user_menu_open = false;
        self.drag = None;
        self.toasts = State::default().toasts;
        self.dismissed.clear();
        self.outbox.clear();
        self.intents.clear();
    }
}

/// The drag events: cursor moves, and the events that end a drag (left button released, cursor
/// left the window, window unfocused).
fn drag_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
            Some(Message::CursorMoved(position.x))
        }
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        | iced::Event::Mouse(mouse::Event::CursorLeft)
        | iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::DragEnd),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::crypto::BackupStatus;

    use super::*;
    use crate::widgets::menu::Item;

    fn crypto(device: DeviceVerification, recovery: RecoveryStatus) -> CryptoStatus {
        CryptoStatus {
            cross_signing: CrossSigningStatus::SetUp,
            device,
            backup: BackupStatus::Enabled,
            recovery,
        }
    }

    fn event_crypto(status: CryptoStatus) -> Event {
        Event::Crypto(CryptoEvt::Status(status))
    }

    #[test]
    fn default_widths_are_the_first_use_widths() {
        let state = State::default();
        assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);
        assert_eq!(state.right_panel_width, RIGHT_PANEL_DEFAULT);
        assert!(!state.right_panel_open());
    }

    #[test]
    fn init_asks_for_saved_widths_and_watches_crypto() {
        let mut state = State::default();
        state.init();
        let sent = state.take_outbox();
        assert_eq!(sent.len(), 6, "{sent:?}");
        assert!(matches!(
            &sent[0],
            Command::Settings(SettingsCmd::Get { key, level: SettingLevel::Device, .. })
                if key == ROOM_LIST_KEY
        ));
        assert!(matches!(
            &sent[1],
            Command::Settings(SettingsCmd::Get { key, level: SettingLevel::Device, .. })
                if key == RIGHT_PANEL_KEY
        ));
        assert!(matches!(
            &sent[2],
            Command::Settings(SettingsCmd::Get { key, level: SettingLevel::Device, .. })
                if key == RIGHT_PANEL_OPEN_KEY
        ));
        assert!(matches!(sent[3], Command::Crypto(CryptoCmd::WatchStatus)));
        assert!(matches!(
            sent[4],
            Command::Crypto(CryptoCmd::WatchVerification)
        ));
        assert!(matches!(
            sent[5],
            Command::Crypto(CryptoCmd::WatchBackupProgress)
        ));
    }

    #[test]
    fn saved_right_panel_state_is_applied() {
        let mut state = State::default();
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: RIGHT_PANEL_OPEN_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(true)),
        }));
        assert!(state.right_panel_open());

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: RIGHT_PANEL_OPEN_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(false)),
        }));
        assert!(!state.right_panel_open());
    }

    #[test]
    fn saved_width_is_applied_within_limits() {
        let mut state = State::default();
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: ROOM_LIST_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(9999.0)),
        }));
        assert_eq!(state.room_list_width, ROOM_LIST_MAX);
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: RIGHT_PANEL_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(10.0)),
        }));
        assert_eq!(state.right_panel_width, RIGHT_PANEL_MIN);
    }

    #[test]
    fn absent_saved_width_keeps_the_default() {
        let mut state = State::default();
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: ROOM_LIST_KEY.to_owned(),
            level: SettingLevel::Device,
            value: None,
        }));
        assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);
    }

    #[test]
    fn room_list_drag_follows_the_cursor() {
        let mut state = State::default();
        let _ = state.update(Message::DragStart(Splitter::RoomList));
        let _ = state.update(Message::CursorMoved(300.0));
        assert_eq!(
            state.room_list_width, ROOM_LIST_DEFAULT,
            "the first move only sets the origin"
        );
        let _ = state.update(Message::CursorMoved(330.0));
        assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT + 30.0);
    }

    #[test]
    fn right_panel_drag_grows_when_moving_left() {
        let mut state = State::default();
        let _ = state.update(Message::DragStart(Splitter::RightPanel));
        let _ = state.update(Message::CursorMoved(500.0));
        let _ = state.update(Message::CursorMoved(450.0));
        assert_eq!(state.right_panel_width, RIGHT_PANEL_DEFAULT + 50.0);
    }

    #[test]
    fn drag_stops_at_the_limits() {
        let mut state = State::default();
        let _ = state.update(Message::DragStart(Splitter::RoomList));
        let _ = state.update(Message::CursorMoved(0.0));
        let _ = state.update(Message::CursorMoved(10_000.0));
        assert_eq!(state.room_list_width, ROOM_LIST_MAX);
        let _ = state.update(Message::CursorMoved(0.0));
        assert_eq!(state.room_list_width, ROOM_LIST_MIN);
    }

    #[test]
    fn drag_end_saves_the_dragged_width_on_this_device() {
        let mut state = State::default();
        let _ = state.update(Message::DragStart(Splitter::RoomList));
        let _ = state.update(Message::CursorMoved(0.0));
        let _ = state.update(Message::CursorMoved(40.0));
        let _ = state.update(Message::DragEnd);
        match state.take_outbox().as_slice() {
            [
                Command::Settings(SettingsCmd::Set {
                    key, level, value, ..
                }),
            ] => {
                assert_eq!(key, ROOM_LIST_KEY);
                assert_eq!(*level, SettingLevel::Device);
                assert_eq!(value.as_f64(), Some(f64::from(ROOM_LIST_DEFAULT + 40.0)));
            }
            other => panic!("expected one save, got {other:?}"),
        }
    }

    #[test]
    fn drag_end_without_drag_saves_nothing() {
        let mut state = State::default();
        let _ = state.update(Message::DragEnd);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn cursor_moves_without_drag_change_nothing() {
        let mut state = State::default();
        let _ = state.update(Message::CursorMoved(100.0));
        let _ = state.update(Message::CursorMoved(200.0));
        assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);
    }

    #[test]
    fn toggle_opens_and_closes_the_right_panel() {
        let mut state = State::default();
        let _ = state.update(Message::ToggleRightPanel);
        assert!(state.right_panel_open());
        let _ = state.update(Message::ToggleRightPanel);
        assert!(!state.right_panel_open());
    }

    #[test]
    fn toggle_right_panel_queues_set() {
        let mut state = State::default();
        let _ = state.update(Message::ToggleRightPanel);
        let sent = state.take_outbox();
        assert!(
            matches!(
                sent.as_slice(),
                [Command::Settings(SettingsCmd::Set { key, level: SettingLevel::Device, value, .. })]
                    if key == RIGHT_PANEL_OPEN_KEY && *value == serde_json::json!(true)
            ),
            "{sent:?}"
        );

        let _ = state.update(Message::ToggleRightPanel);
        let sent = state.take_outbox();
        assert!(
            matches!(
                sent.as_slice(),
                [Command::Settings(SettingsCmd::Set { key, value, .. })]
                    if key == RIGHT_PANEL_OPEN_KEY && *value == serde_json::json!(false)
            ),
            "{sent:?}"
        );
    }

    #[test]
    fn settings_button_asks_for_user_settings() {
        let mut state = State::default();
        let _ = state.update(Message::OpenSettings);
        assert_eq!(state.take_intents(), vec![Intent::OpenUserSettings]);
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn offline_sync_shows_the_offline_banner() {
        let mut state = State::default();
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Offline)));
        assert_eq!(state.banners(), vec![Banner::Offline]);
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running)));
        assert!(state.banners().is_empty());
    }

    #[test]
    fn unknown_crypto_shows_no_banner() {
        let mut state = State::default();
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Unknown,
            RecoveryStatus::Unknown,
        )));
        assert!(state.banners().is_empty());
    }

    #[test]
    fn banners_none_when_crypto_unknown() {
        let mut state = State::default();
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Unknown,
            RecoveryStatus::Disabled,
        )));
        assert!(state.banners().is_empty());
    }

    #[test]
    fn banners_verify_before_recovery() {
        let mut state = State::default();
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Unverified,
            RecoveryStatus::Disabled,
        )));
        assert_eq!(state.banners(), vec![Banner::VerifySession]);
    }

    #[test]
    fn banner_later_hides_it_until_the_session_resets() {
        let mut state = State::default();
        let unverified = event_crypto(crypto(
            DeviceVerification::Unverified,
            RecoveryStatus::Disabled,
        ));
        state.on_event(&unverified);
        let _ = state.update(Message::DismissBanner(Banner::VerifySession));
        assert!(state.banners().is_empty());
        // A new status keeps it hidden; a new session shows it again.
        state.on_event(&unverified);
        assert!(state.banners().is_empty());
        state.reset_session();
        state.on_event(&unverified);
        assert_eq!(state.banners(), vec![Banner::VerifySession]);
    }

    #[test]
    fn banners_set_up_recovery_when_disabled_or_not_set_up() {
        let mut state = State::default();
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Verified,
            RecoveryStatus::Disabled,
        )));
        assert_eq!(state.banners(), vec![Banner::SetUpRecovery]);

        let not_set_up = CryptoStatus {
            cross_signing: CrossSigningStatus::NotSetUp,
            ..crypto(DeviceVerification::Verified, RecoveryStatus::Enabled)
        };
        state.on_event(&event_crypto(not_set_up));
        assert_eq!(state.banners(), vec![Banner::SetUpRecovery]);
    }

    #[test]
    fn banners_enter_key_when_incomplete() {
        let mut state = State::default();
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Verified,
            RecoveryStatus::Incomplete,
        )));
        assert_eq!(state.banners(), vec![Banner::EnterRecoveryKey]);
    }

    #[test]
    fn banners_offline_when_sync_offline_or_error() {
        let mut state = State::default();
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Error {
            message: "boom".to_owned(),
            retry_in_ms: Some(5_000),
        })));
        assert_eq!(state.banners(), vec![Banner::Offline]);
    }

    #[test]
    fn banners_none_when_sync_idle() {
        let mut state = State::default();
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle)));
        assert!(state.banners().is_empty());
    }

    #[test]
    fn value_event_wrong_type_keeps_width() {
        let mut state = State::default();
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: ROOM_LIST_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!("wide")),
        }));
        assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: ROOM_LIST_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!("wide")),
        }));
        assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);
    }

    #[test]
    fn reset_session_clears_session_state_and_keeps_widths() {
        let mut state = State::default();
        state.init();
        let _ = state.update(Message::DragStart(Splitter::RoomList));
        let _ = state.update(Message::CursorMoved(0.0));
        let _ = state.update(Message::CursorMoved(50.0));
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Offline)));
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Unverified,
            RecoveryStatus::Disabled,
        )));
        state.push_toast(Toast::new(9, toast::Kind::Info, "hello"));
        let _ = state.update(Message::OpenSettings);

        state.reset_session();

        assert!(state.banners().is_empty());
        assert!(state.drag.is_none());
        assert!(state.toasts.is_empty());
        assert!(state.take_outbox().is_empty());
        assert!(state.take_intents().is_empty());
        assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT + 50.0);
    }

    #[test]
    fn banner_buttons_ask_for_their_dialog() {
        let mut state = State::default();
        let _ = state.update(Message::BannerAction(Banner::VerifySession));
        let _ = state.update(Message::BannerAction(Banner::SetUpRecovery));
        let _ = state.update(Message::BannerAction(Banner::EnterRecoveryKey));
        let _ = state.update(Message::BannerAction(Banner::Offline));
        assert_eq!(
            state.take_intents(),
            vec![
                Intent::OpenVerification,
                Intent::OpenRecoverySetup,
                Intent::OpenRecoveryEnter,
            ]
        );
    }

    #[test]
    fn dismiss_removes_the_toast() {
        let mut state = State::default();
        state.push_toast(Toast::new(7, toast::Kind::Info, "hello"));
        assert_eq!(state.toasts.len(), 1);
        let _ = state.update(Message::DismissToast(7));
        assert!(state.toasts.is_empty());
    }

    /// The shell messages of the enabled entries of a user menu.
    fn chosen(items: &[MenuItem]) -> Vec<Message> {
        items
            .iter()
            .filter_map(|item| match item {
                Item::Action {
                    on_select: Some(app::Message::Shell(message)),
                    ..
                } => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn user_menu_toggles() {
        let mut state = State::default();
        let _ = state.update(Message::UserMenu(true));
        assert!(state.user_menu_open);
        let _ = state.update(Message::UserMenu(false));
        assert!(!state.user_menu_open);
    }

    #[test]
    fn all_settings_item_opens_user_settings() {
        let items = view::user_menu_items(
            "@me:example.org",
            Some("Me"),
            &AccountsMenu::default(),
            Vec::new(),
        );
        let message = chosen(&items)
            .into_iter()
            .find(|m| matches!(m, Message::OpenSettings))
            .expect("the All settings item");
        let mut state = State::default();
        let _ = state.update(message);
        assert_eq!(state.take_intents(), vec![Intent::OpenUserSettings]);
    }

    #[test]
    fn user_menu_feedback_opens_dialog() {
        let items = view::user_menu_items(
            "@me:example.org",
            None,
            &AccountsMenu::default(),
            Vec::new(),
        );
        let message = chosen(&items)
            .into_iter()
            .find(|m| matches!(m, Message::OpenFeedback))
            .expect("the Feedback item of the user menu");
        let mut state = State::default();
        let _ = state.update(message);
        assert_eq!(state.take_intents(), vec![Intent::OpenFeedback]);
    }

    #[test]
    fn notifications_item_opens_that_section() {
        let items = view::user_menu_items(
            "@me:example.org",
            None,
            &AccountsMenu::default(),
            Vec::new(),
        );
        let sections = [SettingsSection::Notifications, SettingsSection::Security];
        for section in sections {
            let message = chosen(&items)
                .into_iter()
                .find(|m| matches!(m, Message::OpenSettingsAt(s) if *s == section))
                .expect("a settings item of the user menu");
            let mut state = State::default();
            let _ = state.update(message);
            assert_eq!(
                state.take_intents(),
                vec![Intent::OpenUserSettingsAt(section)]
            );
        }
    }

    #[test]
    fn user_menu_sign_out_opens_dialog() {
        let items = view::user_menu_items(
            "@me:example.org",
            None,
            &AccountsMenu::default(),
            Vec::new(),
        );
        let message = chosen(&items)
            .into_iter()
            .find(|m| matches!(m, Message::OpenSignOut))
            .expect("the Sign out item of the user menu");
        let mut state = State::default();
        let _ = state.update(message);
        assert_eq!(state.take_intents(), vec![Intent::OpenSignOut]);
    }

    #[test]
    fn sign_out_is_the_last_item_after_a_separator() {
        let items = view::user_menu_items(
            "@me:example.org",
            None,
            &AccountsMenu::default(),
            Vec::new(),
        );
        let n = items.len();
        assert!(matches!(items[n - 2], Item::Separator));
        assert!(matches!(
            &items[n - 1],
            Item::Action {
                on_select: Some(_),
                destructive: true,
                ..
            }
        ));
    }

    #[test]
    fn extension_items_precede_the_sign_out_separator() {
        let extra = Item::Action {
            label: "Extra".to_owned(),
            icon: None,
            on_select: None,
            destructive: false,
        };
        let items = view::user_menu_items(
            "@me:example.org",
            None,
            &AccountsMenu::default(),
            vec![extra],
        );
        let n = items.len();
        assert!(matches!(
            &items[n - 3],
            Item::Action { label, .. } if label == "Extra"
        ));
        assert!(matches!(items[n - 2], Item::Separator));
        assert!(matches!(
            items[n - 1],
            Item::Action {
                destructive: true,
                ..
            }
        ));
    }
}
