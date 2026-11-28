# Live QA: calls (lobby, join, mute, camera, screen share, PiP, ring, decline)
Date: -   Commit: -   Tester: -
Sessions: calls-alice (--user alice), calls-bob (--user bob). Camera and screen are test patterns in drive mode
C1 | TODO | steps: alice: open the DM "bob"; click "Voice call" (tree label); tree 20 | expected: the call lobby opens with devices (camera "Test pattern", a microphone) and a Join button | got: - | shot: -
C2 | TODO | steps: alice: in the lobby, click "Join"; wait "Leave" 20 (or the call controls) | expected: the call starts; the controls show (mute, camera, screen, leave) | got: - | shot: -
C3 | TODO | steps: bob: wait "Incoming call" 30 (or the ring toast); tree 15 | expected: bob sees the incoming call with Accept and Decline | got: - | shot: -
C4 | TODO | steps: bob: click "Decline"; alice: tree 15 | expected: the call on alice's side ends or shows "declined" | got: - | shot: -
C5 | TODO | steps: alice: start a call; bob: click "Accept"; both: click the microphone (mute) and click again | expected: mute toggles each time; the call stays up; no crash | got: - | shot: -
C6 | TODO | steps: both: click the camera button; shot | expected: the test-pattern video shows as a tile (moving gradient); toggling off stops it | got: - | shot: -
C7 | TODO | steps: alice: click the screen-share button; pick the "Test pattern" screen if asked; shot | expected: a screen share tile shows; stopping it removes the tile | got: - | shot: -
C8 | TODO | steps: alice: resize 700 800 during the call; tree 15; resize 1280 800 | expected: the call view reflows; the controls stay usable | got: - | shot: -
C9 | TODO | steps: alice: click the "Picture-in-picture" control (if shown; else SKIP) | expected: a small call window or a mini view; no crash | got: - | shot: -
C10 | TODO | steps: alice: click "Leave" (or hang up); bob: tree 15 | expected: alice's call ends; bob sees the call ended | got: - | shot: -
C11 | TODO | steps: rapid: alice: start a call, leave, start again, leave (4 commands, no sleep) | expected: no crash; no ghost call tile | got: - | shot: -
C12 | TODO | steps: tools/drive stop calls-bob; alice: start a call in the DM; wait 5 s; start calls-bob --user bob | expected: alice's call shows as ringing or ended; no crash on either side | got: - | shot: -
