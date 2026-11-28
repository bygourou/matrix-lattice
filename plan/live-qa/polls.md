# Live QA: polls
Date: -   Commit: -   Tester: -
Sessions: polls-alice (--user alice), polls-bob (--user bob), both in General
C1 | TODO | steps: alice: click 1215 768 (paperclip); click "Poll"; tree 20 | expected: the poll composer opens with a question and options fields | got: - | shot: -
C2 | TODO | steps: alice: type the question "Lunch?"; fill option 1 "Pizza", option 2 "Soup"; click "Create" (or Send) | expected: the poll shows in General with two options and 0 votes | got: - | shot: -
C3 | TODO | steps: bob: click "General"; wait "Lunch?" 20; click "Pizza" | expected: bob's vote counts (Pizza 1); alice sees 1 vote after reload or live | got: - | shot: -
C4 | TODO | steps: bob: click "Soup" after "Pizza" | expected: the vote moves to Soup (one vote per user) | got: - | shot: -
C5 | TODO | steps: alice: open the poll's menu; "End poll"; confirm | expected: the poll ends; votes are frozen; bob's click on an option does nothing | got: - | shot: -
C6 | TODO | steps: alice: create a poll with an empty question | expected: refused (Create disabled or an error); nothing sent | got: - | shot: -
C7 | TODO | steps: alice: create a poll with 25 options | expected: refused at the limit with a message, or all shown; no crash | got: - | shot: -
C8 | TODO | steps: alice: create a poll with question "Été 🙂 שלום ?" and options "א", "🙂" | expected: the text shows intact on both sides | got: - | shot: -
C9 | TODO | steps: alice: create a poll with a 500-character question | expected: sent and wrapped, or refused with a message; no crash | got: - | shot: -
C10 | TODO | steps: bob: double-click "Pizza" twice quickly (click "Pizza" 2 times in two commands) | expected: one vote, no duplicate, no crash | got: - | shot: -
C11 | TODO | steps: alice: cancel the poll composer halfway (type a question, then Cancel) | expected: nothing sent; no crash | got: - | shot: -
