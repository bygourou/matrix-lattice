//! Glue between the platform services and the UI host: the main window state, the launches
//! a second instance forwards, the unread badge, the desktop notifications and the clipboard
//! image. Only the binary sees both sides; `ui` gets plain data and callbacks through
//! [`ui::host`].

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;

#[cfg(not(target_os = "linux"))]
use platform::badge::NoopBadge;
use platform::badge::{Badge, UnreadBadge};
#[cfg(target_os = "linux")]
use platform::badge::{Deduplicating, linux::LauncherBadge};
use platform::clipboard::{Clipboard, SystemClipboard};
use platform::instance::ForwardedArgs;
use platform::notifications::{DesktopNotifier, Notification, Notifier};
use platform::tray::{Tray, TrayEvent, TrayState};
use platform::window::WindowState;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use ui::host::{ClipboardImage, HostEvent, HostNotification, WindowGeometry, WindowInit};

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
/// The tray, when there is one, shows the same state.
pub fn unread_reporter(
    runtime: &Handle,
    tray: Option<Arc<dyn Tray>>,
) -> Arc<dyn Fn(u32, bool) + Send + Sync> {
    let badge = platform_badge();
    let (tx, rx) = std_mpsc::channel::<Badge>();
    // The worker ends when the sender is dropped, when the app closes.
    let _worker = runtime.spawn_blocking(move || {
        for state in rx {
            if let Err(err) = badge.set(state) {
                tracing::warn!(%err, "cannot update the unread badge");
            }
            if let Some(tray) = &tray
                && let Err(err) = tray.set_state(TrayState::from_badge(state), brand::APP_NAME)
            {
                tracing::warn!(%err, "cannot update the tray icon");
            }
        }
    });
    Arc::new(move |count, highlight| {
        // Fails only once the worker has ended, which is when the app is closing.
        let _ = tx.send(Badge { count, highlight });
    })
}

/// The desktop notification callback: each notification is handed to one blocking worker, which
/// shows it, so the UI thread never waits for the desktop. A click on a notification sends its
/// room to the UI as [`HostEvent::OpenRoom`].
pub fn notification_reporter(
    runtime: &Handle,
    events: mpsc::UnboundedSender<HostEvent>,
) -> Arc<dyn Fn(HostNotification) + Send + Sync> {
    let (tx, rx) = std_mpsc::channel::<HostNotification>();
    // The worker ends when the sender is dropped, when the app closes.
    let _worker = runtime.spawn_blocking(move || {
        let notifier = DesktopNotifier::new(move |room_id| {
            let _ = events.send(HostEvent::OpenRoom(room_id));
        });
        for host in rx {
            let note = Notification {
                room_id: host.room_id,
                room_name: host.room_name,
                sender_name: host.sender_name,
                body: host.body,
                avatar_path: None,
                silent: host.silent,
            };
            if let Err(err) = notifier.show(&note) {
                tracing::warn!(%err, "cannot show the desktop notification");
            }
        }
    });
    Arc::new(move |notification| {
        // Fails only once the worker has ended, which is when the app is closing.
        let _ = tx.send(notification);
    })
}

/// The unread badge of this platform. Linux only for now: other platforms show none.
#[cfg(target_os = "linux")]
fn platform_badge() -> Box<dyn UnreadBadge> {
    Box::new(Deduplicating::new(LauncherBadge::new(brand::APP_ID)))
}

/// The unread badge of this platform. Linux only for now: other platforms show none.
#[cfg(not(target_os = "linux"))]
fn platform_badge() -> Box<dyn UnreadBadge> {
    Box::new(NoopBadge)
}

/// The tray event a host event stands for.
fn tray_host_event(event: TrayEvent) -> HostEvent {
    match event {
        TrayEvent::ToggleWindow => HostEvent::ToggleWindow,
        TrayEvent::ShowWindow => HostEvent::ShowWindow,
        TrayEvent::Quit => HostEvent::Quit,
    }
}

/// Shows the tray icon and routes its menu (and the menu bar's Quit) to the UI. `None` when
/// this build or desktop has no tray: closing the window then quits.
#[cfg(all(feature = "tray", target_os = "linux"))]
pub fn start_tray(events: mpsc::UnboundedSender<HostEvent>) -> Option<Arc<dyn Tray>> {
    use platform::menu::{MenuAction, MenuCallback};
    use platform::tray::{TrayCallback, TrayLabels, linux::LinuxTray};

    let tray_events = events.clone();
    let on_tray: TrayCallback = Arc::new(move |event| {
        let _ = tray_events.send(tray_host_event(event));
    });
    // The other menu actions (zoom, fullscreen, settings) come with the menu bar (macOS).
    let on_menu: MenuCallback = Arc::new(move |action| {
        if action == MenuAction::Quit {
            let _ = events.send(HostEvent::Quit);
        }
    });
    platform::menu::install_event_handlers(on_menu, on_tray.clone());
    // English until the app has i18n of its own (platform takes translated labels).
    let labels = TrayLabels {
        toggle: "Show/Hide".to_owned(),
        quit: "Quit".to_owned(),
    };
    match LinuxTray::new(on_tray, labels) {
        Ok(tray) => Some(Arc::new(tray)),
        Err(err) => {
            tracing::warn!(%err, "no tray icon: closing the window quits");
            None
        }
    }
}

/// Shows the tray icon. This build or OS has none yet: closing the window quits.
#[cfg(not(all(feature = "tray", target_os = "linux")))]
pub fn start_tray(_events: mpsc::UnboundedSender<HostEvent>) -> Option<Arc<dyn Tray>> {
    None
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

/// Converts a platform clipboard image to the UI one. `None` when a size does not fit `u32`.
fn to_host_image(image: platform::clipboard::ClipboardImage) -> Option<ClipboardImage> {
    Some(ClipboardImage {
        width: u32::try_from(image.width).ok()?,
        height: u32::try_from(image.height).ok()?,
        rgba: image.rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
