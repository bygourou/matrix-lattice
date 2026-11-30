//! Word and body matching, the order of taps, and the known originals of edits.

use super::*;

/// Checks the word and the room of an add. The word is trimmed and checked; the room must be a
/// joined room of the logged-in account.
pub(super) fn checked_add(room: &RoomId, word: &str, ctx: &CoreCtx) -> Result<String, ExtrasError> {
    let word = checked_word(word)?;
    let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
    if joined_room(&client, room.as_str()).is_none() {
        return Err(ExtrasError::InvalidSubscription(
            "the room is not one of the joined rooms",
        ));
    }
    Ok(word)
}

/// The word as it is stored: trimmed, non-empty and at most [`SUBSCRIPTION_WORD_MAX_CHARS`]
/// characters. The reasons are fixed texts: they never contain the word.
pub(in crate::extras) fn checked_word(word: &str) -> Result<String, ExtrasError> {
    let word = word.trim();
    if word.is_empty() {
        return Err(ExtrasError::InvalidSubscription("the word is empty"));
    }
    let max = usize::try_from(SUBSCRIPTION_WORD_MAX_CHARS).unwrap_or(usize::MAX);
    if word.chars().count() > max {
        return Err(ExtrasError::InvalidSubscription(
            "the word is longer than 100 characters",
        ));
    }
    Ok(word.to_owned())
}

/// The case fold of matching: each character lowercased on its own, with no context. Words and
/// bodies are both folded this way, so a word matches the same text on both sides.
pub(super) fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// The key that makes a word unique in its room: trimmed and folded.
pub(in crate::extras) fn word_key(word: &str) -> String {
    fold(word.trim())
}

/// Whether `body` contains `word`, case insensitively (the same fold on both sides). An empty body
/// or word never matches.
pub(in crate::extras) fn body_matches(body: &str, word: &str) -> bool {
    let word = fold(word.trim());
    !body.is_empty() && !word.is_empty() && fold(body).contains(&word)
}

/// The start of the look-back window, in milliseconds. `0` days means no window: every match
/// counts.
pub(in crate::extras) fn window_start(days: u32, now: u64) -> u64 {
    if days == 0 {
        return 0;
    }
    now.saturating_sub(u64::from(days).saturating_mul(DAY_MS))
}

/// The order a batch is applied in: an original message first, then its edits, then the
/// redactions, so a match is never removed before it is made. Edits are ordered by timestamp, then
/// by event ID.
pub(in crate::extras) fn ordered(mut taps: Vec<Tap>) -> Vec<Tap> {
    taps.sort_by_key(order_key);
    taps
}

/// The sort key of [`ordered`]: the class of the tap, then its timestamp, then its event ID.
pub(super) fn order_key(tap: &Tap) -> (u8, u64, String) {
    match tap {
        Tap::Message {
            event,
            replaces: None,
            timestamp_ms,
            ..
        } => (0, *timestamp_ms, event.as_str().to_owned()),
        Tap::Message {
            event,
            timestamp_ms,
            ..
        } => (1, *timestamp_ms, event.as_str().to_owned()),
        Tap::Redaction { redacts, .. } => (2, 0, redacts.as_str().to_owned()),
    }
}

/// Keeps one tap per event of a backfill. An original that an edit replaces is dropped: the edit
/// carries its text. Redactions are kept as they are.
pub(super) fn one_per_event(taps: Vec<Tap>) -> Vec<Tap> {
    let replaced: HashSet<String> = taps
        .iter()
        .filter_map(|tap| match tap {
            Tap::Message {
                replaces: Some(original),
                ..
            } => Some(original.as_str().to_owned()),
            _ => None,
        })
        .collect();
    let mut seen = HashSet::new();
    taps.into_iter()
        .filter(|tap| match tap {
            Tap::Message {
                event,
                replaces: None,
                ..
            } => !replaced.contains(event.as_str()) && seen.insert(event.as_str().to_owned()),
            Tap::Message { event, .. } => seen.insert(event.as_str().to_owned()),
            Tap::Redaction { .. } => true,
        })
        .collect()
}

/// The phrase query of the search index for `word`: the word in double quotes, with `"` and `\`
/// escaped. `None` when the word has no letter or digit, which the index cannot find.
#[cfg(feature = "search-index")]
pub(super) fn phrase_of(word: &str) -> Option<String> {
    if !word.chars().any(char::is_alphanumeric) {
        return None;
    }
    let mut quoted = String::with_capacity(word.len() + 2);
    quoted.push('"');
    for c in word.chars() {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    Some(quoted)
}

/// When a match is written: a live tap arrived now; a backfilled one arrived with its event.
#[derive(Clone, Copy, Debug)]
pub(super) enum Arrival {
    Live(u64),
    Backfill,
}

/// The time a match arrived: now for a live tap, the event time for a backfilled one.
pub(super) fn arrived_for(arrival: Arrival, ts: u64) -> u64 {
    match arrival {
        Arrival::Live(now) => now,
        Arrival::Backfill => ts,
    }
}

/// An original message, as the edits and redactions of a batch need it.
#[derive(Clone, Debug)]
pub(super) struct Original {
    pub(super) sender: UserId,
    pub(super) ts: u64,
    pub(super) body: String,
}

/// The originals a batch can refer to, by (room ID, event ID).
pub(super) type Known = HashMap<(String, String), Original>;

/// The key of [`Known`].
pub(super) fn key(room: &str, event: &str) -> (String, String) {
    (room.to_owned(), event.to_owned())
}

/// The originals of the messages of a batch itself.
pub(super) fn batch_known(taps: &[Tap]) -> Known {
    let mut known = Known::new();
    for tap in taps {
        if let Tap::Message {
            room,
            event,
            sender,
            body,
            replaces: None,
            timestamp_ms,
            ..
        } = tap
        {
            known.insert(
                key(room.as_str(), event.as_str()),
                Original {
                    sender: sender.clone(),
                    ts: *timestamp_ms,
                    body: body.clone(),
                },
            );
        }
    }
    known
}
