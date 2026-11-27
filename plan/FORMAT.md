# Plan file format

Rules for `plan/*.md`. Applies to new entries now; `plan/W8-calls.md` migrates when its lane closes.

1. One home per state: `plan/features.md` = what is done; `plan/open-points.md` = backlog and gaps;
   a lane file (`plan/W8-calls.md`) = that lane's checklist. Don't write the same state in two files.
2. One line per item: `- [x] 8.4 Call UI — <sha>; gap: <one line>`. Narrative (spikes, run
   instructions, measurements) goes to `plan/sdk-notes/<area>.md` or the commit message.
3. Cap each plan file at 150 lines.
4. Hand-overs are rewritten, not appended: replace the section with the current state.
