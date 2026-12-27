//! The messages a sync skipped. The room list asks for one event per room, so the server sends
//! only the last message of a burst and marks the timeline `limited`: a mention followed at once by
//! another message never came. The skipped messages are asked for with one request, and go through
//! the same checks as the ones of the sync.
//!
//! No request is made for a room whose last event is known, older than the start of the
//! notifications, ours or read, nor for a muted room: a new sync session sends every room again,
//! and only those with something new cost a request.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::room::PushContext;
use matrix_sdk::ruma::api::Direction;
use matrix_sdk::ruma::api::client::message::get_message_events;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};
use matrix_sdk::ruma::events::room::encrypted::OriginalSyncRoomEncryptedEvent;
use matrix_sdk::ruma::push::Action;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId, OwnedUserId, UInt, UserId};
use matrix_sdk::sync::{JoinedRoomUpdate, Notification, RoomUpdates};
use matrix_sdk::{Client, Room, RoomState};
use tokio::sync::broadcast::{Receiver, error::RecvError};

use super::{READ_MARGIN_MS, Sink, in_thread, now_ms, to_item};

/// Requests at most at once, for all the rooms of the client.
const CONCURRENT: usize = 2;
/// Events asked for in a gap: a mention further back is missed.
const PAGE: u32 = 30;
/// How long one attempt may take.
const TIMEOUT: Duration = Duration::from_secs(15);
/// Attempts of one request (the SDK counts the first one). A 429 waits as long as it says.
const ATTEMPTS: usize = 2;
/// How long a gap may take in all, waits included: a slot is not held by a server that says to
/// come back much later.
const GIVE_UP: Duration = Duration::from_secs(120);
/// An ordinary message older than this is not notified late. A mention always is.
const ORDINARY_MAX_AGE_MS: u64 = 60_000;

/// The last event a sync brought in a room.
struct Seen {
    event: OwnedEventId,
    sent: u64,
}

/// Messages to ask for in a room.
struct Gap {
    room: OwnedRoomId,
    /// Where they end: the token of the first event the sync did bring.
    from: Option<String>,
    /// The last event known before them, when there is one.
    after: Option<OwnedEventId>,
    /// The last event of the room.
    latest: OwnedEventId,
}

/// The gaps of a client: what was seen, and what is still to ask for (one entry per room).
struct Gaps {
    own: OwnedUserId,
    since: u64,
    seen: HashMap<OwnedRoomId, Seen>,
    waiting: VecDeque<Gap>,
}

impl Gaps {
    /// Notes what a sync brought in `room`, and the gap before it when it may hide something new.
    fn note(&mut self, room: &OwnedRoomId, update: &JoinedRoomUpdate) {
        let events = &update.timeline.events;
        let Some(last) = events.last() else {
            return;
        };
        let Some(latest) = last.event_id().map(ToOwned::to_owned) else {
            return;
        };
        let sent = sent_at(last.raw());
        let before = self.seen.insert(
            room.clone(),
            Seen {
                event: latest.clone(),
                sent,
            },
        );
        // Who writes in a room has read what comes before.
        if events.iter().any(|event| is_ours(event.raw(), &self.own)) {
            self.waiting.retain(|gap| &gap.room != room);
            return;
        }
        if !update.timeline.limited || sent < self.since {
            return;
        }
        if let Some(before) = &before {
            let known = events
                .iter()
                .any(|event| event.event_id() == Some(&*before.event));
            if known || sent.saturating_add(READ_MARGIN_MS) < before.sent {
                return;
            }
        }
        let from = update.timeline.prev_batch.clone();
        // One request for the gaps that wait in the same room: it starts from the newest and goes
        // back to the oldest.
        if let Some(gap) = self.waiting.iter_mut().find(|gap| &gap.room == room) {
            gap.from = from;
            gap.latest = latest;
        } else {
            self.waiting.push_back(Gap {
                room: room.clone(),
                from,
                after: before.map(|before| before.event),
                latest,
            });
        }
    }

    /// Takes the next gap of a room that is not in `busy`.
    fn next(&mut self, busy: &HashSet<OwnedRoomId>) -> Option<Gap> {
        let index = self
            .waiting
            .iter()
            .position(|gap| !busy.contains(&gap.room))?;
        self.waiting.remove(index)
    }
}

/// Follows the syncs of `client` and sends to `sink` what they skipped. Never ends: the watcher
/// drops it, with its requests, when the client changes.
pub(super) async fn follow(client: Client, sink: Sink, mut updates: Receiver<RoomUpdates>) {
    let Some(own) = client.user_id().map(ToOwned::to_owned) else {
        return std::future::pending().await;
    };
    let mut gaps = Gaps {
        own,
        since: sink.since,
        seen: HashMap::new(),
        waiting: VecDeque::new(),
    };
    let mut busy: HashSet<OwnedRoomId> = HashSet::new();
    let mut running = FuturesUnordered::new();
    loop {
        while running.len() < CONCURRENT
            && let Some(gap) = gaps.next(&busy)
        {
            busy.insert(gap.room.clone());
            running.push(fill(&client, &sink, gap));
        }
        tokio::select! {
            update = updates.recv() => match update {
                Ok(update) => {
                    for (room, update) in &update.joined {
                        gaps.note(room, update);
                    }
                }
                Err(RecvError::Lagged(missed)) => {
                    tracing::debug!(missed, "syncs missed while looking for skipped messages");
                }
                Err(RecvError::Closed) => return std::future::pending().await,
            },
            Some(room) = running.next(), if !running.is_empty() => {
                busy.remove(&room);
            }
        }
    }
}

/// Asks for the messages of `gap` and sends the ones to notify. Returns its room.
async fn fill(client: &Client, sink: &Sink, gap: Gap) -> OwnedRoomId {
    if let Some(room) = client.get_room(&gap.room)
        && tokio::time::timeout(GIVE_UP, fill_room(&room, sink, &gap))
            .await
            .is_err()
    {
        tracing::warn!("skipped messages not read: the server takes too long");
    }
    gap.room
}

async fn fill_room(room: &Room, sink: &Sink, gap: &Gap) {
    let own = room.own_user_id();
    if room.state() != RoomState::Joined
        || room.user_defined_notification_mode().await == Some(RoomNotificationMode::Mute)
    {
        return;
    }
    let receipts = own_receipts(room, own).await;
    if receipts.iter().any(|(event, _)| *event == gap.latest) {
        return;
    }

    let mut request = get_message_events::v3::Request::new(gap.room.clone(), Direction::Backward);
    request.from = gap.from.clone();
    request.limit = UInt::from(PAGE);
    let config = RequestConfig::new().timeout(TIMEOUT).retry_limit(ATTEMPTS);
    let page = match room
        .client()
        .send(request)
        .with_request_config(config)
        .await
    {
        Ok(page) => page,
        Err(err) => {
            tracing::warn!(error = %err, "skipped messages not read");
            return;
        }
    };
    let rules = match room.push_context().await {
        Ok(Some(rules)) => rules,
        Ok(None) => return,
        Err(err) => {
            tracing::warn!(error = %err, "skipped messages not checked");
            return;
        }
    };

    // Newest first, until what is known or read.
    let mut skipped = Vec::new();
    let mut only_threads = false;
    for raw in page.chunk {
        let raw: Raw<AnySyncTimelineEvent> = raw.cast();
        let id = raw.get_field::<OwnedEventId>("event_id").ok().flatten();
        if (id.is_some() && id == gap.after) || is_ours(&raw, own) {
            break;
        }
        match receipts
            .iter()
            .find(|(event, _)| Some(event) == id.as_ref())
        {
            Some((_, ReceiptThread::Main)) => only_threads = true,
            Some(_) => break,
            None => {}
        }
        if !only_threads || in_thread(&raw) {
            skipped.push(raw);
        }
    }
    for raw in skipped.into_iter().rev() {
        let sent = sent_at(&raw);
        let (raw, actions) = checked(room, raw, &rules).await;
        let mention = actions.iter().any(Action::is_highlight);
        if !mention && sent.saturating_add(ORDINARY_MAX_AGE_MS) < now_ms() {
            continue;
        }
        let notification = Notification {
            actions,
            event: RawAnySyncOrStrippedTimelineEvent::Sync(raw),
        };
        if let Some(item) = to_item(&notification, room, own, sink.since).await {
            sink.tell(item);
        }
    }
}

/// `raw` decrypted when it can be, and what the push rules say of it: what a sync gives to the
/// handler.
async fn checked(
    room: &Room,
    raw: Raw<AnySyncTimelineEvent>,
    rules: &PushContext,
) -> (Raw<AnySyncTimelineEvent>, Vec<Action>) {
    let kind = raw.get_field::<String>("type").ok().flatten();
    if kind.as_deref() == Some("m.room.encrypted") {
        let encrypted = raw.cast_ref_unchecked::<OriginalSyncRoomEncryptedEvent>();
        if let Ok(event) = room.decrypt_event(encrypted, Some(rules)).await
            && let Some(actions) = event.push_actions()
        {
            return (event.raw().clone(), actions.to_vec());
        }
    }
    let actions = rules.for_event(&raw).await;
    (raw, actions)
}

/// The events our receipts point at in `room`, and what each covers. No request is made.
async fn own_receipts(room: &Room, own: &UserId) -> Vec<(OwnedEventId, ReceiptThread)> {
    let mut found = Vec::new();
    for thread in [ReceiptThread::Unthreaded, ReceiptThread::Main] {
        for kind in [ReceiptType::Read, ReceiptType::ReadPrivate] {
            if let Ok(Some((event, _))) = room.load_user_receipt(kind, &thread, own).await {
                found.push((event, thread.clone()));
            }
        }
    }
    found
}

/// Whether the account wrote `raw`, or joined with it. The other states do not count: a call
/// sends some by itself.
fn is_ours(raw: &Raw<AnySyncTimelineEvent>, own: &UserId) -> bool {
    let field = |name| raw.get_field::<String>(name).ok().flatten();
    field("sender").as_deref() == Some(own.as_str())
        && (field("state_key").is_none() || field("type").as_deref() == Some("m.room.member"))
}

/// When `raw` was sent, in milliseconds since the Unix epoch.
fn sent_at(raw: &Raw<AnySyncTimelineEvent>) -> u64 {
    raw.get_field("origin_server_ts")
        .ok()
        .flatten()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
