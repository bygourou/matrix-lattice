# Release QA wave: pilot handoff (2026-12-01)

State after the pilot (Sonnet 5.5) ran Part A and B of the brief. Read with `plan/qa-live-2026-11-28.md`
("Release QA wave" section) and the area files `plan/live-qa/*.md`.

## Done
- Drive binary built from main (cold, 5 min). All testers' rows are in `plan/live-qa/*.md` (sections
  "Release QA wave (2026-12-01)" and "re-test of fixes on ws/qa-int"), uncommitted until the pilot commit that adds this file.
- Fix branches (each green on its own crate): ws/qa-1 upload cancel, qa-2 401 re-auth, qa-3 send queue/retry/Offline,
  qa-4 composer long word, qa-5 missed call, qa-6 kicked room + names, qa-7 display name, qa-8 Offline timing (on top of
  qa-3), qa-9 faultproxy revoked presets (harness only).
- `ws/qa-int` (worktree ~/Desktop/lattice-qa-int, 1684b937) = main + all of them, conflicts resolved
  (decorations.rs send_status, i18n rel.ftl, Place.waiting in message.rs tests). `tools/check -p core --ship`,
  `-p ui`, `-p gallery` pass there. It is the branch to merge; the individual branches are for review only.
- Everything marked "live-confirmed" in the QA section was re-tested on the qa-int binary, except the last qa-8 commit
  (6c51df45: re-armed silence probe every 5 s, STALL_AFTER 50 s), measured by its own fixer (6 `down` runs 5.9-9.8 s, no
  flash in a 10 min slow+load run) but not by a QA tester.

## Left for Em / next session
1. Merge `ws/qa-int` into main (`tools/merge-lane ws/qa-int` or plain merge), regenerate i18n/fr
   (`python3 tools/import_element_i18n.py`), delete worktree lattice-qa-int and branches ws/qa-1..9 after the merge.
2. Decide: idle `/versions` every 5 s (qa-8), Stalled shown after 50 s instead of 40 s, blackhole cut gives Offline in 13-18 s.
3. Optional quick live check of qa-8 on the next release build (`faultproxy down`: Offline <= ~10 s; `slow` 3 min: no flash).
4. Open low bugs (no branch): send_queue "key must be a string" log on redactions; lightbox prev/next; space timeline
   m.space.child rows unverified; update toast untestable headless.
5. Em manual pass (release-1.0.md): real window, GPU, tray, sound, update toast.

## Why it was slow (for planning)
- Each git worktree has its own `target/`: the first `tools/drive build` in a fresh worktree is a cold compile (17 min for
  lattice-qa-int); later builds there were 1.5 min. Re-use the same worktree for integration builds instead of making new ones.
- Two build slots are shared by every lane and fixer, so checks queue. Slow-media tests wait ~100 s per run by design.
- Lesson: for the next wave, build once in the integration worktree early (before fixers finish) so it is warm, and
  give fixers the `tools/check` filter form while iterating.

## Tooling notes
- haiku-explorer subagents have no write tool: they append reports with bash heredocs (worked).
- Resuming an earlier `haiku-implementer` that was started with a model override fails ("No API key"): start a fresh
  agent with `model: claude-bridge/claude-sonnet-5-5:medium` instead.
- `tools/drive stop --fresh` wipes shots/logs; testers copied what they cite to /tmp/qa/evidence (not durable).
