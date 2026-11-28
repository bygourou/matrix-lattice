//! The faked OS services of a drive instance.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use iced::Size;
use lattice_core::Core;
use lattice_core::api::CoreHandle;
use lattice_core::ports::{AccountSlot, CoreConfig};
use lattice_core::session::saved_accounts;
use lattice_core::shared::SharedStores;
use platform::open::SystemOpener;
use platform::secrets::encrypted_file::{EncryptedFileSecrets, FixedPassphrase};
use tokio::sync::mpsc;
use ui::host::{AccountSlotReq, AccountsPort, Host, HostEvent, WindowInit};

use super::pattern;
use crate::glue::CoreRegistry;

/// The passphrase of the drive's secrets file (`<dir>/secrets.enc`). Dev only: the file holds
/// throwaway test accounts, never a real one.
const DRIVE_PASSPHRASE: &str = "lattice-drive-dev-only";

/// What the fakes record and what they answer from; the commands read and fill it.
#[derive(Clone, Default)]
pub struct Fakes {
    /// One line per desktop notification the UI asked for, oldest first.
    pub notifications: Arc<Mutex<Vec<String>>>,
    /// The paths the next file dialogs answer with, one dialog per entry (a dialog with none
    /// queued is cancelled).
    pub picks: Arc<Mutex<VecDeque<Vec<std::path::PathBuf>>>>,
}

/// The host and the first core.
pub struct Built {
    pub host: Host,
    pub first: CoreHandle,
}

/// Builds the host of a drive instance and starts its first (fresh, signed-out) core.
pub fn build(
    dir: &Path,
    size: Size,
    registry: &Arc<CoreRegistry>,
    fakes: &Fakes,
    events: mpsc::UnboundedReceiver<HostEvent>,
) -> Built {
    let data_dir = dir.join("data");
    // Secrets live in the instance directory, so a restarted instance keeps its session and its
    // store passphrase (the same device, so the history stays decryptable).
    let secrets = EncryptedFileSecrets::new(
        dir.join("secrets.enc"),
        Arc::new(FixedPassphrase(DRIVE_PASSPHRASE)),
    );
    let template = CoreConfig {
        shared: SharedStores::new(&data_dir),
        data_dir: data_dir.clone(),
        cache_dir: dir.join("cache"),
        secrets: Arc::new(secrets),
        url_opener: Arc::new(SystemOpener),
        proxy: None,
        account: AccountSlot::Fresh,
    };
    let start = {
        let registry = Arc::clone(registry);
        move |config: &CoreConfig, slot: AccountSlot| {
            let _enter = registry.runtime().enter();
            let (core, shutdown) = Core::start_with_shutdown(CoreConfig {
                account: slot,
                ..config.clone()
            });
            core.set_camera_source(Arc::new(pattern::Camera));
            core.set_screen_source(Arc::new(pattern::Screen));
            registry.register(core.clone(), shutdown);
            core
        }
    };
    // As the app does: restore the saved account when there is one, else a fresh core signs in.
    let slot = if saved_accounts(&data_dir).is_empty() {
        AccountSlot::Fresh
    } else {
        AccountSlot::FirstSaved
    };
    let first = start(&template, slot);
    let accounts = {
        let stopping = Arc::clone(registry);
        let template = template.clone();
        AccountsPort {
            start: Arc::new(move |req| {
                start(
                    &template,
                    match req {
                        AccountSlotReq::Saved(id) => AccountSlot::Saved(id),
                        AccountSlotReq::Fresh => AccountSlot::Fresh,
                    },
                )
            }),
            stop: Arc::new(move |core| {
                let _ = stopping.stop(&core);
            }),
        }
    };
    let notifications = Arc::clone(&fakes.notifications);
    let picks = Arc::clone(&fakes.picks);
    let save_picks = Arc::clone(&fakes.picks);
    let host = Host {
        accounts: Some(accounts),
        window: WindowInit {
            width: size.width,
            height: size.height,
            position: None,
            maximised: false,
            start_hidden: false,
        },
        events: Mutex::new(Some(events)),
        on_notification: Arc::new(move |n| {
            notifications
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(format!("{} / {}: {}", n.room_name, n.sender_name, n.body));
        }),
        pick_files: Arc::new(move |_title| {
            let next = picks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front()
                .unwrap_or_default();
            Box::pin(async move { next })
        }),
        save_file: Arc::new(move |_title, _name| {
            let next = save_picks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front()
                .and_then(|paths| paths.into_iter().next());
            Box::pin(async move { next })
        }),
        ..Host::default()
    };
    Built { host, first }
}
