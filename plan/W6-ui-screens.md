# W6 — UI screens

Owns `crates/ui/src/screens/*` (one sub-folder per screen). Uses only `core::api`
types and W5 widgets. Every menu, settings tab list, composer button row and tile renderer also queries
the W0.7 extension registries (W10 plugs in there). Each screen: build against
gallery fixtures first, then wire
`Command`s/`Event`s. Missing contract items → `plan/contract-requests/`.
Reference (in `reference/element-web/`, see `docs/reference-map.md`): `apps/web/src/components/structures/`, `apps/web/src/components/views/`.

Parallel waves: (6.1, 6.2, 6.3a, 6.6) → (6.3b, 6.4a–6.4c2, 6.5a, 6.7, 6.8) → rest.
Needs from W5: every screen 5.1–5.3c; room list 5.4a; 6.4a 5.4b; 6.4b1 5.5a/5.5b, 5.10;
6.5a 5.6a/5.6b; 6.5b 5.8, 5.9; 6.12a 5.11a for the language picker.

- [x] **6.1 Auth screens** (M1) — server picker, login (password/SSO buttons/OIDC
  continue), loading/restore, soft-logout re-auth. M2: registration, forgot password.
  Deviation: default server hard-coded `matrix.org` (no config.json reader yet); soft-logout re-auth is password-only (contract has only `ReauthPassword`).
- [x] **6.2 App shell** (M1) — 3-pane layout: space bar | room list | room view |
  right panel (collapsible, resizable splitters, width persisted), top-level banners
  (offline, verify session, set up recovery), toasts. No quick-settings menu: the
  settings gear opens the Settings dialog directly. Space bar renders W0.7 slots.
  W9 note (W2): the first rooms command emits one `SyncState(Idle)` even before sync ran,
  and `SyncStatus::Offline` is never emitted yet: don't show the offline banner on Idle.
  Deviation: offline banner on `Offline` and `Error{..}`; settings/verification overlays show the still-empty 6.12a/6.6 screens; splitters are mouse-only.
- [x] **6.3a Room list** (M1) — header (filter chips, sort menu, compose menu), rows
  (avatar, name, preview, time, badges, context menu actions), invites section,
  keyboard navigation.
  - [x] 6.3a1 rows, list, selection (click, Alt+↑/↓), load-more. Invites come first by core sort (no separate section). Times are local (widgets::time), 24-hour clock until a setting exists.
  - [x] 6.3a2 header (filter chips incl. Invites, sort menu, compose menu), row context menu (+ W0.7 room_menu).
    Deviation: compose entries are intents the app logs until 6.10a; only joined rooms get a context menu.
- [x] **6.3b Quick switcher** (M1) — Ctrl+K "spotlight": rooms, people, public rooms.
  Lives in screens/dialogs/quick_switcher.rs. Deviation: no member count on public rooms and no field label (t! args / a11y).
- [x] **6.4a Room view frame** (M1) — header (avatar, name, topic, e2e shield, call
  buttons, info), timeline container (virtualised list), jump-to-bottom/unread, typing
  indicator, drag & drop upload, invite preview / join screen for non-joined rooms.
  Deviation: shield = lock when encrypted (no identity trust yet); call buttons disabled; dropped files are an intent the app logs until 6.5b; right-panel toggle moved from the space bar to the header.
- [x] **6.4b1 Event tiles: messages** (M1) — text, emote, notice, image, file tiles,
  sender grouping, date separators, read marker.
  W9 note (D22, W3): media arrives as `MediaEvt::Fetched{path}` (unencrypted) or
  `FetchedBytes{bytes}` (encrypted, in memory only): handle both. Fetch bytes only for
  images/thumbnails; files go through `MediaCmd::SaveTo` (save dialog), never fetched whole.
  Deviation: file download disabled (no save dialog reachable from ui) and no video playback; matrix.to/matrix: links are only logged (no in-app permalink navigation yet); animated images stay on their first frame; avatars are initials (no avatar images yet); every picture of the loaded timeline is fetched, not only visible ones.
- [x] **6.4b2 Event tiles: state & UTD** (M1) — state events with grouped membership
  summary, UTD tiles with reason, redacted tiles (+ W0.7 tile overlays).
  Deviation: overlays of hidden rows in a collapsed group are not drawn.
- [x] **6.4c1 Tile actions** (M1) — hover action bar, context menu (+ W0.7 entries).
  Deviation: no emoji picker (3 quick reactions).
- [x] **6.4c2 Tile decorations** (M1) — reactions row, reply preview, edited marker,
  send status, read receipt avatars, shields.
  Deviation: shield drawn with Icon::Warning (no shield icon), grey shields shown too; reaction tooltips are pointer-only.
- [x] **6.5a Composer area** (M1) — reply/edit banner, composer widget, send button,
  emoji button, composer buttons from W0.7.
  Deviation: emoji button disabled (no picker); send/cancel are text buttons (no send/close icon); attachments and clipboard files are intents the app logs until 6.5b (no clipboard file access in ui); no per-room drafts.
- [ ] **6.5b Composer extras** (M2) — attach menu (file, poll, location, voice),
  formatting toggle, autocomplete, upload confirm dialog with progress.
  Gap (wave 9 audit): attach menu Location and Voice stay disabled (voice is out of scope); files
  go to the composer tray with progress on the local echo instead of Element's confirm dialog.
  Wave 4 (partial): autocomplete (@ members, # joined rooms, : emoji, / only `/me`), emoji picker
  (recents + tone in device settings `composer.emoji_recent`/`composer.emoji_tone`), icon buttons
  (send, emoji, close), dropped files become attachments.
  Wave 5: attach menu (File via `Host::pick_files` → attachments; poll/location/voice disabled; hidden
  in edit and thread mode), attachments sent as `SendAttachment` (reply on the first file only when
  the text is empty), upload progress bar + percent + Cancel on the local echo, file download via
  `Host::save_file` + `MediaCmd::SaveTo` (toast on done/failed). Left: formatting toggle.
  Deviation: no separate upload confirm dialog (the composer's attachment tray is the confirmation);
  attachments are refused in a thread (`SendAttachment` has no thread); no caption (text is sent as
  its own message, like Element).
  Deviation: `#` inserts the room id (RoomSummary has no canonical alias); editing an emote sends
  "/me …" as plain text (`TimelineCmd::Edit` has no kind); icon buttons have tooltips but no
  accessible label (W5 icon_button has none).
- [x] **6.6 Verification & recovery dialogs** (M1) — verify this device (other device /
  recovery key), SAS emoji screen, incoming verification toast, set up / change / reset
  recovery, show recovery key with copy/save to file.
  Deviation: no QR; (wave 5: recovery key "Save" via `Host::save_file`, written 0600 through `Host::write_private_file`, w6-7); emoji names untranslated; static "Working…" text.
- [ ] **6.7 Right panel: room info** (M2) — summary, people list (filter, invite),
  member info (verify, DM, ignore, kick/ban/power), files list, pinned messages,
  threads list, search results, extensions placeholder.
  Gap (wave 9 audit): files, pinned, threads, notifications, polls, ignore and power are done
  (W11); the panel's Invite and Verify intents still end in the "not available yet" toast
  (`app.rs` right-panel intent fallback). Search results live in the room pane, not the panel.
  Wave 4 (partial): summary, people list (filter, Joined then Invited), member info (DM, kick/ban
  gated by power level, never self). Left: files list, pinned, threads list, search results,
  extensions placeholder, ignore/power editing.
  Deviation: Invite and Verify show a "not available yet" toast (dialogs 6.10a / user verification);
  kick/ban have no confirm dialog or reason; the people list is a plain scrollable column (perf debt
  for big rooms).
  Wave 6: pinned messages page (GetPinnedEvents, optimistic Unpin kept in pin order), Extensions
  placeholder page, Settings row (opens 6.11), kick/ban inline confirm with optional reason, power
  level dropdown on a member (our level > theirs, never self, options ≤ ours). Left: ignore, files
  list, threads list (contract request w6-9); search results go to 6.14; people list still not a
  virtual list. No jump to a pinned message (no timeline jump command).
- [x] **6.8 Thread view** (M2) — thread panel with own timeline + composer.
  Wave 5: "N replies" link on roots and "Reply in thread" action open the thread in the right-panel
  slot (`ListKey::Thread` + one `PaginateThread`), second composer in thread mode (`SendThreadText`),
  closes on room switch / sign-out / close button; downloads work from the thread.
  Deviation: no hover actions in the thread panel; no older-reply pagination beyond the list's start
  edge; no files or clipboard images in a thread; the thread composer is not refocused after the
  emoji picker (shared editor id, contract request w6-8). Main timeline still shows thread replies
  (asked W9/W3 to hide them).
- [x] **6.9 Spaces UI** (M2) (done by W11: drag reorder, create space, add/remove children,
  space settings tabs; see W11 F20/F21) — space bar (icons, nesting, drag reorder, context menu),
  space home (hierarchy explore), create space wizard, space settings.
  Wave 6 (6.9a): space bar (Home + joined spaces tree from `parents`, expand/collapse, badges,
  spaces in a parent cycle shown at top level), scope via `SetSpaceScope`, Home menu "Show all
  rooms", space menu Explore / Settings (room settings dialog) / Leave (inline confirm); space home
  in the room pane (`ListKey::SpaceChildren`, Join / View, Load more). Left: drag reorder, create
  space wizard, add/remove children (2.14c contract is ready), space-specific settings tabs.
  Wave 7: hiding "Load more" at the end and an error state for a failed hierarchy wait for
  w6-10 (no end-of-pages signal; the producer's errors carry no request or space).
  Deviation: Load more always shown (the contract has no end marker); a failed hierarchy load
  shows as "no rooms"; bar and explore list are plain columns, not virtual lists.
- [ ] **6.10a Dialogs: rooms & people** (M2) — (wave 9 audit gap: no share room/link dialog;
  invite from the right panel is not wired) create room, start DM / invite (user
  search), room directory/explore, share room/link.
- [ ] **6.10b Dialogs: message** (M2) — (wave 9 audit gap: only the edit history dialog is
  missing; core already loads edit history) forward message, report, view source, edit
  history, leave room confirm.
- [ ] **6.10c Dialogs: media & rich** (M2) — image lightbox, poll create, location picker
  (static map tiles from OSM-compatible server configured like element's
  `map_style_url`).
- [x] **6.11a Room settings: shell + General, Security & Privacy, Advanced** (M2) —
  dialog shell with tabs; Advanced = room ID, version, upgrade.
  Opens from the right panel summary and the space menu (`Overlay::RoomSettings`). Every change is
  optimistic with a per-field undo on error (no re-read: the core reads a stale sync cache).
  Controls are gated by our power level (closed until `Permissions` loads); URL previews are not.
  Deviation: Advanced shows only the room ID (no room version or upgrade in the contract, 2.15);
  extension tabs are one "Extensions" tab with every registry view; room list context menu has no
  Settings entry yet (its intents are 6.10a).
- [x] **6.11b Room settings: Roles & Permissions, Notifications, Bridges** (M2) — Voice &
  Video tab comes with M4.
  Deviation: no banned users list (not in `Permissions`); one defaults change at a time
  (`SetPowerDefaults` writes the whole struct); our own level is not editable at our level;
  Bridges is a static empty state (no `m.bridge` reader until 2.18).
- [x] **6.12a User settings: shell + Account, Appearance, Preferences, Keyboard,
  Sidebar** (M2) — dialog shell with tabs (extension tabs from W0.7 appended).
  Wave 7: shell (screens/user_settings/mod.rs, `Overlay::UserSettings`, 800 px, Extensions tab
  when a User-scope view exists), Account (user ID + copy only), Appearance (theme, high
  contrast, text size 90–150 %; Device keys `theme`/`high_contrast`/`font_scale`, applied
  app-wide by app.rs, follows the OS while "Match system"), Keyboard (static list).
  Left: Preferences, Sidebar; Account profile/password/emails/deactivate wait for w6-11.
  Deviation: no Esc shortcut for dialogs, so the Keyboard tab does not list one.
  Finished in W11: Account (F2), Preferences and Sidebar (F8), Esc row (F10).
- [x] **6.12b User settings: Notifications, Security & Privacy, Encryption, Sessions**
  (M2/M3) — Security & Privacy = ignored users, key export/import, search index.
  Wave 7: Notifications done on the 2.17 contract (defaults for DMs/groups without Mute,
  mention/invite/call rules, keywords, email switches). Optimistic; a failed write re-reads
  the settings and the tab is read-only until the answer. Deviation: email switches only for
  addresses that got notifications since the dialog opened (w6-11 lists every address);
  the default-mode radios stay clickable during the re-read (radio has no disabled state),
  clicks are ignored. Left: Security & Privacy (w6-9 ignore users), Encryption, Sessions.
  Finished in W11: Security & Privacy (F4, F9), Encryption (F6), Sessions (F7); radios disabled
  during the re-read (F10).
- [x] **6.12c User settings: Voice & Video, Labs, Help & About, Desktop** (M2/M3) —
  Labs includes developer toggles (view source, hidden events); Help & About = version,
  clear cache, submit debug logs, font attributions (i18n key `w5-emoji-attribution`:
  Twemoji art is CC-BY 4.0, D23); Desktop = start minimised, autostart, close to tray,
  spellcheck languages, hardware accel, menu bar visibility.
  W11 F10: Labs and Help & About done (no clear cache / debug logs); Voice & Video, Desktop left.
  W11 F39: Desktop done. W11 F40: Voice & Video done (devices only).
- [x] **6.13 Notifications panel & unread nav** (M2) (done by W11: notifications and mentions
  panel, Alt+Shift+↓) — Alt+Shift+↓ next unread,
  mentions/keywords list.
- [x] **6.14 Search UI** (M2) (done by W11: room search bar with context, all-rooms scope,
  index state) — room search bar + results with context, all-rooms
  toggle, index-building state.
- [ ] **6.15 Misc** (M3) — welcome/home page, about/feedback, rageshake submit dialog,
  "what's new", deactivate account & sessions manager screens, QR login screens.
