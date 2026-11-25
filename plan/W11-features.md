# W11 — Feature lane

Vertical slices: each feature goes through `core::api`, the core handler, the UI screen
and gallery fixtures in one branch (`ws/w11-features`, worktree `../lattice-w11`), so a
screen never waits on a contract request. One feature at a time; commit `F<n>: <title>`,
tick it here, report to W9. Ownership: `plan/ownership.txt` (w11). Rules: `docs/rules/core.md`,
`docs/rules/ui.md`; role: `docs/roles/orchestrator.md` ("Feature lane").
While W11 runs, W1, W2, W3, W5 and W6 stay paused (they share its files); W4, W7, W8 and
W10 may run when they don't touch the same files.

Each feature replaces the listed contract requests: mark them `done (<commit>)` there.

- [x] **F1 Space hierarchy, finished** — w6-10: pagination state on `SpaceChildren`
  (end reached, failed page tied to its space), the UI hides "Load more" at the end and
  shows an error state; then 6.9 rest: add/remove a child room, create-space dialog.
  Add/Remove are shown to everyone (no power-level check yet: a refusal shows on the row); the
  picker cannot exclude children on pages not loaded yet.
  W9: gate Add/Remove on the power level (m.space.child) in F3 or F4.
- [x] **F2 Account** — w6-11: own profile (display name, avatar), the account's email
  addresses, change password, deactivate; the user settings Account tab (6.12a).
  Avatar shown as initials (no mxc image yet); Remove buttons have no per-address label (button
  widget has no accessible label); OIDC accounts (no password flow) get an error on password
  change/deactivate; the Notifications tab still lists only `emails_seen` (GetThreepids is there
  to use).
- [x] **F3 Room-state writes in order** — 2.15b (M3): one queue per room for aliases,
  power levels and pins; keep unknown power-level keys. Core only.
- [x] **F4 Ignore users, threads list, files list** — w6-9: ignore/unignore (member
  panel, user settings Security tab list), room threads list and room files list in the
  right panel.
  Threads/files are request/answer pages (`TimelineCmd::ListThreads/ListFiles` with a `from`
  token), not `ListKey` streams: no `list.rs` change. Ignored list read from the server (local
  account data is stale after a write), changes serialized. Also: space Add/Remove gated on
  `m.space.child` power; Notifications emails from `GetThreepids`; Security tab = ignored users only.
  Gaps: panel lists are plain columns (no virtual list, as pinned); Download/row buttons have only a
  tooltip (no a11y label widget); encrypted rooms' files list pages client-side (can be slow).
- [x] **F5 Composer editor per instance** — w6-8: per-instance editor id in the composer
  widget; the thread composer gets its focus operations back.
  The emoji picker's search field got a per-instance id too (`with_field_id`, `focus(&self)`);
  `State::for_thread()` builds the thread composer. Attach stays hidden in threads (no thread upload).
- [x] **F6 Encryption wiring** — w4-1..w4-5: UTD hook on timelines, client built with
  W4's encryption settings and the search index store, per-event shields shown on tiles,
  "exclude insecure devices"; user settings Encryption and Sessions tabs (6.12b) where
  the core contract exists.
  w4-1..w4-4 were already in core and on tiles (earlier waves); F6 added w4-5 (index store on
  login/restore/OIDC builds behind `search-index`; a failed open logs and keeps the in-memory
  index) and the Encryption tab: device and recovery state, set up / enter / change / turn off
  recovery, reset identity, room key export/import, "exclude insecure devices" (Device setting,
  applies at the next start). Sessions tab not built: no device-list contract (→ F7). Strings
  are Lattice's own (reference/element-web unreadable in this worktree).

## Next features (wave 3)

- [x] **F7 Sessions tab** (6.12b): core contract for the own devices (list with last seen IP/time
  and verification state, rename, sign out other devices with UIAA password; OIDC accounts →
  the account management URL), then the user settings Sessions tab (current session, other
  sessions, bulk sign-out). No contract exists today (F6 found none).
  `SessionCmd::GetDevices/RenameDevice/SignOutDevices` → `SessionEvt::Devices(OwnDevices)`, a
  request/answer (small list, no `list.rs` change). OIDC: `manage_url` (devices-list page) and the
  tab shows only "Manage". Gaps: no "verify this device" for other devices, no inactive/verified
  filters, no security recommendations, no QR "link new device"; a per-row Remove stands in for the
  checkbox (not keyboard-reachable, W5 5.13).
- [x] **F8 Preferences and Sidebar tabs** (6.12a): the settings keys they need (core settings
  registry), the two tabs; "Show all rooms" moves from the Home menu to Sidebar.
  Registry: `api::settings::BoolSetting` consts with element-web's keys and defaults, Account level
  (they sync with Element). "Show all rooms" stays in the Home menu too (as Element) and both follow
  `Spaces.allRoomsInHome`; spaces reads it on its first update (may flicker once at start; core
  `AreaHandler::start` is the fallback). Gaps: only "Show all rooms" has a consumer; the other 30
  preferences are stored but nothing reads them yet (timestamps, composer, timeline filters, read
  receipts/typing sending); no meta spaces (Favourites/People/Other rooms); no language, room list
  sorting or Electron sections; toggles not keyboard-reachable (W5 5.13).
- [x] **F9 Security & Privacy, rest** (6.12b): the sections of element-web's
  SecurityUserSettingsTab beyond ignored users (F4 did only that list).
  Found: nothing ever sent `SearchCmd::SetIndexing`, so the local index never ran. Now the app sends
  it from the Device setting `enableEventIndexing` (`api::settings::EVENT_INDEXING`, default on)
  after login and on change. Tab: Message search (switch, index state, stats, crawl progress, reset
  when unreadable) and Advanced → Bulk options (accept/reject all invites). Gaps: the invite list is
  a snapshot of the room list (current space scope) when the dialog opens, not live; no
  integration manager, discovery (identity server), analytics, dehydrated device or
  "record client information" sections (no backing feature).
- [x] **F10 W6 wave-8 hand-over** (partly: the 6.9 rest and 6.5b moved to wave 4):
  Done: Esc closes dialogs (only when no widget took the key; an open dropdown and the emoji
  picker capture it) and the Keyboard tab lists it; `radio_group_disabled`, used by Notifications
  while it re-reads; Notifications long-content and change-failed fixtures; 6.12c Help & About
  (version + copy, emoji attribution) and Labs (Developer mode, Show hidden events: stored only).
  Gaps: Esc does not close an open dropdown menu (iced PickList keeps it private; only a click
  does); ui-dump cannot show radio/toggle/dropdown values (iced widgets have no `operate`); no
  clear-cache, debug logs or access token in Help; Voice & Video and Desktop tabs need platform
  ports (W7: media devices, autostart, tray, spellcheck, hardware acceleration, menu bar).
- [x] **F11 Gaps from F4–F6** (partly: what is left moved to wave 4):
  Done: right-panel people/threads/files/pinned on `virtual_list` (people rebuilt only while shown
  and when changed; the widget's generation now comes from a global counter so a cleared list
  drops stale measures); a failed space permissions read is retried on the next hierarchy diff;
  `UnableToDecrypt` needs no UI (tiles already render UTDs from `TimelineContent`; the event is for
  logs). Blocked: accessible labels — iced 0.14 has no accessibility tree (no accesskit), so a
  label would reach only our dump, not screen readers (decision for W9/Em: iced upgrade or fork).
  Not done: space bar and explore list virtual lists; encrypted files paging (local index query).
  - virtual list for the right-panel lists (threads, files, pinned) and the people list, space
    bar, explore list (perf debt);
  - an accessible-label widget option (row and icon buttons have only a tooltip);
  - encrypted rooms' files list pages client-side (slow on big rooms; needs a local index);
  - a failed space permissions read keeps Add/Remove hidden until the explore view reopens (no retry);
  - `CryptoEvt::UnableToDecrypt` is emitted by the UTD hook but no UI consumes it.

## Next features (wave 4)

From the gaps above and the unchecked items of W1–W3 and W6. Same rules as wave 3.

- [x] **F12 Preference consumers** (from F8):
  Done: `ui::display_prefs::DisplayPrefs` (account `GetAll` on login + `Changed`, reset on logout) pushed
  to room, thread and both composers. Timeline: 12-hour times, always-show (continuation rows show
  their time), join/leave (per shouldHideEvent.ts, kicks kept), display-name, avatar and redaction
  rows hidden before grouping; typing line and receipt avatars gated; `MarkRead` private when
  sendReadReceipts is off. Composer: Ctrl+Enter mode (Ctrl/Cmd+Enter always sends, accepts an open
  row first), Markdown default format (an edit keeps its format until it ends), `:` suggestions off,
  trailing `: ` after a mention at message start, no typing notices when off. Core: Labs "show hidden
  events" builds timelines with `event_filter(|_, _| true)`.
  Gaps: hidden events apply when a room is (re)opened, not live; timestamps off still show on head rows
  (Element: hover only); an edit is sent in the composer's current format, not the original's; marking
  read from the room list (`RoomsCmd`) still sends a public receipt.
- [x] **F13 Spaces, rest** (6.9):
  Done: core space order (MSC3230 `org.matrix.msc3230.space_order` room account data, port of
  stringOrderField.ts, local echo dropped on any remote order event, writes serialised) and
  `RoomsCmd::MoveSpace` → `SpaceMoved`; `SpaceSummary.order`. Space bar drag reorder of root spaces
  (6 px threshold, drop line, release captured, release outside the bar cancels) and Move up/down in
  the space menu. Explore list on `virtual_list`. Create-space wizard (Public/Private → name, address,
  description → first rooms General/Random/Support; `CreateSpace` gained `alias`, `rooms`; invite power
  0/50, world-readable history when public, children restricted to the space when private). Space
  settings: General (no URL previews), Visibility (access, Preview space), Roles; "Settings - name".
  Gaps: space bar stays a plain column (few rows; drag needs fixed slots); a refused move or a failed
  first room is only logged; the address field has no `:server` suffix and is not derived from the
  name; Esc does not close the create form; Knock/Restricted spaces show no access selection; the
  space addresses stay in General.
- [x] **F14 Small UI items** (6.5b, 6.9, D27):
  Done: `widgets::accessible::labelled` (label handed to `Operation::custom`, printed by ui-dump as
  `label "…"`), `button::labelled`, `icon::icon_button_labelled` (label + tooltip); modal and toast
  close buttons labelled. Composer "Show formatting" toggle and format bar (bold, italics,
  strikethrough `<del>`, code / fenced block, quote, link; toggles off when wrapped, one undo step).
  Room list context menu "Settings" opens room settings.
  Gaps: the other icon buttons (room header, composer, tiles…) are not labelled yet; Insert link does
  not unlink; the format bar is not persisted.
- [x] **F15 Message actions** (3.15 + 6.10b):
  Done: core `TimelineCmd::{GetEventSource, Forward, Report}` → `TimelineEvt::{EventSource, Forwarded,
  Reported}` (reads the open timeline only; forward allowlist m.room.message / m.sticker /
  m.poll.start, latest edit content, no `m.relates_to`; UTD, state and redacted events refused).
  Tile menu Forward / View source / Report; `screens::message_dialogs` (forward room picker with
  per-room status, source JSON with room and event IDs, report with reason and "Ignore user").
  Copy link already existed.
  Gaps: thread replies (thread panel) have no Forward/Source/Report (commands take no thread root);
  forward only offered for text messages in the UI; no decrypted-vs-original source split; edit.rs
  tests reuse sync token "s2" (may pass only via local echo, check).
- [x] **F16 Search UI** (6.14):
  Done: room header search button and Ctrl+F (when the pref is on) open `screens::search` in place of
  the timeline: query, This room / All rooms, summary count, results on `virtual_list` (room heading per
  room in all-rooms mode, sender, time, query words bold, before/after context), Load more via
  `next_page`, stale answers ignored, no results / no more results, error + retry, indexing line.
  A hit closes search, opens the room and sends `TimelineCmd::Focus`.
  Gaps: the jump when the target room's timeline is not open yet is not verified (Focus sent right
  after the room opens); Esc does not close search; senders shown by user ID; paging by button only.
- [x] **F17 Encrypted files list paging** (from F4; partly, the rest is blocked):
  Done: encrypted rooms' `ListFiles` reads up to 5 server pages (same filter) until 10 files or the end,
  answering once; a later page failure answers what was collected with the last good `next`.
  Blocked, decision for W9/Em: paging from the local index is impossible with matrix-sdk-search 0.19.1
  (schema: event_id, original_event_id, body, date, sender; no msgtype/type field), and the crawler
  caps 2000 events per room. Needs an SDK schema change or a fork.
- Not started in wave 4 (moved to wave 5): F18, F19.
- Blocked, decision for W9/Em: 6.12c Voice & Video and Desktop (platform ports, W7); F17 local-index
  paging (matrix-sdk-search schema has no msgtype). Accessible labels: settled by D27 (F14 added the
  option).

## Next features (wave 5)

From wave 4's open items and gaps. Same rules as wave 4.

- [x] **F18 Notifications panel and unread navigation** (6.13):
  Done: core `RoomsCmd::ListNotifications` → `RoomsEvt::Notifications` (GET /notifications, 20 per page,
  `only=highlight` option, names from local state). Room header bell opens a right panel Notifications
  page (paged, unread dot, highlight accent, Element's empty state); a row opens the room at the event.
  Alt+Shift+Down/Up open the next/previous unread room (wraps; also fires from the focused composer).
  Gaps: encrypted notifications show "Encrypted message" (no decryption); no "mentions only" toggle in
  the UI; the panel needs an open room (it lives in the right panel).
- [x] **F19 Drafts and slash commands** (3.16, 3.13a/b):
  Done: core `TimelineCmd::{SaveDraft, LoadDraft}` → `TimelineEvt::Draft` (SDK composer drafts, per room
  and thread). Composer saves on room/thread switch, close and logout, clears on send, restores into an
  empty editor (a reply draft restores its reply when the event is loaded); an edit is never a draft.
  Slash commands (`screens::composer::commands`): /me /shrug /tableflip /unflip /lenny /plain /html
  /rainbow /rainbowme /spoiler, /join /part /invite /kick /ban /unban /op /deop /nick /topic /roomname
  /ignore /unignore, `//` escape; unknown/invalid → error row with "Send as message"; 23 `/` suggestions.
  Core `TextFormat::{Html, Rainbow}` (sanitised HTML keeps `data-mx-spoiler`/colours). e2e green.
  Gaps: drafts are not saved per keystroke (a crash loses the text) nor on app exit, attachments are not
  part of a draft, a thread draft's reply is dropped (thread events not looked up); /invite reason
  dropped (`InviteUser` has no reason); no /help, /myroomnick, /roomavatar, /converttodm,
  /converttoroom, /devtools; the `/` popup has no row cap.
- [x] **F20 Accessible labels everywhere** (D27, from F14):
  Done: the unlabelled `icon::icon_button` is gone, so the compiler enforces labels;
  `icon_button_labelled_at` keeps tooltip positions. Room header, hover bar, composer, banner, right
  panel, space bar, shell and thread buttons labelled (Element wording); voice/video use
  `button::labelled`.
  Gaps: row buttons other than the new ones are not all `button::labelled` yet (no dump check for them).
- [x] **F21 Wave 4 gaps, small** — split; F21a done, F21b done (wave 8):
  Done (F21a): Esc closes search, then the create-space form (a focused text field takes the first Esc);
  refused space move shown as an error toast; create-space address shown `#local:server`, follows the
  name until edited; search hits and context lines carry `sender_name` (local member state); search
  pages on scroll near the end (button kept).
  Left (F21b, wave 6): failed first room of a new space shown (core sends that error with no request:
  needs a request or the room name on it); live "show hidden events"; timestamps on hover when "always
  show" is off; an edit keeps its original format; Knock/Restricted access and space addresses in the
  space Visibility tab; Insert link unlinks.
- [x] **F22 Thread message actions**:
  Done: `thread: Option<EventId>` on `GetEventSource`/`Forward` (thread timeline lookup);
  `EventSource.decrypted` (encrypted event: original fetched with GET /event, decrypted from the
  timeline). Thread tiles get Copy link / Forward / View source / Report; Forward offered for media,
  stickers and polls; source dialog shows Original and Decrypted sections.
  Gaps: the encrypted source path is tested by a helper test only (mocks cannot build megolm sessions).
- [x] **F23 Jump to event, verified**:
  Done: `room::State::jump_to` — a loaded event scrolls at once; otherwise `Focus` is sent (also for a
  room not open yet) and the view scrolls once `Focused` and the event's `Reset` both arrived. Search
  hits, reply quotes in the room and in the thread use it; an unlisted room stores no jump. Core test
  `focus_before_subscribe_lists_the_focused_event`. No e2e (the jump is UI-side; the core focus path is
  covered by mock tests).
  Gaps: the target event is not highlighted; a jump whose event never loads is dropped silently.
- [x] **F24 Space bar on `virtual_list`** (perf debt, F13):
  Done: bar rows on `virtual_list` (Home and separator stay above), drop lines drawn inside rows
  (no extra item), places carried by the rows; ui-dump text identical. Gaps: drag not tried by hand; no
  auto-scroll while dragging near the bar's edges.
- [x] Check for W3: edit.rs `sync_events` now uses a fresh `next_batch`; the edit test asserts the
  history gains the server's revision. `redact_marks_event_redacted` still passes via the local echo:
  `EventItem` cannot tell a local redaction from a remote one (needs a contract signal).
- Not touched in wave 5: `list.rs`, `runtime.rs`, `Cargo.toml`, `crates/platform`.

## Next features (wave 6)

From wave 5's open items and gaps. Same rules as wave 5.
W9 order: the missing user-visible features first (F30–F34), then the polish (F27, F28, F29, F25,
F26, F21b), then the W3 signal.

- [x] **F30 Link previews and pills** (3.14, 3.17): URL previews under messages (respecting the
  preview settings and encrypted-room default off), user/room pills in messages and the composer.
- [x] **F31 Registration and forgot password** (1.6, 1.7, 6.1 M2): password registration with the
  server's UIA flows (terms, email; captcha shows a fallback link), password reset by email.
- [x] **F32 Room upgrade and moderation extras** (2.15, 2.18): upgrade dialog from room settings
  Advanced, tombstone banner with "go to new room"; banned users list and unban.
- [x] **F33 Polls** (3.10): create, vote, end, results tiles.
- [x] **F34 Jump to date and A–Z sort** (3.18, 2.19).

- [x] **F21b Wave 4 gaps, rest**: failed first room of a new space shown (core: answer the room
  creations with a request or the room name); live "show hidden events"; timestamps on hover when
  "always show" is off; an edit keeps its original format; Knock/Restricted access and space addresses
  in the space Visibility tab; Insert link unlinks.
- [x] **F25 Drafts, rest**: save while typing (debounced) and on app exit; thread reply drafts restored
  (thread event lookup); attachments in drafts if the SDK `DraftAttachment` fits.
  Done (wave 7): a typed change schedules `DraftTick(generation)` after 1 s (switch and send bump the
  generation); Quit and close (not to tray) queue both composers' saves before exit; a thread reply
  draft waits for its event in the thread and restores the banner. Gaps: attachments not in drafts;
  the save sent at quit may not be written before the process exits (no core drain on shutdown).
- [x] **F26 Slash commands, rest**: /help (dialog), /myroomnick, /roomavatar, /converttodm,
  /converttoroom; /invite reason (`InviteUser.reason`); cap and scroll the `/` popup.
  Done (wave 7): contract `InviteUser.reason`, `RoomsCmd::SetRoomNick`, `RoomsCmd::SetDirect` (ActionDone);
  blank reason/nick = None. A reason is sent only in unencrypted rooms: the raw invite request skips
  the SDK's room-key sharing (`share_room_history`) and members reload, so an E2EE invite drops the
  reason (logged). /help dialog (rows built once), /roomavatar opens the picker (shared
  `pick_picture`), 28 commands; the popup keeps every command row in an 8-row window (keys and
  wheel, pixel deltas per row height). Gaps: /roomavatar <mxc> unsupported; help list not scrollable
  by keyboard; the window's row height is a nominal const.
- [x] **F27 Jump polish**: highlight the focused event (Element's selected tile), "Jump to present"
  while the timeline is focused away from the live end, tell the user when the event cannot be loaded.
- [x] **F28 Notifications, rest**: decrypt encrypted notifications (SDK `NotificationClient` or
  `Room::decrypt_event`), "mentions only" filter in the panel, panel reachable without an open room.
  Done (wave 7): `notify::readable` decrypts a still-encrypted event with `Room::decrypt_event` (keys
  known locally) for the panel list and live notifications; All / Mentions chips on the panel
  (`only_highlight`, kept by Load more); bell in the room list header opens the panel with no room.
  Gaps: the decrypted path is untested (mocks cannot build megolm sessions, needs a manual check);
  no gallery fixture for the room-less panel.
- [x] **F29 Keyboard reach for Escape**: one Esc closes search / forms even from a focused text field
  (key subscription or text_field change), D24 follow-up.
  Done (wave 7): every Esc maps to `Message::Escape { captured }`, which closes one level (dialog,
  else search, else create-space form); not subscribed while the quick switcher (own Esc) is open.
  Keyboard tab row "Close dialog or search". Gaps: with search open, Esc closes it even when the
  composer wanted it (pending reply); the leave dialog and emoji picker have their own Esc
  subscriptions too (double message possible if open with search).
- [x] W3 contract signal: tell a remote redaction from the local echo (`EventItem`), then make
  `redact_marks_event_redacted` prove the remote one. Done in F21c (`EventItem.redaction_pending`).
- Later / elsewhere: 1.6 registration, 1.7 forgot password, 1.12 QR login, 1.13 multi-account,
  1.14 presence; 2.15 room upgrade, 2.18 moderation extras, 2.19 A–Z sort; 3.7 media upload,
  3.10 polls, 3.11 location, 3.12 voice, 3.14 link previews, 3.17 pills, 3.18 jump to date,
  3.19 stickers, 3.20 event taps; 6.10a/c dialogs, 6.15 misc; Sessions extras (verify other
  devices, filters, QR link) from F7; bulk invites live list from F9.

## Next features (wave 7)

Wave 6 shipped F30–F34 and F27 (commits 2597a3f, 8911fcb, 319fbac, 418288a, 2e2d36f, 36761b9).
Carried over unchanged from wave 6: F28, F29, F25, F26, F21b, the W3 redaction signal (above).
New items from wave 6's gaps:

- [x] **F35 Wave 6 gaps, auth and links** (part): F31 OIDC sign-up (`prompt=create`) and a check of
  password registration on a server without MAS; alias permalinks (`#alias:server` opens the room);
  plain-body URLs clickable; pills in /me and notices; composer pill chip background; checkbox
  keyboard access.
  Done (wave 7): the rich-text parser links bare `http(s)://` and `www.` URLs in text (not in links or
  code; trailing punctuation, unmatched `)`/`]` and emoji trimmed; a bare `matrix.to` URL becomes a
  pill); plain bodies with a URL and emotes go through the rich path (`rich::source`, spaces kept as
  `&nbsp;`); docs cached per item, nothing rebuilt per frame. Alias permalinks: `GetRoomPreview` →
  open when joined, else a toast ("Use /join"); not found → error toast.
  Left for wave 8: OIDC `prompt=create`, password registration check without MAS, composer pill chip
  background, checkbox keyboard access (D24/W5.13); a URL split by markup links its first part only;
  link previews use their own URL rules (`link_preview::clean_link`); alias links ignore `via`;
  thread tiles do not use the rich path.
- [x] **F36 Wave 6 gaps, rooms** (done in wave 8, see F36 below): space explorer and quick-switcher opens clear `pending_open`
  (route through `open_room`); power-level errors keep their kind (`matrix_sdk_base::Error` →
  `RoomsError`); report failed member invites after an upgrade; cache the recommended room version
  instead of a `/capabilities` call per dialog open; A–Z sort re-sorts on a rename without a list
  batch, and its per-batch cost is measured on a large account.
- [x] **F37 Polls, rest** (part): create and end polls in threads; poll edits; poll history dialog;
  optimistic vote counts; only show an end sent by the poll's sender (needs the end sender, which
  `PollState` does not keep: SDK note in plan/sdk-notes/timeline.md).
  Done (wave 7): contract `thread: Option<EventId>` on `SendPoll`/`VotePoll`/`EndPoll`; a thread start
  goes through the thread timeline (the SDK adds `m.thread` to a poll start), votes and ends look
  the poll up in the thread. Thread composer offers Poll; thread tiles vote and end (End poll in
  the thread menu). Pending votes move the shown counts (never below 0) until the answer.
  Left for wave 8: poll edits, poll history dialog, end shown only from the poll's sender.
- [x] **F38 Jump, rest** (part): core serialises `TimelineCmd::Focus` per room (runtime spawns each
  command, so answers can arrive out of order; the ui queues one focus at a time meanwhile);
  jump to date in threads; a calendar picker instead of the YYYY-MM-DD field; the highlight clears
  on send or after a few seconds; "jump to first unread" (3.18).
  Done (wave 7): per-room async focus lock in the registry; an older request reaching it after a
  newer one was applied gets `ErrorKind::Other("superseded by a newer focus")` (the ui stays silent).
  Contract `TimelineCmd::GetFullyRead` → `TimelineEvt::FullyRead { event: Option<EventId> }` (m.fully_read).
  The highlight clears after 5 s or on an own send; "Jump to first unread" shows when the room has
  unreads and the marker is not loaded, and jumps through GetFullyRead. Left for wave 8: jump to
  date in threads; the calendar picker (iced_aw is behind the ui `aw` feature, a W9 decision).
- Not touched in wave 6: `list.rs`, `runtime.rs`, `Cargo.toml`, `crates/platform`.

## OS settings tabs (wave 7, Em: W7 paused, the lane owns platform and app sources)

- [x] **F39 Desktop tab** (6.12c, 7.10, 7.11): start at login (`auto-launch`; no `--hidden`, the
  start-minimised switch decides), start minimised, tray icon + minimise on close (live), hardware
  acceleration (off = `ICED_BACKEND=tiny-skia`, next start), spell check on/off + languages
  (`spellbook`, system hunspell dictionaries, misspellings underlined in both composers). Menu bar
  hidden: iced draws none on Windows/Linux, macOS always has the app menu. Gaps: suggestion popover
  on a misspelling (platform `suggest` exists, the composer only logs the click); no bundled
  dictionaries for macOS/Windows (they find none today); autostart unsupported with `--profile-dir`;
  macOS/Windows locale for the default language not read (falls back to en_US).
  Wave 7 (F39b): suggestion popover done: a click on an underlined word opens up to 5 replacements
  (or "No suggestions") in an anchored overlay; a pick replaces the word. Host gains
  `spell_suggest: Arc<SpellSuggester>` (`dyn Fn(&str, usize) -> Vec<String>`), wired in app glue.
  No "Add to dictionary" (platform has no personal dictionary).
- [x] **F40 Voice & Video tab** (6.12c, 7.9 device list): microphone, speaker and camera dropdowns
  (Default + listed devices; a stored device no longer listed stays shown as "Not connected"), stored
  as Element's device keys `webrtc_audioinput` / `webrtc_audiooutput` / `webrtc_videoinput`, Refresh.
  `platform::devices` lists with cpal (feature `audio`) and nokhwa (feature `camera`); both off by
  default (W9: they come on with `calls`), so a default build shows "not available in this build".
  Gaps: no level meter or camera preview (need live streams, with W8); the call toggles of Element's
  tab (echo cancellation, noise suppression, peer-to-peer, mirror video) wait for calls; the cpal path
  is never compiled here (needs libasound2-dev; CI); macOS camera permission not handled.

## Next features (wave 8)

Wave 7 shipped F28, F29, F35 (part), F26, F25, F38 (part), F39b, F37 (part) (commits debfdb1,
d8a0d50, 72b5f11, 5d5b282, c6ffde7, d58be7e, cd145b9, and "F37: Polls in threads…"). Not started in wave 7:
F36, F21b, the W3 redaction signal (carried over unchanged, above). In W9's order:

- [x] **F36 Rooms gaps** (unchanged, above). F36a/F36b: explorer and quick-switcher opens go
  through `open_room`; power-level and pinned-event errors keep their kind; failed re-invites after an
  upgrade → `RoomsEvt::UpgradeInvitesFailed` and a toast; the recommended room version needs no cache
  (the SDK caches capabilities 24 h in the state store); A–Z on 500 rooms measured at 1 ms
  (`PERF name_sort_500_ms`). A rename re-sorts through the SDK's list batch (fixture test). Left:
  other `RoomsError::Sdk(to_string)` sites (invites, space_manage, general, sync, room_list).
- [x] **F21b Wave 4 gaps, rest** (unchanged, above). F21c/F21d: `RoomsEvt::SpaceRoomFailed` (same
  request, before the space's `RoomCreated`) and an error notice naming the rooms; toggling "show
  hidden events" rebuilds open room and thread timelines (each records its filter); an edit of a
  formatted message is in Markdown, a plain one stays plain; Knock in the space Visibility tab;
  Insert link on one `[label](url)` unlinks it. Already there: timestamps on hover. Space addresses
  stay in the General tab (Element has them under Visibility).
- [x] W3 contract signal: tell a remote redaction from the local echo (unchanged, above).
  `EventItem.redaction_pending` (F21c).
- [x] **F41 Auth and links, rest** (from F35): OIDC sign-up `prompt=create`; password registration
  checked on a server without MAS; composer pill chip background; alias links use the link's `via`
  and an unjoined alias room shows a preview with Join instead of a toast; thread tiles on the rich
  path (links, pills); link previews share the parser's URL rules (`link_preview::clean_link`).
  F41a/F41b: `LoginOidc.sign_up` → `prompt=create`; alias `via` parsed and passed (invalid names
  skipped in core); room preview dialog with Join (knock-only and invite-only say why not);
  `Stroke::Chip` under the composer pill text; `rich_text::find_urls` shared by link previews
  (now also `www.` links and links in brackets). Thread tiles were already on the rich path.
  Left: password registration on a server without MAS is a manual check (the testing stack
  always runs MAS); the preview dialog shows no room picture (no mxc image in dialogs yet).
- [x] **F42 Polls and jump, rest** (from F37, F38): poll edits; poll history dialog; an end shown
  only from the poll's sender (SDK `PollState` keeps no end sender); jump to date in threads;
  no calendar picker (W9: `iced_aw` is not turned on for one date field; the typed date stays).
  F42a/F42b: `TimelineCmd::EditPoll` (own open poll, no votes seen) with an "Edit poll" menu entry
  and the create dialog in edit mode; "(edited)" on poll tiles; `GetPollHistory` (opaque cursor,
  30-day window widened by "Load more polls") and a right-panel Polls page (active / past); a
  thread's day separators jump the main timeline. Left: in the live timeline an end from another
  sender still closes the poll (SDK applies any `m.poll.end`); only the history checks the sender.
- [x] **F43 Polish from wave 7 gaps**: draft attachments (SDK `DraftAttachment`); a core drain on
  shutdown so the quit-time draft save lands; Esc with search open leaves a pending composer
  reply alone; help list scrollable by keyboard; `/roomavatar <mxc>`; manual check of decrypted
  notification bodies (no mock test possible); room-less notifications gallery fixture.
  F43a/F43b: `Core::start_with_shutdown` + `CoreShutdown::drain` (app drains 3 s after the window
  closes); `Draft.attachments` saved and restored (20 MiB cap, the composer warns once);
  `RoomsCmd::SetRoomAvatarUrl` and `/roomavatar mxc://…`; /help scrolls with arrows, PageUp/Down,
  Home/End; Esc test (it already kept the reply); `notifications_unknown_room` gallery fixture.
  Left: the manual check of decrypted notification bodies (needs a real encrypted room).
- Checkbox keyboard access stays with W5.13 (D24).
- Not touched in wave 7: `list.rs`, `runtime.rs`, `Cargo.toml`.

## Design pass (Em: "very barebone"; looks and layout only, no new features)

Values from element-web `res/css`, `packages/shared-components/**/*.module.css` and the Compound
tokens. Before/after shots in `target/shots/before/` and `target/shots/`. Commits `D<n>: <title>`.

- [x] **D0 Tray fix** (W9, urgent): Linux tray only with a StatusNotifierWatcher on the session
  bus, else close quits and the Desktop tab's switch is disabled with a note; Ctrl+Q quits.
  `tools/check -p platform` leaves the `tray` feature off: its tests ran with `--features tray`.
- [x] **D1 Auth card**: centred card on a gradient backdrop, logo column, full-width actions,
  "Powered by Matrix" footer. Gaps: button labels stay left-aligned (Compound centres them; a
  change in `button::sized` would touch every button); dark and narrow layouts not shot.
- [x] **D2 Room list**: wrapping filter chips (no scrollbar), light icon buttons for options/add,
  round room avatars, 52 px rows with Element's hover/selected, NotificationDecoration badges.
  Gaps: no selected-row accent marker; no ellipsis (iced clips); mention counter has no icon.
- [x] **D3a Creation summary**: "created and configured the room" run (Element's creation
  grouper), avatars before membership summaries, state rows aligned with message text. Gap: the
  encryption event is not pulled out of the run as Element does.
- [x] **D3b Timeline tiles**: group layout (64 px gutter, 30 px avatar, semibold sender in the
  avatar's decorative colour, time in the gutter on hover or always, Element spacing); hover
  background; day divider with rules on both sides. Gaps: action bar not lifted over the tile
  and its buttons stay `icon_trigger` size (28 px buttons need a widgets/icon.rs variant); 22 px
  line height not applied inside rich text and media; name colour mapping duplicated from
  `avatar` (its decorative pair is private).
- [x] **D4 Composer**: "Markdown · Disable Markdown" line gone (Preferences "Enable Markdown"
  drives the format); editor first, then formatting, emoji, attach and the accent send disc;
  Element's radius, padding and height. Gap: the formatting toolbar is still its own row above.
- [x] **D5a Toasts and space bar**: verify / Secure Backup / recovery key banners are Element
  toasts over the room list; slim offline strip; 68 px space panel with a selected highlight.
  Gaps: the Home tile's selected state is invisible (the selected token equals its tile colour);
  nested space rows (chevron + tile = 72 px) overflow the 68 px bar; no user avatar on the
  settings button; no Dismiss on toasts; the offline strip is full width, not in the room list.
- [x] **D5b Home page and room header**: Element's home page (logo, welcome, Send a Direct
  Message / Explore Public Rooms / Create a Group Chat tiles) instead of "No room selected";
  64 px room header with 32 px icon buttons. Gaps: the tiles route like the room list's compose
  menu, whose Start chat / New room / Explore entries only log today (their dialogs, 6.10a,
  were never built: a feature task, not design); heading 24 px vs Element's 32; header buttons have no pressed state distinct from hover,
  and duplicate `icon_trigger` (a variant in widgets/icon.rs would remove the copy); the logo
  is decoded once per screen (auth, home), not shared.
- [x] **F44 Create room, start chat, explore rooms** (W9: the + menu and home tiles only logged):
  three Element dialogs on the existing core commands (CreateRoom, CreateDm, SearchUsers,
  SearchDirectory, JoinRoom), shared wiring in `dialogs/mod.rs` and app.rs, the directory on the
  virtual list. e2e 5/5 (none covers these commands: a create-room / DM / directory e2e test is
  worth adding). Gaps: 1:1 DMs only (no multi-invite, no recents, no 3PID lookup); no "Ask to
  join" in create room; explore keeps the joined set from its opening; the dialog subscriptions
  in app.rs are still listed one by one.
- [x] **D6 The rest**: dialogs, settings, menus, right panel (shared look via tokens and widgets).
  D6a shared widgets: `icon::round_icon_button` (28/32 px) replaces the room header, room list
  header and composer copies; `button::wide` centres full-width labels (auth); `tokens.shadow`
  (raised, floating); `widgets::logo::handle()`; `avatar::decorative_pair` public. D6b dialogs
  (Element BaseDialog: 32/40 padding, heading-md title, 28 px cancel disc, glass ring, backdrop)
  and menus (12 px radius, raised shadow, 36 px rows). D6c settings (980 px dialog, 220 px pill
  tabs with icons, 60 px gap, heading-sm semibold titles; address rows no longer overlap).
  D6d right panel BaseCard header (64 px: back, title, close via new `Intent::Close`), summary
  rows 48 px. D6e review fixes. Gaps: Element's dialog is heading-md and 32/40 padding, not
  the heading-sm/24 first noted (reference wins); the Glass ring values are from memory of
  compound-web (not in reference/), check against a real Element; round icon glyphs don't
  change colour on hover (iced svg ignores the button status); settings dialog has no 80vh
  height; settings sub-sections don't use Element's 32/24 spacing; some tabs have no icon
  (Desktop, Keyboard, Labs, Bridges, Extensions: no fitting `Icon`); summary rows are inset 16 px
  inside the page padding, Element's run edge to edge.

## Queue after D6 (W9; unblocks W10 10.6–10.8, 10.10a, 10.11b; one implementer at a time)

Tick the original W1/W3/W7 checkbox when each lands, so W10's Needs read as met. Report F45 to W9.

- [x] **F45 Media upload** (= W3 3.7): images with thumbnail, dimensions and blurhash; video and
  files. See `plan/W3-timeline.md` 3.7. F44f first: the invite preview waits up to 5 s for the
  own membership event. F45a core (orientation-correct size, 4×3 blurhash, ≤800×600 thumbnail,
  upload limit refused before queueing, 2 s cap on the limit fetch), F45b composer notice naming
  a refused file, F45c review fixes. Gaps: no video first frame (no ffmpeg; video goes without
  thumbnail), no audio duration/waveform for plain audio files, `is_animated` not set for GIFs.
- [x] **F45d GIF `is_animated`** (small F45 follow-up, W9): set `BaseImageInfo.is_animated` for
  animated GIF/WebP/APNG uploads (image's animation decoders), so receivers can autoplay or not.
- [x] **F46 Internal event taps** (= W3 3.20): fill `ctx.taps()` as `plan/W3-timeline.md` 3.20 says.
  Handlers follow `ctx.client_changes()`; gap: late-decrypted events are not tapped.
- [x] **F47 Ignored users and presence** (= W1 1.14): ignore/unignore list, set own presence. See
  `plan/W1-session.md` 1.14. Core only (`session/presence.rs`); no UI yet (W10 10.6 builds it).
- [x] **F46a Taps follow the client synchronously** (F46 review): attach in `ctx.set_client`
  before the first sync, detach at once on logout/switch.
- [x] **F46b Late-decrypted events tapped** (W9): the event cache's redecryptor reports
  (`ResolvedUtds`) are read back from the cache and tapped; `Lagging` is an accepted gap.
  Found by e2e: a second CreateDm sent before `m.direct` syncs back creates a second DM (the
  test now waits for the flag; the UI race on a double click is left).
- [x] **F48 Idle and power** (= W7 7.17): idle detection reported to the presence controller. See
  `plan/W7-platform.md` 7.17.
- [x] **F49 User-menu hook**: an extension point rendering the user's own avatar/menu, so W10
  10.6/10.7 can attach a status control. Own avatar at the top of the space bar opens Element's
  user menu; `Extensions.user_menu` (menu items) and `Extensions.user_avatar` (badges on the
  avatar, e.g. a presence dot) are the hooks. Gap: initials only, no avatar image.

## Wave 9 (real gaps from the plan audit, by user impact)

The audit ticked 1.6, 1.7, 2.15, 2.19, 3.10, 3.13a, 3.14–3.18, 6.9, 6.13, 6.14, F21, F36 and the W3
redaction signal; gaps are written under 3.11, 3.13b, 3.19, 5.10b, 5.12, 6.5b, 6.7, 6.10a, 6.10b,
7.15. Out of scope (W9): voice/audio, rageshake, auto-update, Flatpak, multi-account, QR login,
dehydrated devices.

- [x] **F50 Right-panel Invite and Verify** (6.7, 6.10a): the people list's Invite opens an invite
  dialog (user search, like start DM) and member Verify starts user verification, instead of the
  "not available yet" toast.
  Done: start-DM dialog in an invite mode (several picks as removable chips, members marked "In the
  room"/"Invited", one `InviteUser` each, failed ones listed); `Entry::VerifyUser` runs the SAS
  flow for another user. Gap: member marks only when the panel shows that room's members.
- [x] **F51 Edit history dialog** (6.10b): "View edit history" on edited messages.
  Done: menu entry and a clickable "(edited)" marker open "Message edits" (newest first, day
  headers, "Original", rich bodies, account clock format). Gaps: no diff view; links in a version
  are not followed; rich bodies are parsed on the UI thread.
- [x] **F52 Image lightbox** (5.10b): full-window image view with zoom and pan.
  Done: image and sticker tiles (main and thread) open `widgets::media::lightbox` over a dark
  scrim: full file fetched and decoded off-thread (blurhash until then), wheel zoom about the
  cursor, drag pan with clamping, double-click fit/100%, +/- keys, bar with sender, date (account
  clock), zoom, Fit, Save, Close; Esc or backdrop closes; animations play. Gaps: Ctrl+wheel is the
  plain wheel; the thumbnail is not used as the placeholder; a tall picture at fit runs under the bar.
- [x] **F53 Static location** (3.11): a location tile (map link, coordinates) and sending the
  current/typed location from the attach menu (no live sharing).
  Done: `MessageKind::Location.description`, `TimelineCmd::SendLocation` (pin, `geo:` URI, range
  check); location tile (pin, description, coordinates, "Open in map" to OpenStreetMap); attach
  menu Location opens "Share location" (typed "lat, lon", `geo:` or OSM/Google Maps URL, optional
  description; threads too). Gaps: no device geolocation, no map image, no live location.
- [x] **F54 Share room** (6.10a): share dialog with the matrix.to link and copy.
  Done: `ui::permalink` (Element's raw `#/<id or alias>` form, `via` = room server, own server,
  then member servers by count, max 3; event links share it); "Share room" and "Copy link" in
  room info, "Copy room link" in the room list menu. Gaps: no QR code or social links; `via`
  order is not Element's power-level ranking.
- [x] **F55 Central keymap** (5.12): one keymap table (element-web defaults) driving the shortcuts
  and the keyboard settings tab.
  Done: `ui::keymap` (64 Element actions, categories, `supported` flag, `action_for`, OS-aware
  combo text); one global shortcut subscription in app.rs (quick switcher, search, unread rooms,
  side panel Ctrl+., keyboard settings Ctrl+/, upload Ctrl+Shift+U, jump to latest Ctrl+End,
  Escape); the keyboard tab lists the supported ones. Modifiers now match exactly. Gaps: many
  Element actions unsupported (format keys, space switching, landmarks, scroll, call keys); no
  meta flag (macOS Cmd+, for settings); Ctrl+Shift+U does nothing in a thread composer.
- [x] **F56 Custom emoji, read-only** (3.19): MSC2545 image packs and inline `:shortcode:` images.
  Done: `MediaRef::plain(mxc)` (core builds the SDK source); a bounded per-screen emoji cache
  (96 px thumbnails, one fetch per mxc, first frame); `img[data-mx-emoticon]` drawn inline over a
  placeholder span (big in emoji-only bodies, `:label:` while loading or on failure); mxc
  reaction keys drawn as images in the usual pill, a neutral placeholder until loaded. Gaps:
  image packs (`im.ponies.*`) are not read (only needed to send or pick); no animation.
- [x] **F57 Proxy and certificates** (7.15): system/custom proxy setting, platform verifier.
  Done: device setting `Lattice.proxyUrl` (Settings → Desktop → Network, http/https only,
  `check_proxy_url` in core::api, "Restart to apply"), read at start into `CoreConfig.proxy` and
  applied to every Matrix client (login, register, SSO, OIDC, server info, session). Findings:
  reqwest 0.13's `rustls` feature already verifies with the OS store (rustls-platform-verifier),
  and env proxies (HTTP(S)_PROXY, NO_PROXY) are honoured; a custom proxy replaces them. Gaps:
  SOCKS (needs reqwest `socks`, W9 declined); OS proxy settings on macOS/Windows (reqwest
  `system-proxy` is off); GIF search and autocorrect clients ignore the custom proxy.

## Wave 10 (parity rest, W9 2026-11-19; calls, multi-account 1.13 and D27 out of scope)

One vertical slice per commit, closing with Done/Gaps lines. W10 runs in parallel (media,
platform): small commits, expect main merged back often.

- [x] **F58 Threads** (3.8 rest): room thread list panel (all / mine), thread read receipts and
  unread dots.
  Done: `ThreadFilter` on `ListThreads` (Mine = `include=participated`), "All threads"/"My threads"
  tabs (reset on room change); `ThreadRoot.unread` from the own thread receipt (Read or ReadPrivate,
  newest), else the unthreaded one, against the latest reply (id, else timestamps); unread dot on the
  row, cleared on open; `TimelineCmd::MarkThreadRead` (receipt scoped to the thread) sent by the open
  thread for its newest remote reply at the bottom, private when receipts are off. Gaps: no unread
  dot on the room header Threads button or on thread summaries in the timeline (the SDK has no
  per-room thread count; `ThreadEventCache` counts not wired); unread is a timestamp heuristic when
  the receipt is on an older event; receipt lookups run one root after another.
- [x] **F59 Moderation extras** (2.18): report room and report user, server ACL view in room
  settings, bridges info.
  Done: `RoomsCmd::ReportRoom`, `ReportUser` (MSC4260 / v1.14; M_UNRECOGNIZED → NotFound, shown as
  "Your server does not support reporting users."), `GetModeration` (server ACL, `m.bridge` and
  `uk.half-shot.bridge`, stable type wins per state key). The report dialog takes a target
  (message, room, user): a room report can leave after success, a user report can ignore. Entry
  points: room list menu, room info (joined rooms), member panel (not self). Room settings Bridges
  tab (protocol, channel, workspace, bot, creator) and a read-only Server ACL section in Advanced.
  Gaps: bridge avatars not drawn, channel URL not a link; closing the report dialog by its backdrop
  while sending drops the leave/ignore (Cancel is disabled meanwhile); no loading/failed gallery
  fixtures for bridges; a report click while another dialog is open does nothing.
- [x] **F60 Translations** (5.11b): `tools/import_element_i18n.py` imports element-web strings
  (D14 pin) for the keys we use into Fluent `i18n/<lang>/`; language setting in Settings → General.
  French complete at least; every language Element ships if the import is generic.
  Done: the importer matches our English messages to element-web keys by English text (variables
  by position, `$count` selects against Element plurals), writes `i18n/<tag>/<ws>.ftl` for the 40
  languages Element ships (fr 663, de 661, es 611 of 1583 imported) and regenerates
  `ui/src/i18n/langs.rs` (endonyms, he/fa RTL); hand translations live in `i18n/_manual/<tag>/`
  and win over imports (`--check` for CI). French is complete (920 by hand). Language dropdown at
  the top of Settings → Preferences (Element's "Language and region" place; we have no General tab):
  switches at once, saved as the device setting `language`; the app starts in it, else the system
  language. Gaps: other languages fall back to English for unmatched strings; selects keyed on
  numbers (`w6-tile-summary-*`) are never imported; RTL layout is still a flag (Fluent isolation
  off, iced does not mirror); nothing gates French completeness when new English keys land (rerun
  the importer and add them to `i18n/_manual/fr/`).
- [x] **F61 Custom emoji, sending** (3.19 rest): MSC2545 image packs (user, room,
  `im.ponies.emote_rooms`), picker tab, `:shortcode:` autocomplete, send as `data-mx-emoticon` and
  as reactions.
  Done: F61a core: one shared sanitiser keeps `img[data-mx-emoticon]` and `mxc` sources (received
  custom emoji were stripped before: F56 only worked in the gallery); `GetImagePacks` → `ImagePacks`
  (`im.ponies.user_emotes`, `m.image_pack`, the room's `im.ponies.room_emotes`/`m.room.image_pack`,
  rooms listed in `im.ponies.emote_rooms`; `images` else legacy `emoticons`; usage filter);
  `emoticons` on SendText/SendThreadText, `:code:` in HTML text (not code/pre) becomes the img.
  F61b ui: picker tab per pack (avatar, image cells, search), `:` autocomplete custom rows after the
  standard ones, used emoticons tracked (draft restore re-derives them), images fetched lazily
  (avatars, then the shown tab/rows). F61c: "React" button on the hover bar opens the picker in a
  dialog; custom reactions use the mxc key. e2e 6/6. Gaps: `m.image_pack.rooms` not read; edits and
  replies send `:code:` as text (no contract field); custom picks not in recents; reaction recents
  are per session, not shared with the composer's; no React button in threads; no image in the
  autocomplete popup; the picker view allocates per frame; the composer, room picker and tiles each
  keep their own emoji cache (same images fetched more than once); a tab of more than 256 emoji churns
  the cache.
- [x] **F62 /devtools** (3.13b rest): room state explorer, send custom event, account data, view source.
  Done: core `RoomsCmd::GetRoomState` (server `/state`, pretty JSON sorted by type and key),
  `SendCustomEvent` (timeline or state, content must be a JSON object), `GetAccountData` (known
  global/room types present in the store), `GetAccountDataEntry` (any type; global read from the
  server), `SetAccountData`; `RoomsError::InvalidContent`. `/devtools` (in /help and autocomplete)
  opens a room-scoped dialog: room id with Copy; explore room state (types with counts → keys → JSON,
  Copy, Edit prefills the send form), send custom timeline/state event, explore room and global
  account data (JSON, Edit → save, look up any type). Escape and Back go one level up; navigation
  waits while a request is pending. Gaps: account data lists only known types (no endpoint lists
  them all); no Developer tools entry in room menus (Element shows one in developer mode); no
  servers-in-room, notifications, widgets, settings or crypto tools; Escape typed in the content
  editor goes back and drops the form (iced's text_editor does not capture Escape); unreadable
  state events are omitted.
- [x] **F63 High-contrast theme** (5.14); Element custom theme JSON import only if W10's theme
  model (10.14) does not already cover it (reuse it, don't fork it).
  Done: high contrast was already built by W5 (Compound `light_hc`/`dark_hc`, Appearance switch);
  ticked in 5.14. Element custom theme JSON (`name`, `is_dark`, `colors`, `compound`) imports in
  Settings → Themes beside our JSON and CSS (`theme/custom/element.rs`): `is_dark` true/false seeds
  the 310 primitive colours of the dark/light base (aliases keep following), then legacy `colors`
  mapped best-effort (accent, primary, warning, timeline and sidebar colours), then `compound`
  `--cpd-*` tokens; unknown tokens counted like the CSS import; the converted JSON is capped.
  Gaps: `fonts` and `username-colors`/`avatar-background-colors` ignored; compound keys apply in
  key order (no order-preserving JSON map), only matters for duplicate keys; semantic aliases that
  differ between light and dark (action gradient stops) follow the app's base, not `is_dark`;
  `source_url` not kept, so no re-download.
- [x] **F64 Misc screens** (6.15 minus rageshake): welcome/home page, About (version, licence,
  links), feedback link; then the open gaps of 6.7 right panel and 6.10c media dialogs.
  Done: home page greets with the own avatar (initial) and "Welcome <name>" (localpart, else brand),
  fed from the app's own profile; Help & About gains links (source, report an issue, keyboard
  shortcuts tab), AGPL licence, Advanced homeserver URL; user menu gains Feedback (dialog: issue
  tracker link, "Send debug logs" → rageshake when bug reports are configured) and Sign out (there
  was no UI sign-out): confirm when key backup is on, Element's lost-messages warning otherwise
  ("Set up key backup" → Settings Encryption), busy guard, error or core stop gives the buttons back.
  Pinned messages in the right panel open the room at the event. 6.7 and 6.10c ticked in W6 (stale
  text fixed; map tiles are W10 M5). Gaps: no identity server line (not in the contract), no access
  token or clear cache in Help; avatars are initials (the ui loads no own avatar image); the warning
  variant has no separate Cancel button (dialog footer holds two; X and Escape cancel) and its
  sign-out button is not red; sign-out strings are ours (Element has no matching keys).
- [x] **F65 Small gaps**: edit-history diff view; poll end accepted only from the poll creator or a
  moderator; QR code in Share room.
  F65a done (core): a poll end counts only from the poll creator or a user who can redact others'
  events: one check per ended poll on the producer's own tasks (server relations, all pages, capped
  at 20; undecryptable ends refused), verdicts kept per list; a refused end restarts the list so the
  poll shows open; votes/end commands and the poll history use the same rule; errors keep the SDK
  view and retry. Gaps: the SDK drops votes dated after the first end even when that end is refused;
  moderator = current power levels; the history walk ignores undecryptable ends.
  F65a fix round 2: walk stops at the first counting end, pages of 100, 20 s timeout, an aborted check
  restarts the list. Gap: a poll with more than 20 pages (2000+ votes) keeps the SDK view (SDK drops the
  end sender; a server filter on m.poll.end would miss ends in encrypted rooms).
  Fix round 3 (final review of 63ec98b found no high issue): too-many-pages is not re-walked, drop-triggered
  restarts capped at 3 per poll (aborts count too: 3 teardown aborts mid-read freeze the shown verdict).
  F65b done (ui): QR code (iced qr_code, cell 4) under the link in Share room; edit history shows a word
  diff (LCS, 500-word cap, line breaks kept) of each plain version against the previous one: inserts
  green and underlined, deletes red and struck. Gaps: versions with formatting are not diffed (they keep
  their formatting); the dump cannot see the QR or the diff spans (tests use has_qr and word_diff).
- [x] **F66 Rich text composer** (5.7) on the `wysiwyg` crate; Markdown mode stays the default.
  F66a done (ui, not wired): widgets/composer/rich.rs, `RichModel` over wysiwyg `ComposerModel<String>`
  (byte offsets; Utf16String is not importable without a widestring dep), display text + style ranges from
  the model HTML, `sync_text(old,new)` -> text/styles/caret, formatting toggles, action states, message_html.
  Notes: plan/sdk-notes/wysiwyg.md. Left (F66b): wire into screens/composer (toggle beside the Markdown
  format bar; label "w11-composer-mode-rich-text" is taken by the Markdown bar), render styles in the
  editor fork, send as TextFormat::Html (core sanitises, strips body, lists m.mentions: no contract change),
  drafts, edit/reply, gallery, tools/e2e.
  F66b done: editor paints styles, widget rich mode (RichAction, rich_html), screen toggle + rich toolbar,
  send as Html, drafts (html), edit, gallery rich_* fixtures; tools/e2e OK. Gaps: link creation (URL prompt),
  mentions/pills in rich mode (RichModel has no insert_mention), no SVG icons for 8 toolbar buttons (text glyphs).
- [x] **F67 QR login and dehydrated devices** (1.12 per MSC4108 as the SDK supports it; 4.13
  behind a setting).
  F67a done (core): SessionCmd::{LoginQrGenerate,LoginQrScan,QrLoginCheckCode}, SessionEvt::QrLoginProgress, session/qr_login.rs;
  notes plan/sdk-notes/qrlogin.md. NOT verified live: testing/ Synapse lacks MSC4108 rendezvous config (needs W9), MAS device_code
  metadata unverified. F67c done (core grant: GrantQrScan/GrantQrGenerate/GrantQrCheckCode/GrantQrContinue, qr_grant.rs; e2e qr_login_new_device_generates_existing_scans
  covers QR exchange + check code up to MAS approval, then cancels). GAP: approval + B's LoggedIn not verified: SDK 0.19.1 sets the new
  device's user_code only after the existing device confirms, while MAS /link (no verification_uri_complete seen) asks for it. Follow-ups: PendingLogins
  duplicate request ids; QrGrantDone does not check the same account after re-login.
  F67b-1 done (login screen "Sign in with QR code": show QR, check code, approval, cancel; gallery qr_* fixtures). Gaps: scan flow
  (ShowCheckCode) and camera; check-code field not auto-focused (needs a Task from auth on_event).
  GAP (manual): approval and the new device's LoggedIn need a manual try between two real devices.
  F67b-2 done (Settings > Sessions "Link new device": QR, check code, approval page, done; gallery sessions_link_*). Gaps: scan flow/camera,
  check-code focus, residual core race (CancelLogin dispatched before the grant task's first line: runtime spawns each command; W9 runtime.rs).
  F67d done: setting feature_dehydrated_devices (device, default off, Labs switch + status line); core crypto/dehydration.rs starts it after
  recover/enable/change_key (key in hand), deletes it when the setting goes off; single-flight per client; e2e
  recovery::dehydrated_device_is_created_after_recovery_key_entry passes on Synapse (msc3814). Gaps: no launch-time start (SDK needs the key to
  build a SecretStore; rotation only runs while the client lives after a key entry); failed/offline delete is not retried (device keeps receiving
  keys); SDK start() swallows rehydration failures then replaces the device (queued keys may be lost, reported as Failed, see sdk-notes/crypto.md);
  Labs status line only while the dialog is open (no query command); UI part of F67d not separately reviewed.
  Gap (accepted by W9): runtime.rs spawns each command in its own task, so an early CancelLogin can be lost (QR grant/login); grants time out.
- [x] **QA pass** (Em's manual test of the real app, then a gallery review against Element).
  Done (Em's list): recovery status on a new device of a set-up account (c7a4458) and reset path with
  Element's warning + "Forgot recovery key?" (9892f61); settings button centred (dadcf4e); timestamp place
  reserved, no hover shift (0537aff); hover bar in an overlay at its own size (b15874f, widgets/overhang.rs);
  thread summary card with latest reply (9d3855f, api ThreadSummary.latest); Later on crypto banners
  (1d38cd6); bundled fonts registered in the app, Twemoji reactions (7946538, 5de5dba); selectable error
  text with Copy (de28689, cd9e039).
  Done (review): modal body scrolls, buttons stack, no label wrap; toggle/radio/destructive contrast on dark
  (0d24e46); timeline + room list alignment (fcec021); dialog rows, thread header (225758b); settings rows,
  phone numbers section, 88 px avatar (c20a5dd).
  Gaps: space bar (Home tile 40 px vs 32 px space tiles, badges cover the letter, top badge clipped) — a
  first fix was reverted, needs a design pass; settings tabs Desktop/Keyboard/Labs/Features have no icon (no
  fitting SVG in assets; labels already aligned); right panel header (64 px, secondary colour) still differs
  from the thread header; room header name is clipped, not ellipsised (iced 0.14 has no ellipsis); error
  Copy button is mouse-only, no "Copied" feedback; modal body max height is fixed (360 px); 👌 reaction
  still monochrome in a shot (glyph check pending); message_dialogs source/forward and verification look
  unpadded in the gallery only (rendered without their modal: not checked in the app); identity reset's
  last step is the MAS browser approval (manual).
- [x] **UX pass 2** (Em's 14 items + full audit against the new bar `plan/W11-ux-checklist.md`).
  Tooling: gallery `--size WxH` (real window shots), hover drawn under a scripted pointer, animations shot
  settled, page `app` = the real composed app (fixtures default, right_panel, settings, glass, oled,
  tokyo-night) with the window size passed in. Audit by sub-agents per area; ledger in the W9 notes folder.
  Done (Em's list): settings dialogs 90 % x 80 % of the window (4783c0f, double scroll 12d966a); Copied
  feedback, shared copy_button (2dece69); banner clears after recovery/reset: core signs this device,
  re-queries own keys, nudges the status watcher (2e6a530, e2e asserts Verified); room list header like
  Element: search Ctrl K, space title (a256031); reaction pills 24 px Element colours (b79f85e); reaction
  picker is a popover (8da86f3, da2112e); tooltips hidden while menus open, bell toggles notifications over
  a thread, index-off links to Settings (a256031); room info rows centred (5e8f6a1); glass: panes share the
  canvas fill, theme alpha kept (6a068c2, fd58ebf); From image: never stuck disabled, notes, step logs
  (8a7c83d, 2b64607); space bar + under the spaces, lane layout, badges on the corner (904b8ff, 96b8097);
  motion: dialogs/menus/toasts slide in, scrim fades, row hovers fade (a9a3af8).
  Done (audit): virtual list + all scroll areas have a scrollbar gutter (f1c5c31, cc3dd9f, 7b0e2e4); dialog
  spinners and disabled-reason hints (5aec3d8); confirms for destructive bulk actions (f7c3688); settings
  switches right-aligned, padding, loading spinners (bec946a); composer box (daa156d); chips one row +
  chevron, panel headers unified (8784dc8); polls, icons, invite header, notification rows, member
  actions, SSO labels (561f52c); header lock + ellipsis widget (5a0f1ba, 884573e); right panel scroll,
  Desktop/Keyboard/Features icons (1909ca0).
  Gaps: From image root cause not reproduced (logs now show the failing step: needs Em's retry);
  reduced motion exists in widgets::motion but no setting drives it; emoji picker is tab-based, not
  Element's continuous list; composer box has no focus ring; a room name too long for the header hides
  the lock; at 1024 px with the right panel open the timeline is ~300 px (Element collapses the room
  list); icon-only buttons cannot be targeted by gallery scripts (no hover shots of them); attach menu
  items have no icons (no poll/location glyph).
- [ ] **UX pass 3** (Em's 11 items + audits 3a/3b in the W9 notes folder; checklist gained §5.4-5.5, §6).
  Done (Em's list): composer emoji picker is a popover at its button, closes outside, tabs/tones keep
  the reaction picker open (a1bd3cb); GIF picker popover (63b3e62); thread replies: core finds them in
  thread timelines (6431df0), threads get react/reply/edit/remove/pin (0301964); pin + unpin (0301964,
  bc33d72); recovery key: RecoveredUnverified when the device stays unsigned, UI says so and offers reset
  (5857692, 821815c; e2e recovery green); avatars show pictures everywhere incl. own after a change
  (fb9d715, 78390a4); lightbox thumbnail + spinner, GIFs play on hover or with autoplay (2f0facd); format
  bar on selection, Ctrl+B/I, Escape cancels reply/edit (bc33d72).
  Done (audit): preferences wired: big emoji, developer tools entry, surround with, code line numbers,
  scroll on send, NSFW filter; stickers switch removed (D4, W9 OK) (5176259); emoticon auto-replace
  and review fixes (3c335cc); inline video autoplay, code language detection, profile check before
  invite (eadc22f); long code collapse, pill avatars (initials), current-profiles hidden (e3e775b);
  /invite profile check, warning only on not-found, edit banner Save/Cancel, pending-attachments
  notice, pending redactions dimmed, receipt names on hover, voice download (fa1e194, i18n 6b9167f);
  chat effects + slash commands (3bfe87e). All 16 unread preferences are now wired or hidden.
  Queue (audits): 3a — remove confirm without reason; thin message context menu (quote, share); video
  without poster falls back to the file row; lightbox rotate/forward. 3b — room settings Save always enabled;
  room info Invite below Report; no Export chat; no Invite in People; sessions without a Verify action;
  room name "D…" at 1024x700 with the panel open; notifications panel without mark-all-read/settings
  link; member detail without copy user ID; Sign in disabled without hint; phone numbers read-only;
  room row menu without pin/move to space.
  Gaps: avatar sites without an mxc in their data (read receipts, reaction senders, summaries); GIF
  "on screen" includes the list overscan; no "GIF" badge on paused images; an emoticon typed right
  before Enter-to-send is sent as text (replacement runs on space/line break only); an avatar whose
  cache file keeps reading empty is asked again on every want; USE_ONLY_CURRENT_PROFILES is hidden
  (W9 OK): matrix-sdk-ui builds sender profiles from the current member store and keeps no per-event
  historical profile, so "off" cannot show the name at send time (bring it back if the SDK adds it);
  chat effect commands send the emoji as text (core cannot send custom msgtypes like
  nic.custom.confetti); reduced motion has no producer (no setting sets motion::reduced_motion);
  effects ignore Element's isUnread gate, hearts are circles, no gallery page, /help and autocomplete
  do not list the effect commands; pill avatars are initials (pills carry no mxc); collapsed code
  height (4 lines) not checked against Element's SCSS; /invite NotFound while another overlay is open
  shows a toast instead of the warning dialog; a blurred video revealed by a click starts on the next
  scroll.
