//! The Lattice binary: OS paths and logs, the single-instance check, then the core with real
//! ports, then the UI with the OS services of the host.

mod glue;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use lattice_core::Core;
use lattice_core::ports::CoreConfig;
use platform::cli::CliArgs;
use platform::dialogs::{FileDialogs, SystemDialogs};
use platform::instance::{Acquired, ForwardedArgs};
use platform::open::SystemOpener;
use platform::paths::AppPaths;
use tokio::sync::{mpsc, watch};
use ui::host::{Host, HostEvent};

fn main() -> anyhow::Result<()> {
    let cli = platform::cli::parse(std::env::args().skip(1));
    let (paths, config_dir) = locations(&cli)?;
    paths.create_all()?;
    let _log_guard = platform::logging::init(&paths.log_dir)?;

    let runtime = tokio::runtime::Runtime::new()?;
    // The instance check runs before the runtime is entered: it blocks on this runtime.
    let forwarded = ForwardedArgs {
        deep_links: cli.deep_links.clone(),
        hidden: cli.start_hidden,
    };
    // A failed check is not fatal: this launch runs without the single-instance guard.
    let mut instance = match runtime.block_on(platform::instance::acquire(
        cli.profile.as_deref(),
        &forwarded,
    )) {
        Ok(Acquired::First(guard)) => Some(guard),
        Ok(Acquired::Forwarded) => {
            tracing::info!(
                "{} is already running: the launch was handed to it",
                brand::APP_NAME
            );
            return Ok(());
        }
        Err(err) => {
            tracing::warn!(%err, "single-instance check failed, running without it");
            None
        }
    };

    let _enter = runtime.enter();
    let (host_tx, host_rx) = mpsc::unbounded_channel::<HostEvent>();
    if !cli.deep_links.is_empty() {
        let _ = host_tx.send(HostEvent::DeepLinks(cli.deep_links.clone()));
    }
    if let Some(guard) = instance.as_mut() {
        glue::forward_launches(guard.incoming(), host_tx.clone());
    }

    // Device settings the window needs before it opens (Element's defaults when unset).
    let start_minimised = lattice_core::settings::read_device_bool(
        &paths.data_dir,
        platform::window::SETTING_START_MINIMISED,
        false,
    );
    let minimise_to_tray = lattice_core::settings::read_device_bool(
        &paths.data_dir,
        platform::tray::SETTING_MINIMISE_TO_TRAY,
        true,
    );
    let state_file = platform::window::state_path(&config_dir);
    let start_hidden = platform::window::start_hidden(cli.start_hidden, start_minimised);
    let initial = platform::window::sanitise(platform::window::load(&state_file), &[]);
    let (state_tx, state_rx) = watch::channel(initial.clone());
    let last_state = state_rx.clone();
    tokio::spawn(glue::save_window_state(state_file.clone(), state_rx));

    let config = CoreConfig {
        data_dir: paths.data_dir,
        cache_dir: paths.cache_dir,
        secrets: platform::secrets::system_store(),
        url_opener: Arc::new(SystemOpener),
    };
    let core = Core::start(config);
    tracing::info!("{} started", brand::APP_NAME);
    let on_notification = glue::notification_reporter(runtime.handle(), host_tx.clone());
    let tray = glue::start_tray(host_tx);
    let close_to_tray = matches!(
        platform::tray::on_close_requested(minimise_to_tray, tray.is_some()),
        platform::tray::CloseAction::Hide
    );

    let host = Host {
        window: glue::window_init(&initial, start_hidden),
        events: Mutex::new(Some(host_rx)),
        on_geometry: Arc::new(move |geometry| {
            state_tx.send_modify(|state| glue::apply_geometry(state, geometry));
        }),
        on_unread: glue::unread_reporter(runtime.handle(), tray.clone()),
        read_clipboard_image: glue::clipboard_reader(),
        on_notification,
        close_to_tray,
        pick_files: Arc::new(|title| SystemDialogs.pick_files(&title, &[])),
        save_file: Arc::new(|title, name| SystemDialogs.save_file(&title, &name, &[])),
        write_private_file: Arc::new(platform::paths::write_private_file),
    };
    ui::run(core, host)?;

    // The debounced save may not have run for the last move or resize: save it now.
    let last = last_state.borrow().clone();
    if let Err(err) = platform::window::save(&state_file, &last) {
        tracing::warn!(%err, "cannot save the window state");
    }
    drop(instance);
    Ok(())
}

/// The data and logs directories of this launch, and the config directory that holds the
/// window state. `--profile-dir` puts everything under one directory; otherwise the directories
/// follow `--profile`.
fn locations(cli: &CliArgs) -> anyhow::Result<(AppPaths, PathBuf)> {
    match &cli.profile_dir {
        Some(dir) => Ok((platform::paths::under(dir), dir.clone())),
        None => Ok((
            platform::paths::for_profile(cli.profile.as_deref())?,
            platform::paths::config_dir_for_profile(cli.profile.as_deref())?,
        )),
    }
}
