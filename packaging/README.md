# Packaging

Installers and packages for Lattice, built with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager).

There is no packaging CI yet: nothing builds or uploads these packages automatically.
The release workflow is added by task 7.8c.

## Files

| Path | What it is |
|---|---|
| `packager.json` | cargo-packager configuration (shared + Linux). Keys were checked by hand against the cargo-packager JSON schema (`crates/packager/schema.json`); `crates/platform/tests/packaging.rs` checks the identity, the deep links, the version, the icons and the binary name. |
| `linux/lattice.desktop` | Handlebars template for the Debian desktop entry (`deb.desktopTemplate`). Categories are fixed here. |
| `icons/` | Icon set, **placeholder** (see below). |
| `tools/make_icons.py` | Generates `icons/` deterministically (Pillow). |
| `../crates/platform/tests/packaging.rs` | Tests of the files above. |

Run cargo-packager from the repository root with `-c packaging/packager.json`. The paths in
`packager.json` are relative to `packaging/`, the directory of the config: cargo-packager uses
the config's directory as its working directory. So `binariesDir` and `outDir` start with `../`
(`../target/release`, `../target/packages`), and icons, templates and entitlements are written
as `icons/...`, `linux/...` and `macos/...`.

## Identity

The product identity comes from `crates/brand` (D17): `productName` = `APP_NAME`,
`identifier` = `APP_ID`, and the deep-link schemes `matrix`, `APP_SCHEME` and `APP_ID` (the
OIDC redirect is `<APP_ID>:/callback`, so the OIDC scheme is the app ID). `packager.json`
repeats these values because cargo-packager reads JSON, not Rust; the test
`identity_matches_brand` fails when they drift. A rename is therefore a change in `brand`
plus `packager.json`. `version` is the workspace version (`0.1.0`), also checked by the test.

The binary is the `lattice` target of `crates/app` (`[[bin]]`); the test checks that
`binaries[0].path` still matches it.

## Building packages

1. Install cargo-packager (not in the repository, and not installed on the development
   machine yet): `cargo install cargo-packager --locked`.
2. From the repository root, run `cargo packager -c packaging/packager.json --formats <formats>
   --release`. Before packaging, the `beforePackagingCommand` builds the release binary with
   `cargo build --release -p app --locked`, which works from any directory and on every OS.
   `tools/cargo` (the machine-wide build lock, see `AGENTS.md`) is for agents, not for packaging.
3. Packages are written to `target/packages/`.

Linux formats: `deb`, `appimage`, `pacman`. These were not run: cargo-packager and the
installers have not been built or installed on the development machine.

- `rpm` is not supported by cargo-packager (its formats are app, dmg, wix, nsis, deb,
  appimage, pacman). It is tracked as a follow-up.
- Windows (NSIS/WiX) is described in the Windows section below (task 7.8b). The macOS
  (app/dmg) section belongs to task 7.8c.

### Runtime libraries (`deb.depends`, `pacman.depends`)

The lists are **inferred** from the default dependencies of winit and wgpu (Wayland, X11,
xkbcommon, Vulkan loader, GL), not measured. They must be verified after the first release
build, for example with `readelf -d target/release/lattice | grep NEEDED` and `ldd
target/release/lattice`. Libraries that are only loaded at run time (dlopen) do not show up in
`NEEDED`, so check the winit and wgpu sources too. The optional features (`tray`, `audio`,
`camera`, `screen-capture`, `video`, `calls`) need more libraries, listed in `CONTRIBUTING.md`;
they are not bundled by the default packages.

Debian: `libwayland-client0`, `libx11-6`, `libxkbcommon0`, `libvulkan1`, `libgl1`.
Arch: `wayland`, `libx11`, `libxkbcommon`, `vulkan-icd-loader`, `libglvnd`.

## Desktop entry and deep links

`deepLinkProtocols` registers the URL schemes `matrix`, `lattice` and
`io.github.bygourou.lattice`. cargo-packager turns them into `MimeType=x-scheme-handler/...`
entries and `Exec=... %U` in the generated `.desktop` file.

The Debian entry uses `linux/lattice.desktop` (a copy of cargo-packager's default template with
`Categories=Network;InstantMessaging;` fixed). The template keeps the `{{#if mime_type}}` block
and `Exec={{exec}} {{exec_arg}}`; the tests check both. `category` in `packager.json`
(`SocialNetworking`) is the value for the other fields; `InstantMessaging` is not in the
cargo-packager enum, which is why the template fixes the Debian category.

## Windows (NSIS and WiX)

Formats `nsis` (setup `.exe`) and `wix` (`.msi`) are not in `formats`, which lists the Linux
formats. Choose them on the command line, from the repository root on Windows:

```sh
cargo packager -c packaging/packager.json --formats nsis,wix
```

Configuration (keys checked against the cargo-packager schema and source):

- `nsis.installMode` = `currentUser`: no administrator rights, installed in the user profile,
  registry entries (uninstall, URL schemes) under `HKCU`. The app is per user (its data, its
  keyring entry), so nothing needs elevation. The other values are `perMachine` (Program Files,
  `HKLM`) and `both` (the user chooses, but admin rights are needed in every case). Not used.
- `nsis.languages` = English and French, `displayLanguageSelector` = true: the installer asks
  the language. French costs nothing here because NSIS builds one `.exe` for both.
- `nsis.installerIcon` = `icons/icon.ico`.
- `wix.languages` = `en-US` only. WiX builds one `.msi` per language and all of them share the
  UpgradeCode, so Windows Installer would treat the French MSI as an upgrade of the English one.
  A second language needs its own design first.

Points to know:

- **The WiX template is per machine.** cargo-packager's WiX template hard-codes
  `InstallScope="perMachine"` (Program Files, administrator rights) and writes the URL schemes
  under `HKLM\Software\Classes`. The MSI therefore cannot be per user, unlike the NSIS setup.
  Installing both on one machine is not supported: the per-user `HKCU` scheme entries of the
  NSIS setup shadow the `HKLM` ones.
- **UpgradeCode: must never change.** The WiX schema has no `upgradeCode` key: cargo-packager
  derives it as UUID v5 of `<main binary name>.app.x64` in the DNS namespace. For Lattice it is
  `646f6c76-0334-52cd-86b9-4ffa0c5c828c` (`uuid.uuid5(uuid.NAMESPACE_DNS, "lattice.app.x64")`).
  If it changed, a new MSI would install next to the old one instead of upgrading it. It changes
  if the binary name (`lattice`, see `binaries`) changes or if cargo-packager changes its
  formula, so pin the cargo-packager version in the release workflow.
- **Start menu shortcut and AUMID.** Both installers create the Start menu shortcut with
  `System.AppUserModel.ID` = `identifier` = `io.github.bygourou.lattice` (WiX: `ShortcutProperty`
  in its template; NSIS: the `ApplicationID` plugin). Toast notifications and their click
  activation need that shortcut (see `crates/platform/src/notifications/`), so no custom template
  is used. `identifier` must stay equal to `brand::APP_ID`; the test `identity_matches_brand`
  checks it.
- **Deep links.** `matrix`, `lattice` and `io.github.bygourou.lattice` are registered under
  `Software\Classes\<scheme>` with an empty `URL Protocol` value and the command
  `"<exe>" "%1"`.
- **`beforePackagingCommand` is plain cargo.** `cargo build --release -p app --locked` runs in
  the Windows runner as well; `tools/cargo` is not used by packaging.
- **The installers download tools at build time** (the WiX toolset and the NSIS toolset with
  its plugins, from the internet). The build machine needs network access.

Not verified: nothing here has been run. The development machine is Linux and has no
cargo-packager, WiX or NSIS. A Windows CI run must check:

1. `cargo packager` writes a `.exe` and a `.msi` to `target/packages/`.
2. Installing the `.exe` as a normal user works with no elevation prompt; the `.msi` needs
   administrator rights.
3. `reg query HKCU\Software\Classes\matrix` (after the `.exe`) and
   `reg query HKLM\Software\Classes\matrix` (after the `.msi`) show the `URL Protocol` value.
4. The Start menu shortcut has the AUMID `io.github.bygourou.lattice` (for example with
   `Get-StartApps`, which lists the AppID).
5. `matrix:` and `io.github.bygourou.lattice:` links open the installed app.
6. Installing a newer `.msi` upgrades the old one instead of installing next to it.
7. A toast notification shows under the app name and its click reaches the app.

## macOS (app and DMG)

Formats `app` (`Lattice.app`) and `dmg` are not in `formats` either: choose them on a Mac, from
the repository root, with the configuration file (paths in it are relative to `packaging/`).

```sh
cargo packager -c packaging/packager.json --formats app,dmg --release
```

Unsigned development build (no environment variable, no signing identity):

```sh
cargo packager -c packaging/packager.json --formats app --release
```

An unsigned app is blocked by Gatekeeper on first launch. On macOS 14 and earlier, right-click
the app and choose Open. On macOS 15 and later, open System Settings > Privacy & Security and
click Open Anyway. For a local test, `xattr -dr com.apple.quarantine target/packages/Lattice.app`
also removes the quarantine flag.

Configuration (keys checked against the cargo-packager schema and source):

- `identifier` = `brand::APP_ID` and `productName` = `brand::APP_NAME`, from the top level: the
  macOS section has no identifier key of its own.
- `macos.minimumSystemVersion` = `13.0`. Apple no longer ships security updates for macOS 12
  and earlier. The Rust target for Apple Silicon needs 11.0, so 13.0 is a product choice, not a
  toolchain limit. Not tested on macOS 13.
- `macos.entitlements` = `macos/entitlements.plist`: only `com.apple.security.network.client`.
  There is no JIT, unsigned-memory or library-validation exception: Electron needs them, a
  native Rust app does not. The app is not sandboxed, so the network entitlement has no effect
  for now; it states what the app needs.
- Microphone and camera entitlements (`com.apple.security.device.audio-input`,
  `com.apple.security.device.camera`) and the usage strings (`NSMicrophoneUsageDescription`,
  `NSCameraUsageDescription`) are **not** there yet. Under the hardened runtime the system blocks
  access to them without the entitlement. Add them with the audio task (7.9) and with calls.
- `dmg.windowSize`, `dmg.appPosition`, `dmg.appFolderPosition`: window layout only; there is no
  background image yet.
- `macos.signingIdentity` is **not** in `packager.json`. cargo-packager reads it only from the
  configuration (no environment variable), and it signs only when it is set. A placeholder would
  break the unsigned build. On a tag, the release workflow adds it from a secret, to the runner's
  checkout of the file only (a branch build stays unsigned). For a local signed build, add `"signingIdentity": "Developer ID Application:
  NAME (TEAMID)"` under `macos` in a local copy of the file inside `packaging/` (for example
  `packaging/packager.local.json`), pass that copy with `-c`, and do not commit it.

Signing and notarisation read these environment variables (cargo-packager 0.11.8,
`src/codesign/macos.rs`). The hardened runtime and the entitlements are applied when the app is
signed.

- Certificate (both or neither): `APPLE_CERTIFICATE` (the base64 of the `.p12`) and
  `APPLE_CERTIFICATE_PASSWORD`. When both are set, cargo-packager imports them into a temporary
  keychain. Otherwise the identity must already be in the keychain.
- Notarisation, only when signed: `APPLE_ID`, `APPLE_PASSWORD` (an app-specific password) and
  `APPLE_TEAM_ID`; or `APPLE_API_KEY`, `APPLE_API_ISSUER` and `APPLE_API_KEY_PATH` (the `.p8`
  file); or `APPLE_KEYCHAIN_PROFILE`. Without credentials the app is signed and not notarised
  (a warning, not an error). The DMG itself is not notarised.

The release workflow passes the secrets with the names above (`APPLE_SIGNING_IDENTITY` for the
identity), only on a tag and only when they are set. Without them the build is unsigned and still
succeeds.

Not verified: nothing here has been run on macOS. The development machine is Linux. A macOS CI
run must check: the `.app` and `.dmg` are written to `target/packages/`; `codesign --verify
--deep --strict --verbose=2 Lattice.app` and `spctl --assess --type execute -vv Lattice.app`
pass on a signed build; `xcrun stapler validate` passes after notarisation; the `matrix:` and
`io.github.bygourou.lattice:` links open the app; the `Info.plist` has `LSMinimumSystemVersion`
13.0 and the URL types.

## Release (GitHub workflow)

`packaging/ci/release.yml` builds the installers of the three OSes on a tag `v*`, or by hand with
`workflow_dispatch` (builds only, no release, and the macOS build is unsigned: see below). A tag
then creates a **draft** GitHub release with all of them attached: publish it by hand after a
check.

| Job | Runner | Formats (`--formats`) | Artifacts |
|---|---|---|---|
| `linux` | `ubuntu-24.04` | `deb,appimage,pacman` | `*.deb`, `*.AppImage`, `*.tar.gz` (pacman) |
| `windows` | `windows-latest` | `nsis,wix` | `*-setup.exe`, `*.msi` |
| `macos` | `macos-15` | `app,dmg` | `*.dmg` |

- **macOS is arm64 only.** `macos-15` is an Apple Silicon runner, so the DMG runs on Apple
  Silicon. There is no Intel (x86_64) build and no universal binary.
- **Signing only on a tag.** The macOS signing and notarisation secrets are passed only when
  `github.ref_type` is `tag`. A `workflow_dispatch` run from a branch builds an unsigned DMG.
- **Signing guard.** Before packaging, the macOS job fails if `APPLE_SIGNING_IDENTITY` is set
  without all of `APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID`, or if notarisation variables
  are set without the identity. A signed but not notarised DMG must not ship silently. An identity
  without `APPLE_CERTIFICATE` and `APPLE_CERTIFICATE_PASSWORD` is not checked here: it fails at
  `codesign`, which is acceptable.
- **No secrets while building.** The macOS job builds the release binary in a step without any
  secret. Only the guard step and the package step receive the secrets. The API-key notarisation
  variables (`APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_PATH`) are not wired: the
  workflow supports the Apple ID trio only.

- **Location.** W7 does not own `.github/`, so the file is in `packaging/ci/`. W9 copies it to
  `.github/workflows/release.yml` (contract request `plan/contract-requests/w7-6.md`). It does
  not run before the copy.
- **Tag and version.** Each job fails before the install if the tag is not `v` + the `version` of
  `packager.json`.
- **cargo-packager** is pinned by one workflow variable, `CARGO_PACKAGER_VERSION` (`0.11.8`), used
  by the install steps and the cache keys. To bump it, change that one line.
- **Configuration.** Every job packages with `cargo packager -c packaging/packager.json`, the same
  command as locally. The build hook is plain cargo, so there is no generated configuration. The
  only edit is on macOS, on a tag: the signing identity from the secret is written into the
  runner's copy of `packager.json`, which is never committed.
- **Secrets** (macOS job only, tags only): `APPLE_SIGNING_IDENTITY`, `APPLE_CERTIFICATE`,
  `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`. They are passed as
  environment variables to the guard and package steps only; an empty one is removed before
  cargo-packager runs, because it reads the variable even when empty. Nothing is echoed.
- **Supply chain (not pinned).** To build the AppImage, cargo-packager downloads `linuxdeploy`
  (tauri-apps/binary-releases, tag `linuxdeploy`) and `linuxdeploy-plugin-appimage` (its
  `continuous` release) from GitHub at build time, without a version or checksum. The Linux job
  runs them unverified. Pinning them needs a hash check, which cargo-packager does not do: decide
  before the first public release.
- **Action.** `softprops/action-gh-release@v3.0.3` is pinned by its exact tag, not by a commit
  SHA. Check the release notes before bumping it. Only the release job has `contents: write`.
- **Not produced.** RPM (cargo-packager has no rpm format) and an Intel (x86_64) macOS build.
- **Linux.** `APPIMAGE_EXTRACT_AND_RUN=1` lets the AppImage tools run without FUSE, which
  Ubuntu 24.04 does not install by default.

Not verified: nothing here has been run, on any runner. Only CI can check the install of
cargo-packager, the output names in the table, the signing and notarisation, the upload, and the
draft release. The first `v*` tag should be a throw-away one on a fork.

## Licence

There is no LICENSE file in the repository, although `Cargo.toml` declares Apache-2.0.
`licenseFile` and `copyright` are therefore omitted from `packager.json`. Adding the licence
file and these keys is a decision for Em.

## Icons (placeholder)

There is no logo yet. `icons/` is a placeholder: a rounded square in the Lattice accent
colour (`bg_accent_rest` of the dark theme) with a white letter L. The final logo is a design
decision for Em. To replace it, provide the new PNG sizes and `icon.ico`/`icon.icns`, keeping
the same file names so `packager.json` does not change. The tests check that each PNG's size
matches its file name and that the `.icns` and `.ico` headers are valid.

To regenerate the placeholder (output is byte-identical on every run):

```sh
python3 -I packaging/tools/make_icons.py
```
