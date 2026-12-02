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
   (D33 sets one Core per account), room-row "move to space" (what "pin" means there). Then changelog, version bump (done: 1.0.0),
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

## State 2026-11-30 night (newest; Em: lead runs everything to release-ready, applies its own recommendations)
- Running (background Agent): ws/ref-core (lattice-w12), ws/ref-ui (lattice-w11), ws/ref-ui2 (lattice-w15) refactor
  lanes (rules plan/pilots/refactor-common.md); ws/rel-image-strip (lattice-rel2, sonnet, B6); ws/rel-b3-upload
  (lattice-rel3, sonnet, B3). After the refactor lanes merge: B1, B2, B4, B5 of plan/release-1.0.md, then QA wave.
- T14 measured (W13); T15 crate split deferred after 1.0. B1 decided by the lead: fix it (thread membership storage).

## State 2026-11-30 evening
Plan of record: `plan/release-1.0.md` (every known bug and its fate; Q1-Q6 lanes). Order (Em): fix ALL known
bugs -> refactor wave (split big files, measured by build/check time) -> full QA wave on the release build ->
Em's manual pass -> tag v1.0.0 (Linux packages only, D38: Windows/macOS set up, CI trigger on in 1.0.1; public announcement at 1.1.0).
- main = see `git log`; many commits ahead of origin (push batched; each push costs CI minutes on the private
  repo). Repo github.com/bygourou/matrix-lattice (private until after 1.0.0).
- Merged since 11-29: verify banner (Later persisted 2 days per device), stable polls + member names,
  a11y v1 (plan/a11y-v1.md), live system font + "Restart now" for the rest, live themes + Offline debounce,
  freshness (reachability probe on /versions: Offline clears ~1 s after restore), E2EE UX (backup progress,
  OIDC re-sign-in after soft logout), threads (C-16 fixed, C-14 Threads list), calls (group "ended", missed
  call / No answer, classic 1:1 interop with EW passes; EW classic config on :18082, profile `classic`).
- Auto-update is BACK for v1 (Em, D36c reversed, decisions.md updated): AppImage/.exe/macOS self-update;
  deb/pacman/Flatpak never; MSI never (marker folder `installed-by-msi` next to the exe). minisign key
  generated by the lead without reading it: ~/.config/lattice-release/updater.key{,.password,.pub}; GitHub
  secrets CARGO_PACKAGER_SIGN_PRIVATE_KEY(+_PASSWORD), repo var LATTICE_UPDATE_PUBKEY. Em must back up the 3
  files. Signing only on tags in a dedicated step; latest.json via packaging/tools/make_update_manifest.py.
  Unverified until a real tagged release (and repo public for downloads).
- Running lanes (merge with `tools/merge-lane <branch>`, then `tools/prune-targets`):
  - memory lane merged (01068be8): idle 125 -> 48 MB, peak ~275 -> ~230 MB; decoded pictures capped at
    64 MiB off screen (QA: fast scroll back in a photo room, placeholder flash?). No Cargo.toml change.
    Open: drive's headless renderer seems to be wgpu, not tiny-skia (docs/perf-readme.md may be wrong).
  No lane running: next is the refactor wave.
  All other bug lanes (Q1-Q6) are merged: location (pin-drop map, full-precision beacons), polls
  (undisclosed tallies not reproducible, hidden correctly), 10k room new event 16 ms -> 1.7 ms.
  Free worktrees: lattice-rel-font, lattice-w11, lattice-w12, lattice-w15, lattice-w8, lattice-rel2, lattice-rel3.
- Pending Em decision: redacted thread replies show "Message deleted" in the main timeline after restart
  (needs Lattice-side thread membership storage) — in release-1.0.md "Known, not fixed".
- Next after the lanes: refactor wave, then QA wave (include: settings tab scroll, IRC name width, upload
  cancel row, pin-drop map drag-to-pan and Share button below the fold on small windows, Restart now relaunch, update toast, space directory live refresh).
- 10k append path + call lines: merged by hand (a6d8fa39); no test yet that a hangup arriving by append
  closes the invite line. Add one in the refactor/QA wave.
- Lessons today: resume of a subagent fails in Pi Web -> start fresh from the code on disk; never paste an
  old session's thinking into a new agent (API flags `reasoning_extraction`); agents must never grep $HOME
  (crawled ~/SeaDrive; rule now in docs/roles/brief.md). The shared test Synapse lost its data once mid-run
  (cause unknown; MAS kept accounts; `mas-cli manage provision-all-users` + reseed restored it).
- Em preferences: no hard rules (explain costs); restart-to-apply is a no; no onboarding tour; every known
  bug before 1.0; plan files are the memory.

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
