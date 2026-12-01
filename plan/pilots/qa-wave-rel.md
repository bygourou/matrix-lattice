# Pilot brief: release QA wave (all areas, build of main e4cf290e)

You are a pilot session for Lattice (repo `/home/guerin/Desktop/element-rust`, branch main). Read `AGENTS.md`,
`docs/roles/brief.md`, `plan/live-qa/README.md`, `plan/release-1.0.md` and the first section of `plan/w9-handover.md`.
You write no product code: you run subagents (Agent tool: `haiku-explorer`, `haiku-implementer`; for a root cause
Haiku could not find, `haiku-implementer` with model `claude-bridge/claude-sonnet-5-5:medium`) and judge results.
Never end your turn while subagents run: start them in the background, then wait with `get_subagent_result` (wait: true).
Builds share 2 machine-wide slots: testers never build; you build the drive binary once (`tools/drive build`, from
main, timeout 600000 ms, rerun on exit 75). The test stack (Synapse, MAS, LiveKit, Element Web) is up; classic EW
profile on :18082 if needed (`docs/testing.md`). Testers use fresh users per README, own session names, stop only
their own sessions, never `stop --all`.

## Part A: testers (Haiku, max 3 at a time), one area file each under `plan/live-qa/` (append `R` rows, BUG rows
with steps/expected/got)
Priority re-tests of fixes just merged (each must be confirmed or reported FAIL with evidence):
1. resilience (tools/faultproxy, see resilience.md): B5 slow-media 2 MB upload in an UNENCRYPTED and an ENCRYPTED
   room (after 3 auto retries the row must show failed with Retry/Cancel; Retry works); 401 with MAS -> re-auth state;
   A5 Offline appears within ~10 s and clears within ~2 s of restore; upload cancel x.
2. e2ee: SAS DM verification 5 tries; device-to-device (own account, two sessions) both directions X2; third attempt R4;
   pre-device message shows the UTD placeholder (X5: if it is still missing, capture the exact event JSON via devtools
   or the log and report it); key backup progress; soft-logout re-sign-in.
3. threads: reply in a thread, redact it, restart the app: no stray "Message deleted" in main; thread list; C-13/C-14.
4. timeline: redaction reason line; image bubble without a grey strip in a room with images (blurhash placeholder
   then picture, also scrolling fast); read receipts.
5. spaces/room: X5 explore of a space with a public child as another user (if still empty, record bob's
   /hierarchy response via curl against Synapse with his token and the room's join rule); leave-space confirm dialog;
   no "Unsupported event" rows for m.space.child/parent; a kicked user's open room (name, member count).
6. calls: lobby keeps the chosen mic/speaker/camera on reopen; 1:1 call; group call; missed-call line; screen share
   tile (two Lattice clients); hangup closes the invite line.
7. composer: typing/sending a 2000-char message and a 2000-char single word in rich mode stays responsive.
Then the regular areas not yet covered since the refactor wave (smoke each: auth, room-list, search, media, polls,
location, notifications, user-settings incl. settings tab scroll, IRC name width, composer, mods, multi-account,
update toast/Restart now). Keep each tester's scope to one area file.

## Part B: fixers
For each BUG row: one fixer in its own worktree (`git worktree list`; free ones: lattice-rel-font, lattice-w8,
lattice-w11, lattice-w12, lattice-w15, lattice-rel2, lattice-rel3 — `git switch -C ws/qa-<n> main` after checking
`git status` is clean), commit on the branch, `tools/check -p <crate>` for touched crates (`--ship` for core when
calls code changes). Never merge into main. Dead agent: start a fresh one reading `git log main..` and `git diff`.

## Done when
Area files filled; BUG branches committed and green. Add a "Release QA wave" section to `plan/qa-live-2026-11-28.md`
(bugs by severity, branch per bug, items still unverified) and commit it on main (docs and plan/live-qa only).
Final report <= 15 lines: branches ready to merge, bugs open, anything needing Em.
