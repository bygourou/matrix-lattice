# Live QA: room settings (every tab, roles, bans, invites, knocks)
Date: -   Commit: -   Tester: -
Sessions: room-settings-alice (--user alice), room-settings-bob (--user bob). alice owns "Random" or a room she creates
C1 | TODO | steps: alice: open General; click "Room info" (tree label); click "Settings" in the room panel; tree 25 | expected: the room settings open with its tabs (General, Security, Roles, Notifications, ...) | got: - | shot: -
C2 | TODO | steps: alice: General tab: click the name field; key a ctrl; type "" (empty); click Save | expected: refused (name required) or the name stays; no crash | got: - | shot: -
C3 | TODO | steps: alice: General tab: type a 300-character topic; Save | expected: saved or refused with a clear error; the topic shows after | got: - | shot: -
C4 | TODO | steps: alice: Security tab: toggle "Encrypted" if it is not locked; read the warning | expected: the toggle shows its state; once encrypted it cannot be turned off (warning shown) | got: - | shot: -
C5 | TODO | steps: alice: Roles tab: find bob; change bob's role to Moderator; Save | expected: bob's role shows Moderator; bob's room tree shows the moderator badge | got: - | shot: -
C6 | TODO | steps: alice: Roles tab: ban bob (Banned users section, Ban with a reason "qa ban") | expected: bob is banned; bob's General is gone or shows "You were banned" after wait | got: - | shot: -
C7 | TODO | steps: alice: Banned: unban bob | expected: bob can join again: bob's "Join" shows | got: - | shot: -
C8 | TODO | steps: alice: Invite tab (or Invite in the room menu): type "@bob:localhost"; send | expected: bob sees an invite to the room | got: - | shot: -
C9 | TODO | steps: alice: type an invalid user "not a user" in Invite; send | expected: refused with a clear error; nothing invited | got: - | shot: -
C10 | TODO | steps: alice: Advanced tab: read the room ID and version; check nothing broken | expected: the room ID shows as !..:localhost; no crash | got: - | shot: -
C11 | TODO | steps: alice: resize 700 800 on the settings; click each tab in turn (tree after each) | expected: the tabs stay reachable (scroll or wrap); no clipped content | got: - | shot: -
C12 | TODO | steps: alice: Escape or Close the settings; reopen; click the Roles tab directly | expected: the settings reopen at the last tab or the first; no crash | got: - | shot: -
