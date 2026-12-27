//! The faked OS services of a drive instance.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use iced::Size;
use lattice_core::Core;
use lattice_core::api::CoreHandle;
use lattice_core::ports::{AccountSlot, CoreConfig, SecretStore};
use lattice_core::session::saved_accounts;
use lattice_core::shared::SharedStores;
use platform::open::SystemOpener;
use platform::secrets::encrypted_file::{EncryptedFileSecrets, FixedPassphrase};
use tokio::sync::mpsc;
use ui::host::{
    AccountSlotReq, AccountsPort, DialogFuture, GeoPosition, Host, HostEvent, PositionError,
    WindowInit,
};

use super::pattern;
use crate::glue::CoreRegistry;

/// The passphrase of the drive's secrets file (`<dir>/secrets.enc`). Dev only: the file holds
/// throwaway test accounts, never a real one.
const DRIVE_PASSPHRASE: &str = "lattice-drive-dev-only";

/// Fixes the device position of a drive instance to `lat,lon` in degrees. Unset, the position is
/// unsupported, as in the default host.
const POSITION_VAR: &str = "LATTICE_DRIVE_POSITION";

/// A file holding `lat,lon`, read at each call so a tester can move the position between updates.
/// It wins over [`POSITION_VAR`] when both are set.
const POSITION_FILE_VAR: &str = "LATTICE_DRIVE_POSITION_FILE";

/// What the fakes record and what they answer from; the commands read and fill it.
#[derive(Clone, Default)]
pub struct Fakes {
    /// One line per desktop notification the UI asked for, oldest first.
    pub notifications: Arc<Mutex<Vec<String>>>,
    /// The paths the next file dialogs answer with, one dialog per entry (a dialog with none
    /// queued is cancelled).
    pub picks: Arc<Mutex<VecDeque<Vec<std::path::PathBuf>>>>,
}

/// The host and one core per saved account (or one fresh core to sign in).
pub struct Built {
    pub host: Host,
    pub cores: Vec<CoreHandle>,
}

/// The account slot of every core to start at launch: each saved account of the data dir, or a
/// fresh core to sign in when there is none, as the app does.
fn account_slots(data_dir: &Path) -> Vec<AccountSlot> {
    let saved = saved_accounts(data_dir);
    if saved.is_empty() {
        vec![AccountSlot::Fresh]
    } else {
        saved.into_iter().map(AccountSlot::Saved).collect()
    }
}

/// Builds the host of a drive instance and starts a core per saved account (or one fresh core).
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
    // As the app does: the asked erase, then the lock, before any core.
    let secrets: Arc<dyn SecretStore> = Arc::new(secrets);
    let (app_lock, erase_accounts) =
        crate::glue::app_lock(&data_dir, &dir.join("cache"), &secrets, None);
    let template = CoreConfig {
        shared: SharedStores::new(&data_dir),
        data_dir: data_dir.clone(),
        cache_dir: dir.join("cache"),
        secrets,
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
    // As the app does: one core per saved account, else a fresh core signs in.
    let cores: Vec<CoreHandle> = account_slots(&data_dir)
        .into_iter()
        .map(|slot| start(&template, slot))
        .collect();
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
    let mut host = Host {
        accounts: Some(accounts),
        window: WindowInit {
            width: size.width,
            height: size.height,
            position: None,
            maximised: false,
            start_hidden: false,
        },
        app_lock: Some(app_lock),
        erase_accounts,
        events: Mutex::new(Some(events)),
        on_notification: Arc::new(move |n| {
            notifications
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(format!(
                    "{} / {}: {}{}",
                    n.room_name,
                    n.sender_name,
                    n.body,
                    if n.silent { " (silent)" } else { "" }
                ));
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
        current_position: Arc::new(|| -> DialogFuture<Result<GeoPosition, PositionError>> {
            Box::pin(async { position_from_env() })
        }),
        // A tile server for the map of locations (live QA): LATTICE_DRIVE_MAP_TILES is its XYZ template.
        map_tiles: std::env::var("LATTICE_DRIVE_MAP_TILES")
            .ok()
            .map(|url_template| ui::host::MapTiles {
                url_template,
                attribution: "© Drive test tiles".to_owned(),
            }),
        ..Host::default()
    };
    fake_audio(&mut host, &fakes.notifications);
    Built { host, cores }
}

/// Gives `host` a microphone and a speaker that use no device (see [`super::audio`]).
#[cfg(feature = "audio")]
fn fake_audio(host: &mut Host, notes: &Arc<Mutex<Vec<String>>>) {
    use ui::host::{HostPlayback, HostRecording};

    use super::audio::{Playback, Recording};

    host.audio_supported = true;
    host.start_recording = {
        let notes = Arc::clone(notes);
        Arc::new(move || -> Result<Box<dyn HostRecording>, String> {
            Ok(Box::new(Recording::start(Arc::clone(&notes))))
        })
    };
    host.play_audio = {
        let notes = Arc::clone(notes);
        Arc::new(move |_| -> Result<Box<dyn HostPlayback>, String> {
            Ok(Box::new(Playback::start(
                &notes,
                "a voice message or a ringtone",
            )))
        })
    };
    host.play_sound = {
        let notes = Arc::clone(notes);
        Arc::new(move |_, _| -> Result<Box<dyn HostPlayback>, String> {
            Ok(Box::new(Playback::start(&notes, "a custom sound")))
        })
    };
    host.validate_audio = Arc::new(|_: &[u8]| Ok(std::time::Duration::from_secs(1)));
}

/// Without the `audio` feature, voice messages stay unsupported.
#[cfg(not(feature = "audio"))]
fn fake_audio(_host: &mut Host, _notes: &Arc<Mutex<Vec<String>>>) {}

/// The device position the drive host gives now, from the environment (see [`POSITION_VAR`] and
/// [`POSITION_FILE_VAR`]).
fn position_from_env() -> Result<GeoPosition, PositionError> {
    let file = std::env::var_os(POSITION_FILE_VAR).map(PathBuf::from);
    let var = std::env::var(POSITION_VAR).ok();
    position_from(file.as_deref(), var.as_deref())
}

/// The position of `file` (its text is `lat,lon`) when given, else of `var` when given, else
/// unsupported. A file that cannot be read, and a value that is not a place on the Earth, is
/// unavailable.
fn position_from(file: Option<&Path>, var: Option<&str>) -> Result<GeoPosition, PositionError> {
    if let Some(path) = file {
        let text = std::fs::read_to_string(path).map_err(|_| PositionError::Unavailable)?;
        return parse_position(&text);
    }
    match var {
        Some(text) => parse_position(text),
        None => Err(PositionError::Unsupported),
    }
}

/// Reads `lat,lon` in degrees. Anything else, or a point off the Earth, is unavailable.
fn parse_position(text: &str) -> Result<GeoPosition, PositionError> {
    let (lat, lon) = text
        .trim()
        .split_once(',')
        .ok_or(PositionError::Unavailable)?;
    let latitude: f64 = lat.trim().parse().map_err(|_| PositionError::Unavailable)?;
    let longitude: f64 = lon.trim().parse().map_err(|_| PositionError::Unavailable)?;
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return Err(PositionError::Unavailable);
    }
    Ok(GeoPosition {
        latitude,
        longitude,
        accuracy_m: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_lat_lon() {
        let position = parse_position("48.8566,2.3522").expect("a position");
        assert_eq!(position.latitude, 48.8566);
        assert_eq!(position.longitude, 2.3522);
        assert_eq!(position.accuracy_m, None);
    }

    #[test]
    fn parse_trims_spaces_and_newlines() {
        let position = parse_position(" -33.5 , 151.2\n").expect("a position");
        assert_eq!(position.latitude, -33.5);
        assert_eq!(position.longitude, 151.2);
    }

    #[test]
    fn parse_refuses_what_is_not_a_pair() {
        for text in ["", "48.8566", "north,east", "48.8566;2.3522"] {
            assert_eq!(
                parse_position(text).err(),
                Some(PositionError::Unavailable),
                "{text}"
            );
        }
    }

    #[test]
    fn parse_refuses_points_off_the_earth() {
        for text in ["91,0", "-90.5,0", "0,181", "NaN,0", "0,inf"] {
            assert_eq!(
                parse_position(text).err(),
                Some(PositionError::Unavailable),
                "{text}"
            );
        }
    }

    #[test]
    fn unset_position_is_unsupported() {
        assert_eq!(
            position_from(None, None).err(),
            Some(PositionError::Unsupported)
        );
    }

    #[test]
    fn var_position_is_fixed() {
        let position = position_from(None, Some("48.8566,2.3522")).expect("a position");
        assert_eq!(position.latitude, 48.8566);
        assert_eq!(position.longitude, 2.3522);
    }

    #[test]
    fn saved_accounts_get_one_slot_each() {
        let dir = std::env::temp_dir().join(format!(
            "lattice-drive-account-slots-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let data = dir.join("data");
        std::fs::create_dir_all(&data).expect("create the data dir");
        let slots = account_slots(&data);
        assert!(
            matches!(slots.as_slice(), [AccountSlot::Fresh]),
            "no saved account starts a fresh core"
        );
        std::fs::write(
            data.join("accounts.json"),
            r#"[{"user_id":"@a:example.org","homeserver_url":"https://example.org","store_dir":"accounts/a"},{"user_id":"@b:example.org","homeserver_url":"https://example.org","store_dir":"accounts/b"},{"user_id":"@c:example.org","homeserver_url":"https://example.org","store_dir":"accounts/c"}]"#,
        )
        .expect("write the account index");
        let slots = account_slots(&data);
        let ids: Vec<&str> = slots
            .iter()
            .filter_map(|slot| match slot {
                AccountSlot::Saved(id) => Some(id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(ids, ["@a:example.org", "@b:example.org", "@c:example.org"]);
        assert_eq!(slots.len(), 3, "one core per saved account");
        std::fs::remove_dir_all(&dir).expect("remove the temp dir");
    }

    #[test]
    fn file_position_is_read_at_each_call_and_wins() {
        let path =
            std::env::temp_dir().join(format!("lattice-drive-position-{}.txt", std::process::id()));
        std::fs::write(&path, "45.0,5.0\n").expect("write the position file");
        let first = position_from(Some(&path), Some("48.8566,2.3522")).expect("a position");
        std::fs::write(&path, "43.6,1.44").expect("rewrite the position file");
        let second = position_from(Some(&path), Some("48.8566,2.3522")).expect("a position");
        std::fs::remove_file(&path).expect("remove the position file");
        assert_eq!((first.latitude, first.longitude), (45.0, 5.0));
        assert_eq!((second.latitude, second.longitude), (43.6, 1.44));
        assert_eq!(
            position_from(Some(&path), None).err(),
            Some(PositionError::Unavailable),
            "a missing file gives no position"
        );
    }
}
