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
    assert_eq!(keys, ["com.apple.security.network.client"]);
}

#[test]
fn release_workflow_triggers_on_tags_and_pins_packager() {
    let text = packaging_text("ci/release.yml");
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
    let text = packaging_text("ci/release.yml");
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
    let text = packaging_text("ci/release.yml");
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
    let text = packaging_text("ci/release.yml");
    let expected = [
        (
            "linux",
            vec![
                "target/packages/*.AppImage",
                "target/packages/*.deb",
                "target/packages/*.tar.gz",
            ],
        ),
        (
            "windows",
            vec!["target/packages/*-setup.exe", "target/packages/*.msi"],
        ),
        ("macos", vec!["target/packages/*.dmg"]),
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
    let text = packaging_text("ci/release.yml");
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
    let build = step_body(&body, "Build the release binary");
    assert!(
        !build.contains("secrets."),
        "the release binary build must not see secrets:\n{build}"
    );
}

#[test]
fn release_workflow_never_uses_tools_cargo() {
    let text = packaging_text("ci/release.yml");
    assert!(
        !text.contains("tools/cargo"),
        "CI must use plain cargo, not tools/cargo"
    );
}

#[test]
fn release_workflow_packages_from_the_config_file() {
    let text = packaging_text("ci/release.yml");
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
