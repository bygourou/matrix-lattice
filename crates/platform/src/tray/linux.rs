//! Tray icon on Linux and the BSDs, through tray-icon's ksni backend: a StatusNotifierItem
//! served over D-Bus (zbus), pure Rust. Implements the [`Tray`] port.
//!
//! No GTK and no libappindicator: the item sends its icon as a pixmap over the bus, so the shell
//! never reads an icon file (GNOME's AppIndicator extension showed "…" when tray-icon's temp
//! files went missing). ksni runs its own D-Bus thread; the menu is read from a muda snapshot.
//!
//! The process has one tray thread, started by the first [`LinuxTray::new`]. It owns the
//! tray-icon and muda objects (not `Send`) and applies the commands sent over a channel. The
//! icon is built there on the first show. Dropping a [`LinuxTray`] hides the icon (passive
//! status) but keeps it, so the next [`LinuxTray::new`] shows it again.
//!
//! A left click on the icon (SNI `Activate`) toggles the window; the menu has the toggle item,
//! Lock, a separator and Quit. Its texts come from the [`TrayLabels`] given to [`LinuxTray::new`];
//! every show applies them. Menu events reach the app through the menu handler of
//! [`crate::menu`], which routes the ids with [`super::event_for_menu_id`].
//!
//! Icon changes are throttled to one every [`MIN_ICON_GAP`], unchanged states are skipped: each
//! change is a D-Bus signal and a pixmap re-read by the shell.
//!
//! [`LinuxTray::new`] fails when no tray host runs ([`host_available`]: no
//! StatusNotifierWatcher on the session bus, as on GNOME without the AppIndicator extension),
//! so the app quits on close instead of hiding a window nothing could bring back.
//!
//! Errors on the tray thread after a call returned are logged, not returned. One tray per
//! process: a second [`LinuxTray::new`] fails while the first one lives.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use core_api::ports::PortError;
use muda::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::icon::{self, IconRgba};
use super::{
    MENU_ID_LOCK, MENU_ID_QUIT, MENU_ID_TOGGLE, Tray, TrayCallback, TrayEvent, TrayLabels,
    TrayState, claim, release,
};

/// Side of the icon in pixels. The panel scales it.
const ICON_SIZE: u32 = 32;
/// How long a caller waits for the tray thread to answer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// The shortest time between two icon changes. Changes in between are merged: only the latest
/// state is shown.
const MIN_ICON_GAP: Duration = Duration::from_secs(2);

/// `true` while a [`LinuxTray`] is alive.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Command channel of the tray thread, set by the first [`LinuxTray::new`].
static TRAY_THREAD: OnceLock<Result<Sender<Command>, PortError>> = OnceLock::new();

/// Callback of the live tray, for click events. tray-icon keeps one global click handler.
static CALLBACK: Mutex<Option<TrayCallback>> = Mutex::new(None);

/// A change to apply on the tray thread.
enum Command {
    /// Shows or hides the icon. `labels`, when given, are applied before the show: the first
    /// show builds the menu with them, a later one renames the existing items. A caller that
    /// waits for the result passes `reply`.
    SetVisible {
        visible: bool,
        labels: Option<TrayLabels>,
        reply: Option<SyncSender<Result<(), PortError>>>,
    },
    SetState {
        state: TrayState,
        tooltip: String,
    },
}

/// The icon with its menu, once built.
struct BuiltTray {
    icon: TrayIcon,
    items: MenuItems,
    /// The state the icon shows.
    shown: TrayState,
    /// The state to show once [`MIN_ICON_GAP`] has passed, with its tooltip.
    pending: Option<(TrayState, String)>,
    /// When the icon last changed.
    changed: Instant,
}

/// The menu items whose texts follow the labels of the latest show.
struct MenuItems {
    toggle: MenuItem,
    lock: MenuItem,
    quit: MenuItem,
}

impl MenuItems {
    /// Sets the texts of the items to `labels`.
    fn set_labels(&self, labels: &TrayLabels) {
        self.toggle.set_text(&labels.toggle);
        self.lock.set_text(&labels.lock);
        self.quit.set_text(&labels.quit);
    }
}

/// Tray icon driven by the tray thread. Created with [`LinuxTray::new`].
pub struct LinuxTray {
    commands: Sender<Command>,
}

impl LinuxTray {
    /// Shows the icon with the menu texts of `labels` and returns once it is shown. Fails when
    /// no tray host runs, when the item cannot be served, or when a tray already exists.
    pub fn new(callback: TrayCallback, labels: TrayLabels) -> Result<LinuxTray, PortError> {
        if !host_available() {
            return Err(PortError::Unavailable(format!(
                "no tray host: {WATCHER} is not on the session bus"
            )));
        }
        claim(&ACTIVE)?;
        *CALLBACK.lock().unwrap_or_else(PoisonError::into_inner) = Some(callback);
        let tray = show(labels);
        if tray.is_err() {
            *CALLBACK.lock().unwrap_or_else(PoisonError::into_inner) = None;
            release(&ACTIVE);
        }
        tray
    }
}

impl Tray for LinuxTray {
    fn set_state(&self, state: TrayState, tooltip: &str) -> Result<(), PortError> {
        send(
            &self.commands,
            Command::SetState {
                state,
                tooltip: tooltip.to_owned(),
            },
        )
    }

    fn set_visible(&self, visible: bool) -> Result<(), PortError> {
        send(
            &self.commands,
            Command::SetVisible {
                visible,
                labels: None,
                reply: None,
            },
        )
    }
}

impl Drop for LinuxTray {
    fn drop(&mut self) {
        // The icon stays on the tray thread for the next LinuxTray: it is hidden, not removed.
        let _ = send(
            &self.commands,
            Command::SetVisible {
                visible: false,
                labels: None,
                reply: None,
            },
        );
        *CALLBACK.lock().unwrap_or_else(PoisonError::into_inner) = None;
        release(&ACTIVE);
    }
}

/// Starts the tray thread if needed, then shows the icon with `labels` and waits for the answer.
fn show(labels: TrayLabels) -> Result<LinuxTray, PortError> {
    let commands = TRAY_THREAD.get_or_init(spawn_tray_thread).clone()?;
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    send(
        &commands,
        Command::SetVisible {
            visible: true,
            labels: Some(labels),
            reply: Some(reply_tx),
        },
    )?;
    let answer = reply_rx
        .recv_timeout(REPLY_TIMEOUT)
        .map_err(|_| PortError::Unavailable("the tray thread did not answer".to_owned()))?;
    answer?;
    Ok(LinuxTray { commands })
}

/// Starts the tray thread and installs the click handler.
fn spawn_tray_thread() -> Result<Sender<Command>, PortError> {
    let (commands, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("lattice-tray".to_owned())
        .spawn(move || run(&receiver))
        .map_err(|err| PortError::Failed(format!("cannot start the tray thread: {err}")))?;
    TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button,
            button_state,
            ..
        } = event
            && let Some(tray_event) = event_for_click(button, button_state)
        {
            let callback = CALLBACK
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(callback) = callback {
                callback(tray_event);
            }
        }
    }));
    Ok(commands)
}

/// Maps a click to the event it sends: ksni reports `Activate` (left click) as a left release.
fn event_for_click(button: MouseButton, state: MouseButtonState) -> Option<TrayEvent> {
    match (button, state) {
        (MouseButton::Left, MouseButtonState::Up) => Some(TrayEvent::ToggleWindow),
        _ => None,
    }
}

/// Queues `command` for the tray thread.
fn send(commands: &Sender<Command>, command: Command) -> Result<(), PortError> {
    commands
        .send(command)
        .map_err(|_| PortError::Unavailable("the tray thread has stopped".to_owned()))
}

/// Body of the tray thread: applies commands, and the pending icon state when its gap is over.
/// Ends when every sender is gone (never in practice: the static keeps one).
fn run(commands: &Receiver<Command>) {
    let mut tray: Option<BuiltTray> = None;
    loop {
        let deadline = tray
            .as_ref()
            .filter(|built| built.pending.is_some())
            .map(|built| MIN_ICON_GAP.saturating_sub(built.changed.elapsed()));
        let command = match deadline {
            Some(wait) => match commands.recv_timeout(wait) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match commands.recv() {
                Ok(command) => Some(command),
                Err(_) => return,
            },
        };
        match command {
            Some(Command::SetVisible {
                visible,
                labels,
                reply,
            }) => {
                let result = set_visible(&mut tray, visible, labels.as_ref());
                match reply {
                    Some(reply) => {
                        let _ = reply.send(result);
                    }
                    None => log_failure(result),
                }
            }
            Some(Command::SetState { state, tooltip }) => {
                if let Some(built) = &mut tray {
                    built.pending = Some((state, tooltip));
                }
            }
            None => {}
        }
        if let Some(built) = &mut tray {
            apply_state(built);
        }
    }
}

/// Shows the pending state of `built` when the icon has not changed for [`MIN_ICON_GAP`]; else
/// keeps it pending. A state equal to the shown one is dropped.
fn apply_state(built: &mut BuiltTray) {
    let Some((state, tooltip)) = built.pending.take() else {
        return;
    };
    if state == built.shown {
        return;
    }
    if built.changed.elapsed() < MIN_ICON_GAP {
        built.pending = Some((state, tooltip));
        return;
    }
    log_failure(update_icon(&built.icon, state, &tooltip));
    built.shown = state;
    built.changed = Instant::now();
}

/// Applies `labels` to the menu of an existing tray, builds the icon on first use, then shows
/// or hides it.
fn set_visible(
    tray: &mut Option<BuiltTray>,
    visible: bool,
    labels: Option<&TrayLabels>,
) -> Result<(), PortError> {
    if let (Some(built), Some(labels)) = (tray.as_ref(), labels) {
        built.items.set_labels(labels);
    }
    if visible && tray.is_none() {
        let labels = labels
            .ok_or_else(|| PortError::Failed("the tray menu has no labels yet".to_owned()))?;
        *tray = Some(build_tray(labels)?);
    }
    match tray {
        Some(built) => built.icon.set_visible(visible).map_err(icon_error),
        None => Ok(()),
    }
}

/// Builds the icon with its menu, using `labels`. Runs on the tray thread.
fn build_tray(labels: &TrayLabels) -> Result<BuiltTray, PortError> {
    let (menu, items) = build_menu(labels)?;
    let icon = TrayIconBuilder::new()
        .with_id(brand::APP_ID)
        .with_menu(Box::new(menu))
        .with_title(brand::APP_NAME)
        .with_tooltip(brand::APP_NAME)
        .with_icon(icon_for(TrayState::Idle)?)
        .build()
        .map_err(|err| PortError::Failed(format!("cannot create the tray icon: {err}")))?;
    Ok(BuiltTray {
        icon,
        items,
        shown: TrayState::Idle,
        pending: None,
        changed: Instant::now(),
    })
}

/// Builds the menu: the toggle and lock items, a separator, the quit item, with the texts of `labels`.
/// Returns the menu and its items, which stay usable after the menu moves into the icon.
fn build_menu(labels: &TrayLabels) -> Result<(Menu, MenuItems), PortError> {
    let menu = Menu::new();
    let toggle = MenuItem::with_id(MENU_ID_TOGGLE, &labels.toggle, true, None);
    let lock = MenuItem::with_id(MENU_ID_LOCK, &labels.lock, true, None);
    let quit = MenuItem::with_id(MENU_ID_QUIT, &labels.quit, true, None);
    let separator = PredefinedMenuItem::separator();
    menu.append(&toggle).map_err(menu_error)?;
    menu.append(&lock).map_err(menu_error)?;
    menu.append(&separator).map_err(menu_error)?;
    menu.append(&quit).map_err(menu_error)?;
    Ok((menu, MenuItems { toggle, lock, quit }))
}

/// Sets the icon for `state` and the tooltip.
fn update_icon(icon: &TrayIcon, state: TrayState, tooltip: &str) -> Result<(), PortError> {
    icon.set_icon(Some(icon_for(state)?)).map_err(icon_error)?;
    icon.set_tooltip(Some(tooltip)).map_err(icon_error)
}

/// Renders the icon for `state` as a tray-icon icon.
fn icon_for(state: TrayState) -> Result<Icon, PortError> {
    let IconRgba {
        width,
        height,
        rgba,
    } = icon::render(state, ICON_SIZE);
    Icon::from_rgba(rgba, width, height)
        .map_err(|err| PortError::Failed(format!("bad tray icon: {err}")))
}

fn log_failure(result: Result<(), PortError>) {
    if let Err(err) = result {
        tracing::warn!(%err, "cannot update the tray icon");
    }
}

fn menu_error(err: muda::Error) -> PortError {
    PortError::Failed(format!("cannot build the tray menu: {err}"))
}

fn icon_error(err: tray_icon::Error) -> PortError {
    PortError::Failed(format!("tray icon error: {err}"))
}

/// Bus name of the StatusNotifierItem registry. A panel that shows tray icons owns it (KDE,
/// XFCE, GNOME with the AppIndicator extension); without it an icon is never shown.
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// Whether a tray host runs: the [`WATCHER`] name has an owner on the session bus. Without
/// one, AppIndicator shows nothing, so a hidden window could not come back: the app then has
/// no tray and closing the window quits.
pub fn host_available() -> bool {
    host_from_probe(watcher_owned())
}

/// Asks the session bus whether [`WATCHER`] has an owner.
fn watcher_owned() -> Result<bool, zbus::Error> {
    let connection = zbus::blocking::Connection::session()?;
    let proxy = zbus::blocking::fdo::DBusProxy::new(&connection)?;
    let name = zbus::names::BusName::try_from(WATCHER)?;
    Ok(proxy.name_has_owner(name)?)
}

/// The answer of the probe; a bus that cannot be asked counts as no host (logged).
fn host_from_probe<E: std::fmt::Display>(probe: Result<bool, E>) -> bool {
    match probe {
        Ok(owned) => owned,
        Err(err) => {
            tracing::debug!(%err, "cannot ask the session bus for a tray host");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_host_follows_the_watcher() {
        assert!(host_from_probe::<zbus::Error>(Ok(true)));
        assert!(!host_from_probe::<zbus::Error>(Ok(false)));
    }

    #[test]
    fn no_session_bus_means_no_tray_host() {
        assert!(!host_from_probe::<zbus::Error>(Err(zbus::Error::Failure(
            "no session bus".to_owned()
        ))));
    }

    #[test]
    fn icon_builds_for_every_state() {
        for state in [TrayState::Idle, TrayState::Unread, TrayState::Highlight] {
            assert!(icon_for(state).is_ok(), "{state:?}");
        }
    }
}
