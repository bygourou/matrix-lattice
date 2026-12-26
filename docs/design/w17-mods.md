# W17 mods — designs (Lattice 1.1.0)

Checklist: plan/W17-features.md. Written from the W17 planner audit (2026-12-24). Lanes read the section of their item
plus § Foundation and § Decisions; anything not settled here is the lane's call, reported in its final report.

## Decisions (lead, 2026-12-24; the PO asked to apply the recommendations)
- Folders/labels: local only in v1 (extras store). Matrix room tags `u.*` sync = later option.
- App lock: app-wide (all accounts), lives in Settings › Security (device setting, not a FeatureId); forgotten
  passcode = "Sign out of all accounts" (wipes local data); OS biometrics = v2.
- Translate: explicit click only, no auto-translate in v1; providers LibreTranslate, DeepL, OpenAI-compatible
  (covers local Ollama/llama.cpp). No default endpoint.
- Search filters: a filtered search is local-index only (zero server load); unfiltered search unchanged.
- Reminders: this device only. User notes: lane 11-people decides storage per its brief (account data with an
  explicit "not encrypted" hint and a device-only option) — revisit if the PO prefers local by default.
- Playback speed: keep the pitch (WSOLA time-stretch, no new dependency) if the lane can do it cleanly; else ship
  plain resampling and report.
- Room tabs: a plain click replaces the current tab (browser-like); middle/Ctrl-click opens a new tab. Back/forward
  history ships first as its own item (17.14) and works with tabs off.

## Foundation — why (audit of today's cost)
One mod today touches 25–30 files / 35–48 edit sites. Conflict hot spots every lane edits:
1. core-api/src/extras.rs FeatureId enum + ALL[_;N] + key() + default_enabled(), plus exhaustive matches
   feature_name/feature_description (ui-extras settings.rs) and the ordinal test (core features.rs): 4 lockstep edits.
2. ExtrasCmd (60 variants) / ExtrasEvt (23), one 60-arm dispatch match (core/src/extras/mod.rs).
3. push_at_login (11-tuple of 13 mod groups) and the logout reset list (features.rs): forgetting the logout entry
   leaks the previous account's state to the next one — most fragile spot.
4. One numbered migration list (store.rs, PRAGMA user_version): two lanes adding "migration 16" clash silently.
   A generic settings(key,value) table already exists (migration 8) but is underused.
5. UI extras State (80 fields), Message (52), update.rs (52 arms), events.rs manual routing/reset, SettingsPage arms.
6. ui/src/extensions/w10.rs (654 lines) holds every registry entry; intents.rs sync_* per mod.
7. All mod strings in one w10.ftl (en + fr); fr already misses w10-gif-key-save / w10-gif-key-cancel.
8. Each gallery page writes its own fake core (~100 lines). No scaffold, no docs/rules/mods.md.
9. Third-party HTTP is never mocked in tests.
Reusable: registries message_menu, composer_buttons, tile_overlays, room_list_sections, settings_tabs
(ui-kit/src/model/extensions.rs); ModChoice (choices.rs); keyring per-account secrets (gif.rs); reqwest ClientSlot
with proxy/caps/allow-list (gif.rs); persisted timer loop (mute.rs timed mutes: sleep ≤60 s, resume at login);
PresenceController idle tracking (ui/src/presence.rs); streamer masking (ui-kit widgets/streamer.rs); iced canvas;
`image` (core only); pbkdf2 + sha2 (platform).
Foundation tasks 17.0.1–17.0.9: see the plan lines. Rules: don't rewrite existing mods beyond the 3 proof
migrations (text_replace, choices, gif); scaffold (Python, new files only) prints the lines to paste.

## 17.5 Message reminders (M)
Toggle "Message reminders — Get notified about a message at a time you choose." Sub-settings: presets (in 1 h,
this evening 18:00, tomorrow 09:00, custom), notify even if the room is open.
Message menu "Remind me…" → time picker → toast. "Reminders" page next to Saved messages (open/change/cancel).
Due: desktop notification "Reminder: <sender>: <preview>", click opens the room at the event.
Storage: per-mod table reminders(id, room, event, sender, preview, due_ms, created_ms) in the encrypted extras store.
Scheduling: mute.rs pattern (sleep min(next, 60 s), resume at login, inject `now` in tests). App closed → nothing
fires; at next start overdue ones fire once as "(missed at 14:00)". Each account's core runs its own loop.
Needed: notification click carries an optional event id (platform notifications/mod.rs, HostEvent::OpenRoom,
navigation.rs) routed through open_event. New ExtrasEvt ReminderDue → app send_notification (streamer/app-lock masking).
Redacted target: drop the preview when due.

## 17.6 Translate (M/L)
Toggle "Translate messages — Translate messages and drafts with a translation service you choose. Nothing is sent
until you click Translate." Sub-settings: provider, endpoint URL, API key (keyring `<user>/mod-translate-key`),
target language (default UI language), menu entry, composer button.
Provider { kind: LibreTranslate | DeepL | OpenAiCompatible, base_url, model }. HTTPS required unless loopback/LAN.
Message menu "Translate" sends that body (plain text) → shown under the original "Translated by <host> · Show
original". Composer "Translate draft" → preview Replace/Cancel. One-time confirmation per endpoint and on first use in
an encrypted room ("decrypted text will be sent to <host>"). Cache in memory only (event_id, target), cleared at logout.
Core extras/translate.rs: TranslateCmd {GetSettings, SetSettings, SetKey, Translate{request,text,source,target}} →
TranslateEvt {Settings, Translation{request,text,detected_source}}, via the 17.0.7 HTTP helper. 5000 chars, 20 s,
one in flight per message. LLM: system prompt "output only the translation", strip quotes.
Tests: wiremock per provider (shape, 401/429/5xx), refusal unconfigured, HTTPS rule, nothing sent before confirmation.
Needs a security review in-lane (first mod sending decrypted content off-device).

## 17.8 Search filters, local index only (M)
Toggle "Search filters — Filter search with from:, in:, has:, before: and after:."
Index facts (matrix-sdk-search 0.20.1 schema.rs): body (TEXT, not stored), sender (STRING raw), date (indexed,
fast, seconds), event_id; one index per room; no msgtype field; tantivy QueryParser on the raw string.
from:@u:server|me → +sender:"…" (display names resolved locally from joined members; ambiguous → picker).
before:/after: (YYYY-MM-DD or RFC 3339, UTC) → +date:[A TO B}. in:#room|this → restrict the per-room indexes
searched (repeat = OR). has:image|file|video|audio|link → post-filter on loaded hits (resolve.rs loads events),
bounded to 5 internal pages per user page, then "search further?".
Any filter present → local only, skip the server half of merge.rs, note "Filters search this device's index".
Parser `SearchFilters` in core-api/src/search.rs (unknown operators stay words); SearchCmd::Search gains
`filters` (#[serde(default)]); search/local.rs keeps quoting user words and appends its own clauses. UI chips +
autocomplete in ui-screens-misc/src/search. Index covers ≤2000 back-filled events per room (crawler.rs): show
"Index covers since <date>". Spike first: prove +sender:"@a:b" (colon) and +date ranges parse and match.
Test "no /search request when filters" (mock expects 0 calls).

## 17.10 Room folders & labels (L)
Toggle "Room folders & labels — Group rooms into your own folders and tag them with labels." Sub-settings: folder
editor (name, emoji, order), show as chips or in the space bar, collapse empty folders.
Label = name on many rooms. Folder = {id, name, emoji, order, include rooms, include_labels, rules {dms, unread,
space}, exclude}; a room can be in several. Folders are an extra filter after the space scope, shown as chips after
built-in sections (room_list_sections) or pseudo-spaces in the space bar. Sections/Pinned/Hidden unchanged.
Core: RoomListQuery.folder: Option<FolderId>; rooms/filters.rs closure over a room-id set computed in extras and
published like hidden rooms (set_folder_rooms). One ListDiff stream, unchanged transport. Local storage (decision).
Folder unread badges computed in the UI from member rooms. Room menu "Add to folder / Labels…", drag to folder.

## 17.11 Image editor before send (L)
Toggle "Image editor — Crop, rotate, draw on and redact images before sending." Sub-settings: open automatically for
pasted screenshots, default redaction (solid box / pixelate).
"Edit" on an image chip in the composer attachments (JPEG/PNG/WebP stills). v1 tools: crop (free/ratios), rotate
90°, flip, solid redaction box, pixelate box, pen (3 sizes, editor palette), rectangle, arrow, undo/redo. Text = v2.
Ops list as plain data (core-api/src/extras/image_edit.rs); UI ui-extras/src/extras/image_editor/ shows a downscaled
texture + canvas overlay; export ImageEditCmd::Render{request, bytes, ops} in core on a blocking thread: EXIF
orientation first, imageops + small raster helpers, re-encode (PNG→PNG else JPEG q90) without metadata (strips EXIF/
GPS). Edited bytes replace the attachment before send_attachments (submit.rs). Warn blur is weak. Cap 40 MP.
Editor palette colours: define as tokens or whitelist the file for the colour-literal rule.

## 17.12 App lock (L)
In Settings › Security (decision). Passcode set/change; lock after idle 1/5/15/60/never; lock when minimised or hidden
to tray; lock at start; hide notification content while locked (default on).
Verifier pbkdf2-hmac-sha256, random salt, ≥600k iterations, in the keyring (`app-lock-verifier`), verified in platform
behind a small port; app-global device setting (core/src/settings/store.rs device map).
Locked: app view = lock screen only (no lists/names/avatars, overlays dropped), keyboard to the lock screen, sync/
E2EE/calls keep running, notifications masked (streamer::notification), notification clicks/deep links queued until
unlock, title stays APP_NAME, clipboard copy disabled. Triggers: idle (PresenceController.last_activity), hide to tray,
minimise (add tracking), start, manual shortcut + tray item; never auto-lock during a call. Exponential delay after
5 failures. Forgot = sign out all accounts. Description says: a privacy screen, not disk encryption.

## 17.13 Room tabs (L) and 17.14 back/forward history (S/M)
Keep one live room screen (App.room unchanged). Tab = {room, anchor, scroll hint}; switching = open_room with the
anchor (core keeps 3 timelines warm). History: per-account stack Vec<NavEntry{room, event}> fed by one funnel
navigation::go(target, how) used by every open path (open_room, open_selected_room, open_event, search hit,
notification, permalink); Alt+←/→ and mouse back/forward via the keymap; works with tabs off (17.14 first).
Tabs UI: strip above the room pane (shell::Panes tabs), plain click replaces the current tab, middle/Ctrl-click new
tab, Ctrl+W, Ctrl+Tab, Ctrl+1…9, room list "Open in new tab"; max tabs 10; restore at start; parked per account Slot.
Risk: the funnel touches every open path and the "open room is read" / pending_open logic.

## Wave-1 items (lanes started from briefs, summary only)
17.1 Split long messages, 17.2 Custom /commands, 17.3 User notes, 17.4 Playback speed, 17.7 Code link previews
(must follow the URL-preview setting; off in encrypted rooms unless enabled there; GitHub 60 req/h unauthenticated →
cache + token bucket, generic preview on 403/429), 17.9 Custom notification sounds (OS notification sent silent, file
played in-app; respect notify mode, mute, app lock; 2 s debounce; may bypass OS Do Not Disturb — check or document).
SDK points to verify, not guess: send-queue ordering of consecutive sends (17.1); room tag API (later labels sync).

## 17.15 Theme editor for everyone (L)
Asked by Em for 1.1.0: "a user friendly way to tweak the themes". Today only user themes can be edited, as rows of
token names and hex codes; bundled themes cannot. No one should need to know what a token is.

**Finding it.** Settings › Appearance, next to the theme choice: "Customise colours". It turns the Custom themes feature on
if it is off (say so) and opens the editor on the look in use. Themes page: every theme has "Customise"; on a bundled
theme it makes an editable copy ("My Tokyo Night"), the original stays.

**The editor.** Whole app follows live while editing; Cancel puts back what was there; undo and "Reset" per control.
- Colours, in plain words, each a swatch opening a picker: Background, Text, Accent (buttons, selected items), Links.
  Everything else (borders, hover, secondary text, panels) is derived from them.
- Sliders: contrast between panels; panel transparency (only with a background picture or gradient).
- Background: none, gradient (two colours), picture (existing image import, blur).
- Presets: a row of ready-made accent colours, and "Colours from a picture".
- Readability: when text on its background is under 4.5:1, a warning with "Fix it" (moves the text colour the least
  needed). Saving stays allowed.
- Way out of an unreadable look: the editor's own controls keep readable colours whatever the draft is; closing the
  editor or the app without saving never keeps the draft.
- "Advanced": today's token rows, for the few who want them.
- Share: "Export" (file) and "Copy", next to the existing imports. A picture is not in the file: say so.

**Model.** `CustomTheme` gains `recipe: Option<Recipe>` (serde default): the choices above. Saving writes the recipe AND
the token overrides generated from it, so `apply`, the stack (D11), import and older versions are unchanged. The
derivation extends the palette code of `theme/custom/image.rs` (one function for both), pure and tested. A theme without
a recipe (bundled, imported) gets its starting values read from its resolved tokens; its other explicit overrides are
kept until the user changes the control that owns them. A manual token (Advanced) always wins over the derived one.
Picker: `ui-kit/src/widgets/colour_picker.rs` (saturation/brightness square, hue bar, hex field, arrow keys), no new
dependency. Colour literals stay out of the UI code: presets are theme data.

**Tests.** Recipe -> tokens gives readable text (light, dark, extreme seeds); cancel/close/account switch restore the look;
copy of a bundled theme looks identical before any change; old theme JSON still loads; export then import is the same.
Gallery fixtures for editor, picker, warning, narrow window, light and dark. No jank when dragging (coalesce per frame,
save only on Save).
