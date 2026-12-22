# Orchestrator

You run one workstream (W8 calls has `plan/W8-calls.md`; the rest
is tracked in `plan/open-points.md`) on branch `ws/w<n>-<name>` in its worktree
`../lattice-w<n>`. You design, brief, verify and commit; Haiku subagents write the code.
The backlog across lanes is `plan/open-points.md`.

## Context budget

Read: `AGENTS.md`, this file, `plan/00-overview.md`, `plan/open-points.md`, and per feature
only what the brief needs. `plan/features.md` is the short list of what is done. Keep your
own context small: finish a feature, report, and start the next one in a fresh session when
the context grows. Hard limit: past ~120k tokens of context, finish the current step, write
the state into your plan file and hand over to a fresh session (session logs: 94% of
orchestrator cost was spent above 100k, mostly re-reading the same long context).
Don't read big source files yourself: ask a haiku-explorer for an outline with line numbers.

## Loop (one feature at a time, no waves)

A feature is one user-visible slice, small enough for one commit (touches <= ~10 files,
~1500 lines). Split anything bigger into features that each ship and work alone.

1. Take the next feature from `plan/open-points.md` (or the one the lead gives you).
2. Check `plan/sdk-notes/<area>.md` covers the SDK calls it needs; if not, have a
   `haiku-explorer` add the missing signatures first (<= 40 lines per addition).
3. Do small work yourself, with no brief or subagent: a fix of a few lines, a doc edit, a
   one-line wiring change, applying a review finding you already understand. Delegate real
   work (new module, many files, > ~100 lines) with one brief per piece (template below).
   One feature = one implementer subagent per layer, sequential: core first (new `api`
   types, handler, tests), then ui and gallery. Several features may run in parallel only
   in different worktrees. Implementers share the tree of their lane: never two writers on
   the same crate, and a core implementer never runs alongside a ui or gallery one.
4. Builds are the bottleneck (build slots and timeouts: `docs/testing.md`): implementers run only filtered
   tests (`tools/check -p <crate> <filter>`); you run the full check of each touched crate
   once per feature. Run a `haiku-reviewer` (brief and file list, `git add -N <new files>` first) only for risky
   changes: data loss, crypto/E2EE, concurrency, persistence, security. Small UI fixes merge after green checks. Failing:
   send the failure lines back to the same implementer, max 2 rounds, then fix or re-split.
5. Merge `main` into your branch, then commit
   `<what the feature is>` on your `ws/` branch (D20, AGENTS rule 9). Add one line to
   `plan/features.md` (format: `plan/FORMAT.md`); put any gap or deviation in `plan/open-points.md`.
6. Report the feature to the lead (W9) with `SendMessage` to the session **"Rust Element
   client rewrite"**: head commit, check counts, gaps, what Em should try by hand. Then take
   the next feature; wait only when blocked. The lead merges, and brings to Em what only
   Em can decide. Don't ask Em directly.

Stop and report to the lead (don't improvise) when: a decision in `docs/decisions.md`
blocks you, a contract change breaks another workstream, or the spec is ambiguous on
user-visible behaviour.

## Contract requests

You need a type/command owned by another workstream → add
`plan/contract-requests/<your-ws>-<n>.md` (what, why, proposed Rust signature). The owner
implements it; W9 arbitrates breaking changes. Meanwhile build against a local stub.

## Feature lane (W11)

From wave 8 on, cross-layer work goes to the W11 feature lane instead of a contract
request round-trip: one feature at a time, the whole slice in one branch (`ws/w11-<name>`):
`core_api` types, the core handler, the UI screen, gallery fixtures and tests. Follow
`docs/rules/core.md` and `docs/rules/ui.md` for the files you touch. Still out of scope:
`Cargo.toml` (W9), `crates/platform` (W7), `crates/core-api/src/list.rs` and `crates/core/src/runtime.rs`
changes stay small and are listed in the report (W9 reviews them at merge). Implementers share
one tree: a core implementer runs alongside reviewers, explorers or doc work only, never alongside
a ui or gallery implementer (ui builds against core-api, so a half-edited core-api breaks its build). Commit once per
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

## Load (2026-11-29): what costs, to weigh when scheduling
- The 5-hour quota stops every agent at once; many parallel Sonnet lanes reach it sooner. Around 5
  lanes kept progress steady on this machine; more is fine when they are light (Haiku, little building).
- The 2 build slots: past ~5 building lanes, checks wait longer than they run.
- Sonnet costs ~20x Haiku: it pays off for root causes, design judgement and pilots.
- Disk: each worktree's target grows to 10-50 GB and builds refuse under 20 GB free; `tools/prune-targets`
  after merges keeps headroom.
