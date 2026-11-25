# Open points and backlog (W9, 2026-11-25)

Main includes: W10 wave 6 complete (6.1 to 6.11), W11 UX pass 3 (3a done), W8 up to 8.3-A and 8.1b part 2.
Per-workstream detail lives in the session notes folder (w10-open-points.md, w8-open-points.md, w11-handover.md).

## Next dispatch candidates
1. W8 8.1b part 2: run the haiku-reviewer pass first (committed without review). Then 8.2 media, 8.3-B E2EE, 8.4 call UI, 8.5/8.6.
2. W11 audit 3b batch 1 (room settings Save dirty state, Invite placement in room info and People, Copy user ID, session Verify, login hint, phone removal), then batch 2 (header ellipsis, chat export scope, room row pin/move). Pointers:
   - Save dirty: copy the account name pattern (`account.rs` `changed` check + guard in `save_name`) into `room_settings/general.rs` for name and topic.
   - Session Verify: core has only `CryptoCmd::RequestVerification { user: None }` (all own devices), so the button opens `Entry::VerifyDevice`; no per-device request.
   - Phone removal: core `SessionCmd::RemoveThreepid` already maps Msisdn; only the email-only UI in `account.rs` needs generalising.
   - Header "D…" at 1024x700 with the right panel open: recheck at runtime first (`room/header.rs` + `widgets/ellipsis.rs`).
   - Room row pin/move-to-space is in `room_list/context_menu.rs` (W10 area).
3. W10: wave 6 has no tasks left. Candidates: close the 6.7b unmasked spots, then bigger items (multi-account, chat export).

## Decisions needed from Em
- Notifications panel: build it or remove the entry point (currently an empty stub). -> build it
- Scheduled send (client-side, only fires while the app runs?).
- Chat export scope; APP_URL; GStreamer codec licensing; live-location warning wording; minisign-verify before an update channel.

## Known gaps
- Calls: no call UI before 8.4; a muted room still rings; ring after a gappy sync ends only at expiry (<= 120 s); laptop sleep > 20 s drops membership.
- Chat effects send plain emoji (core cannot send custom msgtypes); no reduced-motion setting; effect commands missing from /help and autocomplete.
- Quote in rich mode inserts plain "> " text (no blockquote helper); lightbox rotate buttons are text (no rotate icon); `widgets/media/lightbox.rs` imports `screens::message_dialogs::MessageRef` (widget depending on a screen type).
- `USE_ONLY_CURRENT_PROFILES` is hidden: matrix-sdk-ui rebuilds sender profiles from the current member store, so "historical profiles" cannot be shown.
- Labs holds only developer switches.
- 6.7b streamer mode: still unmasked composer pills, topic, filter chips, search/mod.rs, spaces/explore.rs, forward.rs, roles.rs, bridges.rs.
- 6.11 previews never run against a real server; `!opaque` v12 room ids may show unavailable.
- Layouts (6.2): reactions, replies, threads not visually reviewed in IRC and bubble.
- Several UI-thread operations (text replace, anonymise uploads).
- French strings for new keys unreviewed by a native speaker.

- 10.7 User status (MSC4426): blocked, needs the SDK feature `unstable-msc4426` (off until the MSC is stable); automatic call status also needs call state. Nothing built.
- Layouts (6.2): label is "IRC" not "IRC (experimental)"; state rows keep the grouped indent; streamer test covers names not avatars; blur untested in the new layouts; group layout not pixel-compared with the pre-6.2 build.
- Link previews (6.11): timeout and retry run on the next flush (no tick); a Failed card is retried once after 60 s.
- Mark all as read (6.9): per-room 30 s timeout untested. Mute for a time (6.8): gallery has no room-menu entries. Ghost mode (6.3): a request-less Features push during a pending toggle can flap presence once.

## Risks
- Flaky gallery tests under load: auth::dark_theme_changes_register_shot_pixels and room_tiles::state_shows_the_room_events (not reproducible alone). Fix idea: serialise all rendering tests or make the streamer flag per render.
- Build cost: calls build 13 min, 3.3 GB peak; two slots, 4 jobs each; exit 137 means lower jobs to 3.
- Worktree git metadata is read-only for W9: each session merges main itself. Auto-gc fails on commit (harmless; run `git -C ~/Desktop/element-rust gc` outside the sandbox).
- Element Call wire format drift: rerun the headless probe after upgrading Element Web.
- Feature lane process: one writer at a time on the ui crate (a core-only agent may run alongside if it adds no fields to existing api types); implementers run filtered tests only, the orchestrator runs core/ui/gallery once per batch after merging main (`--features video` when video code changed); after any ftl change run `python3 tools/import_element_i18n.py` and require `--check` exit 0.

## Manual tests owed (Em)
Ghost mode; clean URLs; anonymise uploads; blur media; streamer mode (right panel, search, autocomplete, reply banner); mute for a time (restart while muted); mark all as read (ghost on = private receipts); text replace; link previews; message layouts (group/IRC/bubble, live, restart, threads); expand code, pill avatars; chat effects (/confetti etc.); /invite check, edit Save/Cancel, receipts hover, voice download; Quote, lightbox rotate/forward, remove with reason. Calls: after 8.4.

## Carried over from the retired W0-W9 task files
Audited against the code; everything else in those files was done.
- **Multi-account** (was 1.13, M3): N sessions side by side, `AccountId` in every command and event. Nothing exists yet. Big, cross-layer.
- **Accessibility** (5.13, M3): no accesskit yet, only labels (`widgets/accessible.rs`). See D24/D27.
- **Themes extra** (5.14): still open: compact layout mode and a font family override (high contrast, IRC/bubble layouts, font scale, custom theme JSON are done).
- **Rich text composer** (5.7): toolbar has bold, italics, strikethrough, code, quote, link; lists, code blocks and pills in the toolbar not confirmed.
- **Upload confirm dialog with progress** (6.5b): missing.
- **"What's new" dialog** (6.15): missing.
- **Live location** (3.11): the UI exists, but no core code sends beacons; verify before claiming support.
- **Account tab / Notifications tab**: the Notifications tab still lists `emails_seen` instead of every validated email (`GetThreepids` exists).
- **Release** (9.8): no tag yet; `.github/workflows/release.yml` is installed. Needs changelog, version bump, signing secrets, a dry run on a branch.
- **Parity audit** (9.7): go through the element-web settings tabs and features once M3 items land.
- **Encrypted-file secret store** uses PBKDF2-HMAC-SHA256 + ChaCha20-Poly1305, not argon2 (deliberate deviation).
- **Process:** merge train, contract arbitration (`plan/contract-requests/README.md`, folder is empty between requests) and harness upkeep are continuous W9 duties.

## Docs left to consolidate later
- `plan/ownership.txt` w8 line globs `crates/platform/src/capture/*` and `camera/*`, which do not exist (camera is `src/devices/camera.rs`).

## Small follow-ups from the harness switch
- Gallery flake fix: the patch `gallery-flake-fix.patch` (notes folder) replaces `ACTIVE_TOKENS` with one re-entrant `harness::serial()` lock; it also needs a 3-line change in `crates/gallery/src/pages/reference/server_info.rs` (permission was denied to the agent). Reapply, run `tools/check -p gallery` three times.
- Sessions tab Verify opens the account-wide flow (`Entry::VerifyDevice`), so on another device's row the button does not target that device. Either show it only where it makes sense or add a device-targeted entry (core has no per-device request).
- Missing tests: app-level test for `Intent::CopyUserId` (toast pushed); `copy_link` and `CopyUserId` could share a `copy_text` helper.
- Gallery fixtures for the login sign-in hint (empty, username-only, password-only) and the phone removal flow (ask, removing, failed) are not added yet.
