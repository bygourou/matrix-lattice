# Live QA: auth (password, OIDC, register, forgot, soft logout, sign out)
Date: 2026-11-28   Commit: ccdfe18   Tester: haiku-auth
Sessions: auth-a (signed out at start, then --user autha --fresh is NOT used: see notes), auth-b (--user authb --fresh, for C6, C12, C13)
C1 | ok | steps: start auth-alice; tree 20 | expected: "Sign in", "Homeserver", "Edit", "Continue", "Create account" on screen | got: all five on screen (default homeserver https://matrix-client.matrix.org/, plus "Sign in with QR code") | shot: -
C2 | ok | steps: click "Edit"; click "#input"; key a ctrl; key backspace; click "Continue" | expected: empty server is refused (error or Continue disabled); no crash | got: Continue greyed out (disabled) with empty field; no crash | shot: target/drive/auth-a/shots/001-c2-empty-server.png
C3 | ok | steps: Edit; click "#input"; key a ctrl; type "http://localhost:9"; click "Continue" | expected: an error that the server cannot be reached; the app keeps running | got: "Can't reach the server." shown under the field; app running | shot: -
C4 | ok | steps: Edit; click "#input"; key a ctrl; type 300 times "a" (one command each batch of 50); click "Continue" | expected: refused with an error; the field stays usable; no crash | got: "Something went wrong. Please try again." (red); field still accepts input (appended "Z" at end); no crash | shot: -
C5 | ok | steps: Edit; click "#input"; key a ctrl; type "https://ünï😀.example"; tree 10 | expected: the text is shown intact (no garbled glyphs); refused with an error; no crash | got: text intact in tree and shot (ü, ï, emoji render); refused with the same error; no crash | shot: target/drive/auth-a/shots/002-c5-unicode-url.png
C6 | ok | steps: start auth-bob --user bob | expected: "Welcome" on screen (find "Welcome" = 1) | got: started as authb (auth-b); find "Welcome" = 1 ("Welcome authb") | shot: -
C7 | ok | steps: start auth-alice; Edit; click "#input"; key a ctrl; type "http://localhost:8008"; click "Continue"; wait "Homeserver" 30; click "Continue"; login autha not-the-password | expected: the login is refused; the app stays on the browser screen (no "Welcome") | got: "ERR the server refused the sign-in of autha (wrong password?)"; still on "Go to your browser to complete sign in"; find "Welcome" = 0 | shot: -
C8 | ok | steps: (C7 state, before login) click "Cancel" | expected: back to the sign-in form with the homeserver shown | got: sign-in form back, homeserver http://localhost:8008/ shown | shot: -
C9 | ok | steps: sign-in form; click "Continue" five times in five commands with no sleep | expected: one browser sign-in only (wc -l target/drive/auth-alice/opened is 1); no crash | got: opened count 1 -> 2 (exactly one new browser sign-in across the five clicks; the count of 1 from C7 was already there); no crash | shot: -
C10 | ok | steps: sign-in form; click "Create account"; tree 15; click "Cancel" (or Back) | expected: the registration form shows; cancelling returns to sign-in; nothing created | got: on this OIDC server "Create account" opens the browser sign-up (authorize URL with prompt=create, by design per crates/ui/src/screens/auth/mod.rs:138), not an in-app form; Cancel returns to sign-in | shot: target/drive/auth-a/shots/003-c10-register.png
C11 | SKIP | steps: sign-in form; click "Forgot password" if shown (else SKIP) | expected: the reset form shows, with an email field; cancel returns | got: no "Forgot password" or "password" text on the OIDC sign-in form (find = 0) | shot: -
C12 | ok | steps: after C6 (auth-b signed in): click the avatar (label "User menu"), then "Sign out" | expected: sign-out confirmed (or immediate); the sign-in screen returns | got: "Sign out" is at the bottom of the menu (scroll needed); confirm dialog "Are you sure you want to sign out?"; confirmed; sign-in screen returns | shot: -
C13 | ok | steps: on the sign-in screen after C12: start login again with login bob | expected: Welcome appears again | got: needed homeserver reset to http://localhost:8008 first (sign-out resets it to matrix.org); then login authb; find "Welcome" = 1 | shot: -
C14 | ok | steps: resize 600 500; tree 10; resize 1280 800 | expected: the sign-in form reflows (nothing clipped or overlapping); no crash | got: at 600x500 the card re-centres, all controls visible, nothing clipped; back to 1280x800 fine | shot: target/drive/auth-a/shots/005-c14-small.png
C15 | ok | steps: tools/drive stop auth-alice; start auth-alice (no --user) | expected: a fresh app is signed out (secrets are in memory): the sign-in screen shows | got: sign-in screen shows after stop/start (auth-a; note auth-a was never signed in, so this check is weak) | shot: -

Notes (no BUG found):
- Sessions renamed per lead's brief: auth-alice -> auth-a (no --user), auth-bob -> auth-b (--user authb --fresh). Accounts: autha is not created; C7 used login autha (wrong password, refused as expected). auth-a was never signed in, so C15 only shows the sign-in screen.
- C9: the opened-file baseline was 1 (from C7), so the check is the delta: +1 for five clicks.
- C10: the first Cancel showed no change in tree for ~2 s; the second Cancel worked. Log shows each cancel registered. Not filed.
- C13 helper note: `login authb` while the form shows matrix.org fails with connection refused; it works after Continue opens the browser step on localhost:8008.
- Stopped with `stop --fresh` for both auth-a and auth-b (data wiped). Other lanes untouched.

## Release QA wave (2026-12-01)
Date: 2026-12-01   Commit: e4cf290e   Tester: qa1 (claude-haiku-5-5)
Sessions: qa1-a (signed out, no --user), qa1-b (--user qa1b --fresh). Both stopped with `stop --fresh`.
R1 | ok | steps: start qa1-a --fresh (no --user); tree 20 | expected: "Sign in", "Homeserver", "Edit", "Continue", "Create account" on screen | got: all five on screen (default https://matrix-client.matrix.org/, "Sign in with QR code") | shot: -
R2 | ok | steps: Edit; click "#input"; key a ctrl; key backspace; click "Continue" | expected: empty server refused (error or Continue disabled); no crash | got: Continue does not advance; form stays; no crash | shot: -
R3 | ok | steps: Edit; click "#input"; key a ctrl; type "http://localhost:9"; click "Continue" | expected: error that the server cannot be reached; app keeps running | got: "Can't reach the server." under the field; app running | shot: -
R4 | ok | steps: Edit; click "#input"; key a ctrl; type 300 "a" (6 x 50); click "Continue"; click "#input"; type "Z" | expected: refused with error; field stays usable; no crash | got: "Something went wrong. Please try again."; field still accepts input ("Z" appended); no crash | shot: -
R5 | ok | steps: click "#input"; key a ctrl; type "https://ünï😀.example"; click "Continue"; tree 10 | expected: text shown intact; refused with error; no crash | got: input shows the text intact; "Something went wrong. Please try again."; no crash | shot: target/drive/qa1-a/shots/001-c5-unicode-url.png
R6 | ok | steps: start qa1-b --user qa1b --fresh; tree 20 | expected: "Welcome" on screen (find "Welcome" = 1) | got: start printed "warning: qa1b cannot log in with qa1b-password" then signed in; "Welcome qa1b" on screen (find = 1) | shot: -
R7 | ok | steps: qa1-a: Edit; type "http://localhost:8008"; Continue; wait "Homeserver"; Continue; wait "Go to your browser"; login qa1a not-the-password | expected: login refused; stays on browser screen; no "Welcome" | got: "ERR the server refused the sign-in of qa1a (wrong password?)"; still on "Go to your browser to complete sign in"; find "Welcome" = 0 | shot: -
R8 | ok | steps: (R7 state) click "Cancel" | expected: back to sign-in form with homeserver shown | got: sign-in form back, homeserver http://localhost:8008/ shown | shot: -
R9 | SKIP | steps: sign-in form; click "Continue" five times, no wait | expected: one browser sign-in only; no crash | got: first Continue opened the browser step; the other four clicks landed on that screen (no Continue there); no crash. No browser-open record in the session log (only "browser login cancelled" lines), so the open count cannot be measured here | shot: -
R10 | ok | steps: Cancel; click "Create account"; tree 15; click "Cancel" | expected: registration form shows; cancel returns to sign-in; nothing created | got: "Create account" opens the browser sign-up step (OIDC, by design as on 11-28); Cancel returns to sign-in with "Create account" shown | shot: -
R11 | SKIP | steps: sign-in form; find "Forgot password" / "password" | expected: reset form with email field, cancel returns (SKIP if not shown) | got: neither text on the OIDC sign-in form (find = 0); not shown, so SKIP | shot: -
R12 | ok | steps: qa1-b: click "User menu" (34,24); click "Sign out" (menu, bottom); click "Sign out" 2 (confirm button) | expected: sign-out confirmed; sign-in screen returns | got: "Are you sure you want to sign out?" dialog; confirmed; sign-in screen returns (homeserver reset to matrix.org) | shot: target/drive/qa1-b/shots/001-c12-confirm.png
R13 | ok | steps: after R12: Edit; type "http://localhost:8008"; Continue; Continue; login qa1b qa1b-password; wait "Welcome" 30 | expected: Welcome appears again | got: browser step done (200); "Welcome qa1b" on screen (find = 1) | shot: -
R14 | ok | steps: resize 600 500; tree 10; resize 1280 800 | expected: form reflows (nothing clipped or overlapping); no crash | got: at 600x500 card re-centred, all controls visible; back at 1280x800 fine | shot: -
R15 | ok | steps: stop qa1-a (data kept); start qa1-a (no --user); tree 6 | expected: fresh app is signed out; sign-in screen shows | got: "Sign in" screen shows. Weak: qa1-a was never signed in in this run | shot: target/drive/qa1-a/shots/004-c15-start.png

Bug notes: none. R9 and R11 are SKIP (see reasons). Re-check of R2: no error text appeared; "Continue disabled" was not confirmed visually (the click just did nothing).

## Final release QA (2026-12-02)
Date: 2026-12-02   Commit: f564453f (ws/qa2-int)   Tester: q2us (claude-haiku)   Sessions: q2us-a (q2usa), q2us-fr (q2usc)
F1 | ok | steps: q2us-fr: Add account > Edit homeserver http://localhost:8008 > Continue > login q2usa (correct password) | expected: the second account signs in ("Welcome") | got: browser step completed (200) and "Welcome q2us QA Name" shown | shot: /home/guerin/qa-evidence/2026-12-02/q2us-fr/shots/008-add-ok.png
F2 | ok | steps: Add account > login q2usa with a wrong password | expected: refused with a message; app stays on the sign-in step | got: "the server refused the sign-in of q2usa (wrong password?)"; Cancel returns | shot: /home/guerin/qa-evidence/2026-12-02/q2us-fr/shots/007-add-wrong-pw.png
F3 | ok | steps: sign-in flow for q2usa/q2usc on localhost:8008 (OIDC browser step, completed by the harness `login` command) | expected: OIDC sign-in completes and shows Welcome | got: "Go to your browser to complete sign in" then Welcome for each account; no hang | shot: /home/guerin/qa-evidence/2026-12-02/q2us-fr/shots/023-signin-again.png
F4 | SKIP | steps: Add account > Create account | expected: registration form or a new account created | got: Create account opened the browser sign-up step ("Go to your browser to complete sign in") and cannot be completed by the harness; not worked around, Cancel returned. Reported to the pilot per the stack note | shot: /home/guerin/qa-evidence/2026-12-02/q2us-fr/shots/026-register-try3.png
F5 | ok | steps: q2us-fr: User menu > Sign out > "I don't want my encrypted messages"; then sign in again as q2usc | expected: sign-in screen returns; sign in works again | got: sign-in form with homeserver shown (after "Sign out" confirm); login q2usc works, Welcome q2usc | shot: /home/guerin/qa-evidence/2026-12-02/q2us-fr/shots/022-signed-out-c5.png, /home/guerin/qa-evidence/2026-12-02/q2us-fr/shots/023-signin-again.png
F6 | SKIP | steps: soft logout path | expected: soft logout keeps the session | got: not listed in this lane's steps and not exercised | shot: -
F7 | SKIP | steps: re-test of R9: sign-in form, click Continue five times | expected: one browser sign-in only | got: not re-run in this run (the sign-in forms were used with the harness login command) | shot: -
F8 | SKIP | steps: re-test of R11: sign-in and add-account forms, find "Forgot password" | expected: reset form or SKIP if not shown | got: the add-account form and the OIDC step show no "Forgot password" text (tree check); not shown, so SKIP | shot: -

### Bug notes
none (F4 SKIP as above)

### Harness notes
- The OIDC browser step was completed by the harness `login` command; the Create account path has no such helper.
- The homeserver default (matrix-client.matrix.org) is unreachable here: "Can't reach the server." until localhost:8008 is set.
