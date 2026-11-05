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
//! AppIndicator sends no click events, so the menu is the entry point: "Show/Hide" is its
//! first item. Its events reach the app through the menu handler of [`crate::menu`], which
//! routes the ids with [`super::event_for_menu_id`]. The tooltip is dropped on AppIndicator:
//! `set_tooltip` does nothing on the GTK backend.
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
use std::time::Duration;

use gtk::glib;
use lattice_core::ports::PortError;
use muda::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use super::icon::{self, IconRgba};
use super::{MENU_ID_QUIT, MENU_ID_TOGGLE, Tray, TrayCallback, TrayState, claim, release};

/// Side of the icon in pixels. The panel scales it.
const ICON_SIZE: u32 = 32;
const SHOW_HIDE_LABEL: &str = "Show/Hide";
const QUIT_LABEL: &str = "Quit";
/// How long a caller waits for the tray thread to start or to answer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// `true` while a [`LinuxTray`] is alive.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Command channel of the tray thread. Set by the first [`LinuxTray::new`]: it holds the
/// start-up error when GTK cannot start, and that error is returned on every later call.
static GTK_THREAD: OnceLock<Result<Sender<Command>, PortError>> = OnceLock::new();

/// A change to apply on the tray thread.
enum Command {
    /// Shows or hides the icon. A caller that waits for the result passes `reply`.
    SetVisible {
        visible: bool,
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
    tray: Option<TrayIcon>,
    commands: Receiver<Command>,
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
    /// Shows the icon and returns once it is shown. Fails when GTK cannot start (no display)
    /// or when a tray already exists in this process.
    pub fn new(_callback: TrayCallback) -> Result<LinuxTray, PortError> {
        claim(&ACTIVE)?;
        let tray = show();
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
                reply: None,
            },
        );
        release(&ACTIVE);
    }
}

/// Starts GTK if needed, then shows the icon and waits for the answer.
fn show() -> Result<LinuxTray, PortError> {
    let commands = gtk_thread()?;
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    send(
        &commands,
        Command::SetVisible {
            visible: true,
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
                Command::SetVisible { visible, reply } => {
                    let result = set_visible(&mut thread.tray, visible);
                    match reply {
                        Some(reply) => {
                            let _ = reply.send(result);
                        }
                        None => log_failure(result),
                    }
                }
                Command::SetState { state, tooltip } => {
                    if let Some(icon) = &thread.tray {
                        log_failure(update_icon(icon, state, &tooltip));
                    }
                }
            }
        }
    });
}

/// Builds the icon on first use, then shows or hides it.
fn set_visible(tray: &mut Option<TrayIcon>, visible: bool) -> Result<(), PortError> {
    if visible && tray.is_none() {
        *tray = Some(build_tray()?);
    }
    match tray {
        Some(icon) => icon.set_visible(visible).map_err(icon_error),
        None => Ok(()),
    }
}

/// Builds the icon with its menu. Runs on the tray thread, after GTK is initialised.
fn build_tray() -> Result<TrayIcon, PortError> {
    let menu = build_menu()?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(brand::APP_NAME)
        .with_icon(icon_for(TrayState::Idle)?)
        .build()
        .map_err(|err| PortError::Failed(format!("cannot create the tray icon: {err}")))
}

/// Builds the menu: "Show/Hide", a separator, "Quit".
fn build_menu() -> Result<Menu, PortError> {
    let menu = Menu::new();
    let show_hide = MenuItem::with_id(MENU_ID_TOGGLE, SHOW_HIDE_LABEL, true, None);
    let quit = MenuItem::with_id(MENU_ID_QUIT, QUIT_LABEL, true, None);
    let separator = PredefinedMenuItem::separator();
    menu.append(&show_hide).map_err(menu_error)?;
    menu.append(&separator).map_err(menu_error)?;
    menu.append(&quit).map_err(menu_error)?;
    Ok(menu)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_builds_for_every_state() {
        for state in [TrayState::Idle, TrayState::Unread, TrayState::Highlight] {
            assert!(icon_for(state).is_ok(), "{state:?}");
        }
    }
}
