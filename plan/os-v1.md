# Windows and macOS set up for 1.0.0 (D38, D39) — audit 2026-12-02

1.0.0 publishes Linux only; Windows/macOS must be complete, only the CI trigger is off until 1.0.1.
No hardware: verification is cross-target clippy (`tools/check -p <crate> --target x86_64-pc-windows-msvc |
aarch64-apple-darwin`) plus a manual `all_platforms` dispatch run by Em (needs a push).

## CI and packaging — `ws/os-ci`
- [x] release.yml:102,170 run Windows/macOS on every tag push: gate them on `inputs.all_platforms` only; the
      `release` job (:285-287) and `packaging/tools/make_update_manifest.py` accept a Linux-only set; fix the
      `:17` input description. Done: 663c522d (manifest), d6187781 (gating, :17).
- [x] ci.yml:41,56-60 are Linux only: add a `workflow_dispatch`-only job checking Windows and macOS
      (`cargo clippy --workspace --all-targets --locked`) on windows-latest and macos-15. Done: 00286006.
- [x] Windows/macOS release jobs (release.yml:131-144, :198-207) install neither clang >= 21 (default `calls`
      feature, app/Cargo.toml:18) nor cmake on Windows (tools/install-deps:36-42, :67): add the steps. Done: c1af3a36.
- [x] macOS entitlements: `packaging/macos/entitlements.plist` has only network.client: add
      device.audio-input, device.camera, location (personal-information.location); Info.plist usage strings
      NSMicrophoneUsageDescription, NSCameraUsageDescription, NSLocationUsageDescription (packager.json has no
      infoPlist yet). Done: 71d61f40 (entitlements), 15b52b3f (Info.plist, macos.infoPlistPath), ed3ee3de (tests).
- [x] Windows unsigned (D39): document the SmartScreen step in packaging/README.md; note the macOS notarisation
      uses the Apple ID trio only (API-key vars not wired). Done: 3cde2f25.
- [x] Stale packaging/README.md:5 ("no packaging CI yet"), :258 ("no plugin allow-list yet"). Done: 3cde2f25 (:5, and the stale 7.8c note at :52). Nothing was stale at :258: the plugin allow-list is still not implemented, so that line is accurate.
- [ ] Em: one manual `all_platforms` dispatch run after merge; read the GStreamer install/stage/check logs
      (`packaging/tools/{install,stage}_gstreamer.py`, `check_bundle.py` have never run on Windows/macOS).

## Platform code — `ws/os-platform`
Type-checked only: clippy -D warnings of the touched modules alone, for both targets (`tools/check --target` fails
on the C deps, aws-lc-sys/blake3, without the Windows/macOS SDKs); `glue.rs` per-OS cfgs never compiled.
- [x] Geolocation native (D39) — c40ebb27 (deps 3b9c203c); one-shot per call, live sharing calls again.
- [x] Spell check via the OS (D39) — 8ebed51b; default = every system language the OS checker has.
- [x] macOS menu-bar icon, keep running on close, Dock reopen (D39) — bd617c3c; also starts the Windows tray
      (was Linux only) and applies its unread state from other threads.
- [x] Badge on Windows (taskbar overlay) and macOS (Dock label) — bd617c3c.
- [x] macOS camera permission (`requestAccessForMediaType` via nokhwa) — aea62eb0; microphone: macOS prompts by itself.
- [x] Test MSI_MARKER_DIR = `installed-by-msi` in the WiX source — 31740a33 (runs with `--features updater`).
- [x] `instance/windows.rs:4` comment rewritten to what is true (Windows runner only) — 31740a33.

## Unverified until a VM / hardware run
Install checklists `packaging/README.md:128-139` (Windows MSI upgrade, registry, AUMID, toast) and `:202-207`
(macOS); macOS 13 minimum (`README.md:168`).
Platform code (none of it has run): Windows location prompt and denied path, ISpellChecker languages and
suggestions, tray state updates via the timer, taskbar overlay (no badge while the window was never shown);
macOS CoreLocation prompt and fix on a blocking thread, NSSpellChecker off the main thread, menu-bar icon
created after launch, Dock click shows the hidden window (reopen Apple Event), Dock badge, camera prompt.

## Compile coverage (2026-12-02)
Local `tools/check --target x86_64-pc-windows-msvc|aarch64-apple-darwin` cannot work: aws-lc-sys and blake3 build
scripts need the Windows/macOS SDK headers. ws/os-platform type-checked badge/geolocation/spellcheck/tray/devices
with a throwaway harness (clippy -D warnings, both targets, camera feature excluded). Never compiled for those
targets: crates/app/src/glue.rs per-OS cfgs, platform instance/ and notifications/, the camera path (nokhwa).
The first real compile is the ci.yml `clippy-windows-macos` dispatch run (Em, after a push). Expect fixes there.
