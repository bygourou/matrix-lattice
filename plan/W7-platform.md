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
- [x] **7.2 Settings store** (M1) — typed settings with levels (device / account via
  account data `im.vector.web.settings` for compatibility / room) and change events.
  Split: [x] 7.2a local store + contract (device file, account/room in memory, events);
  [x] 7.2b account-data sync through matrix-sdk (read-merge-write, echo → `Changed`).
  Every Set/Unset gets exactly one answer (`SettingsEvt::Done`, or an Error). The sync only
  starts at core start through the `AreaHandler::start` hook (and on the first command
  otherwise; `plan/contract-requests/w7-3.md` is moot). The sync task outlives logout (waits for the next client, clears account state and drops its handler).
  Known trade-off: a stale in-flight fetch that began before our own PUT can briefly revert
  a value until the next echo.
- [x] **7.3 Secret storage** (M1) — `keyring` wrapper; Linux fallback when Secret
  Service missing (encrypted file with user passphrase, warn).
  `secrets/encrypted_file.rs`: LSEC1 header, ChaCha20-Poly1305, PBKDF2-SHA256 600 000
  (pbkdf2 instead of argon2, Em), sidecar lock file for cross-process safety. On Windows the
  0600 mode is a no-op (profile ACL applies). The passphrase prompt itself is a UI concern
  (`PassphraseProvider`); `system_store_with_fallback` is not wired in `app` yet (W9).
- [x] **7.4 Notifications** (M1) — show notification (sender avatar, room, body),
  click → focus window + open room, sound, respect DND; Windows AUMID, macOS bundle
  requirement documented.
  Split into `notifications/{mod,linux,macos,windows}.rs` (Em, 2026-11-05); click callback
  on Linux/BSD only; Windows/macOS not compiled or run.
- [x] **7.4b Notification click on macOS and Windows** (M1) — click opens the room (only
  Linux does today); needs the per-OS activation APIs, untested here (CI runs the 3 OSes).
  Written against the notify-rust 4.18.2 sources, never compiled or run. macOS shows an
  "Open" action button (notify-rust only waits for a response when an action is set):
  a visible change for Em to confirm. A waiter that never gets a response keeps its slot
  for the session (cap 16).
- [x] **7.5a Tray** (M1) — tray icon with unread state, menu (show/hide, quit),
  close-to-tray.
  Split: [x] 7.5a1 model (`tray/mod.rs`: state, events, close policy, `toggle_action`, Noop/Memory
  impls; `tray/icon.rs`: procedural placeholder icon, max 512 px; setting key
  `Electron.showTrayIcon`, same as Element; no tray on macOS);
  [x] 7.5a2 `tray/{linux,windows}.rs` (feature `tray`). Linux: one GTK thread per process (gtk::init
  cannot run twice), Drop only hides the icon; no tooltip on AppIndicator. Windows: calls only from
  the event-loop thread. The tray never installs the global muda handler (first call wins):
  the app calls `menu::install_event_handlers` once. Labels come from the caller (`TrayLabels`, `MenuLabels`, already translated).
  Never compiled on Windows; Linux tested headless only (no display).
- [x] **7.5b Unread badges** (M1) — dock badge (macOS), taskbar overlay (Windows), Unity
  launcher count (Linux).
  Split: [x] 7.5b1 `badge/mod.rs` (`Badge`, `label`, `UnreadBadge`, Noop/Memory/Deduplicating);
  [x] 7.5b2 `badge/{linux,macos,windows}.rs`. Linux Unity signal is best effort (path hash
  unverified on a real dock) and `set` blocks: call it off the UI thread. macOS needs the main
  thread. macOS/Windows never compiled here (CI).
- [x] **7.6 Single instance & deep links** (M1) — second launch focuses first and
  forwards args; handle `matrix:` and our own OIDC redirect scheme (D17, registered by 7.8a).
  Decided (Em): local socket (tokio `UnixListener` / `named_pipe`), no `single-instance`
  crate (removal requested in `plan/contract-requests/w7-2.md`).
  TODO (decision for Em, raised by W9; not blocking): restrict the Windows named pipe to the
  current user (explicit security descriptor: needs `unsafe` + a security-descriptor crate,
  or a Windows API call); today it has the default DACL.
  Deviations: fallback dir is `<cache>/instance` (0700, ownership checked); forwarding has a 5 s
  timeout. Open risks: Windows pipe uses the default DACL (hardening needs unsafe + a
  security-descriptor dep); windows.rs never compiled here (CI only); a two-starter race on a
  stale socket is narrowed (reconnect before remove, inode-checked Drop), not eliminated.
- [x] **7.7 Window management** (M1) — persist size/position/maximised, zoom
  (Ctrl +/−/0), fullscreen, start minimised, menu bar (macOS app menu).
  Split: [x] 7.7a `window.rs` model (state file, `sanitise`, zoom steps, `start_hidden`;
  start-minimised key is Lattice's own, `Lattice.startMinimised`); the iced glue is W9's;
  [x] 7.7b `menu.rs`: spec + muda `AppMenu` (macOS only) + `install_event_handlers`. Zoom In is
  `CmdOrCtrl+=` (muda has no "Plus"); Help is empty (open choice); Edit items rely on responders
  winit may not implement (check on macOS); Quit is a custom action.
- [x] **7.8a Packaging: shared + Linux** (M1) — `cargo-packager` config with the app
  name/ID/scheme from `docs/decisions.md` (not `io.element.*`, not "Element":
  trademark, and it would collide with an installed Element Desktop), icons, `matrix:` +
  own OIDC scheme registration; .deb/.rpm/.AppImage.
  Deviations: **no .rpm** (cargo-packager has no rpm format; deb, appimage and pacman
  instead; rpm is a follow-up, e.g. cargo-generate-rpm); icons are generated placeholders
  (`packaging/tools/make_icons.py`), real logo pending (Em); category `SocialNetworking`
  (maps to `Network;`), the deb desktop template adds `InstantMessaging`; no LICENSE file
  in the repo at the time (see D25); runtime deps inferred from winit/wgpu, to verify with
  `ldd` after the first release build. Paths in `packager.json` are relative to
  `packaging/` (cargo-packager uses the config's directory as cwd).
- [x] **7.8b Packaging: Windows** (M1) — MSI + NSIS, AUMID, URL scheme in registry.
  NSIS per-user (English, French), WiX en-US; AUMID is already set by cargo-packager's
  templates; the WiX UpgradeCode is derived by cargo-packager (pinned in a test), not
  configurable; WiX registers schemes machine-wide, NSIS per-user. Never run here.
- [x] **7.8c Packaging: macOS + release workflow** (M1) — .app/.dmg (signing &
  notarisation via env secrets, unsigned dev build), GitHub release workflow on tag
  building all three.
  `packaging/ci/release.yml` (W9 copies it to `.github/workflows/`, `plan/contract-requests/w7-6.md`);
  signing only on tags, notarisation with the Apple ID trio (API key not wired), macOS arm64
  only (macos-15), cargo-packager pinned to 0.11.8, softprops/action-gh-release pinned by
  exact tag (not SHA), linuxdeploy downloaded unpinned. Nothing of it ran: CI only.
- [x] **7.9 Audio I/O** (M2) — `cpal` recorder → opus/ogg + waveform for voice
  messages; playback; device list & selection (shared with calls).
  W11 F40: device list & selection done (`devices/`, Voice & Video tab); recorder, opus/ogg,
  waveform and playback left.
- [x] **7.10 Autostart** (M2) — `auto-launch`, start hidden flag.
  W11 F39: `autostart/` (XDG autostart, LaunchAgent with the binary, HKCU Run quoted); start hidden
  stays the `Lattice.startMinimised` setting. macOS/Windows files never compiled here (CI).
- [x] **7.11 Spellcheck** (M2) — `spellbook` with system hunspell dicts (Linux) or
  bundled dicts (mac/Windows), shown through the 5.6c decoration API, language list,
  suggestions API for composer context menu.
  W11 F39: `spellcheck/` (`SpellService`, background loads, `words` skips URLs/IDs/acronyms).
  Gaps: no bundled dicts shipped for mac/Windows; suggestions exist in platform, no UI popover yet.
- [ ] **7.12 Rageshake** (M2) — collect logs + metadata, upload to configured
  `bug_report_endpoint_url` (element-compatible format).
- [x] **7.13 Auto-update** (M3) — signed update manifest, check/download/install per OS;
  disabled for Linux distro packages and Flatpak.
- [x] **7.14 Flatpak** (M3) — manifest, portal usage (notifications, file chooser,
  OpenURI, secret).
  Done in W10 M7a/M7b (manifest unbuilt; gaps in `packaging/README.md`, Flatpak "Gaps" and "Release bundles").
- [x] **7.15 Proxy & network** (M3) — system proxy, custom proxy setting, certificate
  store (rustls-platform-verifier).
  Done in W11 F57: custom http(s) proxy setting; env proxies honoured; the OS certificate store is
  used through reqwest's `rustls` feature. Gaps: SOCKS (W9: not enabling reqwest `socks` for now);
  macOS/Windows system proxy settings (reqwest `system-proxy` off); the GIF and autocorrect HTTP
  clients do not take the custom proxy.
- [x] **7.16 File dialogs & clipboard** (M1) — `rfd` open/save dialogs, clipboard
  text + image (`arboard`), open file/URL with system handler (`open`).
- [x] **7.17 Idle & power** (M2) — idle detection reported to the presence controller
  (W10.6 may force a mode and ignore it), sleep/
  resume → restart sync.
  Done by W11 F48 (`ui/src/presence.rs`), Element's way: in-app inactivity (keys, clicks,
  scrolls, focus) for 3 min → Unavailable, next input → Online; `PresenceController::force(now, ..)`
  is the W10.6 hook. Sleep is detected as a wall-clock gap between 30 s ticks (works on every OS,
  no power API) and restarts sync (StopSync + StartSync). No system-wide idle time.
