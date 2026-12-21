//! Room lists read from the server (W11 F4): the threads of a room, and its files. Each command
//! answers one page; the `next` token of the answer continues the list.

use matrix_sdk::Room;
use matrix_sdk::room::{ListThreadsOptions, MessagesOptions};
use matrix_sdk::ruma::api::client::filter::{RoomEventFilter, UrlFilter};
use matrix_sdk::ruma::api::client::threads::get_threads::v1::IncludeThreads;
use matrix_sdk::ruma::events::receipt::{Receipt, ReceiptThread, ReceiptType};
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId, uint};
use serde_json::Value;

use crate::api::timeline::{MessageKind, RoomFile, ThreadFilter, ThreadRoot, TimelineEvt};
use crate::api::{Area, Event, EventId, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

use super::TimelineError;
use super::item::message_parts;

/// Server pages one `ListFiles` reads in an encrypted room, at most: bounds the work of a command.
const MAX_PAGES: usize = 5;

/// Files an encrypted room's `ListFiles` collects before it answers.
const MIN_FILES: usize = 10;

/// Answers `TimelineEvt::Threads`: one page of the room's thread roots, newest activity first.
pub(super) async fn threads(
    request: RequestId,
    room: RoomId,
    from: Option<String>,
    filter: ThreadFilter,
    ctx: &CoreCtx,
) {
    match read_threads(&room, from, filter, ctx).await {
        Ok((threads, next)) => ctx.emit(Event::Timeline(TimelineEvt::Threads {
            request,
            room,
            threads,
            next,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "thread list failed");
            report(request, &err, ctx);
        }
    }
}

/// Answers `TimelineEvt::Files`: the room's media messages, newest first, from one page (or
/// several in an encrypted room, see `read_files`).
pub(super) async fn files(request: RequestId, room: RoomId, from: Option<String>, ctx: &CoreCtx) {
    match read_files(&room, from, ctx).await {
        Ok((files, next)) => ctx.emit(Event::Timeline(TimelineEvt::Files {
            request,
            room,
            files,
            next,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "file list failed");
            report(request, &err, ctx);
        }
    }
}

/// Reports a failed list command on the event channel.
fn report(request: RequestId, err: &TimelineError, ctx: &CoreCtx) {
    ctx.error(Area::Timeline, Some(request), err.kind());
}

/// The room, if it is known to the logged-in client. A malformed ID cannot name a known room.
pub(super) fn find_room(room: &RoomId, ctx: &CoreCtx) -> Result<Room, TimelineError> {
    let client = ctx.client().ok_or(TimelineError::NotLoggedIn)?;
    let id = OwnedRoomId::try_from(room.as_str()).map_err(|_| TimelineError::RoomNotFound)?;
    client.get_room(&id).ok_or(TimelineError::RoomNotFound)
}

/// One page of thread roots from the server, and the token of the next page.
async fn read_threads(
    room: &RoomId,
    from: Option<String>,
    filter: ThreadFilter,
    ctx: &CoreCtx,
) -> Result<(Vec<ThreadRoot>, Option<String>), TimelineError> {
    let room = find_room(room, ctx)?;
    let include_threads = match filter {
        ThreadFilter::All => IncludeThreads::All,
        ThreadFilter::Mine => IncludeThreads::Participated,
    };
    let options = ListThreadsOptions {
        include_threads,
        from: from.clone(),
        limit: Some(uint!(20)),
    };
    let page = room.list_threads(options).await?;
    let mut threads = Vec::new();
    for event in &page.chunk {
        if let Some(mut root) = thread_root(event.raw()) {
            root.unread = thread_unread(&room, &root).await;
            threads.push(root);
        }
    }
    Ok((threads, next_token(page.prev_batch_token, from.as_deref())))
}

/// The first page of the room's thread roots, newest activity first, each with its `unread`
/// flag (see `thread_unread`). The threads activity centre scans every room with this.
pub(crate) async fn scan_threads(room: &Room) -> matrix_sdk::Result<Vec<ThreadRoot>> {
    let page = room
        .list_threads(ListThreadsOptions {
            include_threads: IncludeThreads::All,
            from: None,
            limit: Some(uint!(20)),
        })
        .await?;
    let mut threads = Vec::new();
    for event in &page.chunk {
        if let Some(mut root) = thread_root(event.raw()) {
            root.unread = thread_unread(room, &root).await;
            threads.push(root);
        }
    }
    Ok(threads)
}

/// Whether the user has unread replies in `root`, see `unread_from`. A root that is not a
/// thread, and a failed receipt lookup, count as read.
async fn thread_unread(room: &Room, root: &ThreadRoot) -> bool {
    let (Some(latest), Some(replies)) = (root.latest_event.as_ref(), root.replies) else {
        return false;
    };
    let own = room.own_user_id();
    let latest_sender_is_own = root
        .latest_sender
        .as_ref()
        .is_some_and(|sender| sender.as_str() == own.as_str());
    if replies == 0 || latest_sender_is_own {
        return false;
    }
    let Ok(thread) = OwnedEventId::try_from(root.event.as_str()) else {
        return false;
    };
    let receipts = match thread_receipts(room, &thread).await {
        Ok(receipts) => receipts,
        Err(err) => {
            tracing::warn!(error = ?err, "thread receipt lookup failed");
            return false;
        }
    };
    let receipts: Vec<(&str, Option<u64>)> = receipts
        .iter()
        .map(|(event, ts)| (event.as_str(), *ts))
        .collect();
    unread_from_receipts(
        Some(latest.as_str()),
        root.latest_timestamp_ms,
        latest_sender_is_own,
        Some(replies),
        &receipts,
    )
}

/// The own receipts that apply to the thread `thread`: its threaded receipts and the
/// room's unthreaded receipts. An unthreaded receipt reads every thread up to its
/// position, so a newer one clears an older thread receipt; a main-threaded receipt
/// only covers the main timeline and does not appear here.
async fn thread_receipts(
    room: &Room,
    thread: &OwnedEventId,
) -> matrix_sdk::Result<Vec<(OwnedEventId, Option<u64>)>> {
    let own = room.own_user_id();
    let mut receipts = Vec::new();
    for scope in [
        ReceiptThread::Thread(thread.clone()),
        ReceiptThread::Unthreaded,
    ] {
        for kind in [ReceiptType::Read, ReceiptType::ReadPrivate] {
            let Some((event, receipt)) = room.load_user_receipt(kind, &scope, own).await? else {
                continue;
            };
            receipts.push((event, receipt_ts(&receipt)));
        }
    }
    Ok(receipts)
}

/// The timestamp of `receipt` in milliseconds, when it has one.
fn receipt_ts(receipt: &Receipt) -> Option<u64> {
    receipt.ts.map(|ts| u64::from(ts.0))
}

/// The unread decision for a thread root against one receipt, see
/// [`unread_from_receipts`].
#[cfg(test)]
fn unread_from(
    latest_event: Option<&str>,
    latest_ts: Option<u64>,
    latest_sender_is_own: bool,
    replies: Option<u32>,
    receipt: Option<(&str, Option<u64>)>,
) -> bool {
    let receipts: Vec<(&str, Option<u64>)> = receipt.into_iter().collect();
    unread_from_receipts(
        latest_event,
        latest_ts,
        latest_sender_is_own,
        replies,
        &receipts,
    )
}

/// The unread decision for a thread root. Read when the root has no replies, the latest reply
/// is the user's own, or the server sent no latest reply. Otherwise it is read when any
/// applicable receipt is on the latest reply or is at or after its timestamp; unread when
/// none does. When a receipt's timestamp is missing and its event is not the latest, it does
/// not make the thread read.
fn unread_from_receipts(
    latest_event: Option<&str>,
    latest_ts: Option<u64>,
    latest_sender_is_own: bool,
    replies: Option<u32>,
    receipts: &[(&str, Option<u64>)],
) -> bool {
    let Some(latest) = latest_event else {
        return false;
    };
    if latest_sender_is_own || replies.unwrap_or(0) == 0 {
        return false;
    }
    !receipts.iter().any(|(event, ts)| {
        if *event == latest {
            return true;
        }
        match (ts, latest_ts) {
            (Some(ts), Some(latest_ts)) => *ts >= latest_ts,
            _ => false,
        }
    })
}

/// Files of one command, and the token of the next page. Unencrypted rooms are read in one server
/// page, filtered by the server (media always has a URL). Encrypted rooms hide the URL, so their
/// pages are filtered after decryption, and read until `MIN_FILES` files are collected, the end
/// is reached, or `MAX_PAGES` pages were read: an empty answer with a token is then possible. A
/// failure on a later page answers the files read so far, with the token of the last good page.
/// Both kinds are limited to message events, so reactions and state events do not fill a page.
async fn read_files(
    room: &RoomId,
    from: Option<String>,
    ctx: &CoreCtx,
) -> Result<(Vec<RoomFile>, Option<String>), TimelineError> {
    let room = find_room(room, ctx)?;
    if !room.encryption_state().is_encrypted() {
        return read_file_page(&room, from, false).await;
    }
    let mut files = Vec::new();
    let mut cursor = from;
    for page in 1..=MAX_PAGES {
        let (chunk, next) = match read_file_page(&room, cursor.clone(), true).await {
            Ok(read) => read,
            Err(err) if page == 1 => return Err(err),
            Err(err) => {
                tracing::warn!(error = %err, "later file page failed, answering the pages read");
                return Ok((files, cursor));
            }
        };
        files.extend(chunk);
        cursor = next;
        if cursor.is_none() || files.len() >= MIN_FILES {
            break;
        }
    }
    Ok((files, cursor))
}

/// One server page of media messages, and the token of the next page. `encrypted` pages are not
/// filtered by URL (the URL of an encrypted event is hidden), only by type.
async fn read_file_page(
    room: &Room,
    from: Option<String>,
    encrypted: bool,
) -> Result<(Vec<RoomFile>, Option<String>), TimelineError> {
    let mut types = vec!["m.room.message".to_owned()];
    let mut filter = RoomEventFilter::default();
    if encrypted {
        types.push("m.room.encrypted".to_owned());
    } else {
        filter.url_filter = Some(UrlFilter::EventsWithUrl);
    }
    filter.types = Some(types);
    let mut options = MessagesOptions::backward().from(from.as_deref());
    options.limit = uint!(30);
    options.filter = filter;
    let page = room.messages(options).await?;
    let files = page
        .chunk
        .iter()
        .filter_map(|event| file(event.raw()))
        .collect();
    Ok((files, next_token(page.end, from.as_deref())))
}

/// The token of the next page. A server that repeats the token of the page just read has no
/// further page, so the repeated token is dropped to end the walk.
fn next_token(next: Option<String>, from: Option<&str>) -> Option<String> {
    next.filter(|token| from != Some(token.as_str()))
}

/// The contract's view of a thread root. `None` when the event does not parse. A redacted root
/// is kept without a body. The bundled `m.thread` summary is read from the raw JSON, and a
/// malformed summary is dropped without dropping the root.
pub(crate) fn thread_root(raw: &Raw<AnySyncTimelineEvent>) -> Option<ThreadRoot> {
    let json: Value = raw.deserialize_as().ok()?;
    // The summary is stripped before parsing: a malformed one would make ruma reject the whole
    // event, and the root must stay listed. It is read from `json` below.
    let mut bare = json.clone();
    if let Some(unsigned) = bare.get_mut("unsigned").and_then(Value::as_object_mut) {
        unsigned.remove("m.relations");
    }
    let event: AnySyncTimelineEvent = serde_json::from_value(bare).ok()?;
    let body = match &event {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(message),
        )) => preview_body(&message.content.msgtype),
        _ => None,
    };
    let summary = json.pointer("/unsigned/m.relations/m.thread");
    let latest = summary.and_then(|summary| summary.get("latest_event"));
    Some(ThreadRoot {
        event: EventId::from(event.event_id().as_str()),
        sender: UserId::from(event.sender().as_str()),
        body,
        redacted: json.pointer("/unsigned/redacted_because").is_some(),
        timestamp_ms: Some(u64::from(event.origin_server_ts().0)),
        replies: summary
            .and_then(|summary| summary.get("count"))
            .and_then(Value::as_u64)
            .and_then(|count| u32::try_from(count).ok()),
        latest_sender: latest
            .and_then(|latest| latest.get("sender"))
            .and_then(Value::as_str)
            .map(UserId::from),
        latest_body: latest
            .and_then(|latest| latest.pointer("/content/body"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        latest_event: latest
            .and_then(|latest| latest.get("event_id"))
            .and_then(Value::as_str)
            .map(EventId::from),
        latest_timestamp_ms: latest
            .and_then(|latest| latest.get("origin_server_ts"))
            .and_then(Value::as_u64),
        // Decided by `thread_unread`, which needs the room.
        unread: false,
    })
}

/// The contract's view of a file message. `None` for any other event: other message types,
/// redacted or unparsable events, and media whose source cannot be kept.
fn file(raw: &Raw<AnySyncTimelineEvent>) -> Option<RoomFile> {
    let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
        SyncMessageLikeEvent::Original(message),
    )) = raw.deserialize().ok()?
    else {
        return None;
    };
    let (body, _, kind) = message_parts(&message.content.msgtype)?;
    if !matches!(
        kind,
        MessageKind::Image(_)
            | MessageKind::File(_)
            | MessageKind::Audio(_)
            | MessageKind::Voice(_)
            | MessageKind::Video(_)
    ) {
        return None;
    }
    Some(RoomFile {
        event: EventId::from(message.event_id.as_str()),
        sender: UserId::from(message.sender.as_str()),
        timestamp_ms: Some(u64::from(message.origin_server_ts.0)),
        body,
        kind,
    })
}

/// The plain-text preview of a message: the body of text, emote, notice and media messages.
fn preview_body(msgtype: &MessageType) -> Option<String> {
    match msgtype {
        MessageType::Text(_)
        | MessageType::Emote(_)
        | MessageType::Notice(_)
        | MessageType::Image(_)
        | MessageType::File(_)
        | MessageType::Audio(_)
        | MessageType::Video(_) => Some(msgtype.body().to_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
