# Live QA: search
Date: 2026-11-28   Commit: ccdfe18   Tester: haiku-search
Sessions: search-a, search-b (users searcha / searchb, fresh; see notes)
C1 | BUG(med) | steps: alice: click "Search" (the field at top-left, "Ctrl + K"); type "polish"; tree 15 | expected: the search results show the message from General with its room name | got: top-left Search opens the Quick switcher, which lists rooms/people only; "polish" → "No results" (message hits only in room "Search messages" panel, see bug note) | shot: target/drive/search-a/shots/002-c1-quick-switcher-polish.png
C2 | ok | steps: alice: search "zzzz-no-match"; tree 10 | expected: an empty state ("No results" or similar), no crash | got: "No results" shown under the query, no crash (first query; later re-query lost the row, see notes) | shot: target/drive/search-a/shots/005-c2-nomatch.png
C3 | ok | steps: alice: search with an empty string (type nothing; key enter) | expected: nothing happens or results are cleared; no crash | got: Enter on the empty field closed the Quick switcher; no crash | shot: -
C4 | BUG(low) | steps: alice: search 300 characters | expected: no crash; empty state or results | got: no crash, but the switcher shows neither results nor an empty state (blank under the input) | shot: target/drive/search-a/shots/006-c4-300chars.png
C5 | ok | steps: alice: search "Été" (unicode); search "שלום"; search "🙂" | expected: each query runs; no crash; garbled text is a BUG | got: all three typed and shown intact in the field (tree text exact); no crash; no "No results" row appeared for them (see notes) | shot: target/drive/search-a/shots/007-c5-unicode-emoji.png
C6 | ok | steps: alice: search "hello"; click a result (tree shows its text); wait "Hello from alice" 10 | expected: the room opens at the message (the timeline shows it) | got: searched "hello" in room "Search messages" (top-left gives no message hits); clicked "search-2 Hello from searcha"; room opened with that message highlighted | shot: target/drive/search-a/shots/012-c6-open-at-message.png
C7 | ok | steps: alice: search "polish", then clear (key a ctrl; key backspace) | expected: the search clears; the room list returns | got: cleared to "Type a query and press Enter to search."; room list unchanged (search-qa) | shot: target/drive/search-a/shots/013-c7-cleared.png
C8 | BUG(low) | steps: alice: search "polish" quickly, type "x" after, then key escape | expected: no stale results; Escape closes the search | got: Escape closes the search; but after typing "x" the old "polish" hits stay listed until Enter (Enter then gives "No messages found") | shot: target/drive/search-a/shots/014-c8-stale-before-enter.png
C9 | ok | steps: alice: resize 700 800; open search; tree 10; resize 1280 800 | expected: the search panel fits; results readable | got: Quick switcher and message search panel both fit and read clearly at 700x800; back to 1280x800 fine (Room info panel at 700 hides the timeline, see notes) | shot: target/drive/search-a/shots/016-c9-narrow-switcher.png, target/drive/search-a/shots/017-c9-narrow-msgsearch.png
C10 | ok | steps: bob: send "findme qa" in General; alice: search "findme" | expected: alice finds bob's message | got: searchb sent "search-3 findme qa" in search-qa; searcha's room "Search messages" for "findme" found it (top-left search does not, see C1) | shot: target/drive/search-a/shots/004-c-msgsearch-findme.png

## Bug notes
- C1 (med): The top-left Search (Ctrl+K) is the Quick switcher; it searches room and people names only. Message text ("polish", "findme") returns "No results". Message search works from the room header "Search messages" icon (This room / All rooms). Workaround: use the room panel. Expected per the check: message hits in the switcher.
- C4 (low): A 300-character query in the Quick switcher shows an empty area; no "No results" line, no results.
- C8 (low): In the message search panel, editing the query ("polish" → "polishx") keeps the previous results on screen until Enter is pressed. The field shows the new text while the list shows old hits.
- Not counted (unresolved): the Quick switcher's "No results" row showed for the first "zzzz-no-match" query (shot 005) but was absent on later identical queries and for "Été" / "🙂" (shots 007-009). Not reproduced cleanly; possible intermittent empty-state rendering. Worth a look by whoever owns the switcher.
- Layout (not a search check): at 700x800 opening Room info takes the whole right side and hides the timeline (shot target/drive/search-a/shots/015-c9-narrow-search.png).

## Notes on the run
- Used fresh users searcha / searchb (not alice/bob) and sessions search-a / search-b, as instructed. General was not used.
- The seeded messages were made by the testers in their own private room "search-qa" (created by searcha, invited searchb, accepted): "search-1 polish ok", "search-2 Hello from searcha" (searcha), "search-3 findme qa" (searchb). Checks that named alice, General or "Hello from alice" were run with these equivalents.
- Stopped both sessions with `stop --fresh` at the end.

Re-check Commit fe7593f   Date: 2026-11-29   Tester: rc1-qa (Claude, claude-haiku-5-5)   Sessions: rc1-a (rc1a), rc1-b (rc1b)
R4 | ok | steps: rc1-a: Ctrl+K, typed "rc1-r4 hello": clicked "Search messages for “rc1-r4 hello”" → message panel "No messages found". Then Ctrl+K, 300-char query (rc1-r4- + 293 x): switcher showed the "Search messages for …" entry and "No results", no blank area; clicked the entry → "No messages found"; closed, opened the room; UI responsive | expected: entry shown and working; 300 chars: no blank area, no crash, UI usable | got: as expected, no crash; the earlier blank-area issue (C4) did not reproduce | shot: target/drive/rc1-a/shots/014-r4-300chars.png

## Release QA wave (2026-12-01)
Date: 2026-12-01 Commit: e4cf290e Tester: qa-agent (claude-haiku-5-5)
Sessions: qa1-a (qa1a), qa1-b (qa1b), both --fresh; stopped with --fresh at the end. Room used: qa1-qa (private, qa1a admin, qa1b joined); messages "qa1-11 msg 1..5" sent by qa1a.
R1 | ok | steps: qa1-a: Ctrl+K (Search); type "msg 3" | expected: a route into message search (2026-11-28 C1 said switcher returned no message hits) | got: switcher shows "Search messages for "msg 3"" entry plus "No results" for messages directly; the entry is the route to message hits | shot: target/drive/qa1-a/shots/022-s-ctrlk.png
R2 | ok | steps: qa1-a: room search panel, "This room", type "msg 3" | expected: hit "qa1-11 msg 3" | got: hit "qa1-11 msg 3" (context "qa1a: qa1-11 msg 4"). The earlier find miss was a text-match artifact; the shot shows the hit | shot: target/drive/qa1-a/shots/014-s-msg3.png
R3 | ok | steps: qa1-b: room search "msg 3" | expected: bob sees the same hit | got: same hit "qa1-11 msg 3" | shot: target/drive/qa1-b/shots/016-m-bob.png
R4 | ok | steps: qa1-a: "zzzz-no-match" | expected: empty state, no crash | got: "No messages found" | shot: target/drive/qa1-a/shots/015-s-nomatch.png
R5 | ok | steps: qa1-a: "Été 🙂 שלום" | expected: runs; text intact; no crash | got: "No messages found"; text intact | shot: target/drive/qa1-a/shots/016-s-unicode.png
R6 | ok | steps: qa1-a: 300-char query | expected: no crash; empty state | got: "No messages found"; no crash | shot: target/drive/qa1-a/shots/017-s-300.png
R7 | ok | steps: qa1-a: Enter on empty query | expected: placeholder; no crash | got: "Type a query and press Enter to search." | shot: target/drive/qa1-a/shots/018-s-empty.png
R8 | ok | steps: qa1-a: click "qa1-11 msg 3" result | expected: room opens at the message | got: room opens with "qa1-11 msg 3" found on screen. First click missed; the retry at the result position worked | shot: target/drive/qa1-a/shots/023-s-open-at2.png
R9 | ok | steps: qa1-a: "msg 3" results shown, then type "x" | expected: old hits cleared, no stale list | got: old hits cleared when "x" typed (2026-11-28 C8 did not reproduce) | shot: target/drive/qa1-a/shots/020-s-stale.png
R10 | ok | steps: qa1-a: "All rooms" scope | expected: results across rooms | got: "All rooms" returns results | shot: target/drive/qa1-a/shots/024-s-all2.png
R11 | ok | steps: qa1-a: Ctrl+K, type "msg 3" then Escape | expected: Escape closes; no crash | got: switcher closes | shot: target/drive/qa1-a/shots/022-s-ctrlk.png

## Bug notes
- None confirmed in this pass. 2026-11-28 C1 (switcher message hits) is now a route to message search, not a direct hit list; logged as R1 ok. 2026-11-28 C4 (300-char blank area) and C8 (stale results) did not reproduce here.

## Harness notes
- The switcher's "Searching..." state can be on screen when a shot is taken; wait before reading.

## Final release QA (2026-12-02)
Date: 2026-12-04   Commit: 7a8edae5 (ws/qa2-int)   Tester: q2e2
Sessions: q2e2-a (q2e2a, --fresh), q2e2-b (q2e2b, --fresh). Room used: q2e2-qa (private; q2e2a admin, q2e2b joined). General not used. Only q2e2-a was used for search; q2e2-b was not used for search checks.
C1 | ok | steps: q2e2-a Ctrl+K (top-left Search); type "notify" | expected: switcher lists rooms and people, and a route into message search (per the R1 note) | got: switcher lists q2e2-qa and a "Search messages for" route; no message hits directly in the switcher | shot: target/drive/q2e2-a/shots/019-s1-switcher-room.png
C2 | ok | steps: q2e2-a room message search, "zzzz-no-match" | expected: empty state, no crash | got: "No messages found" (repeated on a second run) | shot: target/drive/q2e2-a/shots/022-s4-nomatch.png, 024-s4-nomatch2.png
C3 | SKIP | steps: Enter on an empty query | expected: nothing happens or results clear | got: not run this pass | shot: -
C4 | ok | steps: q2e2-a message search, 300-character query "a" x 300 | expected: no crash; empty state or results | got: "No messages found"; no crash; no blank area in the message panel. (The Quick switcher's 300-char case was not rechecked) | shot: target/drive/q2e2-a/shots/025-s5-300chars.png
C5 | SKIP | steps: unicode queries | expected: each runs and text intact | got: not run this pass (covered by the 2026-12-01 R5 row) | shot: -
C6 | SKIP | steps: click a result; room opens at the message | expected: room opens at the message | got: not run this pass | shot: -
C7 | SKIP | steps: clear the query | expected: search clears; room list returns | got: not run this pass | shot: -
C8 | SKIP | steps: type after results, then Escape | expected: no stale results | got: not run this pass (see X1 for a different staleness case) | shot: -
C9 | SKIP | steps: narrow window; search | expected: panel fits | got: not run this pass | shot: -
C10 | SKIP | steps: other user's message found by search | expected: the other user's message is found | got: not run this pass (no message from q2e2-b sent for search) | shot: -
X2 (extra, scope check) | ok | steps: q2e2-a message search "notify" with scope "This room" on the DM, then scope "All rooms" | expected: hits in the scope selected | got: "This room" on the DM returns the DM hit; "All rooms" returns the DM hit plus three q2e2-qa hits; "Local index up to date" shown | shot: target/drive/q2e2-a/shots/020-s2-msgsearch-notify.png, 021-s3-allrooms-notify.png
X1 (extra, new-message staleness) | BUG(low) | steps: q2e2-a message search for "stale17" (no match); q2e2-a sends "q2e2-17 stale17" in q2e2-qa; the search panel still shows the old result; re-run "stale17" | expected: an open search reflects the new message (or prompts to re-run) | got: panel still shows "No messages found" after the message was sent; the message was found only after re-running the query. Not reproduced for the "x"-after-query case (C8) | shot: target/drive/q2e2-a/shots/027-s7-stale-check.png, 028-s8-stale-before.png, 030-s9-stale-after.png, 031-s10-stale-rerun.png
Notes (not filed as BUG):
- In the message search field, typing did not register until the input was clicked (`click "#input"`). Tester harness note; the field works after the click.
- Shot 020 and 021 are the "notify" searches, and the q2e2-qa hits match the messages sent in the room.

## q2jb re-test (2026-12-02)
Date: 2026-12-04   Commit: 10667083 (ws/qa2-int)   Tester: q2jb (claude-haiku)
Sessions: q2jb-a (q2jba), q2jb-b (q2jbb), q2jb-c (q2jbc), all --fresh. Room: q2jb-qa (private; 3 members). Searches were run on q2jb-a. Seeds: q2jba "q2jb-6 Hello from q2jba"; q2jbb "q2jb-10 findme qa". Rows C1, C2 and C4 were not in this brief and were not run.
C3 | ok | steps: q2jb-a click Search (Quick switcher); Enter on the empty field | expected: nothing happens or results clear; no crash | got: the switcher closed on Enter; no crash | shot: target/drive/q2jb-a/shots/016-c3-empty-enter.png
C5 | ok | steps: q2jb-a room search "This room"; type "Été", Enter; "שלום", Enter; "🙂", Enter | expected: each query runs; text intact; no crash | got: each query shown intact in the field; after Enter "No messages found" each time; no crash; no garbling | shot: target/drive/q2jb-a/shots/017-c5-ete.png, 018-c5-hebrew.png, 019-c5-emoji.png, 020-c5-emoji-enter.png
C6 | ok | steps: q2jb-a room search "hello", Enter; click "q2jb-6 Hello from q2jba" | expected: the room opens at the message | got: result listed (sender q2jba); clicked; the room opened with the message highlighted | shot: target/drive/q2jb-a/shots/021-c6-search-hello.png, 022-c6-opened.png
C7 | ok | steps: q2jb-a search "findme", Enter; clear (key a ctrl, backspace) | expected: search clears; room list returns | got: query cleared to "Type a query and press Enter to search."; room list unchanged | shot: target/drive/q2jb-a/shots/023-c7-results.png, 024-c7-cleared.png
C8 | ok | steps: q2jb-a search "hello", Enter; results on screen (shot 027); click the field, type "x" (query "hellox"); Escape | expected: no stale results after the edit; Escape closes | got: after "x" the old hits were cleared and the placeholder showed (2026-11-28 stale case not reproduced); Escape closed the panel | shot: target/drive/q2jb-a/shots/027-c8-hello-results.png, 028-c8-x-typed.png, 026-c8-after-escape.png
C9 | ok | steps: q2jb-a resize 700 800; Quick switcher "q2jb"; message search "findme", Enter; resize 1280 800 | expected: panel fits; results readable | got: both fit and read clearly at 700x800; restored to 1280x800. Harness note: a rejected key name sent "findme" into the open search field (not the composer); nothing was sent | shot: target/drive/q2jb-a/shots/030-c9-narrow-msgsearch.png, 031-c9-narrow-switcher2.png
C10 | ok | steps: q2jb-b sends "q2jb-10 findme qa" in q2jb-qa (the send click at the old position missed while Room info was open; the button at 928,768 sent it); q2jb-a room search "findme" | expected: finds q2jbb's message | got: "q2jbb · 4 Dec 2026, 10:49:04 / q2jb-10 findme qa" found | shot: target/drive/q2jb-a/shots/023-c7-results.png, target/drive/q2jb-b/shots/016-c10-seed.png
Bug notes:
- None in this re-test.
Harness notes:
- `tools/drive` rejects `ctrl+k`; click the Search field (225,29) and type instead. `resize W H` works.
