//! The subscription store queries: subscriptions, their matches, trimming and redactions.

use super::*;

/// A stored subscription, as read from the store.
pub(super) struct Stored {
    pub(super) id: u64,
    pub(super) room: String,
    pub(super) word: String,
    pub(super) days: u32,
    pub(super) seen_ms: u64,
}

/// The subscriptions of the store. Empty while the feature is off, so nothing is listed or
/// backfilled.
pub(super) fn stored_on(conn: &Connection) -> rusqlite::Result<Vec<Stored>> {
    if !feature_on(conn, FeatureId::MessageSubscriptions)? {
        return Ok(Vec::new());
    }
    let mut stmt =
        conn.prepare("SELECT id, room_id, word, days, seen_ms FROM subscriptions ORDER BY id")?;
    let rows = stmt.query_map([], |row| {
        Ok(Stored {
            id: from_column(row.get(0)?),
            room: row.get(1)?,
            word: row.get(2)?,
            days: u32::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
            seen_ms: from_column(row.get(4)?),
        })
    })?;
    rows.collect()
}

/// The list as the UI shows it: the counts of each subscription within its window. The room names
/// are the room IDs here; `emit_list` resolves them.
pub(super) fn snapshot_on(conn: &Connection, now: u64) -> rusqlite::Result<Vec<Subscription>> {
    let mut subscriptions = Vec::new();
    for stored in stored_on(conn)? {
        let (total, new) = counts_on(conn, &stored, now)?;
        subscriptions.push(Subscription {
            id: stored.id,
            room: RoomId::from(stored.room.as_str()),
            room_name: stored.room,
            word: SubscriptionWord(stored.word),
            days: stored.days,
            total,
            new,
        });
    }
    Ok(subscriptions)
}

/// The matches of a subscription within its window, and those of them that arrived after it was
/// last marked seen.
pub(super) fn counts_on(
    conn: &Connection,
    stored: &Stored,
    now: u64,
) -> rusqlite::Result<(u32, u32)> {
    let (total, new): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(CASE WHEN arrived_ms > ?3 THEN 1 ELSE 0 END), 0) \
         FROM subscription_matches WHERE subscription_id = ?1 AND ts >= ?2",
        params![
            to_column(stored.id),
            to_column(window_start(stored.days, now)),
            to_column(stored.seen_ms)
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok((count_u32(total), count_u32(new)))
}

/// A count as a `u32`, saturated (a count this large is not expected).
pub(super) fn count_u32(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The matches of a subscription within its window, newest first. `SubscriptionNotFound` while
/// the feature is off or the subscription is unknown. Sender names are not resolved here.
pub(super) fn matches_in(
    store: &ExtrasStore,
    id: u64,
    now: u64,
) -> Result<Vec<SubscriptionMatch>, ExtrasError> {
    store
        .with_conn(|conn| matches_on(conn, id, now))?
        .ok_or(ExtrasError::SubscriptionNotFound)
}

/// The matches of a subscription within its window, newest first. `None` when the feature is off
/// or the subscription is unknown.
pub(super) fn matches_on(
    conn: &Connection,
    id: u64,
    now: u64,
) -> rusqlite::Result<Option<Vec<SubscriptionMatch>>> {
    if !feature_on(conn, FeatureId::MessageSubscriptions)? {
        return Ok(None);
    }
    let days: Option<i64> = conn
        .query_row(
            "SELECT days FROM subscriptions WHERE id = ?1",
            params![to_column(id)],
            |row| row.get(0),
        )
        .optional()?;
    let Some(days) = days else {
        return Ok(None);
    };
    let days = u32::try_from(days).unwrap_or(0);
    let mut stmt = conn.prepare(
        "SELECT m.event_id, s.room_id, m.sender, m.body, m.ts \
         FROM subscription_matches m JOIN subscriptions s ON s.id = m.subscription_id \
         WHERE m.subscription_id = ?1 AND m.ts >= ?2 \
         ORDER BY m.ts DESC, m.event_id DESC",
    )?;
    let rows = stmt.query_map(
        params![to_column(id), to_column(window_start(days, now))],
        |row| {
            Ok(SubscriptionMatch {
                event: EventId::from(row.get::<_, String>(0)?.as_str()),
                room: RoomId::from(row.get::<_, String>(1)?.as_str()),
                sender: UserId::from(row.get::<_, String>(2)?.as_str()),
                sender_name: None,
                body: row.get(3)?,
                timestamp_ms: from_column(row.get(4)?),
            })
        },
    )?;
    Ok(Some(rows.collect::<rusqlite::Result<Vec<_>>>()?))
}

/// Adds a subscription on a connection. Returns `false` when the room already has the word
/// (the existing subscription is kept, its look-back too).
pub(super) fn add_on(
    conn: &Connection,
    room: &RoomId,
    word: &str,
    days: u32,
    now: u64,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "INSERT INTO subscriptions (room_id, word, word_key, days, seen_ms, created_ms) \
         VALUES (?1, ?2, ?3, ?4, 0, ?5) ON CONFLICT (room_id, word_key) DO NOTHING",
        params![
            room.as_str(),
            word,
            word_key(word),
            i64::from(days),
            to_column(now)
        ],
    )?;
    Ok(changed > 0)
}

/// Removes a subscription and its matches on a connection.
pub(super) fn remove_on(conn: &Connection, id: u64) -> rusqlite::Result<bool> {
    conn.execute(
        "DELETE FROM subscription_matches WHERE subscription_id = ?1",
        params![to_column(id)],
    )?;
    let changed = conn.execute(
        "DELETE FROM subscriptions WHERE id = ?1",
        params![to_column(id)],
    )?;
    Ok(changed > 0)
}

/// Marks the matches of a subscription as seen at `now`, on a connection.
pub(super) fn mark_seen_on(conn: &Connection, id: u64, now: u64) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE subscriptions SET seen_ms = ?2 WHERE id = ?1",
        params![to_column(id), to_column(now)],
    )?;
    Ok(changed > 0)
}

/// The subscriptions of a room, as (ID, word), on a connection.
pub(super) fn subscriptions_in_room_on(
    conn: &Connection,
    room: &RoomId,
) -> rusqlite::Result<Vec<(u64, String)>> {
    let mut stmt = conn.prepare("SELECT id, word FROM subscriptions WHERE room_id = ?1")?;
    let rows = stmt.query_map(params![room.as_str()], |row| {
        Ok((from_column(row.get(0)?), row.get(1)?))
    })?;
    rows.collect()
}

/// A match to write: the message it is filed under, its text and the times it counts with.
pub(super) struct Found<'a> {
    pub(super) event: &'a EventId,
    pub(super) sender: &'a UserId,
    pub(super) body: &'a str,
    pub(super) ts: u64,
    pub(super) arrived: u64,
    /// The edit that gave the text, `None` for the original text.
    pub(super) edit: Option<&'a EventId>,
}

/// Files a match of subscription `id`. An original text never replaces the text of an edit that is
/// already filed; an edit replaces the text, and keeps the time and sender of its original.
/// Returns whether a row was written.
pub(super) fn upsert_on(conn: &Connection, id: u64, found: &Found) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "INSERT INTO subscription_matches (subscription_id, event_id, sender, body, ts, arrived_ms, edit_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (subscription_id, event_id) DO UPDATE SET body = excluded.body, edit_id = excluded.edit_id \
         WHERE subscription_matches.sender = excluded.sender \
           AND (subscription_matches.edit_id IS NULL OR excluded.edit_id IS NOT NULL)",
        params![
            to_column(id),
            found.event.as_str(),
            found.sender.as_str(),
            found.body,
            to_column(found.ts),
            to_column(found.arrived),
            found.edit.map(|edit| edit.as_str().to_owned()),
        ],
    )?;
    Ok(changed > 0)
}

/// The sender and time an edit of `original` counts with, for subscription `id`: the row of the
/// original when there is one, else the original in the batch or in the event cache. `None` when the
/// original is not known.
pub(super) fn origin_on(
    conn: &Connection,
    id: u64,
    room: &RoomId,
    original: &EventId,
    known: &Known,
) -> rusqlite::Result<Option<(UserId, u64)>> {
    let row: Option<(String, i64)> = conn
        .query_row(
            "SELECT sender, ts FROM subscription_matches WHERE subscription_id = ?1 AND event_id = ?2",
            params![to_column(id), original.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((sender, ts)) = row {
        return Ok(Some((UserId::from(sender.as_str()), from_column(ts))));
    }
    Ok(known
        .get(&key(room.as_str(), original.as_str()))
        .map(|original| (original.sender.clone(), original.ts)))
}

/// Removes the match of `event` for subscription `id`. Returns whether a row was removed.
pub(super) fn delete_match_on(conn: &Connection, id: u64, event: &str) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "DELETE FROM subscription_matches WHERE subscription_id = ?1 AND event_id = ?2",
        params![to_column(id), event],
    )?;
    Ok(changed > 0)
}

/// Removes the matches of a redacted event in a room, on every subscription of the room.
pub(super) fn remove_redacted_on(
    conn: &Connection,
    room: &RoomId,
    event: &EventId,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "DELETE FROM subscription_matches WHERE event_id = ?2 AND subscription_id IN \
         (SELECT id FROM subscriptions WHERE room_id = ?1)",
        params![room.as_str(), event.as_str()],
    )?;
    Ok(changed > 0)
}

/// Re-derives the matches that show the text of a redacted edit `edit` in a room: the text goes back
/// to the original's, when the original is known and still matches; otherwise the match is removed.
pub(super) fn redact_edit_on(
    conn: &Connection,
    room: &RoomId,
    edit: &EventId,
    known: &Known,
) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(
        "SELECT m.subscription_id, m.event_id, s.word \
         FROM subscription_matches m JOIN subscriptions s ON s.id = m.subscription_id \
         WHERE s.room_id = ?1 AND m.edit_id = ?2",
    )?;
    let rows: Vec<(i64, String, String)> = stmt
        .query_map(params![room.as_str(), edit.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = false;
    for (id, event, word) in rows {
        let id = from_column(id);
        let original = known
            .get(&key(room.as_str(), &event))
            .filter(|original| body_matches(&original.body, &word));
        match original {
            Some(original) => {
                let body = cut_chars(&original.body, MAX_BODY_CHARS);
                changed |= conn.execute(
                    "UPDATE subscription_matches SET body = ?3, edit_id = NULL \
                     WHERE subscription_id = ?1 AND event_id = ?2",
                    params![to_column(id), event, body],
                )? > 0;
            }
            None => {
                changed |= delete_match_on(conn, id, &event)?;
            }
        }
    }
    Ok(changed)
}

/// The originals, as (room ID, event ID), of the edits that the matches show: the edits named by
/// `edits` (as (room ID, edit event ID)).
pub(super) fn edited_originals_on(
    conn: &Connection,
    edits: &[(String, String)],
) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT m.event_id FROM subscription_matches m JOIN subscriptions s ON s.id = m.subscription_id \
         WHERE s.room_id = ?1 AND m.edit_id = ?2",
    )?;
    let mut found = Vec::new();
    for (room, edit) in edits {
        let rows = stmt.query_map(params![room, edit], |row| row.get::<_, String>(0))?;
        for row in rows {
            found.push((room.clone(), row?));
        }
    }
    Ok(found)
}

/// Keeps the newest [`MAX_MATCHES`] matches of a subscription, by timestamp.
pub(super) fn trim_matches_on(conn: &Connection, id: u64) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM subscription_matches WHERE subscription_id = ?1 AND event_id NOT IN \
         (SELECT event_id FROM subscription_matches WHERE subscription_id = ?1 \
          ORDER BY ts DESC, event_id DESC LIMIT ?2)",
        params![to_column(id), i64::from(MAX_MATCHES)],
    )?;
    Ok(())
}

/// Adds a subscription in the store. Returns `false` when it already exists. `FeatureOff` when the
/// feature is off (nothing is written then).
pub(super) fn add_in(
    store: &ExtrasStore,
    room: &RoomId,
    word: &str,
    days: u32,
    now: u64,
) -> Result<bool, ExtrasError> {
    let added = store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::MessageSubscriptions)? {
            return Ok(None);
        }
        add_on(tx, room, word, days, now).map(Some)
    })?;
    added.ok_or(ExtrasError::FeatureOff)
}

/// Removes a subscription in the store. Returns `false` when it is unknown, or when the feature is
/// off.
pub(super) fn remove_in(store: &ExtrasStore, id: u64) -> Result<bool, ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::MessageSubscriptions)? {
            return Ok(false);
        }
        remove_on(tx, id)
    })
}

/// Marks a subscription seen in the store. Returns `false` when it is unknown, or when the feature
/// is off.
pub(super) fn mark_seen_in(store: &ExtrasStore, id: u64, now: u64) -> Result<bool, ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::MessageSubscriptions)? {
            return Ok(false);
        }
        mark_seen_on(tx, id, now)
    })
}
