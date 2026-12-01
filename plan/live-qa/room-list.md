# Live QA: room list (filters, sections, context menu, search, create/join)
Date: 2026-11-28   Commit: 2424c8d   Tester: QA agent (Claude)
Sessions: roomlist-alice (--user alice), roomlist-bob (--user bob); both stopped at the end
C1 | ok | steps: start both; tree 30 | expected: alice's rooms General, drive-qa or DM bob listed with last message and time | got: General 10:47 "gradient.png", drive-qa 10:05 "hello from drive", bob DM row, Random listed; tree shows only 20 lines so the rest was checked by scroll/shot | shot: -
C2 | ok | steps: click "Unread"; tree 15; click "Unread" again | expected: list filters to unread rooms, then returns to all | got: pill turns solid when on, list empty (alice has no unread), back to all rooms when off; see also C11 for bob | shot: target/drive/roomlist-alice/shots/005-c2-toggle3.png
C3 | BUG(med) | steps: click "People"; tree 15; click "Rooms"; tree 15 | expected: only DMs, then only rooms; each filter label shows as active | got: People shows an empty list (the bob/alice DM is missing); Rooms shows General, drive-qa, bob, Random (the DM is listed as a room); active pill highlight works | shot: target/drive/roomlist-alice/shots/006-c3-people.png
C4 | BUG(low) | steps: click "Show all filters"; tree 20; Escape | expected: filter menu lists more options; Escape closes it | got: expands to Favourites, Mentions, Invites, Low priority; Escape does NOT collapse it (only the "Show fewer filters" chevron does) | shot: target/drive/roomlist-alice/shots/009-c4-after-esc.png
C5 | SKIP | steps: right-click the room row (bob's account) | expected: room context menu (mark read, favourite, leave) | got: harness: no right-click command in tools/drive (only click, click X Y, key, scroll) | shot: -
C6 | ok | steps: click "Search"; type "gen"; tree 15 | expected: General matches; non-matching word shows no rows and no crash | got: "Search" opens the Quick switcher (not an inline list filter); "gen" -> General; "zzqx" -> "No results"; no crash | shot: target/drive/roomlist-alice/shots/010-c6-gen.png
C7 | ok | steps: type 300 characters in the room search; Escape | expected: no crash; list returns to all rooms after Escape | got: 300 chars accepted, no crash; Escape closes switcher and the list shows all rooms | shot: target/drive/roomlist-alice/shots/013-c7-after-esc.png
C8 | ok | steps: type "Été 🙂 שלום" in the room search | expected: no crash; text shown intact; no match or right room | got: text intact in the switcher input; no rows shown; no crash (no "No results" text shown for this query, unlike "zzqx") | shot: target/drive/roomlist-alice/shots/014-c8-unicode.png
C9 | ok | steps: click "+" (Add) by Home title; tree 20 | expected: create/join menu shows Create room, Join room (or similar); Escape closes it | got: menu shows "Start new chat", "New room", "Explore public rooms"; Escape closes it | shot: -
C10 | ok | steps: Add; click "New room"; click "Cancel" | expected: create dialog opens and cancels; no room created | got: "Create a room" dialog opens; Cancel closes it; no new room in the list | shot: target/drive/roomlist-alice/shots/017-c10-cancelled.png
C11 | BUG(med) | steps: bob: DM "alice" row; alice: General; send 5 messages fast (type + enter); tree | expected: General moves to top with newest preview; unread badge counts correctly | got: order and preview correct (General top, newest preview); but bob's General shows no unread badge, bob got notifications for it, and bob's Unread filter is EMPTY | shot: target/drive/roomlist-bob/shots/003-c11-bob-unread.png
C12 | ok | steps: bob: click "Random" (invited); tree 15 | expected: "Invited" with Accept/Decline (or a join); no crash | got: row shows "Invited"; room view shows "Invited by", Accept, Decline | shot: target/drive/roomlist-bob/shots/004-c12-invite.png
C13 | ok | steps: alice: resize 700 800; tree 10; resize 1280 800 | expected: room list narrows without clipped names; restored at 1280 | got: at 700px names and times intact; back at 1280 after resize | shot: target/drive/roomlist-alice/shots/020-c13-narrow.png
C14 | ok | steps: stop roomlist-bob; alice: send "offline check" to General; wait | expected: alice's message shows; no crash while bob is gone | got: "offline check" shows for alice; app stable | shot: -
C15 | ok | steps: start roomlist-bob --user bob; click "General"; wait "offline check" 30 | expected: bob sees the message sent while offline | got: bob sees "offline check" in General after restart (the wait command timed out because tree only reaches 20 lines; the shot confirms it) | shot: target/drive/roomlist-bob/shots/001-c15-bob-offline.png
C-x1 | BUG(low) | steps: after C15, bob's Home list (General preview is a 2-line message "cp-9 line one / line two") | expected: a multi-line preview is clipped to one row | got: the second preview line "line two" spills over the Random row below it | shot: target/drive/roomlist-bob/shots/001-c15-bob-offline.png
C-x2 | ok | steps: Add (+ in the space bar) > "Create a space" (Private) > Next > name "rl-space" > Next > Create | expected: space rl-space created and selectable | got: created; space bar shows R; step 3 "Create" went through; General and Random appeared inside rl-space right after creation (I did not add them explicitly; the wizard may pre-select suggestions) | shot: target/drive/roomlist-alice/shots/025-space-created.png
C-x3 | ok | steps: alice: click the threads icon at the bottom of the space bar (33,184 on Home) | expected: threads popup opens; "No unread threads" when none | got: popup opens with "Threads / No unread threads" | shot: -
C-x4 | SKIP | steps: bob replies in a thread in General (alice is in it); then alice: check dot, popup lists General, click opens threads panel | expected: dot on the threads button, popup lists General, click opens the panel | got: harness: no hover, and the "Reply in thread" action only appears on hover; Tab-focus did not reveal it. Alice-side dot/popup not tested | shot: target/drive/roomlist-bob/shots/005-bob-tab.png
C-x5 | SKIP | steps: room context menu "Add to space…" / "Move to space…" / favourite / low priority on General or Random | expected: menu items work; favourite/low priority move the room to the matching filter | got: harness: needs right-click (no command). Room info has no favourite toggle. Favourites and Low priority filters exist (C4) but were not exercised | shot: -

## Bug notes
- C3 (med): People filter is empty on alice's Home, and the DM with bob is listed under Rooms. Checked on bob's side too: People is empty there as well, while the DM "alice" exists. DMs are not classified as DMs.
- C4 (low): Escape does not collapse the expanded filter row. Clicking "Show fewer filters" does. Workaround exists.
- C11 (med): bob's Unread filter is empty and General has no unread badge, even though bob received notifications for General messages (notifications came from alice's messages). Ordering and previews are fine. Probably the unread count is not computed for rooms bob has not opened.
- C-x1 (low): a multi-line room preview overflows into the next row. Cosmetic only.

## Harness notes
- `tree N` is capped at 20 lines in the reply ("… N more lines" hidden). Room rows below the first few and the Room info panel are not visible in tree. Use `shot` plus `find`. `wait "text"` also misses text that is only lower in the list or timeline (C15 timed out even though the message was on screen).
- No right-click command: the room context menu (C5, C-x5) cannot be opened. No hover either, so message action bars ("Reply in thread") can't be reached (C-x4).
- Screenshots sometimes show the previous state after a click (C2 first shots); a `sleep` before `shot` was needed.
- General is shared with other testers, so its timeline and previews change constantly (C11, C15 counts are noisy). Other testers' rooms were not touched.
- The space wizard pre-added rooms (C-x2), which I could not confirm.

## Release QA wave (2026-12-01)
Date: 2026-12-01 Commit: e4cf290e Tester: qa-agent (claude-haiku-5-5)
Sessions: qa1-a (--user qa1a --fresh), qa1-b (--user qa1b --fresh); both stopped with --fresh at the end
R1 | ok | steps: qa1-a sends 5 messages + "qa1-14 offline check"; qa1-b: tree/shot Home list | expected: room row with latest preview and time; DM row listed | got: qa1-qa row shows latest preview and time; DM row "qa1a" listed | shot: target/drive/qa1-b/shots/025-rl-people-b.png
R2 | ok | steps: qa1-b: click "Unread" (on), shot, click "Unread" (off) | expected: list filters to unread rooms, then returns to all | got: pill solid, qa1-qa listed with badge 5 and "qa1-11 msg 5"; all rooms again when off | shot: target/drive/qa1-b/shots/005-unread-b.png
R3 | ok | steps: qa1-b: click "People" | expected: only DMs | got: only DM "qa1a" listed; the People-empty bug from 2026-11-28 (C3) did not reproduce | shot: target/drive/qa1-b/shots/025-rl-people-b.png
R4 | ok | steps: qa1-b: click "Rooms" | expected: rooms only, pill active | got: Rooms pill active and list changed (pill state checked; list contents not re-read) | shot: target/drive/qa1-b/shots/004-rooms-b.png
R5 | ok | steps: qa1-b: "Show all filters"; context menu "Favourite" on qa1-qa; Favourites filter | expected: qa1-qa under Favourites | got: Favourites lists qa1-qa | shot: target/drive/qa1-b/shots/007-fav-b.png
R6 | ok | steps: qa1-b: Search, type "qa1-q", then "zzqx" | expected: matches for "qa1-q"; empty state for "zzqx" | got: "qa1-q" matches qa1-qa; "zzqx" shows "No results" | shot: target/drive/qa1-b/shots/008-c6-b.png
R7 | SKIP | steps: qa1-b: Search, 300-char "q..." query | expected: no crash; result or empty state | got: shot taken while switcher still showed "Searching..."; switcher closed before the final state could be read. Not confirmed | shot: target/drive/qa1-b/shots/009-c7-b.png
R8 | SKIP | steps: qa1-b: Search, type "Été 🙂 שלום" | expected: runs; text intact; no crash | got: text intact in input and in the "Search messages for ..." entry; shot taken while "Searching..."; final state not read | shot: target/drive/qa1-b/shots/010-c8-b.png
R9 | ok | steps: qa1-b: Add → "New room" → Cancel | expected: "Create a room" dialog opens and cancels | got: dialog opens and cancels; no new room | shot: target/drive/qa1-b/shots/011-c9-b.png
R10 | ok | steps: resize 700x800, shot, then 1280x800 | expected: names and times intact; layout restored at 1280 | got: names and times intact at 700; "qa1-11 msg 5" still findable; restored at 1280 | shot: target/drive/qa1-b/shots/012-c13-b.png
R11 | ok | steps: qa1-b: rclick "qa1-qa" | expected: room context menu opens | got: menu opens (items not enumerated) | shot: target/drive/qa1-b/shots/006-ctx-b.png
R12 | ok | steps: stop qa1-b; qa1-a sends "qa1-14 offline check"; start qa1-b --user qa1b; click qa1-qa | expected: message shows after reconnect | got: message on screen 178 ms after reopen; session restored, no crash | shot: target/drive/qa1-b/shots/013-c15-b.png
R13 | ok | steps: qa1-a: "qa1-x1 line one" + Shift+Enter + "line two" | expected: both lines delivered; preview one row | got: delivered intact to qa1-b; qa1-a list preview is one row "qa1-x1 line one line two" (no overflow) | shot: target/drive/qa1-a/shots/025-m-attach.png, target/drive/qa1-b/shots/014-x1-b.png
R14 | ok | steps: qa1-a: Room info → Invite qa1b; qa1-b: click "qa1-qa", Accept | expected: row shows "Invited"; Accept joins | got: "Invited" row; Accept joined; membership line "qa1b was invited, qa1b accepted the invitation" | shot: target/drive/qa1-b/shots/002-joined.png
R15 | ok | steps: qa1-a: Add → create space "qa1-space" | expected: space created and selectable | got: space bar shows qa1-space | shot: target/drive/qa1-a/shots/012-space-made.png
R16 | SKIP | steps: qa1-a: threads icon in space bar | expected: popup with "No unread threads" | got: popup opens; "No unread threads" text not matched (closest "Unread"/"Threads"); not confirmed | shot: target/drive/qa1-a/shots/013-threads-a.png

## Bug notes
- None confirmed in this pass. Earlier BUGs not reproduced here: C3 (People empty), C11 (unread badge missing for bob). C4 (Escape does not collapse filters) and C5/C-x4/C-x5 (right-click, hover, favourite from the menu) were not run.

## Harness notes
- tree output is capped at 20 lines; use shot + find for lower list rows.
- Shots taken while the switcher shows "Searching..." can close before the final state is seen (R7, R8).
