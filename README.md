# Lattice

A native [Matrix](https://matrix.org) client for Windows, macOS and Linux, written in Rust.

Lattice aims at feature parity with Element Desktop without Electron or a web view: the
interface is drawn by [iced](https://iced.rs) on the GPU, and the protocol, sync and
end-to-end encryption come from [matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk),
the engine behind Element X. Lists update as diffs and nothing blocks the interface, so it
stays fast on large accounts.

> **Status:** 1.0.0 in preparation. See [CHANGELOG.md](CHANGELOG.md) for what's in it.

## Features

- **Messaging:** replies, edits, reactions, threads and a threads centre, polls, voice
  messages, rich-text composer, scheduled messages, link previews, chat export.
- **Rooms and spaces:** space hierarchy, room directory, invites, moderation, room settings.
- **Encryption:** end-to-end encryption by default, device and user verification (emoji),
  key backup and recovery.
- **Calls:** group voice and video calls compatible with Element Call (MatrixRTC, LiveKit),
  screen sharing, and classic 1:1 calls.
- **Location:** static and live location sharing.
- **Multi-account:** several accounts side by side.
- **Customisation:** themes, layouts (group, IRC, bubble, compact), font and font size, and
  native versions of popular Element mods (autocorrect, message logger, streamer mode…).
- **Desktop integration:** notifications, tray icon, badge, autostart, spell checking.
- **Resilient:** keeps working on a slow or flaky connection; messages sent while offline go
  out once the server is back.

Lattice signs in with any Matrix homeserver that supports simplified sliding sync
(Synapse 1.114 or newer, matrix.org), with password or OIDC (MAS) login.

## Install

Release builds will be published on the
[Releases](https://github.com/bygourou/matrix-lattice/releases) page (AppImage, .deb and Arch
packages first; Windows and macOS installers later).

To build from source, see [CONTRIBUTING.md](CONTRIBUTING.md):

```bash
tools/install-deps      # system libraries (GStreamer, audio, clang for calls)
cargo run -p app --release
```

## Project layout

| Path | What |
|---|---|
| `crates/core` | Matrix logic (no UI); `core/src/api` is the contract with the UI |
| `crates/ui` | iced screens and widgets |
| `crates/platform` | OS integration (notifications, tray, devices, secrets) |
| `crates/app` | the binary, wiring core, ui and platform |
| `crates/gallery` | every screen rendered from fixtures, for UI tests and screenshots |
| `testing/` | a local Synapse + MAS + LiveKit + Element Web stack for end-to-end tests |
| `docs/` | rules, decisions (`docs/decisions.md`) and background notes |

## Contributing

Bug reports and pull requests are welcome: read [CONTRIBUTING.md](CONTRIBUTING.md) first.
Security issues: see [SECURITY.md](SECURITY.md), please don't open a public issue.

## Licence

Lattice is free software under the [GNU Affero General Public License v3.0 or later](LICENSE),
like Element. It is not affiliated with Element or the Matrix.org Foundation.
