# Live QA: location
Date: 2026-11-28   Commit: ccdfe18   Tester: haiku-location
Sessions: location-a (--user locationa --fresh), location-b (--user locationb --fresh); room `location-qa` (private, created by locationa, invited locationb, accepted)
C1 | BUG(low) | steps: a: click 1215 768 (opened "Schedule message", not Location); Escape; click Attachment 1182 769; click "Location"; tree 20 | expected: the share-location dialog opens (map area or a message that no map is configured) | got: dialog "Share location" opens with tabs Drop a Pin / My current location / My live location and Place + Description inputs; no map area and no "no map configured" message | shot: target/drive/location-a/shots/001-c1-dialog.png
C2 | ok | steps: a: click "Share location" button with empty Place | expected: refused with an error, or the own position is required; nothing broken; no crash | got: inline error "This is not a place. Use "lat, lon", a geo: link, or a map link."; dialog stays open; no message sent | shot: target/drive/location-a/shots/002-c2-share-empty.png
C3 | ok | steps: a: Cancel; reopen Attachment > Location; Escape | expected: the dialog closes each time; no message sent | got: Cancel closes; reopen works; Escape closes; no location message appeared | shot: -
C4 | BUG(low) | steps: a: open the location dialog; resize 700 800; tree 10; resize 1280 800 | expected: the dialog fits the narrow window; no clipped controls | got: dialog fits at 700 wide, but the third tab "My live location" is cut off at the dialog's right edge with no scroll cue | shot: target/drive/location-a/shots/003-c4-narrow.png
C5 | ok | steps: b: find location message from a; click "Open in map" | expected: the location opens (a map pane or the coordinates); no crash | got: message shows "location-qa-1 pin", "48.85660, 2.35220" and "Open in map"; clicking Open in map produced no visible pane, toast or notification (no map configured, no crash) | shot: target/drive/location-b/shots/002-c5-bob-after-open.png
C6 | ok | steps: a: open dialog; click "My live location" | expected: the option is labelled and can be cancelled; no crash | got: "My live location" tab shows a labs-feature disclaimer and "Cancel" / "Share for 15 minutes"; Cancel closes it; nothing sent | shot: target/drive/location-a/shots/004-c6-live.png
C7 | SKIP | steps: b: scroll 5 on the location tile; shot | expected: the map tile does not block the timeline scroll | got: no map tile is rendered (text-only location message) and the timeline has no overflow, so scrolling cannot be evaluated | shot: target/drive/location-b/shots/003-c7-bob-scroll.png
C8 | ok | steps: tools/drive stop location-b (plain stop); a: open and cancel the location dialog 3 times fast | expected: no crash; no message sent | got: app stayed responsive; 3 open/cancel cycles; still exactly one location message in the timeline; no notifications | shot: -

## Bug notes
- C1 (low): the "Drop a Pin" tab has no map, and the dialog shows neither a map nor a "no map is configured" message. Coordinates have to be typed. Steps note: the README coordinate 1215,768 hits "Schedule" in this layout; the Attachment button (1182,769) leads to Location.
- C4 (low): at 700 px width the "My live location" tab is clipped at the dialog's right edge; no visible scroll affordance.
- C7 (SKIP): no map tile is rendered, so the check can't be run as written. Re-run once a map tile exists and the timeline overflows.

# Live QA: location, live share (rc4)
Date: 2026-11-29   Commit: fe7593f   Tester: rc4-live-qa
Sessions: rc4-a (--user rc4a --fresh), rc4-b (--user rc4b --fresh); room `rc4-qa` (private, created by rc4a, invited rc4b, accepted)
L1 | ok | steps: a: Attachment 1182,769 > Location; Place "48.85660, 2.35220"; Share location; b: find "rc4-1 pin" | expected: static location sent; other side sees it | got: b sees "Location rc4-1 pin at geo:48.8566,2.3522", "48.85660, 2.35220", "Open in map". Pin drop not run: no map configured (SKIP for that part) | shot: target/drive/rc4-b/shots/001-L1-bob.png
L2 | BUG(med) | steps: a: Location > "My live location"; read the warning; pick duration; click "Share for 15 minutes" | expected: Element's labs warning before start; duration choice; sharing starts | got: warning shown before start (Element wording, D36b ok); durations 15 minutes / 1 hour / 8 hours; the click does nothing: no start, no error, no toast; dialog shows "Location not available" | shot: target/drive/rc4-a/shots/001-L2-warning.png
L3 | SKIP | steps: none (no share started) | expected: b sees the live-location message/beacon | got: L2 never started a share | shot: -
L4 | SKIP | steps: none (no share started) | expected: move a's position; b sees beacon update | got: no move control in the dialog; position comes from GeoClue2 (crates/platform/src/geolocation/linux.rs); GeoClue2 is inactive on this machine, no fixed-position override found | shot: -
L5 | SKIP | steps: none (no share started) | expected: stop sharing from a; b sees it ended | got: nothing to stop | shot: -
L6 | SKIP | steps: none (no share started) | expected: shortest duration expires on both sides | got: shortest is 15 minutes (> 5 min, so not waited); and no share started | shot: -
L7 | ok | steps: a: open Location dialog; b: click "Open in map" on the pin message | expected: UI says what is missing; nothing breaks | got: dialog text: "No map is configured, so there is no map to pick from. Type the coordinates or paste a map link."; b's Open in map: no pane, toast or notification; no crash | shot: target/drive/rc4-b/shots/002-L7-bob-open-map.png
L8 | SKIP | steps: none (no share running) | expected: restart mid-share; share resumes or stops cleanly | got: no share was running; restart not run | shot: -

## Bug notes (rc4)
- L2 (med): "Share for 15 minutes" does nothing and gives no feedback. Dialog shows "Location not available" (GeoClue2 on the system bus is inactive, so there is no position). The cause is environmental here, but the silent failure is the bug: the user should get an error such as "Location not available" when the button is pressed. Workaround: none on this machine. Not retried with a started GeoClue; the machine's services were left alone.
- L7: the pin message's "Open in map" works without crash, but there is no in-app feedback that no map is configured. The dialog text does explain it.
- Not run: L3-L6 and L8 depend on L2 starting a share.
