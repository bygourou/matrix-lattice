use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::*;

fn target(home: &Path, launcher: &str) -> Target {
    Target {
        data_home: home.to_path_buf(),
        launcher: PathBuf::from(launcher),
    }
}

#[test]
fn installed_binaries_need_no_entry() {
    for exe in [
        "/usr/bin/lattice",
        "/opt/Lattice/lattice",
        "/app/bin/lattice",
    ] {
        assert_eq!(launcher(None, None, false, Path::new(exe)), None, "{exe}");
    }
    assert_eq!(
        launcher(None, None, true, Path::new("/home/em/bin/lattice")),
        None,
        "Flatpak or Snap ship their own entry"
    );
}

#[test]
fn raw_binary_launches_itself() {
    assert_eq!(
        launcher(None, None, false, Path::new("/home/em/apps/lattice")),
        Some(PathBuf::from("/home/em/apps/lattice"))
    );
}

#[test]
fn appimage_launches_the_image_file() {
    assert_eq!(
        launcher(
            Some(OsStr::new("/home/em/Lattice.AppImage")),
            Some(OsStr::new("/tmp/.mount_Lat123")),
            false,
            Path::new("/tmp/.mount_Lat123/usr/bin/lattice")
        ),
        Some(PathBuf::from("/home/em/Lattice.AppImage"))
    );
    assert_eq!(
        launcher(
            Some(OsStr::new("")),
            None,
            false,
            Path::new("/usr/bin/lattice")
        ),
        None,
        "an empty APPIMAGE is ignored"
    );
    assert_eq!(
        launcher(
            Some(OsStr::new("/home/em/Other.AppImage")),
            Some(OsStr::new("/tmp/.mount_Oth456")),
            false,
            Path::new("/usr/bin/lattice")
        ),
        None,
        "APPIMAGE inherited from another image is ignored"
    );
}

#[test]
fn control_characters_give_no_entry() {
    assert_eq!(
        launcher(None, None, false, Path::new("/home/em/a\nExec=x/lattice")),
        None
    );
}

#[test]
fn data_home_follows_xdg() {
    assert_eq!(
        data_home(Some(OsStr::new("/x/data")), Some(OsStr::new("/home/em"))),
        Some(PathBuf::from("/x/data"))
    );
    assert_eq!(
        data_home(Some(OsStr::new("relative")), Some(OsStr::new("/home/em"))),
        Some(PathBuf::from("/home/em/.local/share"))
    );
    assert_eq!(data_home(None, None), None);
}

#[test]
fn entry_has_the_expected_keys() {
    let text = entry_text(Path::new("/home/em/my apps/lattice"));
    assert!(
        text.contains("Exec=\"/home/em/my apps/lattice\" %U\n"),
        "{text}"
    );
    assert!(text.contains(&format!("Icon={}\n", brand::APP_ID)));
    assert!(text.contains(&format!("StartupWMClass={}\n", brand::APP_ID)));
    assert!(text.contains("x-scheme-handler/matrix;"));
    assert!(text.contains("Terminal=false\n"));
    assert!(text.contains(MARKER));
}

#[test]
fn exec_escapes_reserved_characters() {
    assert_eq!(exec_arg(Path::new("/a\"b$c%d")), "\"/a\\\\\"b\\\\$c%%d\"");
    assert_eq!(exec_arg(Path::new("/a\\b")), "\"/a\\\\\\\\b\"");
}

#[test]
fn first_run_writes_entry_and_icons_then_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path(), "/home/em/lattice");
    assert_eq!(install(&t).unwrap(), Outcome::Written);
    let entry = entry_path(dir.path());
    assert_eq!(fs::read_to_string(&entry).unwrap(), entry_text(&t.launcher));
    for (size, png) in ICONS {
        assert_eq!(fs::read(icon_path(dir.path(), size)).unwrap(), png);
    }
    let modified = fs::metadata(&entry).unwrap().modified().unwrap();
    assert_eq!(install(&t).unwrap(), Outcome::Unchanged);
    assert_eq!(fs::metadata(&entry).unwrap().modified().unwrap(), modified);
}

#[test]
fn moved_binary_rewrites_the_entry() {
    let dir = tempfile::tempdir().unwrap();
    install(&target(dir.path(), "/home/em/old/lattice")).unwrap();
    let moved = target(dir.path(), "/home/em/new/Lattice-2.AppImage");
    assert_eq!(install(&moved).unwrap(), Outcome::Written);
    assert!(
        fs::read_to_string(entry_path(dir.path()))
            .unwrap()
            .contains("/home/em/new/Lattice-2.AppImage")
    );
}

#[test]
fn foreign_entry_is_never_touched() {
    let dir = tempfile::tempdir().unwrap();
    let entry = entry_path(dir.path());
    fs::create_dir_all(entry.parent().unwrap()).unwrap();
    fs::write(&entry, "[Desktop Entry]\nName=Mine\n").unwrap();
    let t = target(dir.path(), "/home/em/lattice");
    assert_eq!(install(&t).unwrap(), Outcome::Foreign);
    assert_eq!(remove(dir.path()).unwrap(), Outcome::Foreign);
    assert_eq!(
        fs::read_to_string(&entry).unwrap(),
        "[Desktop Entry]\nName=Mine\n"
    );
    assert!(!icon_path(dir.path(), 48).exists());
}

#[test]
fn turning_off_removes_our_entry_and_icons() {
    let dir = tempfile::tempdir().unwrap();
    install(&target(dir.path(), "/home/em/lattice")).unwrap();
    assert_eq!(remove(dir.path()).unwrap(), Outcome::Removed);
    assert!(!entry_path(dir.path()).exists());
    for (size, _) in ICONS {
        assert!(!icon_path(dir.path(), size).exists());
    }
    assert_eq!(remove(dir.path()).unwrap(), Outcome::Nothing);
}
