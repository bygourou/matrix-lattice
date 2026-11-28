# Live QA: timeline (send, receive, edit, reply, react, redact, receipts, typing, long/empty/emoji/markdown, unread jumps)
Date: -   Commit: -   Tester: -
Sessions: timeline-alice (--user alice), timeline-bob (--user bob), both open General
C1 | TODO | steps: alice: click "General"; click 700 768 (composer); type "hello timeline"; key enter; bob: wait "hello timeline" 20 | expected: bob's timeline shows it under alice's name (find = 1 in the timeline pane) | got: - | shot: -
C2 | TODO | steps: alice: type a 4000-character line; key enter | expected: sent or refused with a clear error; the timeline stays usable; no crash | got: - | shot: -
C3 | TODO | steps: alice: type "🙂👍🏽 é ß 中文 שלום"; key enter; bob: wait "中文" 20 | expected: the text arrives intact on bob's side | got: - | shot: -
C4 | TODO | steps: alice: type "**bold** _it_ `code`"; key enter | expected: the message shows with the markdown rendered (bold, italic, code), not raw asterisks | got: - | shot: -
C5 | TODO | steps: alice: key enter with an empty composer | expected: nothing is sent; no empty bubble | got: - | shot: -
C6 | TODO | steps: alice: type "rapid 1"; key enter; type "rapid 2"; key enter; type "rapid 3"; key enter (no sleep) | expected: all three arrive, in order, on both sides | got: - | shot: -
C7 | TODO | steps: alice: hover the last message and use the message menu to Edit (tree shows labels); type " edited"; key enter | expected: the message shows "(edited)" and the new text on both sides | got: - | shot: -
C8 | TODO | steps: alice: Reply to a message (menu "Reply"); type "a reply"; key enter | expected: a reply quote shows above "a reply" | got: - | shot: -
C9 | TODO | steps: alice: React to a message (menu "React" or the reaction button); pick a reaction | expected: the reaction shows under the message on both sides | got: - | shot: -
C10 | TODO | steps: alice: Remove (redact) own message from its menu; confirm | expected: the message is replaced by "Message deleted" on both sides | got: - | shot: -
C11 | TODO | steps: bob: scroll 10 (up); alice: send "old 1"; bob: click "Jump to present" if shown | expected: the jump button shows while bob is scrolled up; clicking it lands on the newest message | got: - | shot: -
C12 | TODO | steps: bob: type "typing check" without pressing enter; alice: tree 15 | expected: alice sees "bob is typing" (or similar) while bob types; it clears after bob stops | got: - | shot: -
C13 | TODO | steps: alice: send 30 messages quickly (type + key enter, 30 times); tree 5 | expected: no crash; the timeline is scrollable; the newest message is at the bottom | got: - | shot: -
C14 | TODO | steps: bob: read receipts: after alice's message, alice: find "Read by" or the receipt avatar (tree label) | expected: a read receipt (bob's avatar) shows under alice's last message after bob reads it | got: - | shot: -
C15 | TODO | steps: tools/drive stop timeline-bob; alice: send "while bob is away"; start timeline-bob --user bob; bob: click "General"; wait "while bob is away" 30 | expected: after bob returns, the missed message shows in the timeline | got: - | shot: -
