# W3 — Timeline, sending, media (core)

Owns `crates/core/src/timeline/`, `crates/core/src/media/`, `api/timeline.rs`,
`api/media.rs`.
Reference (in `reference/element-web/`, see `docs/reference-map.md`): `apps/web/src/components/structures/TimelinePanel.tsx`,
`apps/web/src/components/views/messages/`, `apps/web/src/ContentMessages.ts`, `apps/web/src/slash-commands/SlashCommands.tsx`.

View-model `TimelineItem` = event (sender, ts, content enum, reactions, receipts,
send state, edited, thread summary, in_reply_to, encryption shield) or virtual (day
divider, read marker, timeline start). Content enum covers every type below; HTML is
passed sanitised (ammonia allow-list from element-web `HtmlUtils`), rendering is W6.

- [x] **3.1 Open/close timeline** (M1) — `Timeline` per room, `ListDiff<TimelineItem>`,
  back-pagination, focus mode on an event (jump to event / permalink); keep the 3 most
  recent timelines warm for fast room switching.
  Deviation: `Focus` is a command (ListKey has no focus param). SendText goes to the live timeline (`ReturnedToLive` event when it was focused); paginate acts on the current one; registry drops warm timelines on logout/relogin (3.1c). read_by keeps the sender's implicit receipt.
  w4-1 (UTD hook, one `UtdHookManager` per client) and w4-3 (`EventItem.shield: Option<EventShield>`, `crypto::shield_to_vm(get_shield(strict))`, `strict` = device setting EXCLUDE_INSECURE_DEVICES read when a list producer (re)starts) done.
- [x] **3.2a Send text** (M1) — plain + markdown (pulldown-cmark → `formatted_body`),
  emote, notice.
  Needs `#![recursion_limit = "256"]` in core/src/lib.rs (w3-1, done on main by W9, uncommitted there when checked): without it the crate does not compile.
- [x] **3.2b Send queue** (M1) — local echo, failed send + retry/cancel, send queue state
  per room.
  Send queue state is per room (`SendQueue{room, enabled}`); retry re-enables the room queue, error watch restarts on each client set.
- [x] **3.3 Replies, edits, redactions** (M1) — reply (incl. in thread), edit + edit
  history fetch, redact with reason.
  Replies always go to the live timeline (like SendText); edit/redact/history act on the room's current timeline. Edits keep the msgtype.
- [x] **3.4 Reactions** (M1) — toggle, aggregated counts with senders.
- [x] **3.5 Receipts, read marker, typing** (M1) — send read receipt / fully-read,
  private receipts setting, read-by avatars per event, typing notices in/out.
  Read receipt and fully-read marker go in one `/read_markers` request; `MarkRead{None}` uses the live timeline even while focused. Typing watch is for one room at a time (`WatchTyping`).
- [x] **3.6 Media download** (M1) — `MediaCmd::Fetch{source, thumbnail size}` with
  encrypted media decryption, disk cache (LRU, size-bounded), blurhash.
  D22 (amended, Em): encrypted media is cached as ciphertext, decrypted in memory and returned as `MediaEvt::FetchedBytes`; `MediaCmd::SaveTo` is the only path to disk for decrypted content (3.6c). Encrypted thumbnails return the full file; no size guard on the in-memory decrypt. A file above 500 MiB is kept until the next eviction pass.
- [x] **3.7 Media upload** (M2) — images (thumbnail + dimensions + blurhash), video
  (first frame via `ffmpeg`-free path: send without thumbnail if unavailable), audio,
  files; progress evt, cancel; size limit from `/media/config`.
  Partly done (w6-5): `SendAttachment` + `UploadProgress`. Decision (W9 agreed): sends use the
  SDK's `use_send_queue` (marked experimental in sdk-notes) for local echo and cancel through
  `CancelSend`; progress comes from `RoomSendQueueUpdate::MediaUpload` (one global watcher,
  throttled to 1% steps). Done by W11 F45 (f2d5f81, 9a93d2c, 0fb5420): image dimensions,
  blurhash and thumbnail (Exif orientation applied), size limit checked before queueing, the
  refusal shown in the composer. Video goes without a first frame (no ffmpeg), as allowed above.
  `mime` is not a core dependency: the type is only inferred through `send_attachment`.
- [x] **3.8 Threads** (M2) — thread list per room (all/mine), thread timeline, thread
  summaries on root events, thread read receipts.
  Partly done (w6-6): `ListKey::Thread` list (own timeline with `TimelineFocus::Thread`, cache of 3,
  cleared on logout), `PaginateThread`, `SendThreadText`. The list stays empty until
  `PaginateThread` runs. Not done: room thread-roots list, thread read receipts. Risk: the
  client builder does not enable `ThreadingSupport` (SDK default `Disabled`).
  Rest done in W11 F58 (thread list all/mine, thread receipts, unread dots on the list rows).
- [x] **3.9 State events rendering data** (M1) — membership/name/topic/avatar/power/
  encryption/ACL changes as content variants; grouping hints for "N joined/left".
- [x] **3.10 Polls** (M2) — start (disclosed/undisclosed), vote, end, results.
  Done in W11 F33/F37/F42 (plus edits and poll history).
- [ ] **3.11 Location** (M2) — static location send/receive (geo URI); live location
  share (beacon) start/stop/updates (M3).
  Static part done in W11 F53 (tile with map link, send from the attach menu). Gap: live location
  (beacon) and a map image; device geolocation.
- [ ] **3.12 Voice messages** (M2) — content for `org.matrix.msc3245.voice` with waveform;
  `TimelineCmd::SendVoice { bytes, duration, waveform }`: core never calls platform, the
  app wiring (W9.1) passes the recording made by W7.9.
- [x] **3.13a Slash commands: parser + message commands** (M2) — parser, help data,
  /me /shrug /tableflip /plain /html /rainbow /rainbowme /lenny /spoiler.
- [ ] **3.13b Slash commands: room & member commands** (M2) — /join /part /invite /kick
  /ban /unban /op /deop /nick /myroomnick /topic /roomname /roomavatar /ignore
  /unignore /converttodm /converttoroom /devtools-free subset.
  Gap (wave 9 audit): every listed command exists (W11 F26/F43) except the /devtools-free subset.
- [x] **3.14 Link previews** (M2) — fetch `/preview_url`, respect room/user setting,
  disabled in encrypted rooms by default. Done in W11 (link_preview tiles, F41b shared URL rules).
- [x] **3.15 Message actions** (M2) — forward, view source (json), permalink
  (matrix.to), report content, mark as spoiler content, copy text. Done in W11 (message menu,
  message dialogs; spoiler through `/spoiler`).
- [x] **3.16 Drafts** (M2) — per-room (and per-thread) composer draft persistence.
  Done in W11 F25/F43 (debounced save, thread drafts, attachments, drain at quit).
- [x] **3.17 Mentions & pills data** (M2) — parse user/room/@room mentions into
  `m.mentions`, intentional mentions on send. Done (`timeline/compose.rs`).
- [x] **3.18 Jump to date & unread** (M3) — `/timestamp_to_event`, jump to first unread.
  Done in W11 F34/F38/F42 (also from thread day separators).
- [x] **3.19 Stickers & custom emoji (read-only)** (M3) — render received stickers and
  MSC2545 image packs; sending stickers out of scope (widget).
  Done: stickers (media tiles); custom emoji inline and in reactions (W11 F56). Gap: the image
  pack events themselves are not read (no picker or sending). Sending, picker and reactions: W11 F61.
- [x] **3.20 Internal event taps** (M2) — fill `ctx.taps()` (W0.3): every decrypted
  `m.room.message` (with edits applied) and `m.room.redaction` seen by sync, via
  `Client::add_event_handler`, for W10.8/10.10a. Done: tests with mock sync.
  Done by W11 F46 (`timeline/taps.rs`): `Tap::Message` also carries `formatted_body` and
  `replaces` (edit → original id). Gap: an event decrypted after its sync (late keys) is never
  tapped; UTDs are not tapped.
