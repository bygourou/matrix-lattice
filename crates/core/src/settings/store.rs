//! The settings store: device settings in a JSON file, account settings mirrored from
//! account data, room settings in memory. Every level is a flat object (setting name →
//! value). Keys this client does not know are kept, so other clients' settings survive.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value};

use crate::api::RoomId;
use crate::api::settings::SettingLevel;

use super::SettingsError;

/// A flat object: setting name → value.
type Values = Map<String, Value>;

/// Settings of every level. Thread-safe; device writes reach the disk before memory changes.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    inner: Mutex<Inner>,
}

/// The in-memory maps behind the lock.
#[derive(Debug, Default)]
struct Inner {
    device: Values,
    account: Values,
    rooms: HashMap<RoomId, Values>,
}

impl SettingsStore {
    /// Opens the device settings at `path`. A missing file is empty; a corrupt file is an
    /// error and is left untouched.
    pub fn open(path: PathBuf) -> Result<Self, SettingsError> {
        let device = read_device_file(&path)?;
        Ok(Self {
            path,
            inner: Mutex::new(Inner {
                device,
                ..Inner::default()
            }),
        })
    }

    /// The value of `key` at `level`, or `None` when absent.
    pub fn get(&self, level: &SettingLevel, key: &str) -> Option<Value> {
        self.read(level, |values| values.and_then(|v| v.get(key).cloned()))
    }

    /// Every setting of `level`, sorted by name.
    pub fn all(&self, level: &SettingLevel) -> BTreeMap<String, Value> {
        self.read(level, |values| {
            values
                .map(|v| v.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default()
        })
    }

    /// Sets `key` at `level`. Returns `false` when the value was already equal.
    pub fn set(
        &self,
        level: &SettingLevel,
        key: &str,
        value: Value,
    ) -> Result<bool, SettingsError> {
        self.update(level, key, Some(value))
    }

    /// Removes `key` at `level`. Returns `false` when it was absent.
    pub fn unset(&self, level: &SettingLevel, key: &str) -> Result<bool, SettingsError> {
        self.update(level, key, None)
    }

    /// Replaces the account settings with the server content (sync echo). Returns each key
    /// whose value changed, with its new value (`None` when removed), sorted by name.
    pub fn apply_account_data(&self, content: Values) -> Vec<(String, Option<Value>)> {
        let mut inner = self.lock();
        let old = std::mem::replace(&mut inner.account, content);
        let keys: BTreeSet<&String> = old.keys().chain(inner.account.keys()).collect();
        keys.into_iter()
            .filter_map(|key| {
                let new = inner.account.get(key);
                (old.get(key) != new).then(|| (key.clone(), new.cloned()))
            })
            .collect()
    }

    /// The full account settings, to write back to account data (unknown keys included).
    pub fn account_content(&self) -> Values {
        self.lock().account.clone()
    }

    /// Runs `f` on the map of `level` (`None` for a room with no settings yet).
    fn read<T>(&self, level: &SettingLevel, f: impl FnOnce(Option<&Values>) -> T) -> T {
        let inner = self.lock();
        let values = match level {
            SettingLevel::Device => Some(&inner.device),
            SettingLevel::Account => Some(&inner.account),
            SettingLevel::Room(room) => inner.rooms.get(room),
        };
        f(values)
    }

    /// Sets (`value` = `Some`) or removes (`None`) `key` at `level`. Returns `false` when
    /// nothing changes, without touching the map or the disk. A device change is written
    /// to disk while the lock is held; if the write fails, the old value is put back.
    fn update(
        &self,
        level: &SettingLevel,
        key: &str,
        value: Option<Value>,
    ) -> Result<bool, SettingsError> {
        let mut inner = self.lock();
        let Inner {
            device,
            account,
            rooms,
        } = &mut *inner;
        match level {
            SettingLevel::Device => {
                if device.get(key) == value.as_ref() {
                    return Ok(false);
                }
                let previous = replace_key(device, key, value);
                if let Err(err) = write_device_file(&self.path, device) {
                    replace_key(device, key, previous);
                    return Err(err);
                }
                Ok(true)
            }
            SettingLevel::Account => {
                if account.get(key) == value.as_ref() {
                    return Ok(false);
                }
                replace_key(account, key, value);
                Ok(true)
            }
            SettingLevel::Room(room) => {
                if rooms.get(room).and_then(|values| values.get(key)) == value.as_ref() {
                    return Ok(false);
                }
                let values = rooms.entry(room.clone()).or_default();
                replace_key(values, key, value);
                if values.is_empty() {
                    rooms.remove(room);
                }
                Ok(true)
            }
        }
    }

    /// Locks the maps. A poisoned lock is still usable: every write is a whole-map swap or
    /// a single insert/remove, so no half-written state is observable.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Reads the device file. Missing is empty; anything that is not a JSON object is corrupt.
fn read_device_file(path: &Path) -> Result<Values, SettingsError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Values::new()),
        Err(err) => return Err(io_error(err)),
    };
    serde_json::from_str::<Values>(&text)
        .map_err(|err| SettingsError::Corrupt(format!("{}: {err}", path.display())))
}

/// Sets (`Some`) or removes (`None`) `key` in `map`. Returns the value it replaced.
fn replace_key(map: &mut Values, key: &str, value: Option<Value>) -> Option<Value> {
    match value {
        Some(value) => map.insert(key.to_owned(), value),
        None => map.remove(key),
    }
}

/// Writes the device file atomically: a synced temporary file in the same directory, then a
/// rename over the old file. The temporary file is removed when a step fails.
fn write_device_file(path: &Path, values: &Values) -> Result<(), SettingsError> {
    let text =
        serde_json::to_string_pretty(values).map_err(|err| SettingsError::Io(err.to_string()))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(io_error)?;
    }
    let tmp = tmp_path(path);
    let written = write_synced(&tmp, text.as_bytes()).and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written.map_err(io_error)
}

/// Creates `path` with `bytes` and flushes them to disk.
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// The temporary file of `path`: the same name with `.tmp` appended, in the same directory.
fn tmp_path(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}

fn io_error(err: io::Error) -> SettingsError {
    SettingsError::Io(err.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Opens the device file `settings.json` inside `dir`, which the caller keeps alive.
    fn open_in(dir: &tempfile::TempDir) -> SettingsStore {
        SettingsStore::open(dir.path().join("settings.json")).unwrap()
    }

    /// Unwraps a JSON object literal into the flat map the store works with.
    fn object(value: Value) -> Values {
        let Value::Object(map) = value else {
            panic!("not a JSON object: {value}");
        };
        map
    }

    #[test]
    fn set_device_persists_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = SettingsStore::open(path.clone()).unwrap();

        assert!(
            store
                .set(&SettingLevel::Device, "theme", json!("dark"))
                .unwrap()
        );
        let reopened = SettingsStore::open(path).unwrap();

        assert_eq!(
            reopened.get(&SettingLevel::Device, "theme"),
            Some(json!("dark"))
        );
    }

    #[test]
    fn set_same_value_reports_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_in(&dir);

        assert!(
            store
                .set(&SettingLevel::Device, "zoom", json!(1.5))
                .unwrap()
        );
        assert!(
            !store
                .set(&SettingLevel::Device, "zoom", json!(1.5))
                .unwrap()
        );
        assert!(store.set(&SettingLevel::Device, "zoom", json!(2)).unwrap());
    }

    #[test]
    fn unset_missing_key_reports_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_in(&dir);

        assert!(!store.unset(&SettingLevel::Device, "missing").unwrap());
        store.set(&SettingLevel::Device, "key", json!(1)).unwrap();
        assert!(store.unset(&SettingLevel::Device, "key").unwrap());
        assert_eq!(store.get(&SettingLevel::Device, "key"), None);
    }

    #[test]
    fn open_corrupt_file_errors_and_keeps_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{ not json").unwrap();

        let err = SettingsStore::open(path.clone()).unwrap_err();

        assert!(matches!(err, SettingsError::Corrupt(_)), "{err:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json");
    }

    #[test]
    fn apply_account_data_reports_changed_keys() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_in(&dir);
        store.apply_account_data(object(json!({"a": 1, "b": 2})));

        let changed = store.apply_account_data(object(json!({"a": 1, "b": 3, "c": 4})));
        assert_eq!(
            changed,
            vec![
                ("b".to_owned(), Some(json!(3))),
                ("c".to_owned(), Some(json!(4))),
            ]
        );

        let changed = store.apply_account_data(object(json!({"a": 1, "c": 4})));
        assert_eq!(changed, vec![("b".to_owned(), None)]);
    }

    #[test]
    fn account_content_keeps_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_in(&dir);
        store.apply_account_data(object(json!({
            "im.custom.thing": {"nested": true},
            "theme": "dark"
        })));

        store
            .set(&SettingLevel::Account, "theme", json!("light"))
            .unwrap();
        let content = store.account_content();

        assert_eq!(
            content.get("im.custom.thing"),
            Some(&json!({"nested": true}))
        );
        assert_eq!(content.get("theme"), Some(&json!("light")));
    }

    #[test]
    fn room_levels_are_independent() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_in(&dir);
        let kitchen = SettingLevel::Room(RoomId::from("!kitchen:example.org"));
        let hall = SettingLevel::Room(RoomId::from("!hall:example.org"));

        store.set(&kitchen, "density", json!(2)).unwrap();
        store.set(&hall, "density", json!(5)).unwrap();

        assert_eq!(store.get(&kitchen, "density"), Some(json!(2)));
        assert_eq!(store.get(&hall, "density"), Some(json!(5)));
        assert_eq!(store.get(&SettingLevel::Device, "density"), None);
        assert_eq!(store.get(&SettingLevel::Account, "density"), None);
    }

    #[test]
    fn device_unset_persists_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = SettingsStore::open(path.clone()).unwrap();
        store.set(&SettingLevel::Device, "zoom", json!(2)).unwrap();

        assert!(store.unset(&SettingLevel::Device, "zoom").unwrap());
        let reopened = SettingsStore::open(path).unwrap();

        assert_eq!(reopened.get(&SettingLevel::Device, "zoom"), None);
    }

    #[test]
    fn all_returns_every_setting_of_level() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_in(&dir);
        let room = SettingLevel::Room(RoomId::from("!r:example.org"));
        store.set(&SettingLevel::Device, "b", json!(2)).unwrap();
        store.set(&SettingLevel::Device, "a", json!(1)).unwrap();
        store.set(&room, "x", json!(true)).unwrap();

        let device = store.all(&SettingLevel::Device);

        assert_eq!(
            device,
            BTreeMap::from([("a".to_owned(), json!(1)), ("b".to_owned(), json!(2))])
        );
        assert_eq!(
            store.all(&room),
            BTreeMap::from([("x".to_owned(), json!(true))])
        );
        assert!(
            store
                .all(&SettingLevel::Room(RoomId::from("!none:x")))
                .is_empty()
        );
    }

    #[test]
    fn failed_device_write_keeps_memory_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = SettingsStore::open(path.clone()).unwrap();
        store
            .set(&SettingLevel::Device, "theme", json!("dark"))
            .unwrap();
        // A directory at the temporary file's path makes the write fail.
        fs::create_dir(tmp_path(&path)).unwrap();

        let set_err = store
            .set(&SettingLevel::Device, "theme", json!("light"))
            .unwrap_err();
        let unset_err = store.unset(&SettingLevel::Device, "theme").unwrap_err();

        assert!(matches!(set_err, SettingsError::Io(_)), "{set_err:?}");
        assert!(matches!(unset_err, SettingsError::Io(_)), "{unset_err:?}");
        assert_eq!(
            store.get(&SettingLevel::Device, "theme"),
            Some(json!("dark"))
        );
        // Once the obstacle is gone, the same write goes through and reaches the disk.
        fs::remove_dir(tmp_path(&path)).unwrap();
        assert!(
            store
                .set(&SettingLevel::Device, "theme", json!("light"))
                .unwrap()
        );
        let reopened = SettingsStore::open(path).unwrap();
        assert_eq!(
            reopened.get(&SettingLevel::Device, "theme"),
            Some(json!("light"))
        );
    }
}
