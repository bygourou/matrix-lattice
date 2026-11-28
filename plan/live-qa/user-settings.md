# Live QA: user settings (every tab)
Date: 2026-11-28   Commit: 2b202c9 (HEAD at start; HEAD moved to 8c94787 during the run)   Tester: pi QA (claude-haiku-5-5)
Sessions: user-settings-alice (--user alice); user-settings-bob (--user bob, only for the invite-rule check). Both stopped.
C1 | ok | steps: User menu > All settings; tree 25 | expected: settings open with the tabs listed | got: 14 tabs: Account, Notifications, Preferences, Sidebar, Security & Privacy, Encryption, Sessions, Appearance, Desktop, Voice & Video, Keyboard, Labs, Help & About, Features | shot: -
C2 | ok | steps: Account > Display name: select all, delete, (Save) | expected: refused, or the name is kept; no crash | got: Save stays disabled on an empty field; name stays "alice" | shot: -
C3 | ok | steps: Display name "Ünï 🙂 שלום", Save | expected: saved; new name shows in the user menu | got: saved; "Welcome Ünï 🙂 שלום" and avatar "Ü" shown; emoji and Hebrew render | shot: -
C4 | BUG(low) | steps: Display name = 200 chars ("abcdefghij" x20), Save, then open a room | expected: saved or refused with a message; no crash | got: saved with no length limit or message; the name runs past the window's right edge in the room timeline (cut off at the window edge); no crash | shot: target/drive/user-settings-alice/shots/017-c4-long-name-repro2.png
C5 | ok | steps: Appearance > Theme: Dark, Light, Match system | expected: window colours change each time; no crash | got: Dark and Light both repaint the window; Match system restored | shot: -
C6 | ok | steps: Appearance > Text size: 125 %, then 100 % | expected: text grows or shrinks; settings stay readable | got: whole UI scales; nav labels wrap ("Security & Privacy") but stay readable; restored to 100 % | shot: -
C7 | SKIP | steps: Notifications: look for "Enable notifications"; toggled every real control there | expected: toggle reflects each click | got: no "Enable notifications" control exists on Notifications (or Desktop); tested the controls that exist (DM/group radios, two mention toggles, keyword add/remove, Invites, Calls): all reflected clicks and persisted across reopen and restart | shot: -
C8 | ok | steps: Sessions; tree 20 | expected: this session listed as current; no crash | got: "Current device" lists "Lattice on Unknown device", Device ID 2a5GQQeP6y, "Unverified"; no rename control found (see Bug notes) | shot: -
C9 | SKIP | steps: Help & About: look for "Submit debug logs" | expected: off (no bug server) or a confirmation | got: no "Submit debug logs" control in this build (Help & About only has versions, links, legal, Advanced > Homeserver) | shot: -
C10 | ok | steps: resize 700 800; click every tab | expected: all tabs reachable; no clipped labels | got: all 14 tabs reached through the nav scroll; labels wrap, none cut off; window restored to 1280x800 afterwards | shot: -
C11 | ok | steps: Escape; reopen settings; click the last tab (Features) | expected: settings open; last tab works | got: Escape closes; reopen works; Features opens with its sub-tabs | shot: -
C12 | ok | steps: 5 tab clicks in 5 commands, no sleep (Sessions, Desktop, Voice, Keyboard, Appearance) | expected: final tab shows; no crash | got: Appearance shown as the final tab; no crash | shot: -
C13 | ok | steps: extra: rapid toggling: 10 Timeline switches in one batch with 200 ms gaps; then reopen | expected: each click registers and persists | got: all 10 match the batch after reopen (Preferences > Timeline) | shot: -
C14 | ok | steps: extra: invite rules. Alice: Security > "Allow users to invite you" OFF. Bob: new private room usettings-invite-1, invite @alice. Alice: ON; bob invites again. | expected: OFF: invite refused, alice sees nothing; ON: alice sees the invite | got: OFF: bob gets "Could not invite @alice:localhost. Try again." and alice's list stays empty; ON: alice's list shows usettings-invite-1 "Invited" (no toast, as Invites notifications were off) | shot: target/drive/user-settings-bob/shots/007-bob-invite-sent.png
C15 | BUG(med) | steps: extra: Labs > Developer mode, Show hidden events, Dehydrated devices all ON; `tools/drive stop user-settings-alice`, then start; reopen Labs | expected: all three stay ON | got: Developer mode stays ON; "Show hidden events in timeline" and "Dehydrated devices" come back OFF (reproduced on 2 restarts). Notifications and Preferences values did persist across the same restart | shot: target/drive/user-settings-alice/shots/001-labs-after-restart3.png
C16 | ok | steps: extra: Features > Streamer mode ON; reopen; back OFF | expected: names/avatars/previews hidden outside the open room; settings still usable | got: room names, avatars and the user name show as dots outside the open room; settings usable; back OFF restored the names | shot: -

## Bug notes
- C4 (low): display names have no length limit and no feedback. A 200-character name saves, then overflows horizontally (room timeline and the "Welcome" heading) past the window edge. Repro: Account > Display name = 200 chars > Save > open a room. Shot: target/drive/user-settings-alice/shots/017-c4-long-name-repro2.png.
- C15 (med): "Show hidden events in timeline" and "Dehydrated devices" (Labs) reset to OFF after `tools/drive stop` + `start`, while "Developer mode" persisted. Reproduced twice. Only the post-restart state was kept on disk (see Harness notes), so the shot shows the reset state. The Labs toggles may be stored in memory only; to confirm, check the stored settings file under target/drive/user-settings-alice/data.
- C8 (not verified as a bug): Sessions has no "Rename" control for the current session or for any device (searched the whole tab for "Rename"). If renaming is meant to exist in this build, that is a med gap; I did not rename anything.
- C14 (low UX): when a recipient's invite rule refuses an invite, the inviter sees only "Could not invite @alice:localhost. Try again.", which suggests a retry will work. No reason is given.
- Possible duplicate control (low, unverified): Preferences > Spaces "Show all rooms in Home" and Sidebar > "Show all rooms" look like the same setting: the Home room list showed duplicate rows when Preferences was ON and lost them when Sidebar was OFF.
- Not touched (per the rules): Account > Change password and Deactivate account; Encryption > Verify this device, Set up recovery, Reset cryptographic identity; Sessions > other devices (other testers' "Lattice on Unknown device" entries; nobody signed out); Network proxy field (would change the app's connection on start).
- Left behind: alice has a pending invite to room usettings-invite-1 (created by bob for C14). This is not a setting, so I did not decline it.

## Restore (checked before stopping)
- Account display name: "alice". Invite rule: ON. Notifications: DM/group "All messages", mention toggles ON, Invites ON, Calls ON, keyword "usettings-kw" removed.
- Preferences: back to the first-visit values (Show all rooms OFF, Ctrl+F OFF, 12 h OFF, always timestamps OFF, read receipts ON, typing ON, Surround OFF, trailing colon ON, auto language OFF, expand code OFF, line numbers ON, previews ON, autoplay videos OFF, Timeline all ON, NSFW OFF, invite prompt ON).
- Sidebar "Show all rooms": OFF (the first-visit room list had no duplicates, so OFF is the original).
- Encryption "Exclude insecure devices" OFF. Desktop: Start minimised OFF, hardware acceleration ON, spell check ON. Appearance: Match system, Modern, Compact OFF, High contrast OFF, 100 %. Labs: all OFF. Features: all OFF; Room list filters all ON.

## Harness notes
- Stop + start wipes `target/drive/<session>/shots/`. Alice's pre-restart screenshots are gone (numbering restarted at 001), so C2/C3/C5 etc. carry no shot. Bob's shots are still there.
- `click "text"` takes the first match on the whole window, not the modal. "Notifications", "Add", "Settings", "Invite" hit room-list items. Clicking outside the settings dialog closes it with no error. Several of my steps silently did this.
- `type` returns OK even when no input has focus (200 chars typed into nothing, once into an open room's view). `click "#input" 1` picks the first input on screen, which can be a composer.
- The tree does not show toggle or radio state (only labels), so every toggle state needed a screenshot.
- Clicking a switch in a long pane can scroll the pane (the Features list jumped after each click), so batched coordinate clicks landed on the wrong rows. I screenshotted after each batch.
- `tools/drive stop` is top-level only; `<name> stop` returns "unknown command".
- `tools/drive ls` still listed bob as up for a moment after `stop`.
- Resizing the window to 700 px moves every click target; I put it back to 1280x800.
