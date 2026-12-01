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
    "CREATE TABLE thread_members (event_id TEXT PRIMARY KEY NOT NULL, room_id TEXT NOT NULL, root_id TEXT NOT NULL)",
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

    /// Remembers that each `(room, event, root)` is a reply of thread `root`. A redaction strips
    /// the relation from an event, so this is the only record of its thread afterwards.
    pub(crate) fn remember_thread_replies(
        &self,
        replies: &[(RoomId, EventId, EventId)],
    ) -> Result<(), ExtrasError> {
        self.with_transaction(|tx| {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO thread_members (event_id, room_id, root_id) VALUES (?1, ?2, ?3)",
            )?;
            for (room, event, root) in replies {
                stmt.execute(params![event.as_str(), room.as_str(), root.as_str()])?;
            }
            Ok(())
        })
    }

    /// The root of the thread `event` of `room` replied to, when it was remembered.
    pub(crate) fn thread_root_of(
        &self,
        room: &RoomId,
        event: &EventId,
    ) -> Result<Option<EventId>, ExtrasError> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT root_id FROM thread_members WHERE event_id = ?1 AND room_id = ?2",
                params![event.as_str(), room.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
        })
        .map(|root| root.map(EventId))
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
mod tests;
