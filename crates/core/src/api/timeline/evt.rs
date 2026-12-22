//! Timeline events (core to the UI), and the thread, file and draft types they carry.

use super::*;

/// Events from the timeline area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TimelineEvt {
    /// Answer to [`TimelineCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`TimelineCmd::PaginateBackwards`].
    Paginated {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The start of the room was reached.
        hit_start: bool,
    },
    /// Answer to [`TimelineCmd::Focus`]: the timeline now shows the requested focus.
    Focused {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Answer to [`TimelineCmd::FindEventAt`]: the event found, or `None` when the server
    /// has no event at or after the date.
    EventAt {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The event found.
        event: Option<EventId>,
    },
    /// Answer to [`TimelineCmd::SendText`]: the message is in the send queue.
    Queued {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Answer to [`TimelineCmd::RetrySend`], `CancelSend`, `Edit`, `Redact`, `VotePoll`,
    /// `EndPoll` and `EditPoll`: done.
    Done {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`TimelineCmd::StartLiveLocation`], `StopLiveLocation` and `SendBeacon`:
    /// `Ok` when done, or why nothing changed. Used instead of an `Event::Error` so the UI can
    /// tell `NotLive` (its timer stops) from a failure.
    LiveLocationAnswer {
        /// The request being answered.
        request: RequestId,
        /// `Ok` when the share started, stopped or the position was sent.
        result: Result<(), LiveLocationError>,
    },
    /// Answer to [`TimelineCmd::FetchEditHistory`], oldest first.
    EditHistory {
        /// The request being answered.
        request: RequestId,
        /// The edited event.
        event: EventId,
        /// Every version of the message.
        revisions: Vec<EditRevision>,
    },
    /// Answer to [`TimelineCmd::ToggleReaction`].
    ReactionToggled {
        /// The request being answered.
        request: RequestId,
        /// `true` if the reaction was added, `false` if it was removed.
        added: bool,
    },
    /// Who is typing in the watched room (the user excluded).
    Typing {
        /// The room.
        room: RoomId,
        /// Users typing now.
        users: Vec<UserId>,
    },
    /// The send queue of `room` stopped after a send error, or was re-enabled by a retry.
    SendQueue {
        /// The room whose queue changed.
        room: RoomId,
        /// `false` while sending is suspended.
        enabled: bool,
    },
    /// A message was sent while the room's timeline was focused on an older event: the
    /// core sent it to the live timeline and re-opened the list there (the list stream gets a
    /// `Reset` when a list of the room is open).
    ReturnedToLive {
        /// The room.
        room: RoomId,
    },
    /// Upload progress of a queued attachment, while its file goes to the server.
    UploadProgress {
        /// The room.
        room: RoomId,
        /// The local echo of the attachment (`EventKey::Local`).
        key: EventKey,
        /// Bytes uploaded so far.
        sent: u64,
        /// Bytes in total.
        total: u64,
    },
    /// Answer to [`TimelineCmd::ListThreads`]: one page of thread roots.
    Threads {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// Thread roots of this page, newest activity first (may be empty).
        threads: Vec<ThreadRoot>,
        /// Token for the next (older) page; `None` once the end is reached.
        next: Option<String>,
    },
    /// Answer to [`TimelineCmd::ListFiles`]: the files read, with the token to continue.
    Files {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// Files read, newest first. Empty even when `next` is `Some`: a page of the server
        /// may hold no file (encrypted rooms read at most a few pages per answer, see
        /// [`TimelineCmd::ListFiles`]).
        files: Vec<RoomFile>,
        /// Token for the next (older) page; `None` once the end is reached.
        next: Option<String>,
    },
    /// Answer to [`TimelineCmd::GetPollHistory`]: the polls read, newest first (may be empty).
    PollHistory {
        /// The request being answered.
        request: RequestId,
        /// Polls read, newest first. Polls still encrypted for the client are left out.
        polls: Vec<PollSummary>,
        /// Opaque cursor for the next (older) read: pass it back as `from`. `None` when the
        /// walk stopped: the history window or the room start was reached (see
        /// `reached_start`), or the server repeated its token (then `reached_start` is false).
        next: Option<String>,
        /// The start of the room was reached: the server has no older events.
        reached_start: bool,
    },
    /// Answer to [`TimelineCmd::GetEventSource`]: the pretty-printed original JSON, or
    /// `None` when the event is not in the open timeline or has no JSON yet (local echo).
    /// For an encrypted event, `json` is the event as the server stored it and `decrypted`
    /// the event as the client shows it.
    EventSource {
        /// The request being answered.
        request: RequestId,
        /// The event's JSON, indented: the original (encrypted) one for an encrypted event.
        json: Option<String>,
        /// The decrypted JSON, indented; `Some` only for an encrypted event.
        decrypted: Option<String>,
    },
    /// Answer to [`TimelineCmd::Forward`]: the copy is sent to `to`.
    Forwarded {
        /// The request being answered.
        request: RequestId,
        /// The room the copy was sent to.
        to: RoomId,
    },
    /// Answer to [`TimelineCmd::Report`]: the server received the report.
    Reported {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`TimelineCmd::LoadDraft`]: the stored draft, `None` when there is none.
    Draft {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root; `None` = the main timeline.
        thread: Option<EventId>,
        /// The stored draft, if any.
        draft: Option<Draft>,
    },
    /// Answer to [`TimelineCmd::GetFullyRead`]: the event of the read marker, or `None` when
    /// the account has no `m.fully_read` marker for the room.
    FullyRead {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The event the read marker is at.
        event: Option<EventId>,
    },
    /// Answer to [`TimelineCmd::GetImagePacks`]: the packs, in the order of the command's doc
    /// (may be empty). A source that cannot be read is logged and left out.
    ImagePacks {
        /// The request being answered.
        request: RequestId,
        /// The room whose own packs were asked for, as in the command.
        room: Option<RoomId>,
        /// The packs with at least one emoticon, each once.
        packs: Vec<ImagePack>,
    },
    /// Answer to [`TimelineCmd::FetchQuote`]: the quoted text message.
    Quote {
        /// The request being answered.
        request: RequestId,
        /// What the quote card shows.
        preview: QuotePreview,
    },
}

/// Which threads a threads list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThreadFilter {
    /// Every thread of the room.
    #[default]
    All,
    /// Only the threads the user took part in.
    Mine,
}

/// The root of a thread, for the room's threads list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadRoot {
    /// The root event.
    pub event: EventId,
    /// Who sent the root.
    pub sender: UserId,
    /// Plain-text preview of the root; `None` when it is not a message or not decryptable.
    pub body: Option<String>,
    /// The root was removed: the list shows it as deleted, not as unavailable.
    pub redacted: bool,
    /// `origin_server_ts` of the root, milliseconds since the Unix epoch.
    pub timestamp_ms: Option<u64>,
    /// Number of replies (bundled `m.thread` summary), when the server sent it.
    pub replies: Option<u32>,
    /// Sender of the latest reply, when the server sent it.
    pub latest_sender: Option<UserId>,
    /// Plain-text preview of the latest reply, when known.
    pub latest_body: Option<String>,
    /// ID of the latest reply, when the server sent it.
    pub latest_event: Option<EventId>,
    /// `origin_server_ts` of the latest reply, milliseconds since the Unix epoch.
    pub latest_timestamp_ms: Option<u64>,
    /// Whether the user has replies in the thread they have not read yet.
    pub unread: bool,
}

/// A file shared in a room, for the room's files list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomFile {
    /// The event carrying the file.
    pub event: EventId,
    /// Who sent it.
    pub sender: UserId,
    /// `origin_server_ts`, milliseconds since the Unix epoch.
    pub timestamp_ms: Option<u64>,
    /// The message body (usually the file name).
    pub body: String,
    /// The file and its kind: always `Image`, `File`, `Audio` or `Video`.
    pub kind: MessageKind,
}

/// One version of an edited message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditRevision {
    /// Plain-text body of this version.
    pub body: String,
    /// Sanitised HTML of this version, if any.
    pub formatted_html: Option<String>,
    /// Whether this version mentions the whole room (`m.mentions.room`): its `@room` is a pill.
    pub mentions_room: bool,
    /// When this version was sent, ms since the epoch.
    pub timestamp_ms: u64,
}

/// The unsent text of a composer, kept per room or thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    /// The text as typed.
    pub text: String,
    /// The HTML form of `text`, when the composer has one.
    pub html: Option<String>,
    /// What the text is for.
    pub kind: DraftKind,
    /// The files attached to the draft. Their data is stored with the draft, so the total
    /// is capped at 20 MiB: a draft over the cap is saved with its text and without the files
    /// (a warning is logged).
    pub attachments: Vec<DraftFile>,
}

/// A file attached to a composer draft, as the UI holds it before sending.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftFile {
    /// The file name shown to the user.
    pub name: String,
    /// The MIME type, e.g. `image/png`; `application/octet-stream` when unknown.
    pub mime: String,
    /// The file content.
    pub data: Vec<u8>,
}

/// What a composer draft is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DraftKind {
    /// A new message.
    NewMessage,
    /// A reply to the event.
    Reply(EventId),
    /// An edit of the event.
    Edit(EventId),
}
