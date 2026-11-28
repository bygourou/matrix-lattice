# Live QA: E2EE (verify, backup, recovery, UTD)
Date: -   Commit: -   Tester: -
Sessions: e2ee-alice (--user alice), e2ee-bob (--user bob). The DM "bob" (alice-bob) is encrypted
C1 | TODO | steps: alice: click "Later" on "Verify this device" if shown; tree 15 | expected: the banner is dismissible; the banner does not return on the next command | got: - | shot: -
C2 | TODO | steps: alice: click "Verify" on the banner; tree 25 | expected: the verification flow opens (choose a method; emoji or QR); Cancel closes it | got: - | shot: -
C3 | TODO | steps: alice: open the DM "bob"; click the composer (700 768); type "secret one"; key enter | expected: the message shows; the room shows the encryption shield | got: - | shot: -
C4 | TODO | steps: bob: click "alice" (the DM row); wait "secret one" 20 | expected: bob reads it (decrypted); no "Unable to decrypt" text | got: - | shot: -
C5 | TODO | steps: alice: open settings > Security; find "Recovery" / "Key backup"; tree 20 | expected: the backup and recovery section shows its state (set up or not) | got: - | shot: -
C6 | TODO | steps: alice: start key backup setup if offered; Cancel at the first step | expected: nothing set up; no crash | got: - | shot: -
C7 | TODO | steps: bob: the DM: find "Unable to decrypt" (if any: BUG med) | expected: no UTD text after bob has the keys | got: - | shot: -
C8 | TODO | steps: alice: type "secret ü 🙂 שלום" in the DM; key enter; bob: wait "secret" 20 | expected: arrives intact on bob's side | got: - | shot: -
C9 | TODO | steps: tools/drive stop e2ee-bob; alice: send "secret while away" in the DM; start e2ee-bob --user bob; click "alice" | expected: bob reads the message after reconnect; no UTD | got: - | shot: -
C10 | TODO | steps: alice: resize 700 800; open the room info of the DM; tree 15 | expected: the encryption info panel stays readable | got: - | shot: -
C11 | TODO | steps: alice: type a 2000-char secret in the DM; key enter | expected: sent or refused; the DM stays usable | got: - | shot: -
