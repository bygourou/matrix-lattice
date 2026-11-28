# Live QA: composer (rich text, mentions, commands, drafts)
Date: -   Commit: -   Tester: -
Sessions: composer-alice (--user alice), composer-bob (--user bob)
C1 | TODO | steps: alice: click "General"; click 700 768; type "formatting"; find the formatting button (tree label "Formatting" or the "A" icon at the composer's left); click it | expected: a formatting toolbar shows (bold, italic, code...) | got: - | shot: -
C2 | TODO | steps: alice: type "@bo"; tree 15 | expected: a mention suggestion for bob appears; clicking it inserts "@bob" as a pill | got: - | shot: -
C3 | TODO | steps: alice: type "/" then tree 15 | expected: the command list shows (e.g. /shrug, /me); Escape closes it | got: - | shot: -
C4 | TODO | steps: alice: type "/shrug hi"; key enter | expected: the message is sent with the shrug prefix (¯\_(ツ)_/¯ hi) | got: - | shot: -
C5 | TODO | steps: alice: type "/unknowncmd x"; key enter | expected: an error or the text sent as-is, with no crash | got: - | shot: -
C6 | TODO | steps: alice: type "draft one"; click "Random" (or the bob DM); click "General" again | expected: the composer still shows "draft one" (drafts are kept per room) | got: - | shot: -
C7 | TODO | steps: alice: type 3000 characters; tree 10 | expected: the composer grows or scrolls; no crash; the send button still works | got: - | shot: -
C8 | TODO | steps: alice: type "שלום עולם 🙂" then key enter | expected: sent; the RTL text is aligned right on both sides | got: - | shot: -
C9 | TODO | steps: alice: type "line one", key shift enter, type "line two"; key enter | expected: a two-line message (shift+enter adds a line, enter sends) | got: - | shot: -
C10 | TODO | steps: alice: type "undo me"; key a ctrl; key backspace; key z ctrl | expected: the text returns after undo; no crash | got: - | shot: -
C11 | TODO | steps: alice: type "copy me"; key a ctrl; key c ctrl; click "General" (other room) then back; key v ctrl in composer | expected: "copy me" pastes into the composer | got: - | shot: -
C12 | TODO | steps: alice: type "abc"; key escape | expected: no crash; the text stays in the composer | got: - | shot: -
C13 | TODO | steps: bob: in General, click the composer; type "bob typing"; then alice: send from composer "x", check bob's composer is independent | expected: each composer keeps its own text | got: - | shot: -
C14 | TODO | steps: alice: resize 700 800; click 500 768 (composer); type "narrow"; resize 1280 800 | expected: the composer reflows; text kept; no crash | got: - | shot: -
C15 | TODO | steps: alice: type "emoji :smile" then tree 10 | expected: an emoji suggestion (or the text stays); no crash | got: - | shot: -
