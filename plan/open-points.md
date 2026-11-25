# Open points (W9, 2026-11-25 pause)

Main includes: W10 wave 6 complete (6.1 to 6.11), W11 UX pass 3 (3a done), W8 up to 8.3-A and 8.1b part 2.
Per-workstream detail lives in the session notes folder (w10-open-points.md, w8-open-points.md, w11-handover.md).

## Next dispatch candidates
1. W8 8.1b part 2: run the haiku-reviewer pass first (committed without review). Then 8.2 media, 8.3-B E2EE, 8.4 call UI, 8.5/8.6.
2. W11 audit 3b batch 1 (room settings Save dirty state, Invite placement in room info and People, Copy user ID, session Verify, login hint, phone removal), then batch 2 (header ellipsis, chat export scope, room row pin/move).
3. W10: wave 6 has no tasks left. Candidates: close the 6.7b unmasked spots, then bigger items (multi-account, chat export).

## Decisions needed from Em
- Notifications panel: build it or remove the entry point (currently an empty stub).
- Scheduled send (client-side, only fires while the app runs?).
- Chat export scope; APP_URL; GStreamer codec licensing; live-location warning wording; minisign-verify before an update channel.

## Known gaps
- Calls: no call UI before 8.4; a muted room still rings; ring after a gappy sync ends only at expiry (<= 120 s); laptop sleep > 20 s drops membership.
- Chat effects send plain emoji (core cannot send custom msgtypes); no reduced-motion setting.
- 6.7b streamer mode: still unmasked composer pills, topic, filter chips, search/mod.rs, spaces/explore.rs, forward.rs, roles.rs, bridges.rs.
- 6.11 previews never run against a real server; `!opaque` v12 room ids may show unavailable.
- Layouts (6.2): reactions, replies, threads not visually reviewed in IRC and bubble.
- Several UI-thread operations (text replace, anonymise uploads).
- French strings for new keys unreviewed by a native speaker.

## Risks
- Flaky gallery tests under load: auth::dark_theme_changes_register_shot_pixels and room_tiles::state_shows_the_room_events (not reproducible alone). Fix idea: serialise all rendering tests or make the streamer flag per render.
- Build cost: calls build 13 min, 3.3 GB peak; two slots, 4 jobs each; exit 137 means lower jobs to 3.
- Worktree git metadata is read-only for W9: each session merges main itself. Auto-gc fails on commit (harmless; run `git -C ~/Desktop/element-rust gc` outside the sandbox).
- Element Call wire format drift: rerun the headless probe after upgrading Element Web.

## Manual tests owed (Em)
Ghost mode; clean URLs; anonymise uploads; blur media; streamer mode (right panel, search, autocomplete, reply banner); mute for a time (restart while muted); mark all as read (ghost on = private receipts); text replace; link previews; message layouts (group/IRC/bubble, live, restart, threads); expand code, pill avatars; chat effects (/confetti etc.); /invite check, edit Save/Cancel, receipts hover, voice download; Quote, lightbox rotate/forward, remove with reason. Calls: after 8.4.
