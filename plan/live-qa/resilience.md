Date: 2026-11-29   Commit: 4c52fd5 (binary) + faultproxy ec9491b   Tester: pilot + 3 testers (groups A, B, C)
Date: 2026-11-29   Commit: TODO   Tester: pilot + 3 testers (groups A, B, C)
Sessions: res-<group>-a, res-<group>-b (through tools/faultproxy, `--hs http://localhost:8018`)

Presets: ok, slow (2-5 s/request), flaky (20 % 5xx/reset), timeout (sync stalls), down, slow-media (20 KB/s).
Always expected: the UI never freezes (`tree` answers < 1 s while waiting), every wait shows progress or a state
("Connecting…", "Offline", retry), nothing lost (drafts, queued messages sent once, in order, no duplicates),
plain-words errors with a retry, recovery alone when the network returns (no restart).


## Group A: connection, sync, restart (tester res-a)
A1 | sign-in on `slow` | start the app with `--hs` proxy, preset slow, sign in | progress shown ("Connecting…"), no freeze, signs in | BUG(med) | got: signs in on slow, and "Go to your browser to complete sign in" is shown during the browser step. But after Continue the form stays unchanged with no progress text for ~20 s, and one `tree` call in that window took 20.9 s (not reproduced) | shot: -
A2 | first sync `slow` | fresh user, join a room with history, preset slow | room list fills progressively, a sync state is visible | BUG(med) | got: fresh device on slow, room list empty for ~60 s, ~60 s, ~16 s in three runs after sign-in, then the room appears in one step. No sync/progress text in the captures (runs 1-2 used 10-item captures, so not conclusive) | shot: -
A3 | room list + timeline `slow`/`flaky` | open rooms, scroll back, switch rooms | spinners not blank, no freeze, failures retry by themselves | SKIP | why: under flaky, scroll-back reached the room start with no freeze (proxy logged 504 on /messages and 502/503 on presence, all retried by themselves). Room switch not tested: could not make a second room from Home in time | shot: -
A4 | `timeout` 2 min then `ok` | preset timeout, wait 2 min, send a message from the other user, set ok | offline/reconnecting state shown, recovers alone, catches up, no duplicate notification | BUG(med) | got: no offline/reconnecting text during 2 min of timeout (full-tree diff at +45 s: only home-screen texts). After ok, the message sent by res-a-b during the stall appeared in the room list within ~1 s, once, no notification | shot: target/drive/res-a-a/shots/001-a4-timeout-no-state.png
A5 | server `down` then back | preset down 60 s, then ok | "Offline" state, reconnects alone, state clears | ok | got: "Offline" shown ~30 s after down (not at once). After ok, it cleared ~28 s later on the next sync (retry backoff), no restart | shot: -
A6 | restart while `down` | preset down, `restart` the app | opens from cache, shows offline state, then connects when ok | ok | got: after restart the room list is blank for ~5 s, then the cached room appears with "Offline". After ok, the state cleared in ~13 s, no restart; the message sent during the outage was there | shot: -
A7 | UI responsiveness | during slow/timeout/down run `tree` 5 times | each reply < 1 s | ok | got: slow 99-117 ms, timeout 102-129 ms, down 128-160 ms (5 each). One earlier `tree` took 20.9 s during A1's Continue step, see A1 | shot: -

## Bug notes (group A)
- A1 (med): on slow, after clicking Continue on the server screen the form stays as is for ~20 s with no spinner or text. The user cannot tell whether the click registered. Expected: "Connecting…" right after Continue. Separately, `tools/drive start` itself failed on slow ("no browser URL yet"), so the browser step was done by hand with `login`. That is a tool timing issue, not the app.
- A2 (med, tentative): fresh sign-in on slow shows an empty room list with no state for up to ~60 s (one run: ~16 s), then the room appears. Expected: rooms fill as they arrive, with a "Syncing…" or similar state. Needs one full-tree capture during the wait to confirm the absence of state text.
- A4 (med): a 2-minute stall (sync accepted, never answered) shows no offline or reconnecting state at all. The app looks normal while messages are not arriving. Expected: an "Offline"/"Reconnecting" state after ~30 s. Recovery itself is good: immediate on ok, nothing duplicated.
- Tester note (not an app bug): a stray "/invite @resaa:localhost" typed into res-a-b's composer went out with the next message as "resa-41 sent during timeout/invite resaa". Affects only the test room text.
- Also observed: res-a-a's fresh device shows "You need to verify this device for access to historical messages" in place of old messages. Expected for a fresh device with no key backup; not a resilience issue, so history line text was not checked.
- Not run: A3 room switch (only one room existed in res-a-a).

## Group B: sending, editing, media (tester res-b)
B1 | BUG(med) | got: 3 sends while `down`: resb-1 "Failed to send" (Retry/Cancel); resb-2 and resb-3 stayed "Sending…" for 4+ min. After `ok` (sync back at 07:29:01) nothing was re-sent for 2+ min (no send PUT in proxy log, 401 on the first retry). Clicking Retry on resb-1 sent all three (200 at 07:31:05), each once, in order, no duplicates on res-b-b. | shot: target/drive/res-b-a/shots/001-b1-stuck-after-ok.png
B2 | ok | got: under `down` the failed send shows "Failed to send" + Retry + Cancel in plain words (seen within seconds of send); Retry after `ok` sent it once (200). | shot: -
B3 | ok (partial) | got: draft "resb-draft text" still in the composer after `down` + app restart (Offline banner shown). Room-switch leg not run: the test account has only one room (a second room could not be created while down). | shot: target/drive/res-b-a/shots/003-b3-draft-in-room-after-restart.png
B4 | ok (partial) | got: under `flaky`, 5/5 edits applied once each, each shows "(edited)" (proxy: 502/503 on send/typing, SDK retried). Reactions: 👍 on 4 messages, each once (200), no duplicate. Redactions: 1 of 5 done (resb-edit-689 → "Message deleted", 200 once); the remaining 4 were not finished (menu clicks unreliable in the timeline; see note). | shot: target/drive/res-b-a/shots/008-b4-react.png
B5 | BUG(high) | got: `slow-media` 2 MB PNG: upload took 22 s, no % progress, only "Sending…" under the thumbnail. Upload returned 200 but the event was never sent: stuck "Sending…" ~3 min; a second upload then got 401 after ~100 s, with no error and no offline/sign-out state. It went out only after an app restart (send 200 at 07:39:08); res-b-b got the image once. Cancel not tested. | shot: target/drive/res-b-a/shots/012-b5-progress.png, 013-b5-after-401.png
B6 | ok | got: `down` ~20 s into a `slow-media` upload: Offline banner, the pending image turns "Failed to send" with Retry/Cancel (plain words). After `ok`, Retry: upload 200 + one send 200 (07:40:19-20), one image in the timeline. Cancel not tested. | shot: target/drive/res-b-a/shots/015-b6-down-jump.png
B7 | SKIP | got: no download test possible in this harness. "Save" in the image viewer and "Download" on a 2 MB file tile produced no media request in the proxy log and wrote no file to the picked path (the content is served from the local echo, so no network request). | shot: -
B8 | SKIP | got: same as B7 (no download request to fail under `down`, so no partial file to check). | shot: -

Bug notes
- B1 (med): after `down` then `ok`, the first request came back 401 (PUT send 401 at 07:31:05; presence 401 at 07:31:04) and nothing was retried automatically. Messages were not lost, but they stayed "Sending…" (resb-2, resb-3) until a manual Retry. Expected: queued messages go out when the network returns, with a visible state, no click needed.
- B5 (high): with `slow-media`, the image event is stuck "Sending…" after a successful upload; the sync got 401 at 07:36:07 and the app showed no sign-out, re-auth or offline message. Expected: progress percentage during upload, and either a retry or a plain error. Only an app restart sent it (07:39:08). Possibly the access token expired (token refresh is not proxied, see README), so the root cause may be auth rather than the network. The second upload later got a 401 then 200 (07:42:35), so refresh sometimes works; the stuck state is the bug.
- B4 note: the timeline scrolls when reactions are added, so hover-toolbar clicks on the top row missed (resb-0 reaction not applied; not counted). A redaction flow with the "..." menu needed screenshots to target the right message; the remaining 4 redactions were not done.
- Test data: the room is named "res b-qa" (a space was typed by mistake, the spec says res<g>-qa). Harmless for my checks, noted for the record.
- UI responsiveness: every `tree` call during `down`, `slow-media`, `flaky` answered in 0.1-0.15 s (A7-style check), no freeze seen.

## Group C: features under `flaky`/`slow` (tester res-c)
C1 | BUG(med) | got: search "rescfind" under flaky returned results without error (2 hits on first try, 3 after re-search). resc-1, the first message in the room, is missing from results under ok too (checked after set ok), so it is not caused by the network. shot: -
C2 | ok | got: room directory opens under flaky (6 opens, all publicRooms 200, list with Join buttons) and under slow (publicRooms 2.1 s, list shown in about 1 s). No spinner caught in the tree polls. shot: -
C3 | ok (name, avatar) / SKIP (room setting) | got: display name saved under flaky (PUT 200, room event "changed their display name"); avatar uploaded (media upload 200, "Remove picture" shown). Room setting not tested: no Settings entry found in the room info panel or room header in the tree. shot: -
C4 | ok | got: /invite @rescb under flaky produced one invite event ("rescb was invited"), one 503 on keys/query did not block it. shot: -
C5 | ok | got: rescb accepted the invite under flaky: joined on the first click, history shown, one room, no ghost room. shot: -
C6 | ok | got: A sent 3 messages while B's proxy (c2) was timeout. B showed no new messages and no state text during the 40 s stall. After set ok on c2, the 3 messages appeared decrypted within 2 s. No "waiting for message" placeholder was seen (the events arrived with their keys in the same sync). No UTD. shot: -
C7 | SKIP | got: "Join the call" in the room's call lobby. Clicking it had no visible effect within 30 s under flaky (tree showed the same lobby). No /livekit/jwt request in the proxy log, so the call was never attempted. Cause not found. shot: -
C8 | ok (room) / SKIP (DM) | got: room created under slow in about 2 s, one room in the list, no duplicate. DM not tested (time budget). shot: -

Bug notes:
- C1 (med?, not network-caused as far as seen): search for "rescfind" lists resc-2, resc-3, resc-4 but never resc-1 (the first message in the room), with both flaky and ok presets. Expected: all 4 matches. Not confirmed whether it is the local index or paging; no error shown.
- C6 (for group A's A4 too): during a 40 s sync stall on B, no "Connecting…"/"Offline" text appeared, and the composer header kept "resca C3 name is typing…" (stale). Expected: a visible connection state. Recovery alone after set ok: yes.
- C7 (unverified): the call lobby's "Join the call" did nothing visible within 30 s under flaky. Expected: a call attempt that fails within about 30 s with a retry. Needs a second look (maybe the click target is wrong, not verified).
A1 | sign-in on `slow` | start the app with `--hs` proxy, preset slow, sign in | progress shown ("Connecting…"), no freeze, signs in | TODO
A2 | first sync `slow` | fresh user, join a room with history, preset slow | room list fills progressively, a sync state is visible | TODO
A3 | room list + timeline `slow`/`flaky` | open rooms, scroll back, switch rooms | spinners not blank, no freeze, failures retry by themselves | TODO
A4 | `timeout` 2 min then `ok` | preset timeout, wait 2 min, send a message from the other user, set ok | offline/reconnecting state shown, recovers alone, catches up, no duplicate notification | TODO
A5 | server `down` then back | preset down 60 s, then ok | "Offline" state, reconnects alone, state clears | TODO
A6 | restart while `down` | preset down, `restart` the app | opens from cache, shows offline state, then connects when ok | TODO
A7 | UI responsiveness | during slow/timeout/down run `tree` 5 times | each reply < 1 s | TODO

B1 | send while `down`, then `ok` | send 3 messages while down, set ok | shown as pending/failed with retry, sent once each, order kept, no duplicates | TODO
B2 | failed send offers retry | `down`, send, wait for failure | plain error + Retry/Cancel; retry works | TODO
B3 | draft kept | type a draft, go `down`, switch room and back, restart | draft still there | TODO
B4 | edit/react/redact `flaky` | do each 5 times | each ends applied once or shows an error with retry; no duplicate reaction | TODO
B5 | image upload `slow-media` | send 2 MB image | progress visible, cancel works, completes, file intact | TODO
B6 | `down` mid-upload | start upload (slow-media), set down, then ok | clear failure + retry, retry completes, no corrupt/duplicate event | TODO
B7 | download `slow-media` | open/save a 2 MB file | progress, cancel, saved file identical (cmp) | TODO
B8 | `down` mid-download | as B7 with down | failure with retry, no partial file left as complete | TODO

C1 | search | message search under flaky | results or a clear error + retry | TODO
C2 | room directory | open directory under flaky/slow | spinner then list, or error + retry | TODO
C3 | settings saves | change display name, avatar, a room setting under flaky | saved or plain error with retry, UI not stuck in "saving" | TODO
C4 | invite | invite a user under flaky | invited once or error + retry | TODO
C5 | join | join a room from directory/invite under flaky/slow | joined, or error + retry, no ghost room | TODO
C6 | E2EE late keys | A sends encrypted messages while B is `timeout`; then ok | "waiting for message" placeholder then decrypts after keys arrive, no permanent UTD | TODO
C7 | call under `flaky` | start a call (Element Call) with flaky/down | fails clearly within ~30 s, no hang, can retry/hang up | TODO
C8 | create room / DM under slow | create a room, start a DM | progress, no duplicate rooms | TODO

# Re-test rel3 (resilience through faultproxy, rel3 on :8019)
Date: 2026-11-29   Commit: 780570e   Tester: rel3-qa (Haiku 5.5)   Sessions: rs-a (rsa, admin), rs-b (rsb), room rs-qa; proxy FAULTPROXY_NAME=rel3
R-rel3-1 | ok | steps: rs-b accepted the invite; preset down; rs-b sent "rs-r1-1/2/3 down msg ..."; preset ok (no restart) | expected: all 3 go out once, in order | got: rs-a shows rs-r1-1, -2, -3 once each, in order. rs-b showed msg 1 as "Failed to send" with Retry/Cancel while down, then it went out after ok with no click; no duplicates | shot: target/drive/rs-b/shots/001-down-3-pending.png, 002-down-after-ok.png
R-rel3-2 | ok | steps: rs-b Attachment > drop big2mb.png (1.99 MB PNG), Send; preset slow-media (20 KB/s) | expected: completes without restart | got: "Sending…" from 08:57:12 to 09:00:42 (about 3.5 min); image on rs-a, no restart | shot: target/drive/rs-b/shots/003-img-uploading.png, target/drive/rs-a/shots/006-img-received.png
R-rel3-3 | BUG(med) | steps: 2nd 2 MB upload (big2mb-cancel.png) under slow-media, Send; after 40 s tree, hover and right-click on the "Sending…" image | expected: a Cancel for the in-flight upload | got: no cancel control in tree, hover or context menu (only "Sending…"); the upload finished at about 66 s. The attachment "Cancel" exists only before Send | shot: target/drive/rs-b/shots/004-cancel-midway.png, 005-cancel-ctx.png
R-rel3-4 | ok | steps: rs-a sent "rs-r1-4 sent during timeout"; preset timeout; wait 90 s on rs-b; preset ok | expected: offline state, recovers alone | got: rs-b shows "Offline" at 90 s; after ok, "Offline" cleared at once and rs-r1-4 arrived (room list and timeline), no restart | shot: target/drive/rs-b/shots/006-timeout-90s.png, 007-timeout-recovered.png
R-rel3-5 | ok | steps: rs-a fresh sign-in via --hs http://localhost:8019 under preset slow, Continue | expected: "Connecting…" with Cancel | got: "Checking the server…" then "Connecting…" with Cancel; signed in about 21 s later | shot: target/drive/rs-a/shots/002-resil-connecting.png
R-rel3-6 | ok | steps: rs-a first sync after sign-in under slow, room list empty | expected: "Syncing…" | got: "Syncing…" in the empty room list; gone 3 s later when sync finished | shot: target/drive/rs-a/shots/003-resil-empty-syncing.png
R-rel3-7 | ok | steps: rs-a Voice call, lobby "Join" under preset flaky (scrolled lobby to reach Join) | expected: joins or fails within bounded time, no hang | got: "Leave call" visible about 10 s after Join; no hang, no error | shot: target/drive/rs-a/shots/009-call-flaky-join.png
R-rel3-8 | SKIP | steps: rs-b opened the image in its timeline viewer, Save, under slow-media; pre-created /tmp/rel3-media/saved-b.png and pick it | expected: file saved, cmp identical | got: no toast, no notification, file stayed 0 bytes; the harness's pick answers only open dialogs, so the save dialog could not be driven | shot: target/drive/rs-b/shots/009-image-viewer-b.png

Bug note R-rel3-3: the in-flight upload has no cancel affordance in this build, so cancel midway cannot be done (only the pre-send attachment Cancel exists).
Note R-rel3-7: on the lobby the "Join" button is below the fold (lobby scroll area); the first click on "Join the call" (the heading) did nothing; a scroll shows Join.
Note R-rel3-8: no way to drive a native save dialog with the harness; re-run needs a harness change.
