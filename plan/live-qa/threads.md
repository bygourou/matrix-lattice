# Live QA: threads
Date: -   Commit: -   Tester: -
Sessions: threads-alice (--user alice), threads-bob (--user bob), both in General
C1 | TODO | steps: alice: hover a message; open its menu; click "Reply in thread"; tree 15 | expected: a thread panel opens on the right with the root message | got: - | shot: -
C2 | TODO | steps: alice: in the thread, click the thread composer; type "thread one"; key enter | expected: the reply shows in the thread and as "1 reply" under the root in the timeline | got: - | shot: -
C3 | TODO | steps: bob: click "General"; click the "1 reply" link (find "reply"); wait "thread one" 20 | expected: bob sees the thread summary and can open it with the reply | got: - | shot: -
C4 | TODO | steps: bob: in the thread, type "" (empty) and key enter | expected: nothing sent; no crash | got: - | shot: -
C5 | TODO | steps: bob: type 2000 characters in the thread composer; key enter | expected: sent or refused with a clear error; the thread panel still works | got: - | shot: -
C6 | TODO | steps: alice: type "thread 🙂 שלום"; key enter in the thread | expected: arrives intact on bob's side | got: - | shot: -
C7 | TODO | steps: alice and bob: send 5 thread replies each, fast, no sleep | expected: all 10 appear in order, the count is 10 on the root | got: - | shot: -
C8 | TODO | steps: alice: close the thread panel (click the close icon in its header; tree 10 for the label "Close") | expected: the panel closes; the timeline is back; no crash | got: - | shot: -
C9 | TODO | steps: alice: open the threads list (tree label "Threads" or the room header); tree 15 | expected: the list shows the thread with its root and latest reply | got: - | shot: -
C10 | TODO | steps: alice: resize 700 800; open the thread again; resize 1280 800 | expected: the thread panel fits the narrow window and comes back at full width | got: - | shot: -
C11 | TODO | steps: tools/drive stop threads-bob; alice: reply in a thread "while bob away"; start threads-bob --user bob; open the thread | expected: bob sees the reply sent while he was away | got: - | shot: -
