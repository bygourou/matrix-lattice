# Live QA: location
Date: -   Commit: -   Tester: -
Sessions: location-alice (--user alice), location-bob (--user bob), both in General
C1 | TODO | steps: alice: click 1215 768; click "Location"; tree 20 | expected: the share-location dialog opens (map area or a message that no map is configured) | got: - | shot: -
C2 | TODO | steps: alice: in the dialog, click "Share" (or Send) without a position | expected: refused with an error, or the own position is required; nothing broken; no crash | got: - | shot: -
C3 | TODO | steps: alice: Cancel the dialog; reopen; close with Escape | expected: the dialog closes each time; no message sent | got: - | shot: -
C4 | TODO | steps: alice: open the location dialog; resize 700 800; tree 10; resize 1280 800 | expected: the dialog fits the narrow window; no clipped controls | got: - | shot: -
C5 | TODO | steps: bob: find a location message from alice (if none: SKIP) ; click it | expected: the location opens (a map pane or the coordinates); no crash | got: - | shot: -
C6 | TODO | steps: alice: tree 20 on the location dialog; check the text for the "live location" option (if shown) | expected: the option is labelled and can be cancelled; no crash | got: - | shot: -
C7 | TODO | steps: bob: scroll 5 on a location tile if the map is shown; then shot | expected: the map tile does not block the timeline scroll | got: - | shot: -
C8 | TODO | steps: tools/drive stop location-bob; alice: open and cancel the location dialog 3 times fast | expected: no crash; no message sent | got: - | shot: -
