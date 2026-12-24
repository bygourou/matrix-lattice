//! Checks that `packaging/packager.json` matches the product identity (`brand`), the
//! workspace version and the icons on disk. cargo-packager itself is not run here.

use std::path::{Component, Path, PathBuf};

use serde_json::Value;

/// Repository root: `crates/platform` -> `../..`.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The directory the paths in `packager.json` are relative to. cargo-packager uses the directory
/// of the `-c` file as its working directory, and the workflow passes `packaging/packager.json`.
fn packaging_dir() -> PathBuf {
    repo_root().join("packaging")
}

/// Resolves `.` and `..` lexically: `target/release` may not exist yet.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn config_text() -> String {
    let path = repo_root().join("packaging/packager.json");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn config() -> Value {
    serde_json::from_str(&config_text())
        .unwrap_or_else(|e| panic!("packaging/packager.json is not valid JSON: {e}"))
}

fn strings<'a>(value: &'a Value, key: &str) -> Vec<&'a str> {
    value[key]
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

#[test]
fn packager_json_is_valid_json() {
    let value = config();
    assert!(value.is_object(), "top level must be a JSON object");
    assert!(value["$schema"].is_string(), "$schema must be set");
}

#[test]
fn identity_matches_brand() {
    let value = config();
    assert_eq!(value["productName"], brand::APP_NAME);
    assert_eq!(value["identifier"], brand::APP_ID);
}

#[test]
fn deep_link_schemes_include_matrix_app_and_oidc() {
    let value = config();
    let schemes: Vec<&str> = value["deepLinkProtocols"]
        .as_array()
        .expect("deepLinkProtocols is an array")
        .iter()
        .flat_map(|protocol| strings(protocol, "schemes"))
        .collect();
    for required in ["matrix", brand::APP_SCHEME, brand::APP_ID] {
        assert!(
            schemes.contains(&required),
            "missing {required} scheme: {schemes:?}"
        );
    }
    // Each scheme becomes a registry key name under Software\Classes: no separators.
    for scheme in &schemes {
        assert!(
            !scheme.contains(['\\', '/', ':', ' ']),
            "scheme cannot be a registry key name: {scheme}"
        );
    }
}

#[test]
fn no_element_branding() {
    let text = config_text();
    assert!(
        !text.contains("io.element"),
        "io.element id found in packager.json"
    );
    assert!(
        !text.contains("Element"),
        "\"Element\" branding found in packager.json"
    );
}

#[test]
fn version_matches_workspace() {
    let value = config();
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn referenced_icons_exist() {
    let value = config();
    let icons = strings(&value, "icons");
    assert!(!icons.is_empty(), "icons list is empty");
    for icon in icons {
        let path = packaging_dir().join(icon);
        assert!(path.is_file(), "icon missing: {}", path.display());
    }
}

/// Name of the `[[bin]]` target in `crates/app/Cargo.toml` (read as text).
fn app_bin_name() -> String {
    let path = repo_root().join("crates/app/Cargo.toml");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let mut in_bin = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_bin = line == "[[bin]]";
        } else if in_bin && let Some(rest) = line.strip_prefix("name") {
            let name = rest.trim_start().trim_start_matches('=').trim();
            return name.trim_matches('"').to_owned();
        }
    }
    panic!("no [[bin]] name in crates/app/Cargo.toml");
}

#[test]
fn binary_path_matches_app_bin() {
    let value = config();
    let bins = value["binaries"].as_array().expect("binaries is an array");
    let main = bins
        .iter()
        .find(|b| b["main"] == true)
        .expect("one binary has main: true");
    assert_eq!(main["path"], app_bin_name());
    let bin_dir = value["binariesDir"]
        .as_str()
        .expect("binariesDir is a string");
    assert_eq!(
        normalize(&packaging_dir().join(bin_dir)),
        normalize(&repo_root().join("target/release")),
        "binariesDir does not point to target/release from packaging/"
    );
}

#[test]
fn before_packaging_builds_app_package() {
    let value = config();
    let cmd = value["beforePackagingCommand"]
        .as_str()
        .expect("beforePackagingCommand is a string");
    assert!(
        cmd.contains("-p app"),
        "build command does not build app: {cmd}"
    );
    assert!(
        !cmd.contains("tools/cargo"),
        "packaging must use plain cargo, not tools/cargo: {cmd}"
    );
}

#[test]
fn path_keys_are_relative_to_packaging_dir() {
    let value = config();
    let mut files: Vec<&str> = strings(&value, "icons");
    files.push(
        value["nsis"]["installerIcon"]
            .as_str()
            .expect("nsis.installerIcon is set"),
    );
    files.push(
        value["deb"]["desktopTemplate"]
            .as_str()
            .expect("deb.desktopTemplate is set"),
    );
    files.push(
        value["macos"]["entitlements"]
            .as_str()
            .expect("macos.entitlements is set"),
    );
    files.push(
        value["macos"]["infoPlistPath"]
            .as_str()
            .expect("macos.infoPlistPath is set"),
    );
    for rel in files {
        // A path that starts with packaging/ would only resolve from the repository root.
        assert!(
            !rel.starts_with("packaging/"),
            "{rel} must be relative to packaging/"
        );
        assert!(
            packaging_dir().join(rel).is_file(),
            "{rel} does not exist relative to packaging/"
        );
    }
    let out_dir = value["outDir"].as_str().expect("outDir is a string");
    assert_eq!(
        normalize(&packaging_dir().join(out_dir)),
        normalize(&repo_root().join("target/packages")),
        "outDir does not point to target/packages from packaging/"
    );
}

#[test]
fn desktop_template_keeps_placeholders() {
    let value = config();
    let rel = value["deb"]["desktopTemplate"]
        .as_str()
        .expect("deb.desktopTemplate is set");
    let path = packaging_dir().join(rel);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    assert!(
        text.contains("{{#if mime_type}}"),
        "mime_type block missing"
    );
    assert!(
        text.contains("Exec={{exec}} {{exec_arg}}"),
        "Exec line changed"
    );
    assert!(
        text.contains("Categories=Network;InstantMessaging;"),
        "fixed Categories missing"
    );
}

#[test]
fn icon_files_have_valid_headers() {
    let dir = repo_root().join("packaging/icons");
    for size in [16u32, 32, 48, 64, 128, 256, 512] {
        let path = dir.join(format!("{size}x{size}.png"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        assert_eq!(
            &bytes[..8],
            b"\x89PNG\r\n\x1a\n",
            "{} is not PNG",
            path.display()
        );
        // IHDR: width and height are big-endian u32 at offsets 16 and 20.
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        assert_eq!(
            (w, h),
            (size, size),
            "{} has the wrong size",
            path.display()
        );
    }
    let icns = std::fs::read(dir.join("icon.icns")).expect("icon.icns exists");
    assert_eq!(&icns[..4], b"icns", "icon.icns header");
    let ico = std::fs::read(dir.join("icon.ico")).expect("icon.ico exists");
    assert_eq!(&ico[..4], &[0, 0, 1, 0], "icon.ico header");
}

#[test]
fn windows_sections_present_and_valid() {
    let value = config();
    let nsis = &value["nsis"];
    assert!(nsis.is_object(), "nsis must be an object");
    assert!(
        matches!(
            nsis["installMode"].as_str(),
            Some("currentUser" | "perMachine" | "both")
        ),
        "nsis.installMode is not an NSIS install mode: {}",
        nsis["installMode"]
    );
    assert!(
        nsis["languages"]
            .as_array()
            .is_some_and(|items| !items.is_empty()),
        "nsis.languages must be a non-empty array"
    );
    let icon = nsis["installerIcon"]
        .as_str()
        .expect("nsis.installerIcon is set");
    assert!(
        packaging_dir().join(icon).is_file(),
        "installer icon missing: {icon}"
    );
    let wix = &value["wix"];
    assert!(wix.is_object(), "wix must be an object");
    assert!(
        wix["languages"]
            .as_array()
            .is_some_and(|items| !items.is_empty()),
        "wix.languages must be a non-empty array"
    );
}

/// WiX UpgradeCode. cargo-packager derives it from the binary name (`lattice`), and the config
/// has no key for it. It must never change: a new value installs next to the old version.
const WIX_UPGRADE_CODE: &str = "646f6c76-0334-52cd-86b9-4ffa0c5c828c";

fn is_guid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8usize, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[test]
fn wix_upgrade_code_is_a_guid_and_stable() {
    assert!(is_guid(WIX_UPGRADE_CODE), "not a GUID: {WIX_UPGRADE_CODE}");
    // The pinned value is also written in the README: changing one without the other fails.
    let readme_path = repo_root().join("packaging/README.md");
    let readme = std::fs::read_to_string(&readme_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", readme_path.display()));
    assert!(
        readme.contains(WIX_UPGRADE_CODE),
        "README does not document the pinned UpgradeCode"
    );
    assert!(
        config()["wix"]["upgradeCode"].is_null(),
        "wix.upgradeCode is not a cargo-packager key: the code is derived from the binary name"
    );
    assert_eq!(
        app_bin_name(),
        "lattice",
        "the derived UpgradeCode depends on this name"
    );
}

/// Text of `packaging/<rel>`.
/// The release workflow, installed at `.github/workflows/release.yml`.
fn release_workflow_text() -> String {
    let path = repo_root().join(".github/workflows/release.yml");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn packaging_text(rel: &str) -> String {
    let path = repo_root().join("packaging").join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// True for `MAJOR.MINOR` or `MAJOR.MINOR.PATCH` made of ASCII digits only.
fn is_numeric_version(text: &str, parts: usize) -> bool {
    let groups: Vec<&str> = text.split('.').collect();
    groups.len() == parts
        && groups
            .iter()
            .all(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit()))
}

#[test]
fn macos_sections_present_and_valid() {
    let value = config();
    let macos = value["macos"].as_object().expect("macos is an object");
    let min = macos["minimumSystemVersion"]
        .as_str()
        .expect("macos.minimumSystemVersion is a string");
    assert!(
        is_numeric_version(min, 2),
        "minimumSystemVersion is not MAJOR.MINOR: {min}"
    );
    let entitlements = macos["entitlements"]
        .as_str()
        .expect("macos.entitlements is a string");
    assert!(
        packaging_dir().join(entitlements).is_file(),
        "entitlements file missing: {entitlements}"
    );
    // The identity is not committed: the release workflow injects it, so the dev build stays unsigned.
    assert!(
        !macos.contains_key("signingIdentity"),
        "macos.signingIdentity must come from the release workflow, not from packager.json"
    );
    assert!(value["dmg"].is_object(), "dmg section missing");
}

#[test]
fn macos_bundle_identity_matches_brand() {
    let value = config();
    // cargo-packager takes the bundle identifier from the top-level `identifier`: no macOS key.
    assert!(
        value["macos"].get("identifier").is_none(),
        "macos.identifier must not be set"
    );
    assert_eq!(value["identifier"], brand::APP_ID);
    assert_eq!(value["productName"], brand::APP_NAME);
}

#[test]
fn entitlements_plist_is_wellformed_and_minimal() {
    let text = packaging_text("macos/entitlements.plist");
    assert!(
        text.starts_with("<?xml"),
        "entitlements.plist must start with the XML declaration"
    );
    assert!(
        text.contains("<plist version=\"1.0\">") && text.trim_end().ends_with("</plist>"),
        "entitlements.plist root element missing"
    );
    assert!(
        !text.contains("<!--"),
        "entitlements.plist must not contain comments"
    );
    for key in [
        "com.apple.security.cs.allow-jit",
        "com.apple.security.cs.allow-unsigned-executable-memory",
        "com.apple.security.cs.disable-library-validation",
    ] {
        assert!(
            !text.contains(key),
            "{key} is an Electron entitlement, not needed here"
        );
    }
    // Only the keys listed here: a new entitlement needs a review (see packaging/README.md).
    let keys: Vec<&str> = text
        .split("<key>")
        .skip(1)
        .filter_map(|s| s.split("</key>").next())
        .collect();
    assert_eq!(
        keys,
        [
            "com.apple.security.network.client",
            "com.apple.security.device.audio-input",
            "com.apple.security.device.camera",
            "com.apple.security.personal-information.location",
        ]
    );
}

#[test]
fn release_workflow_triggers_on_tags_and_pins_packager() {
    let text = release_workflow_text();
    assert!(
        text.contains("tags:"),
        "release workflow has no tag trigger"
    );
    assert!(
        text.contains("'v*'") || text.contains("\"v*\""),
        "tag pattern v* missing"
    );
    assert!(
        text.contains("workflow_dispatch:"),
        "workflow_dispatch trigger missing"
    );
    // The version is written once, in the workflow env; every install and cache key uses it.
    let pinned = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("CARGO_PACKAGER_VERSION:"))
        .map(|value| value.trim().trim_matches('"'))
        .expect("CARGO_PACKAGER_VERSION is not set in the workflow env");
    assert!(
        is_numeric_version(pinned, 3),
        "CARGO_PACKAGER_VERSION is not an exact MAJOR.MINOR.PATCH version: {pinned}"
    );
    let installs: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("cargo install cargo-packager"))
        .collect();
    assert_eq!(
        installs.len(),
        3,
        "one cargo-packager install per OS expected: {installs:?}"
    );
    for line in installs {
        assert!(
            line.contains("--locked --version $env:CARGO_PACKAGER_VERSION"),
            "cargo-packager install is not pinned through CARGO_PACKAGER_VERSION: {line}"
        );
    }
}

/// Text of each `run:` value in a workflow: the inline value, or the body of a block scalar
/// (`|` or `>`). The body is every following line indented more than the key. Handles `- run:`.
fn run_texts(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut runs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        let indent = lines[i].len() - trimmed.len();
        let (key_col, key) = match trimmed.strip_prefix("- ") {
            Some(rest) => (indent + 2, rest.trim_start()),
            None => (indent, trimmed),
        };
        i += 1;
        let Some(value) = key.strip_prefix("run:") else {
            continue;
        };
        let value = value.trim();
        if value.starts_with('|') || value.starts_with('>') {
            let mut body = String::new();
            while i < lines.len() {
                let next = lines[i];
                let next_indent = next.len() - next.trim_start().len();
                if !next.trim().is_empty() && next_indent <= key_col {
                    break;
                }
                body.push_str(next);
                body.push('\n');
                i += 1;
            }
            runs.push(body);
        } else if !value.is_empty() {
            runs.push(value.to_owned());
        }
    }
    runs
}

/// Lines of one job under `jobs:`. Job names are the keys at indent 2.
fn job_body(text: &str, job: &str) -> String {
    let mut body = String::new();
    let mut in_jobs = false;
    let mut inside = false;
    for line in text.lines() {
        if !line.is_empty() && !line.starts_with(' ') && !line.starts_with('#') {
            in_jobs = line == "jobs:";
            inside = false;
            continue;
        }
        if !in_jobs {
            continue;
        }
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if indent == 2 && !trimmed.starts_with('#') {
            inside = trimmed == format!("{job}:");
            continue;
        }
        if inside {
            body.push_str(line);
            body.push('\n');
        }
    }
    assert!(
        !body.is_empty(),
        "job {job} not found in the release workflow"
    );
    body
}

/// Lines of one step in a job body, from its `- name: <name>` line up to the next step.
fn step_body(body: &str, name: &str) -> String {
    let header = format!("      - name: {name}");
    let mut out = String::new();
    let mut inside = false;
    for line in body.lines() {
        if line.starts_with("      - ") {
            if inside {
                break;
            }
            inside = line == header;
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    assert!(!out.is_empty(), "step {name:?} not found");
    out
}

#[test]
fn release_workflow_run_blocks_never_expand_expressions() {
    let text = release_workflow_text();
    let runs = run_texts(&text);
    // The scanner is checked too: a broken parser would find nothing and pass silently.
    assert!(runs.len() >= 12, "only {} run blocks found", runs.len());
    for run in &runs {
        assert!(
            !run.contains("${{"),
            "expression inside a run block (a secret could be echoed): {run}"
        );
    }
}

#[test]
fn release_jobs_package_the_expected_formats() {
    let text = release_workflow_text();
    let expected = [
        ("linux", vec!["appimage", "deb", "pacman"]),
        ("windows", vec!["nsis", "wix"]),
        ("macos", vec!["app", "dmg"]),
    ];
    for (job, formats) in expected {
        let body = job_body(&text, job);
        let calls: Vec<&str> = body
            .lines()
            .filter(|line| line.contains("cargo packager "))
            .collect();
        assert_eq!(
            calls.len(),
            1,
            "{job}: one cargo packager call expected: {calls:?}"
        );
        let tokens: Vec<&str> = calls[0].split_whitespace().collect();
        let pos = tokens
            .iter()
            .position(|token| *token == "--formats")
            .unwrap_or_else(|| panic!("{job}: no --formats in {}", calls[0]));
        let mut got: Vec<&str> = tokens[pos + 1].split(',').collect();
        got.sort_unstable();
        assert_eq!(got, formats, "{job}: wrong package formats");
        assert!(
            tokens.contains(&"--release"),
            "{job}: cargo packager must use --release"
        );
    }
}

#[test]
fn release_jobs_upload_the_expected_outputs() {
    let text = release_workflow_text();
    let expected = [
        (
            "linux",
            vec![
                "target/packages/*.AppImage",
                "target/packages/*.AppImage.sig",
                "target/packages/*.deb",
                "target/packages/*.tar.gz",
            ],
        ),
        (
            "windows",
            vec![
                "target/packages/*-setup.exe",
                "target/packages/*-setup.exe.sig",
                "target/packages/*.msi",
            ],
        ),
        (
            "macos",
            vec![
                "target/packages/*.app.tar.gz",
                "target/packages/*.app.tar.gz.sig",
                "target/packages/*.dmg",
            ],
        ),
    ];
    for (job, globs) in expected {
        let body = job_body(&text, job);
        let mut got: Vec<&str> = body
            .split_whitespace()
            .filter(|token| token.starts_with("target/packages/*"))
            .collect();
        got.sort_unstable();
        assert_eq!(got, globs, "{job}: wrong upload globs");
    }
}

#[test]
fn release_macos_secrets_only_on_tags() {
    let text = release_workflow_text();
    let body = job_body(&text, "macos");
    let lines: Vec<&str> = body
        .lines()
        .filter(|line| line.contains("secrets."))
        .collect();
    assert!(
        !lines.is_empty(),
        "no macOS secret reference: the tag gate is untested"
    );
    for line in lines {
        assert!(
            line.contains("github.ref_type == 'tag' && secrets."),
            "macOS secret not gated on tags: {line}"
        );
    }
    let build = step_body(&body, BUILD_STEP);
    assert!(
        !build.contains("secrets."),
        "the release binary build must not see secrets:\n{build}"
    );
}

#[test]
fn release_workflow_never_uses_tools_cargo() {
    let text = release_workflow_text();
    assert!(
        !text.contains("tools/cargo"),
        "CI must use plain cargo, not tools/cargo"
    );
}

#[test]
fn release_workflow_packages_from_the_config_file() {
    let text = release_workflow_text();
    // No generated configuration: every packaging call reads the committed file.
    assert!(
        !text.contains("packager.ci.json"),
        "release workflow must not generate a packager.ci.json"
    );
    let calls: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("cargo packager"))
        .collect();
    assert_eq!(calls.len(), 3, "one cargo packager call per OS expected");
    for line in calls {
        assert!(
            line.contains("cargo packager -c packaging/packager.json --formats "),
            "cargo packager must use -c packaging/packager.json: {line}"
        );
    }
}

const FLATPAK_MANIFEST: &str = "flatpak/io.github.bygourou.lattice.json";
const FLATPAK_DESKTOP: &str = "flatpak/io.github.bygourou.lattice.desktop";
const FLATPAK_METAINFO: &str = "flatpak/io.github.bygourou.lattice.metainfo.xml";

/// The Flatpak manifest, parsed.
fn flatpak_manifest() -> Value {
    let text = packaging_text(FLATPAK_MANIFEST);
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("packaging/{FLATPAK_MANIFEST} is not valid JSON: {e}"))
}

/// Every build command of every module of the Flatpak manifest.
fn flatpak_build_commands(manifest: &Value) -> Vec<&str> {
    manifest["modules"]
        .as_array()
        .unwrap_or_else(|| panic!("modules is not an array"))
        .iter()
        .flat_map(|module| strings(module, "build-commands"))
        .collect()
}

/// Value of `key=` in the `[Desktop Entry]` group of a desktop file.
fn desktop_key<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
}

#[test]
fn flatpak_manifest_is_valid_json() {
    let value = flatpak_manifest();
    assert!(value.is_object(), "top level must be a JSON object");
    assert!(
        value["modules"]
            .as_array()
            .is_some_and(|modules| !modules.is_empty()),
        "modules must be a non-empty array"
    );
    // Cargo sources are generated (not committed): the manifest names the file, the tests do not
    // need it to exist.
    let sources: Vec<&str> = value["modules"]
        .as_array()
        .expect("modules is an array")
        .iter()
        .flat_map(|module| {
            module["sources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
        })
        .collect();
    assert!(
        sources.contains(&"cargo-sources.json"),
        "cargo-sources.json missing from the module sources: {sources:?}"
    );
}

#[test]
fn flatpak_app_id_matches_brand() {
    let value = flatpak_manifest();
    assert_eq!(value["app-id"], brand::APP_ID);
    assert_eq!(value["runtime"], "org.freedesktop.Platform");
    assert_eq!(value["sdk"], "org.freedesktop.Sdk");
    assert_eq!(value["runtime-version"], "24.08");
    assert!(
        strings(&value, "sdk-extensions").contains(&"org.freedesktop.Sdk.Extension.rust-stable"),
        "rust-stable SDK extension missing"
    );
}

#[test]
fn flatpak_command_matches_app_bin() {
    let value = flatpak_manifest();
    let bin = app_bin_name();
    assert_eq!(value["command"], bin.as_str());
    let commands = flatpak_build_commands(&value);
    let install = format!("/app/bin/{bin}");
    assert!(
        commands
            .iter()
            .any(|cmd| cmd.starts_with("install ") && cmd.ends_with(install.as_str())),
        "no build command installs the binary to {install}"
    );
    assert!(
        commands
            .iter()
            .any(|cmd| cmd.starts_with("cargo ") && cmd.contains("-p app")),
        "no cargo build of the app package: {commands:?}"
    );
}

#[test]
fn flatpak_builds_without_updater() {
    let value = flatpak_manifest();
    let commands = flatpak_build_commands(&value);
    let cargo: Vec<&str> = commands
        .iter()
        .copied()
        .filter(|cmd| cmd.starts_with("cargo "))
        .collect();
    assert_eq!(cargo.len(), 1, "one cargo build expected: {cargo:?}");
    let tokens: Vec<&str> = cargo[0].split_whitespace().collect();
    for required in ["--offline", "--release", "--locked"] {
        assert!(
            tokens.contains(&required),
            "{required} missing: {}",
            cargo[0]
        );
    }
    assert!(
        !tokens.contains(&"--all-features"),
        "--all-features would enable updater: {}",
        cargo[0]
    );
    assert!(
        tokens.iter().all(|token| !token.contains("updater")),
        "updater feature in the Flatpak build: {}",
        cargo[0]
    );
    // The tray is off until its libraries are added as modules (packaging/README.md, Flatpak).
    assert!(
        tokens.contains(&"--no-default-features"),
        "default features (tray) need modules the manifest does not build: {}",
        cargo[0]
    );
    let text = packaging_text(FLATPAK_MANIFEST);
    assert!(!text.contains("updater"), "manifest mentions updater");
}

#[test]
fn flatpak_desktop_and_metainfo_ids_match_brand() {
    let value = flatpak_manifest();
    let commands = flatpak_build_commands(&value);
    let installs = |dst: &str| commands.iter().any(|cmd| cmd.ends_with(dst));
    let desktop_dst = format!("/app/share/applications/{}.desktop", brand::APP_ID);
    let metainfo_dst = format!("/app/share/metainfo/{}.metainfo.xml", brand::APP_ID);
    assert!(
        installs(&desktop_dst),
        "desktop file not installed to {desktop_dst}"
    );
    assert!(
        installs(&metainfo_dst),
        "metainfo not installed to {metainfo_dst}"
    );
    for size in [16u32, 32, 48, 64, 128, 256, 512] {
        let src = format!("packaging/icons/{size}x{size}.png");
        let dst = format!(
            "/app/share/icons/hicolor/{size}x{size}/apps/{}.png",
            brand::APP_ID
        );
        assert!(
            commands
                .iter()
                .any(|cmd| cmd.contains(src.as_str()) && cmd.ends_with(dst.as_str())),
            "icon {src} not installed to {dst}"
        );
    }

    let desktop = packaging_text(FLATPAK_DESKTOP);
    assert_eq!(desktop_key(&desktop, "Icon"), Some(brand::APP_ID));
    assert_eq!(desktop_key(&desktop, "Name"), Some(brand::APP_NAME));
    let exec = format!("{} %U", app_bin_name());
    assert_eq!(desktop_key(&desktop, "Exec"), Some(exec.as_str()));

    let metainfo = packaging_text(FLATPAK_METAINFO);
    assert!(
        metainfo.contains(&format!("<id>{}</id>", brand::APP_ID)),
        "metainfo <id> does not match brand"
    );
    assert!(
        metainfo.contains(&format!("<name>{}</name>", brand::APP_NAME)),
        "metainfo <name> does not match brand"
    );
    assert!(
        metainfo.contains(&format!(
            "<launchable type=\"desktop-id\">{}.desktop</launchable>",
            brand::APP_ID
        )),
        "metainfo launchable does not name the desktop file"
    );
}

#[test]
fn flatpak_desktop_schemes_match_packager() {
    let desktop = packaging_text(FLATPAK_DESKTOP);
    let mime = desktop_key(&desktop, "MimeType").expect("MimeType is set");
    let mut from_desktop: Vec<&str> = mime
        .split(';')
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            entry
                .strip_prefix("x-scheme-handler/")
                .unwrap_or_else(|| panic!("MimeType entry is not a scheme handler: {entry}"))
        })
        .collect();
    from_desktop.sort_unstable();

    let value = config();
    let mut from_packager: Vec<&str> = value["deepLinkProtocols"]
        .as_array()
        .expect("deepLinkProtocols is an array")
        .iter()
        .flat_map(|protocol| strings(protocol, "schemes"))
        .collect();
    from_packager.sort_unstable();
    assert_eq!(
        from_desktop, from_packager,
        "Flatpak desktop MimeType and packager.json deepLinkProtocols differ"
    );
}

#[test]
fn flatpak_finish_args_include_portals_and_audio() {
    let value = flatpak_manifest();
    let args = strings(&value, "finish-args");
    for required in [
        "--share=network",
        "--socket=wayland",
        "--socket=fallback-x11",
        "--device=dri",
        "--socket=pulseaudio",
        "--talk-name=org.freedesktop.Notifications",
        "--talk-name=org.freedesktop.secrets",
        "--system-talk-name=org.freedesktop.GeoClue2",
        "--filesystem=xdg-download",
    ] {
        assert!(
            args.contains(&required),
            "missing finish-arg {required}: {args:?}"
        );
    }
    // Too broad for a sandbox: the whole session or system bus, the home directory, the host.
    for forbidden in [
        "--socket=session-bus",
        "--socket=system-bus",
        "--filesystem=home",
        "--filesystem=host",
    ] {
        assert!(
            !args.contains(&forbidden),
            "{forbidden} is too broad for Lattice: {args:?}"
        );
    }
    // The file chooser and OpenURI go through xdg-desktop-portal, which needs no permission.
    assert!(
        !args
            .iter()
            .any(|arg| arg.contains("org.freedesktop.portal")),
        "portals need no finish-arg: {args:?}"
    );
}

fn overlay(name: &str) -> Value {
    serde_json::from_str(&packaging_text(&format!("overlay/{name}.json")))
        .unwrap_or_else(|err| panic!("overlay/{name}.json is not JSON: {err}"))
}

/// The Linux, Windows and macOS jobs of the release workflow, with the step that builds the binary.
const BUILD_STEP: &str = "Build the release binary (updater feature)";

#[test]
fn release_bundles_build_with_the_updater_feature() {
    // D29 (D36c reversed): AppImage, Windows and macOS bundles enable `updater`; the base config
    // stays without it, so the default build and a distro build have no self-update.
    assert!(
        !config_text().contains("updater"),
        "packager.json must stay free of the updater feature (default and distro builds)"
    );
    let text = release_workflow_text();
    for job in ["linux", "windows", "macos"] {
        // Every job builds the binary in its own step, before and apart from the packaging step,
        // and the overlay turns the build hook off so that cargo-packager packages that binary.
        let build = step_body(&job_body(&text, job), BUILD_STEP);
        assert!(
            build.contains("cargo build --release -p app --locked --features updater"),
            "{job}: the release build must use --features updater:\n{build}"
        );
        assert!(
            overlay(job)["beforePackagingCommand"].is_null(),
            "{job} overlay must turn the build hook off (the workflow builds)"
        );
    }
    // The macOS binary is the relocated copy in packaging/stage.
    let mac = overlay("macos");
    assert!(
        mac["binariesDir"]
            .as_str()
            .is_some_and(|dir| dir.ends_with("/stage/bin"))
    );
    // The updater feature is not set anywhere else: not in the Flatpak, not in a hook.
    assert_eq!(
        text.matches("--features updater").count(),
        3,
        "exactly the three release builds enable the updater"
    );
    for name in ["linux", "windows", "macos"] {
        assert!(
            !serde_json::to_string(&overlay(name))
                .unwrap_or_default()
                .contains("updater"),
            "{name} overlay must not carry the feature (the build step does)"
        );
    }
}

#[test]
fn release_binaries_bake_in_the_update_key_and_manifest_url() {
    let text = release_workflow_text();
    // Workflow-level env: every build of the workflow carries the same two public values.
    let top_env: String = text
        .lines()
        .skip_while(|line| *line != "env:")
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        top_env.contains("LATTICE_UPDATE_PUBKEY: ${{ vars.LATTICE_UPDATE_PUBKEY }}"),
        "the public key must come from the repository variable:\n{top_env}"
    );
    let url = top_env
        .lines()
        .find_map(|line| line.trim().strip_prefix("LATTICE_UPDATE_MANIFEST_URL:"))
        .expect("LATTICE_UPDATE_MANIFEST_URL in the workflow env");
    assert!(
        url.trim()
            .ends_with("/releases/latest/download/latest.json"),
        "{url}"
    );
    // The two names are the option_env! names of platform::updater.
    let source = std::fs::read_to_string(repo_root().join("crates/platform/src/updater.rs"))
        .expect("updater.rs");
    for name in ["LATTICE_UPDATE_PUBKEY", "LATTICE_UPDATE_MANIFEST_URL"] {
        assert!(
            source.contains(&format!("option_env!(\"{name}\")")),
            "updater.rs does not read {name}"
        );
    }
    // The built-in default is the same URL on the project repository.
    assert!(
        source.contains("/releases/latest/download/latest.json"),
        "default manifest URL missing in updater.rs"
    );
    assert!(
        !top_env.contains("secrets."),
        "no secret in the workflow-level env"
    );
    // A tag build refuses a missing or malformed key before building.
    for job in ["linux", "windows", "macos"] {
        let check = step_body(
            &job_body(&text, job),
            "Check the update public key (tags only)",
        );
        assert!(
            check.contains("minisign_ids.py") && check.contains("refs/tags/v"),
            "{job}: {check}"
        );
    }
}

#[test]
fn release_signing_secrets_reach_only_the_signing_steps() {
    let text = release_workflow_text();
    let secrets = [
        "CARGO_PACKAGER_SIGN_PRIVATE_KEY",
        "CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD",
    ];
    // Nowhere but in a step's env: not at workflow or job level, never inside a run block.
    for line in text.lines() {
        if secrets
            .iter()
            .any(|name| line.contains(&format!("secrets.{name}")))
        {
            assert!(
                line.starts_with("          CARGO_PACKAGER_SIGN_PRIVATE_KEY")
                    && line.contains("github.ref_type == 'tag' && secrets."),
                "signing secret not a tag-gated step variable: {line}"
            );
        }
    }
    for job in ["linux", "windows", "macos"] {
        let body = job_body(&text, job);
        let sign = step_body(&body, "Sign the update package (tags only)");
        assert!(
            sign.contains("if: github.ref_type == 'tag'"),
            "{job}: signing step is not gated on tags:\n{sign}"
        );
        for name in secrets {
            assert!(
                sign.contains(&format!(
                    "{name}: ${{{{ github.ref_type == 'tag' && secrets.{name} || '' }}}}"
                )),
                "{job}: {name} missing or not gated"
            );
        }
        assert!(
            sign.contains("sign_packages.py"),
            "{job}: the step must run sign_packages.py"
        );
        // Every other step is free of the signing secrets: the build and the packaging tools
        // (linuxdeploy, NSIS, the Apple tools) never see the key.
        let signing_mentions = body.matches("secrets.CARGO_PACKAGER_SIGN").count();
        assert_eq!(
            signing_mentions, 2,
            "{job}: secrets outside the signing step"
        );
        // The signing step comes after the build and the packaging.
        let at = |needle: &str| {
            body.find(needle)
                .unwrap_or_else(|| panic!("{job}: {needle}"))
        };
        assert!(
            at(BUILD_STEP) < at("cargo packager "),
            "{job}: build after packaging"
        );
        assert!(
            at("cargo packager ") < at("Sign the update package"),
            "{job}: signs before packaging"
        );
        // Third-party code that runs before packaging gets nothing from `secrets.` of the key: the
        // build step is checked above; the cargo-packager install and the dependency install too.
        for step in [BUILD_STEP, "Install cargo-packager (pinned)"] {
            assert!(
                !step_body(&body, step).contains("secrets."),
                "{job}: {step} must not see secrets"
            );
        }
    }
    // The release job needs no signing secret: latest.json holds signatures, not keys.
    let release = job_body(&text, "release");
    assert!(
        !release.contains("SIGN_PRIVATE_KEY"),
        "the release job must not hold the signing key"
    );
}

#[test]
fn release_job_writes_and_attaches_the_update_manifest() {
    let text = release_workflow_text();
    let release = job_body(&text, "release");
    let step = step_body(&release, "Write the update manifest (latest.json)");
    for needle in [
        "make_update_manifest.py",
        "--pubkey \"$LATTICE_UPDATE_PUBKEY\"",
        "--out packages/latest.json",
        "--tag \"$TAG\"",
    ] {
        assert!(step.contains(needle), "{needle} missing:\n{step}");
    }
    // Runs before the release is created, in the folder that the release uploads.
    assert!(
        release
            .find("make_update_manifest.py")
            .unwrap_or(usize::MAX)
            < release.find("action-gh-release").expect("release action"),
        "latest.json must exist before the release is created"
    );
    assert!(release.contains("files: packages/*"));
    assert!(
        release.contains("actions/checkout"),
        "the release job needs the scripts"
    );
    // The signatures of the three jobs travel with the packages.
    for (job, sig) in [
        ("linux", "target/packages/*.AppImage.sig"),
        ("windows", "target/packages/*-setup.exe.sig"),
        ("macos", "target/packages/*.app.tar.gz.sig"),
    ] {
        assert!(
            job_body(&text, job).contains(sig),
            "{job} does not upload {sig}"
        );
    }
    assert!(
        job_body(&text, "macos").contains("target/packages/*.app.tar.gz\n"),
        "macOS must upload the tarred app that the updater installs"
    );
}

#[test]
fn update_packaging_tools_pass_their_own_tests() {
    // sign_packages.py, make_update_manifest.py and minisign_ids.py (needs python3, as the workflow).
    let test = packaging_dir().join("tools/test_update_manifest.py");
    let out = std::process::Command::new("python3")
        .arg("-I")
        .arg(&test)
        .output()
        .expect("python3 is needed to run packaging/tools/test_update_manifest.py");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn windows_overlay_bundles_the_gstreamer_runtime_next_to_the_exe() {
    let resources = overlay("windows")["resources"].clone();
    let targets: Vec<(&str, &str)> = resources
        .as_array()
        .expect("resources")
        .iter()
        .map(|r| {
            (
                r["src"].as_str().unwrap_or(""),
                r["target"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert!(
        targets
            .iter()
            .any(|(src, t)| src.ends_with("/stage/gstreamer/dll") && *t == ".")
    );
    assert!(
        targets
            .iter()
            .any(|(src, t)| src.ends_with("/stage/gstreamer/plugins") && *t == "lib/gstreamer-1.0")
    );
    for (src, _) in targets {
        assert!(src.starts_with("{{ROOT}}/stage/gstreamer/"), "{src}");
    }
}

#[test]
fn macos_overlay_bundles_the_gstreamer_framework() {
    let mac = overlay("macos");
    let frameworks = strings(&mac["macos"], "frameworks");
    assert_eq!(frameworks, ["{{ROOT}}/stage/gstreamer/GStreamer.framework"]);
}

#[test]
fn gstreamer_pins_are_complete_and_the_workflow_uses_the_scripts() {
    let pins: Value =
        serde_json::from_str(&packaging_text("gstreamer.json")).expect("gstreamer.json");
    assert!(is_numeric_version(
        pins["version"].as_str().unwrap_or(""),
        3
    ));
    let mut hashes = vec![pins["windows"]["sha256"].as_str().unwrap_or("").to_owned()];
    for installer in pins["macos"]["installers"]
        .as_array()
        .expect("macos installers")
    {
        hashes.push(installer["sha256"].as_str().unwrap_or("").to_owned());
    }
    for hash in hashes {
        assert!(
            hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()),
            "not a sha256: {hash}"
        );
    }
    let text = release_workflow_text();
    for script in [
        "install_gstreamer.py",
        "stage_gstreamer.py",
        "apply_overlay.py",
        "check_bundle.py",
    ] {
        assert!(text.contains(script), "release.yml never runs {script}");
        assert!(packaging_dir().join("tools").join(script).exists());
    }
    for job in ["windows", "macos"] {
        let body = job_body(&text, job);
        for script in [
            "install_gstreamer.py",
            "stage_gstreamer.py",
            "overlay/",
            "check_bundle.py",
        ] {
            assert!(body.contains(script), "{job} job does not use {script}");
        }
    }
}

#[test]
fn desktop_entries_set_startup_wm_class_to_the_app_id() {
    let want = format!("StartupWMClass={}", brand::APP_ID);
    for rel in [
        "linux/lattice.desktop",
        "flatpak/io.github.bygourou.lattice.desktop",
    ] {
        assert!(
            packaging_text(rel).lines().any(|l| l == want),
            "{rel}: no {want}"
        );
    }
}
