//! Feature flags, hidden and pinned rooms, saved messages, GIFs and timed mutes of the store.

use super::*;

impl ExtrasStore {
    /// The enabled features, in [`FeatureId::ALL`] order. Unknown keys are ignored, and a feature
    /// with no stored row uses [`FeatureId::default_enabled`].
    pub fn enabled_features(&self) -> Result<Vec<FeatureId>, ExtrasError> {
        let rows = self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT id, enabled FROM features")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })?;
        let stored: HashMap<FeatureId, bool> = rows
            .iter()
            .filter_map(|(key, enabled)| {
                FeatureId::from_key(key).map(|feature| (feature, *enabled))
            })
            .collect();
        Ok(FeatureId::ALL
            .into_iter()
            .filter(|feature| {
                stored
                    .get(feature)
                    .copied()
                    .unwrap_or_else(|| feature.default_enabled())
            })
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
    pub(in crate::extras) fn start_timed_mute(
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
    pub(in crate::extras) fn timed_mute(
        &self,
        room: &RoomId,
    ) -> Result<Option<StoredMute>, ExtrasError> {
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
    pub(in crate::extras) fn remove_timed_mute(&self, room: &RoomId) -> Result<(), ExtrasError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM timed_mutes WHERE room = ?1",
                params![room.as_str()],
            )
        })?;
        Ok(())
    }

    /// The timed mutes, sorted by room ID.
    pub(in crate::extras) fn timed_mutes(&self) -> Result<Vec<StoredMute>, ExtrasError> {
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
}
