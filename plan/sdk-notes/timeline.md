# Timeline — matrix-sdk 0.19.1 / matrix-sdk-ui 0.19.1 — used by W3

**Contents** (line ranges in this file):
- 10-17 intro  ·  18-50 Special care
- 52-88 Timeline lifecycle (3.1)  ·  90-136 Items (3.1, 3.3, 3.5, 3.9, 3.15)
- 138-172 Sending (3.2a, 3.3, 3.4, 3.11, 3.17)  ·  174-191 Send queue (3.2b)
- 193-242 Typing, receipts, drafts, events, threads (3.5, 3.8, 3.16, 3.20)  ·  244-255 Pitfalls
- 257-278 Test support

Source paths are relative to `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.
Prefixes: `ui/` = `matrix-sdk-ui-0.19.1/src/`, `sdk/` = `matrix-sdk-0.19.1/src/`,
`common/` = `matrix-sdk-common-0.19.1/src/`, `test/` = `matrix-sdk-test-0.19.1/src/`.
Signatures are collapsed to one line (bounds kept). Check the source at the location when in doubt.
Paths: `matrix_sdk::...`, `matrix_sdk::ruma::...` (ruma re-export), `matrix_sdk_ui::timeline::...`.
`Result<T>` in matrix-sdk is `matrix_sdk::Result<T>`. Timeline methods returning `Result<_, Error>`
use `matrix_sdk_ui::timeline::Error` (`ui/timeline/error.rs:26`).

## Special care

### subscribe and the diff stream

```rust
// ui/timeline/mod.rs:332
pub async fn subscribe(&self) -> (Vector<Arc<TimelineItem>>, impl Stream<Item = Vec<VectorDiff<Arc<TimelineItem>>>> + use<>)
// eyeball-im-0.9.1/src/vector.rs:349
pub enum VectorDiff<T> { Append { values: Vector<T> }, Clear, PushFront { value: T }, PushBack { value: T }, PopFront, PopBack, Insert { index: usize, value: T }, Set { index: usize, value: T }, Remove { index: usize }, Truncate { length: usize }, Reset { values: Vector<T> } }
```
`Vector` is `imbl::Vector` (`ui/timeline/mod.rs:27`). Our contract is `ListDiff<T>` (`crates/core/src/api/list.rs:19`).
- Start from the snapshot returned by `subscribe` (convert each `Arc<TimelineItem>` to our view-model), then apply each
  batch in order, flattening the `Vec`. Do not mix with a separate `items()` call (it is a second snapshot).
- Mapping is 1:1 by variant name: `Append{values}`→`Append(Vec)`, `Reset{values}`→`Reset(Vec)` (collect the `Vector`),
  `PushFront/PushBack{value}`→`PushFront/PushBack(T)`, `Insert/Set{index,value}`→same fields, `Remove{index}`,
  `Truncate{length}`, `Clear`, `PopFront`, `PopBack` unchanged. Item type: `Arc<TimelineItem>` → our `TimelineItem`.
- Per-item variant: `subscribe_filter_map` (below) maps items inside the SDK and streams one `VectorDiff<U>` per update (not a `Vec`).

### TimelineItemKind, TimelineItemContent, MsgLikeKind (variant names)

```rust
pub enum TimelineItemKind { Event(EventTimelineItem), Virtual(VirtualTimelineItem) }   // ui/timeline/item.rs:32
pub enum VirtualTimelineItem { DateDivider(MilliSecondsSinceUnixEpoch), ReadMarker, TimelineStart }   // ui/timeline/virtual_item.rs:19
pub enum TimelineItemContent {                                                        // ui/timeline/event_item/content/mod.rs:97
    MsgLike(MsgLikeContent), MembershipChange(RoomMembershipChange), ProfileChange(MemberProfileChange),
    OtherState(OtherState), FailedToParseMessageLike { event_type, error }, FailedToParseState { event_type, state_key, error },
    CallInvite, RtcNotification { call_intent, declined_by, active_call_info } }
pub enum MsgLikeKind { Message(Message), Sticker(Sticker), Poll(PollState), Redacted, UnableToDecrypt(EncryptedMessage), Other(OtherMessageLike), LiveLocation(LiveLocationState) }   // msg_like.rs:27
```
- `TimelineItemContent::MsgLike(MsgLikeContent)`: `MsgLikeContent` (`msg_like.rs:68`) has pub fields
  `kind: MsgLikeKind`, `reactions: ReactionsByKeyBySender`, `in_reply_to: Option<InReplyToDetails>`,
  `thread_root: Option<OwnedEventId>`, `thread_summary: Option<ThreadSummary>`.
- Our content enum must cover all variants above: match them without `_` so a new variant breaks the build.

## Timeline lifecycle (3.1)

```rust
pub fn new(room: &Room) -> Self                                                       // ui/timeline/builder.rs:58 (impl TimelineBuilder)
pub fn with_focus(mut self, focus: TimelineFocus) -> Self                             // ui/timeline/builder.rs:74
pub async fn build(self) -> Result<Timeline, Error>                                   // ui/timeline/builder.rs:163
pub async fn paginate_backwards(&self, mut num_events: u16) -> Result<bool, Error>    // ui/timeline/pagination.rs:30
pub async fn items(&self) -> Vector<Arc<TimelineItem>>                                // ui/timeline/mod.rs:1022
pub async fn subscribe_filter_map<U: Clone>(&self, f: impl Fn(Arc<TimelineItem>) -> Option<U>) -> (Vector<U>, impl Stream<Item = VectorDiff<U>>)   // ui/timeline/mod.rs:1026
pub fn room(&self) -> &Room                                                           // ui/timeline/mod.rs:228
pub async fn clear(&self)                                                             // ui/timeline/mod.rs:233
pub fn is_threaded(&self) -> bool                                                     // ui/timeline/mod.rs:1013
pub async fn latest_event_id(&self) -> Option<OwnedEventId>                           // ui/timeline/mod.rs:322
pub async fn item_by_event_id(&self, event_id: &EventId) -> Option<EventTimelineItem> // ui/timeline/mod.rs:283
pub struct TimelineBuilder { /* private */ }                                          // ui/timeline/builder.rs:44
pub struct Timeline { /* private */ }                                                 // ui/timeline/mod.rs:115
pub enum TimelineFocus {                                                              // ui/timeline/mod.rs:126
    Live { hide_threaded_events: bool },
    Event { target: OwnedEventId, num_context_events: u16, thread_mode: TimelineEventFocusThreadMode },
    Thread { root_event_id: OwnedEventId },
    PinnedEvents }
pub enum TimelineEventFocusThreadMode { ForceThread, Automatic { .. } }              // ui/timeline/mod.rs:156 (check source for fields)
```
- `RoomExt::timeline(&self) -> Result<Timeline, timeline::Error>` and `RoomExt::timeline_builder(&self) -> TimelineBuilder`
  (`ui/timeline/traits.rs:43-80`). Import `matrix_sdk_ui::timeline::RoomExt` (re-exported at `ui/timeline/mod.rs:105`).
- Gotcha: `items()` is a one-shot snapshot; use `subscribe` (or `subscribe_filter_map`) to follow changes.
- Gotcha: `paginate_backwards` returns `true` when the start of the timeline was reached (doc, pagination.rs:26-28).
- `Timeline::focus`: NOT FOUND as public API. Only `pub(super) fn focus(&self) -> &TimelineFocusKind`
  (`ui/timeline/controller/mod.rs:1945`, internal). Focus is fixed at build time: to change focus, build a new `Timeline`.
- Keeping 3 timelines warm (3.1) has no SDK API: it is W3 cache logic.
- `TimelineBuilder::event_filter<F: Fn(&AnySyncTimelineEvent, &RoomVersionRules) -> bool>(self, filter) -> Self`
  (`ui/timeline/builder.rs:136`). Without it the SDK uses `timeline::default_event_filter` (`ui/timeline/controller/mod.rs:281`),
  which drops reactions, edits and redactions of existing messages (they update another item, they get no item of their own),
  and also messages with an unsupported msgtype and other event types the timeline does not render.
- Our `event_filter` replaces that default filter: `|_, _| true` keeps every event (Labs "show hidden events", registry.rs `build_focused`).
- Still no item for event types without a representation, whatever the filter returns; `m.room.encrypted` cannot be filtered out.
- Chain `default_event_filter` inside a custom filter if read receipts must stay attached to rendered items.

## Items (3.1, 3.3, 3.5, 3.9, 3.15)

```rust
pub fn kind(&self) -> &TimelineItemKind                  // TimelineItem, ui/timeline/item.rs:62
pub fn as_event(&self) -> Option<&EventTimelineItem>     // item.rs:68
pub fn as_virtual(&self) -> Option<&VirtualTimelineItem> // item.rs:74
pub fn unique_id(&self) -> &TimelineUniqueId             // item.rs:86
pub fn is_date_divider(&self) -> bool                    // item.rs:110
pub struct TimelineItem { /* private */ }                // ui/timeline/item.rs:42
pub struct EventTimelineItem { /* private */ }           // ui/timeline/event_item/mod.rs:68
pub fn sender(&self) -> &UserId                          // event_item/mod.rs:287 (EventTimelineItem)
pub fn sender_profile(&self) -> &TimelineDetails<Profile>  // event_item/mod.rs:292
pub fn timestamp(&self) -> MilliSecondsSinceUnixEpoch    // event_item/mod.rs:342 (local-echo time until remote echo)
pub fn content(&self) -> &TimelineItemContent            // event_item/mod.rs:313
pub fn read_receipts(&self) -> &IndexMap<OwnedUserId, Receipt>   // event_item/mod.rs:328 (ignores threads)
pub fn send_state(&self) -> Option<&EventSendState>      // event_item/mod.rs:224
pub fn is_own(&self) -> bool                             // event_item/mod.rs:347
pub fn event_id(&self) -> Option<&EventId>               // event_item/mod.rs:279
pub fn encryption_info(&self) -> Option<&EncryptionInfo> // event_item/mod.rs:399
pub fn latest_edit_json(&self) -> Option<&Raw<AnySyncTimelineEvent>>   // event_item/mod.rs:489
pub fn is_editable(&self) -> bool                        // event_item/mod.rs:355
pub fn can_be_replied_to(&self) -> bool                  // event_item/mod.rs:461
pub fn local_echo_send_handle(&self) -> Option<SendHandle>   // event_item/mod.rs:642 (pub; local echoes only)
pub fn reactions(&self) -> Option<&ReactionsByKeyBySender>   // TimelineItemContent, event_item/content/mod.rs:495
pub fn in_reply_to(&self) -> Option<InReplyToDetails>    // TimelineItemContent, content/mod.rs:475
pub fn thread_root(&self) -> Option<OwnedEventId>        // TimelineItemContent, content/mod.rs:470
pub fn is_redacted(&self) -> bool                        // TimelineItemContent, content/mod.rs:341
pub fn msgtype(&self) -> &MessageType                    // Message, event_item/content/message.rs:76
pub fn body(&self) -> &str                               // Message, message.rs:83
pub fn is_edited(&self) -> bool                          // Message, message.rs:89
pub fn mentions(&self) -> Option<&Mentions>              // Message, message.rs:94
pub fn is_threaded(&self) -> bool                        // MsgLikeContent, msg_like.rs:114
pub struct Message { /* private */ }                     // message.rs:40
pub struct ThreadSummary { pub latest_event: TimelineDetails<Box<EmbeddedEvent>>, pub num_replies: u32 }   // ui msg_like.rs:51
pub enum EventSendState { NotSentYet { progress: Option<MediaUploadProgress> }, SendingFailed { error: Arc<Error>, is_recoverable: bool }, Sent { event_id: OwnedEventId } }   // ui/timeline/event_item/local.rs:69
pub enum TimelineEventItemId { TransactionId(OwnedTransactionId), EventId(OwnedEventId) }   // event_item/mod.rs:115
pub enum TimelineDetails<T> { Unavailable, Pending, Ready(T), Error(Arc<Error>) }   // event_item/mod.rs:777
pub struct ReactionInfo { pub timestamp: MilliSecondsSinceUnixEpoch, pub send_state: Option<EventSendState> }   // event_item/mod.rs:830
pub struct ReactionsByKeyBySender(IndexMap<String, IndexMap<OwnedUserId, ReactionInfo>>);   // event_item/mod.rs:842 (Deref to the IndexMap)
```
- 3.1 / 3.9: `sender_profile()` returns a `TimelineDetails<Profile>` (may be `Pending`/`Error`); `fetch_members()` (below) loads them.
- 3.3: `can_be_replied_to()` and `is_editable()` gate the reply/edit buttons. Edit history: `Timeline::edit_revisions`.
- 3.4: reactions are NOT on `EventTimelineItem`: use `item.content().reactions()` (returns `None` for non-message content).
- 3.5: read-by avatars: `read_receipts()`. 3.15 view source: `latest_edit_json()` / `content()`; the raw event for the item itself is in the sdk layer, check source.
- F15 view source / forward: `Timeline::item_by_event_id(&EventId)` (ui timeline/mod.rs:283, owned clone) then `EventTimelineItem::original_json()` (event_item/mod.rs:475-482, `None` for local echoes; decrypted for E2EE, and `m.room.encrypted` when the event cannot be decrypted, which Forward refuses with `Crypto`). `EventTimelineItem::latest_edit_json()` gives the latest edit, whose `m.new_content` Forward sends. Forward: `matrix_sdk::Room::send_raw(type, serde_json::Value)` (room/mod.rs:2631, returns a future of the send response). Report: `Room::report_content` (room/mod.rs:3905), needs `RoomState::Joined`, returns `WrongRoomState` otherwise.
- 3.8: `thread_root()` and `thread_summary` (name clash: `common/deserialized_responses.rs:420` has another `ThreadSummary`, with different fields. Use the `ui` one from `MsgLikeContent`).
- Local echo: `event_id()` is `None` until the server echo (doc, event_item/mod.rs:271-278). Edit/redact/react take a `TimelineEventItemId` (`TransactionId` for local echoes, `EventId` for remote ones).

## Sending (3.2a, 3.3, 3.4, 3.11, 3.17)

```rust
pub async fn send(&self, content: AnyMessageLikeEventContent) -> Result<SendHandle, Error>    // ui/timeline/mod.rs:363
pub async fn send_with_extra_content(&self, content: AnyMessageLikeEventContent, extra_content: Option<serde_json::Map<String, serde_json::Value>>) -> Result<SendHandle, Error>   // mod.rs:373
pub async fn send_reply(&self, content: RoomMessageEventContentWithoutRelation, in_reply_to: OwnedEventId) -> Result<SendHandle, Error>   // mod.rs:451
pub async fn send_location(&self, body: String, geo_uri: String, description: Option<String>, zoom_level: Option<ZoomLevel>, asset_type: Option<AssetType>, in_reply_to: Option<OwnedEventId>) -> Result<SendHandle, Error>   // mod.rs:468
pub async fn edit(&self, item_id: &TimelineEventItemId, new_content: EditedContent) -> Result<(), Error>   // mod.rs:556
pub async fn redact(&self, item_id: &TimelineEventItemId, reason: Option<&str>) -> Result<(), Error>      // mod.rs:724
pub async fn toggle_reaction(&self, item_id: &TimelineEventItemId, reaction_key: &str) -> Result<bool, Error>   // mod.rs:643 (true = added)
pub async fn toggle_reaction_with_extra_content(&self, item_id: &TimelineEventItemId, reaction_key: &str, extra_content: Option<serde_json::Map<String, serde_json::Value>>) -> Result<bool, Error>   // mod.rs:658
pub async fn edit_revisions(&self, event_id: &EventId) -> Result<Vec<EditRevision>, Error>   // mod.rs:299
pub async fn make_replied_to(&self, event: TimelineEvent) -> Result<Option<EmbeddedEvent>, Error>   // mod.rs:1004
pub enum EditedContent { RoomMessage(RoomMessageEventContentWithoutRelation), MediaCaption { caption: Option<String>, formatted_caption: Option<FormattedBody>, mentions: Option<Mentions> }, PollStart { fallback_text: String, new_content: UnstablePollStartContentBlock } }   // sdk/room/edit.rs:39 (pub mod edit)
```
- 3.2a: `send` takes a whole `AnyMessageLikeEventContent`; build text/emote/notice content on our side (markdown → `formatted_body`).
  `send` makes a local echo; on failure `send_state` becomes `SendingFailed` (mod.rs:349-350).
- 3.3: `send_reply` takes `RoomMessageEventContentWithoutRelation`; the reply relation comes from `in_reply_to` (doc, mod.rs:445-449). In a threaded timeline the SDK marks the reply as in-thread (mod.rs:439-443).
- Gotcha: `edit` only works for `is_editable()` items; `redact` reason is `Option<&str>`.
- 3.4: `toggle_reaction` adds or redacts based on the current state and ensures one reaction request at a time (doc, mod.rs:632-642). It returns `true` when the reaction was added.
- 3.10 polls: NOT FOUND `send_poll_response` / `end_poll`. Send through `send` with `AnyMessageLikeEventContent::UnstablePollResponse(..)`
  and `UnstablePollEnd(..)` (variants used at `ui/timeline/event_handler.rs:446-451`); starting a poll uses `UnstablePollStart`
  (`event_handler.rs:439`). Read results from `MsgLikeKind::Poll(PollState)`.
  - Known SDK behaviour (not fixed in core): the SDK applies an `m.poll.end` from any sender, not only
    from the poll's sender. The core checks the sender before it sends an end (`EndPoll`), but a
    foreign end event received from the server still closes the poll in the timeline.
  - Late votes (after the end) are ignored and each user's latest vote replaces the earlier one:
    this is done by `compile_unstable_poll_results` (ruma-events 0.35.2 `poll.rs`), not by core.
- 3.11: `send_location` covers static location. Live location (beacon) is `MsgLikeKind::LiveLocation(LiveLocationState)`; check source for the sending path.
- 3.17: `Message::mentions()` reads incoming `m.mentions`; for outgoing mentions set them in the content you pass to `send`.
- Media sending (`send_attachment`, `send_gallery`): see `plan/sdk-notes/media.md`.

```rust
pub fn send_attachment(&self, source: impl Into<AttachmentSource>, mime_type: Mime, config: AttachmentConfig) -> SendAttachment<'_>   // mod.rs:691 (builder, IntoFuture: ui/timeline/futures.rs:58)
```

## Send queue (3.2b)

```rust
pub fn send_queue(&self) -> RoomSendQueue                                  // sdk/send_queue/mod.rs:452 (Room)
pub fn send_queue(&self) -> SendQueue                                      // sdk/send_queue/mod.rs:389 (Client)
pub async fn set_enabled(&self, enabled: bool)                             // send_queue/mod.rs:286 (SendQueue, whole client)
pub fn subscribe_errors(&self) -> broadcast::Receiver<SendQueueRoomError>  // send_queue/mod.rs:347 (SendQueue)
pub async fn subscribe(&self) -> Result<(Vec<LocalEcho>, broadcast::Receiver<RoomSendQueueUpdate>), RoomSendQueueError>   // send_queue/mod.rs:647 (RoomSendQueue)
pub struct SendQueueRoomError { pub room_id: OwnedRoomId, pub error: Arc<crate::Error> }   // send_queue/mod.rs:371
pub struct SendHandle { /* private, Clone + Debug */ }                    // send_queue/mod.rs:2798
pub async fn abort(&self) -> Result<bool, RoomSendQueueStorageError>      // SendHandle, send_queue/mod.rs:2838
pub async fn abort_with_reason(&self, reason: Option<String>) -> Result<bool, RoomSendQueueStorageError>   // mod.rs:2853
pub async fn unwedge(&self) -> Result<(), RoomSendQueueError>             // SendHandle, mod.rs:2986 (retry a failed local echo)
```
- Gotcha: after the default retries fail, the whole client queue is disabled and must be re-enabled by the caller (`Room::send` doc, `send_queue/mod.rs:580-584`): call `client.send_queue().set_enabled(true)`.
- `abort` returns `false` if the event was already sent. `abort_with_reason` redacts with the reason if the send had started and then succeeds.
- Retry/cancel in the UI: `EventTimelineItem::local_echo_send_handle()` → `unwedge()` / `abort()`.
- `RoomSendQueue::send` (`send_queue/mod.rs:585`) exists but is not needed when sending through `Timeline::send`.

## Typing, receipts, drafts, events, threads (3.5, 3.8, 3.16, 3.20)

```rust
pub async fn send_single_receipt(&self, receipt_type: ReceiptType, event_id: OwnedEventId) -> Result<bool>   // ui/timeline/mod.rs:849 (matrix_sdk::Result)
pub async fn mark_as_read(&self, receipt_type: ReceiptType) -> Result<bool>                                  // ui/timeline/mod.rs:984
pub async fn send_multiple_receipts(&self, mut receipts: Receipts) -> Result<()>                              // ui/timeline/mod.rs:903
pub async fn latest_user_read_receipt(&self, user_id: &UserId) -> Option<(OwnedEventId, Receipt)>            // ui/timeline/mod.rs:808
pub async fn fetch_details_for_event(&self, event_id: &EventId) -> Result<(), Error>                          // ui/timeline/mod.rs:778
pub async fn fetch_members(&self)                                                                             // ui/timeline/mod.rs:790
pub async fn typing_notice(&self, typing: bool) -> Result<()>                                                 // sdk/room/mod.rs:2104 (Room)
pub fn subscribe_to_typing_notifications(&self) -> (EventHandlerDropGuard, broadcast::Receiver<Vec<OwnedUserId>>)   // sdk/room/mod.rs:661 (Room)
pub async fn save_composer_draft(&self, draft: ComposerDraft, thread_root: Option<&EventId>) -> Result<()>   // sdk/room/mod.rs:4083
pub async fn load_composer_draft(&self, thread_root: Option<&EventId>) -> Result<Option<ComposerDraft>>     // sdk/room/mod.rs:4100
pub async fn clear_composer_draft(&self, thread_root: Option<&EventId>) -> Result<()>                       // sdk/room/mod.rs:4114
pub async fn load_or_fetch_event(&self, event_id: &EventId, request_config: Option<RequestConfig>) -> Result<TimelineEvent>   // sdk/room/mod.rs:826
pub async fn event_with_context(&self, event_id: &EventId, lazy_load_members: bool, context_size: UInt, request_config: Option<RequestConfig>) -> Result<EventWithContextResponse>   // sdk/room/mod.rs:989
pub async fn list_threads(&self, opts: ListThreadsOptions) -> Result<ThreadRoots>                              // sdk/room/mod.rs:4413
pub fn add_event_handler<Ev, Ctx, H>(&self, handler: H) -> EventHandlerHandle                                 // sdk/client/mod.rs:1073 (Client)
pub fn add_room_event_handler<Ev, Ctx, H>(&self, room_id: &RoomId, handler: H) -> EventHandlerHandle          // sdk/client/mod.rs:1091 (Client)
pub fn remove_event_handler(&self, handle: EventHandlerHandle)                                                // sdk/client/mod.rs:1316
pub struct EventHandlerHandle { /* Clone + Debug */ }                                                         // sdk/event_handler/mod.rs:166
```
- 3.5 typing: `typing_notice(true)` lasts 4 s; call it on each keystroke, it is a no-op while active (doc, room/mod.rs:2070-2076).
  Incoming typing: `subscribe_to_typing_notifications` (own user already filtered out). The first tuple item is a drop guard: keep it alive while subscribed.
- 3.5 receipts: `mark_as_read(ReceiptType::FullyRead)` sends an unthreaded receipt (doc, mod.rs:967-978).
  Private receipts: pick the `ReceiptType` yourself (`ruma` re-export).
- 3.16 drafts: `thread_root = None` is the main-timeline draft. Drafts are stored in the state store.
- 3.8 threads: `list_threads` returns `ThreadRoots` with a `prev_batch_token` for pagination (doc, room/mod.rs:4406-4412).
  Thread timeline: `TimelineFocus::Thread { root_event_id }`. Thread read receipts: check source (`send_single_receipt` `ReceiptThread` logic, mod.rs:837-847).
- 3.9: `fetch_details_for_event` fills `Unavailable`/`Pending` details (reply target, reactions); `fetch_members` fills sender profiles.
- 3.20 internal taps: `Client::add_event_handler` sees raw sync events. Edits and redactions arrive as separate events; the timeline applies them
  only to items. Taps must apply edits themselves to satisfy "edits applied". Keep the `EventHandlerHandle` to remove the handler.
- 3.18 jump to date: `/timestamp_to_event` is NOT checked here. Jump to an event: `TimelineFocus::Event` at build time, or `event_with_context`.
- 3.14 link previews: NOT FOUND `Room::get_url_preview`. The only `preview_url` references in the SDK are test mocks
  (`test/test_utils/mocks/mod.rs:1569-1580`), so the endpoint is not wrapped. Use a raw authenticated request
  (check the request helper in `sdk/client/mod.rs` before writing it).

### Taps (3.20)

- Handler dispatch order: the base crate decrypts while it processes the sync response (`matrix-sdk-base-0.19.1/src/response_processors/timeline.rs:62-104`, `response_processors/e2ee/decrypt.rs:32-61`: decrypted events become `to_decrypted`, undecryptable ones `to_utd`). Only then does the SDK call the handlers (`matrix-sdk-0.19.1/src/sync.rs:178` `call_sync_response_handlers`, `event_handler/mod.rs` `handle_sync_timeline_events` ~435-500).
  So a `OriginalSyncRoomMessageEvent` handler sees the clear event, and a UTD event is not tapped (it is delivered as `m.room.encrypted`, not as a message).
- Late decryption (F46b): a key that arrives after the sync that carried the event is tapped too, once it decrypts. `Client::event_cache().subscribe()` (`matrix-sdk-0.19.1/src/event_cache/mod.rs:303`, idempotent) starts the redecryptor (`event_cache/redecryptor.rs:15-57`), room-wide. `EventCache::subscribe_to_decryption_reports()` (`redecryptor.rs:933`) yields `Result<RedecryptorReport, BroadcastStreamRecvError>`; `RedecryptorReport::ResolvedUtds { room_id, events }` (`redecryptor.rs:293`) is sent after the cache holds the decrypted events. `timeline/taps.rs::late_taps` reads each id back with `Room::event_cache()` (`room/mod.rs:3969`) → `RoomEventCache::find_event` (`event_cache/caches/room/mod.rs:169`) → `TimelineEvent`; a `TimelineEventKind::Decrypted` whose raw deserializes to a message or a redaction goes through the same mappers as the sync handlers (`decrypted_tap`). No pending map of our own.
  - Accepted gap: `Lagging` and receiver errors carry no event ids, so the events of the missed reports are not tapped.
  - Lifecycle: the report task is spawned by `taps::attach` and kept in `Attachment` (with the handler guards, in `CoreCtx::tap_guards`); dropping the attachment aborts it, like the handlers.
  - Side effect: the event cache is now subscribed for every logged-in client (the search crawler and `rooms/actions.rs` already subscribed it, idempotently).
- Edits: `RoomMessageEventContent.relates_to` is `Relation::Replacement(Replacement { event_id, new_content })` (`ruma-events-0.35.2/src/room/message/relation.rs:11-16`, `src/relation.rs:89`). The tap takes body and HTML from `new_content`, `replaces` from `Replacement.event_id`.
- Body: `MessageType::body()` (`ruma-events-0.35.2/src/room/message.rs:545`) for every msgtype. HTML: `formatted` on text/notice/emote, `formatted_caption()` on audio/file/image/video (`message/*.rs`), only when `format` is `MessageFormat::Html` (`message.rs:741-760`).
- Redactions: the redacted id is `redacts` (room versions before 11) or `content.redacts` (v11+). `OriginalSyncRoomRedactionEvent::redacts(&RedactionRules)` (`ruma-events-0.35.2/src/room/redaction.rs:421-434`) panics when both are `None`, so the tap reads the two fields itself (`redaction.rs:499-522` for the fallback logic). Rules: `Room::clone_info().room_version_rules_or_default()` (`matrix-sdk-base-0.19.1/src/room/room_info.rs:1039`), `RoomVersionRules.redaction.content_field_redacts` (`ruma-common-0.20.2/src/room_version_rules.rs:47, 499-504`).
- Lifecycle: `Client::add_event_handler` returns an `EventHandlerHandle` (`matrix-sdk-0.19.1/src/client/mod.rs:1073`). `Client::event_handler_drop_guard(handle)` (`client/mod.rs:1324`) wraps it in an `EventHandlerDropGuard` (`matrix-sdk-0.19.1/src/event_handler/mod.rs:552-567`, `pub`, `Debug`), whose drop calls `remove_event_handler` (`client/mod.rs:1316`). `timeline/taps.rs::attach` returns an `Attachment` (the two guards and the late-decryption task); `CoreCtx::set_client` keeps it in `Inner::tap_guards`, so the handlers move with the client synchronously: the old attachment drops before the new client is published, and `set_client(None)` detaches at once. `abort_all_tasks` (core stop) clears it too, since the handlers and the task hold `CoreCtx` clones.
- Tests: `matrix_sdk_test::JoinedRoomBuilder` is not reachable from `core` (no dev-dep). Timeline events are injected with a raw `/_matrix/client/v3/sync` wiremock (as in `search/local.rs` `sync_room`), using the scoped mock `mount_as_scoped`.

## Pitfalls

- `subscribe` batches: each stream item is a `Vec`; apply in order. Never apply a batch out of order or drop one.
- `Arc<TimelineItem>` and `imbl::Vector` must not leak into `core::api` (`ui` depends on `core::api` only). Convert in core.
- `TimelineFocus` is fixed at build time: a focus change means a new `Timeline` (`Timeline::focus` does not exist publicly).
- `EventTimelineItem` has no `reactions()`. Use `content().reactions()`. `ReactionsByKeyBySender` is a newtype: iterate via `Deref`.
- Two `ThreadSummary` types exist (`ui` vs `common`). Import the one from `matrix_sdk_ui::timeline`.
- Poll response/end have no dedicated method. Using `send` with the poll content is type-valid; check that the SDK accepts it at runtime.
- Failed sends disable the whole client send queue. Without `set_enabled(true)`, every room stops sending.
- The SDK already sanitises `formatted_body` on `Message` (`HtmlSanitizerMode::Compat`, `ui/lib.rs:35`). Our ammonia allow-list still applies (W3 spec).
- A local echo is identified by `TransactionId`, then by `EventId` after the remote echo. Do not assume `unique_id()` survives that change: check source before keying view state on it.
- `send_attachment` returns a builder: nothing is sent until you `.await` it (`IntoFuture`).

## Test support

Enabled by the `testing` feature of `matrix-sdk`, already on in `crates/core` dev-dependencies (`crates/core/Cargo.toml:47`).
Module gate: `sdk/lib.rs:108` (`test_utils`), `sdk/test_utils/mod.rs:14-15` (`mocks`, non-wasm).

```rust
pub async fn new() -> Self                                                  // sdk/test_utils/mocks/mod.rs:187 (MatrixMockServer)
pub fn client_builder(&self) -> MockClientBuilder                           // mocks/mod.rs:213
pub fn mock_sync(&self) -> MockEndpoint<'_, SyncEndpoint>                   // mocks/mod.rs:366  GET /_matrix/client/v3/sync
pub fn mock_room_send(&self) -> MockEndpoint<'_, RoomSendEndpoint>          // mocks/mod.rs:448  PUT .../rooms/.*/send/.*
pub fn mock_room_messages(&self) -> MockEndpoint<'_, RoomMessagesEndpoint>  // mocks/mod.rs:621  GET .../rooms/.*/messages
pub fn ok(self, returned_event_id: impl Into<OwnedEventId>) -> MatrixMock<'a>   // RoomSendEndpoint, mocks/mod.rs:2413
pub fn ok<F: FnOnce(&mut SyncResponseBuilder)>(self, func: F) -> MatrixMock<'a> // SyncEndpoint, mocks/mod.rs:2897
pub async fn ok_and_run<F: FnOnce(&mut SyncResponseBuilder)>(self, client: &Client, func: F)   // SyncEndpoint, mocks/mod.rs:2937
pub fn ok(self, response: RoomMessagesResponseTemplate) -> MatrixMock<'a>   // RoomMessagesEndpoint, mocks/mod.rs:3235
pub struct SyncResponseBuilder { /* private */ }                            // test/sync_builder/mod.rs:38 (matrix-sdk-test)
pub struct JoinedRoomBuilder { /* private */ }                              // test/sync_builder/joined_room.rs:16
```
- `mock_sync` + `ok_and_run(&client, |b| ...)` drives a real `client.sync_once` (check source at `mocks/mod.rs:2937-2945`).
- `mock_room_messages` mocks back-pagination; its `ok` takes a `RoomMessagesResponseTemplate` (constructor: check source).
- `mock_room_send` returns the given event id for sends. Use it with `Timeline::send` to test local echo → remote echo.
- Use `expect_default_access_token()` / `expect_access_token(..)` on an endpoint when the test asserts auth (`mocks/mod.rs:1960-1966`).
