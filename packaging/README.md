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

Run cargo-packager from the repository root: the paths in `packager.json` (`target/release`,
`target/packages`, `packaging/...`) are relative to it.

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
2. From the repository root, run `cargo packager` with this configuration. Before packaging,
   the `beforePackagingCommand` builds the release binary with
   `tools/cargo build --release -p app --locked` (machine-wide build lock, see `AGENTS.md`).
   CI will use plain `cargo` instead, which is the same build without the lock.
3. Packages are written to `target/packages/`.

Linux formats: `deb`, `appimage`, `pacman`. These were not run: cargo-packager and the
installers have not been built or installed on the development machine.

- `rpm` is not supported by cargo-packager (its formats are app, dmg, wix, nsis, deb,
  appimage, pacman). It is tracked as a follow-up.
- Windows (NSIS/WiX) and macOS (app/dmg) sections are not written yet: they belong to
  tasks 7.8b and 7.8c.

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
