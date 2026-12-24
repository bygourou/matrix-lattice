//! Custom notification sounds (W11): the account's sound files, their volume, the mention sound
//! and the per-room overrides. The metadata lives in the generic settings table under
//! `mod.notification_sounds.*`; the copied files live in the account's `sounds` directory. The
//! handler in `mod.rs` only dispatches here.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use matrix_sdk::ruma::TransactionId;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::api::extras::{
    FeatureId, NOTIFICATION_SOUND_MAX_BYTES, NOTIFICATION_SOUND_NAME_MAX_CHARS,
    NOTIFICATION_SOUND_VOLUME_DEFAULT, NOTIFICATION_SOUND_VOLUME_MAX, NotificationSound,
    NotificationSoundSettings, NotificationSoundSlot, RoomNotificationSound, SoundFile,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::{ExtrasStore, sounds_dir};

/// The settings keys of the custom notification sounds.
const KEY_DEFAULT: &str = "mod.notification_sounds.default";
const KEY_MENTION: &str = "mod.notification_sounds.mention";
const KEY_ROOMS: &str = "mod.notification_sounds.rooms";
const KEY_VOLUME: &str = "mod.notification_sounds.volume";
/// The extensions of the sound files the core accepts.
const EXTENSIONS: [&str; 5] = ["ogg", "oga", "opus", "wav", "mp3"];

/// The sound metadata kept in the settings table, by its settings key or inside the rooms map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StoredSound {
    /// The file name inside the account's sounds directory.
    file: String,
    /// The original file name shown to the user.
    name: String,
}

/// Handles `ExtrasCmd::GetNotificationSounds`.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.sounds_order.lock().await;
    let result = for_account(state, ctx, listed).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetNotificationSound`.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    slot: NotificationSoundSlot,
    room: Option<RoomId>,
    file: SoundFile,
    ctx: &CoreCtx,
) {
    let _order = state.sounds_order.lock().await;
    let result = match checked_file(file) {
        Ok((name, extension, bytes)) => {
            for_account(state, ctx, move |store, dir| {
                set_in(store, dir, slot, room.as_ref(), &name, &extension, &bytes)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::ClearNotificationSound`.
pub(super) async fn clear(
    state: &Arc<StoreState>,
    request: RequestId,
    slot: NotificationSoundSlot,
    room: Option<RoomId>,
    ctx: &CoreCtx,
) {
    let _order = state.sounds_order.lock().await;
    let result = for_account(state, ctx, move |store, dir| {
        clear_in(store, dir, slot, room.as_ref())
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetNotificationSoundVolume`.
pub(super) async fn set_volume(
    state: &Arc<StoreState>,
    request: RequestId,
    volume: u8,
    ctx: &CoreCtx,
) {
    let _order = state.sounds_order.lock().await;
    let result = if volume > NOTIFICATION_SOUND_VOLUME_MAX {
        Err(ExtrasError::InvalidSound("the volume is greater than 100"))
    } else {
        for_account(state, ctx, move |store, dir| {
            store.set_setting(KEY_VOLUME, &volume.to_string())?;
            listed(store, dir)
        })
        .await
    };
    answer(request, result, ctx);
}

/// Pushes the settings after the feature changed, so the UI (and the other accounts listening)
/// learn that custom sounds are now on or off.
pub(super) async fn push(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let _order = state.sounds_order.lock().await;
    match for_account(state, ctx, listed).await {
        Ok(settings) => ctx.emit(Event::Extras(ExtrasEvt::NotificationSounds {
            request: None,
            settings,
        })),
        Err(err) => tracing::warn!(error = %err, "notification sounds unavailable"),
    }
}

/// The settings pushed at login. A failure is logged and only skips their push.
pub(super) fn login_settings(store: &ExtrasStore, dir: &Path) -> Option<NotificationSoundSettings> {
    match listed(store, dir) {
        Ok(settings) => Some(settings),
        Err(err) => {
            tracing::warn!(error = %err, "notification sounds unreadable at login");
            None
        }
    }
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(
    request: RequestId,
    result: Result<NotificationSoundSettings, ExtrasError>,
    ctx: &CoreCtx,
) {
    match result {
        Ok(settings) => ctx.emit(Event::Extras(ExtrasEvt::NotificationSounds {
            request: Some(request),
            settings,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Runs `f` on a blocking thread with the store of the logged-in account and its sounds directory.
async fn for_account<T, F>(state: &Arc<StoreState>, ctx: &CoreCtx, f: F) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore, &Path) -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let dir = sounds_dir(&ctx.config().data_dir, &owner);
    let value = features::blocking(move || f(&store, &dir)).await?;
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::AccountChanged);
    }
    Ok(value)
}

/// Checks an imported sound file: a name of 1 to 100 characters with no control character, a
/// non-empty body of at most 2 MiB, and one of the accepted extensions. Returns the trimmed name,
/// the lowercase extension and the bytes.
fn checked_file(file: SoundFile) -> Result<(String, String, Vec<u8>), ExtrasError> {
    let name = file.name.trim();
    let max = usize::try_from(NOTIFICATION_SOUND_NAME_MAX_CHARS).unwrap_or(usize::MAX);
    if name.is_empty() {
        return Err(ExtrasError::InvalidSound("the name is empty"));
    }
    if name.chars().count() > max {
        return Err(ExtrasError::InvalidSound("the name is too long"));
    }
    if name.chars().any(char::is_control) {
        return Err(ExtrasError::InvalidSound(
            "the name has a control character",
        ));
    }
    if file.bytes.is_empty() {
        return Err(ExtrasError::InvalidSound("the file is empty"));
    }
    if file.bytes.len() > NOTIFICATION_SOUND_MAX_BYTES {
        return Err(ExtrasError::TooLarge);
    }
    let extension = Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let Some(extension) = extension.filter(|ext| EXTENSIONS.contains(&ext.as_str())) else {
        return Err(ExtrasError::InvalidSound(
            "the file is not an OGG/Opus, WAV or MP3 file",
        ));
    };
    Ok((name.to_owned(), extension, file.bytes))
}

/// The settings of the store, with the paths of the sound files that exist. A missing file is
/// left out so the fallback sound or the system sound plays instead.
fn listed(store: &ExtrasStore, dir: &Path) -> Result<NotificationSoundSettings, ExtrasError> {
    let enabled = store
        .enabled_features()?
        .contains(&FeatureId::CustomNotificationSounds);
    let volume = setting(store, KEY_VOLUME)?
        .and_then(|value| value.parse::<u8>().ok())
        .unwrap_or(NOTIFICATION_SOUND_VOLUME_DEFAULT)
        .min(NOTIFICATION_SOUND_VOLUME_MAX);
    let default = stored(store, KEY_DEFAULT)?.and_then(|sound| resolve(dir, sound));
    let mention = stored(store, KEY_MENTION)?.and_then(|sound| resolve(dir, sound));
    let mut rooms = Vec::new();
    for (room, sound) in stored_rooms(store)? {
        if let Some(sound) = resolve(dir, sound) {
            rooms.push(RoomNotificationSound {
                room: RoomId(room),
                sound,
            });
        }
    }
    Ok(NotificationSoundSettings {
        enabled,
        volume,
        default,
        mention,
        rooms,
    })
}

/// Stores a sound for `room` (or for the account-wide `slot`), copies its file and removes the
/// one it replaces. Answers with the settings after the change.
fn set_in(
    store: &ExtrasStore,
    dir: &Path,
    slot: NotificationSoundSlot,
    room: Option<&RoomId>,
    name: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<NotificationSoundSettings, ExtrasError> {
    let key = match room {
        None => key_of(slot),
        Some(_) => KEY_ROOMS,
    };
    let old = match room {
        None => stored(store, key)?,
        Some(room) => {
            let mut rooms = stored_rooms(store)?;
            rooms.remove(room.as_str())
        }
    };
    let file = format!("{}.{extension}", new_file_id());
    write_file(dir, &file, bytes)?;
    let stored_sound = StoredSound {
        file: file.clone(),
        name: name.to_owned(),
    };
    let written = match room {
        None => store
            .set_setting(key, &serde_json::to_string(&stored_sound)?)
            .map_err(ExtrasError::from),
        Some(room) => {
            let mut rooms = stored_rooms(store)?;
            rooms.insert(room.as_str().to_owned(), stored_sound);
            store
                .set_setting(KEY_ROOMS, &serde_json::to_string(&rooms)?)
                .map_err(ExtrasError::from)
        }
    };
    if let Err(err) = written {
        let _ = remove_if_exists(&dir.join(&file));
        return Err(err);
    }
    if let Some(old) = old {
        if old.file != file {
            let _ = remove_if_exists(&dir.join(&old.file));
        }
    }
    listed(store, dir)
}

/// Removes the sound of `room` (or of the account-wide `slot`) and its file. Does nothing when
/// there is none.
fn clear_in(
    store: &ExtrasStore,
    dir: &Path,
    slot: NotificationSoundSlot,
    room: Option<&RoomId>,
) -> Result<NotificationSoundSettings, ExtrasError> {
    match room {
        None => {
            let key = key_of(slot);
            let old = stored(store, key)?;
            remove_setting(store, key)?;
            if let Some(old) = old {
                let _ = remove_if_exists(&dir.join(&old.file));
            }
        }
        Some(room) => {
            let mut rooms = stored_rooms(store)?;
            let old = rooms.remove(room.as_str());
            if old.is_some() {
                store.set_setting(KEY_ROOMS, &serde_json::to_string(&rooms)?)?;
            }
            if let Some(old) = old {
                let _ = remove_if_exists(&dir.join(&old.file));
            }
        }
    }
    listed(store, dir)
}

/// The settings key of an account-wide slot.
fn key_of(slot: NotificationSoundSlot) -> &'static str {
    match slot {
        NotificationSoundSlot::Default => KEY_DEFAULT,
        NotificationSoundSlot::Mention => KEY_MENTION,
    }
}

/// The value of a setting of the store, `None` when it is not set.
fn setting(store: &ExtrasStore, key: &str) -> Result<Option<String>, ExtrasError> {
    Ok(store.with_conn(|conn| {
        conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get::<_, String>(0),
        )
        .optional()
    })?)
}

/// Removes a setting row.
fn remove_setting(store: &ExtrasStore, key: &str) -> Result<(), ExtrasError> {
    store.with_conn(|conn| conn.execute("DELETE FROM settings WHERE key = ?1", params![key]))?;
    Ok(())
}

/// One stored sound under `key`, `None` when unset or not readable.
fn stored(store: &ExtrasStore, key: &str) -> Result<Option<StoredSound>, ExtrasError> {
    Ok(setting(store, key)?.and_then(|value| serde_json::from_str(&value).ok()))
}

/// The stored per-room sounds, by room ID.
fn stored_rooms(store: &ExtrasStore) -> Result<BTreeMap<String, StoredSound>, ExtrasError> {
    Ok(setting(store, KEY_ROOMS)?
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default())
}

/// The sound pointed at in `dir`, when its file is a regular file there.
fn resolve(dir: &Path, stored: StoredSound) -> Option<NotificationSound> {
    if stored.file.is_empty() || Path::new(&stored.file).components().count() != 1 {
        return None;
    }
    let path = dir.join(&stored.file);
    let meta = fs::symlink_metadata(&path).ok()?;
    meta.file_type().is_file().then_some(NotificationSound {
        name: stored.name,
        path,
    })
}

/// A new file name stem: 16 hex characters of a UUIDv4 from the OS CSPRNG.
fn new_file_id() -> String {
    TransactionId::new().as_str().chars().take(16).collect()
}

/// Writes `bytes` to a new file `name` in `dir`, flushed to disk and readable by the owner only.
fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), ExtrasError> {
    create_private_dir(dir)?;
    let target = dir.join(name);
    let tmp = dir.join(format!("{name}.tmp"));
    let written = write_synced(&tmp, bytes).and_then(|()| {
        fs::rename(&tmp, &target)?;
        sync_dir(dir)
    });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written?;
    Ok(())
}

/// Removes `path`, unless it does not exist.
fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Creates `dir` and its missing parents. On unix only the owner may read or write it.
#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    if !fs::symlink_metadata(dir)?.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the sounds directory is not a real directory",
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Creates `dir` and its missing parents.
#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// Flushes the directory `dir`, so that a rename in it is on disk.
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Does nothing: directories cannot be flushed on this platform.
#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Creates a new file at `path`, writes `bytes` and flushes them to disk. Only the owner can
/// read or write it on unix.
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _ = remove_if_exists(path);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file: File = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "correct-horse-battery";

    fn store(dir: &Path) -> ExtrasStore {
        ExtrasStore::open(&dir.join("extras.sqlite"), KEY).unwrap()
    }

    fn sound_file(name: &str, bytes: &[u8]) -> SoundFile {
        SoundFile {
            name: name.to_owned(),
            bytes: bytes.to_vec(),
        }
    }

    #[test]
    fn checked_file_accepts_audio_extensions_and_refuses_bad_ones() {
        for name in ["ping.ogg", "ping.oga", "ping.opus", "ping.wav", "ping.mp3"] {
            assert!(checked_file(sound_file(name, &[1, 2, 3])).is_ok(), "{name}");
        }
        assert!(matches!(
            checked_file(sound_file("ping.txt", &[1])),
            Err(ExtrasError::InvalidSound(_))
        ));
        assert!(matches!(
            checked_file(sound_file(" ", &[1])),
            Err(ExtrasError::InvalidSound(_))
        ));
        assert!(matches!(
            checked_file(sound_file("ping.ogg", &[])),
            Err(ExtrasError::InvalidSound(_))
        ));
        assert!(matches!(
            checked_file(sound_file(
                "big.ogg",
                &vec![0; NOTIFICATION_SOUND_MAX_BYTES + 1]
            )),
            Err(ExtrasError::TooLarge)
        ));
    }

    #[test]
    fn set_list_override_and_clear_copy_the_file() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path());
        store
            .set_feature(FeatureId::CustomNotificationSounds, true)
            .unwrap();
        let dir = temp.path().join("sounds");
        let (name, ext, bytes) = checked_file(sound_file("Ping.ogg", b"ogg-bytes")).unwrap();
        let settings = set_in(
            &store,
            &dir,
            NotificationSoundSlot::Default,
            None,
            &name,
            &ext,
            &bytes,
        )
        .unwrap();
        assert!(settings.enabled);
        let default = settings.default.expect("default sound");
        assert_eq!(default.name, "Ping.ogg");
        assert!(default.path.exists());

        let (name, ext, bytes) = checked_file(sound_file("Mention.opus", b"mention")).unwrap();
        let settings = set_in(
            &store,
            &dir,
            NotificationSoundSlot::Mention,
            None,
            &name,
            &ext,
            &bytes,
        )
        .unwrap();
        assert_eq!(settings.mention.expect("mention").name, "Mention.opus");

        let room = RoomId::from("!room:example.org");
        let (name, ext, bytes) = checked_file(sound_file("Room.wav", b"room")).unwrap();
        let settings = set_in(
            &store,
            &dir,
            NotificationSoundSlot::Default,
            Some(&room),
            &name,
            &ext,
            &bytes,
        )
        .unwrap();
        assert_eq!(settings.rooms.len(), 1);
        let old_room_file = settings.rooms[0].sound.path.clone();
        assert!(old_room_file.exists());

        // Replacing a room sound removes the old file.
        let (name, ext, bytes) = checked_file(sound_file("New.wav", b"new")).unwrap();
        let settings = set_in(
            &store,
            &dir,
            NotificationSoundSlot::Default,
            Some(&room),
            &name,
            &ext,
            &bytes,
        )
        .unwrap();
        assert_eq!(settings.rooms[0].sound.name, "New.wav");
        assert!(!old_room_file.exists());

        let settings = clear_in(&store, &dir, NotificationSoundSlot::Default, Some(&room)).unwrap();
        assert!(settings.rooms.is_empty());
        let settings = clear_in(&store, &dir, NotificationSoundSlot::Default, None).unwrap();
        assert!(settings.default.is_none());
        assert!(settings.mention.is_some());
    }

    #[test]
    fn volume_defaults_and_clamps_to_the_documented_max() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path());
        let dir = temp.path().join("sounds");
        assert_eq!(
            listed(&store, &dir).unwrap().volume,
            NOTIFICATION_SOUND_VOLUME_DEFAULT
        );
        store.set_setting(KEY_VOLUME, "250").unwrap();
        let settings = listed(&store, &dir).unwrap();
        assert_eq!(settings.volume, NOTIFICATION_SOUND_VOLUME_MAX);
    }
}
