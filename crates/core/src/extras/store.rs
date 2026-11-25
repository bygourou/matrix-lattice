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

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use matrix_sdk::ruma::TransactionId;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::error::ExtrasError;
use super::logger::Limits;
use crate::api::extras::{
    DeletedMessage, FeatureId, Gif, GifProvider, HiddenRoom, ModChoice, RoomListSection,
    SavedMessage, StatusMode, StoredTheme, THEME_BUNDLED, ThemeText, is_bundled_theme,
};
use crate::api::{EventId, MxcUri, RoomId, UserId};
use crate::ports::{PortError, SecretStore};

/// Directory under the data dir holding one directory per account.
const EXTRAS_DIR: &str = "extras";
/// File name of the store inside the account directory.
const FILE_NAME: &str = "extras.sqlite";
/// Directory of the theme background images inside the account directory.
const THEMES_DIR: &str = "themes";

/// Schema migrations, applied in order. Migration `n` (1-based) brings `PRAGMA user_version`
/// from `n - 1` to `n`. Only append to this list: a store already written carries its version.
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
        seed_bundled(&conn)?;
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

    /// Saves a message, or replaces its snapshot when it is already saved: every column is
    /// replaced, so a saved message again takes its new `saved_at_ms`.
    pub fn save_message(&self, message: &SavedMessage) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO saved_messages (room_id, event_id, room_name, sender, sender_name, \
                 sender_avatar, ts, body, formatted_body, saved_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
                 ON CONFLICT(room_id, event_id) DO UPDATE SET room_name = excluded.room_name, \
                 sender = excluded.sender, sender_name = excluded.sender_name, \
                 sender_avatar = excluded.sender_avatar, ts = excluded.ts, body = excluded.body, \
                 formatted_body = excluded.formatted_body, saved_at = excluded.saved_at",
                params![
                    message.room.as_str(),
                    message.event.as_str(),
                    &message.room_name,
                    message.sender.as_str(),
                    &message.sender_name,
                    message.sender_avatar.as_ref().map(MxcUri::as_str),
                    to_column(message.ts_ms),
                    &message.body,
                    &message.formatted_body,
                    to_column(message.saved_at_ms),
                ],
            )
        })?;
        Ok(())
    }

    /// Removes a saved message. Does nothing when it is not saved.
    pub fn remove_saved_message(&self, room: &RoomId, event: &EventId) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM saved_messages WHERE room_id = ?1 AND event_id = ?2",
                params![room.as_str(), event.as_str()],
            )
        })?;
        Ok(())
    }

    /// The saved messages, newest saved first (then by event ID).
    pub fn saved_messages(&self) -> Result<Vec<SavedMessage>, ExtrasError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT room_id, event_id, room_name, sender, sender_name, sender_avatar, ts, body, \
                 formatted_body, saved_at FROM saved_messages ORDER BY saved_at DESC, event_id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(SavedMessage {
                    room: RoomId(row.get::<_, String>(0)?),
                    event: EventId(row.get::<_, String>(1)?),
                    room_name: row.get(2)?,
                    sender: UserId(row.get::<_, String>(3)?),
                    sender_name: row.get(4)?,
                    sender_avatar: row.get::<_, Option<String>>(5)?.map(MxcUri),
                    ts_ms: from_column(row.get(6)?),
                    body: row.get(7)?,
                    formatted_body: row.get(8)?,
                    saved_at_ms: from_column(row.get(9)?),
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
    }

    /// The GIF provider the account uses. Giphy when none was chosen or the stored key is unknown.
    pub fn gif_provider(&self) -> Result<GifProvider, ExtrasError> {
        let value = self.with_conn(|conn| {
            conn.query_row(
                "SELECT value FROM gif_settings WHERE key = 'provider'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
        })?;
        Ok(value
            .as_deref()
            .and_then(GifProvider::from_key)
            .unwrap_or_default())
    }

    /// Stores the GIF provider of the account (inserts the row or updates it).
    pub fn set_gif_provider(&self, provider: GifProvider) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO gif_settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params!["provider", provider.key()],
            )
        })?;
        Ok(())
    }

    /// Adds a GIF to the favourites, or replaces it when it is already one. Either way it moves to
    /// the top: `added_at` is the current time, or one millisecond past the newest favourite when
    /// several are added in the same millisecond, so the order is always the order of the calls.
    pub fn add_gif_favourite(&self, gif: &Gif) -> Result<(), ExtrasError> {
        let json = serde_json::to_string(gif)?;
        let now = now_millis();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO gif_favourites (provider, id, gif, added_at) VALUES (?1, ?2, ?3, \
                 MAX(?4, (SELECT COALESCE(MAX(added_at), -1) + 1 FROM gif_favourites))) \
                 ON CONFLICT(provider, id) DO UPDATE SET gif = excluded.gif, \
                 added_at = excluded.added_at",
                params![gif.provider.key(), gif.id.as_str(), json.as_str(), now],
            )
        })?;
        Ok(())
    }

    /// Removes a GIF from the favourites. Does nothing when it is not one.
    pub fn remove_gif_favourite(&self, provider: GifProvider, id: &str) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM gif_favourites WHERE provider = ?1 AND id = ?2",
                params![provider.key(), id],
            )
        })?;
        Ok(())
    }

    /// The favourite GIFs of all providers, newest added first. A row that does not parse as a GIF
    /// is skipped.
    pub fn gif_favourites(&self) -> Result<Vec<Gif>, ExtrasError> {
        let rows = self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT gif FROM gif_favourites ORDER BY added_at DESC")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })?;
        Ok(rows
            .iter()
            .filter_map(|json| serde_json::from_str(json).ok())
            .collect())
    }

    /// Records a timed mute of a room. A room already muted keeps the mode stored first, so muting
    /// again only changes the end of the mute.
    pub(super) fn start_timed_mute(
        &self,
        room: &RoomId,
        previous: &str,
        until_ms: Option<u64>,
    ) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO timed_mutes (room, previous_mode, until_ms) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(room) DO UPDATE SET until_ms = excluded.until_ms",
                params![room.as_str(), previous, until_ms.map(to_column)],
            )
        })?;
        Ok(())
    }

    /// The timed mute of a room, `None` when the room has none.
    pub(super) fn timed_mute(&self, room: &RoomId) -> Result<Option<StoredMute>, ExtrasError> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT previous_mode, until_ms FROM timed_mutes WHERE room = ?1",
                params![room.as_str()],
                |row| {
                    Ok(StoredMute {
                        room: room.clone(),
                        previous: row.get(0)?,
                        until_ms: row.get::<_, Option<i64>>(1)?.map(from_column),
                    })
                },
            )
            .optional()
        })
    }

    /// Ends the timed mute of a room. Does nothing when it has none.
    pub(super) fn remove_timed_mute(&self, room: &RoomId) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM timed_mutes WHERE room = ?1",
                params![room.as_str()],
            )
        })?;
        Ok(())
    }

    /// The timed mutes, sorted by room ID.
    pub(super) fn timed_mutes(&self) -> Result<Vec<StoredMute>, ExtrasError> {
        self.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT room, previous_mode, until_ms FROM timed_mutes ORDER BY room")?;
            let rows = stmt.query_map([], |row| {
                Ok(StoredMute {
                    room: RoomId(row.get::<_, String>(0)?),
                    previous: row.get(1)?,
                    until_ms: row.get::<_, Option<i64>>(2)?.map(from_column),
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
    }

    /// The forced presence mode of the account. Automatic when none was chosen or the stored key is
    /// unknown.
    pub fn status_mode(&self) -> Result<StatusMode, ExtrasError> {
        let value = self.with_conn(|conn| setting_on(conn, "status_mode"))?;
        Ok(value
            .as_deref()
            .and_then(StatusMode::from_key)
            .unwrap_or_default())
    }

    /// Stores the forced presence mode of the account (inserts the row or updates it).
    pub fn set_status_mode(&self, mode: StatusMode) -> Result<(), ExtrasError> {
        self.set_setting("status_mode", mode.key())
    }

    /// The value of a choice of the account. The default when none was stored, or when the stored
    /// value is not one the choice allows now.
    pub fn choice(&self, choice: ModChoice) -> Result<String, ExtrasError> {
        let value = self.with_conn(|conn| setting_on(conn, &choice_key(choice)))?;
        Ok(value
            .filter(|value| choice.values().contains(&value.as_str()))
            .unwrap_or_else(|| choice.default_value().to_owned()))
    }

    /// Stores a value of a choice of the account. A value the choice does not allow is refused,
    /// and nothing is written.
    pub fn set_choice(&self, choice: ModChoice, value: &str) -> Result<(), ExtrasError> {
        if !choice.values().contains(&value) {
            return Err(ExtrasError::InvalidChoice(
                "the value is not allowed for this choice",
            ));
        }
        self.set_setting(&choice_key(choice), value)
    }

    /// Dismisses a deleted message: it leaves the deleted list and is not reported again when it is
    /// redacted again. Returns whether a deleted message was dismissed.
    pub fn dismiss_logged(&self, event: &EventId) -> Result<bool, ExtrasError> {
        let changed = self.with_conn(|conn| {
            conn.execute(
                "UPDATE logged_messages SET dismissed = 1 \
                 WHERE event_id = ?1 AND deleted = 1 AND dismissed = 0",
                params![event.as_str()],
            )
        })?;
        Ok(changed > 0)
    }

    /// The deleted messages that were not dismissed, newest first (by the order they were logged).
    pub fn deleted_logged_messages(&self) -> Result<Vec<DeletedMessage>, ExtrasError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT room, event_id, sender, body, formatted_body, ts FROM logged_messages \
                 WHERE deleted = 1 AND dismissed = 0 ORDER BY seq DESC",
            )?;
            let rows = stmt.query_map([], deleted_from_row)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
    }

    /// Deletes every logged message.
    pub fn clear_message_log(&self) -> Result<(), ExtrasError> {
        self.with_conn(|conn| conn.execute("DELETE FROM logged_messages", []))?;
        Ok(())
    }

    /// Keeps the `max_entries` most recently logged live messages and deletes the others. Deleted
    /// messages that were not dismissed are never trimmed: they wait to be shown. Dismissed ones
    /// are dropped, they are not shown again.
    pub(super) fn trim_message_log(&self, max_entries: u32) -> Result<(), ExtrasError> {
        self.with_conn(|conn| trim_message_log_on(conn, max_entries))
    }

    /// Runs `f` in one transaction: its writes commit together, or none does when it fails.
    pub(super) fn with_transaction<T>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<T>,
    ) -> Result<T, ExtrasError> {
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        let tx = conn.transaction()?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    /// The limits of the message logger. The defaults when none was stored, clamped to the allowed
    /// range.
    pub(super) fn logger_limits(&self) -> Result<Limits, ExtrasError> {
        self.with_conn(limits_on)
    }

    /// Stores the limits of the message logger (they are clamped by the caller).
    pub(super) fn set_logger_limits(&self, limits: Limits) -> Result<(), ExtrasError> {
        self.set_setting(LOGGER_MAX_ENTRIES, &limits.max_entries.to_string())?;
        self.set_setting(LOGGER_MAX_BODY, &limits.max_body.to_string())
    }

    /// The value of a setting of the Autocorrect feature, `None` when it is not set.
    pub(super) fn autocorrect_setting(&self, key: &str) -> Result<Option<String>, ExtrasError> {
        self.with_conn(|conn| setting_on(conn, key))
    }

    /// Stores the values of the settings of the Autocorrect feature in one transaction: all of them
    /// are stored, or none is.
    pub(super) fn set_autocorrect_settings(
        &self,
        values: &[(&str, &str)],
    ) -> Result<(), ExtrasError> {
        self.with_transaction(|tx| {
            for &(key, value) in values {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![key, value],
                )?;
            }
            Ok(())
        })
    }

    /// The ignored matches as (rule, text), sorted by rule then text.
    pub(super) fn autocorrect_ignored(&self) -> Result<Vec<(String, String)>, ExtrasError> {
        self.with_conn(|conn| {
            let mut stmt =
                conn.prepare("SELECT rule, text FROM autocorrect_ignored ORDER BY rule, text")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
    }

    /// Stores an ignored match. Ignoring the same match twice changes nothing.
    pub(super) fn ignore_autocorrect(&self, rule: &str, text: &str) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT OR IGNORE INTO autocorrect_ignored (rule, text) VALUES (?1, ?2)",
                params![rule, text],
            )
        })?;
        Ok(())
    }

    /// Removes every ignored match.
    pub(super) fn clear_autocorrect_ignored(&self) -> Result<(), ExtrasError> {
        self.with_conn(|conn| conn.execute("DELETE FROM autocorrect_ignored", []))?;
        Ok(())
    }

    /// The disabled rule IDs, sorted.
    pub(super) fn autocorrect_disabled_rules(&self) -> Result<Vec<String>, ExtrasError> {
        self.with_conn(|conn| {
            let mut stmt =
                conn.prepare("SELECT rule FROM autocorrect_disabled_rules ORDER BY rule")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
    }

    /// Disables a rule, or enables it again when `disabled` is false.
    pub(super) fn set_autocorrect_rule_disabled(
        &self,
        rule: &str,
        disabled: bool,
    ) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            if disabled {
                conn.execute(
                    "INSERT OR IGNORE INTO autocorrect_disabled_rules (rule) VALUES (?1)",
                    params![rule],
                )
            } else {
                conn.execute(
                    "DELETE FROM autocorrect_disabled_rules WHERE rule = ?1",
                    params![rule],
                )
            }
        })?;
        Ok(())
    }

    /// The themes, in list order.
    pub(super) fn themes(&self) -> Result<Vec<StoredTheme>, ExtrasError> {
        self.with_transaction(|tx| {
            let mut stmt =
                tx.prepare("SELECT id, name, enabled, json FROM themes ORDER BY position")?;
            let rows = stmt.query_map([], |row| {
                let id: String = row.get(0)?;
                Ok(StoredTheme {
                    bundled: is_bundled_theme(&id),
                    id,
                    name: row.get(1)?,
                    enabled: row.get(2)?,
                    json: ThemeText(row.get(3)?),
                    background: None,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
    }

    /// Whether a theme with `id` is in the store.
    pub(super) fn has_theme(&self, id: &str) -> Result<bool, ExtrasError> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM themes WHERE id = ?1)",
                params![id],
                |row| row.get(0),
            )
        })
    }

    /// Adds a theme after the others, disabled. Fails with a database error when the ID is taken.
    pub(super) fn add_theme(&self, id: &str, name: &str, json: &str) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO themes (id, name, enabled, position, json) \
                 VALUES (?1, ?2, 0, (SELECT COALESCE(MAX(position) + 1, 0) FROM themes), ?3)",
                params![id, name, json],
            )
        })?;
        Ok(())
    }

    /// Turns a theme on or off. Fails with `ThemeNotFound` when the theme is unknown.
    pub(super) fn set_theme_enabled(&self, id: &str, enabled: bool) -> Result<(), ExtrasError> {
        let changed = self.with_conn(|conn| {
            conn.execute(
                "UPDATE themes SET enabled = ?2 WHERE id = ?1",
                params![id, enabled],
            )
        })?;
        theme_changed(changed)
    }

    /// Renames a theme. Fails with `InvalidTheme` for a bundled theme and with `ThemeNotFound`
    /// when the theme is unknown.
    pub(super) fn rename_theme(&self, id: &str, name: &str) -> Result<(), ExtrasError> {
        refuse_bundled(id)?;
        let changed = self.with_conn(|conn| {
            conn.execute(
                "UPDATE themes SET name = ?2 WHERE id = ?1",
                params![id, name],
            )
        })?;
        theme_changed(changed)
    }

    /// Replaces the text of a theme. Fails with `InvalidTheme` for a bundled theme and with
    /// `ThemeNotFound` when the theme is unknown.
    pub(super) fn update_theme_json(&self, id: &str, json: &str) -> Result<(), ExtrasError> {
        refuse_bundled(id)?;
        let changed = self.with_conn(|conn| {
            conn.execute(
                "UPDATE themes SET json = ?2 WHERE id = ?1",
                params![id, json],
            )
        })?;
        theme_changed(changed)
    }

    /// Moves a theme to `position` of the list (past the end: last). The other themes keep their
    /// order. Fails with `ThemeNotFound` when the theme is unknown.
    pub(super) fn move_theme(&self, id: &str, position: u32) -> Result<(), ExtrasError> {
        let found = self.with_transaction(|tx| {
            let mut ids = theme_ids(tx)?;
            let Some(from) = ids.iter().position(|known| known == id) else {
                return Ok(false);
            };
            let moved = ids.remove(from);
            let to = usize::try_from(position)
                .unwrap_or(usize::MAX)
                .min(ids.len());
            ids.insert(to, moved);
            write_positions(tx, &ids)?;
            Ok(true)
        })?;
        if found {
            Ok(())
        } else {
            Err(ExtrasError::ThemeNotFound)
        }
    }

    /// Deletes a theme, and gives the others the positions from 0 again. Fails with
    /// `InvalidTheme` for a bundled theme and with `ThemeNotFound` when the theme is unknown.
    pub(super) fn delete_theme(&self, id: &str) -> Result<(), ExtrasError> {
        refuse_bundled(id)?;
        let found = self.with_transaction(|tx| {
            if tx.execute("DELETE FROM themes WHERE id = ?1", params![id])? == 0 {
                return Ok(false);
            }
            let ids = theme_ids(tx)?;
            write_positions(tx, &ids)?;
            Ok(true)
        })?;
        if found {
            Ok(())
        } else {
            Err(ExtrasError::ThemeNotFound)
        }
    }

    /// Stores the value of a setting of the account (inserts the row or updates it).
    fn set_setting(&self, key: &str, value: &str) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
        })?;
        Ok(())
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
    Ok(enabled.unwrap_or(false))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::extras::GifImage;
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

        assert_eq!(schema_version(&store), 14);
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

        assert_eq!(schema_version(&store), 14);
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

        assert_eq!(schema_version(&store), 14);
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
    fn migration_v4_to_v5_keeps_hidden_sections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the fourth version: every table but saved messages.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..4] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 4).unwrap();
            conn.execute(
                "INSERT INTO hidden_sections (section) VALUES ('unreads')",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        assert_eq!(
            store.hidden_sections().unwrap(),
            vec![RoomListSection::Unreads]
        );
        assert!(store.saved_messages().unwrap().is_empty());
        store
            .save_message(&saved("!a:example.org", "$a", 1))
            .unwrap();
        assert_eq!(store.saved_messages().unwrap().len(), 1);
    }

    /// A saved text message of `event` in `room`, saved at `saved_at_ms`.
    fn saved(room: &str, event: &str, saved_at_ms: u64) -> SavedMessage {
        SavedMessage {
            room: RoomId::from(room),
            event: EventId::from(event),
            room_name: "General".to_owned(),
            sender: UserId::from("@alice:example.org"),
            sender_name: "Alice".to_owned(),
            sender_avatar: None,
            ts_ms: 1_000,
            body: format!("body of {event}"),
            formatted_body: None,
            saved_at_ms,
        }
    }

    #[test]
    fn saved_messages_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .save_message(&saved("!r:example.org", "$a", 1))
            .unwrap();
        store
            .save_message(&saved("!r:example.org", "$b", 3))
            .unwrap();
        store
            .save_message(&saved("!r:example.org", "$c", 2))
            .unwrap();

        let events: Vec<EventId> = store
            .saved_messages()
            .unwrap()
            .into_iter()
            .map(|message| message.event)
            .collect();

        assert_eq!(
            events,
            vec![
                EventId::from("$b"),
                EventId::from("$c"),
                EventId::from("$a"),
            ]
        );
    }

    #[test]
    fn save_again_updates_and_moves_to_top() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let mut first = saved("!r:example.org", "$a", 1);
        first.formatted_body = Some("<i>old</i>".to_owned());
        store.save_message(&first).unwrap();
        store
            .save_message(&saved("!r:example.org", "$b", 2))
            .unwrap();
        let mut edited = saved("!r:example.org", "$a", 3);
        edited.body = "edited snapshot".to_owned();
        edited.sender_avatar = Some(MxcUri::from("mxc://example.org/avatar"));
        // The new snapshot has no HTML: the old formatted body must not survive the update.
        edited.formatted_body = None;

        store.save_message(&edited).unwrap();

        assert_eq!(
            store.saved_messages().unwrap(),
            vec![edited, saved("!r:example.org", "$b", 2)]
        );
    }

    #[test]
    fn remove_saved_message_deletes_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let (room, a) = (RoomId::from("!r:example.org"), EventId::from("$a"));
        store
            .save_message(&saved("!r:example.org", "$a", 1))
            .unwrap();
        store
            .save_message(&saved("!r:example.org", "$b", 2))
            .unwrap();

        store.remove_saved_message(&room, &a).unwrap();
        store.remove_saved_message(&room, &a).unwrap();

        assert_eq!(
            store.saved_messages().unwrap(),
            vec![saved("!r:example.org", "$b", 2)]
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

    #[test]
    fn migration_v8_to_v9_keeps_settings_and_status() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the eighth version: the settings table is there, no logger table.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..8] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 8).unwrap();
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('status_mode', 'away')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO features (id, enabled) VALUES ('message-logger', 1)",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        assert_eq!(store.status_mode().unwrap(), StatusMode::Away);
        assert_eq!(
            store.enabled_features().unwrap(),
            vec![FeatureId::MessageLogger]
        );
        assert!(store.deleted_logged_messages().unwrap().is_empty());
    }

    #[test]
    fn migration_v9_to_v10_keeps_logged_messages() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the ninth version: the logger table is there, no subscriptions.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..9] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 9).unwrap();
            conn.execute(
                "INSERT INTO logged_messages (event_id, room, sender, body, formatted_body, ts, seq) \
                 VALUES ('$old', '!room:example.org', '@alice:example.org', 'kept', NULL, 5, 1)",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        let logged: i64 = store
            .with_conn(|conn| {
                conn.query_row("SELECT COUNT(*) FROM logged_messages", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(logged, 1);
        let subscriptions: i64 = store
            .with_conn(|conn| {
                conn.query_row("SELECT COUNT(*) FROM subscriptions", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(subscriptions, 0);
    }

    #[test]
    fn migration_v10_to_v11_keeps_subscriptions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the tenth version: the subscriptions are there, no Autocorrect tables.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..10] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 10).unwrap();
            conn.execute(
                "INSERT INTO subscriptions (room_id, word, word_key, days, created_ms) \
                 VALUES ('!room:example.org', 'Rust', 'rust', 7, 1)",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        let subscriptions: i64 = store
            .with_conn(|conn| {
                conn.query_row("SELECT COUNT(*) FROM subscriptions", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(subscriptions, 1);
        assert!(store.autocorrect_ignored().unwrap().is_empty());
        assert!(store.autocorrect_disabled_rules().unwrap().is_empty());
    }

    #[test]
    fn migration_v13_to_v14_keeps_the_timed_mutes_and_adds_text_rules() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the thirteenth version: the timed mutes are there, no text rules.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..13] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 13).unwrap();
            conn.execute(
                "INSERT INTO timed_mutes (room, previous_mode, until_ms) VALUES ('!room:example.org', 'all', NULL)",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        let mutes: i64 = store
            .with_conn(|conn| {
                conn.query_row("SELECT COUNT(*) FROM timed_mutes", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(mutes, 1);
        let rules: i64 = store
            .with_conn(|conn| {
                conn.query_row("SELECT COUNT(*) FROM text_rules", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(rules, 0);
    }

    #[test]
    fn autocorrect_ignores_and_disabled_rules_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

        store.ignore_autocorrect("R1", "foo").unwrap();
        store.ignore_autocorrect("R1", "foo").unwrap();
        store.ignore_autocorrect("R0", "bar").unwrap();
        assert_eq!(
            store.autocorrect_ignored().unwrap(),
            vec![
                ("R0".to_owned(), "bar".to_owned()),
                ("R1".to_owned(), "foo".to_owned()),
            ]
        );

        store
            .set_autocorrect_rule_disabled("WHITESPACE", true)
            .unwrap();
        store
            .set_autocorrect_rule_disabled("WHITESPACE", true)
            .unwrap();
        store.set_autocorrect_rule_disabled("UPPER", true).unwrap();
        store.set_autocorrect_rule_disabled("UPPER", false).unwrap();
        assert_eq!(
            store.autocorrect_disabled_rules().unwrap(),
            vec!["WHITESPACE".to_owned()]
        );

        store.clear_autocorrect_ignored().unwrap();
        assert!(store.autocorrect_ignored().unwrap().is_empty());
    }

    #[test]
    fn autocorrect_setting_round_trips_and_is_none_when_unset() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

        assert_eq!(
            store.autocorrect_setting("autocorrect.language").unwrap(),
            None
        );
        store
            .set_autocorrect_settings(&[("autocorrect.language", "fr")])
            .unwrap();
        store
            .set_autocorrect_settings(&[("autocorrect.language", "de")])
            .unwrap();
        assert_eq!(
            store.autocorrect_setting("autocorrect.language").unwrap(),
            Some("de".to_owned())
        );
    }

    #[test]
    fn autocorrect_settings_are_written_together_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

        store
            .set_autocorrect_settings(&[
                ("autocorrect.language", "fr"),
                ("autocorrect.username", "alice"),
            ])
            .unwrap();

        assert_eq!(
            store.autocorrect_setting("autocorrect.language").unwrap(),
            Some("fr".to_owned())
        );
        assert_eq!(
            store.autocorrect_setting("autocorrect.username").unwrap(),
            Some("alice".to_owned())
        );
    }

    /// Logs a text message `event` sent in `room`, on the store connection.
    fn log(store: &ExtrasStore, room: &str, event: &str, body: &str) {
        let message = LoggedMessage {
            room: RoomId::from(room),
            event: EventId::from(event),
            sender: UserId::from("@alice:example.org"),
            body: body.to_owned(),
            formatted_body: None,
            ts_ms: 7,
        };
        store
            .with_conn(|conn| log_message_on(conn, &message))
            .unwrap();
    }

    /// Marks `event` of `room` as deleted, on the store connection.
    fn mark_deleted(store: &ExtrasStore, room: &str, event: &str) -> Option<DeletedMessage> {
        let (room, event) = (RoomId::from(room), EventId::from(event));
        store
            .with_conn(|conn| mark_deleted_on(conn, &room, &event))
            .unwrap()
    }

    #[test]
    fn redacted_logged_message_is_returned_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        let event = EventId::from("$one:example.org");
        log(&store, "!a:example.org", "$one:example.org", "hello");

        let first = mark_deleted(&store, "!a:example.org", "$one:example.org");
        let second = mark_deleted(&store, "!a:example.org", "$one:example.org");

        assert_eq!(first.map(|message| message.body), Some("hello".to_owned()));
        assert_eq!(second, None);
        assert_eq!(store.deleted_logged_messages().unwrap().len(), 1);
        assert!(store.dismiss_logged(&event).unwrap());
        assert!(store.deleted_logged_messages().unwrap().is_empty());
    }

    #[test]
    fn trim_counts_live_messages_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        for i in 0..102 {
            log(&store, "!a:example.org", &format!("${i}"), "text");
        }
        // $0 is deleted before the trim: it is kept (it waits to be shown) and not counted.
        assert!(mark_deleted(&store, "!a:example.org", "$0").is_some());

        store.trim_message_log(100).unwrap();

        // Live: $1..=$101 (101 rows), so the oldest live row, $1, is trimmed.
        let shown: Vec<EventId> = store
            .deleted_logged_messages()
            .unwrap()
            .into_iter()
            .map(|message| message.event)
            .collect();
        assert_eq!(shown, vec![EventId::from("$0")]);
        assert_eq!(mark_deleted(&store, "!a:example.org", "$1"), None);
        assert!(mark_deleted(&store, "!a:example.org", "$2").is_some());
    }

    /// A GIF of `provider` with `id`, with the same images for the preview and the full size.
    fn gif(provider: GifProvider, id: &str) -> Gif {
        let image = GifImage {
            url: format!("https://media.example.org/{id}.gif"),
            width: 320,
            height: 240,
            mime: "image/gif".to_owned(),
        };
        Gif {
            provider,
            id: id.to_owned(),
            title: format!("title of {id}"),
            preview: image.clone(),
            full: image,
        }
    }

    #[test]
    fn gif_provider_defaults_to_giphy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(store.gif_provider().unwrap(), GifProvider::Giphy);
    }

    #[test]
    fn gif_provider_persists_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store.set_gif_provider(GifProvider::Klipy).unwrap();
        store.set_gif_provider(GifProvider::Giphy).unwrap();
        store.set_gif_provider(GifProvider::Klipy).unwrap();
        drop(store);

        let reopened = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(reopened.gif_provider().unwrap(), GifProvider::Klipy);
    }

    #[test]
    fn gif_provider_unknown_key_defaults_to_giphy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO gif_settings (key, value) VALUES ('provider', 'removed-provider')",
                    [],
                )
            })
            .unwrap();

        assert_eq!(store.gif_provider().unwrap(), GifProvider::Giphy);
    }

    #[test]
    fn gif_favourites_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        // Several adds may share a millisecond: `added_at` is monotonic, so the order stays the call order.
        store
            .add_gif_favourite(&gif(GifProvider::Giphy, "a"))
            .unwrap();
        store
            .add_gif_favourite(&gif(GifProvider::Klipy, "b"))
            .unwrap();
        store
            .add_gif_favourite(&gif(GifProvider::Giphy, "c"))
            .unwrap();

        let ids: Vec<String> = store
            .gif_favourites()
            .unwrap()
            .into_iter()
            .map(|gif| gif.id)
            .collect();

        assert_eq!(ids, vec!["c", "b", "a"]);
    }

    #[test]
    fn gif_favourite_added_again_moves_to_top() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .add_gif_favourite(&gif(GifProvider::Giphy, "a"))
            .unwrap();
        store
            .add_gif_favourite(&gif(GifProvider::Giphy, "b"))
            .unwrap();
        let mut again = gif(GifProvider::Giphy, "a");
        again.title = "renamed".to_owned();

        store.add_gif_favourite(&again).unwrap();

        // One row per (provider, id): the newest copy, on top.
        assert_eq!(
            store.gif_favourites().unwrap(),
            vec![again, gif(GifProvider::Giphy, "b")]
        );
    }

    #[test]
    fn same_id_of_two_providers_is_two_favourites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();

        store
            .add_gif_favourite(&gif(GifProvider::Giphy, "same"))
            .unwrap();
        store
            .add_gif_favourite(&gif(GifProvider::Klipy, "same"))
            .unwrap();

        assert_eq!(store.gif_favourites().unwrap().len(), 2);
    }

    #[test]
    fn remove_gif_favourite_deletes_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .add_gif_favourite(&gif(GifProvider::Giphy, "a"))
            .unwrap();
        store
            .add_gif_favourite(&gif(GifProvider::Giphy, "b"))
            .unwrap();

        store.remove_gif_favourite(GifProvider::Giphy, "a").unwrap();
        store.remove_gif_favourite(GifProvider::Giphy, "a").unwrap();
        // Same ID, other provider: not removed.
        store.remove_gif_favourite(GifProvider::Klipy, "b").unwrap();

        assert_eq!(
            store.gif_favourites().unwrap(),
            vec![gif(GifProvider::Giphy, "b")]
        );
    }

    #[test]
    fn gif_favourites_skip_unreadable_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .add_gif_favourite(&gif(GifProvider::Giphy, "a"))
            .unwrap();
        store
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO gif_favourites (provider, id, gif, added_at) \
                     VALUES ('giphy', 'broken', 'not json', 0)",
                    [],
                )
            })
            .unwrap();

        assert_eq!(
            store.gif_favourites().unwrap(),
            vec![gif(GifProvider::Giphy, "a")]
        );
    }

    #[test]
    fn migration_v5_to_v7_keeps_saved_messages() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the fifth version: every table but the GIF ones.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..5] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 5).unwrap();
            conn.execute(
                "INSERT INTO saved_messages (room_id, event_id, room_name, sender, sender_name, \
                 sender_avatar, ts, body, formatted_body, saved_at) \
                 VALUES ('!r:example.org', '$a', 'General', '@alice:example.org', 'Alice', NULL, \
                 1, 'hello', NULL, 1)",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        assert_eq!(store.saved_messages().unwrap().len(), 1);
        assert_eq!(store.gif_provider().unwrap(), GifProvider::Giphy);
        store
            .add_gif_favourite(&gif(GifProvider::Klipy, "a"))
            .unwrap();
        assert_eq!(store.gif_favourites().unwrap().len(), 1);
    }

    #[test]
    fn migration_v7_to_v8_keeps_gif_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the seventh version: every table but the generic settings one.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..7] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 7).unwrap();
            conn.execute(
                "INSERT INTO gif_settings (key, value) VALUES ('provider', 'klipy')",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        assert_eq!(store.gif_provider().unwrap(), GifProvider::Klipy);
        assert_eq!(store.status_mode().unwrap(), StatusMode::Automatic);
        store.set_status_mode(StatusMode::Away).unwrap();
        assert_eq!(store.status_mode().unwrap(), StatusMode::Away);
    }

    #[test]
    fn status_mode_defaults_to_automatic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(store.status_mode().unwrap(), StatusMode::Automatic);
    }

    #[test]
    fn status_mode_persists_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store.set_status_mode(StatusMode::Offline).unwrap();
        store.set_status_mode(StatusMode::Busy).unwrap();
        drop(store);

        let reopened = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(reopened.status_mode().unwrap(), StatusMode::Busy);
    }

    #[test]
    fn status_mode_unknown_key_defaults_to_automatic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO settings (key, value) VALUES ('status_mode', 'invisible')",
                    [],
                )
            })
            .unwrap();

        assert_eq!(store.status_mode().unwrap(), StatusMode::Automatic);
    }

    #[test]
    fn choice_defaults_then_keeps_the_stored_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let choice = ModChoice::BlurMediaScope;
        assert_eq!(store.choice(choice).unwrap(), "everywhere");

        store.set_choice(choice, "non-dm").unwrap();
        drop(store);
        let reopened = ExtrasStore::open(&path, KEY).unwrap();
        assert_eq!(reopened.choice(choice).unwrap(), "non-dm");
    }

    #[test]
    fn choice_refuses_a_value_it_does_not_allow() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        let choice = ModChoice::BlurMediaScope;
        store.set_choice(choice, "non-dm").unwrap();

        let err = store.set_choice(choice, "nowhere").unwrap_err();
        assert!(matches!(err, ExtrasError::InvalidChoice(_)), "{err:?}");
        assert_eq!(store.choice(choice).unwrap(), "non-dm");
    }

    #[test]
    fn choice_with_a_stale_stored_value_gives_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        store
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO settings (key, value) VALUES ('choice.blur-media-scope', 'nowhere')",
                    [],
                )
            })
            .unwrap();

        assert_eq!(
            store.choice(ModChoice::BlurMediaScope).unwrap(),
            "everywhere"
        );
    }

    /// The IDs of the themes, in list order.
    fn theme_ids_of(store: &ExtrasStore) -> Vec<String> {
        store.themes().unwrap().into_iter().map(|t| t.id).collect()
    }

    #[test]
    fn themes_start_with_the_bundled_ones_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

        let themes = store.themes().unwrap();

        let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "bundled:oled",
                "bundled:tokyo-night",
                "bundled:vibrant-glass"
            ]
        );
        assert!(themes.iter().all(|t| t.bundled && !t.enabled));
        assert!(themes.iter().all(|t| t.json.0.is_empty()));
    }

    #[test]
    fn bundled_themes_are_added_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

        store.themes().unwrap();
        let again = store.themes().unwrap();

        assert_eq!(again.len(), 3);
    }

    #[test]
    fn added_theme_goes_after_the_others_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        store.themes().unwrap();

        store.add_theme("aaaa", "Mine", "body {}").unwrap();

        let themes = store.themes().unwrap();
        let last = themes.last().unwrap();
        assert_eq!(last.id, "aaaa");
        assert_eq!(last.name, "Mine");
        assert_eq!(last.json.0, "body {}");
        assert!(!last.enabled);
        assert!(!last.bundled);
    }

    #[test]
    fn move_theme_puts_it_at_the_position_and_keeps_the_others_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        store.themes().unwrap();
        store.add_theme("aaaa", "A", "a").unwrap();

        store.move_theme("aaaa", 1).unwrap();

        assert_eq!(
            theme_ids_of(&store),
            [
                "bundled:oled",
                "aaaa",
                "bundled:tokyo-night",
                "bundled:vibrant-glass"
            ]
        );
    }

    #[test]
    fn move_theme_past_the_end_puts_it_last() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        store.themes().unwrap();

        store.move_theme("bundled:oled", 99).unwrap();

        assert_eq!(theme_ids_of(&store).last().unwrap(), "bundled:oled");
    }

    #[test]
    fn delete_theme_closes_the_gap_in_the_positions() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        store.themes().unwrap();
        store.add_theme("aaaa", "A", "a").unwrap();
        store.add_theme("bbbb", "B", "b").unwrap();

        store.delete_theme("aaaa").unwrap();
        store.add_theme("cccc", "C", "c").unwrap();

        let positions: Vec<i64> = store
            .with_conn(|conn| {
                let mut stmt = conn.prepare("SELECT position FROM themes ORDER BY position")?;
                let rows = stmt.query_map([], |row| row.get(0))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap();
        assert_eq!(positions, [0, 1, 2, 3, 4]);
        assert_eq!(
            theme_ids_of(&store),
            [
                "bundled:oled",
                "bundled:tokyo-night",
                "bundled:vibrant-glass",
                "bbbb",
                "cccc"
            ]
        );
    }

    #[test]
    fn unknown_theme_is_not_found_by_every_change() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        store.themes().unwrap();

        assert!(matches!(
            store.set_theme_enabled("nope", true),
            Err(ExtrasError::ThemeNotFound)
        ));
        assert!(matches!(
            store.rename_theme("nope", "x"),
            Err(ExtrasError::ThemeNotFound)
        ));
        assert!(matches!(
            store.update_theme_json("nope", "x"),
            Err(ExtrasError::ThemeNotFound)
        ));
        assert!(matches!(
            store.move_theme("nope", 0),
            Err(ExtrasError::ThemeNotFound)
        ));
        assert!(matches!(
            store.delete_theme("nope"),
            Err(ExtrasError::ThemeNotFound)
        ));
    }

    #[test]
    fn has_theme_is_true_only_for_stored_themes() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        store.themes().unwrap();
        store.add_theme("aaaa", "A", "a").unwrap();

        assert!(store.has_theme("aaaa").unwrap());
        assert!(store.has_theme("bundled:oled").unwrap());
        assert!(!store.has_theme("nope").unwrap());
    }

    #[test]
    fn bundled_theme_is_refused_by_rename_update_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

        for result in [
            store.rename_theme("bundled:oled", "Other"),
            store.update_theme_json("bundled:oled", "x"),
            store.delete_theme("bundled:oled"),
        ] {
            assert!(matches!(result, Err(ExtrasError::InvalidTheme(_))));
        }
        assert_eq!(theme_ids_of(&store).len(), 3);
    }

    #[test]
    fn theme_changes_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            let store = ExtrasStore::open(&path, KEY).unwrap();
            store.add_theme("aaaa", "A", "a").unwrap();
            store.set_theme_enabled("aaaa", true).unwrap();
            store.rename_theme("aaaa", "Renamed").unwrap();
            store.update_theme_json("aaaa", "new text").unwrap();
            store.move_theme("aaaa", 0).unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        let themes = store.themes().unwrap();
        assert_eq!(themes[0].id, "aaaa");
        assert_eq!(themes[0].name, "Renamed");
        assert_eq!(themes[0].json.0, "new text");
        assert!(themes[0].enabled);
    }

    #[test]
    fn migration_v11_to_v12_keeps_settings_and_adds_themes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the eleventh version: the Autocorrect settings are there, no themes.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..11] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 11).unwrap();
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('autocorrect.language', 'fr')",
                [],
            )
            .unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        assert_eq!(
            store.autocorrect_setting("autocorrect.language").unwrap(),
            Some("fr".to_owned())
        );
        assert_eq!(store.themes().unwrap().len(), 3);
    }

    #[test]
    fn migration_v12_to_v13_keeps_themes_and_adds_timed_mutes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        {
            // A store written by the twelfth version: the themes are there, no timed mutes.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "key", KEY).unwrap();
            for sql in &MIGRATIONS[..12] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 12).unwrap();
        }

        let store = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(schema_version(&store), 14);
        assert_eq!(store.themes().unwrap().len(), 3);
        assert!(store.timed_mutes().unwrap().is_empty());
    }

    fn stored_mute(room: &str, previous: &str, until_ms: Option<u64>) -> StoredMute {
        StoredMute {
            room: RoomId::from(room),
            previous: previous.to_owned(),
            until_ms,
        }
    }

    #[test]
    fn timed_mute_is_stored_and_kept_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let room = RoomId::from("!a:example.org");
        let store = ExtrasStore::open(&path, KEY).unwrap();

        store
            .start_timed_mute(&room, "mentions", Some(1_000))
            .unwrap();
        drop(store);
        let reopened = ExtrasStore::open(&path, KEY).unwrap();

        assert_eq!(
            reopened.timed_mute(&room).unwrap(),
            Some(stored_mute("!a:example.org", "mentions", Some(1_000)))
        );
    }

    #[test]
    fn muting_again_keeps_the_first_previous_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let room = RoomId::from("!a:example.org");

        store.start_timed_mute(&room, "all", Some(1_000)).unwrap();
        store
            .start_timed_mute(&room, "mentions", Some(2_000))
            .unwrap();

        // The mode from before the first mute is kept; only the end moves.
        assert_eq!(
            store.timed_mute(&room).unwrap(),
            Some(stored_mute("!a:example.org", "all", Some(2_000)))
        );
    }

    #[test]
    fn forever_mute_has_no_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let room = RoomId::from("!a:example.org");

        store.start_timed_mute(&room, "all", None).unwrap();

        assert_eq!(
            store.timed_mute(&room).unwrap(),
            Some(stored_mute("!a:example.org", "all", None))
        );
    }

    #[test]
    fn remove_timed_mute_deletes_it_and_unknown_room_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        let room = RoomId::from("!a:example.org");
        store.start_timed_mute(&room, "all", Some(1_000)).unwrap();

        store.remove_timed_mute(&room).unwrap();
        store.remove_timed_mute(&room).unwrap();

        assert_eq!(store.timed_mute(&room).unwrap(), None);
        assert!(store.timed_mutes().unwrap().is_empty());
    }

    #[test]
    fn timed_mutes_are_listed_by_room() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.sqlite");
        let store = ExtrasStore::open(&path, KEY).unwrap();
        store
            .start_timed_mute(&RoomId::from("!b:example.org"), "all", None)
            .unwrap();
        store
            .start_timed_mute(&RoomId::from("!a:example.org"), "mentions", Some(5))
            .unwrap();

        assert_eq!(
            store.timed_mutes().unwrap(),
            vec![
                stored_mute("!a:example.org", "mentions", Some(5)),
                stored_mute("!b:example.org", "all", None),
            ]
        );
    }
}
