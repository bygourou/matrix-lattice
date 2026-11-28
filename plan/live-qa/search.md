# Live QA: search
Date: -   Commit: -   Tester: -
Sessions: search-alice (--user alice), search-bob (--user bob). Use General, which has "Hello from alice" and "polish ok"
C1 | TODO | steps: alice: click "Search" (the field at top-left, "Ctrl + K"); type "polish"; tree 15 | expected: the search results show the message from General with its room name | got: - | shot: -
C2 | TODO | steps: alice: search "zzzz-no-match"; tree 10 | expected: an empty state ("No results" or similar), no crash | got: - | shot: -
C3 | TODO | steps: alice: search with an empty string (type nothing; key enter) | expected: nothing happens or results are cleared; no crash | got: - | shot: -
C4 | TODO | steps: alice: search 300 characters | expected: no crash; empty state or results | got: - | shot: -
C5 | TODO | steps: alice: search "Été" (unicode); search "שלום"; search "🙂" | expected: each query runs; no crash; garbled text is a BUG | got: - | shot: -
C6 | TODO | steps: alice: search "hello"; click a result (tree shows its text); wait "Hello from alice" 10 | expected: the room opens at the message (the timeline shows it) | got: - | shot: -
C7 | TODO | steps: alice: search "polish", then clear (key a ctrl; key backspace) | expected: the search clears; the room list returns | got: - | shot: -
C8 | TODO | steps: alice: search "polish" quickly, type "x" after, then key escape | expected: no stale results; Escape closes the search | got: - | shot: -
C9 | TODO | steps: alice: resize 700 800; open search; tree 10; resize 1280 800 | expected: the search panel fits; results readable | got: - | shot: -
C10 | TODO | steps: bob: send "findme qa" in General; alice: search "findme" | expected: alice finds bob's message | got: - | shot: -
