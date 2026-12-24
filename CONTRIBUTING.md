# Contributing to Lattice

## Toolchain

`rust-toolchain.toml` pins the stable toolchain (D16); `rustup` installs it on the
first `cargo` call.

Builds go through `sccache` and, on Linux, the `mold` linker (D13,
`.cargo/config.toml`). Install both before building:

```bash
cargo install --locked sccache
```

```bash
sudo apt install mold
```

macOS: `brew install sccache`. Windows: `cargo install --locked sccache` (no mold).
Don't set a shared `CARGO_TARGET_DIR`: every worktree keeps its own `target/` and
sccache shares the compiled artefacts.

The default 10 GiB cache is too small (one `target/` is ~12 GB and there are 10
worktrees): set 40 GiB in `~/.config/sccache/config` (Linux; macOS:
`~/Library/Application Support/Mozilla.sccache/config`, Windows:
`%APPDATA%\Mozilla\sccache\config\config`), or `SCCACHE_CACHE_SIZE=40G`, then
`sccache --stop-server` so the next build restarts it with the new size:

```toml
[cache.disk]
size = 42949672960
```

The first build is slow (~10 min cold, more on a small machine); `tools/check` then
builds the test variant of matrix-sdk once more (dev-only `testing` feature).

## System libraries

Run `tools/install-deps` once: it installs everything below for your OS (apt, dnf,
pacman, Homebrew or winget; `--print` shows the command without running it). CI uses
the same script.

The default build (`tray`, `audio`, `video` are on by default, D28) needs ALSA/opus and GStreamer packages on Linux; `tools/install-deps` installs them. Other
features need more:

| Feature (`app` / `platform`) | Debian/Ubuntu packages |
|---|---|
| `tray` | none (pure Rust StatusNotifierItem over D-Bus; needs a tray host at runtime) |
| `audio` | `libasound2-dev libopus-dev cmake` |
| `camera` | `libv4l-dev libclang-dev` |
| `screen-capture` | `libpipewire-0.3-dev libxcb1-dev libclang-dev` |
| `video` (`ui`) | `libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev` + playback plugins `gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav` |
| `calls` (`core`), on by default (D32) | clang >= 21 (apt.llvm.org on Ubuntu 24.04), `libva-dev`; downloads a prebuilt libwebrtc at build time; enables `camera` and `screen-capture` |
| `search-index` (`core`), on by default (D32) | none |

Keyring (Secret Service) and notifications go through `zbus` (pure Rust) and need no
dev package. CI (`.github/workflows/ci.yml`) runs `tools/install-deps` on every OS and clippy with
the OS features, so OS code is linted even if your machine can't build it.

## Test homeserver

`testing/` runs Synapse + MAS in Docker for end-to-end tests: see `testing/README.md`.

## Checking your work

Use `tools/check -p <crate>` (see `docs/testing.md`), not bare `cargo test`.

## Security checks

`tools/security` runs everything in about 20 s (the first run downloads the pinned tools into
`~/.cache/lattice-security/bin` and the crate sources, ~1 min): `cargo deny` (RustSec advisories,
yanked crates, licences against AGPL-3.0-or-later (D25), banned crates, allowed sources:
`deny.toml`), `zizmor` (the workflows in `.github/`), `gitleaks` (every commit) and a check that
`unsafe` stays in `crates/platform`. It prints one line per check and exits 1 if one fails;
`--all` also lists unmaintained transitive crates. The `Security` workflow runs the same script on
Cargo.lock/workflow changes and every Monday.

- Run it before you change `Cargo.lock` or `.github/`, and before a release.
- An advisory is fixed by a lockfile update (`cargo update -p <crate>`, W9) or, if it can't reach
  us, ignored in `deny.toml` with the date, the crate and version, and why. No bare ignores.
- A new licence that `deny.toml` rejects goes to Em: the allow list is the D25 decision.
- Third-party actions are pinned by commit SHA with a `# vX` comment; Dependabot bumps them monthly.
- Not covered by any scanner: the GStreamer installers (`packaging/gstreamer.json`) and the libwebrtc
  binary that `webrtc-sys` downloads at build time. At each release, read the GStreamer security
  advisories (<https://gstreamer.freedesktop.org/security/>) against the pinned version, and
  bump `livekit` when LiveKit ships a newer libwebrtc.
