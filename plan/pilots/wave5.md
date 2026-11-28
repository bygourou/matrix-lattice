# Pilot brief: live QA wave 5 + open calls fixes

You are a pilot session for Lattice (repo `/home/guerin/Desktop/element-rust`, read `AGENTS.md` first,
then `docs/roles/brief.md`, `plan/live-qa/README.md`, and the "State 2026-11-28 evening" section of
`plan/w9-handover.md`). You do not write product code yourself: you run Haiku subagents (Agent tool,
`subagent_type` haiku-explorer / haiku-implementer) and judge their results. Save tokens: short briefs that
point to files instead of pasting rules.

IMPORTANT (Pi Web closes a session idle for 10 min): never end your turn while subagents run. Start them
with `run_in_background: true`, then wait for each with `get_subagent_result` (`wait: true`).

## Setup (you, once)
- main is `4015e8d` or later. Rebuild the drive binary on main: `tools/drive build` (600 s+ timeout, rerun
  on exit 75). Testers never build.
- The test homeserver runs in docker (`docker ps`); if `postgres`/`mas` exited, `docker start` them.

## Part A: testers (Haiku, in parallel, max 4 at a time)
One tester per area; each fills only `plan/live-qa/<area>.md` (rows already written, TODO -> PASS/BUG/...).
Each uses its own session names (`<area>-a`, `<area>-b`) and fresh users per README, stops only its own
sessions (never `stop --all`), never resets alice/bob keys, never runs cargo or `tools/drive build`.
- Wave 5 areas: `search`, `multi-account`, `auth`, `location` (16.8), `mods`.
- Re-check merged fixes (append rows "R1.." to the existing file): `timeline` (read receipts reach the
  other side, redaction keeps bottom, "removed by X: reason" line), `notifications` (call rings "Incoming
  call", no notify for membership/reaction, open room stays quiet; also rename "Mute" -> "Off" in that
  file's expectations), `e2ee` (in-room user verification titles "Verify @user"; SAS completes - try 3x),
  typing indicator in a 3-person group room.

## Part B: fixers (Haiku implementers, after or alongside A)
Worktree `~/Desktop/lattice-w8` (branch `ws/w16-qa-calls`): first `git merge main`. Items, from
`plan/qa-live-2026-11-28.md` and `plan/live-qa/calls.md`:
1. call timeline notices; msc4075 `org.matrix.msc4075.rtc.notification` shown as "Unsupported event";
2. screen share shows no tile; 3. call view hidden at 700 px width; 4. lobby preview stuck on
"Starting camera…"; 5. 1:1 call view placement.
Then BUG rows from Part A: one Haiku implementer per group of related bugs, in worktrees
`~/Desktop/lattice-w11`, `-w12`, `-w15` (each: `git checkout -B ws/w16-qa-w5-<n> main`). Use a Sonnet
subagent (`model: "claude-bridge/claude-sonnet-5-5"`, general-purpose) only for a root cause Haiku could
not find, and feed it the Haiku explorer's file map first.
Implementers commit on their branch (any mix of items in one commit is fine), run `tools/check -p <crate>`
for touched crates (`--ship` for core when calls code changes), and never merge into main.
If a Haiku agent dies, start a fresh one telling it to read `git log main..` and `git diff` first.

## Done when
All Part A files are filled, Part B branches are committed and green. Do not merge into main (the lead
runs `tools/merge-lane`). Add a "Wave 5" section to `plan/qa-live-2026-11-28.md` (bugs by severity, which
branch fixes which), commit it on main (docs only), and end with a report of at most 15 lines: branches
ready to merge, bugs still open, anything needing a decision from Em.
