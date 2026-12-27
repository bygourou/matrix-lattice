//! The encrypted extras store (W10): one SQLCipher file per account, with a random passphrase
//! kept in the keyring. Features, hidden rooms, pinned rooms, hidden room list sections, saved
//! messages, the GIF provider and the favourite GIFs are rows of the `features`, `hidden_rooms`,
//! `pinned_rooms`, `hidden_sections`, `saved_messages`, `gif_settings` and `gif_favourites` tables.
//! The forced presence mode, the message logger limits and the Autocorrect settings are rows of the
//! generic `settings` table (key/value). The message logger keeps its messages in the
//! `logged_messages` table. The Autocorrect ignored matches and disabled rules are in the
//! `autocorrect_ignored` and `autocorrect_disabled_rules` tables. The themes (the bundled ones and
//! the user's) are the rows of the `themes` table, with dense positions from 0.
//! GIF and LanguageTool API keys are not in the store: they are in the keyring (see `gif.rs` and
//! `autocorrect.rs`).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use matrix_sdk::ruma::TransactionId;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::error::ExtrasError;
use super::logger::Limits;
use super::mods::SCHEMAS;
use crate::api::extras::{
    DeletedMessage, FeatureId, Gif, GifProvider, HiddenRoom, ModChoice, RoomListSection,
    SavedMessage, SplitSettings, StatusMode, StoredTheme, THEME_BUNDLED, ThemeText,
    is_bundled_theme,
};
use crate::api::{EventId, MxcUri, RoomId, UserId};
use crate::ports::{PortError, SecretStore};

/// Directory under the data dir holding one directory per account.
pub(super) const EXTRAS_DIR: &str = "extras";
/// File name of the store inside the account directory.
const FILE_NAME: &str = "extras.sqlite";
/// Directory of the theme background images inside the account directory.
const THEMES_DIR: &str = "themes";
/// Directory of the custom notification sounds inside the account directory.
const SOUNDS_DIR: &str = "sounds";

/// The shared schema migrations, applied in order. Migration `n` (1-based) brings
/// `PRAGMA user_version` from `n - 1` to `n`. This list is closed: a mod's tables go in its own
/// [`ModHooks::MIGRATIONS`](super::mods::ModHooks), so two branches never take the same number.
const MIGRATIONS: &[&str] = &[
    "CREATE TABLE features (id TEXT PRIMARY KEY NOT NULL, enabled INTEGER NOT NULL)",
    "CREATE TABLE hidden_rooms (room_id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, hidden_at INTEGER NOT NULL)",
    "CREATE TABLE pinned_rooms (room_id TEXT PRIMARY KEY NOT NULL, position INTEGER NOT NULL)",
    "CREATE TABLE hidden_sections (section TEXT PRIMARY KEY NOT NULL)",
    "CREATE TABLE saved_messages (room_id TEXT NOT NULL, event_id TEXT NOT NULL, room_name TEXT NOT NULL, sender TEXT NOT NULL, sender_name TEXT NOT NULL, sender_avatar TEXT, ts INTEGER NOT NULL, body TEXT NOT NULL, formatted_body TEXT, saved_at INTEGER NOT NULL, PRIMARY KEY (room_id, event_id))",
    "CREATE TABLE gif_settings (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)",
    "CREATE TABLE gif_favourites (provider TEXT NOT NULL, id TEXT NOT NULL, gif TEXT NOT NULL, added_at INTEGER NOT NULL, PRIMARY KEY (provider, id))",
    "CREATE TABLE settings (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)",
    "CREATE TABLE logged_messages (event_id TEXT PRIMARY KEY NOT NULL, room TEXT NOT NULL, sender TEXT NOT NULL, body TEXT NOT NULL, formatted_body TEXT, ts INTEGER NOT NULL, seq INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0, dismissed INTEGER NOT NULL DEFAULT 0); CREATE INDEX logged_messages_seq ON logged_messages (seq)",
    "CREATE TABLE subscriptions (id INTEGER PRIMARY KEY AUTOINCREMENT, room_id TEXT NOT NULL, word TEXT NOT NULL, word_key TEXT NOT NULL, days INTEGER NOT NULL, seen_ms INTEGER NOT NULL DEFAULT 0, created_ms INTEGER NOT NULL, UNIQUE (room_id, word_key)); CREATE TABLE subscription_matches (subscription_id INTEGER NOT NULL, event_id TEXT NOT NULL, sender TEXT NOT NULL, body TEXT NOT NULL, ts INTEGER NOT NULL, arrived_ms INTEGER NOT NULL, edit_id TEXT NULL, PRIMARY KEY (subscription_id, event_id));CREATE INDEX subscription_matches_ts ON subscription_matches (subscription_id, ts)",
    "CREATE TABLE autocorrect_ignored (rule TEXT NOT NULL, text TEXT NOT NULL, PRIMARY KEY (rule, text)); CREATE TABLE autocorrect_disabled_rules (rule TEXT PRIMARY KEY NOT NULL)",
    "CREATE TABLE themes (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, enabled INTEGER NOT NULL, position INTEGER NOT NULL, json TEXT NOT NULL)",
    "CREATE TABLE timed_mutes (room TEXT PRIMARY KEY NOT NULL, previous_mode TEXT NOT NULL, until_ms INTEGER)",
    "CREATE TABLE text_rules (id INTEGER PRIMARY KEY AUTOINCREMENT, position INTEGER NOT NULL, pattern TEXT NOT NULL, replacement TEXT NOT NULL, is_regex INTEGER NOT NULL, enabled INTEGER NOT NULL)",
    "CREATE TABLE thread_members (event_id TEXT PRIMARY KEY NOT NULL, room_id TEXT NOT NULL, root_id TEXT NOT NULL)",
    "CREATE TABLE custom_commands (id INTEGER PRIMARY KEY AUTOINCREMENT, position INTEGER NOT NULL, name TEXT NOT NULL, expansion TEXT NOT NULL, send_immediately INTEGER NOT NULL)",
];

/// A timed mute of the store: the notification mode the room had before (as a key of the mute
/// module), and when the mute ends. `until_ms` is `None` for a mute that lasts until the user turns
/// the notifications back on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StoredMute {
    /// The muted room.
    pub(super) room: RoomId,
    /// The key of the notification mode to restore.
    pub(super) previous: String,
    /// When the mute ends, in milliseconds since the Unix epoch.
    pub(super) until_ms: Option<u64>,
}

/// Settings keys of the message logger limits.
const LOGGER_MAX_ENTRIES: &str = "logger.max_entries";
/// Settings key of the logger body limit.
const LOGGER_MAX_BODY: &str = "logger.max_body";

/// A message the logger keeps: the text of a `m.room.message` the feature saw. Its `Debug` prints
/// the IDs and the body length, never the text.
#[derive(Clone, PartialEq)]
pub struct LoggedMessage {
    /// The room of the message.
    pub room: RoomId,
    /// The message (for an edit: the original message, not the edit).
    pub event: EventId,
    /// The sender of the message.
    pub sender: UserId,
    /// The plain text, already cut to the body limit.
    pub body: String,
    /// The HTML, already dropped when over the body limit.
    pub formatted_body: Option<String>,
    /// When the message was sent, in milliseconds since the Unix epoch.
    pub ts_ms: u64,
}

impl std::fmt::Debug for LoggedMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoggedMessage")
            .field("room", &self.room)
            .field("event", &self.event)
            .field("sender", &self.sender)
            .field("body_len", &self.body.len())
            .field("has_formatted_body", &self.formatted_body.is_some())
            .field("ts_ms", &self.ts_ms)
            .finish()
    }
}

/// The encrypted extras store of one account. Shared between the commands and the watcher.
#[derive(Debug)]
pub struct ExtrasStore {
    conn: Mutex<Connection>,
}

impl ExtrasStore {
    /// Opens (or creates) the store at `path`, unlocks it with `key` and migrates it to the
    /// latest schema. A wrong key, or a shared schema newer than this build, is reported as
    /// [`ExtrasError::Unreadable`]. A newer schema of one mod is only logged.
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
        migrate_mods(&mut conn, SCHEMAS)?;
        seed_bundled(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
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

/// `Ok` when a theme row was changed, `ThemeNotFound` when no row has the ID.
fn theme_changed(changed: usize) -> Result<(), ExtrasError> {
    if changed == 0 {
        Err(ExtrasError::ThemeNotFound)
    } else {
        Ok(())
    }
}

/// Fails with `InvalidTheme` when `id` is a bundled theme: only the user's themes are renamed,
/// edited or deleted.
fn refuse_bundled(id: &str) -> Result<(), ExtrasError> {
    if is_bundled_theme(id) {
        Err(ExtrasError::InvalidTheme(
            "a bundled theme cannot be renamed, edited or deleted",
        ))
    } else {
        Ok(())
    }
}

/// Adds the bundled themes missing from the table, after the others, disabled and with an empty
/// text. Runs when the store opens: a bundled row is never removed (see `refuse_bundled`), so the
/// rows exist before any change names them.
fn seed_bundled(conn: &Connection) -> rusqlite::Result<()> {
    for (id, name) in THEME_BUNDLED {
        conn.execute(
            "INSERT OR IGNORE INTO themes (id, name, enabled, position, json) \
             VALUES (?1, ?2, 0, (SELECT COALESCE(MAX(position) + 1, 0) FROM themes), '')",
            params![id, name],
        )?;
    }
    Ok(())
}

/// The IDs of the themes, in list order.
fn theme_ids(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT id FROM themes ORDER BY position")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    rows.collect()
}

/// Gives the themes the positions 0, 1, 2… in the order of `ids`.
fn write_positions(conn: &Connection, ids: &[String]) -> rusqlite::Result<()> {
    for (position, id) in ids.iter().enumerate() {
        conn.execute(
            "UPDATE themes SET position = ?1 WHERE id = ?2",
            params![i64::try_from(position).unwrap_or(i64::MAX), id],
        )?;
    }
    Ok(())
}

/// Whether a feature is enabled. Runs on a connection, so it can be read inside a transaction.
pub(super) fn feature_on(conn: &Connection, feature: FeatureId) -> rusqlite::Result<bool> {
    let enabled = conn
        .query_row(
            "SELECT enabled FROM features WHERE id = ?1",
            params![feature.key()],
            |row| row.get::<_, bool>(0),
        )
        .optional()?;
    Ok(enabled.unwrap_or_else(|| feature.default_enabled()))
}

/// The limits of the message logger, read on a connection.
pub(super) fn limits_on(conn: &Connection) -> rusqlite::Result<Limits> {
    let max_entries = setting_on(conn, LOGGER_MAX_ENTRIES)?;
    let max_body = setting_on(conn, LOGGER_MAX_BODY)?;
    Ok(Limits::new(
        max_entries
            .and_then(|value| value.parse().ok())
            .unwrap_or(Limits::DEFAULT.max_entries),
        max_body
            .and_then(|value| value.parse().ok())
            .unwrap_or(Limits::DEFAULT.max_body),
    ))
}

/// The key of a choice in the settings table.
fn choice_key(choice: ModChoice) -> String {
    format!("choice.{}", choice.key())
}

/// The value of a setting of the account, `None` when it is not set.
fn setting_on(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |row| row.get::<_, String>(0),
    )
    .optional()
}

/// Stores a message the logger saw, on a connection. A message seen again keeps its place and its
/// flags; its text is refreshed only while it is not deleted, so a deleted message keeps the text
/// it was deleted with.
pub(super) fn log_message_on(conn: &Connection, message: &LoggedMessage) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO logged_messages (event_id, room, sender, body, formatted_body, ts, seq) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, (SELECT COALESCE(MAX(seq), 0) + 1 FROM logged_messages)) \
         ON CONFLICT(event_id) DO UPDATE SET body = excluded.body, \
         formatted_body = excluded.formatted_body \
         WHERE deleted = 0",
        params![
            message.event.as_str(),
            message.room.as_str(),
            message.sender.as_str(),
            &message.body,
            &message.formatted_body,
            to_column(message.ts_ms),
        ],
    )?;
    Ok(())
}

/// Replaces the text of a logged message by its edit, on a connection. Returns whether a message
/// was changed (same room and sender, not deleted).
pub(super) fn edit_logged_on(
    conn: &Connection,
    room: &RoomId,
    original: &EventId,
    sender: &UserId,
    body: &str,
    formatted_body: Option<&str>,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE logged_messages SET body = ?4, formatted_body = ?5 \
         WHERE event_id = ?1 AND room = ?2 AND sender = ?3 AND deleted = 0",
        params![
            original.as_str(),
            room.as_str(),
            sender.as_str(),
            body,
            formatted_body
        ],
    )?;
    Ok(changed > 0)
}

/// Marks a logged message as deleted, on a connection. Returns the message with its text when it
/// was logged and was neither deleted nor dismissed before.
pub(super) fn mark_deleted_on(
    conn: &Connection,
    room: &RoomId,
    event: &EventId,
) -> rusqlite::Result<Option<DeletedMessage>> {
    let changed = conn.execute(
        "UPDATE logged_messages SET deleted = 1 \
         WHERE event_id = ?1 AND room = ?2 AND deleted = 0 AND dismissed = 0",
        params![event.as_str(), room.as_str()],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    conn.query_row(
        "SELECT room, event_id, sender, body, formatted_body, ts FROM logged_messages \
         WHERE event_id = ?1",
        params![event.as_str()],
        deleted_from_row,
    )
    .optional()
}

/// Trims the log on a connection: the live messages past `max_entries` (the newest are kept) are
/// deleted, and so are the dismissed ones. Deleted, not dismissed messages are not counted and
/// not deleted.
pub(super) fn trim_message_log_on(conn: &Connection, max_entries: u32) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM logged_messages WHERE dismissed = 1 OR (deleted = 0 AND event_id NOT IN \
         (SELECT event_id FROM logged_messages WHERE deleted = 0 ORDER BY seq DESC LIMIT ?1))",
        params![i64::from(max_entries)],
    )?;
    Ok(())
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

/// Applies the migrations each mod has not applied yet to this store, each in its own transaction.
/// `mod_schema` records their number per mod, apart from `user_version`: a build from before that
/// table still opens the store. A mod recorded at a newer version is left as it is, so the other
/// mods still work with an older build.
fn migrate_mods(conn: &mut Connection, schemas: &[(&str, &[&str])]) -> Result<(), ExtrasError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS mod_schema \
         (module TEXT PRIMARY KEY NOT NULL, version INTEGER NOT NULL)",
    )?;
    for &(module, migrations) in schemas {
        let applied = conn
            .query_row(
                "SELECT version FROM mod_schema WHERE module = ?1",
                params![module],
                |row| row.get::<_, usize>(0),
            )
            .optional()?
            .unwrap_or(0);
        if applied > migrations.len() {
            tracing::warn!(module, applied, "mod schema written by a newer version");
        }
        for (index, sql) in migrations.iter().enumerate().skip(applied) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO mod_schema (module, version) VALUES (?1, ?2) \
                 ON CONFLICT(module) DO UPDATE SET version = excluded.version",
                params![module, index + 1],
            )?;
            tx.commit()?;
        }
    }
    Ok(())
}

/// Where the store of `user_id` lives: `<data_dir>/extras/<hex of user id>/extras.sqlite`.
/// The hex encoding keeps any user id to one safe path component.
pub(crate) fn store_path(data_dir: &Path, user_id: &str) -> PathBuf {
    account_dir(data_dir, user_id).join(FILE_NAME)
}

/// Where the background images of the themes of `user_id` live:
/// `<data_dir>/extras/<hex of user id>/themes`.
pub(super) fn themes_dir(data_dir: &Path, user_id: &str) -> PathBuf {
    account_dir(data_dir, user_id).join(THEMES_DIR)
}

/// Where the custom notification sounds of `user_id` live:
/// `<data_dir>/extras/<hex of user id>/sounds`.
pub(super) fn sounds_dir(data_dir: &Path, user_id: &str) -> PathBuf {
    account_dir(data_dir, user_id).join(SOUNDS_DIR)
}

/// The directory of the account files of `user_id`: `<data_dir>/extras/<hex of user id>`.
fn account_dir(data_dir: &Path, user_id: &str) -> PathBuf {
    data_dir.join(EXTRAS_DIR).join(hex(user_id))
}

/// A row of `logged_messages` (room, event, sender, body, formatted body, ts) as a deleted message.
fn deleted_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeletedMessage> {
    Ok(DeletedMessage {
        room: RoomId(row.get(0)?),
        event: EventId(row.get(1)?),
        sender: UserId(row.get(2)?),
        body: row.get(3)?,
        formatted_body: row.get(4)?,
        ts_ms: from_column(row.get(5)?),
    })
}

/// Milliseconds since the Unix epoch, 0 when the clock is before it.
fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Milliseconds since the Unix epoch, now, for the `saved_at_ms` of a saved message.
pub(super) fn now_millis_u64() -> u64 {
    u64::try_from(now_millis()).unwrap_or(0)
}

/// A `u64` as an SQLite integer. Values past `i64::MAX` are not expected: they are clamped.
pub(super) fn to_column(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// An SQLite integer as a `u64`, negative values read as 0.
pub(super) fn from_column(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

/// Lowercase hex of the bytes of `text`.
fn hex(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The keyring key of the store passphrase of `user_id`.
pub(super) fn passphrase_key(user_id: &str) -> String {
    format!("{user_id}/extras-passphrase")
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
    let key = passphrase_key(user_id);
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

/// 64 random hex characters: two `TransactionId::new()` strings, each a simple UUIDv4 (32 hex
/// characters, no hyphens; ruma-common `rand` feature), drawn from the OS CSPRNG.
fn new_password() -> String {
    format!(
        "{}{}",
        TransactionId::new().as_str(),
        TransactionId::new().as_str()
    )
}

/// The keyring failure as an extras error.
pub(super) fn keyring_error(err: PortError) -> ExtrasError {
    ExtrasError::Keyring(err.to_string())
}

mod mod_settings;
mod rooms;
mod settings;

pub(super) use mod_settings::ModSettings;

#[cfg(test)]
mod tests;
