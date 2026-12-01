Goal: make `tools/check` and merge checks faster WITHOUT changing behaviour. Measure first, then change what the numbers justify.
Worktree: /home/guerin/Desktop/lattice-w8 (branch ws/build-speed, checked out; never touch /home/guerin/Desktop/element-rust, never merge, never push).
Read AGENTS.md, docs/roles/brief.md, docs/testing.md, docs/decisions.md D13, tools/cargo, tools/check, tools/merge-lane, .cargo/config.toml, the Cargo.toml [profile.*] sections.
You may edit tools/cargo, tools/check, tools/merge-lane, .cargo/config.toml, root Cargo.toml profile sections, docs/testing.md; no other Cargo.toml edits unless a measured win needs it (report them).

Context: after touching one file, `tools/check -p core` takes clippy ~50-75 s + test ~130-230 s; ui clippy ~20-60 s + test ~55-170 s;
merge-lane runs core --ship, ui --ship, gallery (~5-8 min total). Machine: 16 cores, 14 GB RAM, load from up to 6 lanes sharing 2 build slots
(tools/cargo: CPUQuota 800%, jobs 8, nice 19, mold, sccache 97% hit rate for third-party crates; workspace crates are recompiled in full
every time because CARGO_INCREMENTAL=0). Disk: ~58 GB free, each worktree target 3-17 GB.

Hypotheses to test (measure each: warm, one-file edit, 3 runs, report medians; the machine is shared, so record `uptime` load and compare A/B back-to-back):
1. Incremental compilation for workspace crates only. DANGER found today: sccache REFUSES to run when CARGO_INCREMENTAL=1 reaches it
   ("incremental compilation is prohibited"), and a shared sccache SERVER started from a shell with that variable poisons every lane.
   Never export it in a shell, never stop or restart the shared sccache server (other lanes are building right now). Test safely: for that one
   command only, set RUSTC_WRAPPER= (empty, sccache bypassed) and CARGO_INCREMENTAL=1, in this worktree's own target dir; the first run
   rebuilds the deps without sccache (slow once). Check cargo's behaviour before assuming a per-package incremental switch exists. Measure the
   disk growth per worktree and what tools/prune-targets would need. If adopted, it must be opt-out by env var and must not reach sccache.
2. clippy and test compile the crate twice. Would a fast mode of `tools/check` for the inner loop (skip clippy when a filter is given, keep clippy
   in the final full run and in merge-lane) pay off? Measure the saving.
3. Dev-profile costs for our own crates: opt-level, debug = "line-tables-only" vs none, codegen-units, split-debuginfo; measure test-binary link
   time (is linking a big share? use the cargo timings report through tools/cargo).
4. RUST_TEST_THREADS=4 and the CPUQuota/jobs limits: with 16 cores and typical load ~5, are builds throttled by the 800% quota / nice 19 / jobs 8
   more than by contention? A/B with LATTICE_BUILD_JOBS=12 LATTICE_BUILD_CPU=1200% (single build only; respect the memory caps).
5. merge-lane: is every --ship/feature-set rebuild needed after each merge? It already runs once per group. Could it skip crates whose files did
   not change (compare the diff of the merged range)? Propose, implement if safe.
6. Anything else the timings show: a huge crate on the critical path, build scripts, proc macros, how many test binaries core and ui link
   (integration tests link separately; would `--lib` only for inner loops help?).

Rules: the QA wave and other lanes are building through the 2 slots: run your builds only through tools/cargo or tools/check (they queue), one at
a time, never bare cargo. Leave no experiment in shared state. Changes that alter behaviour must be switchable by an env var.
Update docs/testing.md for any new flag. Commit on ws/build-speed in small commits.
Final report (<= 25 lines): a table hypothesis | before | after | adopted?, the disk cost, the risks, and the exact commands to roll back.
