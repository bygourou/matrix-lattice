# Packaging

Installers and packages for Lattice, built with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager).

`.github/workflows/release.yml` builds them: on a tag `v*` all three platforms (D38, from 1.0.1), and by
hand the platform the `platforms` input picks (or `all`). Nothing is published except a draft GitHub release.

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
- Windows (NSIS/WiX) is described in the Windows section below, and macOS (app/dmg) in the macOS section.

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

### Unsigned installer (D39)

The Windows installers are not code-signed in v1 (no certificate). On the first run Windows
SmartScreen shows "Windows protected your PC". The user clicks **More info**, then **Run anyway**.
The release notes say the same.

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
- The audio-input, camera and location entitlements (`com.apple.security.device.audio-input`,
  `com.apple.security.device.camera`, `com.apple.security.personal-information.location`) are in the
  file. The usage strings (`NSMicrophoneUsageDescription`, `NSCameraUsageDescription`,
  `NSLocationWhenInUseUsageDescription`, `NSLocationUsageDescription`) are **not** in `packager.json`
  yet: macOS stops the app when it asks for one of these without its string.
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
  (a warning, not an error). The DMG itself is not notarised. The release workflow passes the Apple ID
  trio only: the API-key variables are not wired (see Release).

The release workflow passes the secrets with the names above (`APPLE_SIGNING_IDENTITY` for the
identity), only on a tag and only when they are set. Without them the build is unsigned and still
succeeds.

Not verified: nothing here has been run on macOS. The development machine is Linux. A macOS CI
run must check: the `.app` and `.dmg` are written to `target/packages/`; `codesign --verify
--deep --strict --verbose=2 Lattice.app` and `spctl --assess --type execute -vv Lattice.app`
pass on a signed build; `xcrun stapler validate` passes after notarisation; the `matrix:` and
`io.github.bygourou.lattice:` links open the app; the `Info.plist` has `LSMinimumSystemVersion`
13.0 and the URL types.

## Release bundles: GStreamer (D28, D36) and updater (D29)

End users install nothing, so the Windows and macOS bundles carry the GStreamer runtime that the
video player (`playbin`) needs. Opus needs no bundle: `opusic-sys` builds libopus from source
(`bundled` feature, needs `cmake` at build time); audio is WASAPI / CoreAudio. `packager.json`
stays the base config (no updater, no GStreamer); each release job merges an overlay into the
runner's copy of it, never committed:

| File | What it is |
|---|---|
| `gstreamer.json` | GStreamer version (1.28.9, the latest stable on 2026-11-23) and the sha256 of each official installer, copied from the `.sha256sum` files on gstreamer.freedesktop.org. |
| `overlay/{linux,windows,macos}.json` | All three turn `beforePackagingCommand` off (the workflow builds the binary itself, with `--features updater`, in a step without secrets); Windows adds `resources`; macOS `frameworks` + `binariesDir`. `{{ROOT}}` = absolute path of `packaging/`. |
| `tools/apply_overlay.py` | Merges an overlay into `packager.json` in place (runner only). |
| `tools/install_gstreamer.py` | Downloads the pinned installer(s), refuses on a sha256 mismatch, installs, exports `PKG_CONFIG_PATH` and `PATH`. |
| `tools/stage_gstreamer.py` | Copies the allowed part of the installed runtime (`plugins` in `gstreamer.json`: core, base, good, parsers, OS decoders; no libav/ugly/x264/openh264, D36) to `packaging/stage/gstreamer` (ignored by git, see Gaps). |
| `tools/check_bundle.py` | After packaging: fails if the installer/app lacks the runtime or carries a forbidden plugin/codec library. |

- **Windows.** The allowed runtime (the allowed `lib/gstreamer-1.0/*.dll`, `gst-plugin-scanner.exe`, and of `bin/*.dll` only the import closure of the exe, the scanner and those plugins, minus the denied codec libraries; staged after the build so the exe's imports are known)
  goes next to the exe through `resources` (NSIS and WiX place resources in the install root):
  DLLs in the root, plugins in `lib/gstreamer-1.0`, scanner in `libexec/gstreamer-1.0`. GLib takes the
  folder of `gstreamer-1.0-0.dll` (the MSVC build has no `lib` prefix) as the prefix unless it is named `bin`
  or `lib`, so the plugins are found without an environment variable. `check_bundle.py windows` lists the
  NSIS setup with `7z` and unpacks the `.msi` with `msiexec /a` (7z shows only cabinet ids there).
- **macOS.** The official `.pkg` (runtime + devel, universal) installs
  `/Library/Frameworks/GStreamer.framework`; the build links against it (`PKG_CONFIG_PATH`). Its install
  names are absolute, so `stage_gstreamer.py macos` copies `lib` and `libexec`, rewrites every install name to
  `@rpath/GStreamer.framework/Versions/1.0/...` (keeping in `lib` only the dylibs that the binary, the scanner and the kept plugins load, by `otool -L` closure), adds `@executable_path/../Frameworks` to a **copy** of the
  binary (`stage/bin/lattice`, taken through `binariesDir`; `beforePackagingCommand` is `null` so
  cargo-packager does not rebuild), and ad-hoc signs the touched files. `macos.frameworks` copies
  the staged framework to `Contents/Frameworks`. `check_bundle.py macos` fails if the binary still links
  `/Library/Frameworks/...`, and runs `codesign --verify --deep --strict` when the build is signed.
- **Linux.** AppImage, deb and pacman are packaged from one binary built with `updater`. Only the AppImage
  updates itself: `platform::updater::availability` allows Linux only when `APPIMAGE` (set by the AppImage
  runtime, not by a package install) is non-empty, so deb and pacman answer `DistroPackage`; Flatpak and Snap
  answer first (`FLATPAK_ID`, `SNAP`). The Flatpak builds without the feature.

Not verified (nothing here ran on Windows or macOS; the Linux machine ran only `py_compile`, the overlay
merge and the file tests):

- an absolute path in `macos.frameworks`. Windows `resources` are directories, not globs: with globs the
  first CI run (2026-12-24) built an installer without the DLLs, while the same config packaged on Linux had
  them. A directory `src` with a `target` copies its files flat into the target (checked with cargo-packager
  0.11.8 and makensis on Linux, 2026-12-24). `check_bundle.py` lists the installer's entries when one is missing;
- the silent switches of the Windows installer (`/quiet /norestart`; since 1.28 it is a single `.exe` and
  the docs still describe `.msi`), and its install directory `C:\gstreamer\1.0\msvc_x86_64`
  (`gstreamer.json` `root`);
- that the framework relocation works at run time (GStreamer finding `lib/gstreamer-1.0` from the
  framework location); if not, set `GST_PLUGIN_SYSTEM_PATH_1_0` from the app at start;
- that cargo-packager signs the nested dylibs of `GStreamer.framework` with the hardened runtime
  (notarisation fails otherwise: sign them with `codesign --options runtime` before packaging);
- installer size: no plugin allow-list yet (the full runtime is large); `gstreamer-*-bad` plugins with
  patent-encumbered codecs come with the official build: a licensing point for Em;
- Windows installers are **not code-signed** in v1 (D39: no certificate, no workflow step); the SmartScreen
  step for users is in the Windows section.

## Auto-update (D29; D36c reversed: v1.0.0 ships with it)

AppImage, Windows (NSIS) and macOS (arm64) releases check `latest.json` of the latest GitHub release and
install a newer signed package after the user clicks Restart to update. The Windows `.msi` (per machine) never
checks: its administrator manages it. The pieces:

| Piece | Where |
|---|---|
| Public key (base64 of the minisign `.pub`), baked in | repository **variable** `LATTICE_UPDATE_PUBKEY`, read by `option_env!` in `platform/src/updater.rs` |
| Manifest URL, baked in | `LATTICE_UPDATE_MANIFEST_URL` in the workflow env (`<repo>/releases/latest/download/latest.json`); the same URL is the built-in default |
| Overrides | `update_manifest_url` and `update_pubkey` in config.json win over both |
| Private key + password | repository **secrets** `CARGO_PACKAGER_SIGN_PRIVATE_KEY`, `CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD` |
| Signing | `tools/sign_packages.py` after packaging, tags only: AppImage, `*-setup.exe`, and `Lattice.app.tar.gz` (tarred from the `.app`) get a `.sig`; deb, pacman, msi, dmg are not signed |
| Manifest | `tools/make_update_manifest.py` in the `release` job, from the `.sig` files; attached with them to the draft release |

**Secrets scope.** The two secrets appear only in the env of the three "Sign the update package (tags only)"
steps (`if: github.ref_type == 'tag'`, and each value gated like `APPLE_SIGNING_IDENTITY`). Those steps run
`sign_packages.py`, which calls `cargo packager signer sign` per file; the key is never on a command line, and
error output is scrubbed of it. The signing step is separate from packaging on purpose: cargo-packager would
sign during packaging if it saw the variables, but then the build hook and the tools it downloads
(linuxdeploy, NSIS, WiX) would run with the key. The build (`cargo build`, all build scripts) and the
packaging steps have none. `crates/platform/tests/packaging.rs` checks this.

**Manifest format** (static `RemoteRelease` of cargo-packager-updater 0.2.3; `signature` is the `.sig` file as
written, base64 of the minisign file):

```json
{"version": "1.0.0", "notes": "...", "pub_date": "2026-12-01T10:00:00Z",
 "platforms": {
   "linux-x86_64":   {"url": ".../releases/download/v1.0.0/lattice_1.0.0_amd64.AppImage", "signature": "...", "format": "appimage"},
   "windows-x86_64": {"url": ".../lattice_1.0.0_x64-setup.exe", "signature": "...", "format": "nsis"},
   "macos-aarch64":  {"url": ".../Lattice.app.tar.gz", "signature": "...", "format": "app"}}}
```

`make_update_manifest.py --pubkey` fails the release when a `.sig` was not made by the key the binaries carry
(compares minisign key ids), when a platform has no package or signature, or when GitHub would rename an asset.
The tag jobs also fail early when `LATTICE_UPDATE_PUBKEY` is empty or not a minisign key.

**Local check without GitHub:** `packaging/tools/local_update_e2e.sh` (throw-away key, loopback server, the real
check, download, verify and install, then a tampered payload that must be refused).

**Only a real tagged release can show:** that the secrets and the variable are wired, that cargo-packager
0.11.8 accepts `beforePackagingCommand: null` on Linux and Windows (macOS already relies on it), that
`cargo packager signer sign` works on the three runners, that the asset names match the manifest, that the
AppImage runtime sets `APPIMAGE`, and that each installer replaces itself (AppImage in place; NSIS passive
install; `.app` swap). The download works only once the repository is public.

**MSI installs never self-update.** The WiX `.msi` is per machine and the updater installs the per-user NSIS
setup, so an MSI install that updated itself would end up with a second, per-user copy. The MSI therefore
creates the folder `installed-by-msi` next to `lattice.exe` (`packaging/wix/machine-install.wxs`, added to the
`wix` section by `fragmentPaths` and `componentRefs` in `overlay/windows.json`: an absolute path, because a
relative one reaches candle as `\\?\D:\...`, which candle rejects). The installer owns it, so the uninstall removes it, and
it exists only in a per-machine install, wherever the administrator put the folder. `platform::updater::availability`
answers `MachineInstall` when it finds it, and then no check runs. The NSIS setup never creates it. Not checked
(nothing here ran on Windows): that WiX 3 (cargo-packager 0.11.8) accepts the fragment (a `CreateFolder`
component with no source file); that the folder goes with the uninstall; that an upgrade keeps it; and that the
marker is found when the app runs from the MSI folder. The Help tab does not show the "managed by your
administrator" text yet: the Updates section is hidden when the host has no updates, so it needs a UI change.

## Release (GitHub workflow)

`.github/workflows/release.yml` builds all three platforms on a tag `v*` (D38, from 1.0.1). By hand with
`workflow_dispatch` it builds only, no release: the `platforms` input picks `linux` (default), `windows`,
`macos` or `all` (pick one to save CI minutes), and the macOS build is unsigned on a branch (see below). A tag
then creates a **draft** GitHub release with all of them attached: publish it by hand after a
check.

| Job | Runner | Formats (`--formats`) | Artifacts |
|---|---|---|---|
| `linux` | `ubuntu-24.04` | `deb,appimage,pacman` | `*.deb`, `*.AppImage` (+ `.sig`), `*.tar.gz` (pacman) |
| `windows` | `windows-latest` | `nsis,wix` | `*-setup.exe` (+ `.sig`), `*.msi` |
| `macos` | `macos-15` | `app,dmg` | `*.dmg`, `*.app.tar.gz` (+ `.sig`) |

The `release` job adds `latest.json` (see Auto-update).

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

- **Tag and version.** Each job fails before the install if the tag is not `v` + the `version` of
  `packager.json`.
- **cargo-packager** is pinned by one workflow variable, `CARGO_PACKAGER_VERSION` (`0.11.8`), used
  by the install steps and the cache keys. To bump it, change that one line.
- **Configuration.** Every job packages with `cargo packager -c packaging/packager.json`, the same
  command as locally. The build hook is plain cargo, so there is no generated configuration. The
  only edit is on macOS, on a tag: the signing identity from the secret is written into the
  runner's copy of `packager.json`, which is never committed.
- **Secrets** (macOS job only, tags only; the update-signing secrets are under Auto-update): `APPLE_SIGNING_IDENTITY`, `APPLE_CERTIFICATE`,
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

## Flatpak

Flatpak manifest, desktop entry and AppStream metadata in `flatpak/`. The manifest builds
Lattice from the repository source, on the `org.freedesktop.Platform` 24.08 runtime, so users
install nothing else.

| Path | What it is |
|---|---|
| `flatpak/io.github.bygourou.lattice.json` | flatpak-builder manifest (app ID, runtime, build, finish-args). |
| `flatpak/io.github.bygourou.lattice.desktop` | Desktop entry, installed as `<APP_ID>.desktop`. |
| `flatpak/io.github.bygourou.lattice.metainfo.xml` | AppStream metadata, installed as `<APP_ID>.metainfo.xml`. |
| `flatpak/cargo-sources.json` | Generated, **not committed** (see Build). |

**Not built yet.** flatpak-builder is not installed on the development machine and the manifest
has never been built. Checked here: the manifest parses as JSON (`python3 -I -m json.tool`),
`desktop-file-validate` passes, `appstreamcli validate --no-net` reports the two warnings listed
under Gaps. The tests `flatpak_*` in `crates/platform/tests/packaging.rs` check the identity, the
command, the desktop schemes and the finish-args against `brand` and `packager.json`.

### Build

1. Generate the crate list from the lock file. The generator is in flatpak-builder-tools, not in
   this repository: `python3 flatpak-cargo-generator.py Cargo.lock -o packaging/flatpak/cargo-sources.json`.
   Run it again whenever `Cargo.lock` changes.
2. From the repository root: `flatpak-builder --user --install --force-clean build-dir packaging/flatpak/io.github.bygourou.lattice.json`.
   The `dir` source is `../..` from the manifest, so the repository root is the source.
3. Run it: `flatpak run io.github.bygourou.lattice`.

The source copy skips `.git`, `target` and `reference` (the element-web checkout, not needed).

### Build environment (manifest `build-options`)

- **Rust.** The `rust-stable` SDK extension is put first on `PATH` (`append-path`). rustup is not
  in the SDK, so `rust-toolchain.toml` (channel `1.99.0`) is not read in the build. The extension
  must ship a Rust of at least `rust-version` = `1.99` (`Cargo.toml`). Not checked: the extension's
  version for 24.08 at build time.
- **Offline build.** `CARGO_HOME=/run/build/lattice/cargo` is where the generated sources and their
  cargo configuration are placed (the generator's default `cargo` directory). `CARGO_NET_OFFLINE=true`
  keeps cargo from reaching the network. Not verified until the first build.
- **sccache.** `.cargo/config.toml` sets `build.rustc-wrapper = "sccache"` (D13), and the SDK has
  no sccache. The environment variable `RUSTC_WRAPPER` takes precedence over that config key, and
  an empty value means no wrapper: `RUSTC_WRAPPER=""`.
- **mold.** `.cargo/config.toml` adds `-fuse-ld=mold` to the `rustflags` of the two Linux targets, and
  the SDK has no mold. In cargo, a `CARGO_TARGET_<TRIPLE>_RUSTFLAGS` environment variable takes
  precedence over `target.<triple>.rustflags` in the config files, and an empty value gives no
  extra flags. The manifest sets both triples (x86_64 and aarch64), so it works on either host;
  only the matching one is used. This is cargo's precedence rule as known when the manifest was
  written, not checked by a build: if the link fails with `mold` not found, this is the first thing to check.
- **Features.** `cargo --offline build --release --locked -p app --no-default-features --features audio,video`.
  The app's default features are `tray`, `audio` and `video` (D28). `audio` and `video` are on.
  `tray` is off because its system libraries (gtk3, libayatana-appindicator, libxdo) are not in
  the runtime and the manifest does not build them yet (see Gaps). `updater` is off (D29).

### Runtime libraries and codecs

- GStreamer (core, base and good plugins) and opus are expected from `org.freedesktop.Platform`, and
  the build expects their headers from `org.freedesktop.Sdk`. Not verified: that the 24.08 runtime
  ships these plugins and libopus, and that the SDK has the `-devel` packages the `video` and `audio`
  features link against.
- H.264 and AAC playback needs the `org.freedesktop.Platform.codecs-extra` extension (24.08). The
  expectation is that Flathub provides it automatically for 24.08 apps. **Unverified**: not in the
  manifest. If playback of these codecs fails in the Flatpak, add the extension to the manifest.
- `notify-rust` and `keyring` use zbus (pure Rust), and `rfd` is built without its gtk3 feature. The
  windowing and GPU crates (winit, wgpu) need Wayland, xkbcommon, the Vulkan loader and GL: expected
  from the runtime, not verified.

### Finish-args

| Argument | Why |
|---|---|
| `--share=network` | Matrix homeservers, media, SSO and OIDC. |
| `--share=ipc` | Shared memory for the X11 and GL/Vulkan stacks (the usual default for graphical apps). |
| `--socket=wayland` | Window on Wayland. |
| `--socket=fallback-x11` | Window on X11, only when Wayland is not there. |
| `--device=dri` | GPU for wgpu (Vulkan and GL). |
| `--socket=pulseaudio` | Microphone (voice messages) and speakers. cpal uses ALSA, which reaches PipeWire or PulseAudio through the socket (the ALSA plugin of the runtime; not verified). |
| `--talk-name=org.freedesktop.Notifications` | Desktop notifications (`notify-rust`, zbus). |
| `--talk-name=org.freedesktop.secrets` | Keyring: the Secret Service stores the session and the store keys (`keyring`, `platform/secrets`). Gap: see below. |
| `--system-talk-name=org.freedesktop.GeoClue2` | Device position (M5a) talks to GeoClue on the system bus directly. Gap: see below. |
| `--filesystem=xdg-download` | Saves go to the Downloads folder. Other folders are picked through the file chooser portal. |

Not granted: the session or system bus as a whole, the home directory, the host, `org.kde.StatusNotifierWatcher`
(the tray is off; add it with the tray modules).

### Portals

- **File chooser.** `rfd` 0.17 is used with its default features, `xdg-portal` and `wayland`, and
  without `gtk3`. Its file dialogs go through `org.freedesktop.portal.FileChooser`, which needs no
  finish-arg, and the gtk3 libraries are not needed.
- **Links.** `open` (`platform/src/open.rs`, `SystemOpener`) runs `xdg-open`, then `gio open`. Whether
  these reach the `OpenURI` portal inside the sandbox is **not verified**. If links do not open, the fix
  is in `platform/src/open.rs` (call the portal directly), not in the manifest.
- **Notifications.** Through `org.freedesktop.Notifications` (a talk-name, not a portal). The
  `org.freedesktop.portal.Notification` portal is the alternative; not used.

### Gaps

- **Tray off.** The tray needs gtk3, libayatana-appindicator (with ayatana-ido, libindicator,
  libdbusmenu-gtk3) and libxdo, built as modules. Their release URLs and sha256 could not be checked
  offline, so no module was invented. The app then quits when its window closes (see `crates/app/Cargo.toml`).
  To enable the tray: add the modules (with real URLs and sha256), remove `--no-default-features`
  from the build command and add `--talk-name=org.kde.StatusNotifierWatcher`.
- **Window app ID.** Fixed: `ui::app::run` passes `iced::Settings { id: brand::APP_ID }`, which iced
  hands to winit as the Wayland `app_id` and X11 class, and both desktop entries carry
  `StartupWMClass=<APP_ID>`. Checked by the test only for the desktop entries; the window class
  itself is not verified on a real session.
- **Secret Service.** `org.freedesktop.secrets` is a broad permission. The portal alternative,
  `org.freedesktop.portal.Secret`, only returns a per-app master secret, not a keyring API, so it would
  need changes in `platform/src/secrets`. Not done.
- **Location.** `org.freedesktop.GeoClue2` is granted for M5a, which talks to GeoClue directly. The
  `org.freedesktop.portal.Location` portal is the proper route; it needs code changes. Not done.
- **Autostart.** `auto-launch` writes XDG autostart files under `~/.config`, which is the sandbox's own
  config directory inside Flatpak, so the host does not see them. The `Background` portal is the fix. Not done.
- **Spellcheck.** `platform/src/spellcheck/linux.rs` searches the host's `/usr/share/hunspell` and
  similar. The runtime may not have dictionaries; the user's data directory is still searched. Not verified.
- **Metainfo.** No screenshots (Flathub requires them). No `url homepage`: the repository has no git
  remote, and `brand::APP_URL` (`https://github.com/bygourou/matrix-lattice`) can be used once Em
  confirms it. No `developer` element: no name was chosen. `appstreamcli validate --no-net` reports
  `url-homepage-missing` and `developer-info-missing` (exit status 3 because of these two warnings).
- **`cargo-sources.json`** is not in `.gitignore`. Adding it is outside this change.

### Licence

`project_license` in the metainfo is `AGPL-3.0-or-later`: the `license` of the workspace
`Cargo.toml`, and D25 in `docs/decisions.md`. Em must confirm it. `metadata_license` is `CC0-1.0`
(the AppStream metadata). The repository still has no LICENSE file (see the Licence section above).

## Licence

There is no LICENSE file in the repository, although `Cargo.toml` and D25 declare
AGPL-3.0-or-later. `licenseFile` and `copyright` are therefore omitted from `packager.json`. Adding
the licence file and these keys is a decision for Em.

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
