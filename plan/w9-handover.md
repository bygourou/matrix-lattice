# W9 hand-over (lead session, 2026-11-27)

Use this file to resume the lead (W9) role after a context reset. Backlog: `plan/open-points.md`. Calls: `plan/W8-calls.md`.

## State
- `main` = `3a41a90`. Every lane is merged. Last checks on the merged code:
  - core calls `--features calls`: 133 passed
  - ui: 3519 passed
  - gallery: 851 passed (after a rerun, see the flaky test below)
  - app `--features video`: 13 passed
  - platform: 210 passed
- Worktrees: `~/Desktop/lattice-w8` (`ws/w8-calls`) and `~/Desktop/lattice-w12` (`ws/w12-split`). Both are at or behind main and clean.
  All other branches and worktrees were deleted after merging.
- Done in this session:
  - Cleaned up repo, docs and plan.
  - W11 UX batch 2 lanes merged.
  - W12 splits merged: app, composer, extras, room, spaces, right_panel, start_dm, themes, room/tiles, room/actions.
  - W8 merged: 8.2b camera, 8.3 call E2EE, 8.4a in-call view and header buttons, 8.4b lobby, 8.4c incoming toast and ringtone.
- W9 changes made for W8:
  - The runtime builds its context with `with_media`.
  - Core gets `getrandom` and `matrix-sdk/experimental-send-custom-to-device` through the `calls` feature.
  - w8 now owns `room/update.rs`, `i18n/*/w8.ftl` and `plan/features.md`.
- Fixed `crates/platform/tests/packaging.rs`, which looked for `release.yml` in the wrong place. It now reads `.github/workflows/release.yml`.

## Next
1. W8: 8.4 and 8.5 done and built (`calls` enables `screen-capture`; PipeWire in install-deps). Next: manual
   tests by Em (plan/W8-calls.md), the camera self-ending capture gap, then 8.6 legacy VoIP (optional).
2. W11: Notifications panel already existed in the right panel; the dead `screens/notifications` stub was removed
   (`4615723`). W11 leftovers: batch 2 items in open-points.
3. (done) Flaky gallery test fixed in `9ba6a5c`: the streamer flag was read during sync outside `harness::serial()`.
4. W12: next splits are `theme/tokens/mod.rs` (check whether it is generated first) and the core files over 2.5k lines
   (`timeline/registry.rs`, `timeline/poll.rs`, `extras/store.rs`). Core is not in the w12 globs, so grant them first.
5. Release prep: parity audit first pass is `plan/parity-audit.md` (89 done / 19 partial / 9 missing). Done since:
   Sessions Verify per device (`6c453f8`), 6.5b closed by design (D31). Waiting on Em: ship calls by default?
   ship search-index? multi-account scope, chat export scope, room-row "move to space" (what "pin" means there).
   Then changelog, version bump, signing, dry run (9.8).
6. Low value: a lot of text is duplicated across docs; decision IDs are out of order; `settings.json` allows `git commit`.

## How lanes are run (what worked)
- PREFERRED now (pi harness): the lead uses the pi `Agent` tool directly. haiku-explorer for an outline (<=60 lines),
  the lead writes one precise brief to haiku-implementer (foreground, wait_timeout 5400), then haiku-reviewer on the
  diff, small fixes by the lead, then the lead commits/merges. Independent lanes run as background Agent calls in
  other worktrees. 8.4d and the flaky-test fix were done this way at low cost. pi subagents cannot spawn subagents,
  so there is no Opus orchestrator layer: the lead is the orchestrator.
- Older way (Claude CLI):
- Agents run as background `claude -p` processes from a lane's worktree, with the brief on stdin.
  - Orchestrator: `--model claude-opus-5-5`, using the Haiku subagents in `~/.claude/agents`
    (haiku-explorer, haiku-implementer, haiku-reviewer).
  - Mechanical lanes (splits): `--model claude-haiku-5-5` alone.
- Always set `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS=0`. Without it, print mode kills background subagents after 10 minutes,
  which left half-finished work behind.
- Allowed tools: `Read Grep Glob Edit Write Agent TodoWrite "Bash(git *)" "Bash(tools/*)" "Bash(python3 tools/*)"`
  plus ls, grep, rg, find, wc, head, tail, cat and sleep. Pass the prompt on stdin, because `--allowedTools` is variadic and swallows a trailing prompt.
- Big features (calls): one fresh Opus session per feature, started one after another by a shell loop.
  - Prompt = a common brief + a short feature brief.
  - The loop stops unless the output contains `RESULT: done <commit>` and the tree is clean.
  - Each session rewrites its own plan section to about 8 lines. This keeps context small and the plan file from growing.
- The common brief's main rules:
  - One feature per session.
  - Read only AGENTS.md, the orchestrator role and its own plan section.
  - Get outlines from haiku-explorer rather than reading big source files.
  - Wait for subagents in the foreground.
  - Run the full checks once.
  - Merge main into the branch, run check-ownership, commit. Never merge into main or push.
  - Write blockers as "Blocked / needs W9" lines.
  - End the output with a `RESULT:` line.
- The lead (W9) then:
  1. Clears the blockers on the lane branch (Cargo.toml, ownership, runtime wiring, i18n regeneration).
  2. Merges main into it and runs the full checks.
  3. Fast-forwards main.
- i18n regeneration in a worktree needs the reference checkout: `ln -s ../element-rust/reference reference`
  (the link is git-ignored), then `python3 tools/import_element_i18n.py`.
- Warnings like `git ... could not lock .git/config` from the sandbox are harmless.
- The weekly limit on Claude agents can stop a run partway. When that happens, commit the work-in-progress to a side branch
  (`ws/<lane>-<feature>-wip`), reset the lane branch to its last reviewed commit, and give the WIP branch to the next session.
