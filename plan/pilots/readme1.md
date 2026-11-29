# Pilot brief: a README that makes people want Lattice

You are a pilot session for Lattice (repo `/home/guerin/Desktop/element-rust`). Read `AGENTS.md`,
`docs/roles/brief.md`, `plan/live-qa/README.md`, `README.md`, `CHANGELOG.md` and `plan/features.md` first.
You run subagents (Agent tool: `haiku-explorer` for surveys, `haiku-implementer` for scripted work) and you
judge the screenshots yourself (read the PNGs). Never end your turn while subagents run (background +
`get_subagent_result` with `wait: true`). Work in worktree `~/Desktop/lattice-w8`
(`git checkout -B ws/readme main`); commit often; never merge into main, never push. Other lanes use the
machine: stop only your own drive sessions, never `stop --all`; builds queue on shared slots.

## Goal (Em)
Rewrite `README.md` for humans choosing a Matrix client: why Lattice instead of Element or another
client, shown with real screenshots and real numbers. Em's main selling points: deep customisation and
theming, speed, low memory. Find more: survey what Lattice has that Element Desktop lacks or does worse
(e.g. multi-account, native Element mods: streamer mode, message logger, autocorrect…, scheduled send,
chat export, offline resilience, no Electron, custom themes, layouts, compact mode, fonts). Verify each
claim in the code or the plan files (an explorer per area); never claim what isn't on main.

## Screenshots (real app via `tools/drive`, not gallery widgets)
1. Stage a clean demo: a fresh set of demo users (e.g. `demo-ana`, `demo-ben`, `demo-chloe`; create them
   the way `testing/seed.sh` does, or extend it with an idempotent `testing/seed-demo.sh`) with a few
   realistic rooms and a space (a project team, friends, a public community), real-looking conversation
   (replies, reactions, an image, a poll, a thread, a code block), avatars if the seed can set them.
   No QA rooms, no test names, nothing private.
2. Shots at 1280x800 (drive `resize`, `shot`): the main window in light and dark; two or three custom
   themes side by side (theme settings page plus the result); the layouts (bubble, IRC, compact); the
   mods/customisation settings; a call or multi-account view if it looks good headless. Dismiss toasts
   ("Verify this device": verify or close it) before shooting. Pick the best, crop nothing important,
   keep each PNG small (optimise with any tool already installed, e.g. `optipng`/`pngcrush` if present,
   else as is). Commit them under `docs/screenshots/`.

## Numbers (honest, reproducible)
Measure Lattice in a release build: idle RSS after sync on the demo account, cold start time to an
interactive room list, and binary/install size (`tools/perf core` has cold-start and idle-RAM budgets:
read how it measures and reuse it). For comparison, measure Element Web on the same account in headless
Chromium from the test stack (read `~/.agents/skills/browser/SKILL.md`, headless mode; sum the RSS of all
browser processes) and label it clearly ("Element Web in Chromium, as a stand-in for Element Desktop,
which also runs on Chromium via Electron"). State machine, method and date under the table. No numbers you
didn't measure.

## README shape
Hero line and one screenshot at the top; "Why Lattice" in 4-6 short benefit-led points with the numbers;
a screenshot gallery (themes, layouts, dark/light); features grouped briefly (link CHANGELOG for the full
list); install; build from source; contributing; licence. Friendly, concrete, no hype words, no emoji walls.
Keep it under ~150 lines of markdown.

## Done when
Branch committed (README, screenshots, demo seed script, measurement notes in `docs/perf-readme.md`).
End with a report of at most 12 lines: the selling points chosen, the numbers, anything that looked bad
on screen and should be fixed before the README goes public.
