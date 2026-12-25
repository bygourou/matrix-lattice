# Lattice — agent guide

Lattice is a native Matrix client in Rust (iced) for Windows, macOS and Linux: feature
parity with Element Desktop, plus native versions of the elements-modding mods. No
Electron, no web view. Protocol, sync and E2EE come from `matrix-rust-sdk`; we write the glue, the UI and
the OS layer. Goal: fast and smooth (lists are diffs, nothing blocks the UI).

```
crates/brand     APP_NAME / APP_ID / APP_SCHEME (Lattice, D17)
crates/core-api  THE CONTRACT (D5): plain data, commands, events, list streams, OS ports. No matrix-sdk
crates/core      Matrix logic, no UI deps. Re-exports `core-api` as `core::api`
crates/ui-kit    theme, i18n, widgets, host, keymap, permalink, message_ref, display_prefs; core-api + brand only
crates/ui        iced screens + app; re-exports ui-kit at the old paths; core-api + ui-kit only, never matrix-sdk
crates/platform  OS integration (the only place with #[cfg(target_os)] and unsafe)
crates/app       binary wiring core <-> ui <-> platform
crates/gallery   renders every screen with fixtures, no network (UI tests, screenshots)
crates/hack      no code: pins shared dependency features so all checks reuse one build (W9)
plan/            W*.md task lists (checkboxes = state), sdk-notes/, contract-requests/
docs/            rules, roles, knowledge base, decisions
reference/       element-web checkout, read-only (tools/fetch-reference)
```

## Hard rules (every role)

1. Edit only the files your brief lists. Any edit method is fine. Need another file or a
   new API → stop and report it.
2. No new dependencies: every allowed dep is already declared in your crate's
   `Cargo.toml`. Nobody but W9 edits a `Cargo.toml`.
3. Never guess a matrix-sdk API. Read `plan/sdk-notes/<area>.md`; if a function is
   missing, open only that function in `~/.cargo/registry/src/*/matrix-sdk*-<ver>/`.
4. `ui` and `ui-kit` use `core_api` types only. Lists travel as `ListDiff` streams, never full lists.
5. No `unwrap()`/`expect()` outside tests. Errors: `thiserror` (libs), `anyhow` (app).
6. Verify with `tools/check -p <crate> [test-filter]`. Other heavy cargo commands go through
   `tools/cargo <args>`; a hook blocks direct `cargo build/test/clippy/check/run`. Slots, timeouts
   and exit codes: `docs/testing.md`. Never `cargo build --workspace` (only W9, for integration).
7. element-web and elements-modding are behaviour references: read the file the brief
   names, never port TS/JS line by line, never browse them.
8. Settled choices are in `docs/decisions.md`. Don't reopen them; if one blocks you,
   report it.
9. Implementers commit on their own `ws/<lane>-…` branch: small commits, clear messages, no AI
   attribution. Only the lead merges into `main`. Never push (D35).

## No MR notes in this project

Do not create `.mr-notes/` files or any other MR notes for this project. The personal
MR-notes process from the global instructions does not apply here.

## Read only what your task needs

| Need | File |
|---|---|
| Your role's loop | `docs/roles/{orchestrator,implementer,reviewer}.md` |
| Shared rules every implementer/tester brief points to | `docs/roles/brief.md` |
| Area rules (read the one you touch) | `docs/rules/{core,ui,platform}.md`; a Features mod: `docs/rules/mods.md` |
| How to test, build slots, timeouts | `docs/testing.md` |
| Plan file format (`plan/*.md`) | `plan/FORMAT.md` |
| Why X was chosen | `docs/decisions.md` |
| Matrix concepts (events, E2EE, receipts…) | `docs/kb/matrix.md` |
| Element UI vocabulary (space bar, tiles…) | `docs/kb/element-ux.md` |
| Where a feature lives in element-web | `docs/reference-map.md` |
| matrix-sdk API for an area | `plan/sdk-notes/<area>.md` |
| A worked example to copy | the reference slice listed in `docs/rules/core.md` |
| Plan and workstreams (orchestrators) | `plan/00-overview.md`, your `plan/W*.md` |
