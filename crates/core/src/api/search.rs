//! Search contract: local encrypted index and server search (W4). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{EventId, RequestId, RoomId, UserId};

/// Where a search looks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchScope {
    /// One room (the current room).
    Room(RoomId),
    /// Every joined room.
    AllRooms,
}

/// Where a hit came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HitSource {
    /// The local encrypted index (works for encrypted rooms).
    Local,
    /// The homeserver `/search` (unencrypted rooms only).
    Server,
}

/// One message around a hit, to show it in context.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchLine {
    /// The sender.
    pub sender: UserId,
    /// The sender's display name in the room, from the local state (no request). `None` when
    /// the room or the member is not known locally: show the user id then.
    pub sender_name: Option<String>,
    /// The message text (plain).
    pub body: String,
}

/// One search result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    /// The room of the event.
    pub room: RoomId,
    /// The matching event.
    pub event: EventId,
    /// Who sent it.
    pub sender: UserId,
    /// The sender's display name in the room, from the local state (no request). `None` when
    /// the room or the member is not known locally: show the user id then.
    pub sender_name: Option<String>,
    /// When, in milliseconds since the Unix epoch.
    pub ts_ms: u64,
    /// The message text (plain).
    pub body: String,
    /// Relevance, for ordering inside one source (scores of different sources are not comparable).
    pub score: Option<f32>,
    /// Where the hit came from.
    pub source: HitSource,
    /// Messages before the hit, oldest first (empty unless context was asked).
    pub before: Vec<SearchLine>,
    /// Messages after the hit, oldest first (empty unless context was asked).
    pub after: Vec<SearchLine>,
}

/// State of the local index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexState {
    /// Indexing is off (`SetIndexing { enabled: false }`), or the build has no local index.
    Disabled,
    /// New events are indexed as they arrive; nothing left to backfill.
    Idle,
    /// Old messages are being fetched and indexed.
    Crawling {
        /// Rooms whose history is done.
        rooms_done: u64,
        /// Rooms to crawl in total.
        rooms_total: u64,
    },
    /// The index cannot be opened (e.g. the keyring password changed): offer `DeleteIndex`.
    Unreadable,
}

/// Size of the local index on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStats {
    /// Rooms that have an index.
    pub rooms: u64,
    /// Bytes on disk.
    pub size_bytes: u64,
}

/// Commands for the search area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SearchCmd {
    /// Health check: the area handler answers [`SearchEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Turn local indexing and the history crawler on or off (the UI sends the saved setting
    /// after each login).
    SetIndexing {
        /// `true`: index and crawl.
        enabled: bool,
    },
    /// Start emitting [`SearchEvt::IndexStatus`] (first value at once, then on change).
    WatchIndex,
    /// Search messages. Answers [`SearchEvt::Results`]. Local hits (when the index is on) and
    /// server hits are merged; ask the next page with the returned token.
    Search {
        /// The request being answered.
        request: RequestId,
        /// What to look for (plain words; the UI does not need to know the index syntax).
        query: String,
        /// Where to look.
        scope: SearchScope,
        /// Token from the previous `Results::next_page`, `None` for the first page.
        page: Option<String>,
        /// Messages to load before and after each hit (0 = none, at most 5).
        context: u8,
    },
    /// Size of the local index. Answers [`SearchEvt::IndexStats`].
    GetIndexStats {
        /// The request being answered.
        request: RequestId,
    },
    /// Delete the local index. It happens before the next client build (an open index cannot be
    /// removed safely): answers [`SearchEvt::IndexDeleted`] with `restart_required: true`.
    DeleteIndex {
        /// The request being answered.
        request: RequestId,
    },
}

/// Events from the search area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SearchEvt {
    /// Answer to [`SearchCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// The local index state (after `WatchIndex`).
    IndexStatus(IndexState),
    /// Answer to `Search`: hits in display order.
    Results {
        /// The request being answered.
        request: RequestId,
        /// One page of hits.
        hits: Vec<SearchHit>,
        /// Opaque token for the next page, `None` when there is no more.
        next_page: Option<String>,
    },
    /// Answer to `GetIndexStats`.
    IndexStats {
        /// The request being answered.
        request: RequestId,
        /// The size.
        stats: IndexStats,
    },
    /// Answer to `DeleteIndex`.
    IndexDeleted {
        /// The request being answered.
        request: RequestId,
        /// `true`: the files go at the next start, the index stays usable until then.
        restart_required: bool,
    },
}
