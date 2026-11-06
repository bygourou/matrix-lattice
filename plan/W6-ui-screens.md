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
  Deviation: default server hard-coded `matrix.org` (no config.json reader yet); soft-logout re-auth is password-only (contract has only `ReauthPassword`); "Continue with {name}" concatenates two t! strings (t! takes no arguments yet).
- [x] **6.2 App shell** (M1) — 3-pane layout: space bar | room list | room view |
  right panel (collapsible, resizable splitters, width persisted), top-level banners
  (offline, verify session, set up recovery), toasts. No quick-settings menu: the
  settings gear opens the Settings dialog directly. Space bar renders W0.7 slots.
  W9 note (W2): the first rooms command emits one `SyncState(Idle)` even before sync ran,
  and `SyncStatus::Offline` is never emitted yet: don't show the offline banner on Idle.
  Deviation: offline banner on `Offline` and `Error{..}`; right-panel toggle sits in the space bar until the room header (6.4a); settings/verification overlays show the still-empty 6.12a/6.6 screens; splitters are mouse-only.
- [x] **6.3a Room list** (M1) — header (filter chips, sort menu, compose menu), rows
  (avatar, name, preview, time, badges, context menu actions), invites section,
  keyboard navigation.
  - [x] 6.3a1 rows, list, selection (click, Alt+↑/↓), load-more. Invites come first by core sort (no separate section); times are UTC (ui has no time-zone dep).
  - [x] 6.3a2 header (filter chips incl. Invites, sort menu, compose menu), row context menu (+ W0.7 room_menu).
    Deviation: W0.7 room_menu entries not hosted (menu items are data, the registry returns Elements; raised with W9); compose entries are intents the app logs until 6.10a; only joined rooms get a context menu.
- [x] **6.3b Quick switcher** (M1) — Ctrl+K "spotlight": rooms, people, public rooms.
  Lives in screens/dialogs/quick_switcher.rs. Deviation: no member count on public rooms and no field label (t! args / a11y).
- [x] **6.4a Room view frame** (M1) — header (avatar, name, topic, e2e shield, call
  buttons, info), timeline container (virtualised list), jump-to-bottom/unread, typing
  indicator, drag & drop upload, invite preview / join screen for non-joined rooms.
  Deviation: no topic (contract request w6-1); shield = lock when encrypted (no identity trust yet); call buttons disabled; dropped files and Reply/Edit are intents the app logs until 6.5a/6.5b; right-panel toggle moved from the space bar to the header.
- [ ] **6.4b1 Event tiles: messages** (M1) — text, emote, notice, image, file tiles,
  sender grouping, date separators, read marker.
  W9 note (D22, W3): media arrives as `MediaEvt::Fetched{path}` (unencrypted) or
  `FetchedBytes{bytes}` (encrypted, in memory only): handle both. Fetch bytes only for
  images/thumbnails; files go through `MediaCmd::SaveTo` (save dialog), never fetched whole.
- [x] **6.4b2 Event tiles: state & UTD** (M1) — state events with grouped membership
  summary, UTD tiles with reason, redacted tiles (+ W0.7 tile overlays).
  Deviation: UTD shows the core's reason string (typed reason: contract request w6-2); membership targets by user id (w6-3); tiles/message.rs is a placeholder for 6.4b1; overlays of hidden rows in a collapsed group are not drawn.
- [x] **6.4c1 Tile actions** (M1) — hover action bar, context menu (+ W0.7 entries).
  Deviation: W0.7 message_menu entries not hosted (same gap as room_menu); no emoji picker (3 quick reactions); options trigger is a locally styled button (W5 widget gap).
- [ ] **6.4c2 Tile decorations** (M1) — reactions row, reply preview, edited marker,
  send status, read receipt avatars, shields.
- [ ] **6.5a Composer area** (M1) — reply/edit banner, composer widget, send button,
  emoji button, composer buttons from W0.7.
- [ ] **6.5b Composer extras** (M2) — attach menu (file, poll, location, voice),
  formatting toggle, autocomplete, upload confirm dialog with progress.
- [x] **6.6 Verification & recovery dialogs** (M1) — verify this device (other device /
  recovery key), SAS emoji screen, incoming verification toast, set up / change / reset
  recovery, show recovery key with copy/save to file.
  Deviation: no save to file (no file dialog in ui); no QR; toast has Verify only (W5 toast has one action slot; declining = ignoring); emoji names untranslated; static "Working…" text; SAS glare rule is an approximation (start_sent).
- [ ] **6.7 Right panel: room info** (M2) — summary, people list (filter, invite),
  member info (verify, DM, ignore, kick/ban/power), files list, pinned messages,
  threads list, search results, extensions placeholder.
- [ ] **6.8 Thread view** (M2) — thread panel with own timeline + composer.
- [ ] **6.9 Spaces UI** (M2) — space bar (icons, nesting, drag reorder, context menu),
  space home (hierarchy explore), create space wizard, space settings.
- [ ] **6.10a Dialogs: rooms & people** (M2) — create room, start DM / invite (user
  search), room directory/explore, share room/link.
- [ ] **6.10b Dialogs: message** (M2) — forward message, report, view source, edit
  history, leave room confirm.
- [ ] **6.10c Dialogs: media & rich** (M2) — image lightbox, poll create, location picker
  (static map tiles from OSM-compatible server configured like element's
  `map_style_url`).
- [ ] **6.11a Room settings: shell + General, Security & Privacy, Advanced** (M2) —
  dialog shell with tabs; Advanced = room ID, version, upgrade.
- [ ] **6.11b Room settings: Roles & Permissions, Notifications, Bridges** (M2) — Voice &
  Video tab comes with M4.
- [ ] **6.12a User settings: shell + Account, Appearance, Preferences, Keyboard,
  Sidebar** (M2) — dialog shell with tabs (extension tabs from W0.7 appended).
- [ ] **6.12b User settings: Notifications, Security & Privacy, Encryption, Sessions**
  (M2/M3) — Security & Privacy = ignored users, key export/import, search index.
- [ ] **6.12c User settings: Voice & Video, Labs, Help & About, Desktop** (M2/M3) —
  Labs includes developer toggles (view source, hidden events); Help & About = version,
  clear cache, submit debug logs, font attributions (i18n key `w5-emoji-attribution`:
  Twemoji art is CC-BY 4.0, D23); Desktop = start minimised, autostart, close to tray,
  spellcheck languages, hardware accel, menu bar visibility.
- [ ] **6.13 Notifications panel & unread nav** (M2) — Alt+Shift+↓ next unread,
  mentions/keywords list.
- [ ] **6.14 Search UI** (M2) — room search bar + results with context, all-rooms
  toggle, index-building state.
- [ ] **6.15 Misc** (M3) — welcome/home page, about/feedback, rageshake submit dialog,
  "what's new", deactivate account & sessions manager screens, QR login screens.
