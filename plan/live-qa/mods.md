# Live QA: mods (extras: the elements-modding features shipped natively)
Date: -   Commit: -   Tester: -
Sessions: mods-alice (--user alice), mods-bob (--user bob). Read docs/reference-map.md for the features in scope first
C1 | TODO | steps: alice: open the settings; tree 25 | expected: the extras (mods) settings tab or section is listed; if none exists, SKIP with "no mods tab" | got: - | shot: -
C2 | TODO | steps: alice: in General, type "teh quick brown fox" (autocorrect candidate); key enter | expected: if the autocorrect mod is on, the typo is fixed in the sent text; off = sent as-is | got: - | shot: -
C3 | TODO | steps: alice: toggle each extra in its settings; click it back | expected: the toggle reflects each click; no crash | got: - | shot: -
C4 | TODO | steps: alice: type a 2000-character message with a mod on (if any); key enter | expected: no crash; the text is sent or refused clearly | got: - | shot: -
C5 | TODO | steps: alice: type "🙂 שלום" with the mods on | expected: the text is not garbled by a mod | got: - | shot: -
C6 | TODO | steps: bob: wait the mod's effect on alice's message (if any, else SKIP) | expected: the mod's output appears on bob's side only where the mod runs; no crash | got: - | shot: -
C7 | TODO | steps: alice: resize 700 800; open the mods settings; tree 15; resize 1280 800 | expected: the mods page is readable at both sizes | got: - | shot: -
C8 | TODO | steps: alice: sign out and in again (login alice) | expected: the extras keep their settings after sign-in | got: - | shot: -
