# W7 — Desktop platform, settings, packaging

Owns `crates/platform/`, `packaging/`, `crates/core/src/settings/`, `api/settings.rs`.
Reference (in `reference/element-web/`, see `docs/reference-map.md`): `apps/desktop/src/` (electron-main.ts, tray.ts, settings.ts,
seshat.ts, protocol.ts, updater.ts, webcontents-handler.ts, keytar/safeStorage),
`apps/desktop/build/` and `electron-builder.ts` for packaging metadata.

All OS-specific code lives here behind traits so other crates have no `#[cfg]`.

- [x] **7.1 Paths & config** (M1) — config/data/cache/log dirs per OS (`directories`),
  `config.json` compatible with element's (`default_server_config`, `brand`,
  `map_style_url`, feature flags), profile switch (`--profile` like Element Desktop).
  Deviation: profile dirs are `<dir>/profile-<name>`, not Element's sibling `userData-<name>`.
- [ ] **7.2 Settings store** (M1) — typed settings with levels (device / account via
  account data `im.vector.web.settings` for compatibility / room) and change events.
  Split: [x] 7.2a local store + contract (device file, account/room in memory, events);
  [ ] 7.2b account-data sync through matrix-sdk (read-merge-write, echo → `Changed`);
  `SettingLevel` still needs a re-export in `api/mod.rs` (W0/W9).
- [ ] **7.3 Secret storage** (M1) — `keyring` wrapper; Linux fallback when Secret
  Service missing (encrypted file with user passphrase, warn).
  Blocked until W9 merges main with the crypto deps (`plan/contract-requests/w7-1.md`: `pbkdf2`
  600 000 iterations SHA-256 instead of argon2, `chacha20poly1305`, `sha2`, `getrandom`,
  `zeroize`); they are uncommitted in the root checkout, absent from this branch.
- [x] **7.4 Notifications** (M1) — show notification (sender avatar, room, body),
  click → focus window + open room, sound, respect DND; Windows AUMID, macOS bundle
  requirement documented.
  Split into `notifications/{mod,linux,macos,windows}.rs` (Em, 2026-11-05); click callback
  on Linux/BSD only; Windows/macOS not compiled or run.
- [ ] **7.4b Notification click on macOS and Windows** (M1) — click opens the room (only
  Linux does today); needs the per-OS activation APIs, untested here (CI runs the 3 OSes).
- [ ] **7.5a Tray** (M1) — tray icon with unread state, menu (show/hide, quit),
  close-to-tray.
- [ ] **7.5b Unread badges** (M1) — dock badge (macOS), taskbar overlay (Windows), Unity
  launcher count (Linux).
- [x] **7.6 Single instance & deep links** (M1) — second launch focuses first and
  forwards args; handle `matrix:` and our own OIDC redirect scheme (D17, registered by 7.8a).
  Decided (Em): local socket (tokio `UnixListener` / `named_pipe`), no `single-instance`
  crate (removal requested in `plan/contract-requests/w7-2.md`).
  Deviations: fallback dir is `<cache>/instance` (0700, ownership checked); forwarding has a 5 s
  timeout. Open risks: Windows pipe uses the default DACL (hardening needs unsafe + a
  security-descriptor dep); windows.rs never compiled here (CI only); a two-starter race on a
  stale socket is narrowed (reconnect before remove, inode-checked Drop), not eliminated.
- [ ] **7.7 Window management** (M1) — persist size/position/maximised, zoom
  (Ctrl +/−/0), fullscreen, start minimised, menu bar (macOS app menu).
- [ ] **7.8a Packaging: shared + Linux** (M1) — `cargo-packager` config with the app
  name/ID/scheme from `docs/decisions.md` (not `io.element.*`, not "Element":
  trademark, and it would collide with an installed Element Desktop), icons, `matrix:` +
  own OIDC scheme registration; .deb/.rpm/.AppImage.
- [ ] **7.8b Packaging: Windows** (M1) — MSI + NSIS, AUMID, URL scheme in registry.
- [ ] **7.8c Packaging: macOS + release workflow** (M1) — .app/.dmg (signing &
  notarisation via env secrets, unsigned dev build), GitHub release workflow on tag
  building all three.
- [ ] **7.9 Audio I/O** (M2) — `cpal` recorder → opus/ogg + waveform for voice
  messages; playback; device list & selection (shared with calls).
- [ ] **7.10 Autostart** (M2) — `auto-launch`, start hidden flag.
- [ ] **7.11 Spellcheck** (M2) — `spellbook` with system hunspell dicts (Linux) or
  bundled dicts (mac/Windows), shown through the 5.6c decoration API, language list,
  suggestions API for composer context menu.
- [ ] **7.12 Rageshake** (M2) — collect logs + metadata, upload to configured
  `bug_report_endpoint_url` (element-compatible format).
- [ ] **7.13 Auto-update** (M3) — signed update manifest, check/download/install per OS;
  disabled for Linux distro packages and Flatpak.
- [ ] **7.14 Flatpak** (M3) — manifest, portal usage (notifications, file chooser,
  OpenURI, secret).
- [ ] **7.15 Proxy & network** (M3) — system proxy, custom proxy setting, certificate
  store (rustls-platform-verifier).
- [x] **7.16 File dialogs & clipboard** (M1) — `rfd` open/save dialogs, clipboard
  text + image (`arboard`), open file/URL with system handler (`open`).
- [ ] **7.17 Idle & power** (M2) — idle detection reported to the presence controller
  (W10.6 may force a mode and ignore it), sleep/
  resume → restart sync.
