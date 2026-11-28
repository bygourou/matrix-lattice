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

## State 2026-11-28
- main = `069978d`, green: core --ship 1799, ui --ship 3612, gallery 866, app 19.
- Merged since 2026-11-27: chat export + review fixes; QA batches 1 and 2; W13 T1-T3, T5-T12 (T13 flake already
  fixed, T14 timings now printed by tools/check, T15 not needed: compile is not dominant); W14 multi-account phases
  1a-6 with two review rounds (data-loss guards: account claims before any store erase/open).
- Open: manual tests for Em (calls 8.4b-8.5 in plan/W8-calls.md; multi-account: add second account, switch,
  background notification, sign out one, restart restores both); QA leftovers in plan/qa-2026-11-27.md (image
  bubble 8 px strip, lobby dropdowns "Default" after a choice, Wayland window list); 8.6 legacy VoIP (optional);
  release 9.8 (changelog, version bump, signing, dry run).

## Workflow since D35 (2026-11-28)
- Briefs point to `docs/roles/brief.md` instead of repeating rules. Lanes commit on their ws/ branch.
- Merge with `tools/merge-lane <branch>...` (one check run for the group). Free disk with `tools/prune-targets`.
- Models: Haiku for implementation, testing and code reading; Sonnet for root-cause hunts and tricky core work,
  ideally fed a Haiku explorer's map first. Haiku resume fails ("No API key"): start a fresh agent that reads
  `git log main..` and `git diff` first.
- Big self-contained chunks (a QA wave plus its fixes) run as a separate Pi Web session that drives its own
  Haiku subagents: `tools/pi-session start claude-sonnet-5-5 <brief-file>` (prints the id; visible in the Pi Web
  UI), then `tools/pi-session status|result|send <id>`. `pi -p` has no Agent tool, so it can't do this. Pi Web
  closes idle sessions after 10 min: the pilot waits for its subagents in the foreground, not in the background.
