# Live QA: spaces
Date: -   Commit: -   Tester: -
Sessions: spaces-alice (--user alice), spaces-bob (--user bob)
C1 | TODO | steps: alice: click "+" in the left rail (the + at 33,132); tree 20 | expected: the create-space flow or the space menu opens; Escape closes it | got: - | shot: -
C2 | TODO | steps: alice: create a space named "QA space" (follow the dialog: Name, then Create) | expected: the space appears in the left rail with its initial "Q" | got: - | shot: -
C3 | TODO | steps: alice: click the space in the rail; tree 15 | expected: the space home opens with its rooms (none yet) and an "Add rooms" action | got: - | shot: -
C4 | TODO | steps: alice: add "General" to the space (find the add-rooms action; select General) | expected: General shows in the space's room list | got: - | shot: -
C5 | TODO | steps: alice: name the space with 200 characters and 🙂 שלום | expected: refused with an error or shown truncated; no crash | got: - | shot: -
C6 | TODO | steps: alice: invite bob to the space (space menu, Invite) with @bob:localhost | expected: bob sees the invite (bob: tree shows "Invited" in the list) | got: - | shot: -
C7 | TODO | steps: bob: accept the invite (click "Accept" or "Join"); wait "QA space" 20 | expected: the space appears in bob's rail | got: - | shot: -
C8 | TODO | steps: alice: click the Home icon in the rail, then the space again; repeat 3 times fast | expected: no crash; the right rooms show each time | got: - | shot: -
C9 | TODO | steps: alice: resize 700 800; tree 10; resize 1280 800 | expected: the rail stays usable; no clipped space icons | got: - | shot: -
C10 | TODO | steps: alice: leave the space (space menu, Leave); confirm | expected: the space leaves the rail; General stays | got: - | shot: -
