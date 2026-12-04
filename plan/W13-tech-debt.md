# W13 — tech debt for agent efficiency (2026-11-27)

Goal: fewer tokens to orient and edit, faster checks, fewer wasted runs. Read-only method (wc, grep, git log,
reading tools/ and docs/). **No cargo was run: no build or test timings exist yet** (T2, T14 add them). Tokens ≈ bytes/4.

## (a) Findings

### 1. Orientation cost

| File set | Lines | ~Tokens |
|---|---|---|
| AGENTS.md | 61 | 890 |
| docs/roles/*.md (orchestrator 86, implementer 29, reviewer 18) | 133 | 2.0k |
| docs/rules/*.md + docs/testing.md | 136 | 2.1k |
| docs/decisions.md · docs/reference-map.md (grep-only) · docs/kb/* | 379 | 6.7k |
| plan/*.md (top level, 13 files) | 707 | 12.7k |
| plan/sdk-notes/*.md (9 files, no index) | 2604 | 49k |

Start sets: **implementer** (AGENTS, implementer, testing, rules/core, rules/ui) = 12.5 KB, ~3.1k tokens: fine.
**Orchestrator** (AGENTS, orchestrator, 00-overview, open-points, features) = 25 KB, ~6.2k tokens: heavy,
and open-points is stale (section 1, stale).

Duplicated rules (quoted):
1. Verify: AGENTS rule 6 "Verify with `tools/check -p <crate> [test-filter]`", testing.md step 1, implementer.md
   step 3, orchestrator.md step 4. Four copies.
2. Slots and timeout: AGENTS rule 6, testing.md ("use a 600000 ms Bash timeout, and on `BUSY` (exit 75) just run
   the command again"), orchestrator.md step 4, open-points Risks. "Two slots" is stated in five places.
3. Don't commit: AGENTS rule 9 "Don't commit unless you are an orchestrator", implementer.md "Never: commit",
   orchestrator.md step 5, D20.
4. Bare cargo: testing.md "Never run ... bare `cargo test`", AGENTS rule 6, the guard-cargo message.
5. i18n: docs/rules/ui.md, open-points "Feature lane process", w9-handover (the reference symlink), the script docstring.

Stale content:
- Paths: 48 repo-rooted paths in AGENTS/docs/plan; 47 exist (the "missing" one is the test name
  `testing/e2e/calls.rs::spike_...`). By hand, 12 of 13 spot-checked paths exist; `crates/ui/src/screens/notifications`
  was removed in `4615723`.
- `plan/ownership.txt` w6 lists `crates/ui/src/screens/notifications/*`, which matches nothing (the only stale glob).
- Done: `docs/roles/orchestrator.md` no longer names `ws/w11-features` (it says `ws/w11-<name>`).
- w9-handover says all other branches and worktrees were deleted; `git worktree list` shows 4, incl. `lattice-w11`.
- open-points (2026-11-26) says "W8 up to 8.2a", "8.2b WIP `7a2690e`" is next, and the flake "still fails ~1 in 4".
  W8-calls marks 8.3–8.5 done; `9ba6a5c` fixed the flake.
- D28 says "Calls stay off"; D32 reverses it with no superseded note. `core/Cargo.toml:15,21` and
  `ui/Cargo.toml:14` still say "off by default", but `app` now enables calls, search-index and video.
- Decision IDs out of order (D12, D21–24, D27, D25, D26, D28, D13–20, D29–32). D33 is unused.
- Two harnesses documented in w9-handover.md (pi and Claude CLI); `tools/session-stats.py` reads `~/.claude`.

### 2. Edit cost

`.rs` lines under `crates/` (668 files): ui 165 251 (326 files), core 101 081 (163), gallery 32 005 (120),
platform 14 548 (53), app 1 261 (3).

26 files are over 1500 lines. Test share = lines inside `#[cfg(test)]`:

| File (lines, test share) | File (lines, test share) |
|---|---|
| ui/theme/tokens/mod.rs 3551, 4% (generated part, T7) | core/rooms/members.rs 1731, 70% |
| core/timeline/registry.rs 2918, 54% | ui/screens/verification/mod.rs 1697, 54% |
| core/timeline/poll.rs 2649, 65% | core/api/rooms.rs 1670, 0% |
| ui/widgets/composer/mod.rs 2574, 51% | ui/widgets/rich_text/doc_widget.rs 1660, 12% |
| core/extras/store.rs 2553, 56% | ui/screens/auth/mod.rs 1626, 54% |
| gallery/pages/screens/user_settings.rs 2551, 48% | core/calls/call.rs 1621, 29% |
| core/extras/subscriptions.rs 2198, 35% | core/timeline/item.rs 1586, 97% |
| ui/widgets/rich_text/parse.rs 2181, 47% | ui/extensions/w10.rs 1585, 61% |
| core/extras/gif.rs 1968, 60% | ui/screens/user_settings/sessions.rs 1581, 47% |
| ui/screens/user_settings/account.rs 1875, 39% | …security.rs 1562, 50%; …encryption.rs 1532, 41% |
| core/extras/themes.rs 1805, 67% | core/rooms/room_list.rs 1507, 63% |
| core/api/extras.rs 1803, 13% · ui/widgets/composer/editor.rs 1741, 14% | |

- 436 of 668 files have an inline `#[cfg(test)]` module; 12 directories are named `tests`. Reading a file means
  reading its tests too.
- **Ownership overlap:** 661 of 668 `.rs` files match two or more lanes (excl. W9). `crates/ui/src/*` in w10, w11
  and w12 and `crates/core/src/*` in w11 cover nearly all code. `ui/src/app.rs` is matched by w6, w8, w10, w11, w12.
  Three files match nothing: `crates/brand/src/lib.rs`, `crates/hack/build.rs`, `crates/hack/src/lib.rs`.
- **Churn** since 2026-10-01 (840 commits): `ui/src/app.rs` 125 touches, then `i18n/en/w11.ftl` 84, `composer/mod.rs` 48.

### 3. Check speed

`tools/check -p <crate> [filter]` under one build slot: (1) `cargo fmt --check` then `cargo fmt` (two passes);
(2) colour-literal grep (ui, gallery); (3) `clippy --all-targets -D warnings` (own compile pass); (4) `cargo test -q
[filter]`. It prints no timing; `target/check/*.log` has no elapsed lines either.

Test binaries: one unit-test binary per lib crate, so a filter trims the run, not the compile. Test attributes: core 1745,
ui 3558, gallery 861, platform 291, app 15.

Hack crate (`crates/hack/Cargo.toml`) pins `experimental-search`, `matrix-sdk-search` and
`experimental-send-custom-to-device`, so search-index is covered. It does **not** pin `livekit`, `nokhwa`, `xcap`,
`cpal`, `gstreamer*`, `tray-icon`, `muda` or `gtk`. `app`'s defaults (`tray audio video calls search-index`) build
those with unpinned features. A second build of shared crates is possible but unverified (calls build: 13 min, 3.3 GB).

Default-feature gaps: `core` defaults to `[]`, so `tools/check -p core` skips 5 of 12 `core/src/calls/` files
(`call.rs` 1621 lines, `e2ee`, `media`, `video`, `mod`) and 4 search-index files. The handover's "core `--features
calls`: 133 passed" is a run nobody does by default. `ui` skips 4 video-gated files.

`import_element_i18n.py --check` takes 0.36 s but prints 45 noisy lines. Test runtime is unmeasured; gallery is a likely
hot spot (`harness::serial()` serialises its rendering; hypothesis).

### 4. Wasted runs

- **Flake:** `room_tiles::state_shows_the_room_events` failed ~1 run in 4 in parallel. Handover and `9ba6a5c` say
  fixed; verified by 60 loaded runs (T13).
- **guard-cargo** (10 commands tested): correct blocks: `cargo test -p core`, `cargo +stable clippy`, `sed -i` on `.rs`;
  correct allows: `cargo tree`, `cargo fmt`, `grep -n "cargo build"`, `git log --grep="cargo test"`.
  - **False positive:** `echo "run cargo check later"` is blocked (exit 2). The regex accepts any whitespace before
    `cargo`, so prose trips it; quoting `--grep` passes only because a quote precedes `cargo`.
  - **Contradiction:** `cargo run -p gallery` is blocked, yet `.claude/settings.json` allows `Bash(cargo run -p gallery:*)`.
- **check-ownership after merging main:** diffs `main...HEAD`, so main's files aren't flagged; only a sibling `ws/` merge would
  be. Not reproduced (no merges on ws branches; w8 passes).
- **i18n in worktrees:** `lattice-w8/reference` is a git-ignored symlink to `../element-rust/reference`. Without it the
  script can't find element-web, and nothing documents the `ln -s` in one place.

### 5. Plan-file sprawl

| File | Lines | Commits |
|---|---|---|
| plan/W8-calls.md | 98 | 25 |
| plan/open-points.md | 59 | 20 |
| plan/features.md | 53 | 10 |
| plan/parity-audit.md | 230 | 2 |
| plan/sdk-notes/calls.md | 417 | 10 |

- The W8 state is written in three files that disagree: W8-calls (8.2 `[ ]`), open-points (up to 8.2a), w9-handover (8.4, 8.5 done).
- W8-calls keeps narrative for finished items (8.0 spike go/no-go, run instructions, cost). That belongs in sdk-notes or the commit.

## (b) Prioritised task list

Size: S < 1 h, M ≈ half a day, L > 1 day. Parallel = safe alongside another task (no shared file, no cargo).

- [x] **T1. Fix guard-cargo false positives and the `cargo run` contradiction.** Done: guard matches cargo at command position only (quotes removed, split at separators); `cargo run -p gallery` allowed; `tools/hooks/guard-cargo --self-test` 14/14. Settings unchanged. Anchor the regex to command position (skip quoted text); then allow `cargo run -p gallery` or drop it from settings. Files: `tools/hooks/guard-cargo`, `.claude/settings.json`. Gain: fewer blocked turns. S. Parallel: yes.
- [x] **T2. `tools/check` times each step and runs fmt once.** Done: `OK fmt 1s clippy 31s test 92s (...)`, timings also in the log; fmt rewrites once, changed files found by hash snapshot. Elapsed seconds per step in the output and the log; use
  `cargo fmt --check` only on failure. Files: `tools/check`. Gain: the timing data section 3 lacks; one fmt pass less.
  S. Parallel: yes. Do first.
- [x] **T3. Default check covers shipped code.** Done: `--ship` (core calls,search-index; ui video; platform tray,audio,camera,screen-capture; app defaults), usage header and docs/testing.md; `ui --ship` passes (3559 passed). Add `tools/check -p core --ship` (`calls,search-index`) and
  `-p ui --ship` (`video`); W9's release gate runs them. Files: `tools/check`, `docs/testing.md`. Gain: 9 core and 4 ui
  files never compiled by default. S. Parallel: after T2.
- [ ] **T4. Measure, then pin call/video deps in hack.** `cargo tree -d` and `tools/check -p app` timings (W9). If shared
  crates build twice, pin the missing features via `tools/gen-hack`. Files: `crates/hack/Cargo.toml`. Gain: unknown; may
  remove a second build per `app` check. M. Parallel: no (Cargo, W9).
- [x] **T5. Make ownership honest.** Done: retired w1-w7/w10 globs, added w13/w14, check-ownership warns on stale globs. Remove the w6 notifications glob; decide with Em whether overlapping `ui/src/*` globs
  stay or lanes get their own files; make `tools/check-ownership` warn on globs matching nothing. Files:
  `plan/ownership.txt` (W9), `tools/check-ownership`. Obsolete: removed by D35 (`d87278d9`), no ownership hook or lists remain. Gain: real hook coverage. S (cleanup) / M (disjoint). Parallel: no.
- [x] **T6. Move inline tests out of the test-heavy files.** _Done: 10 files, one commit each; `tools/check -p core` and `-p ui` green. Lines before→after: item 1586→546, members 1731→510, poll 2649→908, themes 1805→584, store 2553→1112, registry 2918→1335, gif 1968→778, room_list 1507→557, w10 1585→616, account 1875→1144._ `tools/split-module.py` creates `tests.rs` submodules, in this
  order: `core/timeline/item.rs` (97%), `rooms/members.rs` (70%), `timeline/poll.rs`, `extras/themes.rs`, `extras/store.rs`,
  `timeline/registry.rs`, `extras/gif.rs`, `rooms/room_list.rs`, `ui/extensions/w10.rs`, `user_settings/account.rs`. Gain:
  about half the tokens to read these files; smaller diffs. M, one file per commit. Parallel: one core file at a time;
  owners (w2, w3, w4, w10) idle.
- [x] **T7. Separate generated tokens.** _Done: `tokens/mod.rs` 3551 → 740 lines (hand-written: Radius, Shadows, Tokens, COLOR_NAMES, tests); `tokens/generated.rs` 2820 lines (Colors, Space, Font). `tools/gen_tokens.py` writes generated.rs and the four palettes, never mod.rs; a rerun leaves them byte-identical._ Move `Colors`, `Space`, `Font` (from `tools/gen_tokens.py`) out of
  `ui/src/theme/tokens/mod.rs` into `tokens/generated.rs`; keep `Radius` and the rest by hand. Gain: a 3.5k-line file
  becomes a generated file nobody edits. S. Parallel: yes while w5 is idle.
- [x] **T8. One home per rule.** _Done: slot/timeout text only in testing.md; AGENTS rule 6 and the role files link to it; bare-cargo text points at the hook._ Slot and 600000 ms rule only in testing.md; hard rules only in AGENTS.md; role files
  link instead of repeating; drop the bare-cargo text from testing.md (point at the hook). Gain: ~250 tokens per role
  start, no drift. S. Parallel: yes; one writer on AGENTS.md.
- [x] **T9. Refresh stale state in one pass.** _Done: open-points and w9-handover refreshed (w9-handover rewritten, Claude CLI section removed); orchestrator branch name; D28 superseded-by-D32 note; D33 line added; "off by default" comments fixed. Nothing renumbered._ Fix open-points (W8 state, flake, feature-lane paragraph), w9-handover
  (branches, worktrees, old harness section), orchestrator.md:59, D28 "superseded by D32", the "off by default" comments in
  `core/Cargo.toml:15,21` and `ui/Cargo.toml:14`. Renumber nothing. Files: those plus `docs/decisions.md` (W9). Gain: no
  disagreeing state to reconcile. S. Parallel: docs yes; Cargo.toml and decisions no.
- [x] **T10. Plan format rule.** _Done: rule in `plan/FORMAT.md` (linked from AGENTS.md); W8-calls.md not migrated (lane open)._ (1) One home per state: features.md = done, open-points.md = backlog, lane plan = checklist.
  (2) One line per item: `- [x] 8.4 Call UI — <sha>; gap: <1 line>`; narrative moves to sdk-notes or the commit. (3) Cap
  each plan file at 150 lines. (4) Hand-overs are rewritten, not appended. Apply to W8-calls.md first. Gain: ~2k fewer
  orchestrator tokens. M. Parallel: rule text yes; W8 file no (lane open).
- [x] **T11. Index sdk-notes.** _Done: line-range contents block (≤8 lines) at the top of all 11 sdk-notes files._ Add a 10-line table of contents with line ranges to each `plan/sdk-notes/*.md`. Gain: avoids
  the largest accidental reads (up to 49k tokens). S per file. Parallel: one file per lane, when idle.
- [x] **T12. Quiet i18n check; no symlink in worktrees.** Done: `--check` prints one line (`-v` for the report); reference found via git common dir; verified in a temporary worktree without `reference/`. `--check` prints a count (the list with `-v`); the script finds
  `reference/` via `git rev-parse --git-common-dir`. Files: `tools/import_element_i18n.py` (w5/w11, when idle). Gain: 45 lines
  less per run; no manual `ln -s`. S. Parallel: yes if idle.
- [x] **T13. Close the flake with evidence.** Done: gallery `room_tiles::tests::state_shows_the_room_events` 60/60 under CPU load (3 loops × 20), full gallery suite 40/40 under load; core `extras::mute` 10/10, `extras::pinned` 5/5, `logout_pushes` 5/5. Fixed the logout/mute flakes (cause: the login push waited on the SQLCipher store open inside a 5 s await; mute counted its wait from a clock read before the open). Files: `core/src/extras/{features,mute,pinned,sections,status,saved,logger}.rs`, `core/src/ctx.rs` (`has_task`, test only). S. Parallel: no (cargo, W9).
- [x] **T14. Measure gallery and ui test runtime.** _Done 2026-11-30 (warm, one file touched): ui clippy 20 s, test 55 s (compile ~47, run ~6); core clippy 50 s, test 133 s (run 41); gallery clippy 12 s, test 26 s (run ~15). Compile dominates; file splits inside a crate don't change it._ After T2, time `tools/check -p gallery` and `-p ui` cold and warm; record
  compile vs clippy vs test in section 3. Then decide on nextest or splitting the gallery harness. S. Parallel: no (cargo, W9).
- [ ] **T15. Split ui only if T14 says compile dominates.** _Deferred to after 1.0 (lead): crate splits touch the dependency graph right before release; 1.0 refactor wave does file splits only (agent reading cost)._ Candidate: `widgets/` as its own crate (it depends on
  `core::api` only). Gain: a screen change no longer rebuilds widgets. L. Parallel: no (W9, after lanes merge).

## (c) What NOT to do

- **Switch to nextest now.** Compile dominates; nextest doesn't reduce it. Revisit after T14.
- **Split every file over 1500 lines**, or **move all tests to `tests/` dirs** (churns 436 files; tests use private items). T6 is enough.
- **A shared `CARGO_TARGET_DIR`** (D13 forbids it), **rewrite `tools/cargo`** (it works), **remove the ownership hook** (fix the glob, T5), **renumber decisions** (cosmetic; T9 adds superseded lines).
