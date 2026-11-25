# W10 — Native "mods" (features from elements-modding)

Owns `crates/core/src/extras/`, `crates/core/src/api/extras.rs`, `crates/ui/src/screens/extras/`.
Reference (behaviour only, never port the DOM code): `~/Desktop/allowed/Tools/elements-modding/patches/<id>/index.js`.

Each mod is a **native feature behind a toggle** (off by default, like the mods), listed in
a "Features" settings tab. No runtime plugin system, no CSS, no JS.

W10 never edits W6 screen files: it plugs into the **extension points** from W0.7 (room
context menu, message context menu, space-bar slots, settings tabs, composer buttons,
composer decorations, room-list sections, timeline tile overlays). A missing hook →
`plan/contract-requests/`.

Storage: one `extras.sqlite` per account in the data dir, encrypted with its own
passphrase from the keyring (D18; it holds message plaintext). Local only, never synced
(same as the mods); account-data sync is a possible later option, not in scope.

Each task lists what it **Needs** (10.1 can start once W7.3 is merged, the rest
mostly after the M1 merge); don't brief it before
those are merged. Storage uses `rusqlite` + SQLCipher (D18).

- [x] **10.1 Extras store + feature registry** (M2) — `extras.sqlite` (migrations,
  per-account), `FeatureId` enum, enabled set persisted, `ExtrasCmd`/`ExtrasEvt` in
  `api/extras.rs`. Done: unit tests for store open/migrate/encrypt and toggle round-trip.
  Needs: W7.3 (keyring).
  Store at `<data>/extras/<hex user>/extras.sqlite`, keyring `<user>/extras-passphrase`; `ui/screens/extras` got the app hooks stub (init, on_event, take_outbox, take_intents, Intent) for W9.
- [x] **10.2 Features settings tab** (M2) — replaces the "Modding" tab: list of features
  with name, description, toggle; applies live (no restart). Gallery page.
  Needs: 10.1, 5.3b, 6.12a.
  One `settings_tabs` entry (`w10.features`) with its own sub-pages; temporary `pub const State` shim until W9 rewrites 4 test call sites.
- [x] **10.3 Hide room** (M2) — "Hide room" in room context menu; hidden **by room ID**
  (the mod matches by name, a bug); filtered out of the room list and space views;
  "Hidden rooms" settings tab with unhide.
  Needs: 10.1, 2.2, 6.3a.
  Filtered in core (`CoreCtx::hidden_rooms` watch, rooms/filters + space_hierarchy, W9-granted); invites/knocks never hidden; name resolved by core.
- [x] **10.4 Pin rooms** (M2) — pin/unpin in room context menu; pinned rooms as avatar
  buttons in the space bar below the spaces, with unread/highlight badge, ordered as
  pinned, click opens the room. Independent of the Matrix `m.favourite` tag.
  Needs: 10.1, 6.2, 6.3a.
  Core pushes live summaries (`ExtrasEvt::PinnedRooms`, watcher on room-info notable updates); only joined rooms listed (a left room stays stored); initials only, like spaces; a failed pin/unpin is silent (list refetched).
- [x] **10.5 Room list sections** (M2) — settings tab to show/hide each filter section
  (Unreads, People, Rooms, Mentions, Invites) + a **Latest** section: all joined rooms and
  DMs sorted by last activity, newest first. Uses W2.3 filters, adds no network call.
  Needs: 2.3, 6.3a.
  Per w10-1 (W10 now owns room_list/{mod,header}.rs, extensions/mod.rs): the list is flat, so Latest is a chip = filter All + sort Activity + no text (selected in that state); a hidden chip stays shown while it is the active filter; Favourites/Low priority chips are kept (the mod hid them).
- [x] **10.6 Status control** (M2) — right-click own avatar → Online / Away / Busy /
  Offline / Automatic. Forced mode is sent with `set_presence` and on every sync, and
  overrides the idle logic of W7.17 (idle reports go through this controller). Busy =
  presence `unavailable` + `status_msg` "Busy" (works on every server); use MSC3026
  `org.matrix.msc3026.busy` instead only when the server advertises it. Others show us
  as Busy if their `status_msg` is "Busy". Presence dot on own avatar (red for Busy).
  Persist mode. (The mod's Busy path is broken: `BUSY` is never defined.)
  Needs: 1.14, 7.17, 6.2.
  Mode stored in extras.sqlite (v8 settings); the choices and the dot are in the user menu (left click: there is no right-click host); a forced mode is resent on every change (Away and Busy differ only by status_msg), switching it off or Automatic gives the presence back to the idle logic. Gaps: MSC3026 busy is not used (Busy is always status_msg), and Busy for other users is not shown (member tiles have no presence).
- [ ] **10.7 User status (MSC4426)** (M2) — emoji + text status shown in user menu and
  member tiles, editor in settings, automatic 📞 status while in a call (W8). Works even
  if the server does not advertise `org.matrix.msc4429` (that is the point of the mod).
  Needs: 1.14, 6.12a.
  BLOCKED (W9, 2026-11-17): needs the SDK feature `unstable-msc4426`, which W9 will not enable until the MSC is stable; the automatic 📞 status also needs call state (calls are off). Nothing built.
- [x] **10.8 Message logger** (M2) — store plaintext (body + formatted body, sender, ts)
  of every decrypted `m.room.message` seen, cap 2000 entries / 5000 chars per body
  (configurable); on `m.room.redaction` of a known event, the redacted tile shows the
  original text in red with a dismiss button (dismiss → normal "Message deleted").
  Detection on redaction events, not on rendering. Clear-log button.
  Data flow: core `extras::logger` listens to `ctx.taps()` (W3.20), stores bodies,
  emits `ExtrasEvt::Deleted{event_id, original}`; `ui/src/extensions/w10.rs` registers a
  timeline tile overlay that shows it from `ExtrasState` (W0.7 signature).
  Needs: 10.1, 3.20, 6.4b2.
  Store v9 `logged_messages`; limits in a "Message logger" settings page (100..=20000, applied on Enter/Apply), two-step Clear log. Taps carry their account (w10-5) and the logger drops any tap not of the store owner. Edits update the original's text; deleted-not-dismissed rows are never trimmed. Feature off: nothing stored or shown, the log is kept. Plain text only (formatted body stored, not rendered); sender shown as user ID; W6's grey "Message deleted" stays above the red overlay (not hideable from an overlay).
- [x] **10.9 Save message** (M2) — "Save" in message context menu; snapshot (room, event
  ID, sender name/avatar, ts, body from event content, formatted body); "Saved messages"
  button in the space bar opens a page newest first, text search on sender/room/body,
  jump to event, remove.
  Needs: 10.1, 3.1, 6.4c1.
  Page is a modal (`Overlay::Extras`, w10-2) sorted by save time like the mod; only m.text/m.notice/m.emote saved (edits, media, undecrypted refused); plain column, not the virtual list.
- [x] **10.10a Message subscriptions: engine** (M2) — subscription = (source room,
  word, look-back days, default 7); dedup on room + lowercased word. Match:
  case-insensitive substring on body of `m.room.message` (use the edited text for
  `m.replace`; skip redacted). Backfill from the event cache + local search index (W4.11) so
  encrypted rooms work, live matches from the sync stream. Port `test.js` cases.
  Needs: 10.1, 3.20, 4.11b.
  Store v10; live from the owner's taps while the feature is on; backfill (at add, login, feature on, after a lagged tap stream) from the event cache and the local index (index = whole-word candidates, loaded from the cache only, then the substring rule). Edits count only when the original is known and from the same sender, filed under the original with its sender and time; a redacted edit restores the original's text. One context-free lowercase fold on both sides. "New" = arrived on this device after the last view. Words are redacted in Debug (`SubscriptionWord`). Untested end to end: the backfill against a real event cache.
- [x] **10.10b Message subscriptions: UI** (M2) — one space-bar button per subscription
  (initial letter + count of new matches); view newest first with sender, room, time,
  body, jump to event; settings tab to add/remove.
  Needs: 10.10a, 6.2.
  Added from the room menu ("Subscribe to a word…": extras has no room list for the mod's dropdown); at most 8 space-bar buttons (new first), "+N" opens the Subscriptions settings page, whose rows open each subscription; matches page is a plain column (core keeps 500 per subscription); badge caps at the widget's 999+.
- [x] **10.11a GIF picker: search UI** (M2) — composer button → popover: provider
  dropdown (Giphy `api.giphy.com/v1/gifs/search`, Klipy `api.klipy.com/v2/search`),
  search with debounce, grid of animated previews, favourites, last provider
  remembered, API keys in keyring (gear in header).
  Needs: 5.10, 5.3c.
  Picker is the extras dialog (w10-2/w10-3), not an anchored popover; core does HTTPS itself (own reqwest client), refuses while the feature is off, previews only from giphy.com/klipy.com hosts; keys user-entered (no embedded key), `Secret` redacts them in Debug; no debounce in the mod, 300 ms here.
- [x] **10.11b GIF picker: send** (M2) — download → upload → `m.image` with `info`
  (mimetype, w, h, size) + thumbnail.
  Needs: 10.11a, 3.7.
  Core downloads the full image (allowed hosts only, 20 MiB, 120 s) and the UI attaches it to the main composer like a pasted file; Send then goes through 3.7 (info, thumbnail, reply mode). No GIF button in threads (SendAttachment has no thread). A superseded download is not cancelled, its answer is ignored.
- [x] **10.12 Autocorrect (LanguageTool)** (M2) — POST `{server}/v2/check` (text,
  language or `auto`, username/apiKey), debounce 500 ms, 3–20 000 chars; matches as
  composer decorations (red = spelling, blue = grammar) via W5.6 decoration API; click →
  suggestions / Ignore word / Disable rule (persisted). Settings tab: enabled, server URL
  (default `http://127.0.0.1:8091`), language, credentials (keyring), disable native
  spellcheck (W7.11). Port `autocorrect/test.js` cases.
  Needs: 5.6c, 7.3, 7.11.
  Per w10-4 (composer/mod.rs additions only): external decorations (red spelling, blue grammar) and popover (up to 5 replacements, Ignore word, Disable rule), checked 500 ms after the last edit per composer (main and thread); encrypted rooms checked too (Em: "Always, like mod"). http only to a loopback server (never through a proxy), https otherwise, no redirects; API key in the keyring only; text, key, URL and username redacted in Debug. "Turn off the system spell checker" is a composer flag, the device setting is untouched.
- [x] **10.13a Theme engine: model** (M2) — code in `ui/src/theme/custom/`; a theme =
  token overrides (Compound token
  names, e.g. `cpd-color-gray-100`) applied on the W5.2 `Tokens` value + optional
  background image + `glass` / `blurred_background` flags; themes stack in order.
  Import from file/URL/paste; **CSS** imported best-effort by extracting `--cpd-*`
  declarations. The 3 bundled themes (oled, tokyo-night, vibrant-glass) converted by
  hand into `crates/ui/assets/themes/`, vibrant-glass background bundled (no Unsplash).
  Needs: 5.2.
  JSON is our theme format (no toml dep); vibrant-glass background is a bundled gradient (no image fetched); URL import comes with 10.13b (core HTTP).
- [x] **10.13b Theme engine: settings tab** (M2) — list, enable, reorder, rename, edit,
  delete; say in the UI that non-token CSS is ignored.
  Needs: 10.13a, 6.12a.
  Stack stored per account (store v12; bundled rows hold only order and state); import from file, https URL (core fetch, 1 MiB) or paste (single line: no multi-line widget in ui::widgets), with the count of unknown tokens; Edit is a token list editor, not raw JSON; bundled themes cannot be edited, renamed or deleted. `extras.themed()` caches the stacked tokens (identity while off); glass = 0.85 alpha on canvas/subtle backgrounds, and the gradient shows through those only (the shell panes are W6's). File backgrounds are not drawn yet (the ui has no data dir; 10.14).
- [x] **10.14 Theme from image** (M3) — port `theme/image-theme.js`: downscale to 160 px,
  skip alpha < 128, median-cut up to 12 boxes, light if mean luma > 125, 14 grey steps
  (reversed for light), accent = most vivid colour; generate the same token set
  (grays, theme bg, accent bg, green remapped to accent, blue 900/1100, action primary,
  on-solid text, mention highlight). Background: downscale to 1600 px, stored as a file
  next to the theme (not inline), pre-blurred on CPU for "blurred background" since iced
  has no backdrop blur. Unit tests on fixed images.
  Needs: 10.13a.
  Palette in ui/theme/custom/image.rs (port of image-theme.js, 40 tokens incl. yellow-200 for the mention highlight; alpha premultiplied, so transparent edges add no dark colours); decoding capped at 16384 px and 256 MiB. The background (1600 px JPEG, blur baked in when chosen, composited on the theme background) is stored by the core under <data>/extras/<user>/themes/ (0700 dir, 0600 file, atomic write, symlinks refused) and drawn behind the shell; image themes are glass so it shows through. One image at a time.

Not ported (design choices, nothing to build):
- **No quick settings**: W6 never builds a quick-settings menu; the gear opens Settings.
- **Hidden features**: Element labs flags don't exist here. What they unlocked is either
  built normally (QR login 1.12, developer mode / view source 3.15, hidden events) or
  10.7. Developer toggles go in the Labs tab of 6.12.

## Wave 3: media and platform

W10 took over the media and platform parity items (W9, 2026-11-19). W9 ticks the original
W3/W5/W6/W7 items when it merges. System packages: `tools/install-deps` (D28).

- [x] **M1 Voice messages** (7.9 audio I/O, 3.12, 6.5b Voice) — record with cpal → opus/ogg +
  waveform, send as `org.matrix.msc3245.voice`, voice tile with waveform playback, attach-menu Voice.
  Needs: libasound2-dev, libopus-dev (`audio` feature).
  M1a codec done: `platform::audio` (own Ogg Opus writer/reader, libopus encode/decode, symphonia for other formats, 100-value waveform, 30 min cap). Checked with `tools/check -p platform --features audio`.
  M1b recorder/player done: `audio::stream` traits (Recorder/Recording, Player/Playback, Memory impls) and `audio::cpal_io` (one thread per stream, selected device by id else default, f32/i16/u16). cpal paths compiled but never run here (no audio device in the sandbox).
  M1c core done: `MessageKind::Voice(VoiceInfo{file, duration_ms, waveform})` for m.audio with msc3245; `TimelineCmd::SendVoice` sends "Voice message.ogg" with `AttachmentInfo::Voice` (msc3245 + msc1767 audio). M1d: voice tile (`widgets/media/voice_tile.rs`, 40 bars, play/pause, click-to-seek) and the composer recording bar (attach-menu Voice, timer, level, Cancel/Send). M1e: Host `start_recording`/`play_audio` (app `audio.rs`, devices from settings per call) and app.rs wiring (100 ms tick, SendVoice with the reply target, fetch then play, stale answers dropped by generation; room change cancels the recording and stops playback, logout drops everything). Gaps: nothing ran on a real microphone/speaker (no device here); no voice in threads (thread tiles don't play, thread composer can't record); the reply banner stays after a voice reply; a failed voice download is only logged; no mic button in the composer (attach menu only); no global playback bar; `audio` default in app is W9's (D28).
- [x] **M2 In-app video and audio player** (5.10b, `video` feature, GStreamer) — inline video tiles,
  lightbox playback, audio file tiles (M1 audio path where sensible).
  Needs: GStreamer dev packages.
  Done: M2c audio file tiles (`widgets/media/audio_tile.rs`, M1 player); M2a `widgets/media/video_player` (playbin → appsink RGBA, appsrc for in-memory bytes so encrypted video never touches disk; same API without the feature); M2b video tile click → full-window `VideoView` overlay (fetch, player opened off the UI thread, autoplay, controls, Save, Close; stale opens dropped). Ignored smoke test plays a real clip from file and memory (`LATTICE_VIDEO_SMOKE`). Gaps: videos play in the overlay, not inline in the timeline; no fullscreen/volume slider (mute only); no keyboard seek; thread tiles open the overlay but audio/voice in threads don't play; video without a poster still shows a file row; mute is a text button (no icon).
- [x] **M3 Rageshake** (7.12, 6.15 rageshake dialog) — collect logs + metadata, upload to the
  configured `bug_report_endpoint_url` (no default endpoint), dialog from Help & About.
  Done: `platform::rageshake` (newest logs ≤ 20 MiB, tail-trimmed, sent as `logs-NNNN.log`; Element multipart fields text/app/version/user_agent/os/arch/user_id/device_id; https or loopback http only, no redirects, user proxy); `config.json` is now read from the config dir (only `bug_report_endpoint_url` used); Help & About "Bug reporting" section only when an endpoint is set; dialog `ui::screens::dialogs::rageshake` (issue link + notes, Sending/Sent/Failed, stale answers dropped by ticket). Gaps: the dialog replaces Settings (one overlay at a time; Element stacks it); notes are single-line (no multi-line field); no "Download logs"; the server's rejection codes (disallowed app, recovery key…) show as the HTTP status only; 120 s timeout for the whole upload; logs are plain, not gzipped.
- [x] **M4 Proxy** (7.15 gaps) — SOCKS and the OS proxy on macOS/Windows (reqwest `socks`,
  `system-proxy`); extras HTTP clients already honour the custom proxy.
  Done: `check_proxy_url` accepts socks5/socks5h (Matrix, extras and rageshake clients share it); with no custom proxy reqwest reads the macOS/Windows system settings, env vars elsewhere. Gaps: system proxy not tested here (Linux only reads env vars); PAC files are not supported by reqwest.
- [x] **M5 Location rest** (3.11) — device geolocation per OS (GeoClue over zbus on Linux), map
  image with attribution and a configurable tile URL, live location (beacons) if the SDK has it.
  Done: M5a `platform::geolocation` (GeoClue2 over zbus, tested on a fake bus only) + Host `current_position`; M5b core `MediaCmd::MapTile` (proxy, https, 1 MiB, image types, 64-tile cache) and config.json `map_tile_url` + `map_attribution` → 256×256 zoom-16 tile with pin and attribution in location tiles, no default server; M5d-core live share/stop/beacon commands + `MessageKind::LiveLocation`; M5c share dialog Drop a Pin / My current location / My live location (15 min, 1 h, 8 h; starts only after core confirms); M5d-ui beacons every 30 s (first one at once, one position ask at a time), "You are sharing your live location — Stop" bar, live tiles (header, latest position, Live until / ended / loading). Beacons stop on Stop, expiry, NotLive, our leave, leaving/kick/ban seen in the room list, logout and account change; positions are never logged. Gaps: manual check: Use my location on a real device (GeoClue never ran here); macOS (CoreLocation) and Windows (Geolocator) answer Unsupported and are uncompiled here; Flatpak needs the location portal or GeoClue system-bus access (M7); Element's `map_style_url` (MapLibre vector style) is not rendered, only a raster XYZ server; one tile, no pan/zoom; live shares don't resume beacons after an app restart (the share stays live on the server until its timeout); no live location list in the right panel; no live sharing in threads; the live privacy note is Element's wording verbatim: wording to review with Em before release.
- [x] **M6 Auto-update** (7.13, `updater` feature) — signed manifest check/download/install, off
  until a manifest URL is configured; never for distro packages or Flatpak.
  Done: M6a `platform::updater` (cargo-packager-updater manifest format, fetched by our client: user proxy, https only, 1 MiB cap; minisign-verified download then install; off under Flatpak, Snap, `LATTICE_PACKAGED_BY_DISTRO` builds and Linux without AppImage; real-signature install test on loopback). M6b Help & About Updates section + sticky toast "Restart to update", check at shell start and hourly, one check at a time. M6c config.json `update_manifest_url` + `update_pubkey` (else build-time `LATTICE_UPDATE_PUBKEY`); the new version is started after shutdown and after the single-instance guard is dropped. Gaps: the download uses the crate's blocking client (env proxies only, no size cap beyond a 15 min timeout, default redirects); the manifest is unsigned (a compromised manifest host can offer an older signed build as newer); no download progress in the UI; the crate's macOS install fails on an app path containing `'`; macOS/Windows branches not compiled here; `updater` not yet default in app (W9).
- [x] **M7 Packaging** (7.14 Flatpak, D28) — Flatpak manifest with portals, bundling notes for the
  Windows and macOS installers (GStreamer), so end users install nothing.
  Done: M7a Flatpak (cfb9488). M7b: `packaging/gstreamer.json` (1.28.9 + sha256 pins), `overlay/{linux,windows,macos}.json` (`--features updater`, D29; Windows `resources`; macOS `frameworks` + relocated binary), `tools/{install,stage}_gstreamer.py`, `apply_overlay.py`, `check_bundle.py`; release.yml (tags/dispatch only) wired for all three jobs; window app id (`iced::Settings.id = brand::APP_ID`) + `StartupWMClass` in both desktop entries; 5 new tests. Gaps (nothing built or run on Windows/macOS): cargo-packager glob/`target` and absolute `frameworks` semantics, Windows installer silent switches and install dir, macOS framework relocation + nested-dylib signing/notarisation, full unfiltered runtime (installer size, codec licensing), Windows unsigned, no `.gitignore` entry for `packaging/stage/` (W9), metainfo `url homepage` left out until Em confirms `brand::APP_URL`, `tools/install-deps` Windows/macOS branches need W9's edit (diff sent), Flatpak gaps as in the README.

## Wave 6: client-side mods

Em's wishlist after comparing Lattice with other chat clients and Vencord/BetterDiscord/AyuGram plugins.
Each mod is a toggle in the Features tab (10.1/10.2 registry), off by default, local data in
`extras.sqlite`, never synced (D8); 1, 2 and 9 are Element parity, not mods. Strings in English + French
(`docs/rules/ui.md`, `python3 tools/import_element_i18n.py`), a gallery fixture per new UI, `tools/check`
per crate. No new dependency.

- [x] **6.1 Mark as unread** — room context menu "Mark as unread" / "Mark as read" with the
  `m.marked_unread` room account data (MSC2867); the room list shows the room as unread.
  Already built in 6.3a2 (menu entry, `RoomsCmd` set_unread_flag in `rooms/actions.rs`, `RoomSummary.marked_unread`, room-list fixture); nothing to add.
- [x] **6.2 Message layouts** — Appearance tab: Modern (current), IRC, Message bubbles; stored
  like Element's `layout` setting (reference: `IRCLayout` / bubble CSS, docs/reference-map.md).
  Not a mod (always available). Account setting `layout` = `group` (default) | `irc` | `bubble` (anything else = group), read by the Appearance tab with `SettingsCmd::GetAll` and written at Account level; `MessageLayout` in `display_prefs.rs`, reaches the timeline through `DisplayPrefs`. `tiles/message.rs` `view` dispatches: group (unchanged tree), IRC (time always shown, 14px avatar, name right-aligned in an 80px column, sender on every row), bubble (rounded bubbles, others left with avatar and name on the first of a run, own right, ~70% width, row capped at 1200px). Threads follow through the shared tiles. Strings `w10-layout-*`. Gaps: label is "IRC" (Element: "IRC (experimental)"); state rows keep the grouped indent in IRC and bubble; bubble timestamps and reactions/replies/edits not visually reviewed in IRC/bubble; group layout not pixel-compared with the previous build (existing gallery tests pass); streamer test covers names, not avatars; blur not tested in the new layouts; French unreviewed.
- [x] **6.3 Ghost mode** — quick toggle + Features entry: no read receipts (private ones instead),
  no typing notifications, presence offline/unavailable; reuse Element's settings where they exist.
  Hides only, never spoofs.
  UI-only: `ghost_adjusted` prefs (receipts private, no typing) fan out from `push_display_prefs`; presence forced Offline in `applied_presence()` (StatusMode never written); toggle in the avatar menu (`GhostMenu`). Fail closed: until the features are first read, receipts are private and typing off; a failed refetch keeps the last known value. Contract change (W9-approved): `RoomsCmd::SetUnread` gained `private: bool`, the room list sets it from the effective prefs (room-list "Mark as read" no longer reads the account setting in core). Gaps: a request-less Features push during a pending toggle can flap presence once; nothing checked visually.
- [x] **6.4 Clean URLs** — strip known tracking query parameters (utm_*, fbclid, gclid, si,
  igshid…) from links in outgoing messages (small built-in list).
  Pure fn in `ui/screens/extras/text_mods.rs` (the composer folder only grants composer/mod.rs), applied in the composer's `submit` for text, replies, threads and edits, not for HTML (rich text) and never for matrix.to; `si` is removed only on YouTube/Spotify hosts (and subdomains).
- [x] **6.5 Anonymise uploads** — random file names on upload, EXIF/metadata stripped from
  JPEG/PNG (`image` crate already in the workspace).
  Lossless chunk/segment filtering in `ui/screens/extras/upload_mods.rs` instead of the `image` crate (no re-encode, ICC and APNG kept); JPEG keeps a minimal Exif with only Orientation (2..=8) so photos stay upright; data after PNG IEND dropped; malformed files are sent unchanged (metadata kept) but still renamed. Runs on the UI thread in `send_attachments` (one copy of the file; accepted for now). Random names come from std `RandomState` (no rand dep).
- [x] **6.6 Blur media** — images/videos blurred until clicked; setting: everywhere / non-DM
  rooms only / off; reuse the blurhash path.
  Feature `blur-media` + the new generic `ModChoice` store (`ExtrasCmd::GetChoices/SetChoice`, `choice.<key>` in the settings table; later mods reuse it) for the scope; page "Blur media" in settings. Tiles show the 32×32 blurhash placeholder (neutral block when none) with "Click to show"; images, videos (with poster) and stickers; URL-preview cards draw no picture while blur is on; reveals are per session and reset when blur is turned on again. Gaps: videos without a poster stay a file row; the Files panel still offers Save on blurred images; the blurhash frame was not checked visually.
- [x] **6.7 Streamer mode** — blur names, avatars, notification previews and room list previews
  while on (manual toggle).
  Feature `streamer-mode` + avatar-menu toggle. No blur in iced, so names become "••••••", previews "Hidden", avatars a neutral disc (process-wide flag in `widgets/avatar.rs`; also hides the user's own avatar in the menu/settings); OS notifications become "••••••" / "New message". Masked: room list rows and header, room header, typing line, timeline sender lines and reply quotes, thread cards, invites, quick switcher, start DM, explore rooms, room preview, right-panel title/files, saved messages, subscriptions. Fails closed like ghost mode: masked until the features are first read (a failed read keeps the last known value). Gaps (files outside W10's grants): right-panel members/people/threads/pinned/notifications pages, composer reply banner and autocomplete rows, search results, spaces bar tooltips, forward dialog, room settings roles list; message bodies in the open room are never masked.
- [x] **6.8 Mute for a time** — room menu "Mute for 1 h / 8 h / 24 h / until I turn it back on";
  previous notification mode restored when time is up (stored in `extras.sqlite`, re-armed at startup).
  Feature `timed-mute`; `ExtrasCmd::MuteRoom/UnmuteRoom` → `ExtrasEvt::TimedMutes`; store v13 `timed_mutes` (absolute until_ms, NULL = until turned back on); one expiry task per account, earliest first, wakes ≤ 60 s (survives suspend/clock jumps), re-armed at login (past-due rows restored then); restores only if the room is still Mute (a mode the user chose meanwhile is kept), gives up after 5 failed restores (row dropped, error emitted). A room already muted gets previous = mute (stays muted afterwards). With the feature off the Unmute entry is hidden but expiry still restores. Gaps: nothing run against a real homeserver (mock server only); the gallery shows no room-menu entries; French wording not reviewed by a native speaker.
- [x] **6.9 Mark all as read** — space context menu and Home menu.
  Not a mod (always available). Contract (W9 granted api/rooms.rs): `RoomsCmd::MarkAllRead { request, scope: SpaceScope, private }` → one `ActionDone` or the first error after all rooms were tried. Core marks joined, non-space, non-hidden, unread rooms of the scope (space descendants; Home = all rooms whatever "Show all rooms" says), 4 at a time, 30 s per room; a room with counts but no known last event fails (no receipt possible); `private` as for SetUnread, and both the spaces state and the room list now default to private receipts until the prefs are pushed (fail closed). UI: first entry of the Home and space menus; a second click while a run is pending is ignored; failure shows an error toast. Errors are typed (`RoomsError::{SpaceUnreadable, Timeout, NoReceiptTarget}`). Gaps: the 30 s timeout is untested; nothing run against a real server.
- [x] **6.7b Streamer mode: remaining leaks** — right-panel people/member/pinned/threads/notifications/summary, composer reply banner and autocomplete rows, search results, spaces-bar labels/tooltips masked. Still unmasked: composer mention pills (the pill text is the editor content), right-panel topic and anything beyond the page title in right_panel/mod.rs, room-list filter chips and search/mod.rs, spaces/explore.rs, message_dialogs/forward.rs, room_settings/roles.rs and bridges.rs (not in W10's grants / not checked).
- [x] **6.10 Text replace** — user-defined replacements (plain or regex) applied to the composer
  text before sending, managed in the mod's settings.
  Feature `text-replace`; store v14 `text_rules`; `ExtrasCmd::Get/Add/Update/Remove/MoveTextRule` → `ExtrasEvt::TextRules` (limits: pattern ≤ 200, replacement ≤ 1000, 100 rules; texts redacted in Debug). Core never compiles regexes: the ui does (`regex` dep added by W9; size and DFA limit 1 MiB, empty-matching patterns refused, output ≤ 64 KiB, rules top to bottom). Applied per text piece before mention-pill links (pill targets never rewritten), not in fenced/inline code (CommonMark backtick runs), not in edits, not for rich text; a rule set that empties the message keeps the text and shows a notice. Gaps: `$1` group syntax is the regex crate's (hint shown in the page); `^`/`$` anchor per segment; compile/replace run on the UI thread (100 rules over 60 KiB asserted < 500 ms in debug only); French strings are unreviewed.
- [x] **6.11 Message link previews** — matrix.to / `matrix:` event links to a room we are in show
  the quoted message inline (fetch via the SDK; E2EE respected; "unable to load" otherwise).
  Feature `message-link-previews`; `TimelineCmd::FetchQuote { into_encrypted, .. }` → `TimelineEvt::Quote` (core `timeline/quote.rs`: joined rooms only, ignored senders and redacted/unreadable events are "unavailable", an event from an encrypted room is refused into an unencrypted one, 30 s request timeout). UI: `extras/event_links.rs` finds links (fragment stripped, v12 ids, plain-text `matrix:` links), `room/tiles/quote_card.rs` caches per link (8 asks per flush, visible rows first, hard cap, oldest evicted; a Failed card is retried once after 60 s while shown). Gaps: timeout/retry are evaluated on the next flush or answer (no tick); no Lagged hook; core may refuse v12 `!opaque` ids (card shows unavailable); no screenshot of the new states; French strings unreviewed; nothing run against a real server.
