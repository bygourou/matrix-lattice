//! Settings, the message log, Autocorrect and the themes of the store: the account data behind the
//! features that are not about rooms.

use std::collections::BTreeMap;

use super::*;

impl ExtrasStore {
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
    pub(in crate::extras) fn trim_message_log(&self, max_entries: u32) -> Result<(), ExtrasError> {
        self.with_conn(|conn| trim_message_log_on(conn, max_entries))
    }

    /// Runs `f` in one transaction: its writes commit together, or none does when it fails.
    pub(in crate::extras) fn with_transaction<T>(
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
    pub(in crate::extras) fn logger_limits(&self) -> Result<Limits, ExtrasError> {
        self.with_conn(limits_on)
    }

    /// Stores the limits of the message logger (they are clamped by the caller).
    pub(in crate::extras) fn set_logger_limits(&self, limits: Limits) -> Result<(), ExtrasError> {
        self.set_setting(LOGGER_MAX_ENTRIES, &limits.max_entries.to_string())?;
        self.set_setting(LOGGER_MAX_BODY, &limits.max_body.to_string())
    }

    /// The value of a setting of the Autocorrect feature, `None` when it is not set.
    pub(in crate::extras) fn autocorrect_setting(
        &self,
        key: &str,
    ) -> Result<Option<String>, ExtrasError> {
        self.with_conn(|conn| setting_on(conn, key))
    }

    /// Stores the values of the settings of the Autocorrect feature in one transaction: all of them
    /// are stored, or none is.
    pub(in crate::extras) fn set_autocorrect_settings(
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
    pub(in crate::extras) fn autocorrect_ignored(
        &self,
    ) -> Result<Vec<(String, String)>, ExtrasError> {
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
    pub(in crate::extras) fn ignore_autocorrect(
        &self,
        rule: &str,
        text: &str,
    ) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT OR IGNORE INTO autocorrect_ignored (rule, text) VALUES (?1, ?2)",
                params![rule, text],
            )
        })?;
        Ok(())
    }

    /// Removes every ignored match.
    pub(in crate::extras) fn clear_autocorrect_ignored(&self) -> Result<(), ExtrasError> {
        self.with_conn(|conn| conn.execute("DELETE FROM autocorrect_ignored", []))?;
        Ok(())
    }

    /// The disabled rule IDs, sorted.
    pub(in crate::extras) fn autocorrect_disabled_rules(&self) -> Result<Vec<String>, ExtrasError> {
        self.with_conn(|conn| {
            let mut stmt =
                conn.prepare("SELECT rule FROM autocorrect_disabled_rules ORDER BY rule")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
    }

    /// Disables a rule, or enables it again when `disabled` is false.
    pub(in crate::extras) fn set_autocorrect_rule_disabled(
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
    pub(in crate::extras) fn themes(&self) -> Result<Vec<StoredTheme>, ExtrasError> {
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
    pub(in crate::extras) fn has_theme(&self, id: &str) -> Result<bool, ExtrasError> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM themes WHERE id = ?1)",
                params![id],
                |row| row.get(0),
            )
        })
    }

    /// Adds a theme after the others, disabled. Fails with a database error when the ID is taken.
    pub(in crate::extras) fn add_theme(
        &self,
        id: &str,
        name: &str,
        json: &str,
    ) -> Result<(), ExtrasError> {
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
    pub(in crate::extras) fn set_theme_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<(), ExtrasError> {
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
    pub(in crate::extras) fn rename_theme(&self, id: &str, name: &str) -> Result<(), ExtrasError> {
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
    pub(in crate::extras) fn update_theme_json(
        &self,
        id: &str,
        json: &str,
    ) -> Result<(), ExtrasError> {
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
    pub(in crate::extras) fn move_theme(&self, id: &str, position: u32) -> Result<(), ExtrasError> {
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
    pub(in crate::extras) fn delete_theme(&self, id: &str) -> Result<(), ExtrasError> {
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
    pub(in crate::extras) fn set_setting(&self, key: &str, value: &str) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
        })?;
        Ok(())
    }

    /// The device-only user notes of the account, by user ID. A missing or unreadable value is
    /// an empty map.
    pub(in crate::extras) fn user_notes_local(
        &self,
    ) -> Result<BTreeMap<String, String>, ExtrasError> {
        let value = self.with_conn(|conn| setting_on(conn, "mod.user_notes.local"))?;
        let Some(value) = value else {
            return Ok(BTreeMap::new());
        };
        Ok(serde_json::from_str(&value).unwrap_or_default())
    }

    /// Stores the device-only user notes of the account.
    pub(in crate::extras) fn set_user_notes_local(
        &self,
        notes: &BTreeMap<String, String>,
    ) -> Result<(), ExtrasError> {
        let value = serde_json::to_string(notes)?;
        self.set_setting("mod.user_notes.local", &value)
    }

    /// Stores the device-only notes and the local-only choice together, in one transaction, so a
    /// storage switch never leaves a choice and a note copy disagreeing.
    pub(in crate::extras) fn set_user_notes_local_and_choice(
        &self,
        notes: &BTreeMap<String, String>,
        local: bool,
    ) -> Result<(), ExtrasError> {
        let value = serde_json::to_string(notes)?;
        let choice = if local {
            crate::api::extras::USER_NOTES_LOCAL
        } else {
            crate::api::extras::USER_NOTES_SYNCED
        };
        self.with_transaction(|tx| {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params!["mod.user_notes.local", value],
            )?;
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params!["choice.user-notes-local-only", choice],
            )?;
            Ok(())
        })
    }

    /// The user-added GitLab hosts of the code link previews, in insertion order.
    pub(in crate::extras) fn code_preview_hosts(&self) -> Result<Vec<String>, ExtrasError> {
        let value = self.with_conn(|conn| setting_on(conn, "mod.code_previews.hosts"))?;
        let Some(value) = value else {
            return Ok(Vec::new());
        };
        Ok(serde_json::from_str(&value).unwrap_or_default())
    }

    /// Stores the user-added GitLab hosts of the code link previews.
    pub(in crate::extras) fn set_code_preview_hosts(
        &self,
        hosts: &[String],
    ) -> Result<(), ExtrasError> {
        let value = serde_json::to_string(hosts)?;
        self.set_setting("mod.code_previews.hosts", &value)
    }
    /// The settings of the Split long messages feature, with the defaults for unset values.
    pub(in crate::extras) fn split_settings(&self) -> Result<SplitSettings, ExtrasError> {
        self.with_conn(|conn| {
            let defaults = SplitSettings::default();
            let max_chars = setting_on(conn, "mod.split_long_messages.max_chars")?
                .and_then(|value| value.parse().ok())
                .unwrap_or(defaults.max_chars);
            let keep_formatting = setting_on(conn, "mod.split_long_messages.keep_formatting")?
                .map(|value| value == "true")
                .unwrap_or(defaults.keep_formatting);
            let show_counter = setting_on(conn, "mod.split_long_messages.show_counter")?
                .map(|value| value == "true")
                .unwrap_or(defaults.show_counter);
            Ok(SplitSettings {
                max_chars,
                keep_formatting,
                show_counter,
            })
        })
    }

    /// Stores the settings of the Split long messages feature.
    pub(in crate::extras) fn set_split_settings(
        &self,
        settings: &SplitSettings,
    ) -> Result<(), ExtrasError> {
        self.with_transaction(|tx| {
            for (key, value) in [
                (
                    "mod.split_long_messages.max_chars",
                    settings.max_chars.to_string(),
                ),
                (
                    "mod.split_long_messages.keep_formatting",
                    if settings.keep_formatting {
                        "true"
                    } else {
                        "false"
                    }
                    .to_owned(),
                ),
                (
                    "mod.split_long_messages.show_counter",
                    if settings.show_counter {
                        "true"
                    } else {
                        "false"
                    }
                    .to_owned(),
                ),
            ] {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![key, value],
                )?;
            }
            Ok(())
        })
    }
}
