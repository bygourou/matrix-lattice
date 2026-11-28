# Live QA: media (images, files, voice, video, lightbox, export)
Date: -   Commit: -   Tester: -
Sessions: media-alice (--user alice), media-bob (--user bob). Test files: target/qa/ (run `pick` with absolute paths)
C1 | TODO | steps: alice: click "General"; click 1215 768 (paperclip); click "File"; pick <abs>/target/qa/gradient.png; click 700 768; key enter | expected: the image shows in alice's timeline as a thumbnail | got: - | shot: -
C2 | TODO | steps: bob: click "General"; wait "polish" 20 (or the image name); shot | expected: bob sees the thumbnail under alice's message | got: - | shot: -
C3 | TODO | steps: bob: click the thumbnail (tree shows nothing: use the position from shot) | expected: the lightbox opens full size; Escape closes it | got: - | shot: -
C4 | TODO | steps: alice: attach a file that is unreadable (drop <abs>/target/qa/locked.png) | expected: a toast "These files could not be attached (unreadable or larger...)" appears in the reply | got: - | shot: -
C5 | TODO | steps: alice: attach 3 files at once (pick 3 paths, File) | expected: three attachments in the composer; send; all three arrive | got: - | shot: -
C6 | TODO | steps: alice: attach gradient.png, then click "Remove attachment" | expected: the attachment is removed; the composer keeps working | got: - | shot: -
C7 | TODO | steps: alice: drop <abs>/target/qa/gradient.png on the window | expected: the file is attached to the composer (like the paperclip) | got: - | shot: - 
C8 | TODO | steps: alice: attach a file of 0 bytes (make one under target/qa/ with: : > target/qa/empty.bin) | expected: refused or sent with a clear size; no crash | got: - | shot: -
C9 | TODO | steps: alice: attach a file named with unicode and spaces: copy to target/qa/"ünï 🙂.png" and pick it | expected: the name shows intact in the composer and the timeline | got: - | shot: -
C10 | TODO | steps: alice: attach gradient.png, click Cancel (or Escape) before sending | expected: nothing is sent; the attachment is dropped | got: - | shot: -
C11 | TODO | steps: bob: click the file (or its download) (position from shot) | expected: the file is saved (a save dialog is answered by pick; else the download is done) with no crash | got: - | shot: -
C12 | TODO | steps: tools/drive stop media-bob; alice: send gradient.png; start media-bob --user bob; click "General" | expected: bob sees the image after reconnecting | got: - | shot: -
C13 | TODO | steps: alice: send the same image 5 times fast (attach + enter, 5 times) | expected: all five arrive; no crash; the timeline shows five | got: - | shot: -
