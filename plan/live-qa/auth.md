# Live QA: auth (password, OIDC, register, forgot, soft logout, sign out)
Date: -   Commit: -   Tester: -
Sessions: auth-alice (signed out at start: no --user), auth-bob (only for C6)
C1 | TODO | steps: start auth-alice; tree 20 | expected: "Sign in", "Homeserver", "Edit", "Continue", "Create account" on screen | got: - | shot: -
C2 | TODO | steps: click "Edit"; click "#input"; key a ctrl; key backspace; click "Continue" | expected: empty server is refused (error or Continue disabled); no crash | got: - | shot: -
C3 | TODO | steps: Edit; click "#input"; key a ctrl; type "http://localhost:9"; click "Continue" | expected: an error that the server cannot be reached; the app keeps running | got: - | shot: -
C4 | TODO | steps: Edit; click "#input"; key a ctrl; type 300 times "a" (one command each batch of 50); click "Continue" | expected: refused with an error; the field stays usable; no crash | got: - | shot: -
C5 | TODO | steps: Edit; click "#input"; key a ctrl; type "https://ünï😀.example"; tree 10 | expected: the text is shown intact (no garbled glyphs); refused with an error; no crash | got: - | shot: -
C6 | TODO | steps: start auth-bob --user bob | expected: "Welcome" on screen (find "Welcome" = 1) | got: - | shot: -
C7 | TODO | steps: start auth-alice; Edit; click "#input"; key a ctrl; type "http://localhost:8008"; click "Continue"; wait "Homeserver" 30; click "Continue"; login alice not-the-password | expected: the login is refused; the app stays on the browser screen (no "Welcome") | got: - | shot: -
C8 | TODO | steps: (C7 state, before login) click "Cancel" | expected: back to the sign-in form with the homeserver shown | got: - | shot: -
C9 | TODO | steps: sign-in form; click "Continue" five times in five commands with no sleep | expected: one browser sign-in only (wc -l target/drive/auth-alice/opened is 1); no crash | got: - | shot: -
C10 | TODO | steps: sign-in form; click "Create account"; tree 15; click "Cancel" (or Back) | expected: the registration form shows; cancelling returns to sign-in; nothing created | got: - | shot: -
C11 | TODO | steps: sign-in form; click "Forgot password" if shown (else SKIP) | expected: the reset form shows, with an email field; cancel returns | got: - | shot: -
C12 | TODO | steps: after C6 (auth-bob signed in): click the avatar (label "User menu"), then "Sign out" | expected: sign-out confirmed (or immediate); the sign-in screen returns | got: - | shot: -
C13 | TODO | steps: on the sign-in screen after C12: start login again with login bob | expected: Welcome appears again | got: - | shot: -
C14 | TODO | steps: resize 600 500; tree 10; resize 1280 800 | expected: the sign-in form reflows (nothing clipped or overlapping); no crash | got: - | shot: -
C15 | TODO | steps: tools/drive stop auth-alice; start auth-alice (no --user) | expected: a fresh app is signed out (secrets are in memory): the sign-in screen shows | got: - | shot: -
