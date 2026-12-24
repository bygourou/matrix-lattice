//! Tray icon on Linux and the BSDs, through tray-icon's AppIndicator backend (GTK 3).
//! Implements the [`Tray`] port.
//!
//! GTK runs its own main loop, which the iced event loop does not drive, and it may only be
//! initialised on one thread. So the process has one tray thread, started by the first
//! [`LinuxTray::new`]: it calls `gtk::init()` once and runs `gtk::main()` until the process
//! exits. The icon is built there on the first show. Dropping a [`LinuxTray`] hides the icon
//! but keeps it, so the next [`LinuxTray::new`] shows it again. Calls from other threads are
//! sent over a channel and applied on the tray thread by an idle callback. tray-icon and muda
//! objects are not `Send`, so they stay in a thread-local of the tray thread.
//!
//! AppIndicator sends no click events, so the menu is the entry point: the toggle item is its
//! first item. Its texts come from the [`TrayLabels`] given to [`LinuxTray::new`]; every show
//! applies them, so a tray created again gets its new labels even though the menu is kept.
//! Its events reach the app through the menu handler of [`crate::menu`], which routes the ids
//! with [`super::event_for_menu_id`]. The tooltip is dropped on AppIndicator:
//! `set_tooltip` does nothing on the GTK backend.
//!
//! [`LinuxTray::new`] fails when no tray host runs ([`host_available`]: no
//! StatusNotifierWatcher on the session bus, as on GNOME without the AppIndicator extension),
//! so the app quits on close instead of hiding a window nothing could bring back.
//!
//! Errors on the tray thread after a call returned are logged, not returned. When GTK cannot
//! start, the failure is kept and every later [`LinuxTray::new`] returns it, without a second
//! `gtk::init()`. One tray per process: a second [`LinuxTray::new`] fails while the first one
//! lives.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use core_api::ports::PortError;
use gtk::glib;
use muda::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use super::icon::{self, IconRgba};
use super::{
    MENU_ID_QUIT, MENU_ID_TOGGLE, Tray, TrayCallback, TrayLabels, TrayState, claim, release,
};

/// Side of the icon in pixels. The panel scales it.
const ICON_SIZE: u32 = 32;
/// How long a caller waits for the tray thread to start or to answer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// The shortest time between two icon changes. tray-icon writes each icon to a new file and
/// deletes the previous one: when changes come faster than the shell reads them, the shell finds
/// the file gone, fails ("Failed to recognize image format") and shows "…" for good (GNOME
/// AppIndicator). Changes in between are merged: only the latest state is shown.
const MIN_ICON_GAP: Duration = Duration::from_secs(2);

/// `true` while a [`LinuxTray`] is alive.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Command channel of the tray thread. Set by the first [`LinuxTray::new`]: it holds the
/// start-up error when GTK cannot start, and that error is returned on every later call.
static GTK_THREAD: OnceLock<Result<Sender<Command>, PortError>> = OnceLock::new();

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

/// What the tray thread owns.
struct TrayThread {
    /// `None` until the icon is first shown.
    tray: Option<BuiltTray>,
    commands: Receiver<Command>,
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
    /// Whether a timer will apply `pending`.
    timer_armed: bool,
}

/// The menu items whose texts follow the labels of the latest show.
struct MenuItems {
    toggle: MenuItem,
    quit: MenuItem,
}

impl MenuItems {
    /// Sets the texts of the items to `labels`.
    fn set_labels(&self, labels: &TrayLabels) {
        self.toggle.set_text(&labels.toggle);
        self.quit.set_text(&labels.quit);
    }
}

thread_local! {
    /// Set on the tray thread once GTK is up. Empty on every other thread.
    static TRAY: RefCell<Option<TrayThread>> = const { RefCell::new(None) };
}

/// Tray icon driven by the GTK thread. Created with [`LinuxTray::new`].
///
/// The callback is not stored: menu events reach the app through the menu handler of
/// [`crate::menu`], which holds it. AppIndicator sends no other events.
pub struct LinuxTray {
    commands: Sender<Command>,
}

impl LinuxTray {
    /// Shows the icon with the menu texts of `labels` and returns once it is shown. Fails when
    /// GTK cannot start (no display) or when a tray already exists in this process.
    pub fn new(_callback: TrayCallback, labels: TrayLabels) -> Result<LinuxTray, PortError> {
        if !host_available() {
            return Err(PortError::Unavailable(format!(
                "no tray host: {WATCHER} is not on the session bus"
            )));
        }
        claim(&ACTIVE)?;
        let tray = show(labels);
        if tray.is_err() {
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
        release(&ACTIVE);
    }
}

/// Starts GTK if needed, then shows the icon with `labels` and waits for the answer.
fn show(labels: TrayLabels) -> Result<LinuxTray, PortError> {
    let commands = gtk_thread()?;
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

/// Returns the command channel of the tray thread, starting the thread on first use.
fn gtk_thread() -> Result<Sender<Command>, PortError> {
    GTK_THREAD.get_or_init(spawn_gtk_thread).clone()
}

/// Starts the tray thread and waits for GTK to be up.
fn spawn_gtk_thread() -> Result<Sender<Command>, PortError> {
    let (commands, receiver) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("lattice-tray".to_owned())
        .spawn(move || run_gtk(receiver, ready_tx))
        .map_err(|err| PortError::Failed(format!("cannot start the tray thread: {err}")))?;
    let ready = ready_rx
        .recv_timeout(REPLY_TIMEOUT)
        .map_err(|_| PortError::Unavailable("the tray thread did not start".to_owned()))?;
    ready.map(|()| commands)
}

/// Body of the tray thread: initialises GTK, reports readiness, then runs GTK for good.
fn run_gtk(commands: Receiver<Command>, ready: SyncSender<Result<(), PortError>>) {
    if let Err(err) = gtk::init() {
        let _ = ready.send(Err(PortError::Unavailable(format!(
            "GTK is not available: {err}"
        ))));
        return;
    }
    TRAY.with(|cell| {
        *cell.borrow_mut() = Some(TrayThread {
            tray: None,
            commands,
        });
    });
    let _ = ready.send(Ok(()));
    gtk::main();
}

/// Queues `command` for the tray thread and wakes its loop.
fn send(commands: &Sender<Command>, command: Command) -> Result<(), PortError> {
    commands
        .send(command)
        .map_err(|_| PortError::Unavailable("the tray thread has stopped".to_owned()))?;
    glib::idle_add_once(apply_pending);
    Ok(())
}

/// Applies every queued command. Runs on the tray thread, from an idle callback.
fn apply_pending() {
    TRAY.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(thread) = guard.as_mut() else {
            return;
        };
        while let Ok(command) = thread.commands.try_recv() {
            match command {
                Command::SetVisible {
                    visible,
                    labels,
                    reply,
                } => {
                    let result = set_visible(&mut thread.tray, visible, labels.as_ref());
                    match reply {
                        Some(reply) => {
                            let _ = reply.send(result);
                        }
                        None => log_failure(result),
                    }
                }
                Command::SetState { state, tooltip } => {
                    if let Some(built) = &mut thread.tray {
                        built.pending = Some((state, tooltip));
                        apply_state(built);
                    }
                }
            }
        }
    });
}

/// Shows the pending state of `built`: at once when the icon has not changed for
/// [`MIN_ICON_GAP`], else from a timer (one at a time) when the gap is over. A state equal to the
/// shown one changes nothing, so the icon file is not rewritten.
fn apply_state(built: &mut BuiltTray) {
    let Some((state, tooltip)) = built.pending.take() else {
        return;
    };
    if state == built.shown {
        return;
    }
    let wait = MIN_ICON_GAP.saturating_sub(built.changed.elapsed());
    if !wait.is_zero() {
        built.pending = Some((state, tooltip));
        if !built.timer_armed {
            built.timer_armed = true;
            glib::timeout_add_once(wait, apply_pending_state);
        }
        return;
    }
    log_failure(update_icon(&built.icon, state, &tooltip));
    built.shown = state;
    built.changed = Instant::now();
}

/// The timer of [`apply_state`]. Runs on the tray thread.
fn apply_pending_state() {
    TRAY.with(|cell| {
        if let Some(built) = cell
            .borrow_mut()
            .as_mut()
            .and_then(|thread| thread.tray.as_mut())
        {
            built.timer_armed = false;
            apply_state(built);
        }
    });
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

/// Builds the icon with its menu, using `labels`. Runs on the tray thread, after GTK is
/// initialised.
fn build_tray(labels: &TrayLabels) -> Result<BuiltTray, PortError> {
    let (menu, items) = build_menu(labels)?;
    let icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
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
        timer_armed: false,
    })
}

/// Builds the menu: the toggle item, a separator, the quit item, with the texts of `labels`.
/// Returns the menu and its items, which stay usable after the menu moves into the icon.
fn build_menu(labels: &TrayLabels) -> Result<(Menu, MenuItems), PortError> {
    let menu = Menu::new();
    let toggle = MenuItem::with_id(MENU_ID_TOGGLE, &labels.toggle, true, None);
    let quit = MenuItem::with_id(MENU_ID_QUIT, &labels.quit, true, None);
    let separator = PredefinedMenuItem::separator();
    menu.append(&toggle).map_err(menu_error)?;
    menu.append(&separator).map_err(menu_error)?;
    menu.append(&quit).map_err(menu_error)?;
    Ok((menu, MenuItems { toggle, quit }))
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
