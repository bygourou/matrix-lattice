//! Glue between the platform services and the UI host: the main window state, the launches
//! a second instance forwards, the unread badge, the desktop notifications and the clipboard
//! image. Only the binary sees both sides; `ui` gets plain data and callbacks through
//! [`ui::host`].

use std::path::{Path, PathBuf};
#[cfg(feature = "updater")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lattice_core::Core;
use lattice_core::CoreShutdown;
use lattice_core::api::CoreHandle;
use lattice_core::api::app_lock::{AppLock, LockLoad};
use lattice_core::ports::{AccountSlot, CoreConfig, SecretStore};
use lattice_core::session::ErasingLock;

use platform::app_lock::SecretAppLock;
use platform::autostart::{Autostart, AutostartError, SystemAutostart};
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use platform::badge::Deduplicating;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
use platform::badge::NoopBadge;
#[cfg(target_os = "linux")]
use platform::badge::linux::LauncherBadge;
#[cfg(target_os = "macos")]
use platform::badge::macos::DockBadge;
#[cfg(target_os = "windows")]
use platform::badge::windows::TaskbarBadge;
use platform::badge::{Badge, UnreadBadge};
use platform::clipboard::{Clipboard, SystemClipboard};
use platform::devices::{self, DevicesError, MediaDevices, SystemDevices};
use platform::instance::ForwardedArgs;
use platform::notifications::{DesktopNotifier, Notification, Notifier, parse_click_payload};
use platform::spellcheck::SpellService;
use platform::tray::{Tray, TrayEvent, TrayState};
use platform::window::WindowState;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};
#[cfg(feature = "updater")]
use ui::host::UpdateOffer;
use ui::host::{
    AccountSlotReq, AccountsPort, AutostartState, CheckUpdateFn, ClipboardImage, DialogFuture,
    GeoPosition, Host, HostEvent, HostNotification, InstallUpdateFn, MapTiles, MediaDevice,
    MediaKind, MediaList, PositionError, RageshakeReport, SpellChecker, SpellLanguages,
    SpellSuggester, WindowGeometry, WindowInit,
};

/// How long a core may take to drain when it is stopped, and at exit (each core has its own).
const DRAIN: Duration = Duration::from_secs(3);

/// The Host's read of the login entry: its state, or the OS message when it cannot be read.
pub type ReadAutostart = Arc<dyn Fn() -> Result<AutostartState, String> + Send + Sync>;

/// The Host's change of the login entry: enables or disables it, or gives the OS message.
pub type WriteAutostart = Arc<dyn Fn(bool) -> Result<(), String> + Send + Sync>;

/// How long the window must stay still before its state is written. Moves and resizes come in
/// bursts while the user drags or resizes.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// The start-up window settings, from the saved state and the start-hidden decision.
pub fn window_init(state: &WindowState, start_hidden: bool) -> WindowInit {
    WindowInit {
        width: state.width as f32,
        height: state.height as f32,
        position: state.x.zip(state.y).map(|(x, y)| (x as f32, y as f32)),
        maximised: state.maximised,
        start_hidden,
    }
}

/// Copies a reported window geometry into the state to save. The size and position are kept
/// while the window is maximised, so that the restored window keeps its normal size.
pub fn apply_geometry(state: &mut WindowState, geometry: WindowGeometry) {
    if !geometry.maximised {
        state.x = geometry.x;
        state.y = geometry.y;
        state.width = geometry.width;
        state.height = geometry.height;
    }
    state.maximised = geometry.maximised;
}

/// Writes the window state from `states` each time it changes, once it has been still for
/// [`SAVE_DELAY`]. Ends when the sender is dropped; the last state is then saved by the caller.
pub async fn save_window_state(path: PathBuf, mut states: watch::Receiver<WindowState>) {
    while states.changed().await.is_ok() {
        loop {
            tokio::select! {
                changed = states.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                () = tokio::time::sleep(SAVE_DELAY) => break,
            }
        }
        let state = states.borrow_and_update().clone();
        let target = path.clone();
        let saved =
            tokio::task::spawn_blocking(move || platform::window::save(&target, &state)).await;
        match saved {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!(%err, "cannot save the window state"),
            Err(err) => tracing::warn!(%err, "the window state save did not finish"),
        }
    }
}

/// The host events a launch forwarded by a second instance asks for: its deep links, then the
/// window shown unless the launch was `--hidden`.
pub fn forwarded_events(args: ForwardedArgs) -> Vec<HostEvent> {
    let mut events = Vec::new();
    if !args.deep_links.is_empty() {
        events.push(HostEvent::DeepLinks(args.deep_links));
    }
    if !args.hidden {
        events.push(HostEvent::ShowWindow);
    }
    events
}

/// Sends the launches a second instance forwards to the UI, until the instance ends.
/// Needs the tokio runtime of the binary.
pub fn forward_launches(
    mut incoming: mpsc::UnboundedReceiver<ForwardedArgs>,
    events: mpsc::UnboundedSender<HostEvent>,
) {
    tokio::spawn(async move {
        while let Some(args) = incoming.recv().await {
            for event in forwarded_events(args) {
                if events.send(event).is_err() {
                    return;
                }
            }
        }
    });
}

/// The unread callback: each report is handed to one blocking worker, so the desktop receives
/// them in order and the UI thread never waits for the desktop.
/// The tray, once it is shown, gets the same state (see [`TrayHolder`]).
pub fn unread_reporter(
    runtime: &Handle,
    tray: Arc<TrayHolder>,
) -> Arc<dyn Fn(u32, bool) + Send + Sync> {
    let badge = platform_badge();
    let (tx, rx) = std_mpsc::channel::<Badge>();
    // The worker ends when the sender is dropped, when the app closes.
    let _worker = runtime.spawn_blocking(move || {
        for state in rx {
            if let Err(err) = badge.set(state) {
                tracing::warn!(%err, "cannot update the unread badge");
            }
            tray.set_unread(TrayState::from_badge(state));
        }
    });
    Arc::new(move |count, highlight| {
        // Fails only once the worker has ended, which is when the app is closing.
        let _ = tx.send(Badge { count, highlight });
    })
}

/// The desktop notification callback: each notification is handed to one blocking worker, which
/// shows it, so the UI thread never waits for the desktop. A click on a notification sends its
/// account, room and event to the UI as [`HostEvent::OpenRoom`].
pub fn notification_reporter(
    runtime: &Handle,
    events: mpsc::UnboundedSender<HostEvent>,
) -> Arc<dyn Fn(HostNotification) + Send + Sync> {
    let (tx, rx) = std_mpsc::channel::<HostNotification>();
    // The worker ends when the sender is dropped, when the app closes.
    let _worker = runtime.spawn_blocking(move || {
        let notifier = DesktopNotifier::new(move |payload| {
            let _ = events.send(open_room_event(&payload));
        });
        for host in rx {
            if let Err(err) = notifier.show(&platform_notification(host)) {
                tracing::warn!(%err, "cannot show the desktop notification");
            }
        }
    });
    Arc::new(move |notification| {
        // Fails only once the worker has ended, which is when the app is closing.
        let _ = tx.send(notification);
    })
}

/// The platform notification of a host request: the account it names (label and user id), each
/// left out when empty (no account signed in).
pub fn platform_notification(host: HostNotification) -> Notification {
    let non_empty = |value: String| (!value.is_empty()).then_some(value);
    Notification {
        room_id: host.room_id,
        room_name: host.room_name,
        sender_name: host.sender_name,
        body: host.body,
        avatar_path: None,
        silent: host.silent,
        account_label: non_empty(host.account),
        account_id: non_empty(host.account_id),
        event_id: host.event_id,
    }
}

/// The host event of a notification click: its payload names the account, the room and the event
/// (see `platform::notifications::click_payload`).
pub fn open_room_event(payload: &str) -> HostEvent {
    let target = parse_click_payload(payload);
    HostEvent::OpenRoom {
        account: target.account_id,
        room: target.room_id,
        event: target.event_id,
    }
}

/// The cores the app runs, one per account. Each entry keeps its handle, which holds the core's
/// command channel open until the core is drained, and its shutdown.
pub struct CoreRegistry {
    cores: Mutex<Vec<(CoreHandle, CoreShutdown)>>,
    runtime: Handle,
}

impl CoreRegistry {
    /// An empty registry. The stopped cores are drained on `runtime`.
    pub fn new(runtime: Handle) -> Self {
        Self {
            cores: Mutex::new(Vec::new()),
            runtime,
        }
    }

    /// The runtime the cores run on.
    pub fn runtime(&self) -> &Handle {
        &self.runtime
    }

    /// Keeps a started core until it is stopped or drained at exit.
    pub fn register(&self, core: CoreHandle, shutdown: CoreShutdown) {
        self.lock().push((core, shutdown));
    }

    /// Forgets `core` and drains it in the background: the returned task ends once it is drained.
    /// `None` when the registry does not hold `core` (it is not drained again).
    pub fn stop(&self, core: &CoreHandle) -> Option<JoinHandle<()>> {
        let (held, shutdown) = {
            let mut cores = self.lock();
            let at = cores.iter().position(|(held, _)| same_core(held, core))?;
            cores.remove(at)
        };
        // The handle moves into the task: the command channel stays open until the drain is done.
        Some(self.runtime.spawn(async move {
            let _keep = held;
            shutdown.drain(DRAIN).await;
        }))
    }

    /// Drains every core still held, all at once, each for at most [`DRAIN`]. Used at exit.
    pub async fn drain_all(&self) {
        let cores = std::mem::take(&mut *self.lock());
        let mut drains = JoinSet::new();
        for (held, shutdown) in cores {
            drains.spawn(async move {
                let _keep = held;
                shutdown.drain(DRAIN).await;
            });
        }
        while drains.join_next().await.is_some() {}
    }

    /// How many cores are held.
    #[cfg(test)]
    fn held(&self) -> usize {
        self.lock().len()
    }

    /// The list, even when a panic poisoned its lock: it holds no invariant a panic could break.
    fn lock(&self) -> MutexGuard<'_, Vec<(CoreHandle, CoreShutdown)>> {
        self.cores.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether two handles are of one core: clones of a handle share its video channel.
fn same_core(a: &CoreHandle, b: &CoreHandle) -> bool {
    a.video_frames().same_channel(&b.video_frames())
}

/// Starts one core on `slot`, with the config every core of the app shares, and sets the camera
/// and screen sources of this build on it. Needs the runtime to be entered.
pub fn start_core(template: &CoreConfig, slot: AccountSlot) -> (CoreHandle, CoreShutdown) {
    let config = CoreConfig {
        account: slot,
        ..template.clone()
    };
    let (core, shutdown) = Core::start_with_shutdown(config);
    #[cfg(feature = "camera")]
    core.set_camera_source(Arc::new(platform::devices::NokhwaCamera));
    #[cfg(feature = "screen-capture")]
    core.set_screen_source(Arc::new(platform::devices::XcapScreen));
    (core, shutdown)
}

/// The Host's accounts: `start` builds and registers a core for the account the app asks for,
/// `stop` drains one core in the background.
pub fn accounts_port(registry: Arc<CoreRegistry>, template: CoreConfig) -> AccountsPort {
    let stopping = Arc::clone(&registry);
    AccountsPort {
        start: Arc::new(move |req| {
            let _enter = registry.runtime().enter();
            let slot = match req {
                AccountSlotReq::Saved(id) => AccountSlot::Saved(id),
                AccountSlotReq::Fresh => AccountSlot::Fresh,
            };
            let (core, shutdown) = start_core(&template, slot);
            registry.register(core.clone(), shutdown);
            core
        }),
        stop: Arc::new(move |core| {
            let _ = stopping.stop(&core);
        }),
    }
}

/// The unread badge of this platform: the launcher entry (Linux).
#[cfg(target_os = "linux")]
fn platform_badge() -> Box<dyn UnreadBadge> {
    Box::new(Deduplicating::new(LauncherBadge::new(brand::APP_ID)))
}

/// The unread badge of this platform: the Dock tile label (macOS), set on the main thread.
#[cfg(target_os = "macos")]
fn platform_badge() -> Box<dyn UnreadBadge> {
    Box::new(Deduplicating::new(DockBadge::new()))
}

/// The unread badge of this platform: the taskbar overlay of the main window (Windows).
#[cfg(target_os = "windows")]
fn platform_badge() -> Box<dyn UnreadBadge> {
    Box::new(Deduplicating::new(TaskbarBadge::for_main_window()))
}

/// The unread badge of this platform: none on other systems.
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn platform_badge() -> Box<dyn UnreadBadge> {
    Box::new(NoopBadge)
}

/// The name that keeps the app lock of a launch with other directories apart: all of them share one
/// keyring. `None` for the default directories.
pub fn lock_profile(cli: &platform::cli::CliArgs) -> Option<String> {
    cli.profile_dir
        .as_ref()
        .map(|dir| {
            let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.clone());
            format!("dir:{}", dir.display())
        })
        .or_else(|| cli.profile.clone())
}

/// Asks for the erase of every account (the forgotten passcode).
pub type EraseAccounts = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// The app lock over `secrets`, and what asks for the erase of every account. An erase the last run
/// asked for is done first: call it before any core starts.
pub fn app_lock(
    data_dir: &Path,
    cache_dir: &Path,
    secrets: &Arc<dyn SecretStore>,
    profile: Option<&str>,
) -> (Arc<dyn AppLock>, EraseAccounts) {
    let lock = SecretAppLock::new(Arc::clone(secrets), data_dir.to_owned(), profile, {
        let (data_dir, secrets) = (data_dir.to_owned(), Arc::clone(secrets));
        move || lattice_core::session::has_saved_session(&data_dir, secrets.as_ref())
    });
    lattice_core::session::finish_erase_all(data_dir, cache_dir, secrets.as_ref(), || {
        // A file of the lock may stay without a lock: the user can sign in then, so the erase must
        // not run again.
        lock.forget().is_ok() || matches!(lock.load(), LockLoad::Off)
    });
    let data_dir = data_dir.to_owned();
    let erase = {
        let (data_dir, secrets) = (data_dir.clone(), Arc::clone(secrets));
        move || {
            lattice_core::session::request_erase_all(&data_dir, secrets.as_ref())
                .map_err(|err| err.to_string())
        }
    };
    let lock = ErasingLock::new(Arc::new(lock), data_dir, Arc::clone(secrets));
    (Arc::new(lock), Arc::new(erase))
}

/// The tray event a host event stands for.
fn tray_host_event(event: TrayEvent) -> HostEvent {
    match event {
        TrayEvent::ToggleWindow => HostEvent::ToggleWindow,
        TrayEvent::ShowWindow => HostEvent::ShowWindow,
        TrayEvent::Lock => HostEvent::Lock,
        TrayEvent::Quit => HostEvent::Quit,
    }
}

/// Routes the menu events of the platform to the UI: the menu bar's Quit (macOS) and the tray's
/// own events. Call it once at start, before any tray is made, so the menu bar works without a
/// tray icon.
#[cfg(all(
    feature = "tray",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub fn route_menu_events(events: mpsc::UnboundedSender<HostEvent>) {
    use platform::menu::{MenuAction, MenuCallback};

    let on_tray = tray_callback(events.clone());
    // The other menu actions (zoom, fullscreen, settings) come with the menu bar (macOS).
    let on_menu: MenuCallback = Arc::new(move |action| {
        if action == MenuAction::Quit {
            let _ = events.send(HostEvent::Quit);
        }
    });
    platform::menu::install_event_handlers(on_menu, on_tray);
}

/// Routes the menu events of this build: there are none without a tray.
#[cfg(not(all(
    feature = "tray",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
)))]
pub fn route_menu_events(_events: mpsc::UnboundedSender<HostEvent>) {}

/// The callback of the tray's own events: a click on the icon or a menu item.
#[cfg(all(
    feature = "tray",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
fn tray_callback(events: mpsc::UnboundedSender<HostEvent>) -> platform::tray::TrayCallback {
    Arc::new(move |event| {
        let _ = events.send(tray_host_event(event));
    })
}

/// Makes the tray icon, which shows as soon as it is made. Call it only when the setting shows the
/// icon (see [`TrayHolder`]). `None` when the platform cannot make one: closing the window then
/// quits. Call it on the thread that will run the event loop (Windows needs it).
#[cfg(all(
    feature = "tray",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub fn start_tray(events: mpsc::UnboundedSender<HostEvent>) -> Option<Arc<dyn Tray>> {
    use platform::tray::TrayLabels;
    #[cfg(target_os = "linux")]
    use platform::tray::linux::LinuxTray as OsTray;
    #[cfg(target_os = "macos")]
    use platform::tray::macos::MacTray as OsTray;
    #[cfg(target_os = "windows")]
    use platform::tray::windows::WindowsTray as OsTray;

    // The language of the start: a change of it shows at the next one.
    let labels = TrayLabels {
        toggle: ui::t!("w11-lock-tray-toggle"),
        lock: ui::t!("w11-lock-tray-lock"),
        quit: ui::t!("w11-lock-tray-quit"),
    };
    match OsTray::new(tray_callback(events), labels) {
        Ok(tray) => Some(Arc::new(tray)),
        Err(err) => {
            tracing::warn!(%err, "no tray icon: closing the window quits");
            None
        }
    }
}

/// Makes the tray icon. This build or OS has none: closing the window quits.
#[cfg(not(all(
    feature = "tray",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
)))]
pub fn start_tray(_events: mpsc::UnboundedSender<HostEvent>) -> Option<Arc<dyn Tray>> {
    None
}

/// Whether this build and desktop can make a tray icon. It checks without making one, so a setting
/// that hides the icon shows none. Linux needs a tray host on the session bus; macOS and Windows
/// always have a tray area (a tray that fails to start is logged when it is made).
#[cfg(all(feature = "tray", target_os = "linux"))]
pub fn tray_supported() -> bool {
    platform::tray::linux::host_available()
}

/// Whether this build and desktop can make a tray icon: macOS and Windows always have a tray area.
#[cfg(all(feature = "tray", any(target_os = "macos", target_os = "windows")))]
pub fn tray_supported() -> bool {
    true
}

/// Whether this build and desktop can make a tray icon: none in this build.
#[cfg(not(all(
    feature = "tray",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
)))]
pub fn tray_supported() -> bool {
    false
}

/// The tray icon, made the first time the setting shows it. The unread reporter and the visibility
/// callback share it, so the unread state is applied whichever comes first. A setting that hides
/// the icon from the start makes none, so no icon flashes at start.
pub struct TrayHolder {
    /// Makes the tray; `None` when the platform cannot make one.
    make: Box<dyn Fn() -> Option<Arc<dyn Tray>> + Send + Sync>,
    shown: Mutex<TrayShown>,
}

/// What a [`TrayHolder`] has: the tray once it is made, and the last unread state, which the tray
/// gets when it is made.
#[derive(Default)]
struct TrayShown {
    tray: Option<Arc<dyn Tray>>,
    unread: Option<TrayState>,
}

impl TrayHolder {
    /// A holder whose tray is made by `make` on the first show.
    pub fn new(
        make: impl Fn() -> Option<Arc<dyn Tray>> + Send + Sync + 'static,
    ) -> Arc<TrayHolder> {
        Arc::new(TrayHolder {
            make: Box::new(make),
            shown: Mutex::new(TrayShown::default()),
        })
    }

    fn lock(&self) -> MutexGuard<'_, TrayShown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records the unread state, and sets it on the tray when there is one.
    pub fn set_unread(&self, state: TrayState) {
        let mut shown = self.lock();
        shown.unread = Some(state);
        if let Some(tray) = &shown.tray
            && let Err(err) = tray.set_state(state, brand::APP_NAME)
        {
            tracing::warn!(%err, "cannot update the tray icon");
        }
    }

    /// Shows or hides the tray icon. The first show makes the tray; a hide before it makes nothing.
    /// Hiding keeps the tray, since a process has one tray and it is only hidden.
    pub fn set_visible(&self, visible: bool) {
        let mut shown = self.lock();
        if shown.tray.is_none() {
            if !visible {
                return;
            }
            let Some(tray) = (self.make)() else {
                return;
            };
            if let Some(state) = shown.unread
                && let Err(err) = tray.set_state(state, brand::APP_NAME)
            {
                tracing::warn!(%err, "cannot update the tray icon");
            }
            shown.tray = Some(tray);
        }
        if let Some(tray) = &shown.tray
            && let Err(err) = tray.set_visible(visible)
        {
            tracing::warn!(%err, "cannot show or hide the tray icon");
        }
    }
}

/// The login entry of this profile, as the Host reads and sets it. `profile` is the profile of the
/// login launch. With `in_profile_dir` (`--profile-dir`) there is no entry: the login launch could
/// not find that directory, so the state is `Unsupported` and a change fails. Without a mechanism
/// on this system it is the same, with a warning.
pub fn autostart(profile: Option<&str>, in_profile_dir: bool) -> (ReadAutostart, WriteAutostart) {
    let entry = if in_profile_dir {
        Err(AutostartError::Unsupported)
    } else {
        SystemAutostart::new(profile)
    };
    match entry {
        Ok(entry) => {
            let entry = Arc::new(entry);
            let reader = Arc::clone(&entry);
            (
                Arc::new(move || autostart_state(reader.is_enabled())),
                Arc::new(move |enabled: bool| {
                    entry.set_enabled(enabled).map_err(|err| err.to_string())
                }),
            )
        }
        Err(err) => {
            tracing::warn!(%err, "autostart is not available");
            let message = err.to_string();
            (
                Arc::new(|| -> Result<AutostartState, String> { Ok(AutostartState::Unsupported) }),
                Arc::new(move |_enabled: bool| Err(message.clone())),
            )
        }
    }
}

/// The state the Host reports for an `is_enabled` answer: the state, or the OS message when the
/// entry cannot be read.
fn autostart_state(read: Result<bool, AutostartError>) -> Result<AutostartState, String> {
    match read {
        Ok(true) => Ok(AutostartState::Enabled),
        Ok(false) => Ok(AutostartState::Disabled),
        Err(AutostartError::Unsupported) => Ok(AutostartState::Unsupported),
        Err(AutostartError::Os(message)) => Err(message),
    }
}

/// The callback the spell check runs once its dictionaries are loaded: tells the UI, which checks
/// the composers again.
pub fn spell_ready(events: mpsc::UnboundedSender<HostEvent>) -> impl FnOnce() + Send + 'static {
    move || {
        let _ = events.send(HostEvent::SpellCheckReady);
    }
}

/// The Host's list of the spell check dictionaries: those installed, and those loaded now.
/// Blocking (it scans the dictionary folders).
pub fn spell_languages(spell: SpellService) -> Arc<dyn Fn() -> SpellLanguages + Send + Sync> {
    Arc::new(move || SpellLanguages {
        available: spell.available(),
        active: spell.active(),
    })
}

/// The Host's spell check settings: loads the dictionaries in the background (or drops them), then
/// the UI is told with [`HostEvent::SpellCheckReady`].
pub fn configure_spell_check(
    spell: SpellService,
    events: mpsc::UnboundedSender<HostEvent>,
) -> Arc<dyn Fn(bool, Option<Vec<String>>) + Send + Sync> {
    Arc::new(move |enabled: bool, languages: Option<Vec<String>>| {
        spell.configure(enabled, languages, spell_ready(events.clone()));
    })
}

/// The Host's spell checker: the misspelled words of a text, from the loaded dictionaries.
pub fn spell_checker(spell: SpellService) -> Arc<SpellChecker> {
    Arc::new(move |text: &str| spell.check(text))
}

/// The Host's spell suggester: up to `limit` replacements for a misspelled word.
pub fn spell_suggester(spell: SpellService) -> Arc<SpellSuggester> {
    Arc::new(move |word: &str, limit: usize| spell.suggest(word, limit))
}

/// Shows or hides the tray icon, making it on the first show (see [`TrayHolder::set_visible`]).
pub fn tray_visibility(tray: Arc<TrayHolder>) -> Arc<dyn Fn(bool) + Send + Sync> {
    Arc::new(move |visible: bool| tray.set_visible(visible))
}

/// The clipboard image reader: the system clipboard, read when the UI asks.
pub fn clipboard_reader() -> Arc<dyn Fn() -> Option<ClipboardImage> + Send + Sync> {
    let clipboard = SystemClipboard::new();
    Arc::new(move || match clipboard.get_image() {
        Ok(Some(image)) => to_host_image(image),
        Ok(None) => None,
        Err(err) => {
            tracing::warn!(%err, "cannot read the clipboard image");
            None
        }
    })
}

/// The clipboard image writer: the system clipboard, written when the UI asks.
pub fn clipboard_writer() -> Arc<dyn Fn(ClipboardImage) -> Result<(), String> + Send + Sync> {
    let clipboard = SystemClipboard::new();
    Arc::new(move |image| {
        let image = platform::clipboard::ClipboardImage {
            width: image.width as usize,
            height: image.height as usize,
            rgba: image.rgba,
        };
        clipboard.set_image(&image).map_err(|err| err.to_string())
    })
}

/// The Host's listing of the microphones, speakers or cameras, from the OS. Blocking: it asks the
/// OS, the UI calls it off the UI thread. The devices come in the order of
/// [`devices::sorted`].
pub fn media_devices() -> Arc<dyn Fn(MediaKind) -> MediaList + Send + Sync> {
    let system = SystemDevices;
    Arc::new(move |kind| {
        let kind = match kind {
            MediaKind::Microphone => devices::MediaKind::Microphone,
            MediaKind::Speaker => devices::MediaKind::Speaker,
            MediaKind::Camera => devices::MediaKind::Camera,
        };
        match system.list(kind) {
            Ok(list) => MediaList::Listed(
                list.into_iter()
                    .map(|device| MediaDevice {
                        id: device.id,
                        name: device.name,
                        is_default: device.is_default,
                    })
                    .collect(),
            ),
            Err(DevicesError::Unsupported) => MediaList::Unsupported,
            Err(DevicesError::Os(message)) => MediaList::Failed(message),
        }
    })
}

/// The Host's device position: the OS is asked once per call, on a blocking thread, and the answer
/// may take up to [`platform::geolocation::TIMEOUT`]. Only the error kind is logged, never the
/// coordinates.
pub fn current_position()
-> Arc<dyn Fn() -> DialogFuture<Result<GeoPosition, PositionError>> + Send + Sync> {
    Arc::new(|| -> DialogFuture<Result<GeoPosition, PositionError>> {
        Box::pin(async {
            let answer = tokio::task::spawn_blocking(|| {
                platform::geolocation::current_position(platform::geolocation::TIMEOUT)
            })
            .await;
            match answer {
                Ok(Ok(position)) => Ok(GeoPosition {
                    latitude: position.latitude,
                    longitude: position.longitude,
                    accuracy_m: position.accuracy_m,
                }),
                Ok(Err(err)) => {
                    let kind = position_error(err);
                    tracing::info!(?kind, "no device position");
                    Err(kind)
                }
                Err(_) => {
                    tracing::info!("no device position: the lookup thread failed");
                    Err(PositionError::Unavailable)
                }
            }
        })
    })
}

/// The UI's error kind of a platform position error. A position the OS reports as not a place on
/// the Earth counts as unavailable.
fn position_error(err: platform::geolocation::GeoError) -> PositionError {
    use platform::geolocation::GeoError;
    match err {
        GeoError::Unsupported => PositionError::Unsupported,
        GeoError::Denied => PositionError::Denied,
        GeoError::Timeout => PositionError::Timeout,
        GeoError::Unavailable(_) | GeoError::Invalid => PositionError::Unavailable,
    }
}

/// The Host's bug report upload: the recent logs of `log_dir` with the text and the ids of the
/// report, sent to `endpoint` (the validated bug report URL, `None` when none is configured)
/// through the device proxy. The logs are read on a blocking thread. The errors carry no URL, no
/// text and no logs.
pub fn rageshake(
    endpoint: Option<String>,
    log_dir: PathBuf,
    proxy: Option<String>,
) -> Arc<dyn Fn(RageshakeReport) -> DialogFuture<Result<(), String>> + Send + Sync> {
    Arc::new(
        move |report: RageshakeReport| -> DialogFuture<Result<(), String>> {
            let endpoint = endpoint.clone();
            let log_dir = log_dir.clone();
            let proxy = proxy.clone();
            Box::pin(async move {
                let Some(endpoint) = endpoint else {
                    return Err("no bug report server".to_owned());
                };
                let endpoint = platform::rageshake::check_endpoint(&endpoint)
                    .map_err(|err| err.to_string())?;
                let logs = tokio::task::spawn_blocking(move || {
                    platform::rageshake::collect_logs(&log_dir, platform::rageshake::MAX_LOG_BYTES)
                })
                .await
                .map_err(|err| err.to_string())?
                .map_err(|err| err.to_string())?;
                let client =
                    platform::rageshake::client(proxy.as_deref()).map_err(|err| err.to_string())?;
                let report = platform::rageshake::Report {
                    description: report.text,
                    user_id: report.user_id,
                    device_id: report.device_id,
                    labels: Vec::new(),
                    send_logs: true,
                };
                platform::rageshake::submit(&client, &endpoint, &report, logs)
                    .await
                    .map(|_| ())
                    .map_err(|err| err.to_string())
            })
        },
    )
}

/// The Host's update hooks, and whether this install updates itself.
pub struct UpdateHooks {
    /// Whether this install updates itself: the Help tab shows the Updates section only then.
    pub enabled: bool,
    /// Asks the update manifest for a newer version.
    pub check: Arc<CheckUpdateFn>,
    /// Downloads, verifies and installs the offered version.
    pub install: Arc<InstallUpdateFn>,
    /// Set once an update is installed: `main` starts the new version after the shutdown.
    #[cfg(feature = "updater")]
    pub relaunch: Arc<AtomicBool>,
}

/// The update hooks of an install that does not update itself: off, with the Host's no-op hooks.
fn disabled() -> UpdateHooks {
    let host = Host::default();
    UpdateHooks {
        enabled: false,
        check: host.check_update,
        install: host.install_update,
        #[cfg(feature = "updater")]
        relaunch: Arc::new(AtomicBool::new(false)),
    }
}

/// The tile server of the map pictures, from config.json. `None` (no picture) without a template.
/// The template must be https, or http on localhost (the rule of the bug report server), hold the
/// `{z}`, `{x}` and `{y}` placeholders, and carry no credentials. The attribution is kept as
/// written: a missing or blank one turns the pictures off too, as the tile server asks for it. A
/// setting that is not usable is logged without its text, since the template may hold a key.
pub fn map_tiles(url: Option<String>, attribution: Option<String>) -> Option<MapTiles> {
    let url = url?;
    let scheme_ok = platform::rageshake::check_endpoint(&url)
        .is_ok_and(|parsed| parsed.username().is_empty() && parsed.password().is_none());
    let placeholders_ok = ["{z}", "{x}", "{y}"]
        .iter()
        .all(|placeholder| url.contains(placeholder));
    let attribution = attribution.filter(|text| !text.trim().is_empty());
    let Some(attribution) = attribution.filter(|_| scheme_ok && placeholders_ok) else {
        tracing::warn!(
            "map pictures are off: the tile server must be an https URL (http only for localhost), without credentials, with the z, x and y placeholders, and with an attribution"
        );
        return None;
    };
    Some(MapTiles {
        url_template: url,
        attribution,
    })
}

/// The update hooks for the manifest and key of config.json, which override the build's. Off
/// without a key, and when this copy may not update itself (a package manager or a sandbox updates
/// it). The proxy is the device's, as for the bug reports. Nothing is logged without a key.
#[cfg(not(feature = "updater"))]
pub fn updater(
    _manifest_url: Option<String>,
    _pubkey: Option<String>,
    _proxy: Option<String>,
) -> UpdateHooks {
    disabled()
}

/// The update hooks for the manifest and key of config.json, which override the build's (release
/// builds bake in the key and the manifest of the GitHub releases, so they need no config). Off
/// without a key, and when this copy may not update itself (a package manager or a sandbox updates
/// it). The proxy is the device's, as for the bug reports. Nothing is logged without a key.
#[cfg(feature = "updater")]
pub fn updater(
    manifest_url: Option<String>,
    pubkey: Option<String>,
    proxy: Option<String>,
) -> UpdateHooks {
    let config = match platform::updater::config(manifest_url.as_deref(), pubkey.as_deref()) {
        Ok(Some(config)) => config,
        Ok(None) => return disabled(),
        Err(err) => {
            tracing::warn!(%err, "updates are off");
            return disabled();
        }
    };
    let availability = platform::updater::availability();
    if availability != platform::updater::Availability::Allowed {
        tracing::info!(?availability, "updates are managed elsewhere");
        return disabled();
    }
    match enabled_hooks(config, proxy.as_deref()) {
        Ok(hooks) => hooks,
        Err(err) => {
            tracing::warn!(%err, "updates are off");
            disabled()
        }
    }
}

/// The hooks of an install that may update itself: the manifest client, the offer of the last
/// check (what the install takes), and the relaunch flag.
#[cfg(feature = "updater")]
fn enabled_hooks(
    config: platform::updater::UpdaterConfig,
    proxy: Option<&str>,
) -> Result<UpdateHooks, platform::updater::UpdateError> {
    let client = platform::updater::client(proxy)?;
    let offer: Arc<Mutex<Option<platform::updater::UpdateInfo>>> = Arc::new(Mutex::new(None));
    let relaunch = Arc::new(AtomicBool::new(false));

    let check_offer = Arc::clone(&offer);
    let check = Arc::new(
        move || -> DialogFuture<Result<Option<UpdateOffer>, String>> {
            let client = client.clone();
            let config = config.clone();
            let offer = Arc::clone(&check_offer);
            Box::pin(async move {
                let found = platform::updater::check(&client, &config, env!("CARGO_PKG_VERSION"))
                    .await
                    .map_err(|err| err.to_string())?;
                let answer = found.as_ref().map(|info| UpdateOffer {
                    version: info.version.clone(),
                    notes: info.notes.clone(),
                });
                store_offer(&offer, found)?;
                Ok(answer)
            })
        },
    );

    let install_relaunch = Arc::clone(&relaunch);
    let install = Arc::new(move |version: String| -> DialogFuture<Result<(), String>> {
        Box::pin(run_install(
            Arc::clone(&offer),
            Arc::clone(&install_relaunch),
            version,
        ))
    });

    Ok(UpdateHooks {
        enabled: true,
        check,
        install,
        relaunch,
    })
}

/// Keeps `found` as the offer of the last check: an absent offer clears the stored one.
#[cfg(feature = "updater")]
fn store_offer(
    offer: &Mutex<Option<platform::updater::UpdateInfo>>,
    found: Option<platform::updater::UpdateInfo>,
) -> Result<(), String> {
    let mut stored = offer
        .lock()
        .map_err(|_| "the update state is unavailable".to_owned())?;
    *stored = found;
    Ok(())
}

/// The stored offer of `version`, a copy for the download. Any other version is refused.
#[cfg(feature = "updater")]
fn offered_info(
    offer: &Mutex<Option<platform::updater::UpdateInfo>>,
    version: &str,
) -> Result<platform::updater::UpdateInfo, String> {
    let stored = offer
        .lock()
        .map_err(|_| "the update state is unavailable".to_owned())?;
    match stored.as_ref() {
        Some(info) if info.version == version => Ok(info.clone()),
        _ => Err("no such update".to_owned()),
    }
}

/// Downloads and installs the offer of `version` on a blocking thread, then sets the relaunch
/// flag. A failed signature or install leaves the flag unset.
#[cfg(feature = "updater")]
async fn run_install(
    offer: Arc<Mutex<Option<platform::updater::UpdateInfo>>>,
    relaunch: Arc<AtomicBool>,
    version: String,
) -> Result<(), String> {
    let info = offered_info(&offer, &version)?;
    tokio::task::spawn_blocking(move || {
        platform::updater::download_and_install(&info, |done, total| {
            tracing::debug!(done, ?total, "update download");
        })
    })
    .await
    .map_err(|err| err.to_string())?
    .map_err(|err| err.to_string())?;
    relaunch.store(true, Ordering::SeqCst);
    Ok(())
}

/// Converts a platform clipboard image to the UI one. `None` when a size does not fit `u32`.
fn to_host_image(image: platform::clipboard::ClipboardImage) -> Option<ClipboardImage> {
    Some(ClipboardImage {
        width: u32::try_from(image.width).ok()?,
        height: u32::try_from(image.height).ok()?,
        rgba: image.rgba,
    })
}

/// Writes or removes the app menu entry ([`platform::desktop_entry`]) on a background thread, in
/// the order asked; a burst of changes applies only the last one. Does nothing when this run needs
/// no entry (`supported` is `false`: other OS, or installed by a package).
pub fn app_menu_entry(supported: bool) -> Arc<dyn Fn(bool) + Send + Sync> {
    if !supported {
        // Installed by a package: an entry an earlier raw run wrote would shadow its entry.
        let _ = std::thread::Builder::new()
            .name("lattice-desktop-entry".to_owned())
            .spawn(|| match platform::desktop_entry::remove_stale() {
                Ok(outcome) => tracing::debug!(?outcome, "stale app menu entry"),
                Err(err) => tracing::warn!(%err, "cannot remove a stale app menu entry"),
            });
        return Arc::new(|_| {});
    }
    let (tx, rx) = std_mpsc::channel::<bool>();
    let spawned = std::thread::Builder::new()
        .name("lattice-desktop-entry".to_owned())
        .spawn(move || {
            while let Ok(mut enabled) = rx.recv() {
                while let Ok(later) = rx.try_recv() {
                    enabled = later;
                }
                match platform::desktop_entry::sync(enabled) {
                    Ok(outcome) => tracing::debug!(?outcome, enabled, "app menu entry"),
                    Err(err) => tracing::warn!(%err, enabled, "cannot update the app menu entry"),
                }
            }
        });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot start the app menu entry thread");
        return Arc::new(|_| {});
    }
    let tx = Mutex::new(tx);
    Arc::new(move |enabled| {
        let _ = tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(enabled);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::{Command, RequestId, SettingsCmd};
    use platform::tray::{MemoryTray, TrayCall};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A holder whose tray is a [`MemoryTray`], and how many times that tray was made.
    fn holder_with_memory_tray() -> (Arc<TrayHolder>, Arc<MemoryTray>, Arc<AtomicUsize>) {
        let tray = Arc::new(MemoryTray::default());
        let made = Arc::new(AtomicUsize::new(0));
        let holder = {
            let tray = Arc::clone(&tray);
            let made = Arc::clone(&made);
            TrayHolder::new(move || {
                made.fetch_add(1, Ordering::SeqCst);
                Some(tray.clone() as Arc<dyn Tray>)
            })
        };
        (holder, tray, made)
    }

    #[test]
    fn a_tray_hidden_from_the_start_is_never_made() {
        let (holder, tray, made) = holder_with_memory_tray();
        holder.set_visible(false);
        assert_eq!(made.load(Ordering::SeqCst), 0);
        assert!(tray.calls().is_empty());
    }

    #[test]
    fn unread_set_before_the_tray_is_shown_is_applied_on_creation() {
        let (holder, tray, made) = holder_with_memory_tray();
        holder.set_unread(TrayState::Highlight);
        assert_eq!(made.load(Ordering::SeqCst), 0);
        holder.set_visible(true);
        assert_eq!(made.load(Ordering::SeqCst), 1);
        assert_eq!(
            tray.calls(),
            vec![
                TrayCall::SetState {
                    state: TrayState::Highlight,
                    tooltip: brand::APP_NAME.to_owned(),
                },
                TrayCall::SetVisible(true),
            ]
        );
    }

    #[test]
    fn turning_the_tray_on_later_makes_one_tray_and_hides_it_again() {
        let (holder, tray, made) = holder_with_memory_tray();
        holder.set_visible(true);
        holder.set_visible(false);
        holder.set_visible(true);
        assert_eq!(made.load(Ordering::SeqCst), 1);
        assert_eq!(
            tray.calls(),
            vec![
                TrayCall::SetVisible(true),
                TrayCall::SetVisible(false),
                TrayCall::SetVisible(true),
            ]
        );
    }

    #[test]
    fn unread_set_while_the_tray_is_shown_reaches_it() {
        let (holder, tray, _made) = holder_with_memory_tray();
        holder.set_visible(true);
        holder.set_unread(TrayState::Unread);
        assert_eq!(
            tray.calls().last(),
            Some(&TrayCall::SetState {
                state: TrayState::Unread,
                tooltip: brand::APP_NAME.to_owned(),
            })
        );
    }

    #[test]
    fn a_platform_without_a_tray_makes_nothing_and_does_not_fail() {
        let holder = TrayHolder::new(|| None);
        holder.set_unread(TrayState::Unread);
        holder.set_visible(true);
        holder.set_visible(false);
    }

    #[test]
    fn map_tiles_are_off_without_a_template() {
        assert!(map_tiles(None, Some("© Example".to_owned())).is_none());
    }

    #[test]
    fn map_tiles_keep_an_https_template_and_its_attribution() {
        let tiles = map_tiles(
            Some("https://tiles.example.org/{z}/{x}/{y}.png".to_owned()),
            Some("© Example".to_owned()),
        );
        assert_eq!(
            tiles,
            Some(MapTiles {
                url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
                attribution: "© Example".to_owned(),
            })
        );
        let url = "https://tiles.example.org/{z}/{x}/{y}.png";
        assert!(map_tiles(Some(url.to_owned()), None).is_none());
        assert!(map_tiles(Some(url.to_owned()), Some("  ".to_owned())).is_none());
    }

    #[test]
    fn map_tiles_accept_http_only_on_loopback() {
        let template = "/{z}/{x}/{y}.png";
        let credit = Some("© Example".to_owned());
        assert!(
            map_tiles(
                Some(format!("http://localhost:8080{template}")),
                credit.clone()
            )
            .is_some()
        );
        assert!(
            map_tiles(
                Some(format!("http://127.0.0.1:8080{template}")),
                credit.clone()
            )
            .is_some()
        );
        assert!(
            map_tiles(
                Some(format!("http://tiles.example.org{template}")),
                credit.clone()
            )
            .is_none()
        );
        assert!(map_tiles(Some(format!("ftp://tiles.example.org{template}")), credit).is_none());
    }

    #[test]
    fn map_tiles_need_the_three_placeholders() {
        // With an attribution, so only the missing placeholders turn the map off.
        let attribution = || Some("© Example".to_owned());
        assert!(
            map_tiles(
                Some("https://tiles.example.org/{z}/{x}.png".to_owned()),
                attribution()
            )
            .is_none()
        );
        assert!(
            map_tiles(
                Some("https://tiles.example.org/tile.png".to_owned()),
                attribution()
            )
            .is_none()
        );
        assert!(
            map_tiles(
                Some("https://tiles.example.org/{z}/{x}/{y}.png".to_owned()),
                attribution()
            )
            .is_some()
        );
    }

    #[test]
    fn map_tiles_reject_credentials_in_the_url() {
        let url = "https://user:key@tiles.example.org/{z}/{x}/{y}.png";
        assert!(map_tiles(Some(url.to_owned()), None).is_none());
        let user_only = "https://key@tiles.example.org/{z}/{x}/{y}.png";
        assert!(map_tiles(Some(user_only.to_owned()), None).is_none());
    }

    fn state() -> WindowState {
        WindowState {
            x: Some(10),
            y: Some(20),
            width: 1100,
            height: 750,
            maximised: false,
            fullscreen: false,
            zoom: 1.0,
        }
    }

    #[test]
    fn geometry_updates_the_saved_size_and_position() {
        let mut saved = state();
        let geometry = WindowGeometry {
            x: Some(30),
            y: Some(40),
            width: 900,
            height: 600,
            maximised: false,
        };
        apply_geometry(&mut saved, geometry);
        assert_eq!((saved.x, saved.y), (Some(30), Some(40)));
        assert_eq!((saved.width, saved.height), (900, 600));
        assert!(!saved.maximised);
    }

    #[test]
    fn maximised_geometry_keeps_the_normal_size() {
        let mut saved = state();
        let geometry = WindowGeometry {
            x: Some(0),
            y: Some(0),
            width: 1920,
            height: 1080,
            maximised: true,
        };
        apply_geometry(&mut saved, geometry);
        assert_eq!((saved.width, saved.height), (1100, 750));
        assert_eq!((saved.x, saved.y), (Some(10), Some(20)));
        assert!(saved.maximised);
    }

    #[test]
    fn window_init_takes_the_saved_state() {
        let init = window_init(&state(), true);
        assert_eq!(init.width, 1100.0);
        assert_eq!(init.height, 750.0);
        assert_eq!(init.position, Some((10.0, 20.0)));
        assert!(init.start_hidden);
    }

    #[test]
    fn window_init_without_position_lets_the_os_place_the_window() {
        let mut saved = state();
        saved.y = None;
        assert_eq!(window_init(&saved, false).position, None);
    }

    #[test]
    fn forwarded_launch_shows_the_window_and_passes_links() {
        let args = ForwardedArgs {
            deep_links: vec!["matrix:roomid/x".to_owned()],
            hidden: false,
        };
        assert_eq!(
            forwarded_events(args),
            vec![
                HostEvent::DeepLinks(vec!["matrix:roomid/x".to_owned()]),
                HostEvent::ShowWindow,
            ]
        );
    }

    #[test]
    fn forwarded_hidden_launch_keeps_the_window_hidden() {
        let args = ForwardedArgs {
            deep_links: Vec::new(),
            hidden: true,
        };
        assert!(forwarded_events(args).is_empty());
    }

    #[test]
    fn updater_off_without_key_and_url() {
        // Test builds bake in no key (LATTICE_UPDATE_PUBKEY is only set by the release workflow).
        let hooks = updater(None, None, None);
        assert!(!hooks.enabled);
    }

    #[test]
    fn updater_off_with_insecure_url() {
        let hooks = updater(
            Some("http://updates.example.org/latest.json".to_owned()),
            Some("dGVzdA==".to_owned()),
            None,
        );
        assert!(!hooks.enabled);
    }

    #[cfg(feature = "updater")]
    #[tokio::test]
    async fn install_unknown_version_is_error() {
        let offer = Arc::new(Mutex::new(None));
        let relaunch = Arc::new(AtomicBool::new(false));
        let result = run_install(offer, Arc::clone(&relaunch), "9.9.9".to_owned()).await;
        assert_eq!(result, Err("no such update".to_owned()));
        assert!(!relaunch.load(Ordering::SeqCst));
    }

    /// A scratch data dir of this test run, removed by the test that made it.
    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lattice-glue-{}-{name}", std::process::id()))
    }

    fn ping() -> Command {
        Command::Settings(SettingsCmd::Ping {
            request: RequestId::next(),
        })
    }

    /// Whether `core` has stopped taking commands, within a few seconds.
    async fn stopped(core: &CoreHandle) -> bool {
        for _ in 0..300 {
            if core.send(ping()).is_err() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }

    #[tokio::test]
    async fn registry_drains_all_cores() {
        let dir = scratch("drains-all");
        let template = lattice_core::test_util::test_config(&dir);
        let registry = CoreRegistry::new(Handle::current());
        let mut cores = Vec::new();
        for _ in 0..3 {
            let (core, shutdown) = start_core(&template, AccountSlot::Fresh);
            registry.register(core.clone(), shutdown);
            cores.push(core);
        }
        assert_eq!(registry.held(), 3);

        registry.drain_all().await;

        assert_eq!(registry.held(), 0);
        for core in &cores {
            assert!(stopped(core).await);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stop_drains_one_and_forgets_it() {
        let dir = scratch("stop-one");
        let template = lattice_core::test_util::test_config(&dir);
        let registry = CoreRegistry::new(Handle::current());
        let (first, first_shutdown) = start_core(&template, AccountSlot::Fresh);
        let (second, second_shutdown) = start_core(&template, AccountSlot::Fresh);
        registry.register(first.clone(), first_shutdown);
        registry.register(second.clone(), second_shutdown);

        let drained = registry
            .stop(&first)
            .expect("the registry holds the first core");
        drained.await.expect("the drain ends");

        assert!(stopped(&first).await);
        assert!(second.send(ping()).is_ok(), "the other core keeps running");
        assert_eq!(registry.held(), 1);
        assert!(
            registry.stop(&first).is_none(),
            "a stopped core is forgotten"
        );
        registry.drain_all().await;
        assert!(stopped(&second).await);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn click_payload_without_account_opens_the_room_alone() {
        assert_eq!(
            open_room_event("!room:example.org"),
            HostEvent::OpenRoom {
                account: None,
                room: "!room:example.org".to_owned(),
                event: None,
            }
        );
    }

    #[test]
    fn notification_click_round_trips_the_account_and_the_event() {
        let host = HostNotification {
            account: "Work".to_owned(),
            account_id: "@alice:example.org".to_owned(),
            room_id: "!room:example.org".to_owned(),
            event_id: Some("$event:example.org".to_owned()),
            room_name: "Team".to_owned(),
            sender_name: "Bob".to_owned(),
            body: "hi".to_owned(),
            silent: false,
        };
        let note = platform_notification(host);
        assert_eq!(note.account_label.as_deref(), Some("Work"));
        assert_eq!(note.account_id.as_deref(), Some("@alice:example.org"));
        let payload = platform::notifications::click_payload(&note);
        assert_eq!(
            open_room_event(&payload),
            HostEvent::OpenRoom {
                account: Some("@alice:example.org".to_owned()),
                room: "!room:example.org".to_owned(),
                event: Some("$event:example.org".to_owned()),
            }
        );
    }

    #[test]
    fn notification_without_account_names_none() {
        let host = HostNotification {
            account: String::new(),
            account_id: String::new(),
            room_id: "!room:example.org".to_owned(),
            event_id: None,
            room_name: "Team".to_owned(),
            sender_name: "Bob".to_owned(),
            body: "hi".to_owned(),
            silent: true,
        };
        let note = platform_notification(host);
        assert_eq!(note.account_label, None);
        assert_eq!(note.account_id, None);
        assert!(note.silent);
    }
}
