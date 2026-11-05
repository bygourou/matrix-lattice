//! Checks that `packaging/packager.json` matches the product identity (`brand`), the
//! workspace version and the icons on disk. cargo-packager itself is not run here.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// Repository root: `crates/platform` -> `../..`.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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
    assert!(
        schemes.contains(&"matrix"),
        "missing matrix scheme: {schemes:?}"
    );
    assert!(
        schemes.contains(&brand::APP_SCHEME),
        "missing app scheme: {schemes:?}"
    );
    assert!(
        schemes.contains(&brand::APP_ID),
        "missing OIDC scheme: {schemes:?}"
    );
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
        let path = repo_root().join(icon);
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
}

#[test]
fn desktop_template_keeps_placeholders() {
    let value = config();
    let rel = value["deb"]["desktopTemplate"]
        .as_str()
        .expect("deb.desktopTemplate is set");
    let path = repo_root().join(rel);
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
