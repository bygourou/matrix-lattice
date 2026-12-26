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

/// What a message carries, for the `has:` filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HasKind {
    /// A picture.
    Image,
    /// A file that is not a picture, a video or a sound.
    File,
    /// A video.
    Video,
    /// A sound: an audio file or a voice message.
    Audio,
    /// A web link in the text (a mention of a person or of a room is not one).
    Link,
}

/// The filters of a message search. Values of the same filter are alternatives, different filters
/// all apply. With any filter set the search runs on the local index only: the server is not asked.
/// `Debug` prints how many there are, never which: commands are logged.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchFilters {
    /// Sent by one of these people.
    pub from: Vec<UserId>,
    /// In one of these joined rooms, whatever the [`SearchScope`] is.
    pub rooms: Vec<RoomId>,
    /// Carrying one of these.
    pub has: Vec<HasKind>,
    /// Sent at this time or later, in milliseconds since the Unix epoch.
    pub after_ms: Option<u64>,
    /// Sent before this time (excluded), in milliseconds since the Unix epoch.
    pub before_ms: Option<u64>,
}

impl SearchFilters {
    /// Whether nothing is filtered.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl std::fmt::Debug for SearchFilters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchFilters")
            .field("from", &self.from.len())
            .field("rooms", &self.rooms.len())
            .field("has", &self.has.len())
            .field("after", &self.after_ms.is_some())
            .field("before", &self.before_ms.is_some())
            .finish()
    }
}

/// What a filtered page says about itself (see [`SearchEvt::Results`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilteredPage {
    /// The page stopped to stay quick, before it was full: messages back to this time (in
    /// milliseconds since the Unix epoch) were looked at, `next_page` looks further. Such a page
    /// can be empty.
    pub searched_back_to_ms: Option<u64>,
    /// The oldest message the index has of the room searched. Only on the first page, and only when
    /// one room is searched.
    pub oldest_ms: Option<u64>,
}

/// What the user typed as the value of a filter. `Debug` hides it: commands are logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FilterText(pub String);

impl std::fmt::Debug for FilterText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A person or a room a filter can name.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterTarget {
    /// For `from:`.
    Person(UserId),
    /// For `in:`.
    Room(RoomId),
}

/// One answer to [`SearchCmd::FindFilter`]. `Debug` hides the names: events are logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterMatch {
    /// Who or what it is.
    pub target: FilterTarget,
    /// The display name, or the id when there is none.
    pub name: String,
    /// Tells two of the same name apart: the user id, the room alias.
    pub detail: Option<String>,
    /// The text asked is exactly this name, id or alias (ignoring case).
    pub exact: bool,
}

impl std::fmt::Debug for FilterMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FilterMatch")
            .field("exact", &self.exact)
            .finish_non_exhaustive()
    }
}

/// Most matches of one [`SearchEvt::FilterMatches`].
pub const MAX_FILTER_MATCHES: usize = 8;

/// Which filter [`SearchCmd::FindFilter`] looks up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterLookup {
    /// People, for `from:`.
    People,
    /// Joined rooms, for `in:`.
    Rooms,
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
        /// Messages to load before and after each hit (0 = none, at most 5). A filtered search
        /// gives none: they would be asked from the server.
        context: u8,
        /// Narrows the search, which then uses the local index only. Answered with
        /// [`SearchEvt::NoIndex`] when there is none.
        #[serde(default)]
        filters: SearchFilters,
    },
    /// Looks up the people or the joined rooms a filter value names, from what this device knows
    /// (no request). Answers [`SearchEvt::FilterMatches`].
    FindFilter {
        /// The request being answered.
        request: RequestId,
        /// People or rooms.
        lookup: FilterLookup,
        /// The start of a name, of a word of it, an id or an alias. Empty: anyone.
        text: FilterText,
        /// Whose members to look in (people only).
        scope: SearchScope,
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
        /// Set when the search had filters.
        #[serde(default)]
        filtered: Option<FilteredPage>,
    },
    /// Answer to a `Search` with filters when there is no local index to run it on.
    NoIndex {
        /// The request being answered.
        request: RequestId,
        /// `true`: indexing is switched off. `false`: this build has no local index.
        available: bool,
    },
    /// Answer to `FindFilter`, best first.
    FilterMatches {
        /// The request being answered.
        request: RequestId,
        /// The matches, at most [`MAX_FILTER_MATCHES`].
        matches: Vec<FilterMatch>,
        /// There are more than the ones given.
        more: bool,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_what_is_searched() {
        let cmd = SearchCmd::FindFilter {
            request: RequestId::next(),
            lookup: FilterLookup::People,
            text: FilterText("Zelda".to_owned()),
            scope: SearchScope::AllRooms,
        };
        let filters = SearchFilters {
            from: vec![UserId::from("@zelda:x")],
            rooms: vec![RoomId::from("!zelda:x")],
            ..SearchFilters::default()
        };
        let found = FilterMatch {
            target: FilterTarget::Person(UserId::from("@zelda:x")),
            name: "Zelda".to_owned(),
            detail: Some("@zelda:x".to_owned()),
            exact: true,
        };
        let shown = format!("{cmd:?} {filters:?} {found:?}").to_lowercase();
        assert!(!shown.contains("zelda"), "{shown}");
    }
}
