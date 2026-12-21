# Final release QA wave (2026-12-02): pilot handover

RESUMED 2026-12-04 (Em lifted the pause). Pilot session: opus-implementer started by the lead (session 01a234e3-cfce-7318-9edd-09b7b0c96e6f, report to it with
intercom when done). Worktree /home/guerin/Desktop/lattice-qa2, branch ws/qa2-int (= main f564453f, nothing committed
yet; tester rows are uncommitted edits in plan/live-qa/*.md). Brief: full QA of the release build, fix med/high bugs
on ws/qa2-<n>, merge into ws/qa2-int, re-test live, checks green (core --ship, ui --ship, gallery, platform, app),
plan files updated, report <= 40 lines.

## Files of this wave (outside git, durable)
- /home/guerin/qa-evidence/2026-12-02/tester-common.md: rules for every tester (incl. stack and binary notes).
- /home/guerin/qa-evidence/2026-12-02/lanes.md: lane scopes L1-L9.
- /home/guerin/qa-evidence/2026-12-02/realwin-README.md: real-window harness (headless GNOME Shell, see below).
- Evidence per session under /home/guerin/qa-evidence/2026-12-02/<session>/ and realwin/.

## Incidents (fixed, mention in report)
1. The docker test stack was bind-mounted from the deleted worktree lattice-rel-font (MAS config gone, no new user
   could register). Rebuilt at 07:36 from lattice-qa2/testing (down -v, setup.sh, up, seed: all test accounts wiped).
   The lead is told: re-home the stack before deleting this worktree.
2. `tools/check -p app` overwrote target/debug/lattice with a non-drive build (07:41-07:49): drive starts opened REAL
   windows on Em's desktop (ICED_BACKEND=tiny-skia, Em's real profile, sign-in screen only). Fixed by `tools/drive build`
   (4 s, cargo restores it). RULE: after any `tools/check -p app` in this worktree, run `tools/drive build` at once;
   run the app check only at the very end.
3. Never `pkill -f <pattern>` that appears in your own command line (kills your shell).

## Lanes: state
Done (rows in plan/live-qa, section "Final release QA (2026-12-02)"):
- L1 timeline + threads (q2tl, then q2tm): all ok except F11 SKIP (no unread "New messages" line / "Jump to first
  unread" seen after 32 unread; code has w6-tile-read-marker but no jump bar: check, probably low/parity),
  F14 "image tile has no name/size" = NOT a bug (Element shows images without name), threads F5 BUG(low) removed thread
  reply leaves no placeholder in the thread view. C-13/C-14/C-16 re-tests ok, restart ok.
- L2 composer + mods (q2cp): ok mostly. F8 mention pill without "@" = expected (Element-like, test
  accepting_user_inserts_display_name_pill). F9 low: room autocomplete shows the raw room id as the detail line
  (suggest.rs:118-126, no alias in contract). M3 Saved messages "no Save action": entry exists only in "..." and
  right-click menus when the feature is on (extensions/w10.rs:293-305); re-check live once (not confirmed either way).
  M4 "mod log" = the Message logger feature (Settings > Extensions); tester did not find it, not a bug. M2 GIF SKIP (no key).
- L4 calls + video (q2ca): all ok except F5 BUG(med) 1:1 legacy camera off (fix ws/qa2-1 running), F14 = tester
  mistake (clicked x=1236 in a 700 px window), F16 camera self-ending SKIP (no way to simulate). Ringtone log line is
  drive-host only (release has `audio`).
  VIDEO VERDICT (Lattice<->Lattice, headless Test pattern camera): 1:1 classic video works both ways (self + remote
  picture, camera on again ok; off is F5); group (Element Call/LiveKit) video works on 3 clients (preview, tiles,
  camera off -> avatar, mute, screen share). With Element Web: NOT TESTED yet (lane L9 not started).
- L5 spaces/room list (q2sp): C7/R21 "space invite never reaches the invitee" BUG(med) claimed; C3 no "Add rooms"
  on an empty space. L5b (q2sq) re-checks both with a server-side curl, plus room-settings and the skipped rows: RUNNING.

- L6 user settings + auth + multi-account (q2us, rows in user-settings.md, auth.md, multi-account.md): all ok except
  F9/F10 BUG(med) claimed: spell check finds no dictionary in English (en_US present in /usr/share/hunspell) nor French
  ("No spell check dictionaries are installed"). TRIAGE FIRST: the drive host may lack the `spellcheck` feature or
  look in other dirs (spellcheck/mod.rs:428-441); check against the release build in the real window. F11 low:
  200-char display name, no length limit, wraps over the timeline. SKIP: F13 no "Submit debug logs" (R9), auth F4
  sign-up via browser (harness), F6-F8, multi-account F5 (per-account unread).

- L7 media + polls + location (q2md, rows in media.md, polls.md, location.md): lightbox Save 0-byte re-test CLEARED
  (F6/F7 ok), polls all ok, location ok (no map tile, expiry partial). Claims: F4 "voice messages are not supported
  in this build" on audio play = probably drive host without the `audio` feature (like the ringtone line): confirm
  release has it, then not a bug. F12 BUG(med) LIKELY REAL: Save from the Files panel (room info) writes a 0-byte
  file (2 tries) while the timeline Download is intact -> triage then fix ws/qa2-3. SKIP: video playback progress,
  gif, export chat, multiple-choice polls (as 12-01).

- RW real-window lane (q2rw, plan/live-qa/real-window.md, debug binary: release build was missing at the time):
  W1 startup ok, W2 wgpu hover ok, W7 theme switch ok, W8 maximise->restore ok (partial). W9 tiny-skia card washes
  out ~10 s after launch and stays (= ws/qa2-2 bug). W3-W6 SKIP: harness gap, OIDC sign-in fails with "Couldn't
  access platform storage" because the private GNOME session's Secret Service has no `login` collection (creating
  one needs an interactive prompt). FIX FOR RERUN: before starting gnome-keyring in /tmp/q2gs, pre-create an
  unlocked empty login keyring (or start `gnome-keyring-daemon --unlock` with an empty password piped on stdin),
  then rerun W3-W6 with target/release/lattice. The tester restarted only the private keyring daemon; Em's real
  keyring was not touched. An unanswered CreateCollection prompt may be pending on the private bus: restart the
  private daemon before the rerun.

- L5b (q2sq, rows in spaces.md, room-settings.md, room-list.md; PARTIAL, many rows not run):
  SPACE INVITE BUG(med) REPRODUCED: membership `invite` is on the server, but bob's rail, Home, Invites filter and
  Ctrl+K never show it, even after restart; room invites show at once. Log: "Room is unknown" for the space id in
  q2sq-a/log 06:48:12. Fix on ws/qa2-4 (look at how invited rooms of type m.space are filtered out of the invite
  list/rail). Room settings C2 BUG(med): an empty room name is saved (room falls back to member name; Element
  removes the name = maybe intended: check Element before fixing). Lows: C11 "Room avatar" label overlaps the
  button at 700 px; C13 avatar preview falls back to "S"; join after kick shows a generic "request failed" (403).
  C3 "Add rooms" not reproduced ("Add existing room" exists). C17 knock approve control not found (check).
  B4 NOT verified (space home did not open from rail/header: check, could be a bug). Not run: spaces C5, C8-C10,
  X1, X3-X12, E2-E5; room-settings X3, X4, X6-X12; room-list C13-C15 and C-x rows.
- Several lanes see periodic `401 UnknownToken` in logs (~every 5 min, sessions keep working): likely the access
  token refresh with MAS (short token TTL); check it is a normal refresh and not logged at ERROR for nothing (low).

- Fix ws/qa2-1 DONE (worktree ~/Desktop/lattice-qa2-f1), commits 694a653c + 460111bf, core --ship green (2068):
  legacy camera off now pauses the local capture (self tile -> avatar) and sends/handles
  m.call.sdp_stream_metadata_changed (peer tile -> avatar). Not yet live-tested. Interop gap: our invite/answer carry
  no sdp_stream_metadata, so Element may ignore the change event (check in L9; add metadata to invite/answer if so).
- NEW BUG(high, privacy), CONFIRMED BY CODE: 1:1 classic call microphone mute is inverted.
  driver.rs:281 sends Command::SetMicrophone(muted) but glue.rs:241 / media.rs:282 treat the bool as `enabled`.
  Mute leaves the mic live (enabled=true), unmute silences it. Fix on ws/qa2-1 (one line: send !muted, or rename
  the variant to SetMicMuted and invert in glue) + a glue test; re-test live with 1:1 audio: mute -> peer hears nothing.

- Fix ws/qa2-2 DONE (worktree ~/Desktop/lattice-qa2-f2), 1 commit, ui --ship green (3912), gallery green (909).
  Root cause: iced_tiny_skia engine.rs:67-144 draws a quad's shadow (bounds + blur) with no clip, while
  layer.rs:212-224 damages only quad bounds + 1 px and lib.rs:79-103 clears only the damage: each partial redraw
  re-blends the shadow over uncleared pixels, alpha accumulates. Fix: new widgets/shadow.rs `shadowed(content,
  shadow, radius)`: draws the shadow as a transparent quad under the content on wgpu, nothing on tiny-skia
  (detected with `matches!(renderer, iced::Renderer::Secondary(_))`, also covers the automatic no-GPU fallback).
  Used for auth card, toast, modal, both menu panels. Software renderer now has no soft shadows (gallery shots
  lose them). TODO: re-test live in /tmp/q2gs with `run-app.sh <bin> tiny-skia` (hover the sign-in buttons, open a
  menu and a modal: card brightness constant over a burst) and with wgpu (look unchanged vs dark-010.png).

- L3 resilience (q2rs, rows in resilience.md, evidence q2rs-a/b, all rows run). TRIAGE EACH AGAINST CODE + LOGS
  BEFORE FIXING (testers over-report); the four highs block the release if confirmed:
  - HIGH send queue not re-enabled after the network returns (L3-7): after `ok`, queued messages stay stuck until a
    manual Retry; app log says "send queue left disabled". Order and single delivery correct after Retry.
  - HIGH B3 encrypted upload (re-test of fix B3 FAILED): first upload 200 at 22 s but no send followed; second hung
    ~27 min then 401; no "Failed + Retry" at ~30 s.
  - HIGH revoked session on q2rs-a (L3-6): no signed-out screen, sync stops silently, only a restart recovers
    (q2rs-b got the signed-out screen in 28 s: compare the two logs).
  - MED B3 plain 2 MB upload delivered only after 3m41s, with an unexplained 401 at 08:04 CET (no fault rule):
    links with the periodic 401 UnknownToken seen in every lane -> check token refresh during uploads/media.
  - MED offline banner with a blackholed server takes 17-25 s (target ~10 s); LOW 8-15 s when the server is down.
  - ok: slow network (no offline flashes), idle /versions polling, cancel upload, 503 retry x3 then Retry, revoked
    on q2rs-b.
  Suspected common root: token refresh (MAS) racing with send queue / uploads / sync. Plan an opus-level triage
  (one explorer per high claim, then one fixer per confirmed root cause, ws/qa2-5..).

## Since the resume (2026-12-04)
- Mic mute inversion FIXED by the pilot on ws/qa2-1: commit 3fe045ee (Command::SetMicMuted(muted), glue sends
  set_microphone(!muted); test muting_disables_the_microphone_and_unmuting_enables_it), core --ship green (2069).
- MERGED into ws/qa2-int: 7162d387 (ws/qa2-1), 7a8edae5 (ws/qa2-2). `tools/drive build` done after. Live re-tests of
  both still TODO (qa2-1: L9 checks it against EW; Lattice<->Lattice 1:1 camera off/mic mute still to run).
- Triage verdicts (pilot, by code): F4 audio and F9/F10 spell check under tools/drive are HARNESS: drive host
  (crates/app/src/drive/host.rs:118-160) uses Host::default() for audio + spell check. Release has both. Spell check
  still to verify in the real window (release build). Note added to tester-common.md ("Drive host note").
- Real-window harness: /tmp/q2gs/start.sh now also starts a private gnome-keyring with an unlocked login keyring
  (fixes W3 "Couldn't access platform storage"); gnome-shell restarted 2026-12-04 and running; README updated.
- Release build restarted with LATTICE_BUILD_TIMEOUT=7200 at 7a8edae5 (log qa-evidence/2026-12-02/build-release.log).

Running (reports arrive by themselves; ids):
- L8 e2ee + notifications + search (q2e2) 01a23e61-f4c3-737c-b520-a482b7a2c813
- L9 interop EW incl. video + qa2-1 camera/mic checks (q2iw) 01a23e61-f4f0-737c-b520-a485b29c7d5c
- Triage explorers (read-only, verdict + fix proposal): send queue left disabled 01a23e62-cad0-737c-b520-a487ebcf0e83;
  B3 encrypted upload + 401 01a23e62-cb0e-737c-b520-a48958f4c47d; revoked silent + periodic 401
  01a23e62-cb38-737c-b520-a48bd0a187f6; space invite 01a23e62-cb9e-737c-b520-a48ddf5e63e5; Files panel save 0-byte
  01a23e62-cc47-737c-b520-a48fa1365391. On each REAL verdict: fixer branch ws/qa2-3.. in its own worktree
  (git worktree add -b ws/qa2-N ~/Desktop/lattice-qa2-fN ws/qa2-int), Sonnet/opus as difficulty says.
- Triage results: send queue REAL (queue.rs:74/88/135 timer cap, no recovery signal from sync.rs:~370); revoked
  silent REAL ~65% (unexpected sync Terminated published as Idle, sync.rs:188-195, so restore.rs:255-263 never probes;
  q2rs-a app log has a gap 07:52:42-07:55:48Z); periodic 401 = normal MAS refresh+retry, benign (SDK logs ERROR);
  B3 encrypted upload UNCLEAR/harness: the send DID follow (proxy log :1585), the plain 401 is refresh+retry, a 1598 s
  upload hang is unexplained (timeout is max(len/125KB/s,300s), not 30 s: correct plan/release-1.0.md B3 wording);
  needs a trace run if time allows, not a blocker. Space invite REAL (filters.rs:59 drops all spaces; rail joined-only).
- ws/qa2-4 DONE + MERGED (2a8e98f3): send queue parks rooms after unanswered failures and re-enables them on a
  sync recovery signal (ctx.rs watch, sync.rs Report::Recovered, queue.rs Failures); unexpected sync Terminated now
  = Error (restart + degraded -> whoami probe). core --ship 2080 green. Live re-test TODO (L3 rows 1, 6, 7 again).
  drive rebuilt; release rebuild started at 2a8e98f3 (previous release binary was 7a8edae5).
- ws/qa2-3 DONE + MERGED (1ae9544b): SpaceSummary.invited; filters.rs not_joined_space(); rail adds
  client.invited_rooms() spaces with a dot + "Invited" (reuses key w6-room-list-invited); selecting opens the room
  invite view (Accept/Decline). Invited spaces follow invited rooms (All/Home/Rooms/Invites). core/ui/gallery green.
  drive rebuilt at 1ae9544b.
- q2rv re-test DONE (spaces.md + calls.md blocks "q2rv re-test of the fixes", headers corrected to 1ae9544b): S1 invited
  space in rail + Invites + survives restart OK; S5 joined space not a row OK; 1:1 Lattice<->Lattice video, camera
  off/on avatars both ways, hang-up OK (qa2-1 verified live). Bugs: S2 med Accept on invited space: 1st does nothing
  visible, 2nd "request failed", joined on server, normal after restart; S3 med Decline leaves a stale invite view on
  Home; S4 low Ctrl+K finds no spaces at all; C4 low: remote side shows no "muted" marker on a's tile in legacy 1:1
  (no remote audio-muted display; audio not checkable headless). Fix S2-S4 on ws/qa2-6 (~/Desktop/lattice-qa2-f6)
  01a23ea4-2786-737c-b520-a4c9d7ebfd46.
- q2rt resilience re-test DONE (resilience.md block "q2rt re-test of the fixes"): send queue resumes by itself 1-2 s
  after the server returns (down 60 s, 3 min, blackhole), order kept, once each; 503 x3 stays Failed + Retry (manual,
  as designed); revoked -> signed-out on BOTH sessions in 11 s, re-login keeps history. ws/qa2-4 VERIFIED. Offline
  banner 6-14 s (low, 2 of 4 runs over ~10 s; clear < 1 s).
- drive rebuilt at 564537da; release binary built at 564537da (target/release/lattice, 02:16).
- RUNNING: L9b EW calls rerun (q2ix: F6 Element Call EW-started with debug logs + EW console, F7 compare, F10/F12
  re-test of qa2-5) 01a23ea8-6679-737c-b520-a4ca243828b2; RW rerun with release (W3-W6 sign-in/room list/timeline/
  modals, W10 spell check, W11 tiny-skia fix check, W12 maximise) 01a23ea8-66b0-737c-b520-a4cdec58a038.
- L9b (q2ix, interop.md block "q2ix re-run of calls"): classic F3/F4/F5 camera on/off + mute/unmute both ways now
  OK with EW (qa2-5 VERIFIED). Element Call (group, LiveKit) BOTH directions: no remote video either way; EW console
  "InvalidKey: valid key missing for participant @q2ixa... maximum ratchet attempts exceeded". ROOT CAUSE (pilot,
  from EW's element-call bundle source map, MatrixKeyProvider.ts): EC imports keys as HKDF material with
  ratchetWindowSize 10, keyringSize 256; Lattice used LiveKit Rust defaults (PBKDF2, ring 16). FIXED by the pilot on
  ws/qa2-7 974daf96 (e2ee.rs provider_options(): HKDF, ring 256, window 10; KEY_RING_SIZE 256 for accept/next_index;
  rejected keys now warn!), core --ship 2086 green, MERGED 96eb1667. Needs a live EW group-call re-test (L9c) +
  Lattice<->Lattice group call re-test (both sides changed together).
- RW rerun (real-window.md block "real window rerun", release 564537da): W3 sign-in no flash OK, W5 timeline scroll
  OK, W11 tiny-skia sign-in card stable (qa2-2 VERIFIED), W12 maximise OK, Settings no flash OK. Claims: W4/W6 Esc does
  not close context menu / Create room modal / "+" dropdown (X and click-away work); W10 right-click on a misspelled
  word shows no suggestions; first char typed after clicking the composer lost 3/3. Triage
  01a23eca-ea8b-737c-b520-a4d97e6895fc (hypothesis: focused text_input captures Escape, app subscription ignores
  Captured events).
  Triage result: captured theory WRONG (subscriptions.rs:343-358 sees all Escapes; menu.rs:820-832 closes on Esc);
  W10 right-click = wrong gesture (suggestions open on LEFT click of the underlined word). Pilot hypothesis: HARNESS:
  input.py opens a new RemoteDesktop session per call and the first key of a session is lost (lone `key:esc`, first
  typed char). input.py now sends a Shift warm-up (Q2GS_NO_WARMUP=1 = old). A/B CONFIRMED HARNESS (real-window.md block "Esc and first-key A/B"):
  Esc alone 0/3 -> 3/3 with warm-up, "hello" -> "ello" without. W4/W6/W10 are NOT app bugs. W10c: release spell
  check underlines "teh"/"recieve" and left-click shows suggestions (receive, relieve, reverie): spell check VERIFIED
  in release. input.py also warms the pointer now; README updated (incl. stop with an anchored pkill: `pkill -x
  lattice` also kills tools/drive sessions, which explains the q2ix-a session that "exited" during the RW rerun).
- ws/qa2-6 DONE + MERGED db715583 (6c04c03f rail refresh on MEMBERSHIP notable update; aa0cf265 settle_open_invite;
  2f6daf70 Ctrl+K lists joined+invited spaces; 7a47e964 gallery; c797770d guard: the view closes only after its own
  Accept/Decline answered or the unfiltered spaces list shows the space joined/gone). ui --ship 3922, gallery 909.
  drive rebuilt at db715583.
- q2rx re-test DONE (spaces.md block "q2rx re-test of space invites"): invited space in rail OK, Accept once closes the
  view, rail plain, no error OK (its rooms are offered in Explore with Join = normal Matrix, NOT a bug, tester said
  med); Decline of a space OK; Ctrl+K finds joined + invited spaces OK; filter switch keeps a room invite open OK.
  BUG med S5: Decline IN THE VIEW of a ROOM invite leaves the view open (row removed, server rejected). Fix running on
  ws/qa2-6 (worktree f6, after merging int) 01a23ed7-e8c9-737c-b520-a4e9779e2bfe (the resumed fixer session failed:
  "No API key" for its model; a new session was started).
- RUNNING live re-tests at db715583: q2iy group calls with EW both ways + Lattice<->Lattice
  01a23ece-3a97-737c-b520-a4dca8c0a308.
- ws/qa2-5 DONE + MERGED (564537da): event.rs to_wire() writes audio_muted/video_muted explicitly and adds
  sdp_stream_metadata (stream id "lattice" = msid of our tracks) to v1 invite/answer; glue.rs RoomOutbox uses it.
  core --ship 2071 green. Low leftover: invite/answer always say unmuted (a call started with mic muted says so only
  at the first change). Then: L9b rerun (fresh EW users: F6 with debug logs + F10/F12), RW rerun.
- Files panel Save 0-byte: NOT A BUG. Re-test q2fp (media.md block "q2fp re-test of F12", F1-F7): Files-panel Save
  of a .txt (both sides, twice) and a PNG all write identical bytes; the q2md 0 B file was a placeholder of a save
  that never ran (harness).
- L9 interop EW DONE (interop.md F1-F14): messages, E2EE, SAS Lattice->EW, reply/react/edit ok; classic video both ways
  ok (both feeds); Element Call Lattice->EW ok (after a glare-Answer); classic hang-up ok. Bugs: F6 med Element Call
  started by EW: no video either way (>= 2 min per EW shots). Triage: REAL symptom, cause UNPROVEN: Lattice publishes its
  camera and gets EW's key to-device, but no remote track; either EW's key is rejected (e2ee.rs:146-172, rejects only
  at debug!) or ours never reaches EW (e2ee.rs:297-330); run was polluted by the EW identity reset ("own device might
  have been deleted" 00:09:37). PLAN: after ws/qa2-5 merges, one L9b rerun with FRESH users (no reset): F6 with
  RUST_LOG=livekit=debug,lattice_core::calls=debug,matrix_sdk_crypto=debug + EW console, plus F10/F12 re-test; F10/F12 med classic
  camera-on / unmute never clears on EW: ROOT CAUSE (pilot) ruma StreamMetadata skips `false` (ruma-events-0.35.2
  call.rs:62/68) and js-sdk merges metadata, so unmute is lost -> fix ws/qa2-5 (~/Desktop/lattice-qa2-f5)
  01a23e85-268f-737c-b520-a4b02c72b807 (explicit false + metadata in invite/answer). F5 low: EW-edited message shows
  "* " in the room-list preview (use m.new_content). F3 SKIP (EW-started SAS). TURN "missing field username" WARN =
  test stack has no TURN (low: log at info when the server returns {}).
- L8 DONE (e2ee.md, notifications.md, search.md): E2EE all ok (SAS x3, recovery, device verify, restore decrypts;
  F5 backup progress SKIP). Notifications: C12 med (global "Mentions and keywords" + room "Match default": plain
  messages still notify), C14 med (room "@mentions & keywords": mentions/keywords give no desktop notification, badge
  counts them). Triage: C12 = Matrix push-rule behaviour, NOT a Lattice bug: the test room had 2 members, so the
  server applies .m.rule.room_one_to_one (the DM level), not .m.rule.message (account_rules.rs:107-111, 194-206);
  Element has the same model -> low/doc note. C14 UNCLEAR (~40%): room rule written correctly, override mention
  rules come first; keyword not verified in the run -> re-test in a 3-member room with a mention pill if time. Search: C1,C2,C4,C11 ok, X1 low
  (open search does not refresh on a new match), C3,C5-C10 SKIP (not run).
- Em asked: when everything is done, call handover (compact) as the last action.
- When the release build is done: RW rerun (W3-W6 + spell check in composer + tiny-skia check of the qa2-2 fix).

## Real-window finding (Em's report)
Em saw a flickering, grey/white sign-in card in a real window. Reproduced in headless GNOME Shell: ONLY with the
software renderer (ICED_BACKEND=tiny-skia, which tools/drive forces and iced uses when no GPU adapter): hovering the
buttons turns the card grey/white, adds a white glow and dark rectangles. wgpu (production default): the same hover
is stable (measured per frame). Shots: qa-evidence/2026-12-02/realwin/ (hov-*, ts-010 tiny-skia; hovw-012, dark-010 wgpu).
Severity med (users without a GPU). Fix running on ws/qa2-2. Harness: realwin-README.md (gnome-shell --headless with
private D-Bus + XDG dirs in /tmp/q2gs, Screenshot via owning org.gnome.Screenshot, input via Mutter RemoteDesktop,
OIDC via the opener shim + tools/drive_client.py login). Proposal for after 1.0: make it a tools/ script.
Em's choice: real-window lane now (packages sway grim wf-recorder wtype installed; sway headless at /tmp/q2rw also works
but GNOME is closer to Em's desktop).

## Low bugs so far (to list in plan/release-1.0.md with a fate)
- spell check: LANG with no dictionary and no en_US installed -> empty list, silent (spellcheck/mod.rs:428-441).
- tray: icon may flash at start when "minimise to tray" is off (main.rs:215-218). Tray code review otherwise OK.
- room autocomplete raw id detail line (F9); thread reply removal leaves no placeholder in thread (threads F5);
  "Jump to first unread" bar absent (timeline F11, check).
- LiveKit "failed to negotiate the publisher ... closed" ERROR log on group leave (no UI effect).

## Next steps
1. Collect running reports; triage claims against code (haiku-explorer) before fixing: testers over-report.
2. Fixes: merge ws/qa2-1, ws/qa2-2 (+ any new med/high) into ws/qa2-int, `tools/drive build`, re-test live
   (qa2-1 with tools/drive 1:1 video camera off; qa2-2 in the real-window harness with tiny-skia).
3. Run L8, L9 when allowed.
4. Final checks in ws/qa2-int: `tools/check -p core --ship`, `-p ui --ship`, `-p gallery`, `-p platform`
   (baseline green: 226 passed), `-p app` (baseline green: 22 passed) LAST, then `tools/drive build`.
5. Plan: section "Final release QA wave (2026-12-02)" in plan/qa-live-2026-11-28.md (like the previous wave),
   release-1.0.md boxes (final QA wave, B3/B4 re-tests, low bugs with fates), commit on ws/qa2-int (plan + live-qa only,
   no AI attribution), report to the lead (<= 40 lines) with the video verdict and the stack/real-window notes.

## Update 2026-12-04 (late)
- ws/qa2-6 ecc7b76b merged (b33e04c3): room invite Decline/Accept in the view settle in either order (diff vs answer).
- q2iy group-call re-test (db715583): F1-F4 BUG(high) EW<->Lattice no video both ways; F5-F6 Lattice<->Lattice OK.
  Fix ws/qa2-8 (worktree /home/guerin/Desktop/lattice-qa2-f8): 5ec57a51 keys query for unknown recipient devices +
  retry 1/3/10 s; 099c9631 logging (E2eeStateChanged, subscribed track encryption/cryptor, first remote frame, key
  install at info). HKDF derivation proven identical to livekit-client. Suspect for EW->Lattice: no receiver cryptor
  when publication encryption_type None. Merged 17beb53d; drive build OK.
- RUNNING: q2iz group-call re-test 01a24012-414d-737c-b520-a4ec6a3f594a (reports log items 1-6 per row);
  q2ry room-invite re-test DONE: R1-R4 ok at 17beb53d (room Decline/Accept/filter+Decline, space Accept/Decline).
  Unconfirmed low: selecting a joined space in the rail left the centre pane on the previous (declined) room timeline
  (shot q2ry-b 018); Element also keeps the open room when switching space unless the space has its own last room:
  probably parity, check only if time allows.
- Next: read q2iz logs to decide the EW->Lattice fix; then release build + final summary.
- MACHINE REBOOTED ~09:22 (2026-12-04): q2iz tester died before writing rows. Its evidence was copied (09:20) to
  qa-evidence/2026-12-02/q2iz-{a,d,ew}. Log facts: EW->Lattice now WORKS (first remote frame from @q2izb at each join,
  state Ok, encryption=Gcm cryptor=true); no "did not get the call key"; EW decrypts q2iza's keys; one EW warning at
  F4 rejoin 08:15:54 "key for @q2iza at index 1 marked invalid". Write-up from evidence (shots + rows):
  01a2402f-face-77e8-af02-91fcd0e13d6b. Docker stack restarted with `docker compose up -d` in testing/ (09:33).
  /tmp/q2gs (real-window harness, tools input.py/run-app.sh/start.sh) and /tmp/q2iy daemon.js are GONE (tmpfs):
  rebuild from realwin-README.md if a real-window run is needed.
- q2iz WRITE-UP DONE (interop.md q2iz block, calls.md F5): Lattice->EW video FIXED (EW shows q2iza live in F1-F4,
  camera off -> avatar). EW->Lattice still BUG(high): Lattice decodes q2izb (first frame 320x180, state Ok) but the
  tile stays BLANK (no picture, no avatar). F4 index-1 EW warning transient (190 ms). F5 Lattice<->Lattice ok.
  Fix investigation ws/qa2-9 (worktree /home/guerin/Desktop/lattice-qa2-f9) 01a24036-a959-77e8-af02-92099a28885e.
- ws/qa2-9 942649e4 MERGED (10667083), drive build OK. Cause (proven in iced_wgpu image/cache.rs): RGBA images >2 MiB
  upload async, each new frame replaces the image before upload -> blank tile; EW's 1280x720 layer = 3.5 MiB. Fix:
  core video.rs scales remote frames over 2 MiB (I420 scale, 1280x720 -> 964x542) + logs "changed size" and 5 s
  "remote video track frames". core --ship 2100 green. LEFTOVER med: our OWN preview (1080p screen share) not scaled:
  same blank risk -> decide fix or low note. Live re-test q2ja 01a24065-1c9d-77e8-af02-9226ace2bfd9 (F1,F2,F4,F6).
  Then: final checks (core/ui/gallery/platform --ship, app last), release build, plan/release-1.0.md, summary.
  Em asked (unanswered): start plan write-up / optional re-tests (C14 notifications, search C3-C10, B3 trace) now?
- Em said YES (2026-12-04 ~10:00): fix own preview, optional re-tests, plan write-up, AND clean up stale docs.
  Running: ws/qa2-10 own-preview scaling (worktree lattice-qa2-f10) 01a2406b-a72f-77e8-af02-923112faea8d;
  q2jb notifications C12-C14 (3-member room) + search C3,C5-C10 01a2406b-a78d-77e8-af02-92350618656e;
  q2jc B3 encrypted upload trace 01a2406b-a759-77e8-af02-923309d3b349;
  stale-docs audit (read-only, table of verdicts) 01a2406b-a7c2-77e8-af02-92377f2af6eb.
  Plan: after the audit, ONE writer does the cleanup + release write-up (release-1.0.md boxes, QA-wave section in
  qa-live-2026-11-28.md or its replacement); I commit plan/docs only on ws/qa2-int. Then final checks + release build.
- q2ja DONE: EW<->Lattice group video FIXED, F1/F2/F4 ok both sides at 10667083 (EW 1280x720 shown 964x542). Gap:
  Lattice F4 shots 012/013 lost (session wiped). Stale-docs audit done (element-rust = main checkout, refs correct);
  cleanup writer 01a24071-5720-77e8-af02-9244bb89d9bc (no commit; I commit). Worktrees f1-f9 removed (all merged,
  branches kept).
- Docs cleanup COMMITTED 2e482b49 (8 stale files removed, lessons -> docs/testing.md, open-points/W13/W8/w8-1/parity/perf refreshed). w9-handover.md kept (W13 audit cites it).
- q2jb DONE: notifications C12/C13/C14/C14b ok in a 3-member room (earlier C12/C14 = 2-member DM rule, closes C14 UNCLEAR); search C3,C5-C10 ok. Obs: first Enter after a mention did not send (likely Enter accepts the autocomplete pill; also seen q2e2 C3) -> low, check vs Element if time.
- Em (2026-12-04): first Enter after a mention confirming the autocomplete pill is INTENDED. Not a bug, closed.
- ws/qa2-10 52b52143 MERGED: own preview/screen share scaled (nearest-pixel RGBA, preview only; published track full size). core --ship 2103 green. Low: own screen-share preview text may look rough.
- q2jc B3 DONE: B3a ok (2m08s), B3b ok (222 s, 401 = MAS refresh + re-upload), B3c 'BUG' is MY BRIEF'S ERROR: 60 s stall < 300 s timeout so no Failed is expected; it resumed and sent once; reset preset showed Failed+Retry and auto-recovered. 27-min hang not reproduced -> B3 verified. Next: release write-up (writer) + final checks + release build.
- Final checks at a13c21b4 GREEN: core --ship 2103, ui --ship 3926, gallery 909, platform 226 (app + release build still to run). Release write-up drafted (uncommitted): qa-live-2026-11-28.md section (182 lines > 150 cap, compress), release-1.0.md B3 [x], B4 [~] (E5 space-child rows unverified). Writer flagged unfixed mediums -> triage 01a2408f? (see Agent). Release-1.0.md says Em: every known bug fixed before 1.0.0 -> ask Em about the lows.
- Em (2026-12-04): FIX ALL LOW BUGS before 1.0. Medium triage done: all mediums fixed/not-bug/harness except room-settings C2 (empty name, S) and mods M3 (unconfirmed). Low-bug mapping explorer running (groups into <=4 lanes with disjoint files) -> then fixer lanes ws/qa2-11.. in worktrees, live re-test, app check + release build, commit plan.
- LOW-BUG LANES RUNNING (worktrees lattice-qa2-f11..f14 from a13c21b4): qa2-11 spell check fallback + tray flash (haiku); qa2-12 calls: livekit leave ERROR, legacy initial mute metadata, box-filter preview, TURN {} info, voice toast verify (opus); qa2-13 room autocomplete names, jump-to-unread, edit '* ' preview, 1:1 header above call, empty room name (opus); qa2-14 thread redacted placeholder, live search refresh, offline banner ~10 s, toast Join clipped, mods M3 (opus). Items 12/13 (voice toast, failed toast) fixed by 649436d4. Then: merge, drive build, live re-test of the lows, app check, release build, compress qa-live section, commit plan.
- 12-08 RESUMED: merged qa2-11..14 (d572674c), worktrees removed. Alias in # autocomplete: ship names-only for 1.0 (later). Lanes (haiku high, worktrees f15-f17 from d572674c): qa2-15 lazy tray + livekit leave order (01a254b9-fdb3); qa2-16 pre-join lobby clipping + saved messages menu entry (01a254b9-fdee); qa2-17 thread redacted placeholder (01a254b9-fe1d). Next: merge, drive build, live re-test q2jd, final checks, release build, plan commit, report.
- 12-08 Em manual test: member panel Send message dead + panel ugly -> qa2-20 (01a25525-0e84, f20): fix StartDm (open existing DM or create+open) + Element UserInfo layout. Fix lanes qa2-18 (gif/emoji/overlays), qa2-19 (rainbow/syntax). QA testers E1-E4 (q3cp/q3tl/q3st/q3md) running, briefs in ~/qa-evidence/2026-12-08/.
- E2 first report: bugs X4 thread composer placeholder cut 'Send a' (low); X19 confetti recurring (check). Resumed E2 for overlay matrix, scrollback on b, receipts, restart, unread, lightbox, forward.
- E1 done: X1 underline leaks <del> text, X7 Tab mention no pill, X9 # no room pill, X20 schedule clock does nothing -> qa2-21 (01a2552f-8513, f21). X4 slash cmds literal in rich mode + /spoiler,/devtools -> steered into qa2-19. X13 picker preview tone -> steered into qa2-18. Log classification explorer 01a2552f-9f02 (401 token not active, TrySendError Full, ERRORs). X19 no GIF entry = mod off? check.
- Log triage: 401 every 5 min = MAS access token lifetime, SDK refreshes (earlier waves confirmed refresh works) -> noise; most ERRORs are SDK 404s. Open: relayout storm WARN in Em's session + iced TrySendError Full -> explorer 01a25532-1b04. Startup 'Room is unknown'/power levels before state loads: low, later.
- Perf explorer: relayout WARN = bounded (<=3 extra view rebuilds) during event-lookup churn, emitter unknown -> not release blocker, note. TrySendError Full = backlog bursts after stalls; real risk: lost ButtonReleased leaves shell splitter dragging (shell/mod.rs:683-696) -> low fix later: end drag from the splitter widget's own release / on next press.
- E3 first report -> qa2-22 (01a25540-3f15, f22): X11 index status, X4 alias error, X5 wording, X6 jump-to-latest covers msg, Y2, Y6 title, Y24 space copy, X2/Y20 long names. Y7 (DMs in add existing) = Element parity, not bug. E3 resumed for not-reached items.
- E2 done (X24-X44). Candidates -> re-check tester q3rc 01a2554a-1106: X42 history UTD after restart (possible E2EE loss, priority), X28 toolbar over emoji picker at 1000x700 (also steered to qa2-18), X22 jump bar, right-click on body no menu, lightbox save. Not bugs (Element parity): no lightbox prev/next, forward dialog stays open after send. Confetti trigger = 🎉 text, no recurrence.
- E4 done. -> qa2-23 (01a25553-be31, f23): autocorrect end-to-end (failed 3 waves), hide unbuilt User status (+any dead Features entry), 300-char HS URL error. -> qa2-24 (01a25553-beb7, f24): mentions not highlighted / Mentions tab empty (push power levels cache incomplete). Not bugs: quick switcher doesn't search message text (Element same), history lost after sign-out/in = new device w/o backup (expected). A5 verification test was wrong (b is a different user) -> re-test own-device verification later. Not reached: keyboard shortcuts, call view, recovery key.
- q3rc done: E2EE restart loss NOT reproduced (58/58, 55/55 decrypt; first scroll after restart briefly empty then ok). Jump-to-unread ok. Toolbar over emoji picker confirmed (qa2-18). Right-click menu missing -> qa2-25 (01a25563-1348, f25), suspect b610fd12. Lightbox Save = harness (drive save_file needs a queued pick) -> re-test with pick.
- E3 done. -> qa2-26 (01a25567-32c9, f26): alias remove 404, room-row Notifications submenu, unban UI, forget room, sessions rename/sign-out reachability. X31 Mentions tab + X26 desktop notifs stop -> steered into qa2-24. All 4 QA lanes + q3rc finished.
- qa2-23 merged 1de60f72 (gallery check pending: run at final checks). grammalocald returns 500 'check failed' for misspelled text (daemon state faulty, fresh worker ok) -> asked Em whether to restart it. Disk was full (18G): removed f17 worktree (ws/qa2-17 kept) and f23.
- grammalocald restarted 12-08 (Em ok): curl check returns 5 matches now. qa2-22 merged (all 8 items; server alias reason on field not done: core::api).
- 12-08 build load (Em): lanes run only targeted 'tools/check -p X <filter>' (no --ship/clippy/gallery); pilot runs full checks once on int after merging a batch. Max 3 lanes at once from now. Shared per-slot build-dir (cargo build.build-dir, touches D13) deferred until after release. Deleted stale target/release (8G).
- qa2-26 merged (conflict roles.rs with qa2-22 is_space resolved, ui room_settings 132 ok). OIDC sessions rename/sign-out delegated to provider page: by design.
- qa2-19 merged (sanitizer: hex colours only, code class language-* only; reviewed). Not live-verified.
- qa2-21 merged. X7 Tab pill and X20 schedule not reproduced live (tester misread).
- qa2-20 merged 90cea844 (shots qa-evidence/2026-12-08/qa2-20/). Mention action skipped (composer API). Running int checks.
- int checks after qa2-20: core --ship OK 2127 (1st run flaky fail, rerun ok), ui --ship OK 3985. qa2-18 merged d8032c45 (GIF dropdown, footer tone). Emoji mismatch cause: picker/reactions use bundled Twemoji, composer/body use system fallback (Noto) -> explorer on options (highlighter per-range font?). Layering (tooltips/toolbar over picker) NOT fixed yet -> new lane after. qa2-24 badge fixed (client mention count); resumed for m.mentions on send (suspected root cause), Mentions tab, caught-up.
- qa2-27 layering lane 01a255f5-d34c (f27). Emoji font explorer 01a255f5-9f70. Running: qa2-24, qa2-25, qa2-27.
- Emoji font decision: keep D23 Twemoji everywhere: rich text spans_of split emoji ranges -> fonts::EMOJI (emoji.rs ranges, doc_widget/helpers.rs), composer StyleHighlighter Emphasis.emoji (composer/editor/styles.rs, widget_impl.rs gate). QUEUED as qa2-28, start when a lane frees (max 3).
- qa2-24: composer already sends m.mentions user_ids (my sender-side theory wrong). Badge fixed. Resumed: caught-up in right_panel mod/view + @room m.mentions.room (small api field approved). X31 Mentions tab empty / X26 notifs stop: live repro with logs in the re-test lane (suspect SDK push context None -> push_actions None; required_state includes power levels, so maybe invites/startup).
- qa2-25 merged (test-only; repro only over the pill rect -> live re-test must confirm right-click anywhere). qa2-28 emoji font lane starting.
- qa2-24 merged. Watch typing_a_2000_char_word_in_rich_mode_is_fast in final ui --ship.
- qa2-24 merged 429f5f9d. Re-test brief written: ~/qa-evidence/2026-12-08/retest-lanes.md (R1 q4ct composer/timeline/pickers, R2 q4st settings/mods/notifications/e2ee). Dispatch after qa2-27 + qa2-28 merged and tools/drive build.
- qa2-27 merged.
- qa2-28 merged 25355bc2, drive built. Re-test R1 q4ct 01a2561c-9fb6, R2 q4st 01a2561c-9f31. qa2-29 (01a2561c-9fd2, f29) Twemoji for remaining plain-text places. Running int full checks.
- int full checks 25355bc2: core 2129 ok, platform 227 ok; ui/gallery call-site breakages from merges fixed in a6d8218f. Remaining: ui typing_a_2000_char rich send 3.57s (perf regression) + 3 gallery tests (features count, reply quote) -> qa2-30 (01a2562a-da2a, f30). Running: R1 q4ct, R2 q4st, qa2-29, qa2-30.
- qa2-29 merged (helpers ellipsis.emoji, button::user_link, tooltip::user_tooltip). Full ui/gallery check after qa2-30.
- R2 done: notifications 19/19 delivered (X26 ok now); autocorrect ok live; e2ee verify ok. Bugs: V5 Mentions tab empty in E2EE rooms (server /notifications can't see encrypted mentions) + V6 badge not highlighted -> qa2-31 (01a2563f-c1fb, f31). Plain '@q4sta' text not a mention (Element same, only pills); @room needs notify power (b default) -> not bugs. Pending for a ui lane after R1: timeline member-row long name clips, sessions other-device row clipped, Forget room not reachable (left room vanishes) -> check Element behaviour.
- qa2-30: send perf fixed (0.7 s, mentions() no model rebuild), features/reply gallery tests updated. Follow-up running: emoji::text plain text when no emoji + rich text visible to gallery dump and drive tree (else QA find/tree blind to user text after qa2-29).
- qa2-31 merged (Mentions tab merges local highlights). V6 badge: core gives highlight 1 for burst with pill; live re-check needed (was there a pill in the burst?).
- qa2-30 merged dea0d92b. Full checks GREEN at dea0d92b: ui 4022, gallery 915, core 2135 (platform 227 earlier). Waiting R1.
- R1 done (V1-V30 composer, V1-V8 timeline, V1-V4 room-list). Drive rebuilt at dea0d92b. Lanes: qa2-32 /ignore-unignore history loss HIGH (01a25674-1686, f32); qa2-33 cmd error toasts, /converttodm, @room entry, long name state rows, sessions row, forget via leave (01a25674-16d1, f33); qa2-34 body emoji ranges, right-click intermittent, Save in image rclick menu, New messages divider (01a25674-16a3, f34).
- qa2-32 merged (ignore list change: rebuild+refill open timelines, refill_rooms 1 page per joined room sequential). Re-test must confirm bob's messages hidden while ignored.
- qa2-34 items 1-3 done (plain body emoji::text, rclick under composer popup kept menu wrapper, context_menu fit_window). Item 4 decided: divider at first_unread snapshot, UI only, SDK ReadMarker ignored in main timeline (resumed 01a25776-9ae1).
- qa2-33 merged. Note: sessions row name click no longer toggles checkbox (box only); @room entry always shown (no notifications.room in Permissions).
- qa2-34 merged; drive build at 92b6958c
- full checks GREEN at 92b6958c: core 2137, ui 4044, gallery 915, platform 227. R3 tester 01a257b6-c4cb running. app check pending (last).
- R3 (q6) done: ok ignore/unignore, converttodm, sessions, forget, emoji, New messages divider, red badge+Mentions. BUGs -> qa2-35 right-click capture per row content + Escape (01a257d5-097b, f35); qa2-36 @room pill, invite error text, membership summary long name, forget leaves stale header (01a257d5-099a, f36). Open unexplained: b didn't show q6-9 within 15 s; ERROR 'Room must exist' in b log 22:26.
- qa2-36: @room chip plain mode, forget closes room, summary names 40 chars done. Decided: W2 narrow core helper for command calls (Other(server msg)), no api change; W7 real case = plain leave from room-list menu leaves stale header -> any leave of open room closes it; check 'Room must exist' ERROR.
- qa2-36 merged. 'Room must exist' ERROR = SDK event_cache on leave, not ours, harmless.
- qa2-35 merged a9c4f390: cause = Popover Anchor::Point missed overlay translation (menu off-screen on scrolled rows). Drive built a9c4f390; non-drive copy /tmp/lattice-nondrive-a9c4f390. Running: R4 tester 01a25819-e3ae (q7), realwin tester 01a25819-e3d5 (harness -> /home/guerin/qa-evidence/realwin/). Low, not fixed: image menu lists Copy text/Quote (filename).
- Real-window check done (Z1-Z10 in real-window.md): no bugs; hover, right-click scrolled x10, emoji, picker tooltips, panel/menu/confetti, code colours ok. GIF dropdown skipped there (ok in R1 drive). Harness durable in /home/guerin/qa-evidence/realwin/.
- 12-14: Em's work server = Synapse 1.88 (no SSS). Em: no v1 without legacy /sync fallback, clean architecture (seam with SSS + classic backends), churn ok. Planner d1 (opus-planner) running. muse-ember-1.1-free blocked: provider requires 'allow training on request data' (not enabled; asked Em). R4 re-test interrupted by quota, to relaunch.
- R4 (q7) done: ok Y1 right-click 20/20, Y4 invite reason, Y7 ignore, Y8 emoji. Y2 not a bug (Save message = mod off by default). BUGS: Y3 @room pill lost after send (a and b), Y5 membership summary wraps + Expand clipped, Y6 stale header after row-menu leave and /part (qa2-36 fix ineffective live), /leave alias missing. -> lane qa2-37.
- Em 12-14: muse-ember works now; use model opencode-go/muse-ember-1.1-free:max (always max thinking) for routine subagents (explorers, implementers, testers) instead of haiku. qa2-37 lane (haiku, started before) 01a273c3-99c5: Y3/Y5/Y6 + /leave alias.
- LS-C3 merged: legacy Synapse 1.88 on :8018 (conflicts with faultproxy default port), drive --password-login --hs. Confirmed current build: 'Syncing…' with no rooms on 1.88.
- 12-14 Em: NO haiku at all anymore, every subagent on opencode-go/muse-ember-1.1-free:max. qa2-37 haiku stopped, WIP 4d6b7055 committed, continued by muse 01a273fd-f40f.
- 12-14 LS-C2 merged (url_preview via client.media().get_media_preview, legacy media/v3 below v1.11, 9 tests).
- 12-14 LS-R1 merged (sync/{backend,lifecycle,sliding,supervisor}, synced watch + generation, temp room_list_service accessor for R2b).
- 12-14 qa2-37 merged (Y3 @room pill, Y5, Y6, /leave). Open: edit-history dialog still draws @room as text (EditRevision has no mentions flag) -> minor, post-1.0 unless cheap.
- 12-14 started (Muse delegates): d5 R2a+R2b (../lattice-qa2-r2a, session continues 01a273dd-43b1 work), d6 C1 classic+mode (../lattice-qa2-c1, ws/ls-c1), d7 C4 capability flags (../lattice-qa2-c4, ws/ls-c4). If handles lost: ~/.pi/agent/delegation/log.jsonl spawn events.
- 12-14 LS-R2a+R2b merged (RoomFeed, producer on client_changes + synced, temp accessor removed). Deferred: synced is a bare bool, coalesced reset can skip a RoomListLoaded / stale read during priming -> tag with sync_generation later (state.rs/lifecycle.rs).
- 12-14 LS-C1 merged (184f0729): classic backend + mode detection; dropped real-env set_var test (UB/flaky). core --ship OK 2172 on integration. Next: G1 smoke main stack + classic live check :8018.
- 12-14 started Muse Agents: G1+classic live QA 01a27491-f7fa (evidence ~/qa-evidence/2026-12-14/g1), C5 tests 01a27491-f81a (../lattice-qa2-c5, ws/ls-c5), C6 docs 01a27491-f814 (../lattice-qa2-c6, ws/ls-c6). d7 C4 still running.
- 12-14 LS-C6 docs merged (D3 amended, sdk-notes/rooms.md, README, overview, release-1.0 classic limits, CHANGELOG).
- 12-14 LS-C6 docs merged (D3 amended, sdk-notes/rooms.md, README, overview, release-1.0 classic limits, CHANGELOG).
- 12-14 LS-C4 merged (852c22f7): ServerCapabilities + SessionEvt::Capabilities, hides QR sign-in/link device and group-call entries when unsupported. app check OK on integration. Residual: pair DM with running group call: header buttons inert. Not live-verified on 1.88 yet (tester running on older HEAD 184f0729 -> re-check C4 on 1.88 in next tester pass).
- 12-14 G1 live QA (184f0729): main stack all ok; classic on 1.88 all ok except seeded space not a space (seed bug). Bug U1: first-sync unread badge = loaded slice (1 sliding / 20 classic) not server count (room_list.rs:566). Started Muse: U1 fix 01a274a6-eb62 (../lattice-qa2-u1, ws/ls-u1), T1 seed space + compose stop doc + drive sign-in race 01a274a6-eb4f (../lattice-qa2-t1, ws/ls-t1). After: tester pass on 1.88 for C4 hidden entries + U1 + space.
- 12-14 LS-C5 merged: 12 classic tests via test_util::classic_sync::ClassicSync (real path RoomsHandler->detect->classic loop). No prod bug.
- 12-14 LS-T1 merged (seed space via creation_content, fallback #legacy-space-2 on old DBs; drive waits for sign-in inputs; stop only synapse-legacy).
- 12-14 LS-U1 merged: unread = max(client, server), muted->0. Follow-up: muted cache not filled under classic sync.
- 12-14 started U2 muted-mode cache under classic: Muse 01a274d2-77e2 (../lattice-qa2-u2, ws/ls-u2). Then: retest on 1.88 (U1 badge, real space, C4 hidden entries: QR, group calls) + main stack quick check.
- 12-14 parallel: release build at e1dc27a6 running in bg (log /tmp/lsrel/build.log, binary target/release/lattice) for Em's work-server try; retest g2 Muse 01a274e8-54ab (evidence ~/qa-evidence/2026-12-14/g2). U2 still running.
- 12-14 Em: no redundant test runs (pipeline slow). Rules: a lane's full `--ship` run on a branch cut from current ws/qa2-int counts; no rerun after merge unless something else merged in between (then only the crates touched). Final checks: ui/gallery/platform/app once each, only for crates changed since their last green run. Final QA wave limited to areas changed since the 12-04 wave (sync/room list/unread, sign-in QR, Settings Sessions, call buttons, url previews, @room pill, membership summary, leave/close room), not all areas.
- 12-14 LS-U2 merged (classic fills muted cache + notable update on change). Started U3: refresh badge on a mute set in Lattice under sliding too.
- U3 Muse 01a274eb-0032 (../lattice-qa2-u3)
- 12-14 G2 retest: all ok on 1.88 (badge 30, mention, space, QR/link/group-call hidden, DM calls kept, restart). FAIL main: Synapse 1.164 SSS hardcodes notification_count=0 (handlers/sliding_sync/__init__.py:1522) so sliding first-sync badge = loaded slice. Em chose: background back-pagination to the read receipt for unread rooms, cap ~50/room, few rooms at a time. Lane U4 (../lattice-qa2-u4, ws/ls-u4).
- U4 Muse 01a274ff-80eb
- 12-14 release build OK at e1dc27a6: target/release/lattice (15:44) for Em's work-server try (lacks U2/U3/U4).
- U3 merged 001a7f30 (core --ship 2202 on lane). U4 lane cut before U3: on merge rerun core --ship only if conflict/overlap.
- U4 merged 03491c26 clean (no file overlap with U3 beyond mod.rs line; no --ship rerun, app check at end compiles it).
- 12-14 03491c26: G3 live check Muse 01a27529-3e74 (U4 badge 7/8/60-cap/restart + U3 mute clear, main stack only, evidence ~/qa-evidence/2026-12-14/g3); tools/check -p app running in bg (/tmp/lsapp/check.log). Then release build + Em pass + tag.
- 12-14 app check OK at 03491c26 (27 passed) — invalidated once P1 merges (ui change): then rerun ui/gallery? no: P1 lane runs core/ui/gallery --ship; after merge only tools/check -p app once. Em asked preload-on-hover IN v1: plan item added, lane P1 Muse 01a2752e-7d37 (../lattice-qa2-p1, ws/ls-p1), FeatureId::PreloadOnHover off by default (W10 rule), 2 own slots/60s/one in flight, 150 ms dwell, Ctrl+K too. G3 (01a27529) still running.
- 12-14 G3: B1-B4 ok (badge 7, +1→8, 60→51 cap, read→none). B5/U3 SKIP: my parallel tools/check -p app rebuilt target/debug/lattice WITHOUT drive feature at 16:31 → drive --drive ignored, windowed app launched (sctk). RULE: never run tools/check -p app in the main worktree while drive instances/testers use target/debug/lattice; rebuild with tools/drive build after. Rerun B5+U3 via resumed G3 session.
- 12-14 G3 rerun: B5 ok (restart 8/60/none), U3 ok (mute clears at once, unmute back). U3+U4 live-verified. Waiting only P1.
- 12-14 P1 merged 5e025854 (core 2214/ui 4086/gallery 917 on branch); i18n regenerated. Next: tools/check -p app once (no drive testers running), then tools/drive build to restore drive bin, release build.
- 12-14 app check OK at 9567deb2 (27 passed). Release build OK at 9567deb2 (target/release/lattice). Remaining: Em manual pass, tag v1.0.0. drive bin is non-drive now: run tools/drive build before any drive QA.

## 12-21 Em's pass on rc1 (work server 1.88) — 10 issues
rc1 binary copied to ~/Desktop/lattice-rc/lattice-1.0-rc1 (target/release deleted for disk). Em log: ~/.local/share/lattice/logs/io.github.bygourou.lattice.2026-12-21.log
1 account menu long-name overflow; 2 verification failed 1st time (no emoji, error; olm MissingMessage 10:27); 3 account switch keeps old room list; 4 grey "authenticity not guaranteed" shield everywhere after verify; 5 unread badges on read rooms (threads?), menu says Mark as unread, can't clear; 6 opening settings / clicking image jumps timeline to room start; 7 gif picker: masonry like extension + show media size; 8 no gif in thread composer; 9 default ON: pinned rooms, room list sections, status control, gif picker, preload (overrides D8 for these); 10 wide screen: own bubbles not attached right.
Lanes: rc-unread(5) rc-acct(1,3) rc-gif(7,8,9); explorers for 2+4 and 6+10.
- Running (Muse, Agent): rc-unread 01a2982a-0736 · rc-acct 01a2982a-0806 · rc-gif 01a2982a-07fe · explore e2ee(2,4) 01a2982a-080e · explore timeline(6,10) 01a2982a-0816 → then lanes rc-e2ee, rc-tl. Disk ~26G: max 3 building lanes; prune merged worktrees before new lanes.
- 12-21 muse-ember-1.1-free retired (410). Em: subagents now on `opencode-go/deepseek-v4.1-flash:max` (no haiku still). Relaunched: rc-unread 01a2982e-9588 · rc-acct 01a2982e-95d1 · rc-gif 01a2982e-95b9 · explore e2ee 01a2982e-95c1 · explore timeline 01a2982e-95c9.
- rc-tl (6,10) started 01a29833-acea from explorer report (app shell_view unstable root → scrollable rebuilt; bubble 1200 box left-aligned → center like Element). Disk 80G now.
- 12-21 issue 4 grey shield = Element parity (SDK InsecureSource for backup/forwarded keys); Em: keep parity. rc-e2ee lane (issue 2) started.
- rc-e2ee 01a29848-fe74 (guard StartSas on Transitioned; cancel reason + Try again; NotFound wording). Post-1.0 candidates from e2ee explorer: backup 404 storm (AfterDecryptionFailure w/o keys), prompt recovery key when no self-signing key, MSC4268 'shared this message' chip.
- 12-21 merged rc-acct (5413330a session_generation re-subscribes room list + Synced{answered,generation}; 3ce2cf4d menu wrap/ellipsis + gallery user_menu_long). core/ui/gallery --ship OK on branch. Diagnosis of issue 3 from code (Em's log had accounts=1) → verify live in QA wave.
- 12-21 merged rc-tl (23d47dae fixed-slot shell stack + input_shield; 41e2a2e0 centred bubble column). ui/gallery --ship OK on branch (cut before rc-acct merge → ui/gallery recheck once at end since both touched ui).
- 12-21 merged rc-e2ee (f6c67c37: StartSas only on Ready; Cancelled carries code; localized reasons + Try again; NotFound = 'verification ended'). core/ui/gallery --ship OK on branch. New fr/en w6 strings → i18n regen. Residual race inside SDK start_sas is out of our control; live-check both-sides-start in QA wave.
- 12-21 merged rc-unread (cfd6cbad core: thread unread honours newer unthreaded receipt, main-threaded receipts on read like Element, read_state.rs saves own receipts + clears local counts; 58d06a27 ui menu Mark as read for thread-only unread). core/ui/gallery --ship OK on branch. Clean auto-merge with rc-acct. Remaining: rc-gif.
- 12-21 merged rc-gif (6b1dbc1c defaults ON + D8, 36b52653 masonry+size, 990b3f1a gif in threads). i18n regen committed. Now: recheck core/ui/gallery once on integrated head, then app once, drive build, QA wave.
- 12-21 integrated recheck at dae67c79: core OK 2225; ui+gallery running; chain → app check → tools/drive build (logs /tmp/rcint/). QA briefs ready: ~/qa-evidence/2026-12-21/{tester-common,lanes}.md lanes rq1 accounts/mods/gif, rq2 overlays/bubbles/sweep, rq3 verification, rq4 unread main+legacy. Launch with haiku-implementer profile + model opencode-go/deepseek-v4.1-flash:high after drive build.
- 12-21 dae67c79 ALL GREEN: core 2225, ui 4102, gallery 923, app 27; drive build OK. QA started (deepseek:high): rq1 01a298f1-f8df, rq2 01a298f1-f8ea, rq3 01a298f1-f8f3, rq4 01a298f1-f8fb. Evidence ~/qa-evidence/2026-12-21/<prefix>/results.md.
- 12-21 rq2 done: T1-T5 ok (overlays keep scroll, input shield, bubbles centred). BUGs low E6 composer placeholder clipped at 700px, E7 search lists edited msg twice → lane rc-q1 01a29906-4aac (../lattice-qa2-rc-q1). Noted: changing message layout resets scroll to bottom (not filed); 401 UnknownToken = MAS refresh, ok.
- 12-21 rq4 done: U1-U8 ok on main AND legacy 1.88 (issue 5 fixed live). E1 BUG(med) Unread filter hides thread-only unread rooms → lane rc-q2 01a29908-8053 (../lattice-qa2-rc-q2): shared thread-unread set in core, filter + mark-all-read + ui any_unread.
- 12-21 rq1 done: A1/A2 switch ok (issue 3 fixed live), A4 long names ok, A5 defaults ok, A6 picker ok. BUGs: A3 med only first account restored after restart, A7 med GIF picker close loses composer focus, E2 low 'account already open' generic error, E7 low own display name stale in menu → lane rc-q3 01a2990a-05e7 (../lattice-qa2-rc-q3).
- 12-21 rq3 done: V1/V4/V5 ok, E1-E3 ok. V2 as tested = both devices SEND a request at once → SDK insert_request cancels both (Element same) — NOT Em's case (dup SAS start inside one flow); brief was ambiguous → retest Em's case (both click start-emoji in same Ready flow) in next wave. V3 mismatch Close-only = Element parity, not a bug. E5 stale verification toasts + honest wording for concurrent-request cancel → lane rc-q4 01a29910-9168 (../lattice-qa2-rc-q4).
- 12-21 merged rc-q4 (c5f399e9) core/ui/gallery --ship OK on branch. New w6 string.
- 12-21 merged rc-q2 (069d9949,b19db007: shared ThreadUnread state, scanner always on, Unread filter/mark-all/next-unread). core/ui/gallery --ship OK.
- 12-21 merged rc-q3: A3 was a DRIVE HARNESS bug (drive host started only FirstSaved core; main.rs already starts one per account) → real app fine; A7 FocusEditor on gif close; E2 ErrorKind::AccountOpen; E7 own profile watcher. core/ui/gallery OK on branch; app touched → app check at end. Waiting rc-q1.
- 12-21 merged rc-q1 (a868fd17 search edit dedupe, 09c11a9f placeholder ellipsis). i18n regen. Running integrated checks core/ui/gallery/app + drive build (/tmp/rcint2).

### 12-21 evening — rq5/rq6 retest, rc3
- rq5 (verification) all ok; E1 (toast click while modal open closes modal first) = Element parity, not fixed.
- rq6 ok except R6 search (server hits kept old words / redacted messages) → ws/rc-s: resolve.rs rechecks only edited text (prefix match), drops redacted, concurrent; E2/E3 narrow composer → ws/rc-c: "More options" overflow below 600 px bar width.
- Integrated checks at 17c31fc8+: core 2243, ui 4113, gallery 926, app 27, all green. rc3 built: ~/Desktop/lattice-rc/lattice-1.0-rc3.
