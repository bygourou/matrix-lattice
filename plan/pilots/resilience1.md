# Pilot brief: Lattice under a bad network (slow server, timeouts, outages)

You are a pilot session for Lattice (repo `/home/guerin/Desktop/element-rust`). Read `AGENTS.md`,
`docs/roles/brief.md`, `plan/live-qa/README.md` and the "State" section of `plan/w9-handover.md` first.
You run subagents (Agent tool: `haiku-explorer`, `haiku-implementer`; `sonnet-implementer` for the harness
piece and for root causes Haiku could not find, fed a Haiku file map first) and judge results.
Never end your turn while subagents run: start them in the background, wait with `get_subagent_result`
(`wait: true`). Commit often: a quota limit may stop you or your agents at any time; a fresh agent then
reads `git log main..` and `git diff` and continues. Other lanes run on the machine: testers stop only their
own drive sessions, never `stop --all`. Never merge into main, never push.

Goal (Em): the app must behave well in imperfect situations: a slow server, requests that time out, the
server down then back, a dropped connection mid-upload. "Well" means: the UI never freezes or blocks, every
wait shows progress or a clear state ("Connecting…", "Offline", retry), nothing is lost (drafts, queued
messages are sent once the server is back, no duplicates), errors are shown in plain words with a retry,
and the app recovers on its own when the network returns, without a restart.

## Step 1: fault harness (sonnet-implementer, worktree `~/Desktop/lattice-w11`, `git checkout -B ws/rel-faults main`)
`tools/faultproxy`: a stdlib-only Python reverse proxy (no new dependency) listening on e.g. 8018 and
forwarding to the test homeserver at `http://localhost:8008`, controlled at run time by a JSON file
(e.g. `target/faultproxy/rules.json`, re-read on change): per path-prefix rules for added latency, jitter,
a fraction of requests failing with 502/503/504 or a reset connection, a stall (accept then never answer),
a bandwidth cap (for uploads/downloads), and a global "down" switch. `tools/faultproxy set <preset>`
presets: `ok`, `slow` (2-5 s per request), `flaky` (20 % errors), `timeout` (sync stalls), `down`,
`slow-media` (uploads/downloads at 20 KB/s). Check the discovery path: if the client learns other URLs
from `.well-known`/`/versions`/MAS metadata that bypass the proxy, rewrite them in the proxy so all
traffic goes through it (or document what bypasses it). Document in `plan/live-qa/README.md`: how to start
a drive session through the proxy (`tools/drive` support for a homeserver URL, e.g. `--hs`), and the presets.
Commit; this branch is the base for step 3 fixes.

## Step 2: testers (Haiku, max 3 at a time, fresh users, own session names, new file `plan/live-qa/resilience.md`)
Write the rows first (scenario | steps | expected), then run them. At least: sign-in on a slow server; first
sync slow; room list and timeline while `slow`/`flaky`; sending messages while `down`, then `ok` (queued,
sent once, order kept, failed ones offer retry); edit/react/redact while flaky; upload and download of an
image/file under `slow-media` and with `down` mid-upload (progress, cancel, retry, no corrupt file);
`timeout` on sync for 2 min then `ok` (recovers alone, catches up, no duplicate notifications); app restart
while `down` (opens from cache, shows offline state); search, room directory, settings saves, invite, join
under `flaky`; E2EE: decryption of messages received while keys arrive late; a call while `flaky` (fails
clearly, no hang). Also watch the UI responsiveness (`tools/drive <n> tree` answers quickly while waiting).

## Step 3: fixers
BUG rows: haiku-implementer per group (worktree `~/Desktop/lattice-w12`, `git checkout -B ws/rel-res-<n>
ws/rel-faults`), sonnet-implementer for hangs/races. Each fix with a test (core: a mocked server with
delays/errors, e.g. wiremock if core tests already use it). `tools/check -p <crate>` for touched crates.

## Done when
`resilience.md` filled, branches committed and green. Commit `plan/live-qa/resilience.md` and a
"Resilience" section in `plan/qa-live-2026-11-28.md` on main (docs only). End with a report of at most 15
lines: branches to merge (in order), bugs still open by severity, anything needing Em.
