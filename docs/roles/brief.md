# Shared brief rules

Every implementer and tester brief points here instead of repeating these rules. The brief
itself gives the task, the files to write, and the report length.

1. Read `AGENTS.md` and the rule file of your area (`docs/rules/{core,ui,platform}.md`;
   `mods.md` for a Features mod).
   Read only the files the brief names.
2. Checks: inner loop is plain `tools/check -p <crate> [filter]` (fmt + the crate's unit tests
   only; `--types` = `cargo check --tests` only, fastest), with a timeout of 600 s or more.
   Batch your edits and check once per batch, not after each line. Rerun when it exits 75. Never
   run bare `cargo`. Hand-off: `tools/check -p <crate> --full` once at the end (fmt, clippy
   `-D warnings`, full test incl. doctests and integration tests); use `--ship` instead when the
   change can affect shipped features (slow calls code, the merge runs it anyway).
   Context, use your judgement: the 2 build slots are shared by every lane, so each full check
   you run makes the others wait. A filtered check usually tells you enough while working; a full
   check of each touched crate before you report is what the lead relies on.
   Leads take pool worktrees (`tools/pool take <branch> [base]`, `tools/pool release <path>`, see
   `docs/testing.md`) instead of `git worktree add`.
   A quota stop can end your session without warning and loses uncommitted work, so committing
   each finished item is usually wise.
3. Never guess a matrix-sdk API. Read `plan/sdk-notes/<area>.md`. If the function is missing
   there, open only that function in `~/.cargo/registry/src/*/matrix-sdk*-<ver>/`.
4. No `unwrap()` or `expect()` outside tests.
5. `ui` uses `core_api` only, never `matrix-sdk`.
6. No new dependencies and no `Cargo.toml` edits.
7. i18n: add keys only to `i18n/en/<file>.ftl` and `i18n/_manual/fr/<file>.ftl`. Run
   `python3 tools/import_element_i18n.py` locally to test, but commit only `en` and `_manual/fr`.
   The lead regenerates the rest. Exception: with a new `.ftl` file, commit the generated ones
   and `ui-kit/src/i18n/langs.rs` too, or its strings show as raw keys.
8. Commit on your own `ws/` branch: small commits, clear messages, no AI attribution.
   Never merge into `main`, never push.
9. When resuming a dead predecessor's work, read `git log main..` and `git diff` first.
10. Report in the line count the brief gives.
11. Live checks (`tools/drive`): use fresh users per task (`--user <name> --fresh`). Never
    reset the alice/bob keys. Stop only your own sessions at the end (`tools/drive stop <name>`); never `stop --all`, other lanes share the machine.

Searching: grep/find only inside your worktree, `reference/` and `~/.cargo/registry/src/*/<crate>*`.
A recursive search of `$HOME` crawls network drives (~/SeaDrive) and can run for hours.
