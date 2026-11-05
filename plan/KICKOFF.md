# Kickoff (for Em)

## 0. Once, on this machine
```
cargo install sccache --locked      # D13: shared compile cache across worktrees
sudo apt install mold docker.io docker-compose-v2 jq build-essential pkg-config libssl-dev
```
`reference/` is already fetched (`tools/fetch-reference` re-fetches it).

## 1. iced spike (W5.0), first, alone
It can change the UI toolkit (D1), which W0.4 depends on. One session, Opus, in a
scratch folder:

> Do task 5.0 of plan/W5-ui-foundation.md in a throwaway crate under
> ~/Desktop/lattice-spike (not in this repo). Read AGENTS.md and docs/decisions.md D1
> first. Write the go/no-go result under task 5.0 with one line per must-have.

No-go on a must-have → we pick another toolkit before going further.

## 2. W0, one lead session on `main`
Session in `~/Desktop/element-rust`, Opus:

> You are the W0 lead. Read AGENTS.md, docs/roles/orchestrator.md, plan/00-overview.md
> and plan/W0-foundation.md, then do the W0 tasks in order (0.1 → 0.11) on main in
> this checkout. Use haiku-implementer for well-specified parts, split 0.1/0.2 yourself.
> Stop after each of 0.1, 0.8 and 0.11 and show me the result.

## 3. Workstreams, one session each, in parallel
After 0.10 the worktrees exist. Start W1, W2, W3, W4, W5, W7 at once, and W9 on `main`
in the root checkout (it has no worktree). W6 when W5 has merged 5.1–5.3c; W10 when
W7.3 is merged (each W10 task lists its `Needs:`); W8 after M2. Same prompt, change
the number:

> Orchestrate workstream W<n>. Work only in ../lattice-w<n> (branch ws/w<n>-…). Read
> AGENTS.md, docs/roles/orchestrator.md, plan/00-overview.md and plan/W<n>-*.md, then
> do the next wave of unchecked M1 tasks whose dependencies are met. At the end of the
> wave, send your report to the lead session "Rust Element client rewrite" with
> SendMessage (docs/roles/orchestrator.md step 6) and wait for its answer.

Next wave = a **new** session with the same prompt (the checkboxes carry the state).

## 4. What you do along the way
- Workstreams report to the lead session, which answers them, merges and commits on
  `main` as W9 (never pushes). It brings you only product decisions, settings and pushes.
- At each milestone, tell W9 to run the merge train (9.2).
- When an agent goes wrong the same way twice, tell W9 to fix the docs (9.9).
