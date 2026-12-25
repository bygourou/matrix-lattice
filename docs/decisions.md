# Decisions

Settled. Don't reopen them in a task; if one blocks you, report it to your orchestrator.
Format: `D<n>` choice — reason. Only W9 edits this file; orchestrators propose a
decision to W9 (or ask Em).

- **D1** UI = `iced`, unless the W5.0 spike fails a must-have — native, GPU, Elm-style,
  testable headless.
- **D2** Matrix = `matrix-sdk` + `matrix-sdk-ui` (Element X engine), pinned in the workspace.
  W9 owns bumps, one at a time — E2EE and sync must not be rewritten by us.
- **D3** Simplified sliding sync preferred, with a classic `/sync` fallback behind the
  `SyncBackend` seam: the mode is chosen at every start from `/versions`
  (`org.matrix.simplified_msc3575`) and saved as `lattice.sync_mode` (a switch to classic
  starts without a token; unreadable `/versions` falls back to the cached copy, then the
  saved mode, then sliding; `LATTICE_SYNC_MODE=sliding|classic` overrides). Both backends
  feed the one shared `RoomFeed` room list. The mode is never shown in the UI: unsupported
  features are hidden instead (capability flags, lane C4, in progress) (Em, 2026-12-14;
  replaces "sliding sync only, no legacy `/sync`").
- **D4** No web view: widgets, integration managers, Jitsi, stickers sending, PostHog are
  out of scope (documented non-parity).
- **D5** Contract: `core::api` view-models are plain data (`Clone, Debug, serde`), IDs are
  newtype strings, no `matrix_sdk` type crosses into `ui`. The `core-api` crate enforces
  this at the Cargo level: `ui`, `gallery` and `platform` depend on it, never on `core`
  (`tools/check-layering`).
- **D6** Each list (room list, timeline, members…) is its own bounded stream of `ListDiff`;
  on overflow the core sends `Reset`. Small events use the global broadcast.
- **D7** `config.json` keys compatible with Element's; settings synced through account data
  `im.vector.web.settings` (read-merge-write, keep unknown keys).
- **D8** Mods (W10) are native features with toggles, off by default, data in a local
  encrypted `extras.sqlite` per account, never synced. No plugin system, no CSS, no JS.
  Amended 2026-12-21 (Em): PinnedRooms, RoomListSections, StatusControl, GifPicker and PreloadOnHover default on.
- **D9** Busy presence = `unavailable` + `status_msg` "Busy"; MSC3026 only when the server
  advertises it.
- **D10** Hidden/pinned rooms are keyed by room ID (the mod used names: a bug).
- **D11** Themes = ordered stack of Compound token overrides (+ background image, glass
  flags). CSS import keeps only `--cpd-*` variables. UI code never uses colour literals.
- **D12** Spellcheck = `spellbook` (pure Rust). Heavy deps (`livekit`, `matrix-sdk-search`,
  `gstreamer`) behind cargo features, off by default (exceptions: D28, D32).
- **D21** Encrypted search = matrix-sdk `experimental-search` (`matrix-sdk-search`), not
  seshat: seshat pins serde 1.0.118 and rusqlite 0.31, which can't share a graph with
  matrix-sdk (Em, 2026-11-04).
- **D22** Media cache: unencrypted media is cached as-is; encrypted media is cached as the
  downloaded ciphertext and decrypted on each read (AES-CTR is cheap), so no decrypted
  content is ever written to disk outside the encrypted stores (Em, 2026-11-04). The UI
  gets encrypted media as decrypted bytes in memory, never a path; it reaches the disk
  only when the user saves it (Em, 2026-11-05).
- **D23** Fonts: Inter (SIL OFL) and Twemoji COLR (graphics CC-BY 4.0, the emoji font
  Element ships) bundled in `ui/assets/fonts/` from their official releases, with their
  licence files and an attribution in Help & About. If iced can't render Twemoji's COLR
  glyphs, Noto Color Emoji (OFL) instead; system emoji font as the last fallback.
- **D24** Keyboard reach (iced 0.14 gap): only text inputs and our own widgets take focus;
  iced's checkbox/toggler/radio/pick_list and buttons have no focus or key handling. Accepted
  for M1; each widget documents the gap and W5.13 closes it (own focus handling or a newer
  iced). Not a reason to block a screen.
- **D27** Screen readers (iced 0.14 gap): iced has no accessibility tree (no accesskit), so
  nothing reaches a screen reader. Accepted like D24, no fork: widgets still take an
  accessible label (shown in `tools/ui-dump`, the tooltip meanwhile) so labels are ready
  when iced ships accesskit; W9 re-checks at each iced upgrade (W9, 2026-11-09).
- **D25** Licence: Lattice is AGPL-3.0-or-later (`LICENSE`), like Element, so Compound
  icons (AGPL) and Element's UX and strings can be reused. New assets and deps must be
  AGPL-compatible (MIT, Apache-2.0, BSD, OFL, CC-BY are fine) (Em, 2026-11-05).
- **D26** Feature unification: `crates/hack` (dev-dependency of every member, Linux only)
  pins the union of shared dependency features, so `-p core`, `-p ui`, `-p app` checks
  reuse one build instead of one per crate. W9 runs `tools/gen-hack` after every
  dependency or feature change in a `Cargo.toml`. Release builds don't include it.
- **D28** Voice messages (`audio`) and the in-app video/audio player (`video`) ship on,
  unlike the rest of D12: once 3.12 and 5.10b work, `app` enables both by default.
  `tools/install-deps` installs their system libraries (developers and CI, one script), and
  packaging bundles the runtimes (Flatpak runtime GStreamer, GStreamer in the Windows and
  macOS installers), so users install nothing. Calls stay off (W9, 2026-11-19).
  Superseded in part by D32: calls and search-index are on by default now.
- **D13** Builds: `sccache` shared across worktrees, `mold` linker on Linux (W0.1
  `.cargo/config.toml`). A shared `CARGO_TARGET_DIR` is forbidden: it serialises agents.
- **D14** References pinned: element-web commit `2bde9ff` (develop, 2026-11-04),
  `@vector-im/compound-design-tokens` 11.3.1. Bump only with a reason.
- **D15** i18n = Fluent; strings imported from element-web `en_EN.json` keys we use.
- **D16** Rust edition 2024, stable toolchain pinned in `rust-toolchain.toml`.
- **D17** App name **Lattice**, app ID `io.github.bygourou.lattice`, URL scheme `lattice`
  (OIDC redirect `io.github.bygourou.lattice:/callback`). The constants `APP_NAME`,
  `APP_ID`, `APP_SCHEME` live in the tiny `brand` crate (every crate may depend on it),
  never literals, so a rename is a one-file change. Never `io.element.*`, never "Element".
- **D18** W10 `extras.sqlite` = `rusqlite` with `bundled-sqlcipher`, keyed with a random
  passphrase stored in the keyring next to the matrix-sdk store passphrase.
- **D19** Ownership is per workstream (`plan/ownership.txt`), enforced by the edit hook
  and by `tools/check-ownership` before each commit (catches writes done through Bash).
  Shared skeleton files created by W0 belong to W9 afterwards. Superseded by D35 (ownership hook and lists removed).
- **D20** Orchestrators commit each task on their own `ws/` branch (approved by Em,
  2026-11-04). Never on `main` (except the W0 lead and W9 merges), never push, never
  open a PR/MR unless Em asks. Implementers and reviewers never commit. Superseded in part by D35: implementers commit on their own `ws/` branch.
- **D29** Auto-update (`updater` feature) is off in default builds: it pulls a second reqwest
  (0.12, blocking) via cargo-packager-updater, and no update channel exists yet. It ships dormant
  (no check without `update_manifest_url` + `update_pubkey`; never under Flatpak/Snap/distro
  packages). Release builds of the AppImage/Windows/macOS bundles enable `--features updater`
  (M7). Before the first public channel: signed manifest + proxy-aware download need
  `minisign-verify` as a direct dependency (W9, 2026-11-20) (D36(c) briefly turned it off for v1; reversed 2026-11-30).
- **D30** Attachments go through the SDK send queue (`SendAttachment::use_send_queue`, experimental in
  matrix-sdk-ui 0.19.1), since `4ce8043` (W3): it is the only timeline path with upload progress and a
  `SendHandle::abort` cancel, and it gives the local echo. Recheck on each SDK bump (W9, 2026-11-27).
- **D31** No Element-style upload confirm modal (6.5b): picked, dropped and pasted files become composer
  chips (thumbnail, remove, caption) sent with Send, and the sending tile shows progress with Cancel.
  That covers the dialog's purpose with one click less (W9, 2026-11-27).
- **D32** Release scope (Em, 2026-11-27): group calls (`calls`, with camera and screen share) and encrypted
  local search (`search-index`) ship on: `app` enables both by default, and `tools/install-deps` always installs
  the call toolchain (clang >= 21, libva, PipeWire). Multi-account is in scope before the first release. Chat
  export covers everything the user can see ("if we can see it, we can export it").
- **D33** Multi-account = one `Core` per account (W9, 2026-11-27): the app holds N `CoreHandle`s keyed by user
  id and tags their events; the `api` contract stays single-account. Storage is already per account
  (`session/store.rs`: index, store dir, keyring keys). Replaces the "`AccountId` in every command" sketch.
- **D34** Release scope, parity gaps (Em, 2026-11-28): before the first release, ship scheduled send, invite
  rules, threads activity centre, pin/move to space in the room list, the rich-text toolbar (lists, code blocks,
  pills), compact layout, custom emoji in chat effects, live location checked on a real server, legacy 1:1 VoIP
  (8.6). No welcome/onboarding tour. Upload confirm stays out (D31).
- **D35** Process (Em, 2026-11-28): ownership hook and lists removed (one lead schedules lanes); any edit method allowed; implementers commit on their own ws/ branch, only the lead merges into main; reviewer pass only for risky changes (data loss, crypto, concurrency, persistence); generated translations are not committed in lanes (tools/merge-lane regenerates them).
- **D36** Release v1 (Em, 2026-11-29). (a) Windows/macOS installers bundle only freely licensed GStreamer
  plugins (no gst-libav/ugly, nothing GPL or patent-encumbered); H.264/AAC play through the OS decoders
  (Media Foundation, VideoToolbox); Linux uses the Flatpak runtime. (b) Live location shows Element's
  warning before sharing starts. (c) Superseded (Em, 2026-11-30): v1 ships with auto-update for the AppImage (Windows and macOS
  bundles from 1.0.1, D38; D29 back in force), signed with minisign; key in GitHub secrets, backup with Em. APP_URL is the GitHub repo.
  Before release also: font family override, a muted room does not ring, a performance round.
- **D37** GitHub (Em, 2026-11-29): the repo is `github.com/bygourou/matrix-lattice` (private for now);
  history rewritten to `Emy <86294972+bygourou@users.noreply.github.com>` before the first push (backup:
  `~/lattice-backup-before-rewrite.bundle`). The lead pushes `main` only (exception to D35's never-push;
  lanes still never push). CI and release dry runs are Linux only until Windows/macOS are enabled.
  Branch protection and private vulnerability reporting need the repo public (or GitHub Pro).
- **D38** Release platforms (Em, 2026-12-02): 1.0.0 publishes Linux packages only. Windows and macOS are fully set up in 1.0.0 (code, packaging,
  signing, updater, CI jobs); only their CI build trigger stays off (`all_platforms` input, tag builds) until 1.0.1.
  Untested on real hardware (Windows possibly in a VM). 1.0.1 (2026-12-24): tags build all three; a hand run picks
  its platforms with the `platforms` input (repo public since 2026-12-24, but keep CI minutes low).
- **D39** Windows/macOS v1 scope (Em, 2026-12-02), on top of D38: Windows installers ship unsigned (release notes explain
  the SmartScreen "More info -> Run anyway" step); geolocation implemented natively (Windows.Devices.Geolocation,
  CoreLocation); macOS gets a menu-bar icon and keeps running when the window closes, like Linux/Windows; spell check
  uses the OS spell checker (ISpellChecker, NSSpellChecker) and follows the system languages. Verified by compiling
  for those targets only (no hardware); the release workflow builds Windows/macOS only on the `all_platforms` input.
- **D43** Connectivity timings (Em, 2026-12-02): keep the idle `/versions` probe every 5 s (Offline 6-10 s after a
  drop), `SyncStatus::Stalled` after 50 s of silence, and Offline 13-18 s after a blackholed network (two 6 s probes):
  slower than possible on purpose, so the Offline bar never flashes on slow networks.
- **D40** Build loop (Em, 2026-12-22): `tools/check -p <crate> [filter]` is the inner loop: fmt plus
  ONE compile+run of the crate's unit tests (`--lib`; `--bins` for bin-only crates app and gallery),
  no clippy, no doctests, no integration tests/examples. `tools/check --types` = `cargo check --tests`
  only (fastest). `--full` is the hand-off (fmt, clippy `--all-targets -D warnings`, full `cargo test`
  incl. doctests); `--ship` unchanged (shipping features, clippy + all tests). `[profile.test]
  debug = 0` (no line tables in test binaries, faster link), `[profile.dev]` unchanged. Slots stay 2
  with the same caps; heavy commands (`--release`, `tools/check --ship`/`--full`, `tools/drive build`,
  `LATTICE_HEAVY=1`) also hold `$lockdir/heavy.lock`, so at most one heavy build runs at a time and
  a light check finds a slot after at most one light job (a heavy waiter releases `queue.lock` while
  waiting for `heavy.lock`). Leads take warm worktrees from the pool (`tools/pool take/release/list/adopt`,
  `../lattice-pool-1..N`) instead of `git worktree add`.
- **D41** Windows crypto for SQLCipher (lead, 2026-12-23): the extras store is SQLCipher, which
  needs a crypto provider (macOS CommonCrypto, Linux the system libcrypto). Windows must not link
  any OpenSSL: livekit's prebuilt libwebrtc carries a static BoringSSL with the same `EVP_*`/`HMAC_*`
  symbols (a static libcrypto fails with LNK2005; an OpenSSL DLL silently splits SQLCipher's calls
  between BoringSSL and the DLL). So on Windows crates/core enables rusqlite `sqlcipher` (not
  bundled) and its `build.rs` compiles SQLCipher with its own libtomcrypt (sqlcipher-src, the same
  sources libsqlite3-sys bundles) into `sqlcipher.lib`. Same file format on every OS; works with
  or without `calls`. No openssl-sys in the graph; TLS stays rustls only.
- **D42** Build caps (Em, 2026-12-23): builds get 12 jobs / 12 cores at idle priority (6G per build,
  8G total); `--ship`/`--full` checks are incremental (prune with `tools/prune-targets`), release
  builds never; release packages are built only for versions Em tests or ships. Release profile:
  `opt-level = "s"` for core, core-api and the protocol crates (matrix-sdk*, ruma*, livekit
  signalling, zbus), hot paths at 3.
