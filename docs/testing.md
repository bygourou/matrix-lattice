# Testing — cheapest first

Go down this ladder only as far as the task needs. Every tool prints one line when green
and a short excerpt when red; the full output is in a log file you grep, never cat.

| Step | Command | Cost | Use for |
|---|---|---|---|
| 1 | `tools/check -p <crate> [filter]` | ~1 line | inner loop: fmt (formats the crate and names the files it changed) + ONE compile+run of the crate's unit tests only (no clippy, no doctests, no integration tests/examples; fails if the filter matches no test; the filter is a substring of the full test path, e.g. `rooms::` or `ping_is_answered`). `--types`: `cargo check --tests` only (fastest). `--full`: fmt, clippy `--all-targets -D warnings`, full `cargo test` incl. doctests (hand-off). Log: `target/check/<crate>.log` |
| 2 | `tools/ui-dump <page> [--fixture <name>]` | ~20–80 lines | UI: text tree of the rendered gallery page (widgets, labels, values, focus) |
| 3 | `tools/ui-dump <page> --script <file>` | same | UI interaction: scripted clicks/keys via `iced_test`, dump after each step |
| 4 | `tools/shot <page> [--dark]` | ~1k tokens | only when the task is about looks; 800 px PNG, look once |
| 5 | `tools/e2e [test]` | minutes | orchestrators/W9 only: real Synapse + MAS in docker (`testing/`), tests in `testing/e2e/`. Log: `target/e2e.log` |
| 6 | `tools/perf [ui\|core]` | ~2 min | W9: performance budgets as `PERF` lines (over budget = warning, not failure) |
| 7 | `tools/drive start <name> --user alice`, then `tools/drive <name> <cmd>` | ~20 lines per reply | W15 live QA: the real app, headless, driven from bash (`tools/drive` lists every command). Campaign: `plan/live-qa/` |
| 8 | `tools/merge-lane <branch>...` | ~6 lines | lead only: merge lanes into main, resolve translation/plan conflicts, regenerate i18n, run the checks once |
| 9 | `tools/prune-targets [--all] [--dry-run]`, `tools/prune-targets --stale [--days N]` | ~5 lines | free disk: build output of idle merged worktrees; `--stale`: what no build used for N days (2) in every worktree, safe while lanes build (`tools/cargo` refuses to build under 20 GB free) |
| 10 | `tools/pi-session start <model> <brief>` | 1 line | lead only: a top-level Pi Web session that can run its own subagents (`status`, `result`, `send`) |

Inner loop: batch your edits, then one plain `tools/check -p <crate> [filter]` (or `--types` for
type errors only) per batch. Hand-off: `tools/check -p <crate> --full` once at the end (fmt,
clippy `--all-targets -D warnings`, full `cargo test`); use `--ship` instead when the change
touches shipped features.

`tools/check -p core --ship` and `tools/check -p ui --ship` also check the features that ship by default
(core: calls, search-index; ui: video), which the plain run skips. Run both before merging changes under them.

Never run the app by hand. Bare cargo and `cargo build --workspace` are blocked by a hook
(AGENTS rule 6); W9 and CI do the full runs. Heavy commands share the machine-wide build slots
(`tools/cargo`, 2 by default; waiters queue in arrival order, and `tools/check` holds one slot for
all its steps): use a 600000 ms Bash timeout, and on `BUSY` (exit 75) just run the command again.
Heavy commands (`--release` builds, `tools/check --ship`/`--full`, `tools/drive build`,
`LATTICE_HEAVY=1`) also hold `heavy.lock`, so at most one heavy build runs at a time and a light
check finds a free slot after at most one light job.

Plain `tools/check` runs compile the workspace crates incrementally (dependencies stay sccache hits through
`tools/sccache-wrap`): after a one-file edit, core clippy ~15–20 s instead of ~55 s and its test build ~35–40 s
instead of ~120 s. It costs ~4 GB of `target/debug/incremental` per crate checked; `--ship`, `--features` and
`--target` runs stay non-incremental, and dirs unused for 3 days are deleted. `LATTICE_INCREMENTAL=0` turns it off
(a suspected incremental bug: also `rm -rf target/debug/incremental`). Never export `CARGO_INCREMENTAL=1` in a shell:
a bare `sccache` refuses to build with it. `[profile.test] debug = 0` (no line tables in test binaries,
faster link); `[profile.dev]` is unchanged.

## Worktree pool (leads)

`git worktree add` starts cold and leaves a `target/` behind. Leads take a warm worktree from the
pool (`../lattice-pool-1..N`, N = `LATTICE_POOL_SIZE`, default 4) instead:

- `tools/pool take <branch> [base]` — idle worktree (created if missing), marked busy, clean
  checkout `-B <branch> <base>` (base default `ws/qa2-int`); prints the path. Refuses a dirty tree.
- `tools/pool release <path>` — refuses if the branch has uncommitted changes, marks it idle,
  runs `tools/prune-targets --stale` on it (target stays warm).
- `tools/pool seed <path> [<from>]` — warms an empty `target/` from the warmest worktree (see
  "Running a swarm"); `take` does it by itself when the target is empty (`LATTICE_POOL_SEED=0`: no).
- `tools/pool list` — path, branch, busy/idle, target size.
- `tools/pool adopt <worktree-path>` — moves an existing warm worktree into a free slot
  (`git worktree move`), e.g. once its branch is merged.

The busy marker is `.pool-busy`, listed in the repo's `.git/info/exclude`.

## Running a swarm (many lanes on this machine)

Measured 2026-12-24 with 3–4 lanes (16 threads, 14 GB RAM, desktop up, ~50 GB free):

- **RAM, not CPU, is the limit.** The desktop leaves ~4.5 GB available; two builds took it down to
  ~1.4 GB with 10 GB already in swap (one `core` rustc ~1.5 GB, the build slice peaked at 6.2 GB).
  So keep `LATTICE_BUILD_SLOTS=2`: a third slot only swaps. A second build now waits until
  `LATTICE_SLOT_MIN_AVAIL_MB` (3000) is available; a lone build always starts.
- **Lane count:** the slots, not the lanes, set the build throughput, so more lanes mostly queue
  (a lane's `core --types` waited ~4 min for ~4 min of work with 4 lanes). Up to ~6 lanes are fine
  when most of their time goes to reading and editing; past that, each lane's check waits longer
  than it builds. Disk: count ~5 GB per lane doing `--types`/unit checks, 15–35 GB once it ran
  `--ship`, `--full` or the app; `tools/pool take` refuses under `LATTICE_POOL_MIN_FREE_GB` (40)
  free after a `prune-targets --stale` pass.
- **Start warm:** `tools/pool take` seeds an empty `target/` from the warmest worktree: dependency
  `.rlib`/`.rmeta` are hardlinked (no disk, no rebuild), fingerprints and build-script output are
  copied (~2 GB, 1.5–2 min). rustc replaces those files by rename, so a lane rebuilding a dependency
  never changes the source's copy; cargo rewrites fingerprints, `*.d` and linker outputs in place,
  so those are never hardlinked (don't `cp -al` a whole target by hand). Workspace crates rebuild in
  the lane. First `tools/check -p core-api --types`: 281–411 s cold, 9 s seeded; `core --types`:
  ~220 s either way (it is core itself, not its dependencies).
- **Check only the crates you touch.** ui crates don't depend on core: a ui lane never needs
  `-p core`. Inner loop `--types` or a filtered unit check; `--ship` once per touched crate at the end.
- **Prune:** `tools/prune-targets --stale` any time (safe while lanes build), `tools/prune-targets`
  for finished, merged lanes, `tools/pool release` when a lane ends. A shared `CARGO_TARGET_DIR`
  or `build.build-dir` is not an option: workspace crate artifact names don't depend on the
  worktree path, so lanes on different branches would overwrite each other's `core`/`ui` builds.

## Windows/macOS cross-check (local first pass)

The GitHub repo is private: Windows CI minutes count x2 and macOS x10 against a small free
quota. `tools/cross-check windows` is the local equivalent of the `clippy-windows-macos`
Windows step (`clippy --workspace --all-targets --locked -- -D warnings` for
`x86_64-pc-windows-msvc`) to catch Windows-only mistakes before spending CI time.

- It goes through `tools/cargo` and builds in `target/xwin` (separate from `target/debug`,
  non-incremental), log: `target/check/cross-windows.log`. Needs user-level tools: `cargo-xwin`
  (`tools/cargo install --locked cargo-xwin`; its MSVC CRT/SDK is cached under
  `~/.cache/cargo-xwin/xwin`, under Microsoft's licence), LLVM >= 21 (`clang-cl`, `lld-link`,
  `llvm-lib`, found on PATH or `/usr/lib/llvm-*/bin`, `LIBCLANG_PATH` set from it), `ninja`
  (cmake C deps such as opusic-sys). No Windows OpenSSL is needed: SQLCipher is built with
  libtomcrypt by `crates/core/build.rs` (D41).
- GStreamer's MSVC devel package is installed once into `target/xwin/wineprefix` from
  `packaging/gstreamer.json` (installer cached under `~/.cache/lattice-cross`; it is a 32-bit
  Inno Setup exe, so the flatpak Bottles Wine runner is used when system Wine is 64-bit only).
- `tools/cross-check windows --exe` builds the `app` binary in the dev profile (default
  features; release thin LTO is too slow locally, so it is not used) and runs it for ~20 s
  under Wine (`WINEPREFIX=target/xwin/wineprefix`, `WINEDEBUG=-all`) on a private X display
  (`Xvfb` if installed, else nested `Xephyr`). It checks the app writes its log, captures a
  screenshot with ffmpeg x11grab when available, and saves the app log, Wine output and
  screenshot to `/home/guerin/qa-evidence/2026-12-22/wine/` (override with
  `CROSS_CHECK_EVIDENCE`). The build sets `-C target-feature=+crt-static` because livekit's
  prebuilt Windows libwebrtc is static CRT (`/MT`) and cc-rs only passes `/MT` to the cxx
  bridge when the Rust target has `crt-static`; CI's Windows release job does not set it.
  `--exe` therefore does not reuse the clippy artifacts (and vice versa): the first run of
  each rebuilds the target. Under Wine the default wgpu backend selection picks DX12, whose
  FXC shader compile is unimplemented in Wine (the app panics in
  `Device::create_render_pipeline`), so the script sets `WGPU_BACKEND=vulkan`: wgpu then runs
  on Vulkan through `winevulkan` (llvmpipe software Vulkan here). `ICED_BACKEND=tiny-skia` in
  the environment forces the tiny-skia software renderer instead; the log's
  `Selected: AdapterInfo` line names the backend and adapter that ran.
- `tools/cross-check macos` only prints that macOS is checked by CI (`clippy-windows-macos`,
  `workflow_dispatch`): cross clippy to `aarch64-apple-darwin` cannot link locally and the C
  build scripts need the Apple SDK, which may not be downloaded outside a Mac.
- Not covered locally: the actual Windows link is only attempted by `--exe` (not by the clippy
  command), tests are not run under Windows, and installers/packaging/signing, real MSVC
  `cl.exe` quirks, macOS everything and runtime OS behaviour beyond a ~20 s startup stay CI-only.
  `target/xwin` holds the cross artifacts plus a ~2.5 GB Wine prefix (GStreamer);
  delete it freely to reclaim disk (the next run reinstalls GStreamer).

## What to test where

- **core**: behaviour against `MatrixMockServer` (mock only the endpoints used); one
  test per behaviour, plus the failure case (HTTP error, missing data, timeout).
- **core-api**: contract types and OS port traits (plain data, no SDK); `tools/check -p core-api`
  (no `--ship`: the crate has no features).
- **ui**: `update` logic as plain unit tests (Message in → state/command out); the view
  through `tools/ui-dump` against fixtures (empty, loading, error, long content).
- **platform**: the trait through its `Memory`/`Noop` impl; the real impl on CI.
- **W10 mods**: port the elements-modding `test.js` cases when they exist
  (autocorrect, message-subscriptions).

## Tool notes

- `ui-dump` scripts can `type`, `click "<label>"`, `key` and `scroll`. Buttons and their
  disabled state are not in the dump (iced doesn't report them): click a button by its
  label text, and check its effect in the next dump.

`tools/check -p app` builds app without its `calls`/`video`/`search-index` defaults (fast); `--ship` builds the
release feature set. Run the full set once per group of merges (`tools/merge-lane` does), not after each commit.

## Element Web with classic 1:1 calls

`testing/element-web/config.json` (port 18081, the default for every lane) sets `element_call.use_exclusively`,
so Element Web only places Element Call calls. To test the legacy `m.call.*` 1:1 VoIP, a second Element Web
runs next to it on `http://localhost:18082` with `config.classic.json` (no `use_exclusively`; a direct message
of two calls through `m.call.invite`, a room of three or more still uses Element Call). It is a compose
profile, so the default stack is untouched:

```bash
cd testing && docker compose --profile classic up -d element-web-classic   # start
docker compose --profile classic stop element-web-classic                  # stop (rm -f to remove)
```

## Legacy homeserver (classic `/sync`)

An old Synapse 1.88 (SQLite, password login + shared-secret registration, **no MAS and no
simplified sliding sync**) next to the main stack, for the classic `/sync` fallback
(`plan/legacy-sync.md` lane C3). It is also a compose profile, so the default stack is
unchanged:

```bash
cd testing && ./setup-legacy.sh   # up on http://localhost:8018 (server name legacy.localhost),
                                  # fails if org.matrix.simplified_msc3575 is advertised,
                                  # registers legacy-alice/alice-password, legacy-bob/bob-password
./seed-legacy.sh                  # public room (60 messages), encrypted DM, space + child,
                                  # encrypted room, pending invite for bob, 55 paging rooms;
                                  # safe to run twice
docker compose --profile legacy stop synapse-legacy   # stop only the legacy service
```

Always name the service when stopping: `docker compose --profile legacy stop`
(with no service) stops the whole `lattice-testing` project, main stack on
`http://localhost:8008` included. To remove the legacy container instead of
stopping it, the same rule applies: `docker compose --profile legacy rm -f synapse-legacy`.

Drive the app against it with the password sign-in (no OIDC/browser):

```bash
tools/drive start <name> --user legacy-alice --fresh --hs http://localhost:8018 --password-login
```

Detection is automatic at every start, so no override is needed there. To force a mode
anyway — e.g. classic `/sync` against the main (sliding-sync) stack, or sliding against a
server that advertises it — set `LATTICE_SYNC_MODE=classic` or `LATTICE_SYNC_MODE=sliding`
in the app's environment before `tools/drive start` (core reads it at every start and it
wins over `/versions`).

Host port 8018 is also `tools/faultproxy`'s default: don't run both at once.

## Lessons from live QA waves

- Each git worktree has its own `target/`, so the first build in a fresh worktree is a cold compile (5 to 17 min for
  the full binary). Build once in the integration worktree early, before the fixers finish, so it is warm; later
  builds there took about 1.5 min. Reuse that worktree instead of making new ones.
- Slow-media tests wait ~100 s per run by design: budget for it when a wave runs them.
- Fixers iterate with `tools/check -p <crate> <filter>`; the full crate check runs once before the merge.
- `tools/drive stop --fresh` wipes shots and logs. Copy the evidence a report cites to a durable place (not `/tmp`)
  before stopping.

