//! The encrypted extras store (W10): one SQLCipher file per account, with a random passphrase
//! kept in the keyring. Features, hidden rooms, pinned rooms and hidden room list sections are rows
//! of the `features`, `hidden_rooms`, `pinned_rooms` and `hidden_sections` tables.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use matrix_sdk::ruma::TransactionId;
use rusqlite::{Connection, params};

use super::error::ExtrasError;
use crate::api::RoomId;
use crate::api::extras::{FeatureId, HiddenRoom, RoomListSection};
use crate::ports::{PortError, SecretStore};

/// Directory under the data dir holding one directory per account.
const EXTRAS_DIR: &str = "extras";
/// File name of the store inside the account directory.
const FILE_NAME: &str = "extras.sqlite";

/// Schema migrations, applied in order. Migration `n` (1-based) brings `PRAGMA user_version`
/// from `n - 1` to `n`. Only append to this list: a store already written carries its version.
const MIGRATIONS: &[&str] = &[
    "CREATE TABLE features (id TEXT PRIMARY KEY NOT NULL, enabled INTEGER NOT NULL)",
    "CREATE TABLE hidden_rooms (room_id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, hidden_at INTEGER NOT NULL)",
    "CREATE TABLE pinned_rooms (room_id TEXT PRIMARY KEY NOT NULL, position INTEGER NOT NULL)",
    "CREATE TABLE hidden_sections (section TEXT PRIMARY KEY NOT NULL)",
];

/// The encrypted extras store of one account. Shared between the commands and the watcher.
#[derive(Debug)]
pub struct ExtrasStore {
    conn: Mutex<Connection>,
}

impl ExtrasStore {
    /// Opens (or creates) the store at `path`, unlocks it with `key` and migrates it to the
    /// latest schema. A wrong key, or a schema newer than this build, is reported as
    /// [`ExtrasError::Unreadable`].
    pub fn open(path: &Path, key: &str) -> Result<Self, ExtrasError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "key", key)?;
        // SQLCipher only checks the key when it reads the file: a wrong key fails here.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
            .map_err(|err| ExtrasError::Unreadable(err.to_string()))?;
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// The enabled features, in [`FeatureId::ALL`] order. Unknown keys are ignored.
    pub fn enabled_features(&self) -> Result<Vec<FeatureId>, ExtrasError> {
        let rows = self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT id, enabled FROM features")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })?;
        let on: HashSet<FeatureId> = rows
            .iter()
            .filter(|(_, enabled)| *enabled)
            .filter_map(|(key, _)| FeatureId::from_key(key))
            .collect();
        Ok(FeatureId::ALL
            .into_iter()
            .filter(|feature| on.contains(feature))
            .collect())
    }

    /// Stores the state of one feature (inserts the row or updates it).
    pub fn set_feature(&self, feature: FeatureId, enabled: bool) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO features (id, enabled) VALUES (?1, ?2) \
                 ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled",
                params![feature.key(), enabled],
            )
        })?;
        Ok(())
    }

    /// Hides a room, or updates its name and hiding time when it is already hidden.
    pub fn hide_room(&self, room: &RoomId, name: &str) -> Result<(), ExtrasError> {
        let hidden_at = now_millis();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO hidden_rooms (room_id, name, hidden_at) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(room_id) DO UPDATE SET name = excluded.name, \
                 hidden_at = excluded.hidden_at",
                params![room.as_str(), name, hidden_at],
            )
        })?;
        Ok(())
    }

    /// Shows a room again. Does nothing when it is not hidden.
    pub fn unhide_room(&self, room: &RoomId) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM hidden_rooms WHERE room_id = ?1",
                params![room.as_str()],
            )
        })?;
        Ok(())
    }

    /// The hidden rooms, sorted by name (case-insensitive) then by ID.
    pub fn hidden_rooms(&self) -> Result<Vec<HiddenRoom>, ExtrasError> {
        let mut rooms = self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT room_id, name FROM hidden_rooms")?;
            let rows = stmt.query_map([], |row| {
                Ok(HiddenRoom {
                    room: RoomId(row.get::<_, String>(0)?),
                    name: row.get::<_, String>(1)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })?;
        rooms.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.room.cmp(&b.room))
        });
        Ok(rooms)
    }

    /// Pins a room at the end of the pin order. Does nothing when it is already pinned, so it
    /// keeps its position.
    pub fn pin_room(&self, room: &RoomId) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            // `WHERE true` keeps SQLite from reading `ON CONFLICT` as a join constraint.
            conn.execute(
                "INSERT INTO pinned_rooms (room_id, position) \
                 SELECT ?1, COALESCE(MAX(position), -1) + 1 FROM pinned_rooms WHERE true \
                 ON CONFLICT(room_id) DO NOTHING",
                params![room.as_str()],
            )
        })?;
        Ok(())
    }

    /// Unpins a room. Does nothing when it is not pinned.
    pub fn unpin_room(&self, room: &RoomId) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM pinned_rooms WHERE room_id = ?1",
                params![room.as_str()],
            )
        })?;
        Ok(())
    }

    /// The pinned rooms, in pin order.
    pub fn pinned_rooms(&self) -> Result<Vec<RoomId>, ExtrasError> {
        let ids = self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT room_id FROM pinned_rooms ORDER BY position")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })?;
        Ok(ids.into_iter().map(RoomId).collect())
    }

    /// Hides a room list section, or shows it again. Showing a visible section and hiding a hidden
    /// one do nothing.
    pub fn set_section_visible(
        &self,
        section: RoomListSection,
        visible: bool,
    ) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            if visible {
                conn.execute(
                    "DELETE FROM hidden_sections WHERE section = ?1",
                    params![section.key()],
                )
            } else {
                conn.execute(
                    "INSERT OR IGNORE INTO hidden_sections (section) VALUES (?1)",
                    params![section.key()],
                )
            }
        })?;
        Ok(())
    }

    /// The hidden room list sections, in [`RoomListSection::ALL`] order. Unknown keys are ignored.
    pub fn hidden_sections(&self) -> Result<Vec<RoomListSection>, ExtrasError> {
        let keys = self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT section FROM hidden_sections")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })?;
        let hidden: HashSet<RoomListSection> = keys
            .iter()
            .filter_map(|key| RoomListSection::from_key(key))
            .collect();
        Ok(RoomListSection::ALL
            .into_iter()
            .filter(|section| hidden.contains(section))
            .collect())
    }

    /// Runs `f` on the connection. For the features that come later: they add their queries
    /// here, so the lock and the error mapping live in one place.
    pub(crate) fn with_conn<T>(
        &self,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, ExtrasError> {
        // A panic while holding the lock leaves the connection usable: recover it.
        let conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(f(&conn)?)
    }
}

/// Applies every migration past the version recorded in the file, each in its own transaction.
/// A file recorded at a newer version than [`MIGRATIONS`] is refused, not downgraded.
fn migrate(conn: &mut Connection) -> Result<(), ExtrasError> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let latest = i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX);
    if current > latest {
        return Err(ExtrasError::Unreadable(
            "store written by a newer version".to_owned(),
        ));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate() {
        let version = i64::try_from(index + 1).unwrap_or(i64::MAX);
        if version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

/// Where the store of `user_id` lives: `<data_dir>/extras/<hex of user id>/extras.sqlite`.
/// The hex encoding keeps any user id to one safe path component.
pub(crate) fn store_path(data_dir: &Path, user_id: &str) -> PathBuf {
    data_dir.join(EXTRAS_DIR).join(hex(user_id)).join(FILE_NAME)
}

/// Milliseconds since the Unix epoch, 0 when the clock is before it.
fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Lowercase hex of the bytes of `text`.
fn hex(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The store passphrase of `user_id`: the one in the keyring, or a new one stored there when
/// there is none. `store_exists` tells whether the store file is already on disk: if it is and
/// the keyring has no passphrase, a new one could never open it, so [`ExtrasError::KeyMissing`]
/// is returned and nothing is written.
pub(crate) fn passphrase(
    secrets: &dyn SecretStore,
    user_id: &str,
    store_exists: bool,
) -> Result<String, ExtrasError> {
    let key = format!("{user_id}/extras-passphrase");
    let existing = secrets.get(&key).map_err(keyring_error)?;
    if let Some(existing) = existing.filter(|value| !value.is_empty()) {
        return Ok(existing);
    }
    if store_exists {
        return Err(ExtrasError::KeyMissing);
    }
    let fresh = new_password();
    secrets.set(&key, &fresh).map_err(keyring_error)?;
    Ok(fresh)
}

/// 72 random characters: two `TransactionId::new()` strings, each a hyphenated UUIDv4 (36
/// characters, ruma-common `rand` feature), drawn from the OS CSPRNG.
fn new_password() -> String {
    format!(
        "{}{}",
        TransactionId::new().as_str(),
        TransactionId::new().as_str()
    )
}

fn keyring_error(err: PortError) -> ExtrasError {
    ExtrasError::Keyring(err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::MemorySecrets;

    const KEY: &str = "correct-horse-battery";

    /// The `user_version` of an open store.
    fn schema_version(store: &ExtrasStore) -> i64 {
        store
            .with_conn(|conn| conn.pragma_query_value(None, "user_version", |row| row.get(0)))
            .unwrap()
    }

    #[test]
    fn open_migrates_new_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(
            schema_version(&store),
            i64::try_from(MIGRATIONS.len()).unwrap()
        );
    }

    #[test]
    fn open_refuses_store_from_newer_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .with_conn(|conn| conn.pragma_update(None, "user_version", 99))
            .unwrap();
        drop(store);

        let err = ExtrasStore::open(&path, KEY).err();

        assert!(
            matches!(err, Some(ExtrasError::Unreadable(_))),
            "newer schema was not refused: {err:?}"
        );
    }

    #[test]
    fn store_file_is_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store.set_feature(FeatureId::Themes, true).unwrap();
        drop(store);

        let head = fs::read(&path).unwrap();

        assert_ne!(head.get(..16), Some(&b"SQLite format 3\0"[..]));
    }

    #[test]
    fn open_fails_with_wrong_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        drop(ExtrasStore::open(&path, KEY).unwrap());

        let err = ExtrasStore::open(&path, "another-passphrase").err();

        assert!(
            matches!(err, Some(ExtrasError::Unreadable(_))),
            "wrong key was not reported as unreadable: {err:?}"
        );
    }

    #[test]
    fn set_feature_round_trips_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store.set_feature(FeatureId::PinRooms, true).unwrap();
        store.set_feature(FeatureId::Themes, true).unwrap();
        store.set_feature(FeatureId::Themes, false).unwrap();
        drop(store);

        let reopened = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(
            reopened.enabled_features().unwrap(),
            vec![FeatureId::PinRooms]
        );
    }

    #[test]
    fn enabled_features_ignores_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store.set_feature(FeatureId::Themes, true).unwrap();
        store.set_feature(FeatureId::GifPicker, true).unwrap();
        store
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO features (id, enabled) VALUES ('removed-mod', 1)",
                    [],
                )
            })
            .unwrap();

        let enabled = store.enabled_features().unwrap();

        // Known keys only, in ALL order (GifPicker comes before Themes).
        assert_eq!(enabled, vec![FeatureId::GifPicker, FeatureId::Themes]);
    }

    #[test]
    fn passphrase_is_created_once() {
        let secrets = MemorySecrets::default();

        let first = passphrase(&secrets, "@alice:example.org", false).unwrap();
        let second = passphrase(&secrets, "@alice:example.org", false).unwrap();

        assert!(!first.is_empty());
        assert_eq!(first, second);
    }

    #[test]
    fn passphrase_missing_for_existing_store_is_refused() {
        let secrets = MemorySecrets::default();

        let result = passphrase(&secrets, "@alice:example.org", true);

        assert!(
            matches!(result, Err(ExtrasError::KeyMissing)),
            "a new passphrase was minted for an existing store"
        );
        assert_eq!(
            secrets.get("@alice:example.org/extras-passphrase").unwrap(),
            None,
            "a passphrase was written"
        );
    }

    #[test]
    fn hide_room_again_updates_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let room = RoomId::from("!general:example.org");

        store.hide_room(&room, "General").unwrap();
        store.hide_room(&room, "Renamed").unwrap();

        assert_eq!(
            store.hidden_rooms().unwrap(),
            vec![HiddenRoom {
                room,
                name: "Renamed".to_owned(),
            }]
        );
    }

    #[test]
    fn migration_v1_to_v2_keeps_features() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the first version: the features table only.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute(
                "INSERT INTO features (id, enabled) VALUES (?1, 1)",
                params![FeatureId::PinRooms.key()],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 4);
        assert_eq!(store.enabled_features().unwrap(), vec![FeatureId::PinRooms]);
        let room = RoomId::from("!general:example.org");
        store.hide_room(&room, "General").unwrap();
        assert_eq!(store.hidden_rooms().unwrap().len(), 1);
    }

    #[test]
    fn migration_v2_to_v3_keeps_hidden_rooms() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the second version: the features and hidden rooms tables.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.execute_batch(MIGRATIONS[1]).unwrap();
            conn.pragma_update(None, "user_version", 2).unwrap();
            conn.execute(
                "INSERT INTO hidden_rooms (room_id, name, hidden_at) VALUES (?1, 'General', 0)",
                params!["!general:example.org"],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 4);
        assert_eq!(
            store.hidden_rooms().unwrap(),
            vec![HiddenRoom {
                room: RoomId::from("!general:example.org"),
                name: "General".to_owned(),
            }]
        );
        assert!(store.pinned_rooms().unwrap().is_empty());
        store.pin_room(&RoomId::from("!a:example.org")).unwrap();
        assert_eq!(store.pinned_rooms().unwrap().len(), 1);
    }

    #[test]
    fn migration_v3_to_v4_keeps_pinned_rooms() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the third version: the features, hidden and pinned rooms tables.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.execute_batch(MIGRATIONS[1]).unwrap();
            conn.execute_batch(MIGRATIONS[2]).unwrap();
            conn.pragma_update(None, "user_version", 3).unwrap();
            conn.execute(
                "INSERT INTO pinned_rooms (room_id, position) VALUES ('!a:example.org', 0)",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 4);
        assert_eq!(
            store.pinned_rooms().unwrap(),
            vec![RoomId::from("!a:example.org")]
        );
        assert!(store.hidden_sections().unwrap().is_empty());
        store
            .set_section_visible(RoomListSection::Unreads, false)
            .unwrap();
        assert_eq!(
            store.hidden_sections().unwrap(),
            vec![RoomListSection::Unreads]
        );
    }

    #[test]
    fn sections_all_visible_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert!(store.hidden_sections().unwrap().is_empty());
    }

    #[test]
    fn hide_then_show_section() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();

        store
            .set_section_visible(RoomListSection::Unreads, false)
            .unwrap();
        store
            .set_section_visible(RoomListSection::Unreads, false)
            .unwrap();
        assert_eq!(
            store.hidden_sections().unwrap(),
            vec![RoomListSection::Unreads]
        );

        store
            .set_section_visible(RoomListSection::Unreads, true)
            .unwrap();
        assert!(store.hidden_sections().unwrap().is_empty());
    }

    #[test]
    fn hidden_sections_in_all_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .set_section_visible(RoomListSection::Latest, false)
            .unwrap();
        store
            .set_section_visible(RoomListSection::Unreads, false)
            .unwrap();
        store
            .set_section_visible(RoomListSection::Invites, false)
            .unwrap();
        store
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO hidden_sections (section) VALUES ('removed-chip')",
                    [],
                )
            })
            .unwrap();

        let hidden = store.hidden_sections().unwrap();

        // ALL order (Unreads before Invites before Latest), unknown keys ignored.
        assert_eq!(
            hidden,
            vec![
                RoomListSection::Unreads,
                RoomListSection::Invites,
                RoomListSection::Latest,
            ]
        );
    }

    #[test]
    fn pin_rooms_keep_pin_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let (b, a, c) = (
            RoomId::from("!b:example.org"),
            RoomId::from("!a:example.org"),
            RoomId::from("!c:example.org"),
        );

        store.pin_room(&b).unwrap();
        store.pin_room(&a).unwrap();
        store.pin_room(&c).unwrap();
        drop(store);
        let reopened = ExtrasStore::open(&path, KEY).unwrap();

        // Pin order, not ID order, and kept after a reopen.
        assert_eq!(reopened.pinned_rooms().unwrap(), vec![b, a, c]);
    }

    #[test]
    fn pin_twice_keeps_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let (a, b) = (
            RoomId::from("!a:example.org"),
            RoomId::from("!b:example.org"),
        );

        store.pin_room(&a).unwrap();
        store.pin_room(&b).unwrap();
        store.pin_room(&a).unwrap();

        assert_eq!(store.pinned_rooms().unwrap(), vec![a, b]);
    }

    #[test]
    fn unpin_removes_room() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let (a, b) = (
            RoomId::from("!a:example.org"),
            RoomId::from("!b:example.org"),
        );
        store.pin_room(&a).unwrap();
        store.pin_room(&b).unwrap();

        store.unpin_room(&a).unwrap();
        store.unpin_room(&a).unwrap();

        assert_eq!(store.pinned_rooms().unwrap(), vec![b]);
    }
}
