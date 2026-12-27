//! The Lattice binary: OS paths and logs, the single-instance check, then the core with real
//! ports, then the UI with the OS services of the host.

mod audio;
#[cfg(all(feature = "drive", unix))]
mod drive;
mod glue;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lattice_core::api::settings::{
    APP_MENU_ENTRY, HARDWARE_ACCELERATION, LANGUAGE, PROXY_URL, SPELL_CHECK, SPELL_CHECK_LANGUAGES,
    SYSTEM_FONT, USE_SYSTEM_FONT,
};
use lattice_core::ports::{AccountSlot, CoreConfig};
use lattice_core::shared::SharedStores;
use platform::cli::CliArgs;
use platform::dialogs::{FileDialogs, SystemDialogs};
use platform::instance::{Acquired, ForwardedArgs};
use platform::open::SystemOpener;
use platform::paths::AppPaths;
use platform::spellcheck::{SpellService, SystemDictionaries};
use tokio::sync::{mpsc, watch};
use ui::host::{Host, HostEvent};
use ui::screens::user_settings::desktop;

fn main() -> anyhow::Result<()> {
    // Allocator arenas and worker threads: before any thread starts (see `platform::memory`).
    platform::memory::apply();
    #[cfg(all(feature = "drive", unix))]
    if let Some(options) = drive::options(&std::env::args().skip(1).collect::<Vec<_>>()) {
        return drive::run(options);
    }
    let cli = platform::cli::parse(std::env::args().skip(1));
    let (paths, config_dir) = locations(&cli)?;
    paths.create_all()?;
    // The renderer is an environment variable that iced reads when the window opens. Changing the
    // environment is only sound while no other thread exists: this runs before the logs start
    // theirs, and before the runtime.
    let hardware_acceleration = lattice_core::settings::read_device_bool(
        &paths.data_dir,
        HARDWARE_ACCELERATION.key,
        HARDWARE_ACCELERATION.default,
    );
    platform::window::apply_renderer(hardware_acceleration);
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
    platform::memory::trim_periodically();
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
    let app_menu_entry = lattice_core::settings::read_device_bool(
        &paths.data_dir,
        APP_MENU_ENTRY.key,
        APP_MENU_ENTRY.default,
    );
    let spell_enabled = lattice_core::settings::read_device_bool(
        &paths.data_dir,
        SPELL_CHECK.key,
        SPELL_CHECK.default,
    );
    let spell_languages = desktop::stored_languages(
        lattice_core::settings::read_device_value(&paths.data_dir, SPELL_CHECK_LANGUAGES).as_ref(),
    );
    // The UI language: the saved choice, else the system's (English when neither is usable).
    let saved_language = lattice_core::settings::read_device_value(&paths.data_dir, LANGUAGE)
        .and_then(|value| value.as_str().map(str::to_owned));
    let start_language = ui::i18n::initial_language(saved_language.as_deref());
    if let Err(err) = ui::i18n::set_language(&start_language) {
        tracing::warn!(%err, "cannot start in the chosen language");
    }
    // A proxy is applied when the Matrix clients are built: the SDK cannot change the HTTP client of
    // a built client, so a change needs a restart (Settings > Desktop offers Restart now). Core
    // ignores a value it cannot use.
    let proxy = lattice_core::settings::read_device_value(&paths.data_dir, PROXY_URL)
        .and_then(|value| value.as_str().map(str::to_owned));
    // The system font of Appearance, for the first frame (a change applies live afterwards). Off,
    // or a blank name, means the bundled font.
    let system_font = lattice_core::settings::read_device_bool(
        &paths.data_dir,
        USE_SYSTEM_FONT.key,
        USE_SYSTEM_FONT.default,
    )
    .then(|| {
        lattice_core::settings::read_device_value(&paths.data_dir, SYSTEM_FONT)
            .and_then(|value| value.as_str().map(str::to_owned))
    })
    .flatten();

    // config.json, read once. A missing or invalid file gives the defaults, and the reason is logged
    // without the URL.
    let app_config = match platform::config::load(&config_dir.join("config.json")) {
        Ok(config) => config,
        Err(err) => {
            tracing::warn!(%err, "cannot read config.json: bug reports and updates are off");
            platform::config::AppConfig::default()
        }
    };
    // The bug report server. A missing or invalid endpoint turns the Help tab's Submit debug logs
    // off; the reason is logged without the URL.
    let bug_report_endpoint =
        app_config.bug_report_endpoint_url.and_then(
            |url| match platform::rageshake::check_endpoint(&url) {
                Ok(valid) => Some(valid.to_string()),
                Err(err) => {
                    tracing::warn!(%err, "bug reports are off");
                    None
                }
            },
        );
    let rageshake_enabled = bug_report_endpoint.is_some();
    let submit_rageshake =
        glue::rageshake(bug_report_endpoint, paths.log_dir.clone(), proxy.clone());
    // The update manifest and its key of config.json. Off unless both are usable (and this copy
    // may update itself): see `glue::updater`.
    let updates = glue::updater(
        app_config.update_manifest_url,
        app_config.update_pubkey,
        proxy.clone(),
    );
    // The tile server of the map pictures of location messages. Off unless config.json names one.
    let map_tiles = glue::map_tiles(app_config.map_tile_url, app_config.map_attribution);
    let state_file = platform::window::state_path(&config_dir);
    let start_hidden = platform::window::start_hidden(cli.start_hidden, start_minimised);
    let initial = platform::window::sanitise(platform::window::load(&state_file), &[]);
    let (state_tx, state_rx) = watch::channel(initial.clone());
    let last_state = state_rx.clone();
    tokio::spawn(glue::save_window_state(state_file.clone(), state_rx));

    // The voice message recorder and player read the microphone and speaker of the settings at
    // each use: read before the data dir moves into the core.
    let (audio_supported, start_recording, play_audio, play_sound, validate_audio) =
        audio::audio(paths.data_dir.clone());
    // The forgotten passcode of the app lock: what the last run asked to erase goes before any core
    // opens it. Then the lock, which the UI reads before it restores a session.
    let secrets = platform::secrets::system_store();
    let (app_lock, erase_accounts) = glue::app_lock(
        &paths.data_dir,
        &paths.cache_dir,
        &secrets,
        glue::lock_profile(&cli).as_deref(),
    );
    // One core per saved account, in index order. The first one is restored at start and the UI
    // restores the others after it (one keyring prompt at a time). With no saved account, one fresh
    // core answers the sign-in.
    let saved = lattice_core::session::saved_accounts(&paths.data_dir);
    let template = CoreConfig {
        // Built once: every core of the app shares these stores.
        shared: SharedStores::new(&paths.data_dir),
        data_dir: paths.data_dir,
        cache_dir: paths.cache_dir,
        secrets,
        url_opener: Arc::new(SystemOpener),
        proxy,
        // Set per core by `glue::start_core`.
        account: AccountSlot::FirstSaved,
    };
    // The registry keeps every core's handle until it is drained, so the commands queued before the
    // window closes still run.
    let registry = Arc::new(glue::CoreRegistry::new(runtime.handle().clone()));
    let slots = if saved.is_empty() {
        vec![AccountSlot::Fresh]
    } else {
        saved.into_iter().map(AccountSlot::Saved).collect()
    };
    let mut cores = Vec::with_capacity(slots.len());
    for slot in slots {
        let (core, shutdown) = glue::start_core(&template, slot);
        cores.push(core.clone());
        registry.register(core, shutdown);
    }
    tracing::info!(accounts = cores.len(), "{} started", brand::APP_NAME);
    let on_notification = glue::notification_reporter(runtime.handle(), host_tx.clone());

    // The spell check: the dictionaries load in the background, then the UI is told. The stored
    // switch and languages are the start; the Desktop tab changes them through the Host.
    let spell = SpellService::new(Arc::new(SystemDictionaries::new()));
    let configure_spell_check = glue::configure_spell_check(spell.clone(), host_tx.clone());
    configure_spell_check(spell_enabled, spell_languages.clone());

    // The menu and tray events reach the UI from the start. The tray icon is made only when the
    // setting shows it: a setting that hides it makes no icon, so none flashes at start.
    glue::route_menu_events(host_tx.clone());
    let tray = glue::TrayHolder::new(move || glue::start_tray(host_tx.clone()));
    let tray_supported = glue::tray_supported();
    let close_to_tray = matches!(
        platform::tray::on_close_requested(minimise_to_tray, tray_supported),
        platform::tray::CloseAction::Hide
    );
    let set_tray_visible = glue::tray_visibility(tray.clone());
    set_tray_visible(minimise_to_tray);

    // The app menu entry of a raw binary or AppImage (Linux): written, updated or removed in the
    // background at each start, as the setting says.
    let app_menu_supported = platform::desktop_entry::supported();
    let set_app_menu_entry = glue::app_menu_entry(app_menu_supported);
    set_app_menu_entry(app_menu_entry);

    // The login entry is not made for a `--profile-dir` launch: the login launch could not find
    // that directory (see `glue::autostart`).
    let (read_autostart, write_autostart) =
        glue::autostart(cli.profile.as_deref(), cli.profile_dir.is_some());

    // Set by Restart now (a setting only a new process applies): the app starts again after it
    // has shut down.
    let restart = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let host = Host {
        accounts: Some(glue::accounts_port(Arc::clone(&registry), template)),
        window: glue::window_init(&initial, start_hidden),
        system_font,
        hardware_acceleration,
        restart: {
            let restart = Arc::clone(&restart);
            Arc::new(move || restart.store(true, std::sync::atomic::Ordering::SeqCst))
        },
        app_lock: Some(app_lock),
        erase_accounts,
        events: Mutex::new(Some(host_rx)),
        on_geometry: Arc::new(move |geometry| {
            state_tx.send_modify(|state| glue::apply_geometry(state, geometry));
        }),
        on_unread: glue::unread_reporter(runtime.handle(), tray.clone()),
        read_clipboard_image: glue::clipboard_reader(),
        write_clipboard_image: glue::clipboard_writer(),
        on_notification,
        close_to_tray,
        pick_files: Arc::new(|title| SystemDialogs.pick_files(&title, &[])),
        save_file: Arc::new(|title, name| SystemDialogs.save_file(&title, &name, &[])),
        write_private_file: Arc::new(platform::paths::write_private_file),
        read_autostart,
        write_autostart,
        tray_supported,
        set_tray_visible,
        app_menu_supported,
        set_app_menu_entry,
        spell_languages: glue::spell_languages(spell.clone()),
        configure_spell_check,
        spell_check: glue::spell_checker(spell.clone()),
        spell_suggest: glue::spell_suggester(spell),
        spell_check_init: (spell_enabled, spell_languages),
        list_media_devices: glue::media_devices(),
        rageshake_enabled,
        submit_rageshake,
        audio_supported,
        start_recording,
        play_audio,
        play_sound,
        validate_audio,
        updates_enabled: updates.enabled,
        check_update: updates.check,
        install_update: updates.install,
        current_position: glue::current_position(),
        map_tiles,
    };
    let result = ui::run(cores, host);

    // The window is gone. The cores get a short grace period to stop sync and flush their
    // stores; past it the process exits anyway, so a stuck core never keeps it alive.
    tracing::info!("window closed, stopping the cores");
    let started = Instant::now();
    match runtime.block_on(tokio::time::timeout(SHUTDOWN_GRACE, registry.drain_all())) {
        Ok(()) => tracing::info!(elapsed = ?started.elapsed(), "cores drained"),
        Err(_) => {
            tracing::warn!(grace = ?SHUTDOWN_GRACE, "cores not drained in time, exiting anyway")
        }
    }

    // The debounced save may not have run for the last move or resize: save it now.
    let last = last_state.borrow().clone();
    if let Err(err) = platform::window::save(&state_file, &last) {
        tracing::warn!(%err, "cannot save the window state");
    }
    drop(instance);
    // A restart asked by the user starts the same app again, with the guard gone for the same
    // reason as after an update.
    if restart.load(std::sync::atomic::Ordering::SeqCst)
        && let Err(err) = platform::restart::relaunch()
    {
        tracing::warn!(%err, "cannot restart the app");
    }
    // The new version starts only now: the guard is gone, so it does not hand its launch to this
    // process, and the shutdown is done.
    #[cfg(feature = "updater")]
    if updates.relaunch.load(std::sync::atomic::Ordering::SeqCst)
        && let Err(err) = platform::updater::relaunch()
    {
        tracing::warn!(%err, "cannot restart after the update");
    }
    // Dropping a runtime waits for every blocking task, however long it runs (a worker whose
    // sender is still held, a stuck store call): bound that wait too.
    drop(_enter);
    runtime.shutdown_timeout(RUNTIME_SHUTDOWN);
    tracing::info!("{} stopped", brand::APP_NAME);
    result?;
    Ok(())
}

/// How long the cores may take to stop once the window is closed, before the process exits anyway.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// How long the runtime's leftover tasks may take to end, after the cores stopped.
const RUNTIME_SHUTDOWN: Duration = Duration::from_millis(500);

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
