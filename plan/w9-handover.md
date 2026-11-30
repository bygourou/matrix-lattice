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

## State 2026-11-29 afternoon (read this first after a compaction)
Plan of record: `plan/release-1.0.md` (every known bug and its fate). Order (Em): fix ALL known bugs ->
refactor wave (split big files, measured) -> full QA wave on the release build -> Em's manual pass on the
real window -> tag v1.0.0 (Linux only; Windows soon, macOS later; public announcement at 1.1.0).
- main = `43b9a81a`, 18 commits ahead of origin (push batched: each push costs a CI run on private-repo
  minutes). GitHub: github.com/bygourou/matrix-lattice, private (D37). Linux release dry run passed
  (run 46241867115, 43 min, packages-linux 231 MB; packages not launched yet). Dependabot opened PRs
  (actions group failed the Security job; glib cargo update failed): look at them before the next push.
- Done today: version 1.0.0, CHANGELOG, D36 (codecs, location warning, no auto-update), history rewrite to
  `Emy <86294972+bygourou@users.noreply.github.com>` (backup ~/lattice-backup-before-rewrite.bundle),
  README + screenshots (theme from NASA Cosmic Cliffs; credit says public domain per NASA guidelines),
  `tools/security` + weekly security.yml + Dependabot (vodozemac/ammonia/url bumped), resilience
  (`tools/faultproxy`, `tools/drive --hs`), live location, SAS, perf round, flaky tests, many UX fixes.
- Running lanes (Agent subagents; merge each with `tools/merge-lane <branch>`, then `tools/prune-targets`):
  - `lattice-w11` `ws/rel-ux-a` (sonnet): theme applies live; Offline bar flash under load.
  - `lattice-w15` `ws/rel-ux-c` (sonnet): stable `m.poll.start`; senders shown as @user:server.
  - `lattice-rel-font` `ws/rel-mem` (sonnet): memory without UX loss; proposes a Cargo.toml release-profile
    diff (lto/strip) for the lead to apply.
  - `lattice-rel2` `ws/rel-verify` (sonnet): "Verify this device" toast returns after restart.
  - `lattice-rel3` `ws/rel-live-settings` (sonnet): no restart-to-apply (font, desktop, proxy).
  - `lattice-w8` `ws/rel-a11y` (haiku): keyboard-only flows + large font; writes plan/a11y-v1.md.
  Free worktree: `lattice-w12`. Dead agent (quota): fresh agent, same brief + "read git log main.. and
  git diff first" (Haiku resume fails).
- Queued (start as lanes finish; Q1-Q6 in plan/release-1.0.md): threads, E2EE UX, freshness, calls notices +
  classic-call interop (needs EW config without `use_exclusively`), location map/precision, polls + 10k rooms.
- Not yet verified on screen: settings tab scroll, IRC name width 160 px, upload cancel row behaviour.
- Em preferences learned today: no hard rules (explain costs, let agents judge); restart-to-apply is a no;
  no onboarding tour; every known bug before 1.0; keep plan files as the memory, not session notes.
- Tools: `tools/pi-session start|status|result|send|steer` (top-level Sonnet pilots that run their own
  subagents; steer_subagent does not reach them), `tools/merge-lane`, `tools/prune-targets`,
  `tools/security`, `tools/faultproxy`. Subagent profiles in ~/.pi/agent/agents (sonnet-implementer added).
- Restarting a dead agent: resume fails in Pi Web; start a fresh one from the code on disk. Never paste an
  old session's reasoning into a new agent: the API flags it (`reasoning_extraction`) and kills the agent.
- Quota: the 5-hour limit hit 3 times today; agents die mid-task. Briefs say commit per item.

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
