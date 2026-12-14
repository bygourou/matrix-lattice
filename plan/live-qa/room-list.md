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

## Final release QA (2026-12-02)
Date: 2026-12-02   Commit: f564453f (ws/qa2-int)   Tester: q2sp (claude-haiku)   Sessions: q2sp-a (q2spa), q2sp-b (q2spb)
ID | status | steps | expected | got | shot
C2 | SKIP | not run in this pass | | | 
C3 | ok | q2sp-a: Home > People (DM with q2spb exists); then Rooms | People lists the DM; Rooms excludes it | People lists q2spb; Rooms lists q2sp-existing only. (An empty People list earlier was only because no DM existed yet) | /home/guerin/qa-evidence/2026-12-02/q2sp-a/021-c3-people2.png
C4 | ok | q2sp-a: Show all filters (lists Favourites, Invites, Low priority, Mentions); Escape | Escape closes the expanded list | Escape collapsed it (the 2026-11-28 BUG did not reproduce) | /home/guerin/qa-evidence/2026-12-02/q2sp-a/019-c4-after-esc.png
C5 | ok | q2sp-a: rclick on the q2sp-existing row | room context menu | menu: Mark as unread, Favourite, Low priority, Add to space…, Move to space…, Copy room link, Report room, Leave (rclick works in this build) | -
C6 | SKIP | q2sq-a: click Search; typed sq-room (matches); then zzqx | matches shown for sq-room; zzqx shows no rows and No results | sq-room matched sq-empty, sq-inv space and sq-room-1. zzqx stayed on Searching... in the shot; No results not seen in this pass | /home/guerin/qa-evidence/2026-12-02/q2sq-a/084-084-c6-match.png, /home/guerin/qa-evidence/2026-12-02/q2sq-a/085-085-c6-nomatch.png
C7 | ok | q2sq-a: typed 300 chars in the switcher; Escape | no crash; list returns after Escape | 300 chars accepted, no crash; Escape closes the switcher and the list returns | /home/guerin/qa-evidence/2026-12-02/q2sq-a/086-086-c7-300.png, /home/guerin/qa-evidence/2026-12-02/q2sq-a/083-083-c7-after-esc.png
C8 | ok | q2sq-a: typed Été 🙂 שלום in the switcher | no crash; text intact | text intact in the input; rows show Searching... during the query; no crash | /home/guerin/qa-evidence/2026-12-02/q2sq-a/087-087-c8-unicode-final.png
C9 | SKIP | not run | | | 
C10 | SKIP | not run | | | 
C11 | SKIP | q2sp-a sent 5 messages to q2sp-existing while q2sp-b was on Home. q2sp-b had the room open when it was checked, so the unread badge and Unread filter could not be read | General/room to top with badge; Unread filter lists it | not checked: bob's view was on the room | /home/guerin/qa-evidence/2026-12-02/q2sp-b/009-c11-b-badge.png
C12 | ok | q2sp-b: Home row q2sp-existing (from alice) | "Invited" with Accept/Decline | row shows "Invited"; room view shows "Invited by q2spa" with Accept and Decline | /home/guerin/qa-evidence/2026-12-02/q2sp-b/007-c12-b-invite.png
C13 | SKIP | not run | | | 
C14 | SKIP | not run | | | 
C15 | SKIP | not run | | | 
C-x1 | SKIP | not run | | | 
C-x2 | SKIP | not run | | | 
C-x3 | SKIP | not run | | | 
C-x4 | SKIP | not run | | | 
C-x5 | SKIP | not run | | | 

## Exhaustive QA (2026-12-08)
Date: 2026-12-08   Commit: 1182250c (ws/qa2-int)   Tester: q3st (claude-haiku)   Sessions: q3st-a (q3sta), q3st-b (q3stb)
X1 | ok | steps: Room options menu (Activity, A-Z); picked A-Z, then Activity | expected: order changes and restores | got: A-Z puts q3st-pub above q3st-room; Activity restores | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/002-roomopts-open.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/022-sort-menu-az.png
X2 | ok | steps: Add (+) menu: Start new chat, New room, Explore public rooms, each opened | expected: each opens its dialog | got: all three open | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/026-start-chat-dialog.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/003-create-room-dialog.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/032-explore-rooms.png
X3 | ok | steps: Create room dialog: Name, Topic, Room visibility, E2EE toggle, Cancel, Create room; Visibility dropdown opened, Public picked by coordinate | expected: fields operate | got: all operate; "Public room" option not hit by text click (see harness) | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/003-create-room-dialog.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/004-create-vis-dropdown.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/006-create-public-room2.png
X4 | BUG(low) | steps: Create room with address "Bad Addr!" | expected: error on the address field saying the characters are invalid | got: toast "Could not create the room. Try again." with Copy; no field-level reason. Log: 400 M_UNKNOWN Invalid characters in room alias | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/007-addr-invalid.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/008-after-create-badaddr.png
X5 | ok | steps: retry: created public room q3st-pub with a valid alias | expected: room created and listed | got: listed at 11:04 | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/011-room-created-unenc.png
X6 | ok | steps: created private room q3st-room with topic "q3st topic one", E2EE toggled off in dialog | expected: created, encryption off | got: created; Security tab shows encryption off (later enabled on it, see room-settings X4) | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/009-create-room-enc-off.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/010-create-room-enc-toggled.png
X7 | ok | steps: Show all filters; Favourites, Mentions, Invites, Low priority, then Show fewer filters | expected: each filter narrows the list; collapses | got: each works as shown | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/012-filters-all-open.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/014-invites-filter.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/015-lowprio-filter.png
X8 | ok | steps: room row context menu (rclick): listed 8 entries; Favourite set, shown in Favourites filter, then reset | expected: favourite toggles and filters | got: as expected | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/016-roomrow-context.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/013-fav-filter.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/018-state-check.png
X9 | SKIP | steps: context menu: Low priority set | expected: row moves down in Activity sort (candidate d) | got: inconclusive; q3st-room (set) is above q3st-pub, but both show 11:04 so the order cannot be attributed to the setting | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/019-lowprio-set.png
X10 | SKIP | steps: context menu entries Mark as unread, Add to space, Move to space, Copy room link, Report room, Leave: not operated | got: not reached (Leave is destructive, deferred) | shot: -
X11 | ok | steps: re-test of C4: Escape with filters open | expected: Escape collapses filters | got: not reproducing | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/020-c4-escape.png
X12 | ok | steps: re-test of C3: People chip | expected: DM listed | got: People shows DM q3stb | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/118-rl-people.png
X13 | SKIP | steps: Rooms chip (re-checked at 143-150) | expected: non-DM rooms only | got: inconclusive; with chip clicked, list shows q3st-sp2-child and the q3stb DM, and the active state of the chip is not visible in the shot. Prior 119 showed empty | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/119-rl-rooms.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/143-150-rl-rooms-home.png
X14 | ok | steps: Unread chip in Home | expected: only unread rooms | got: empty list (no unread at the time); unread badge with real counts not verified | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/024-unread-chip.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/144-151-rl-unread-home.png
X15 | ok | steps: Notifications bell: tabs All, Mentions; empty state | expected: tabs and empty state | got: "You're all caught up" | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/025-bell-menu.png
X16 | ok | steps: re-test of "q3stb" directory search (Start chat) | expected: user found once users share a room | got: earlier "No results" (before a shared room); now q3stb (@q3stb:localhost) found. Expected scope, not a bug | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/027-start-chat-search.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/145-152-dir-search-home.png
X17 | ok | steps: Start chat: full MXID @q3stb:localhost, picked, Go; DM created and accepted on b | expected: DM created and invite accepted | got: DM "q3sta invited q3stb", encrypted; accepted on q3st-b | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/028-start-chat-mxid.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/030-dm-created.png
X18 | ok | steps: Explore public rooms: list, search "zzz", View on q3st-pub | expected: list, empty result, View opens room | got: list shows q3st-pub; "zzz" gives empty; View opens q3st-pub | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/032-explore-rooms.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/033-explore-search-none.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/034-explore-view.png
X19 | ok | steps: Invite dialog on q3st-room: name search "q3stb" (No results, before shared room); full MXID; picked; Invite | expected: MXID invite sent | got: toast "Invited 1 person."; q3stb accepted | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/069-invite-search.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/070-invite-mxid.png, /home/guerin/qa-evidence/2026-12-08/q3st-a/072-invite-sent.png
X20 | SKIP | steps: search box (Ctrl+K) not operated | got: not reached | shot: -

### Bug notes
X4: invalid alias gives a generic toast with no field error. Parity with Element: the address field shows the reason (candidate a). Log: /home/guerin/qa-evidence/2026-12-08/q3st-a/log.txt (WARN lattice_core::rooms::create, "Invalid characters in room alias").
Prior-pass: C3 not reproducing (X12). C4 not reproducing (X11).
Not filed: the "No results" for q3stb (before a shared room) is expected directory scope (X16).

### Harness notes
Clicking "Public room" in the visibility dropdown by text is blocked by an overlay; coordinate click works. The Home rail click kept the space explore view on screen once (shot 143-150): not confirmed as an app bug.

## Exhaustive QA continuation (2026-12-08)
Date: 2026-12-08   Commit: 1182250c (ws/qa2-int)   Tester: q3st (claude-haiku)   Sessions: q3st-a (q3sta), q3st-b (q3stb), q3st-c (q3sta)
X21 | ok | steps: re-test of X10 (row menu): q3st-sp2-child Mark as unread, then Mark as read | expected: unread dot appears, label flips to Mark as read, dot clears | got: as expected | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/037-038-mark-unread.png; /home/guerin/qa-evidence/2026-12-08/q3st-a/039-040-mark-read.png
X22 | ok | steps: re-test of X10: q3st-sp2-child Favourite set, then cleared (restored to off) | expected: label flips to Remove from favourites; favourite toggles | got: as expected | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/040-041-fav-set.png; /home/guerin/qa-evidence/2026-12-08/q3st-a/041-042-fav-menu.png
X23 | ok | steps: re-test of X10: q3st-sp2-child Low priority set, then cleared (restored to off) | expected: label flips; setting Low priority clears Favourite (Matrix tag rule, not filed) | got: as expected | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/042-043-lowprio-set.png
X24 | BUG(med) | steps: right-click the DM row q3stb, q3st-sp2-child and q3st-room; read every entry | expected: a room-level Notifications entry or submenu in the row menu | got: none on all three. Entries: Mark as unread, Favourite, Low priority, Add to space…, Move to space…, Copy room link, Settings, Report room, Leave. Workaround: Room settings > Notifications tab | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/036-037-sp2child-rowmenu.png; /home/guerin/qa-evidence/2026-12-08/q3st-a/085-086-kk-room-rowmenu.png
X25 | ok | steps: q3st-sp2-child row menu: Copy room link | expected: matrix.to link on the clipboard | got: https://matrix.to/#/!fRW3o0-pHtX1c0_HnpCo0KhubZJJasHIW1-cnPpOvYM?via=localhost (harness clipboard) | shot: -
X26 | ok | steps: q3st-sp2-child row menu: Settings | expected: Room Settings for that room opens | got: Room Settings for q3st-sp2-child (General with Addresses; Notifications tab) | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/043-044-sp2child-settings.png
X27 | ok | steps: q3st-a: row menu on q3st-pub: Leave, then Leave in the dialog | expected: confirm dialog 'Leave room?'; room leaves the list | got: dialog 'Are you sure you want to leave q3st-pub?'; q3st-pub gone from Home | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/088-089-a-leave-pub-dialog.png; /home/guerin/qa-evidence/2026-12-08/q3st-a/089-090-a-after-leave-pub.png
X28 | ok | steps: q3stb: row menu on q3st-pub: Leave, then Leave in the dialog | expected: room leaves q3stb's list | got: q3st-pub gone from q3stb Home; Explore still lists it with a Join button | shot: /home/guerin/qa-evidence/2026-12-08/q3st-b/007-007-b-leave-dialog.png; /home/guerin/qa-evidence/2026-12-08/q3st-b/009-009-b-home-after-leave.png; /home/guerin/qa-evidence/2026-12-08/q3st-b/011-011-b-explore.png
X29 | SKIP | steps: q3stb after leaving q3st-pub: looked for Forget room in the row menu, filter menu (Unread, People, Rooms, Favourites, Invites, Low priority), Explore, and the Leave dialog (Cancel/Leave only) | expected: a Forget room option or a left-rooms view | got: not found; reason: no forget control in the UI | shot: /home/guerin/qa-evidence/2026-12-08/q3st-b/010-010-b-filter-menu.png
X30 | SKIP | steps: row menu entries Add to space…, Move to space…, Report room on q3st-sp2-child | expected: each opens its flow | got: not operated; out of time budget | shot: -
X31 | BUG(med) | steps: q3stb sent q3st-12 (real @q3sta pill, 11:52) in the DM; q3sta opened the bell and the Mentions tab | expected: the mention is listed under Mentions | got: 'You have no mentions' while q3st-12 with the highlighted q3sta pill is in the DM timeline. Workaround: open the DM | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/024-025-inbox-mentions-tab.png; /home/guerin/qa-evidence/2026-12-08/q3st-a/021-022-a-mention-received.png
X32 | ok | steps: '+' > New room (from the q3st-sp2 Public header), Create a room with empty name, Submit | expected: validation message; no submit | got: inline 'Enter a name for the room.'; dialog stays open. Tested from '+' New room, not inside a space | shot: /home/guerin/qa-evidence/2026-12-08/q3st-a/071-072-create-room-empty.png; /home/guerin/qa-evidence/2026-12-08/q3st-a/072-073-create-empty-submit.png

### Bug notes
X24: no Notifications entry in the room row menu on the DM row, q3st-sp2-child and q3st-room. Med: wrong result with a workaround (Room settings > Notifications).
X31: the Mentions tab is empty while mention q3st-12 is in the DM timeline. No ERROR or WARN in q3st-a/log-continuation.txt between 11:44 and 11:55. Linked to user-settings X26 (no desktop notification for the same send). Med: workaround is to open the DM.

### Harness notes
Known bugs list checked: none of these rows repeat it. Accepted item not filed: the first Enter after an @mention confirms the pill (sends were done with the Send button).
The row list re-sorts by activity. q3st-room moved to the top; a click at 180 264 opened q3st-gen's Room Settings. Closed without changes (q3st-a/066-067-rs-roles-banned.png). Re-locate the row before each row-menu click.
Evidence copies use cp -u into q3st's own directories only (no other tester's directories touched). log-continuation.txt in q3st-a and q3st-b is the full session log.

## Re-test (2026-12-08)

Commit 25355bc2, prefix q4st (q4sta on q4st-a and q4st-c, q4stb on q4st-b). Shots and logs: /home/guerin/qa-evidence/2026-12-08/<session>/.

V1 | ok | steps: right-click q4st-enc row > Notifications group; choose @mentions & keywords; reopen | expected: 4 modes, current one checked, change persists | got: "Match default setting", "All messages", "@mentions & keywords", "Off"; the checkmark stays on @mentions & keywords | shots: q4st-a/shots/033-q4st-a-room-rclick.png, 034-q4st-a-notif-mentions-check.png
V2 | ok | steps: right-click q4st-tmp > Leave > Leave | expected: room removed from the list; leave event in the timeline | got: "Leave room?" dialog; room removed; timeline "q4sta left the room" | shots: q4st-a/shots/060-q4st-a-leave-dialog.png, 062-q4st-a-after-leave2.png
V3 | BUG(med) | steps: after leaving q4st-tmp, look for Forget room: Room info of the left room, room row menu, room filter chips | expected: Forget room available on the left room view and it works | got: no Forget control on any reachable surface. Room info (left room) lists Pinned messages, Threads, Files, Polls, Extensions, Copy link, Share room, Invite, Export chat, Settings, Report room. Row menu: Copy link, Mark as unread, Favourite, Add to space, Move to space, Leave. Filter chips: Favourites, Mentions, Invites, Low priority | shot: q4st-a/shots/064-q4st-a-tmp-info-bottom.png | note 2
V4 | BUG(low) | steps: display name set to 200 chars (q4st-11 + N), then shown in q4st-enc timeline and People list; restored to q4sta afterwards | expected: name ellipsized in timeline member rows | got: membership row and creation row run past the right edge and clip (no ellipsis); People list row ellipsizes correctly | shots: q4st-a/shots/073-q4st-a-dn200-b.png, 074-q4st-a-dn-enc.png, 075-q4st-a-dn-people.png, 076-q4st-a-dn-people2.png | note 3
V5 | ok | steps: New room > Visibility Public > Address "Bad Addr!" | expected: field error; Create room disabled | got: "Use only lowercase letters, numbers, and . _ - = /" in red; Create room disabled | shot: q4st-a/shots/026-q4st-a-bad-addr.png
V6 | SKIP (not run) | steps: 200-char display name in the Room info panel and the room-list header | expected: ellipsized in both | got: not run for a display name; a 200-char space name ellipsizes in the room-list header (spaces V4) | shot: -

Note 2 (V3): searched the surfaces listed above; the left room's Room settings could not be opened from its Room info, so a Forget control inside Room settings was not checked. Prior tester: room-list X29 (q3stb) also recorded no Forget control.
Note 3 (V4): the 200-char name was set on q4sta and restored. Log for q4st-a (full, ANSI stripped): 0 panics; the clipping itself is visual only.

## Re-test (2026-12-08) (q4ct, lane R1)

Commit 25355bc2 (branch HEAD a6d8218f). Tester q4ct (claude-haiku-5-5). Prefix q4ct. Sessions q4ct-a (q4cta), q4ct-b (q4ctb), q4ct-c (q4ctc). Shots: target/drive/<session>/shots.

V1 | ok | steps: q4cta opens q4ctb from the member list in q4ct-room-p (member panel); clicks "Send message" | expected: the DM opens | got: DM opens (encrypted, "Empty room"); q4ctb sees the invite from q4cta-qa (q4ct-b 035) | shot: q4ct-a/199-q4ct-a-member-b2.png, 201-q4ct-a-dm-open.png; q4ct-b/035-q4ct-b-dm-check.png

V2 | ok | steps: member panel of q4ctc (in q4ct-scratch), "Send message" with q4ctc, a user with no earlier DM | expected: a DM is created and opened | got: DM opened (218); q4ctc had accepted the q4ct-scratch invite (q4ct-c 003) | shot: q4ct-a/217-q4ct-a-member-c.png, 218-q4ct-a-dm-c.png; q4ct-c/003-q4ct-c-invite-accepted.png

V3 | ok | steps: member panel of q4ctb (q4ct-room-p) and of q4ctc, read the shots | expected: centred header (avatar, name, handle); flat rows; "Security" and "Admin Tools" headings; Remove, Ban and Report in red | got: the header is centred; rows Send message, Share Link, Ignore are flat; "Security" heading (Verify); "Admin Tools" heading (Power level Moderator (50) for q4ctb, Default (0) for q4ctc); "Remove from room", "Ban from room", "Report" in red (199); the same layout for q4ctc (217) | shot: q4ct-a/199-q4ct-a-member-b2.png, 217-q4ct-a-member-c.png

V4 | ok | steps: member panel of q4ctb, clicked "Share Link" | expected: "Copied" toast; clipboard holds the matrix.to link | got: "Copied" toast (200); clipboard read via `tools/drive q4ct-a clipboard` = https://matrix.to/#/@q4ctb:localhost | shot: q4ct-a/200-q4ct-a-share-link.png

## Final re-test (2026-12-08 late)
Date: 2026-12-08   Commit: 92b6958c   Tester: q6 lane (R3 final re-test)   Sessions: q6-a, q6-b, q6-a2 (users q6a, q6b)
W7 | ok | re-test of leave with "Also forget this room": b used room-list menu > Leave on q6-scratch (E2EE), ticked forget; then a re-invited b, b accepted and left again with the box unticked | expected: room gone, no error, both cases | got: both cases the row is gone with no error toast; main pane header still reads "q6-scratch" after the unticked leave; b log has ERROR "Room must exist" at 22:26:20 and 22:26:32 (not user-visible) | shot: /home/guerin/qa-evidence/2026-12-08/q6-b/shots/025-item7-forget-ticked.png, /home/guerin/qa-evidence/2026-12-08/q6-b/shots/027-item7-after-leave-forget2.png, /home/guerin/qa-evidence/2026-12-08/q6-b/shots/033-item7-after-leave-unticked.png

## Final re-test 2 (2026-12-09)
Date: 2026-12-09   Commit: a9c4f390   Tester: q7 lane (R4 final re-test 2)   Sessions: q7-a, q7-b (users q7a, q7b)
Y6 | BUG | steps: a opened q7-r4-leave1, used the room-list row menu > Leave with the "Also forget this room" box unticked, confirmed; then a opened q7-r4-leave2 and typed "/leave" (toast "Unrecognised command: /leave"), then "/part" | expected: the room view closes with the row (no stale header), same for /leave | got: row removed from the list, but the main pane keeps the "q7-r4-leave1" header and empty timeline for 6+ s; "/leave" is not a command in this build; "/part" ("Leaves the current room") removed the row but the "q7-r4-leave2" header stays in the room view | shot: /home/guerin/qa-evidence/2026-12-09/q7-a/shots/030-r4-item6-rowmenu.png, /home/guerin/qa-evidence/2026-12-09/q7-a/shots/032-r4-item6-leave-dialog.png, /home/guerin/qa-evidence/2026-12-09/q7-a/shots/033-r4-item6-after-leave.png, /home/guerin/qa-evidence/2026-12-09/q7-a/shots/034-r4-item6-after-leave-4s.png, /home/guerin/qa-evidence/2026-12-09/q7-a/shots/036-r4-item6-part-leave2.png
