//! The rows a thread list has sent, so that a reply the SDK removes can keep its place.

use matrix_sdk::Room;
use matrix_sdk::ruma::EventId as SdkEventId;

use super::*;
use crate::api::timeline::{EventKey, TimelineContent, TimelineItemKind};
use crate::timeline::item::redaction_from_unsigned;

/// The rows of a thread list, as they were sent. A redaction strips the thread relation of a reply,
/// so the SDK drops the reply from the thread. The list keeps it, as a redacted row in the same
/// place, when the room's event cache confirms the redaction.
#[derive(Default)]
pub(in crate::timeline) struct ThreadRows {
    /// `None` for a list that is not a thread: it keeps no rows.
    rows: Option<Vec<TimelineItem>>,
}

impl ThreadRows {
    /// The rows of a list that starts from `snapshot`. `thread` says whether the list is a thread.
    pub(super) fn new(thread: bool, snapshot: &[TimelineItem]) -> Self {
        Self {
            rows: thread.then(|| snapshot.to_vec()),
        }
    }

    /// Turns the removal of a redacted reply into a redacted row, then records `diff` as sent.
    /// `diff` must be the one about to be sent.
    pub(super) async fn track(&mut self, room: &Room, diff: &mut ListDiff<TimelineItem>) {
        let Some(rows) = self.rows.as_mut() else {
            return;
        };
        if let ListDiff::Remove { index } = *diff
            && let Some(row) = redacted_row(room, rows, index).await
        {
            *diff = ListDiff::Set { index, value: row };
        }
        if let Err(err) = diff.clone().apply(rows) {
            tracing::warn!(error = ?err, "thread rows out of step with the SDK");
        }
    }
}

/// The row at `index` of `rows` as a redacted row, when it is a reply that the room's event cache
/// holds redacted. `None` for any other row or when the cache does not confirm the redaction.
async fn redacted_row(room: &Room, rows: &[TimelineItem], index: usize) -> Option<TimelineItem> {
    let row = rows.get(index)?;
    let TimelineItemKind::Event(event) = &row.kind else {
        return None;
    };
    let EventKey::Remote(id) = &event.key else {
        return None;
    };
    if event.redaction_pending {
        return None;
    }
    let sdk_id = <&SdkEventId>::try_from(id.as_str()).ok()?;
    let (cache, _handles) = room.event_cache().await.ok()?;
    let found = cache.find_event(sdk_id).await.ok().flatten()?;
    let unsigned = found
        .raw()
        .get_field::<serde_json::Value>("unsigned")
        .ok()
        .flatten()?;
    let redaction = redaction_from_unsigned(&unsigned)?;

    let mut row = row.clone();
    if let TimelineItemKind::Event(event) = &mut row.kind {
        // The shape the SDK gives a redacted event: no content, no relation, no reactions.
        event.content = TimelineContent::Redacted;
        event.redaction = Some(redaction);
        event.reactions.clear();
        event.edited = false;
        event.in_reply_to = None;
        event.thread_root = None;
        event.thread_summary = None;
    }
    Some(row)
}
