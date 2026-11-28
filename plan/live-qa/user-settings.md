# Live QA: user settings (every tab)
Date: -   Commit: -   Tester: -
Sessions: user-settings-alice (--user alice)
C1 | TODO | steps: click "User menu" (the avatar, top-left); click "All settings" or "Settings"; tree 25 | expected: the settings open with the tabs listed (General, Appearance, Notifications, Security, Help, ...) | got: - | shot: -
C2 | TODO | steps: General tab: click the display name field; key a ctrl; type "" ; Save | expected: refused, or the name is kept; no crash | got: - | shot: -
C3 | TODO | steps: General: set the display name to "Ünï 🙂 שלום" and Save | expected: saved; the new name shows in the user menu | got: - | shot: -
C4 | TODO | steps: General: set a display name of 200 characters | expected: saved or refused with a message; no crash | got: - | shot: -
C5 | TODO | steps: Appearance: click the theme toggle to Dark, then Light, then back | expected: the window colours change each time; no crash | got: - | shot: -
C6 | TODO | steps: Appearance: change the font size (if a control shows); tree 15 | expected: the text grows or shrinks; the settings stay readable | got: - | shot: -
C7 | TODO | steps: Notifications: toggle "Enable notifications" off and on; alice: check the tree | expected: the toggle reflects each click; no crash | got: - | shot: -
C8 | TODO | steps: Security: click "Sessions" (if shown); tree 20 | expected: the list shows this session as current; no crash | got: - | shot: -
C9 | TODO | steps: Help: click "Submit debug logs" if shown (it may be off: SKIP with the reason) | expected: off (no bug server) or a confirmation; no crash | got: - | shot: -
C10 | TODO | steps: resize 700 800; click each tab in turn | expected: all tabs reachable; no clipped labels | got: - | shot: -
C11 | TODO | steps: Escape to close; reopen the settings; click the last tab | expected: the settings open and the last tab works | got: - | shot: -
C12 | TODO | steps: rapid: click 5 tabs in five commands, no sleep | expected: the final tab shows; no crash | got: - | shot: -
