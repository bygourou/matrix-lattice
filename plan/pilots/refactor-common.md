# Refactor wave — rules shared by the three lanes (release 1.0)

Goal: agents read less. Pure moves, NO behaviour change, no renamed items, no logic edits.

Read first: `AGENTS.md`, `docs/roles/brief.md`, then `tools/split-module.py` (its docstring only, lines 1-30).
Existing example of the result: `crates/core/src/timeline/registry.rs` + `crates/core/src/timeline/registry/tests.rs`.

Two operations:
1. **Tests out**: move the inline `#[cfg(test)] mod tests { ... }` of a file into a `tests.rs` submodule.
   For `x/mod.rs` the new file is `x/tests.rs`; for `x.rs` it is `x/tests.rs` (create the dir).
   Get the range with `tools/split-module.py --outline <file>`, move the BODY (lines inside the braces)
   with `--dedent 4`, then replace the emptied `mod tests { }` by `#[cfg(test)]\nmod tests;` by hand.
   Keep the `use super::*;` etc. that were inside the module (they are part of the body).
2. **Split by responsibility** (only the files the brief marks "split"): move cohesive groups of items
   (e.g. one feature's types, one group of `impl State` methods) into sibling submodules with clear names.
   Use `--wrap "impl State {"` for method groups (Rust allows several `impl` blocks), `--vis "pub(super)"`
   or `pub(crate)` only where the compiler asks. Public paths must not change: if a public item moves
   into a submodule, re-export it from the parent (`pub use self::sub::Item;` / `pub use sub::*;`), so
   every other file compiles unchanged. Aim: no file of the list keeps more than ~900 lines of
   non-test code; don't make files under ~150 lines; don't split a function.
   Never edit a file outside your list except to fix an import broken by a move (report those).

Per file: move, `tools/check -p <crate> <module path filter>` until green, commit
`refactor(<crate>): <file>: tests out` or `...: split into a, b, c`. One commit per file.
Before reporting: one full `tools/check -p <crate>` of each crate you touched (and `--ship` for core).
If a file fights you (macros, `include!`, cfg tricks) for more than 2 attempts: `git checkout` it, skip it,
and list it in the report.

Report (<= 25 lines): head commit, per file `before -> after` line counts (largest resulting file), files skipped and
why, check result lines (with seconds), any file outside the list you touched.
