//! Timeline commands (the UI to core).

use super::*;
use crate::extras::PreloadAggressiveness;

/// Commands for the timeline area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TimelineCmd {
    /// Health check: the area handler answers [`TimelineEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Stops the producer of the room's timeline list (the 3 most recent timelines stay
    /// warm in the core regardless). A focus on an event is forgotten: the room opens again on its
    /// live timeline.
    Close {
        /// Orders this among the `Focus` commands of the room: an older one is superseded, a newer
        /// one is kept. It gets no answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Warms the room's timeline in the background (the PreloadOnHover mod): builds it and
    /// loads its first page exactly like a real open, but with no list subscriber. If the room
    /// is opened soon after, the warmed timeline is promoted instead of built again. A room
    /// already open, warm or warmed does nothing, and only one preload builds at a time: a new
    /// request abandons the one still building. Fire-and-forget: no answer, failures are logged.
    Preload {
        /// The room.
        room: RoomId,
        /// How many events to load and rooms to keep, from the mod's setting.
        aggressiveness: PreloadAggressiveness,
    },
    /// Loads older events; answers [`TimelineEvt::Paginated`].
    PaginateBackwards {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// How many events to ask for.
        num_events: u16,
    },
    /// Re-opens the room's timeline around `event` (permalink, jump to event), or back
    /// to the live end when `None`. The list stream gets a `Reset`; answers
    /// [`TimelineEvt::Focused`].
    Focus {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The event to centre on.
        event: Option<EventId>,
    },
    /// Finds the first event at or after `timestamp_ms` (jump to date); answers
    /// [`TimelineEvt::EventAt`] with `None` when the server has no such event.
    FindEventAt {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The date, in milliseconds since the Unix epoch.
        timestamp_ms: u64,
    },
    /// Sends a text, emote or notice message (local echo first); answers
    /// [`TimelineEvt::Queued`].
    SendText {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The text typed by the user.
        body: String,
        /// How to interpret `body`.
        format: TextFormat,
        /// The `msgtype`.
        kind: TextKind,
        /// The custom emoji the text uses: each `:shortcode:` is sent as an image in the HTML
        /// body. Empty for a text without custom emoji.
        emoticons: Vec<Emoticon>,
        /// Whether the text mentions the whole room (the composer's `@room` pill): sent as
        /// `m.mentions.room`, so the room counts it as a mention.
        mentions_room: bool,
    },
    /// Retries a failed send (also re-enables the send queue); answers [`TimelineEvt::Done`].
    RetrySend {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The local echo (`EventKey::Local`).
        key: EventKey,
    },
    /// Cancels a queued or failed local echo; answers [`TimelineEvt::Done`].
    CancelSend {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The local echo (`EventKey::Local`).
        key: EventKey,
    },
    /// Replies to an event (in the room's live timeline); answers [`TimelineEvt::Queued`].
    Reply {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The event replied to.
        to: EventId,
        /// The text typed by the user.
        body: String,
        /// How to interpret `body`.
        format: TextFormat,
        /// The `msgtype`.
        kind: TextKind,
    },
    /// Replaces the text of one of the user's messages; answers [`TimelineEvt::Done`].
    Edit {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The message to edit.
        key: EventKey,
        /// The new text.
        body: String,
        /// How to interpret `body`.
        format: TextFormat,
    },
    /// Redacts an event, with an optional reason; answers [`TimelineEvt::Done`].
    Redact {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The event to redact.
        key: EventKey,
        /// Reason shown to the room.
        reason: Option<String>,
    },
    /// Fetches the edit history of a message; answers [`TimelineEvt::EditHistory`].
    FetchEditHistory {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The edited event.
        event: EventId,
    },
    /// Adds the user's reaction `reaction` to an event, or removes it if already there;
    /// answers [`TimelineEvt::ReactionToggled`].
    ToggleReaction {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The event reacted to.
        key: EventKey,
        /// The emoji (or other key).
        reaction: String,
    },
    /// Marks the room as read up to `event` (the latest event when `None`): a fully-read
    /// marker and a read receipt, public or private. No answer; failures go to
    /// `Event::Error` with no request.
    MarkRead {
        /// The room.
        room: RoomId,
        /// Up to which event; `None` = the latest one.
        event: Option<EventId>,
        /// Send a private receipt instead of a public one.
        private: bool,
    },
    /// Tells the room the user is typing (or stopped). Call on each keystroke: a no-op
    /// while a notice is active. No answer.
    SetTyping {
        /// The room.
        room: RoomId,
        /// Typing now.
        typing: bool,
    },
    /// Starts reporting who is typing in `room` as [`TimelineEvt::Typing`] (replaces the
    /// watch of the previously watched room). No answer.
    WatchTyping {
        /// The room.
        room: RoomId,
    },
    /// Stops the typing watch. No answer.
    StopWatchTyping,
    /// Sends one file as an `m.image`, `m.video`, `m.audio` or `m.file` message (chosen from
    /// `mime`), through the send queue (local echo first); answers [`TimelineEvt::Queued`],
    /// then [`TimelineEvt::UploadProgress`] while it uploads. Refused with an error when the
    /// name or the file is empty, the MIME type does not parse, or `in_reply_to` is not an
    /// event ID.
    ///
    /// `bytes` is the whole file and `Debug` prints it: never log this command as is.
    SendAttachment {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// File name shown to receivers (`body` / `filename`).
        name: String,
        /// MIME type, e.g. `image/png`.
        mime: String,
        /// The file's content.
        bytes: Vec<u8>,
        /// Optional caption; a blank one sends the file alone.
        caption: Option<String>,
        /// The event replied to, when the composer is in reply mode.
        in_reply_to: Option<EventId>,
        /// The thread root when the file is sent as a thread reply; `None` for the main timeline.
        thread: Option<EventId>,
    },
    /// Sends a recorded voice message: an `m.audio` with `org.matrix.msc3245.voice` and
    /// `org.matrix.msc1767.audio` (duration and waveform), through the send queue like
    /// [`TimelineCmd::SendAttachment`], with the same answers and errors. Refused with an error
    /// when `ogg` is empty.
    ///
    /// `ogg` is the whole recording and `Debug` prints it: never log this command as is.
    SendVoice {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The Ogg Opus recording.
        ogg: Vec<u8>,
        /// Duration of the recording in milliseconds.
        duration_ms: u64,
        /// Waveform values in 0..=1; at most 1000 are kept.
        waveform: Vec<f32>,
        /// The event replied to, when the composer is in reply mode.
        in_reply_to: Option<EventId>,
    },
    /// Loads older replies of a thread (the root first, once reached); answers
    /// [`TimelineEvt::Paginated`]. The thread list is `ListKey::Thread`.
    PaginateThread {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root.
        root: EventId,
        /// How many events to ask for.
        num_events: u16,
    },
    /// Sends a text, emote or notice into a thread (`m.thread` relation, with the fallback
    /// reply); answers [`TimelineEvt::Queued`]. The local echo appears in the thread list.
    SendThreadText {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root.
        root: EventId,
        /// The text typed by the user.
        body: String,
        /// How to interpret `body`.
        format: TextFormat,
        /// The `msgtype`.
        kind: TextKind,
        /// Reply to a specific event inside the thread; `None` = the fallback reply
        /// (the last event of the thread).
        in_reply_to: Option<EventId>,
        /// The custom emoji the text uses, as in [`TimelineCmd::SendText`].
        emoticons: Vec<Emoticon>,
    },
    /// Lists a room's threads from the server, newest activity first, one page per call;
    /// answers [`TimelineEvt::Threads`].
    ListThreads {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// `None` for the first page, else the `next` token of the previous page.
        from: Option<String>,
        /// Which threads are listed: all of them, or only those the user took part in.
        filter: ThreadFilter,
    },
    /// Sends a read receipt (public, or private when `private`) on `event`, scoped to the
    /// thread `root`, so that the thread's unread state clears. No answer; failures go to
    /// `Event::Error` with no request.
    MarkThreadRead {
        /// The room.
        room: RoomId,
        /// The thread root.
        root: EventId,
        /// The event of the thread the user has read up to (normally its latest reply).
        event: EventId,
        /// Send a private receipt instead of a public one.
        private: bool,
    },
    /// Lists a room's files (`m.file`, `m.image`, `m.video`, `m.audio` messages) from the
    /// server, newest first, one call per answer; answers [`TimelineEvt::Files`]. In an encrypted
    /// room one answer may read several server pages, and may still be empty.
    ListFiles {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// `None` for the first page, else the `next` token of the previous page.
        from: Option<String>,
    },
    /// Fetches the original JSON of an event of the open timeline, pretty-printed (the
    /// decrypted event in an encrypted room, not the latest edit); answers
    /// [`TimelineEvt::EventSource`].
    GetEventSource {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root when the event is a thread reply; `None` = the main timeline.
        thread: Option<EventId>,
        /// The event.
        event: EventId,
    },
    /// Sends a copy of an event's message (type and content, without its relation) to
    /// another room the user has joined; answers [`TimelineEvt::Forwarded`].
    Forward {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room the event is in.
        room: RoomId,
        /// The thread root when the event is a thread reply; `None` = the main timeline.
        thread: Option<EventId>,
        /// The event to forward.
        event: EventId,
        /// The room the copy is sent to.
        to: RoomId,
    },
    /// Reports an event to the server administrators, with a reason; answers
    /// [`TimelineEvt::Reported`].
    Report {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room the event is in.
        room: RoomId,
        /// The event reported.
        event: EventId,
        /// Why the event is reported.
        reason: String,
    },
    /// Saves the composer draft of `room` (the main timeline, or the thread `thread`), so it
    /// survives room switches and restarts. `None`, or a new message without text, clears the
    /// stored draft. No answer; failures are logged only.
    SaveDraft {
        /// The room.
        room: RoomId,
        /// The thread root; `None` = the main timeline.
        thread: Option<EventId>,
        /// The draft to store; `None` clears the stored one.
        draft: Option<Draft>,
    },
    /// Loads the composer draft of `room` (or of `thread`); answers [`TimelineEvt::Draft`],
    /// or an `Event::Error` with the request.
    LoadDraft {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root; `None` = the main timeline.
        thread: Option<EventId>,
    },
    /// Shares a pinned location in `room` or in `thread` (local echo first); answers
    /// [`TimelineEvt::Queued`]. The coordinates are in degrees: latitude in -90..=90, longitude
    /// in -180..=180. An empty or blank `description` is sent as none. An invalid location is
    /// refused with `ErrorKind::Other` and nothing is sent.
    SendLocation {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root when the location is in a thread; `None` = the main timeline.
        thread: Option<EventId>,
        /// Latitude in degrees, north positive.
        latitude: f64,
        /// Longitude in degrees, east positive.
        longitude: f64,
        /// The label of the place, when there is one.
        description: Option<String>,
    },
    /// Starts sharing the user's live location in `room` (MSC3489) for `duration_ms`; answers
    /// [`TimelineEvt::LiveLocationAnswer`]. The duration is clamped to 1 minute..8 hours. A blank
    /// `description` is sent as none.
    StartLiveLocation {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// How long the share lasts, in milliseconds.
        duration_ms: u64,
        /// The label of the share, when there is one.
        description: Option<String>,
    },
    /// Stops the user's live location share in `room`; answers
    /// [`TimelineEvt::LiveLocationAnswer`]. Stopping when nothing is shared is `Ok`.
    StopLiveLocation {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Sends a position beacon for the user's live share in `room`; answers
    /// [`TimelineEvt::LiveLocationAnswer`]. The coordinates are in degrees, the accuracy in
    /// metres; an invalid accuracy is dropped. `NotLive` when no share is running.
    SendBeacon {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// Latitude in degrees, north positive.
        latitude: f64,
        /// Longitude in degrees, east positive.
        longitude: f64,
        /// The accuracy of the position in metres, when known.
        accuracy_m: Option<f64>,
    },
    /// Creates a poll in `room` (local echo first); answers [`TimelineEvt::Queued`].
    /// Needs 2 to 20 non-empty answers, and between one selection and as many selections as
    /// answers. Answers are numbered from 0 in the order given: those ids are what votes use.
    /// An invalid poll is refused with `ErrorKind::Other` and nothing is sent.
    SendPoll {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root when the poll is in a thread; `None` = the main timeline.
        thread: Option<EventId>,
        /// The question.
        question: String,
        /// The answers, in display order.
        answers: Vec<String>,
        /// Whether the votes show while the poll is open.
        kind: PollKind,
        /// How many answers one voter may pick.
        max_selections: u64,
    },
    /// Votes for `answers` (answer ids) on a poll sent by the server; answers
    /// [`TimelineEvt::Done`]. Refused with `ErrorKind::Other` when the target is not a poll
    /// in the timeline, the poll has ended, an answer id is unknown or repeated, or there are
    /// more answers than the poll allows. A new vote replaces the user's earlier one.
    VotePoll {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root when the poll is in a thread; `None` = the main timeline.
        thread: Option<EventId>,
        /// The poll (`EventKey::Remote`).
        poll: EventKey,
        /// The chosen answer ids; an empty list withdraws the vote.
        answers: Vec<String>,
    },
    /// Closes a poll sent by the user (`EventKey::Remote`); answers [`TimelineEvt::Done`].
    /// Refused with `ErrorKind::Other` when the target is not a poll in the timeline, was
    /// not sent by the user, or has already ended.
    EndPoll {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root when the poll is in a thread; `None` = the main timeline.
        thread: Option<EventId>,
        /// The poll (`EventKey::Remote`).
        poll: EventKey,
    },
    /// Replaces the question and answers of a poll sent by the user, while nobody has voted;
    /// answers [`TimelineEvt::Done`]. Refused with `ErrorKind::Other` when the target is not a
    /// poll in the timeline, was not sent by the user, has ended, has votes, or the new poll is
    /// invalid (the rules of [`TimelineCmd::SendPoll`], which apply to the new question, answers,
    /// kind and selections). Answers are numbered from 0 in the order given.
    ///
    /// Known limit: the "no votes" check uses the votes this client has seen. A vote that is
    /// not synced yet can land on an answer that the edit renumbers (Element has the same limit).
    EditPoll {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// The thread root when the poll is in a thread; `None` = the main timeline.
        thread: Option<EventId>,
        /// The poll (`EventKey::Remote`).
        poll: EventKey,
        /// The new question.
        question: String,
        /// The new answers, in display order.
        answers: Vec<String>,
        /// Whether the votes show while the poll is open.
        kind: PollKind,
        /// How many answers one voter may pick.
        max_selections: u64,
    },
    /// Lists the polls of the room sent within the last `days` days, newest first. One call reads
    /// up to 10 server pages; answers [`TimelineEvt::PollHistory`].
    GetPollHistory {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// How many days back the history is read.
        days: u32,
        /// `None` to start from the live end of the room, else the `next` of the previous
        /// answer, passed back unchanged. Opaque: only the core reads it.
        from: Option<String>,
    },
    /// Looks up the room's `m.fully_read` read marker in the account data; answers
    /// [`TimelineEvt::FullyRead`].
    GetFullyRead {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// Lists the custom emoji packs (MSC2545) the user can use: the account's packs, then the
    /// packs of `room` when given, then the packs of the rooms listed in the account data. Answers
    /// [`TimelineEvt::ImagePacks`].
    GetImagePacks {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room whose own packs are listed too; `None` for the account's packs only.
        room: Option<RoomId>,
    },
    /// Loads the message a matrix link points to, for the quote card under the linking message.
    /// Answers [`TimelineEvt::Quote`] when the event is a text message of a room the account has
    /// joined; any other case answers [`TimelineEvt::Error`] with the request (not found, not
    /// joined, encrypted, redacted or not a text message).
    FetchQuote {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room, as an id (`!room:server`) or a published alias (`#alias:server`), as the
        /// link gives it. An alias is resolved against the joined rooms only.
        room: String,
        /// The event of the link.
        event: EventId,
        /// Whether the room showing the card is encrypted. A quote from an encrypted room is only
        /// read into an encrypted room: otherwise the answer is an error, as for a missing event.
        into_encrypted: bool,
    },
}
