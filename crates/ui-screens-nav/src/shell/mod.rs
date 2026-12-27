//! Main layout: space bar, room list, room, right panel (W6, task 6.2).
//!
//! The shell lays out the panes the app passes in ([`Panes`]). It owns the splitter widths
//! (kept on this device through `SettingsCmd`), the right panel's visibility, the banners
//! that follow the sync and crypto state, and the toasts. It never talks to the core:
//! `update` and `on_event` queue [`Command`]s, the app sends what [`State::take_outbox`]
//! returns, and it opens the dialogs the shell asks for from [`State::take_intents`].

mod view;

use std::any::Any;
use std::fmt;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use core_api::crypto::{CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus};
use core_api::rooms::RoomsEvt;
use core_api::settings::{SettingLevel, SettingsCmd, SettingsEvt};
use core_api::{Area, Command, CryptoCmd, CryptoEvt, Event, MxcUri, RequestId, SessionEvt};
use iced::{Element, Subscription, Task, mouse};

use crate::model::{AccountSummary, AppRequest, ExtMessage};
use crate::screens::user_settings::Section as SettingsSection;
use crate::screens::user_settings::encryption::upload_of;
use crate::widgets::toast::{Toast, Toasts};

/// An item of a menu of this screen.
pub(crate) type MenuItem = crate::widgets::menu::Item<Message>;

/// Settings key of the room list width (this device).
const ROOM_LIST_KEY: &str = "shell.room_list_width";
/// Settings key of the right panel width (this device).
const RIGHT_PANEL_KEY: &str = "shell.right_panel_width";
/// Settings key of the right panel's open state (this device, a bool).
const RIGHT_PANEL_OPEN_KEY: &str = "lattice_right_panel_open";
/// Prefix of the account setting that snoozes "Verify this device" for one device: the key is
/// this prefix and the device ID, the value the Unix time in milliseconds the snooze ends.
pub const VERIFY_SNOOZE_PREFIX: &str = "lattice_verify_device_later.";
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
    toasts: Toasts<Message>,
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

/// The panes the app fills in for the shell, in the app's message type `M`. Each pane is a
/// screen rendered by the app.
pub struct Panes<'a, M> {
    /// The user menu (see [`State::user_menu`]), first in the space bar.
    pub user_menu: Element<'a, M>,
    /// Slots of the space bar, from the extension registry, above the settings button.
    pub space_bar_slots: Vec<Element<'a, M>>,
    /// The room list.
    pub room_list: Element<'a, M>,
    /// The strip of the open rooms above the room (`screens::tab_strip`), `None` while the mod is
    /// off. Without a tab it is an empty strip: the room then keeps its place in the widget tree,
    /// and its scroll offset, when the first tab comes.
    pub tabs: Option<Element<'a, M>>,
    /// The room timeline.
    pub room: Element<'a, M>,
    /// The right panel, `None` while it is closed (the app does not build it then).
    pub right_panel: Option<Element<'a, M>>,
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
    /// A request of the account switcher to the app (switch or add an account).
    App(AppRequest),
    /// A message of the host carried by an entry it put in the shell (a toast action, an extra
    /// item of the user menu): opaque to the shell, read back by the app.
    Host(ExtMessage),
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
            toasts: Toasts::new(Message::DismissToast),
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
            // The app takes these before the screen (see `app::lift`).
            Message::App(_) | Message::Host(_) => {}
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
            Message::DismissToast(id) => self.dismiss_toast(id),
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

    /// Adds a toast at the end of the queue. The screen that raises it chooses its id. Its
    /// actions are messages of the host: the shell hands them back as [`Message::Host`].
    pub fn push_toast<T: Any + fmt::Debug + Clone + Send + Sync>(&mut self, toast: Toast<T>) {
        self.toasts
            .push(toast.map(|message| Message::Host(ExtMessage::new(message))));
    }

    /// Removes the toast with `id`, shown or queued.
    pub fn dismiss_toast(&mut self, id: u64) {
        self.toasts.dismiss(id);
    }

    /// How many toasts are raised (shown or queued), for tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn toast_count(&self) -> usize {
        self.toasts.len()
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

    /// Renders the shell: the panes with the banners and the toasts stacked over them, at the
    /// top right below the header. Drawn in the host's message type `M`, as its panes are.
    pub fn view<'a, M: From<Message> + 'a>(&'a self, panes: Panes<'a, M>) -> Element<'a, M> {
        view::layout(self, panes)
    }

    /// The user menu, for [`Panes::user_menu`]: the own avatar (`avatar` picture, else `name` or
    /// user ID) as its trigger, `badges` drawn over it at the bottom right, and the account's
    /// entries, then `extra_items` after a separator. Its open state is this screen's.
    /// Drawn in the host's message type `M`, as `badges` are.
    pub fn user_menu<'a, M: From<Message> + Clone + 'a>(
        &self,
        user_id: &str,
        name: Option<&str>,
        avatar: Option<&MxcUri>,
        accounts: AccountsMenu<'_>,
        extra_items: Vec<MenuItem>,
        badges: Vec<Element<'a, M>>,
    ) -> Element<'a, M> {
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
mod tests;
