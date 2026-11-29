# W9 hand-over (lead session, 2026-11-27)

Use this file to resume the lead (W9) role after a context reset. Backlog: `plan/open-points.md`. Calls: `plan/W8-calls.md`.

## State
- `main` = `2717188`. Every lane is merged into main.
- Worktrees (`git worktree list`):
  - `~/Desktop/lattice-w8` (`ws/w8-calls`, at main).
  - `~/Desktop/lattice-w11` (`ws/w11-notifications`, `acf1172`): chat export is committed there, not yet on main.
  - `~/Desktop/lattice-w12` (`ws/w12-split`, `68f9bce`).
- Done in this session:
  - Cleaned up repo, docs and plan.
  - W11 UX batch 2 lanes merged.
  - W12 splits merged: app, composer, extras, room, spaces, right_panel, start_dm, themes, room/tiles, room/actions.
  - W8 merged: 8.2b camera, 8.3 call E2EE, 8.4a in-call view and header buttons, 8.4b lobby, 8.4c incoming toast and ringtone, 8.4d, 8.5.
- Decided: D32 (calls and search-index on by default in `app`, chat export scope), D33 (one Core per account).
- W9 changes made for W8:
  - The runtime builds its context with `with_media`.
  - Core gets `getrandom` and `matrix-sdk/experimental-send-custom-to-device` through the `calls` feature.
  - w8 now owns `room/update.rs`, `i18n/*/w8.ftl` and `plan/features.md`.
- Fixed `crates/platform/tests/packaging.rs`, which looked for `release.yml` in the wrong place. It now reads `.github/workflows/release.yml`.

## Next
1. W8: 8.2 to 8.5 done. Next: manual tests by Em (`plan/W8-calls.md`), the camera self-ending capture gap, then 8.6 legacy VoIP (optional).
2. W11: Notifications panel already existed in the right panel; the dead `screens/notifications` stub was removed
   (`4615723`). Chat export is on `ws/w11-notifications` (`acf1172`): merge it. W11 leftovers: batch 2 items in open-points.
3. (done) Flaky gallery test fixed in `9ba6a5c`: the streamer flag was read during sync outside `harness::serial()`.
4. W12: next splits are `theme/tokens/mod.rs` (check whether it is generated first) and the core files over 2.5k lines
   (`timeline/registry.rs`, `timeline/poll.rs`, `extras/store.rs`). Core is not in the w12 globs, so grant them first.
5. Release prep: parity audit first pass is `plan/parity-audit.md` (89 done / 19 partial / 9 missing). Done since:
   Sessions Verify per device (`6c453f8`), 6.5b closed by design (D31). Still waiting on Em: multi-account scope
   (D33 sets one Core per account), room-row "move to space" (what "pin" means there). Then changelog, version bump,
   signing, dry run (9.8).
6. Low value: a lot of text is duplicated across docs (W13 T8 cleans the rules); `settings.json` allows `git commit`.

## How lanes are run
- The lead uses the pi `Agent` tool directly: haiku-explorer for an outline (<= 60 lines), then the lead writes one
  precise brief to haiku-implementer (foreground, wait_timeout 5400), then haiku-reviewer on the diff, small fixes by
  the lead, then the lead commits and merges. Independent lanes run as background Agent calls in other worktrees.
  pi subagents cannot spawn subagents, so there is no Opus orchestrator layer: the lead is the orchestrator.
- Briefs and the orchestrator loop: `docs/roles/orchestrator.md`. Plan file format: `plan/FORMAT.md`.
- i18n regeneration in a worktree needs the reference checkout: `ln -s ../element-rust/reference reference`
  (the link is git-ignored), then `python3 tools/import_element_i18n.py`.
- Warnings like `git ... could not lock .git/config` from the sandbox are harmless.
- The weekly limit on agents can stop a run partway. When that happens, commit the work-in-progress to a side branch
  (`ws/<lane>-<feature>-wip`), reset the lane branch to its last reviewed commit, and give the WIP branch to the next session.

## Incident 2026-11-27 22:16 (machine crash)
167 loose git objects were left empty and the lattice-w8 worktree had emptied files. `ws/w8-calls` pointed at an
empty commit; it was reset to `2717188`, the QA fixes recovered as a patch onto main (`bd0e045`), the empty objects
(unreachable from every branch) deleted, `git fsck` clean. Backups to delete once satisfied:
`~/Desktop/element-rust-git-backup-2026-11-27` (copy of .git before repair), `~/Desktop/lattice-w8-crashed-src.tgz`.

## State 2026-11-28 evening (read this first after a compaction)
- Done today: W14 multi-account (all phases); W13 T5-T7; W15 live-QA harness (`tools/drive`, guide
  `plan/live-qa/README.md`); W16 parity 16.1-16.7 and 16.9 a-e (legacy 1:1 calls, live interop pending);
  live QA waves 1-4 (timeline, composer, room list, media, user settings, room settings, E2EE, spaces, calls,
  notifications, threads, polls) and fix batches 1-3, spaces, E2EE 1. Triage: `plan/qa-live-2026-11-28.md`.
- main = `37edeeb`: wave 5 done (pilot, ~35 min) and its fixes merged (core --ship 1962, ui 3761,
  gallery 883). Report: `plan/qa-live-2026-11-28.md` "Wave 5". auth, multi-account, notifications, typing: pass.
- main = `7073a5c`: + redaction "removed by X: reason" (shows the user id, `by_name` not filled yet) and
  autocorrect key sent as `token` to self-hosted servers (grammalocald at http://127.0.0.1:8091/v2, token in
  ~/.config/grammalocal/config.toml - never commit it). Mods C2 to re-run live after a `tools/drive build`.
- main = `6cd33c5`+: SAS fix merged (crypto/wake.rs pokes the encryption sync; 7/7 live). D36 recorded
  (codecs, location warning, no auto-update in v1: release.yml still enables `updater`, turn it off in 9.8).
- main = `20b6435`+: merged font family override (applies at next start), muted room no ring, redactor
  name, stale Accept cards. `tools/merge-lane` now tolerates tester reports left uncommitted on main.
- Running (2026-11-29 ~07:30, after a 5-hour quota stop at 04:30):
  - Merged ~08:30: live location (beacons relate to the share core started; Stop on own tile; expiry
    ticks; drive restart keeps the position env) - 16.8 ticked; live redaction reason (event cache).
    Small: the "removed" placeholder sits outside the bubble column; live-location bar background colour.
- Merged ~09:00 (`780570e`): resilience pilot: `tools/faultproxy` + `tools/drive --hs` (README), send queue
  re-enabled after outages (2-15 s backoff), stalled-sync state + sign-in "Connecting…" + "Syncing…", call
  join timeouts, search re-index. UI never froze in 23 scenarios. Open: 401 on sync after slow upload shows
  nothing (maybe harness: MAS not proxied); Offline shows/clears ~30 s late (SDK retries); downloads under
  bad network untested.
- 2026-11-29 ~09:20: history rewritten (D37), pushed to github.com/bygourou/matrix-lattice (private);
  README, SECURITY, issue/PR templates; description, topics. Linux release dry run = run 46241867115
  (Haiku watcher). CI didn't trigger on the first push: check it runs on the next push.
  Security (~10:15): `tools/security` (cargo-deny, zizmor, gitleaks, unsafe grep) + weekly `security.yml` +
  monthly Dependabot; vodozemac/ammonia/url bumped (RUSTSEC-2026-0510 reachable crash); Dependabot alerts and
  security updates enabled. Running: README pilot `01a22666-9c35-…` (`plan/pilots/readme1.md`, steered: theme
  from an image, compare to Em's Element Desktop Nightly) in `lattice-w8` `ws/readme`.
  Open: upload has no cancel control (med); "replaced room" banner uses the same navy token; README needs a
  real screenshot (a demo account with clean rooms, not alice).
- Then: classic 1:1 call interop needs an EW config without `use_exclusively`; tag dry run; Em's manual tests.
- Merged ~07:20: perf round (`ws/rel-perf`: backfill page = one tiles sync, link-free bodies skipped, e2e
  restart hang), all extras flakes (`ws/rel-flaky`), user menu / thread Remove / location tabs (`ws/rel-ui2`).
  Perf left (file:line in the pilot report, perf1 session): 10k-room new event ~17 ms (tiles/update.rs:121,362),
  call video frame copy (call/mod.rs:477), composer draft save copies attachments (composer/mod.rs:848),
  search resends whole list (search/mod.rs:525).
- Merged: live-check pilot's 5 branches (`d83745f`): call layout fixes, moderator Remove, MatrixRTC member
  events hidden + declined/hangup notices, live-location reason, screen-share tile. Passed live: SAS 5/5,
  search, autocorrect, lobby preview, Lattice<->EW messages/E2EE/SAS/voice call/group call.
- After release (needs design): group call "ended" notice and missed-call notice without hangup; pin drop
  has no map; EW shows rounded coordinates.
- Merged since: release prep (no updater, D36 plugin set, CHANGELOG), version 1.0.0 (`55914d5`, Em), OIDC
  re-sign-in = harness bug (drive replayed the old URL; fixed in drive_client.py), http revocation WARN quiet.
  Small UX: user menu "Sign out" needs scrolling at 800 px height.
- Then: tag dry run (release.yml on CI), Em's manual tests. Left low: threads C-14/C-16, undisclosed
  poll tallies, pre-device UTD, space hierarchy snapshot, BackupProgress UI.
- Still open: screen share tile (needs a live run), search 300-char blank area (unreproduced), mods C2/C6
  (need a LanguageTool key) and C8 (`login modsa` refused 3x); pre-device UTD; space hierarchy snapshot
  (core design call); undisclosed poll tallies; threads C-14, C-16; BackupProgress has no UI consumer.
- Next: merge the two lanes, then 16.9f live interop with Element Web (Element Web side: headless
  browser per `~/.agents/skills/browser/SKILL.md`, read it first), then release 9.8.
- Em: restart Pi Web from a fresh terminal (nothing running now) so `PI_WEB_IDLE_TIMEOUT_MS=7200000`
  (~/.bashrc) applies. Leftover test session "Test session from the lead" can be deleted.
- Open decisions: none new. Known: three flaky extras logout tests (open-points); the font family override
  (Appearance) is not built; contract request w16-1 declined.

## Workflow since D35 (2026-11-28)
- Briefs point to `docs/roles/brief.md` instead of repeating rules. Lanes commit on their ws/ branch.
- Merge with `tools/merge-lane <branch>...` (one check run for the group). Free disk with `tools/prune-targets`.
- Models: Haiku for implementation, testing and code reading; Sonnet (`subagent_type: sonnet-implementer`)
  for root-cause hunts and tricky core work,
  ideally fed a Haiku explorer's map first. Haiku resume fails ("No API key"): start a fresh agent that reads
  `git log main..` and `git diff` first.
- Big self-contained chunks (a QA wave plus its fixes) run as a separate Pi Web session that drives its own
  Haiku subagents: `tools/pi-session start claude-sonnet-5-5 <brief-file>` (prints the id; visible in the Pi Web
  UI), then `tools/pi-session status|result|send <id>`. `pi -p` has no Agent tool, so it can't do this. Pi Web
  closes idle sessions after 10 min: the pilot waits for its subagents in the foreground, not in the background.

## Pi Web restart pitfall (2026-11-28)
A Pi Web restart can rewrite a resumed session's tool list (seen: read/bash/edit/write dropped, line
"toolsRemoved" in the session file). Fix once the session is idle:
`curl -X POST $PI_WEB/api/agent/<id> -d '{"type":"set_tools","toolNames":["read","bash","edit","write"]}'`
(built-in names only; it refuses while the session is running, so send it from a background agent that retries).
