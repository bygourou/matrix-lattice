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

## System libraries

The default build needs only `libxkbcommon` (Linux). Optional features need more:

| Feature (`app` / `platform`) | Debian/Ubuntu packages |
|---|---|
| `tray` | `libgtk-3-dev libayatana-appindicator3-dev libxdo-dev` |
| `audio` | `libasound2-dev cmake` |
| `camera` | `libv4l-dev libclang-dev` |
| `screen-capture` | `libpipewire-0.3-dev libxcb1-dev libclang-dev` |
| `video` (`ui`) | `libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev` |
| `calls` (`core`) | downloads a prebuilt libwebrtc at build time |

Keyring (Secret Service) and notifications go through `zbus` (pure Rust) and need no
dev package.

## Checking your work

Use `tools/check -p <crate>` (see `docs/testing.md`), not bare `cargo test`.
