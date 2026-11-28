# Live QA: notifications
Date: -   Commit: -   Tester: -
Sessions: notifications-alice (--user alice), notifications-bob (--user bob)
C1 | TODO | steps: bob: click "alice" (the DM, so General is another room); notifications (clear first) | expected: the reply says "0 notification(s)" or "no notifications" | got: - | shot: -
C2 | TODO | steps: alice: click "General"; click 700 768; type "notify one"; key enter; bob: sleep 1500; notifications | expected: "General / alice: notify one" is recorded | got: - | shot: -
C3 | TODO | steps: alice: send "notify two" with a mention "@bob" in General; bob: sleep 1500; notifications | expected: a notification for the mention (the body or the room); no crash | got: - | shot: -
C4 | TODO | steps: bob: click "General"; alice: send "notify three"; bob: wait "notify three" 20 | expected: the message shows in the timeline; a notification may still be recorded (note what the app does) | got: - | shot: -
C5 | TODO | steps: bob: Room settings > Notifications: set General to "Mute"; alice: send "muted"; bob: sleep 1500; notifications | expected: no notification for "muted" | got: - | shot: -
C6 | TODO | steps: alice: send a 1000-character message; bob: sleep 1500; notifications | expected: a notification with the body clipped (<= 60 chars in the reply); no crash | got: - | shot: -
C7 | TODO | steps: alice: send "notify 🙂 שלום"; bob: sleep 1500; notifications | expected: the text is recorded intact | got: - | shot: -
C8 | TODO | steps: alice: send 5 messages in five commands (no sleep); bob: sleep 3000; notifications | expected: all five are recorded, in order, or the app's rate limit is noted | got: - | shot: -
C9 | TODO | steps: bob: Settings > Notifications: toggle "Enable notifications" off; alice: send "off"; bob: sleep 1500; notifications | expected: nothing recorded for "off" | got: - | shot: -
C10 | TODO | steps: bob: turn notifications back on; alice: send "on again"; bob: sleep 1500; notifications | expected: "on again" is recorded | got: - | shot: -
