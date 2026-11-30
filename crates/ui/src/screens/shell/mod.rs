//! Main layout: space bar, room list, room, right panel (W6, task 6.2).
//!
//! The shell lays out the panes the app passes in ([`Panes`]). It owns the splitter widths
//! (kept on this device through `SettingsCmd`), the right panel's visibility, the banners
//! that follow the sync and crypto state, and the toasts. It never talks to the core:
//! `update` and `on_event` queue [`Command`]s, the app sends what [`State::take_outbox`]
//! returns, and it opens the dialogs the shell asks for from [`State::take_intents`].

mod view;

use std::fmt;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use iced::{Element, Subscription, Task, mouse};
use lattice_core::api::crypto::{
    CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use lattice_core::api::rooms::RoomsEvt;
use lattice_core::api::settings::{SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::{
    Area, Command, CryptoCmd, CryptoEvt, Event, MxcUri, RequestId, SessionEvt,
};

use crate::app;
use crate::app::accounts::AccountSummary;
use crate::extensions::MenuItem;
use crate::screens::user_settings::Section as SettingsSection;
use crate::screens::user_settings::encryption::upload_of;
use crate::widgets::toast::{self, Toast, Toasts};

/// Settings key of the room list width (this device).
const ROOM_LIST_KEY: &str = "shell.room_list_width";
/// Settings key of the right panel width (this device).
const RIGHT_PANEL_KEY: &str = "shell.right_panel_width";
/// Settings key of the right panel's open state (this device, a bool).
const RIGHT_PANEL_OPEN_KEY: &str = "lattice_right_panel_open";
/// Prefix of the account setting that snoozes "Verify this device" for one device: the key is
/// this prefix and the device ID, the value the Unix time in milliseconds the snooze ends.
pub(crate) const VERIFY_SNOOZE_PREFIX: &str = "lattice_verify_device_later.";
/// How long "Later" hides "Verify this device" (Element reminds again after two days).
const VERIFY_SNOOZE_MS: u64 = 2 * 24 * 60 * 60 * 1000;

/// Room list width at first use, and its limits, in logical pixels.
const ROOM_LIST_DEFAULT: f32 = 320.0;
const ROOM_LIST_MIN: f32 = 220.0;
const ROOM_LIST_MAX: f32 = 480.0;
/// Right panel width at first use, and its limits, in logical pixels.
const RIGHT_PANEL_DEFAULT: f32 = 320.0;
const RIGHT_PANEL_MIN: f32 = 264.0;
const RIGHT_PANEL_MAX: f32 = 600.0;
/// Narrowest the room pane gets when the window is narrow: the side panes give way before it.
const ROOM_PANE_MIN: f32 = 360.0;

/// The widths of the side panes in a window: the room list, and the right panel when one is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub room_list: f32,
    pub right_panel: Option<f32>,
}

/// The widths of the side panes in a window `window` logical pixels wide, from the widths the user
/// chose. Narrow, the right panel gives way first (down to its minimum), then the room list (down to
/// its minimum); the right panel is dropped when both minimums do not fit beside the room pane.
/// Only what is drawn changes: the chosen widths stay, and come back when the window widens.
fn fit(window: f32, room_list: f32, right_panel: f32, right_open: bool) -> Fit {
    // The space bar and the room list's splitter are fixed; the room pane keeps its minimum.
    let free = window - view::SPACE_BAR_WIDTH - view::SPLITTER_WIDTH - ROOM_PANE_MIN;
    if !right_open {
        return Fit {
            room_list: room_list.min(free.max(ROOM_LIST_MIN)),
            right_panel: None,
        };
    }
    // What the room list and the right panel share, with the right panel's splitter.
    let side = free - view::SPLITTER_WIDTH;
    if side < ROOM_LIST_MIN + RIGHT_PANEL_MIN {
        return Fit {
            room_list: room_list.min(free.max(ROOM_LIST_MIN)),
            right_panel: None,
        };
    }
    if room_list + right_panel <= side {
        return Fit {
            room_list,
            right_panel: Some(right_panel),
        };
    }
    let room_list = room_list.min(side - RIGHT_PANEL_MIN).max(ROOM_LIST_MIN);
    let right_panel = right_panel.min(side - room_list).max(RIGHT_PANEL_MIN);
    Fit {
        room_list,
        right_panel: Some(right_panel),
    }
}

/// Screen state.
pub struct State {
    room_list_width: f32,
    right_panel_width: f32,
    right_panel_open: bool,
    /// The window width, in logical pixels: the panes fit it. Infinite until the app gives it.
    window_width: f32,
    /// Whether the user menu of the space bar is open.
    user_menu_open: bool,
    /// The splitter being dragged, if any.
    drag: Option<Drag>,
    /// Whether the sync is offline.
    offline: bool,
    /// The own crypto state, once the core has sent it.
    crypto: Option<CryptoStatus>,
    /// The room keys being uploaded to the key backup as `(uploaded, total)`, while an upload runs.
    backup_upload: Option<(u64, u64)>,
    toasts: Toasts<app::Message>,
    /// The crypto banners dismissed with "Later", for the rest of this run. "Verify this device"
    /// is not here: its "Later" is saved per device in `verify_snooze`.
    dismissed: Vec<Banner>,
    /// The device ID of this session, from the sign-in or restore event.
    device: Option<String>,
    /// The saved snooze of "Verify this device" for this device.
    verify_snooze: VerifySnooze,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Dialogs asked for, waiting for the app to open them.
    intents: Vec<Intent>,
}

/// The "Later" of "Verify this device" for this device, as saved in the account settings.
/// The banner waits until the saved value is read: an unread value is not "no snooze".
#[derive(Debug, Clone, Copy, Default)]
struct VerifySnooze {
    /// The read of the saved value was asked, and this request is not answered yet.
    asked: Option<RequestId>,
    /// The saved value is known (read, or its read failed, or "Later" was just pressed).
    known: bool,
    /// When the snooze ends, in Unix milliseconds.
    until_ms: Option<u64>,
}

impl VerifySnooze {
    /// Whether the banner may show at `now_ms`: the saved value is known and has run out.
    fn allows(&self, now_ms: u64) -> bool {
        self.known && self.until_ms.is_none_or(|until| now_ms >= until)
    }
}

/// The Unix time now, in milliseconds.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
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
    /// The "Later" button of a crypto banner was pressed: it stays hidden until the next launch
    /// ("Verify this device": two days, saved per device).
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
            window_width: f32::INFINITY,
            user_menu_open: false,
            drag: None,
            offline: false,
            crypto: None,
            backup_upload: None,
            toasts: Toasts::new(|id| app::Message::Shell(Message::DismissToast(id))),
            dismissed: Vec::new(),
            device: None,
            verify_snooze: VerifySnooze::default(),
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
            .field("window_width", &self.window_width)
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
            Message::DismissBanner(Banner::VerifySession) if self.device.is_some() => {
                self.snooze_verify();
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

    /// The room keys being uploaded to the key backup, as `(uploaded, total)`; `None` when no
    /// upload runs.
    pub fn backup_upload(&self) -> Option<(u64, u64)> {
        self.backup_upload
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
                self.offline = status.is_degraded();
            }
            Event::Crypto(CryptoEvt::Status(status)) => self.crypto = Some(*status),
            Event::Crypto(CryptoEvt::BackupProgress { uploaded, total }) => {
                self.backup_upload = upload_of(*uploaded, *total);
            }
            Event::Session(
                SessionEvt::Restored { account, .. } | SessionEvt::LoggedIn { account, .. },
            ) => self.set_device(account.device_id.as_str()),
            Event::Settings(
                SettingsEvt::Value {
                    key,
                    level: SettingLevel::Account,
                    value,
                    ..
                }
                | SettingsEvt::Changed {
                    key,
                    level: SettingLevel::Account,
                    value,
                },
            ) if self.verify_snooze_key().as_deref() == Some(key.as_str()) => {
                self.verify_snooze.known = true;
                self.verify_snooze.until_ms = value.as_ref().and_then(serde_json::Value::as_u64);
            }
            // A failed read must not hide the banner for good: no saved snooze.
            Event::Error {
                area: Area::Settings,
                request: Some(request),
                ..
            } if self.verify_snooze.asked.as_ref() == Some(request) => {
                self.verify_snooze.known = true;
            }
            _ => {}
        }
    }

    /// The account setting that holds the snooze of this device, once the device is known.
    fn verify_snooze_key(&self) -> Option<String> {
        self.device
            .as_ref()
            .map(|device| format!("{VERIFY_SNOOZE_PREFIX}{device}"))
    }

    /// Takes the device of the session and asks for its saved snooze.
    fn set_device(&mut self, device: &str) {
        if self.device.as_deref() == Some(device) {
            return;
        }
        self.device = Some(device.to_owned());
        self.verify_snooze = VerifySnooze::default();
        if let Some(key) = self.verify_snooze_key() {
            let request = RequestId::next();
            self.verify_snooze.asked = Some(request);
            self.outbox.push(Command::Settings(SettingsCmd::Get {
                request,
                key,
                level: SettingLevel::Account,
            }));
        }
    }

    /// "Later" on "Verify this device": hides it for [`VERIFY_SNOOZE_MS`] and saves that for this
    /// device in the account settings, so a restart keeps it hidden.
    fn snooze_verify(&mut self) {
        let until = now_ms().saturating_add(VERIFY_SNOOZE_MS);
        self.verify_snooze.known = true;
        self.verify_snooze.until_ms = Some(until);
        if let Some(key) = self.verify_snooze_key() {
            self.outbox.push(Command::Settings(SettingsCmd::Set {
                request: RequestId::next(),
                key,
                level: SettingLevel::Account,
                value: serde_json::json!(until),
            }));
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
    /// No crypto banner is decided while the device or cross-signing state is still unknown.
    pub fn banners(&self) -> Vec<Banner> {
        self.banners_at(now_ms())
    }

    /// [`State::banners`] at `now_ms` (Unix milliseconds), for the snooze of "Verify this device".
    fn banners_at(&self, now_ms: u64) -> Vec<Banner> {
        let mut banners = Vec::new();
        if self.offline {
            banners.push(Banner::Offline);
        }
        if let Some(crypto) = self.crypto.filter(|c| {
            c.device != DeviceVerification::Unknown
                && c.cross_signing != CrossSigningStatus::Unknown
        }) {
            // Like Element: "verify" only when cross-signing is set up and this device is not
            // signed by it. Without cross-signing the device cannot be verified.
            if crypto.device == DeviceVerification::Unverified
                && crypto.cross_signing == CrossSigningStatus::SetUp
            {
                if self.verify_snooze.allows(now_ms) {
                    banners.push(Banner::VerifySession);
                }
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

    /// Whether the right panel is drawn: open, and there is room for it beside the room pane.
    pub fn right_panel_shown(&self) -> bool {
        self.fit_panes().right_panel.is_some()
    }

    /// The widths of the side panes in the window now (see [`fit`]).
    pub(super) fn fit_panes(&self) -> Fit {
        fit(
            self.window_width,
            self.room_list_width,
            self.right_panel_width,
            self.right_panel_open,
        )
    }

    /// Keeps the window width the panes fit. The app calls it at start and on each resize.
    pub fn set_window_width(&mut self, width: f32) {
        self.window_width = width;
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
        self.device = None;
        self.verify_snooze = VerifySnooze::default();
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
    use lattice_core::api::rooms::SyncStatus;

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

    const DEVICE: &str = "DEVICE1";

    /// The event of a session restored as `DEVICE`.
    fn restored() -> Event {
        Event::Session(SessionEvt::Restored {
            request: RequestId::next(),
            account: lattice_core::api::session::Account {
                user_id: lattice_core::api::UserId::from("@me:example.org"),
                device_id: lattice_core::api::DeviceId::from(DEVICE),
                homeserver_url: "https://example.org".to_owned(),
            },
        })
    }

    /// The saved snooze of `DEVICE`, as the core answers the read (`None`: nothing saved).
    fn snooze_value(until: Option<u64>) -> Event {
        Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: format!("{VERIFY_SNOOZE_PREFIX}{DEVICE}"),
            level: SettingLevel::Account,
            value: until.map(|until| serde_json::json!(until)),
        })
    }

    /// A shell of a restored session whose saved snooze was read as `until`.
    fn restored_state(until: Option<u64>) -> State {
        let mut state = State::default();
        state.on_event(&restored());
        state.on_event(&snooze_value(until));
        state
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
    fn stalled_sync_shows_the_offline_banner_until_it_runs_again() {
        let mut state = State::default();
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Stalled)));
        assert_eq!(state.banners(), vec![Banner::Offline]);
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running)));
        assert!(state.banners().is_empty());
    }

    #[test]
    fn connecting_sync_shows_no_offline_banner() {
        let mut state = State::default();
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Connecting)));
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
        let mut state = restored_state(None);
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Unverified,
            RecoveryStatus::Disabled,
        )));
        assert_eq!(state.banners(), vec![Banner::VerifySession]);
    }

    fn unverified() -> Event {
        event_crypto(crypto(
            DeviceVerification::Unverified,
            RecoveryStatus::Disabled,
        ))
    }

    #[test]
    fn banner_later_snoozes_it_and_saves_that_for_this_device() {
        let mut state = restored_state(None);
        state.on_event(&unverified());
        let now = now_ms();
        assert_eq!(state.banners_at(now), vec![Banner::VerifySession]);
        state.take_outbox();

        let _ = state.update(Message::DismissBanner(Banner::VerifySession));

        assert!(state.banners_at(now).is_empty());
        // A new status keeps it hidden, and it comes back when the snooze has run out.
        state.on_event(&unverified());
        assert!(state.banners_at(now).is_empty());
        assert_eq!(
            state.banners_at(now + VERIFY_SNOOZE_MS + 1_000),
            vec![Banner::VerifySession]
        );
        let sent = state.take_outbox();
        let [
            Command::Settings(SettingsCmd::Set {
                key, level, value, ..
            }),
        ] = sent.as_slice()
        else {
            panic!("one account setting is saved: {sent:?}");
        };
        assert_eq!(key, &format!("{VERIFY_SNOOZE_PREFIX}{DEVICE}"));
        assert_eq!(*level, SettingLevel::Account);
        assert!(value.as_u64().is_some_and(|until| until > now));
    }

    #[test]
    fn banner_later_survives_a_restart() {
        let mut first = restored_state(None);
        first.on_event(&unverified());
        let _ = first.update(Message::DismissBanner(Banner::VerifySession));
        let Some(Command::Settings(SettingsCmd::Set { value, .. })) = first.take_outbox().pop()
        else {
            panic!("the snooze is saved");
        };

        // The next run: a new shell reads the saved value.
        let mut second = State::default();
        second.on_event(&restored());
        second.on_event(&unverified());
        second.on_event(&snooze_value(value.as_u64()));
        assert!(second.banners().is_empty());
    }

    #[test]
    fn restored_session_asks_for_its_saved_snooze() {
        let mut state = State::default();
        state.on_event(&restored());
        let sent = state.take_outbox();
        assert!(matches!(
            sent.as_slice(),
            [Command::Settings(SettingsCmd::Get { key, level: SettingLevel::Account, .. })]
                if key == &format!("{VERIFY_SNOOZE_PREFIX}{DEVICE}")
        ));
    }

    #[test]
    fn verify_banner_waits_for_the_saved_snooze() {
        let mut state = State::default();
        state.on_event(&restored());
        state.on_event(&unverified());
        // The saved value is not read yet: not decided, so no banner.
        assert!(state.banners().is_empty());
        state.on_event(&snooze_value(None));
        assert_eq!(state.banners(), vec![Banner::VerifySession]);
    }

    #[test]
    fn verify_banner_shows_when_the_saved_snooze_cannot_be_read() {
        let mut state = State::default();
        state.on_event(&restored());
        let request = match state.take_outbox().pop() {
            Some(Command::Settings(SettingsCmd::Get { request, .. })) => request,
            other => panic!("a read was expected: {other:?}"),
        };
        state.on_event(&unverified());
        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Other(String::new()),
        });
        assert_eq!(state.banners(), vec![Banner::VerifySession]);
    }

    #[test]
    fn snooze_of_another_device_does_not_hide_this_one() {
        let mut state = State::default();
        state.on_event(&restored());
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: RequestId::next(),
            key: format!("{VERIFY_SNOOZE_PREFIX}OTHER"),
            level: SettingLevel::Account,
            value: Some(serde_json::json!(u64::MAX)),
        }));
        state.on_event(&unverified());
        assert!(
            state.banners().is_empty(),
            "this device's value is not read yet"
        );
        state.on_event(&snooze_value(None));
        assert_eq!(state.banners(), vec![Banner::VerifySession]);
    }

    #[test]
    fn verify_banner_goes_when_the_device_gets_verified() {
        let mut state = restored_state(None);
        state.on_event(&unverified());
        assert_eq!(state.banners(), vec![Banner::VerifySession]);
        // Verified from another device: the core sends the new status, the banner goes at once.
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Verified,
            RecoveryStatus::Enabled,
        )));
        assert!(state.banners().is_empty());
    }

    #[test]
    fn verified_device_never_shows_the_verify_banner() {
        let mut state = restored_state(None);
        state.on_event(&event_crypto(crypto(
            DeviceVerification::Verified,
            RecoveryStatus::Enabled,
        )));
        assert!(state.banners().is_empty());
    }

    #[test]
    fn verify_banner_needs_cross_signing_set_up() {
        let mut state = restored_state(None);
        for cross_signing in [CrossSigningStatus::Unknown, CrossSigningStatus::NotSetUp] {
            state.on_event(&event_crypto(CryptoStatus {
                cross_signing,
                ..crypto(DeviceVerification::Unverified, RecoveryStatus::Unknown)
            }));
            assert!(
                !state.banners().contains(&Banner::VerifySession),
                "cross-signing {cross_signing:?}"
            );
        }
    }

    #[test]
    fn banner_later_of_recovery_hides_it_until_the_session_resets() {
        let mut state = State::default();
        let disabled = event_crypto(crypto(
            DeviceVerification::Verified,
            RecoveryStatus::Disabled,
        ));
        state.on_event(&disabled);
        let _ = state.update(Message::DismissBanner(Banner::SetUpRecovery));
        assert!(state.banners().is_empty());
        state.reset_session();
        state.on_event(&disabled);
        assert_eq!(state.banners(), vec![Banner::SetUpRecovery]);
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

    /// The room pane's width in a window `window` wide, with the widths of `fit`.
    fn room_width(window: f32, fit: Fit) -> f32 {
        let right = fit.right_panel.map_or(0.0, |w| w + view::SPLITTER_WIDTH);
        window - view::SPACE_BAR_WIDTH - view::SPLITTER_WIDTH - fit.room_list - right
    }

    #[test]
    fn wide_window_keeps_the_chosen_widths() {
        let f = fit(1600.0, ROOM_LIST_DEFAULT, RIGHT_PANEL_DEFAULT, true);
        assert_eq!(
            f,
            Fit {
                room_list: ROOM_LIST_DEFAULT,
                right_panel: Some(RIGHT_PANEL_DEFAULT),
            }
        );
        let f = fit(f32::INFINITY, ROOM_LIST_MAX, RIGHT_PANEL_MAX, true);
        assert_eq!(f.room_list, ROOM_LIST_MAX);
        assert_eq!(f.right_panel, Some(RIGHT_PANEL_MAX));
    }

    #[test]
    fn narrow_window_drops_the_right_panel_and_keeps_the_room_minimum() {
        // 700 px: the room list alone leaves the room its minimum.
        let f = fit(700.0, ROOM_LIST_DEFAULT, RIGHT_PANEL_DEFAULT, true);
        assert_eq!(f.right_panel, None);
        assert_eq!(room_width(700.0, f), ROOM_PANE_MIN);
        let f = fit(700.0, ROOM_LIST_DEFAULT, RIGHT_PANEL_DEFAULT, false);
        assert_eq!(room_width(700.0, f), ROOM_PANE_MIN);
    }

    #[test]
    fn medium_window_shrinks_the_side_panes_before_the_room() {
        let f = fit(1000.0, ROOM_LIST_DEFAULT, RIGHT_PANEL_DEFAULT, true);
        assert_eq!(f.room_list, 300.0);
        assert_eq!(f.right_panel, Some(RIGHT_PANEL_MIN));
        assert_eq!(room_width(1000.0, f), ROOM_PANE_MIN);
    }

    #[test]
    fn right_panel_is_shown_only_where_it_fits() {
        let mut state = State::default();
        state.set_window_width(1600.0);
        assert!(!state.right_panel_shown());
        let _ = state.update(Message::ToggleRightPanel);
        assert!(state.right_panel_shown());
        state.set_window_width(700.0);
        assert!(!state.right_panel_shown());
        assert!(state.right_panel_open());
        state.set_window_width(1600.0);
        assert!(state.right_panel_shown());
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
