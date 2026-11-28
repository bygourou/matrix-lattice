# Live QA: multi-account
Date: -   Commit: -   Tester: -
Sessions: multi-account-alice (--user alice), multi-account-bob (--user bob). Each session is one app with one account
C1 | TODO | steps: alice: click "User menu"; tree 20 | expected: the menu lists the account and "Add account" (or "Sign in another account") | got: - | shot: -
C2 | TODO | steps: alice: User menu > Add account; tree 20 | expected: the sign-in form for a second account opens; Cancel returns | got: - | shot: -
C3 | TODO | steps: alice: add account as bob (Edit, homeserver, Continue, Continue, login bob) (login bob) | expected: the second account signs in ("Welcome" on screen); the account switcher shows both | got: - | shot: -
C4 | TODO | steps: alice: switch between the two accounts (User menu > the other account); tree 10 | expected: each account's rooms show; no mixed-up rooms | got: - | shot: -
C5 | TODO | steps: alice: with two accounts, send a message in General from the first account | expected: it is sent from the active account only (bob's name in the sender) | got: - | shot: -
C6 | TODO | steps: alice: sign out of the second account; tree 15 | expected: only the first account remains; no crash | got: - | shot: -
C7 | TODO | steps: alice: sign out of the last account | expected: the sign-in screen returns | got: - | shot: -
C8 | TODO | steps: alice: resize 700 800 with the account menu open; tree 10; resize 1280 800 | expected: the menu stays readable | got: - | shot: -
C9 | TODO | steps: tools/drive stop multi-account-alice; start multi-account-alice --user alice --no-login; then login alice | expected: a fresh app signs in with one account only (the in-memory store) | got: - | shot: -
C10 | TODO | steps: alice: add account with a wrong password (login bob badpassword after Continue) | expected: refused; the first account stays active; no crash | got: - | shot: -
