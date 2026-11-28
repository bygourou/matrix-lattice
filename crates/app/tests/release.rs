//! The live QA harness never ships (W15): no release build enables `drive`. The checks read the
//! release workflow, the packager configs and the flatpak manifest as text, and the default
//! features of the app.

use std::fs;
use std::path::Path;

/// A file of the repository, read as text. `crates/app` -> `../..`.
fn repo_file(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

/// Whether `text` names `drive` as a word (so `drive-dir` does not count).
fn names_drive(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .any(|word| word == "drive")
}

/// The lines of `text` that set features: a command's `--features`, a manifest's `features`.
fn feature_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| line.contains("features"))
        .collect()
}

#[test]
fn drive_is_recognised_as_a_word() {
    assert!(names_drive("cargo build --features updater,drive"));
    assert!(names_drive("\"drive\","));
    assert!(!names_drive("--features updater,drive-dir"));
    assert!(!names_drive("--features updater"));
}

#[test]
fn release_builds_do_not_enable_drive() {
    let files = [
        ".github/workflows/release.yml",
        "packaging/packager.json",
        "packaging/overlay/linux.json",
        "packaging/overlay/windows.json",
        "packaging/overlay/macos.json",
        "packaging/flatpak/io.github.bygourou.lattice.json",
    ];
    for file in files {
        for line in feature_lines(&repo_file(file)) {
            assert!(!names_drive(line), "{file} enables drive: {line}");
        }
    }
}

#[test]
fn default_features_do_not_include_drive() {
    let manifest = repo_file("crates/app/Cargo.toml");
    let default = manifest
        .lines()
        .find(|line| line.starts_with("default ="))
        .unwrap_or_else(|| panic!("crates/app/Cargo.toml declares no default features"));
    assert!(!names_drive(default), "{default}");
}
