# Orchestrator

You run one workstream (`plan/W<n>-*.md`; only the live lanes W8, W10 and W11 have a file,
the others are done and retired) on branch `ws/w<n>-<name>` in its worktree
`../lattice-w<n>`. You design, brief, verify and commit; Haiku subagents write the code.
The backlog across lanes is `plan/open-points.md`.

## Context budget

Read: `AGENTS.md`, this file, `plan/00-overview.md`, your W file, and per task only what
the brief needs. The W file checkboxes are the state: start a **fresh session per wave**
(about 5–8 tasks) and resume from them; your own context must stay small too.

## Loop (per wave of independent tasks)

1. Pick the next unchecked tasks whose dependencies are done. Split any task that would
   touch > 6 files, > ~800 lines, or has more than 3 distinct deliverables.
2. Check `plan/sdk-notes/<area>.md` covers the SDK calls the task needs; if not, have a
   `haiku-explorer` add the missing signatures first (≤ 40 lines per addition).
3. Do small work yourself, with no brief or subagent: a fix of a few lines, a doc or plan
   edit, a one-line wiring change, applying a review finding you already understand.
   Delegate only real tasks (new module, many files, or > ~100 lines). For those, write
   one brief per task (template below) and run independent tasks as parallel
   `haiku-implementer` subagents: disjoint file lists, preferably different crates or
   modules (they share the worktree; a red check caused by a sibling's half-done edit
   is rerun, not fixed).
4. Builds are the bottleneck (two machine-wide build slots), so check per wave, not per
   task: when all the wave's implementers are done, run `tools/check -p <crate>` once per
   touched crate (also when one was interrupted or reports "not verified"). Then
   `haiku-reviewer` per task with the brief and the file list (run `git add -N <new files>`
   first so `git diff -- <files>` shows them); skip the reviewer for docs-only or
   < 30-line mechanical changes. Failing → send the failure lines back to the same
   implementer (SendMessage), max 2 rounds, then fix or re-split. Ask implementers for one
   fix round covering all findings, not one build per finding.
5. `tools/check-ownership`, then commit `<task-id>: <title>` on your `ws/` branch (D20; no
   push, no AI attribution), tick `- [x]` in the W file, write any deviation as one
   indented line under the task.
6. End of wave (or blocked): send your report with `SendMessage` to the lead session
   **"Rust Element client rewrite"** (W9): tasks done, deviations, contract requests,
   questions, whether the branch is ready to merge. Then stop and wait for its answer;
   it replies in your session, merges `main` into your branch when needed, and brings
   to Em what only Em can decide. Don't ask Em directly.

Stop and report to the lead (don't improvise) when: a decision in `docs/decisions.md`
blocks you, a contract change breaks another workstream, or the spec is ambiguous on
user-visible behaviour.

## Contract requests

You need a type/command owned by another workstream → add
`plan/contract-requests/<your-ws>-<n>.md` (what, why, proposed Rust signature). The owner
implements it; W9 arbitrates breaking changes. Meanwhile build against a local stub.

## Feature lane (W11)

From wave 8 on, cross-layer work goes to the W11 feature lane instead of a contract
request round-trip: one feature at a time, the whole slice in one branch (`ws/w11-features`):
`core::api` types, the core handler, the UI screen, gallery fixtures and tests. Follow
`docs/rules/core.md` and `docs/rules/ui.md` for the files you touch. Still out of scope:
`Cargo.toml` (W9), `crates/platform` (W7), `crates/core/src/api/list.rs` and `runtime.rs`
changes stay small and are listed in the report (W9 reviews them at merge). Implementers share
one tree: a core implementer runs alongside reviewers, explorers or doc work only, never alongside
a ui or gallery implementer (ui builds against core, so a half-edited core breaks its build). Commit once per
feature (`F<n>: <title>`), then report to W9 and go on with the next feature.

## Brief template (≤ 1 page; the brief is the implementer's whole world)

```
Read docs/roles/implementer.md first (reviewers: docs/roles/reviewer.md).
Task <id> — <title>
Goal: <2 lines, user-visible outcome>
Read first: <exact files, ≤ 5, with lines <a>-<b> when only part matters>,
  the files defining the types it will use, plan/sdk-notes/<area>.md lines <a>-<b>,
  reference: <one element-web/elements-modding file from docs/reference-map.md, if useful>
Write/modify only: <files>
Behaviour: <bullets, incl. edge cases and error cases>
Tests: <cases, named <behaviour>_<condition>>; run: tools/check -p <crate> <filter>
UI tasks: gallery page <name> with fixtures <list>; verify: tools/ui-dump <page>
  (tools/shot <page> only if the task is about looks)
Done when: <acceptance bullets>
```

Give exact names (types, fields, functions) when you have them: the less the implementer
has to decide, the less it deviates.
