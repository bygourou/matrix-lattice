# Live QA: room list (filters, sections, context menu, search, create/join)
Date: -   Commit: -   Tester: -
Sessions: room-list-alice (--user alice), room-list-bob (--user bob)
C1 | TODO | steps: start both; tree 30 | expected: alice's rooms "General", "Random", "drive-qa" or the DM "bob" listed with a last message and time | got: - | shot: -
C2 | TODO | steps: click "Unread"; tree 15; click "Unread" again | expected: the list filters to unread rooms, then returns to all | got: - | shot: -
C3 | TODO | steps: click "People"; tree 15; click "Rooms"; tree 15 | expected: only DMs, then only rooms; each filter label shows as active | got: - | shot: -
C4 | TODO | steps: click "Show all filters"; tree 20 | expected: the filter menu lists more options; Escape closes it | got: - | shot: -
C5 | TODO | steps: right-click (not a command: click the room row with bob's account instead); if no context menu, SKIP | expected: menu opens with room actions (mark read, favourite, leave) | got: - | shot: -
C6 | TODO | steps: click "Search" (or key k ctrl); type "gen"; tree 15 | expected: General matches; a non-matching word shows no rows and no crash | got: - | shot: -
C7 | TODO | steps: type 300 characters in the room search; key escape | expected: no crash; the list returns to all rooms after escape | got: - | shot: -
C8 | TODO | steps: type "Été 🙂 שלום" in the room search | expected: no crash; the text is shown intact; matches none, or the right room | got: - | shot: -
C9 | TODO | steps: click "Add" (the + by the Home title); tree 20 | expected: the create/join menu shows Create room, Join room (or similar); Escape closes it | got: - | shot: -
C10 | TODO | steps: Add; click "Create room"; click "Cancel" | expected: the create dialog opens and cancels; no room is created | got: - | shot: -
C11 | TODO | steps: bob: the DM "alice" row; alice: General; send 5 messages fast (type + key enter, no sleep); then tree | expected: General moves to the top with the newest preview; unread badge counts correctly | got: - | shot: -
C12 | TODO | steps: bob: click "Random" (invited); tree 15 | expected: the invite shows "Invited" and Accept/Decline (or a join); no crash | got: - | shot: -
C13 | TODO | steps: alice: resize 700 800 then tree 10; resize 1280 800 | expected: the room list narrows without clipped names; restored at 1280 | got: - | shot: -
C14 | TODO | steps: tools/drive stop room-list-bob; alice: send "offline check" to General; wait "offline check" 10 | expected: alice's own message shows; the app does not crash while bob is gone | got: - | shot: -
C15 | TODO | steps: start room-list-bob again --user bob; click "General"; wait "offline check" 30 | expected: after reconnect bob sees the message sent while he was offline | got: - | shot: -
