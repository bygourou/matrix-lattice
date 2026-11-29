# Shared brief rules

Every implementer and tester brief points here instead of repeating these rules. The brief
itself gives the task, the files to write, and the report length.

1. Read `AGENTS.md` and the rule file of your area (`docs/rules/{core,ui,platform}.md`).
   Read only the files the brief names.
2. Checks: `tools/check -p <crate> [filter] [--ship]`, with a timeout of 600 s or more.
   Rerun when it exits 75. Never run bare `cargo`. Build slots are shared by every lane: while
   working, run only the filtered check of the tests you touch; run each touched crate's full
   check once, at the end. Use `--ship` only when you touched calls or search code (the lead's
   merge runs `--ship` anyway).
   Commit after each finished item: a quota stop can end your session at any time.
3. Never guess a matrix-sdk API. Read `plan/sdk-notes/<area>.md`. If the function is missing
   there, open only that function in `~/.cargo/registry/src/*/matrix-sdk*-<ver>/`.
4. No `unwrap()` or `expect()` outside tests.
5. `ui` uses `core::api` only, never `matrix-sdk`.
6. No new dependencies and no `Cargo.toml` edits.
7. i18n: add keys only to `i18n/en/<file>.ftl` and `i18n/_manual/fr/<file>.ftl`. Run
   `python3 tools/import_element_i18n.py` locally to test, but commit only `en` and `_manual/fr`.
   The lead regenerates the rest.
8. Commit on your own `ws/` branch: small commits, clear messages, no AI attribution.
   Never merge into `main`, never push.
9. When resuming a dead predecessor's work, read `git log main..` and `git diff` first.
10. Report in the line count the brief gives.
11. Live checks (`tools/drive`): use fresh users per task (`--user <name> --fresh`). Never
    reset the alice/bob keys. Stop only your own sessions at the end (`tools/drive stop <name>`); never `stop --all`, other lanes share the machine.
