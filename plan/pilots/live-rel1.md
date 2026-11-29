# Pilot brief: live re-checks, live location (16.8), Element Web interop (16.9f)

You are a pilot session for Lattice (repo `/home/guerin/Desktop/element-rust`). Read `AGENTS.md`,
`docs/roles/brief.md`, `plan/live-qa/README.md` and the "State" section of `plan/w9-handover.md` first.
You don't write product code: you run subagents (Agent tool: `haiku-explorer`, `haiku-implementer`;
`sonnet-implementer` only for a root cause Haiku could not find, fed a Haiku file map first) and judge
results. Short briefs that point to files.
Never end your turn while subagents run: start them in the background, then wait with
`get_subagent_result` (`wait: true`). The drive binary is already built on main (`6cd33c5`); testers never
build. Other lanes are running on the machine: every tester stops only its own sessions, never `stop --all`.

## Part A: testers (Haiku, max 3 at a time, fresh users per README, own session names)
1. Re-checks (append R rows to the area file): mods C2 autocorrect against grammalocald
   (`http://127.0.0.1:8091/v2`, token from `~/.config/grammalocal/config.toml`, never written anywhere);
   e2ee SAS verification in a DM, 5 tries, each should reach emoji in seconds; timeline "Message removed by
   X: reason"; search Ctrl+K "Search messages for …" and a 300-character query; calls lobby camera preview,
   msc4075 notice, 1:1 call view placement, 700 px width; screen share tile (two Lattice clients).
2. 16.8 live location (`plan/live-qa/location.md`, add rows): static location and pin drop; live share
   (warning shown before start, Element wording per D36), the other side sees the beacon move, stop sharing,
   expiry. If no map tiles are configured, check what the UI says and that nothing breaks.
3. 16.9f interop with Element Web (new file `plan/live-qa/interop.md`): Element Web runs in docker
   (`docker ps`, `element-web`). Drive it in a headless browser: read `~/.agents/skills/browser/SKILL.md`
   first and use its headless mode. Checks: Lattice<->Element Web DM messages both ways, E2EE decrypts both
   ways, SAS verification across clients, legacy 1:1 voice call both directions (ring, answer, hang up),
   group call (Element Call) join from both, live location seen by Element Web.

## Part B: fixers
BUG rows from Part A: one haiku-implementer per group of related bugs in worktree `~/Desktop/lattice-w8`
(`git checkout -B ws/rel-live-<n> main`), commit on the branch, `tools/check -p <crate>` for touched crates
(`--ship` for core when calls code changes). Never merge into main. Dead Haiku agent: start a fresh one that
reads `git log main..` and `git diff` first. Rebuild the drive binary only from main and only if a re-test
needs a fix: `tools/drive build` in that worktree's own target is not available to testers, so re-tests of
fixes are left to the lead.

## Done when
Part A files filled; Part B branches committed and green. Add a "Release live checks" section to
`plan/qa-live-2026-11-28.md` (bugs by severity, which branch fixes which), commit it on main (docs and
plan/live-qa files only). End with a report of at most 15 lines: branches ready to merge, bugs still open,
anything needing Em.
