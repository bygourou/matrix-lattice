# Pilot brief: performance round before release

You are a pilot session for Lattice (repo `/home/guerin/Desktop/element-rust`). Read `AGENTS.md`,
`docs/roles/brief.md`, `docs/testing.md` and `plan/w9-handover.md` ("State" section) first. You run
subagents (Agent tool: `haiku-explorer` for maps, `haiku-implementer` for well-specified changes,
`sonnet-implementer` for hard root causes, fed a Haiku file map first) and judge results.
Never end your turn while subagents run: start them in the background, wait with `get_subagent_result`
(`wait: true`). Work in worktree `~/Desktop/lattice-w11` (`git checkout -B ws/rel-perf main`); never merge
into main, never push. Builds queue on 2 shared slots (other lanes run): be patient, rerun on exit 75.

Goal: Lattice is "fast and smooth (lists are diffs, nothing blocks the UI)". Find and fix the worst
offenders before v1.
1. Measure: `tools/perf ui` and `tools/perf core` (budgets as PERF lines); note every line over budget.
2. Static sweep (Haiku explorers, one per area: timeline, room list, composer, media/images, calls UI,
   settings/search): work done on the UI thread in `update`/`view` that scales with history or list size
   (full-list clones, sorting or formatting per frame, sync file/keyring/disk IO, regex compile per call,
   text shaping of off-screen rows, blocking `block_on`), and core paths that send full lists instead of
   `ListDiff`. Each returns at most 10 suspects with file:line and why.
3. Rank suspects by impact (frequency x cost). Fix the top ones (aim 5-10) on `ws/rel-perf`, each with a
   test or a `tools/perf` budget that shows the gain. Re-run `tools/perf` at the end.
4. Optionally a live check with `tools/drive` (a session name `perf-a`, fresh user; stop only your own):
   a room with a few hundred messages, scroll, switch rooms, type fast; note anything that visibly lags.
Done when: branch committed, `tools/check -p <crate>` green for touched crates, and you end with a report of
at most 15 lines: before/after numbers, what was fixed, what is left (with file:line).
