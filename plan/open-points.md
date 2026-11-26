# Open points and backlog (W9, 2026-11-26)

Main includes: W10 mods 6.1 to 6.11, W11 UX pass 3 (3a, 3b batch 1, batch 2 lanes: lightbox rotate icons,
streamer masking, narrow room header), W8 up to 8.2a + 8.3-A, W12 splits (app.rs, composer, extras, room, spaces).

## Next dispatch candidates
1. W8 8.2b camera/video: WIP committed unreviewed on `ws/w8-calls` (`7a2690e`, worktree `~/Desktop/lattice-w8`);
   review, finish, merge. Then 8.3-B E2EE, 8.4 call UI, 8.5/8.6.
2. W11: Notifications panel (decided: build it; `screens/notifications` is an empty stub). Batch 2 leftovers:
   header "D…" at 1024x700 with the right panel open (recheck at runtime; narrow-width call buttons now hide
   below 440 px), room row pin/move-to-space (`room_list/context_menu.rs`), chat export (scope undecided).
3. W12 next splits (largest ui files): `right_panel/mod.rs`, `room/tiles/mod.rs`, `room/actions.rs`,
   `dialogs/start_dm.rs`, `extras/themes.rs`. Core files over 2.5k lines (`timeline/registry.rs`, `timeline/poll.rs`,
   `extras/store.rs`) are candidates too.
4. Close the 6.7b leftovers (composer pills, gallery variants), then bigger items (multi-account, chat export).

## Decisions needed from Em
- Scheduled send (client-side, only fires while the app runs?).
- Chat export scope; APP_URL; GStreamer codec licensing; live-location warning wording; minisign-verify before an update channel.

## Known gaps
- Calls: no call UI before 8.4; a muted room still rings; ring after a gappy sync ends only at expiry (<= 120 s); laptop sleep > 20 s drops membership. 8.2a: NS/AEC/AGC always on (livekit 0.10 desktop has no software toggle, no setting); audio device choice in memory only; device `None` mid-call keeps the current device; listing devices outside a call opens the ADM; participant change detection untested (feature-gated, needs a LiveKit seam).
- Chat effects send plain emoji (core cannot send custom msgtypes); no reduced-motion setting; effect commands missing from autocomplete (in /help since `5001be8`).
- Quote in rich mode inserts plain "> " text (no blockquote helper).
- `widgets/autocomplete/view.rs` imports `screens::extras::streamer` (widget depending on a screen module); move the helper to a neutral module as was done for `message_ref.rs`.
- `USE_ONLY_CURRENT_PROFILES` is hidden: matrix-sdk-ui rebuilds sender profiles from the current member store, so "historical profiles" cannot be shown.
- Labs holds only developer switches.
- 6.7b streamer mode: composer mention pills still show names (the editor draws the buffer text; masking needs a display-only substitute, the buffer is what gets sent). Topic, spaces explore, forward, roles banned rows and bridges are masked (privileged rows in roles not confirmed); no gallery variant for them yet. Room-list filter chips and search/mod.rs show no names, nothing to mask.
- 6.11 previews never run against a real server; `!opaque` v12 room ids may show unavailable.
- Several UI-thread operations (text replace, anonymise uploads).
- French strings for new keys unreviewed by a native speaker.

- 10.7 User status (MSC4426): blocked, needs the SDK feature `unstable-msc4426` (off until the MSC is stable); automatic call status also needs call state. Nothing built.
- Layouts (6.2): reactions, replies, threads not visually reviewed in IRC and bubble; state rows keep the grouped indent; streamer test covers names not avatars; blur untested in the new layouts; group layout not pixel-compared with the pre-6.2 build.
- Link previews (6.11): timeout and retry run on the next flush (no tick); a Failed card is retried once after 60 s.
- Mark all as read (6.9): per-room 30 s timeout untested. Mute for a time (6.8): gallery has no room-menu entries. Ghost mode (6.3): a request-less Features push during a pending toggle can flap presence once.

## Risks
- Flaky gallery test: room_tiles::state_shows_the_room_events still fails ~1 run in 4 in parallel (summary row drawn 1px high, 'Alice created and configured the room.' missing); passes single-threaded. Rendering tests are serialised (`harness::serial()`, 7d73ba8) and the streamer leak is fixed, so suspect animation timing (Instant::now when no frame arrived): try reduced motion during gallery renders.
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
- **Live location** (3.11): core sends beacons (`timeline/location.rs` `send_beacon`, `14d28f7`), UI in `room/live_share.rs`; not tested against a real server.
- **Release** (9.8): no tag yet; `.github/workflows/release.yml` is installed. Needs changelog, version bump, signing secrets, a dry run on a branch.
- **Parity audit** (9.7): go through the element-web settings tabs and features once M3 items land.
- **Encrypted-file secret store** uses PBKDF2-HMAC-SHA256 + ChaCha20-Poly1305, not argon2 (deliberate deviation).
- **Process:** merge train, contract arbitration (`plan/contract-requests/README.md`; open: `w8-1` camera port) and harness upkeep are continuous W9 duties.

## Small follow-ups from the harness switch
- Sessions tab Verify opens the account-wide flow (`Entry::VerifyDevice`), so on another device's row the button does not target that device. Either show it only where it makes sense or add a device-targeted entry (core has no per-device request).
