# Live QA: polls
Date: 2026-11-28   Commit: 2374089   Tester: Claude (claude-haiku-5-5)
Sessions: thpo-alice, thpo-bob (private room "thpo-qa"; not General, per the run brief)
C1 | ok | steps: alice: attach (paperclip) > "Poll"; tree 20 | expected: poll composer opens with question and options fields | got: "Create a poll" modal with Question, Answer 1, Answer 2, Add an answer, Open/Closed poll | shot: target/drive/thpo-alice/shots/030-p-c1-composer.png
C2 | ok | steps: alice: question "Lunch?"; Answer 1 "Pizza", Answer 2 "Soup"; scroll; click "Create poll" | expected: poll shows in thpo-qa with two options and 0 votes | got: poll shows with Pizza and Soup, "Based on 0 votes"; room preview "Lunch?" | shot: target/drive/thpo-alice/shots/033-p-c2-created.png
C3 | ok | steps: bob: click thpo-qa; wait "Lunch?" 20; click "Pizza" | expected: bob's vote counts (Pizza 1); alice sees 1 vote | got: bob sees Pizza checked, "Based on 1 vote"; alice sees "Based on 1 vote" live | shot: target/drive/thpo-bob/shots/023-p-c3-bob.png
C4 | ok | steps: bob: click "Soup" after "Pizza" | expected: vote moves to Soup (one vote per user) | got: alice sees Pizza 0, Soup 1, "Based on 1 vote" (one vote, moved) | shot: target/drive/thpo-alice/shots/034-p-c4-alice.png
C5 | ok | steps: alice: poll menu > "End poll" > "End poll" (confirm); bob clicks "Pizza" | expected: poll ends; votes frozen; bob's click does nothing | got: "Final result, based on 1 vote", Soup marked Winner, poll moved to Past polls; bob's click on Pizza changed nothing | shot: target/drive/thpo-alice/shots/037-p-c5-ended2.png
C6 | ok | steps: alice: open poll; leave Question empty, fill answers; click "Create poll" | expected: refused (Create disabled or an error); nothing sent | got: refused: "Write a question." shown inline; nothing sent | shot: target/drive/thpo-alice/shots/039-p-c6-after-click.png
C7 | BUG(low) | steps: alice: poll with question "C7 25 options"; click "Add an answer" until it stops | expected: refused at the limit with a message, or all shown; no crash | got: stops at 20 answers, "Add an answer" greyed out, no message explaining the limit; no crash; 20-option poll created | shot: target/drive/thpo-alice/shots/042-p-c7-state2.png
C8 | ok | steps: alice: question "Été 🙂 שלום ?", options "א", "🙂" | expected: text intact on both sides | got: intact on alice and bob (question, "א", "🙂") | shot: target/drive/thpo-bob/shots/026-p-c8-bob.png
C9 | ok | steps: alice: 500-char question; options "Yes", "No" | expected: sent and wrapped, or refused with message | got: sent in full, wrapped over 4 lines, poll works | shot: target/drive/thpo-alice/shots/047-p-c9-timeline.png
C10 | ok | steps: bob: on open poll "Lunch2?" (the Lunch? poll had ended), click "Pizza" twice in two commands | expected: one vote, no duplicate, no crash | got: "Based on 1 vote", Pizza checked once; no crash (2nd click changed nothing) | shot: target/drive/thpo-bob/shots/027-p-c10-bob.png
C11 | ok | steps: alice: open poll, type question and an answer, scroll, click "Cancel" | expected: nothing sent; no crash | got: modal closed; no "C11 cancel me" message in the room | shot: target/drive/thpo-alice/shots/048-p-c11-after-cancel.png
C-12 | SKIP | steps: alice: open poll composer; scroll to the bottom; look for a multiple-choice option | expected: a single/multiple choice switch | got: no multiple-choice option exists; only "Open poll" / "Closed poll" (disclosed/undisclosed); nothing to test | shot: target/drive/thpo-alice/shots/049-p-cx-bottom.png
C-13 | BUG(med) | steps: alice: create "Secret?" with "Closed poll" (A, B); bob votes "A"; alice looks while the poll is open | expected: closed (undisclosed) poll hides tallies until it ends (composer says so) | got: alice sees A bar at full with "1" and "Based on 1 vote" while open; results shown before the end | shot: target/drive/thpo-alice/shots/051-p-cx-closed-alice2.png
C-14 | ok | steps: alice: Room info > Polls; check Active polls and Past polls tabs | expected: lists open and ended polls; ended ones in Past | got: Active lists Secret?, Lunch2?, the 500-char and other open polls; Past lists "Lunch?" | shot: target/drive/thpo-alice/shots/056-p-history4.png
C-15 | ok | steps: bob: create "Bob poll?" (Red, Blue); alice opens thpo-qa, clicks "Red" | expected: alice sees bob's poll; her vote counts on bob's side | got: alice sees bob's poll and her vote (Based on 1 vote); bob sees "Based on 1 vote" after Jump to latest | shot: target/drive/thpo-alice/shots/058-p-bobpoll-alice.png
C-16 | BUG(low) | steps: bob: switch from thpo-qa to a DM and back, then open thpo-qa after alice made polls | expected: timeline shows the latest messages on opening the room | got: timeline area is blank until "Jump to latest" is clicked (scrolled past the content); not a data loss | shot: target/drive/thpo-bob/shots/030-p-cx-closed-bob3.png

## Bug notes
- C-13 (med): Closed ("undisclosed") poll shows tallies while open. Alice saw bob's one vote on A (bar and "Based on 1 vote") before the poll ended. The composer's own text says a closed poll shows results only once it ends. Shot 051. Caveat: the "Closed poll" click was not separately screenshotted before Create; I rely on the click result, and the Past/Active lists do not show the type. Worth re-checking the poll type in the event source.
- C7 (low): The 20-answer cap is enforced (Add an answer greyed out at 20), but there is no message explaining why. The expected result "refused with a message" is only half met.
- C-16 (low): On re-entering a room (bob, after switching to a DM and back), the timeline area shows empty until "Jump to latest" is clicked. Shot 030 (bob). Happened twice on bob; not reproduced on alice.
- C-12 is SKIP, not a bug: the composer has no multiple-choice option. If multiple choice is a requirement, that is a missing feature.
- Ended poll: the Lunch? poll ended in C5, so C10 used "Lunch2?" (open poll) instead of "Pizza" on the ended poll.

## Harness notes
- thpo-bob stopped on its own between C8 and C-13 (`tools/drive ls` no longer listed it; I did not stop it). Restarted with `start thpo-bob --user bob` (no --fresh), which restored the session. Worth checking why it died.
- The composer attach icon is at x 1181 only when no side panel is open; with a panel it moves to 857. Several of my first clicks hit the emoji picker or the wrong panel. I recovered and screenshot-checked.
- In C-13's setup, a bob click on "A" hit the room list avatar (the DM with alice), not the poll option, because the option was not in view. Use `find`/`tree` with x > 390 for in-timeline options.
- Scrolling inside the Create poll modal is needed to reach "Create poll" and "Cancel" (scroll -10 at 635,500).
- Room info "Threads" sub-view persisted across opens; use "Back" to reach Room info.
- Both sessions to be stopped with `stop --fresh` at the end.

## Release QA wave (2026-12-01)
Date: 2026-12-01 Commit: e4cf290e Tester: Claude (claude-haiku-5-5)
Sessions: qa2-a (qa2a), qa2-b (qa2b); room "qa2-polls" (private, created by qa2a, joined by qa2b)
R1 | ok | steps: qa2-a: Attachment > "Poll"; tree | expected: poll composer opens | got: "Create a poll" with Question, Answer 1/2, Add an answer, Poll type | shot: target/drive/qa2-a/shots/001-polls-c1-composer.png
R2 | ok | steps: qa2-a: "Lunch?", "Pizza", "Soup"; scroll; "Create poll" | expected: poll with two options, 0 votes | got: poll posted, "Based on 0 votes" | shot: target/drive/qa2-a/shots/002-polls-c2-created.png
R3 | ok | steps: qa2-b: wait "Lunch?"; click "Pizza" | expected: vote counts (1) on both sides | got: qa2b sees "Based on 1 vote"; qa2a sees "Based on 1 vote" | shot: target/drive/qa2-b/shots/001-polls-c3-bob.png
R4 | ok | steps: qa2-b: click "Soup" after "Pizza" | expected: vote moves, not duplicated | got: qa2a sees Pizza 0, Soup 1, "Based on 1 vote" | shot: target/drive/qa2-a/shots/004-polls-c4-alice.png
R5 | ok | steps: qa2-a: message menu > "End poll" > confirm; qa2-b clicks "Soup" | expected: poll ends; votes frozen; late vote does nothing | got: "Final result, based on 1 vote", Pizza marked Winner; qa2-b's late click changed nothing | shot: target/drive/qa2-a/shots/005-polls-c5-ended.png, target/drive/qa2-b/shots/002-polls-c5-bob.png
R6 | ok | steps: qa2-a: empty Question, answers filled; scroll; "Create poll" | expected: refused, nothing sent | got: "Write a question." inline; nothing sent (first click missed, re-click refused) | shot: target/drive/qa2-a/shots/008-polls-c6-error.png
R7 | ok | steps: qa2-a: "Add an answer" until it stops | expected: refused at the limit with a message, or all shown | got: stops at 20; "A poll has at most 20 answers." shown (the low bug from 2374089 does not reproduce) | shot: target/drive/qa2-a/shots/009-polls-c7-state.png
R8 | ok | steps: qa2-a: question "Été 🙂 שלום ?", options "א", "🙂" | expected: text intact on both sides | got: intact on qa2a and qa2b (see harness note: sent from a stale modal) | shot: target/drive/qa2-a/shots/010-polls-c8-after-send.png, target/drive/qa2-b/shots/003-polls-c8-bob.png
R9 | ok | steps: qa2-a: 493-char question; options "Yes", "No" | expected: sent and wrapped, or refused with message | got: sent, wrapped over lines, "Based on 0 votes" | shot: target/drive/qa2-a/shots/011-polls-c9-timeline.png
R10 | ok | steps: qa2-b: on open poll "Lunch2?" click "Pizza" twice (two commands) | expected: one vote, no duplicate | got: "Based on 1 vote", Pizza checked once; second click changed nothing | shot: target/drive/qa2-b/shots/006-polls-c16-bob-reopen.png (shows Lunch2? with 1 vote)
R11 | ok | steps: qa2-a: open poll, question "C11 cancel me" plus answer, scroll, "Cancel" | expected: nothing sent | got: modal closed; find "C11 cancel me" = 0 matches | shot: none (tree-verified)
R12 | SKIP | steps: qa2-a: open composer, scroll to bottom, look for multiple choice | expected: single/multiple choice switch | got: only "Open poll" / "Closed poll"; no multiple-choice option exists | shot: target/drive/qa2-a/shots/013-polls-c13-closed-selected.png
R13 | ok | steps: qa2-a: "Secret?" with "Closed poll" (A, B); qa2-b votes "A"; both sides look while open | expected: undisclosed poll hides tallies until it ends | got: qa2b sees "Results are hidden until the poll ends." with A checked and no bars; qa2a (no vote) sees "Vote to see the results. Results are hidden until the poll ends." No tallies on either side. Does not reproduce the med bug from 2374089 | shot: target/drive/qa2-a/shots/015-polls-c13-alice-open.png, target/drive/qa2-b/shots/004-polls-c13-bob-open.png
R14 | ok | steps: qa2-a: Room info > Polls; check Active and Past tabs | expected: open polls in Active, ended in Past | got: Active lists Secret?, Lunch2?, C9, Été; Past lists "Lunch?" | shot: target/drive/qa2-a/shots/017-polls-c14-active.png, target/drive/qa2-a/shots/018-polls-c14-past.png
R15 | ok | steps: qa2-b: create "Bob poll?" (Red, Blue); qa2-a waits, clicks "Red" | expected: qa2a sees poll; vote counts on qa2b's side | got: qa2a sees poll and vote ("Based on 1 vote"); qa2b sees "Based on 1 vote" | shot: target/drive/qa2-a/shots/019-polls-c15-alice.png, target/drive/qa2-b/shots/005-polls-c15-bob.png
R16 | ok | steps: qa2-b: switch to a new room "qa2-tmp" and back to qa2-polls | expected: timeline shows latest messages on opening | got: latest messages visible on reopen; no blank timeline (not reproduced; the low bug from 2374089 does not show here) | shot: target/drive/qa2-b/shots/006-polls-c16-bob-reopen.png

Bugs: none in this wave for polls. (R12 is SKIP: no multiple-choice feature to test.)

Harness notes:
- My first "Cancel" in the 20-answer modal missed (the button was scrolled out of view), so I typed R8's content into that stale modal and clicked "Create poll". The poll that posted was the R8 content, with the 17 blank answers dropped. Not an app bug, but R8 was not run on a clean composer.
- qa2-b created a throwaway room "qa2-tmp" for R16. It is in qa2b's account; left in place.
- The Create poll button and Cancel sit at the bottom of the modal; scroll -10 at 635,450 before clicking them.

## Final release QA (2026-12-02)
Date: 2026-12-02   Commit: f564453f (ws/qa2-int)   Tester: q2md (claude-haiku)   Sessions: q2md-a (q2mda), q2md-b (q2mdb)
P1 | ok | steps: q2mda Attachment > Poll; "q2md-p1 Lunch?" answers Pizza, Soup; open poll; Create poll | expected: poll on both sides | got: poll shows, open poll help text | shot: /home/guerin/qa-evidence/2026-12-02/q2md-a/018-p6-alice-secret-open.png
P2 | ok | steps: q2mdb votes Pizza | expected: counts update on both sides | got: "Based on 1 vote" | shot: /home/guerin/qa-evidence/2026-12-02/q2md-b/028-p2-bob-vote-pizza.png
P3 | ok | steps: q2mdb changes vote to Soup | expected: vote moves, counts follow | got: alice: Pizza 0, Soup 1, "Based on 1 vote" | shot: /home/guerin/qa-evidence/2026-12-02/q2md-a/014-p3-alice-after-change.png
P4 | ok | steps: q2mda votes Pizza (second open poll tally) | expected: 2 votes on both sides | got: "Based on 2 votes" on both | shot: /home/guerin/qa-evidence/2026-12-02/q2md-a/015-p4-alice-two-votes.png
P5 | ok | steps: q2mda "q2md-p3 Secret2?" answers A, B; Closed poll selected (radio verified) | expected: closed poll created | got: created; the "closed" radio marks Closed poll | shot: /home/guerin/qa-evidence/2026-12-02/q2md-a/019-p7-alice-closed-selected.png
P6 | ok | steps: q2mdb votes B on the closed poll; q2mda looks without voting | expected: results hidden until end | got: bob "Results are hidden until the poll ends."; alice "Vote to see the results. Results are hidden until the poll ends." | shot: /home/guerin/qa-evidence/2026-12-02/q2md-b/032-p8-bob-closed-vote.png
P7 | ok | steps: q2mda context menu on the closed poll > End poll > End poll | expected: final results on both | got: "Final result, based on 1 vote", B marked Winner on both | shot: /home/guerin/qa-evidence/2026-12-02/q2md-a/024-p11-alice-ended.png
P8 | ok | steps: q2mdb clicks A on the ended poll | expected: late vote refused | got: A greyed, B still winner, final still 1 vote | shot: /home/guerin/qa-evidence/2026-12-02/q2md-b/036-p12-bob-late-vote.png
R7 | ok | steps: re-test; q2mda Attachment > Poll, Add an answer x25 | expected: refused at the limit with a message | got: stops at Answer 20; "A poll has at most 20 answers." | shot: /home/guerin/qa-evidence/2026-12-02/q2md-a/035-r7-alice-answers4.png
R12 | SKIP | steps: re-test; open composer and scroll for a multiple-choice option | expected: single/multiple choice switch | got: only "Open poll" and "Closed poll"; no multiple-choice option (same as the 12-01 run) | shot: /home/guerin/qa-evidence/2026-12-02/q2md-a/017-p5-alice-types-open.png
R13 | ok | steps: re-test; closed poll "Secret2?" with a vote | expected: tallies hidden while open | got: no tallies on either side while open (see P6) | shot: /home/guerin/qa-evidence/2026-12-02/q2md-b/032-p8-bob-closed-vote.png

## Bug notes
- None confirmed. Log: q2md-a/log has two WARN "trying to end a poll twice" at 07:04:50Z (about 08:04 local, the End poll step). The end still applied on both sides.
- P5 note: the first "Secret?" poll was created as open by mistake (the Closed poll click landed on help text). Its results are a valid open-poll check, not the closed test. P6 uses the second poll.

## Harness notes
- A stray click on the open poll changed bob's vote from A to B on "q2md-p2 Secret?" (a valid change, not a bug).
