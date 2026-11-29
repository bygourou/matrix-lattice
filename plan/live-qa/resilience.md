Date: 2026-11-29   Commit: TODO   Tester: pilot + 3 testers (groups A, B, C)
Sessions: res-<group>-a, res-<group>-b (through tools/faultproxy, `--hs http://localhost:8018`)

Presets: ok, slow (2-5 s/request), flaky (20 % 5xx/reset), timeout (sync stalls), down, slow-media (20 KB/s).
Always expected: the UI never freezes (`tree` answers < 1 s while waiting), every wait shows progress or a state
("Connecting…", "Offline", retry), nothing lost (drafts, queued messages sent once, in order, no duplicates),
plain-words errors with a retry, recovery alone when the network returns (no restart).

## Group A: connection, sync, restart (tester res-a)
A1 | sign-in on `slow` | start the app with `--hs` proxy, preset slow, sign in | progress shown ("Connecting…"), no freeze, signs in | TODO
A2 | first sync `slow` | fresh user, join a room with history, preset slow | room list fills progressively, a sync state is visible | TODO
A3 | room list + timeline `slow`/`flaky` | open rooms, scroll back, switch rooms | spinners not blank, no freeze, failures retry by themselves | TODO
A4 | `timeout` 2 min then `ok` | preset timeout, wait 2 min, send a message from the other user, set ok | offline/reconnecting state shown, recovers alone, catches up, no duplicate notification | TODO
A5 | server `down` then back | preset down 60 s, then ok | "Offline" state, reconnects alone, state clears | TODO
A6 | restart while `down` | preset down, `restart` the app | opens from cache, shows offline state, then connects when ok | TODO
A7 | UI responsiveness | during slow/timeout/down run `tree` 5 times | each reply < 1 s | TODO

## Group B: sending, editing, media (tester res-b)
B1 | send while `down`, then `ok` | send 3 messages while down, set ok | shown as pending/failed with retry, sent once each, order kept, no duplicates | TODO
B2 | failed send offers retry | `down`, send, wait for failure | plain error + Retry/Cancel; retry works | TODO
B3 | draft kept | type a draft, go `down`, switch room and back, restart | draft still there | TODO
B4 | edit/react/redact `flaky` | do each 5 times | each ends applied once or shows an error with retry; no duplicate reaction | TODO
B5 | image upload `slow-media` | send 2 MB image | progress visible, cancel works, completes, file intact | TODO
B6 | `down` mid-upload | start upload (slow-media), set down, then ok | clear failure + retry, retry completes, no corrupt/duplicate event | TODO
B7 | download `slow-media` | open/save a 2 MB file | progress, cancel, saved file identical (cmp) | TODO
B8 | `down` mid-download | as B7 with down | failure with retry, no partial file left as complete | TODO

## Group C: features under `flaky`/`slow` (tester res-c)
C1 | search | message search under flaky | results or a clear error + retry | TODO
C2 | room directory | open directory under flaky/slow | spinner then list, or error + retry | TODO
C3 | settings saves | change display name, avatar, a room setting under flaky | saved or plain error with retry, UI not stuck in "saving" | TODO
C4 | invite | invite a user under flaky | invited once or error + retry | TODO
C5 | join | join a room from directory/invite under flaky/slow | joined, or error + retry, no ghost room | TODO
C6 | E2EE late keys | A sends encrypted messages while B is `timeout`; then ok | "waiting for message" placeholder then decrypts after keys arrive, no permanent UTD | TODO
C7 | call under `flaky` | start a call (Element Call) with flaky/down | fails clearly within ~30 s, no hang, can retry/hang up | TODO
C8 | create room / DM under slow | create a room, start a DM | progress, no duplicate rooms | TODO
