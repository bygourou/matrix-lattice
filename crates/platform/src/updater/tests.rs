use super::*;
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Test fixtures: a throw-away minisign public key, the payload it signs and the signature of
/// that payload (all base64 of the minisign text files).
const TEST_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IGxhdHRpY2UgdGVzdCBrZXkKUldSTVFWUlVTVU5GTVFPaEI3L3p6aEMrSFhEZEdPZEx3SmxuNU5Zd202VU5YeDNjaG1RU1ZURzQK";
const TEST_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZQpSVVJNUVZSVVNVTkZNZitvWkZOTmZjT1JXYVB2bDJrS093cE1BL255ZzFpbEN4ekQwbWNPZHNEWEc0cFRGVmFWM3k4TFRNdGM2TERPazJiNENubmlSdFFRVTE0cThPRWFUZ1E9CnRydXN0ZWQgY29tbWVudDogbGF0dGljZSB0ZXN0CmduSWZ5NDlTbTc3VU9RQ1AwY3ZieHlkZnVISVNXVEMzeEF2OUdIU2U3ZzlQYmxTbFdyTEJEZW1jMjQ5ampuSWhhT2dkVlliTTJVaUFUekNPZC9FakR3PT0K";
#[cfg(target_os = "linux")]
const TEST_PAYLOAD: &[u8] = b"lattice-new-appimage-v9.9.9\n";

/// A loopback client: no proxy, even one set in the environment.
fn loopback_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(CHECK_TIMEOUT)
        .redirect(redirect_policy())
        .build()
        .unwrap()
}

/// Environment lookup over a fixed list of variables.
fn env(vars: Vec<(&'static str, &'static str)>) -> impl Fn(&str) -> Option<OsString> {
    move |key| {
        vars.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| OsString::from(value))
    }
}

/// `(path, status line, body)` served by the loopback server.
type Route = (&'static str, &'static str, Vec<u8>);

/// Binds a loopback listener. The port is known before the routes are built.
async fn bind() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

/// Reads one HTTP request (headers, then the body length from Content-Length).
async fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
            let len = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if buf.len() >= head_end + 4 + len {
                return buf;
            }
        }
        let read = stream.read(&mut chunk).await.unwrap();
        if read == 0 {
            return buf;
        }
        buf.extend_from_slice(&chunk[..read]);
    }
}

/// A loopback server answering each request by its path (404 when no route matches). It runs
/// until the test ends, and returns the request line of every request it read.
fn spawn_server(listener: TcpListener, routes: Vec<Route>) -> Arc<Mutex<Vec<String>>> {
    let routes = Arc::new(routes);
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&log);
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let routes = Arc::clone(&routes);
            let seen = Arc::clone(&seen);
            tokio::spawn(async move {
                let request = read_request(&mut stream).await;
                let line = String::from_utf8_lossy(&request)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let path = line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                seen.lock().unwrap().push(line);
                let (status, body) = match routes.iter().find(|(route, _, _)| *route == path) {
                    Some((_, status, body)) => (*status, body.clone()),
                    None => ("404 Not Found", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    log
}

/// The updater settings for the loopback manifest at `path`.
fn manifest_config(port: u16, path: &str) -> UpdaterConfig {
    UpdaterConfig {
        manifest_url: format!("http://127.0.0.1:{port}{path}"),
        pubkey: TEST_PUBKEY.to_owned(),
    }
}

/// Serves `routes(port)` and runs [`check_at`] on the manifest at `path` for linux-x86_64.
async fn check_with(
    routes: impl FnOnce(u16) -> Vec<Route>,
    path: &str,
    current_version: &str,
) -> (
    Result<Option<UpdateInfo>, UpdateError>,
    Arc<Mutex<Vec<String>>>,
) {
    let (listener, port) = bind().await;
    let log = spawn_server(listener, routes(port));
    let result = check_at(
        &loopback_client(),
        &manifest_config(port, path),
        current_version,
        "linux-x86_64",
        PathBuf::from("Lattice.AppImage"),
    )
    .await;
    (result, log)
}

fn dynamic_manifest(version: &str, url: &str, format: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": version,
        "notes": "n",
        "pub_date": "2026-11-19T00:00:00Z",
        "url": url,
        "signature": TEST_SIGNATURE,
        "format": format,
    }))
    .unwrap()
}

/// A static manifest: `(target, url, format)` per platform.
fn static_manifest(version: &str, platforms: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut map = serde_json::Map::new();
    for (target, url, format) in platforms {
        map.insert(
            (*target).to_owned(),
            json!({"url": url, "signature": TEST_SIGNATURE, "format": format}),
        );
    }
    serde_json::to_vec(&json!({"version": version, "platforms": map})).unwrap()
}

#[test]
fn availability_flatpak_wins() {
    let env = env(vec![("FLATPAK_ID", "org.example.Lattice"), ("SNAP", "1")]);
    assert_eq!(availability_from(env, true, false), Availability::Flatpak);
}

#[test]
fn availability_snap() {
    let env = env(vec![("SNAP", "/snap/lattice/1")]);
    assert_eq!(availability_from(env, false, false), Availability::Snap);
}

#[test]
fn availability_distro_build() {
    let env = env(Vec::new());
    assert_eq!(
        availability_from(env, true, false),
        Availability::DistroPackage
    );
}

#[test]
#[cfg(target_os = "linux")]
fn availability_linux_without_appimage_is_distro() {
    let env = env(Vec::new());
    assert_eq!(
        availability_from(env, false, false),
        Availability::DistroPackage
    );
}

/// The deb and the pacman package come from the same Linux job and the same binary as the
/// AppImage (no distro marker at build time): only `APPIMAGE`, which the AppImage runtime sets
/// and a package install does not, tells them apart.
#[test]
#[cfg(target_os = "linux")]
fn availability_deb_and_pacman_never_update_themselves() {
    // What a desktop session gives a deb or pacman install: no APPIMAGE (nor an empty one).
    for vars in [
        vec![],
        vec![("APPIMAGE", "")],
        vec![("HOME", "/home/user"), ("XDG_SESSION_TYPE", "wayland")],
    ] {
        assert_eq!(
            availability_from(env(vars), false, false),
            Availability::DistroPackage
        );
    }
    // A sandbox wins over an AppImage variable.
    let flatpak = env(vec![("FLATPAK_ID", "x"), ("APPIMAGE", "/a.AppImage")]);
    assert_eq!(
        availability_from(flatpak, false, false),
        Availability::Flatpak
    );
}

#[test]
#[cfg(target_os = "linux")]
fn availability_appimage_allowed() {
    let env = env(vec![("APPIMAGE", "/home/user/Lattice.AppImage")]);
    assert_eq!(availability_from(env, false, false), Availability::Allowed);
}

/// A per-machine (`.msi`) install never updates itself, whatever else the environment says
/// (an AppImage variable included), and the sandboxes and distro builds still answer first.
#[test]
fn availability_machine_install_never_updates() {
    let appimage = env(vec![("APPIMAGE", "/home/user/Lattice.AppImage")]);
    assert_eq!(
        availability_from(appimage, false, true),
        Availability::MachineInstall
    );
    let flatpak = env(vec![("FLATPAK_ID", "x")]);
    assert_eq!(
        availability_from(flatpak, false, true),
        Availability::Flatpak
    );
    let distro = env(vec![("APPIMAGE", "/a.AppImage")]);
    assert_eq!(
        availability_from(distro, true, true),
        Availability::DistroPackage
    );
}

/// Without the marker, an AppImage-style install still updates itself.
#[test]
fn availability_without_marker_is_not_machine_install() {
    let env = env(vec![("APPIMAGE", "/home/user/Lattice.AppImage")]);
    assert_eq!(availability_from(env, false, false), Availability::Allowed);
}

/// The marker is a folder: the installer's `installed-by-msi` next to the exe. A file of the
/// same name, or no folder at all, means no MSI install. Tested on every OS (the rule is not
/// Windows-only, only the lookup of the exe is).
#[test]
fn marker_is_a_folder_next_to_the_exe() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!marker_in(dir.path()));
    std::fs::create_dir(dir.path().join(MSI_MARKER_DIR)).unwrap();
    assert!(marker_in(dir.path()));

    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join(MSI_MARKER_DIR), b"").unwrap();
    assert!(!marker_in(other.path()));
}

#[test]
fn config_none_without_key_and_url() {
    let none = resolve_config(None, None, None, None);
    assert!(matches!(none, Ok(None)), "got {none:?}");
    let blank = resolve_config(Some("  "), Some(" "), Some(""), Some(""));
    assert!(matches!(blank, Ok(None)), "got {blank:?}");
}

#[test]
fn config_defaults_to_the_release_manifest_with_a_key() {
    let from_file = resolve_config(None, Some(TEST_PUBKEY), None, None);
    let from_build = resolve_config(Some("  "), None, Some(TEST_PUBKEY), Some(""));
    for result in [from_file, from_build] {
        let config = result.unwrap().expect("config");
        assert_eq!(config.manifest_url, DEFAULT_MANIFEST_URL);
        assert_eq!(config.pubkey, TEST_PUBKEY);
    }
}

#[test]
fn default_manifest_url_is_the_latest_release_of_the_app_repository() {
    assert_eq!(
        DEFAULT_MANIFEST_URL,
        format!("{}/releases/latest/download/latest.json", brand::APP_URL)
    );
    assert!(check_manifest_url(DEFAULT_MANIFEST_URL).is_ok());
}

#[test]
fn config_prefers_the_file_over_the_build_values() {
    let result = resolve_config(
        Some("https://mirror.example.org/latest.json"),
        Some(TEST_PUBKEY),
        Some("QkFTRQ=="),
        Some("https://build.example.org/latest.json"),
    );
    let config = result.unwrap().expect("config");
    assert_eq!(
        config.manifest_url,
        "https://mirror.example.org/latest.json"
    );
    assert_eq!(config.pubkey, TEST_PUBKEY);
}

#[test]
fn config_uses_the_build_url_and_key_without_a_file() {
    let result = resolve_config(
        None,
        None,
        Some(TEST_PUBKEY),
        Some("https://build.example.org/latest.json"),
    );
    let config = result.unwrap().expect("config");
    assert_eq!(config.manifest_url, "https://build.example.org/latest.json");
    assert_eq!(config.pubkey, TEST_PUBKEY);
    // A baked URL without any key is a broken build, not a silent off.
    let broken = resolve_config(None, None, None, Some("https://build.example.org/l.json"));
    assert!(
        matches!(broken, Err(UpdateError::MissingKey)),
        "got {broken:?}"
    );
}

#[test]
fn config_rejects_http_remote() {
    let result = resolve_config(
        Some("http://updates.example.org/latest.json"),
        Some(TEST_PUBKEY),
        None,
        None,
    );
    assert!(
        matches!(result, Err(UpdateError::InsecureUrl)),
        "got {result:?}"
    );
}

#[test]
fn config_rejects_user_info() {
    let result = resolve_config(
        Some("https://user:secret@updates.example.org/latest.json"),
        Some(TEST_PUBKEY),
        None,
        None,
    );
    assert!(
        matches!(result, Err(UpdateError::InvalidUrl)),
        "got {result:?}"
    );
}

#[test]
fn config_accepts_loopback_http() {
    for url in [
        "http://127.0.0.1:8080/latest.json",
        "http://localhost:8080/latest.json",
        "http://[::1]:8080/latest.json",
    ] {
        let result = resolve_config(Some(url), Some(TEST_PUBKEY), None, None);
        assert!(matches!(result, Ok(Some(_))), "{url}: got {result:?}");
    }
}

#[test]
fn config_requires_key() {
    let url = Some("https://updates.example.org/{{target}}/latest.json");
    let missing = resolve_config(url, None, None, None);
    assert!(
        matches!(missing, Err(UpdateError::MissingKey)),
        "got {missing:?}"
    );
    let blank = resolve_config(url, Some("  "), None, None);
    assert!(
        matches!(blank, Err(UpdateError::MissingKey)),
        "got {blank:?}"
    );
}

#[test]
fn config_uses_build_key_without_argument() {
    let result = resolve_config(
        Some("https://updates.example.org/latest.json"),
        None,
        Some(TEST_PUBKEY),
        None,
    );
    assert!(matches!(result, Ok(Some(_))), "got {result:?}");
}

#[test]
fn config_rejects_bad_key() {
    let url = Some("https://updates.example.org/latest.json");
    for key in ["not base64!", "AAAA BBBB", "abc\u{e9}"] {
        let result = resolve_config(url, Some(key), None, None);
        assert!(
            matches!(result, Err(UpdateError::InvalidKey)),
            "got {result:?}"
        );
    }
}

#[test]
fn client_builds_with_and_without_proxy() {
    assert!(client(None).is_ok());
    assert!(client(Some("http://127.0.0.1:3128")).is_ok());
    // A bad proxy is logged and ignored, the client still builds.
    assert!(client(Some("ftp://proxy.example.org")).is_ok());
}

#[tokio::test]
async fn check_no_content_is_none() {
    let (result, _) = check_with(
        |_| vec![("/latest.json", "204 No Content", Vec::new())],
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(matches!(result, Ok(None)), "got {result:?}");
}

#[tokio::test]
async fn check_older_version_is_none() {
    let (result, _) = check_with(
        |port| {
            vec![(
                "/latest.json",
                "200 OK",
                dynamic_manifest(
                    "0.9.0",
                    &format!("http://127.0.0.1:{port}/p.AppImage"),
                    "appimage",
                ),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(matches!(result, Ok(None)), "got {result:?}");
}

#[tokio::test]
async fn check_newer_dynamic_manifest() {
    let (result, _) = check_with(
        |port| {
            vec![(
                "/latest.json",
                "200 OK",
                dynamic_manifest(
                    "9.9.9",
                    &format!("http://127.0.0.1:{port}/p.AppImage"),
                    "appimage",
                ),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    let info = result.unwrap().expect("a newer version");
    assert_eq!(info.version, "9.9.9");
    assert_eq!(info.notes.as_deref(), Some("n"));
    assert_eq!(info.update.download_url.path(), "/p.AppImage");
    assert_eq!(info.update.target, "linux");
    assert!(matches!(info.update.format, UpdateFormat::AppImage));
}

#[tokio::test]
async fn check_static_manifest_picks_target() {
    let (result, _) = check_with(
        |port| {
            let linux = format!("http://127.0.0.1:{port}/linux.AppImage");
            let windows = format!("http://127.0.0.1:{port}/win.exe");
            vec![(
                "/latest.json",
                "200 OK",
                static_manifest(
                    "9.9.9",
                    &[
                        ("windows-x86_64", &windows, "nsis"),
                        ("linux-x86_64", &linux, "appimage"),
                    ],
                ),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    let info = result.unwrap().expect("a newer version");
    assert_eq!(info.update.download_url.path(), "/linux.AppImage");
    assert!(matches!(info.update.format, UpdateFormat::AppImage));
}

#[tokio::test]
async fn check_unknown_target_is_bad_manifest() {
    let (result, _) = check_with(
        |port| {
            let mac = format!("http://127.0.0.1:{port}/mac.app");
            vec![(
                "/latest.json",
                "200 OK",
                static_manifest("9.9.9", &[("macos-aarch64", &mac, "app")]),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::BadManifest(_))),
        "got {result:?}"
    );
}

#[tokio::test]
async fn check_wrong_format() {
    let (result, _) = check_with(
        |port| {
            vec![(
                "/latest.json",
                "200 OK",
                dynamic_manifest("9.9.9", &format!("http://127.0.0.1:{port}/p.app"), "app"),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::WrongFormat)),
        "got {result:?}"
    );
}

#[tokio::test]
async fn check_oversized_manifest() {
    let (result, _) = check_with(
        |_| vec![("/latest.json", "200 OK", vec![b' '; MANIFEST_MAX_BYTES + 1])],
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::TooLarge)),
        "got {result:?}"
    );
}

#[tokio::test]
async fn check_http_error_status() {
    let (result, _) = check_with(
        |_| {
            vec![(
                "/latest.json",
                "500 Internal Server Error",
                b"boom".to_vec(),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::Status(500))),
        "got {result:?}"
    );
}

#[tokio::test]
async fn check_expands_placeholders() {
    // The URL as written, then percent-encoded as the URL parser keeps it.
    let served = |port| {
        vec![(
            "/linux/x86_64/v1.0.0/latest.json",
            "200 OK",
            dynamic_manifest(
                "9.9.9",
                &format!("http://127.0.0.1:{port}/p.AppImage"),
                "appimage",
            ),
        )]
    };
    for path in [
        "/{{target}}/{{arch}}/v{{current_version}}/latest.json",
        "/%7B%7Btarget%7D%7D/%7B%7Barch%7D%7D/v%7B%7Bcurrent_version%7D%7D/latest.json",
    ] {
        let (result, log) = check_with(served, path, "1.0.0").await;
        assert!(matches!(result, Ok(Some(_))), "{path}: got {result:?}");
        let requests = log.lock().unwrap().clone();
        assert_eq!(
            requests,
            ["GET /linux/x86_64/v1.0.0/latest.json HTTP/1.1"],
            "{path}"
        );
    }
}

#[tokio::test]
async fn check_rejects_remote_http_download() {
    let (result, _) = check_with(
        |_| {
            vec![(
                "/latest.json",
                "200 OK",
                dynamic_manifest(
                    "9.9.9",
                    "http://updates.example.org/Lattice.AppImage",
                    "appimage",
                ),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::InsecureUrl)),
        "got {result:?}"
    );
}

#[tokio::test]
async fn check_rejects_download_with_user_info() {
    let (result, _) = check_with(
        |_| {
            vec![(
                "/latest.json",
                "200 OK",
                dynamic_manifest(
                    "9.9.9",
                    "https://user:secret@updates.example.org/Lattice.AppImage",
                    "appimage",
                ),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::InvalidUrl)),
        "got {result:?}"
    );
}

#[tokio::test]
async fn check_equal_version_is_none() {
    let (result, _) = check_with(
        |port| {
            vec![(
                "/latest.json",
                "200 OK",
                dynamic_manifest(
                    "1.0.0",
                    &format!("http://127.0.0.1:{port}/p.AppImage"),
                    "appimage",
                ),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(matches!(result, Ok(None)), "got {result:?}");
}

#[tokio::test]
async fn check_bad_current_version() {
    let (result, _) = check_with(
        |port| {
            vec![(
                "/latest.json",
                "200 OK",
                dynamic_manifest(
                    "9.9.9",
                    &format!("http://127.0.0.1:{port}/p.AppImage"),
                    "appimage",
                ),
            )]
        },
        "/latest.json",
        "not-a-version",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::BadVersion)),
        "got {result:?}"
    );
}

#[tokio::test]
async fn check_bad_manifest_version() {
    let (result, _) = check_with(
        |port| {
            vec![(
                "/latest.json",
                "200 OK",
                dynamic_manifest(
                    "not-a-version",
                    &format!("http://127.0.0.1:{port}/p.AppImage"),
                    "appimage",
                ),
            )]
        },
        "/latest.json",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::BadManifest(_))),
        "got {result:?}"
    );
}

#[test]
fn suits_os_table() {
    let cases = [
        ("linux", UpdateFormat::AppImage, true),
        ("linux", UpdateFormat::App, false),
        ("linux", UpdateFormat::Nsis, false),
        ("macos", UpdateFormat::App, true),
        ("macos", UpdateFormat::AppImage, false),
        ("windows", UpdateFormat::Nsis, true),
        ("windows", UpdateFormat::Wix, true),
        ("windows", UpdateFormat::AppImage, false),
    ];
    for (os, format, expected) in cases {
        assert_eq!(suits_os(os, format), expected, "{os}");
    }
}

/// Redirect chains for the policy tests: `/d0` takes five hops to the manifest, `/c0` six.
fn chain_routes(port: u16) -> Vec<Route> {
    let manifest = dynamic_manifest(
        "9.9.9",
        &format!("http://127.0.0.1:{port}/p.AppImage"),
        "appimage",
    );
    vec![
        ("/d0", "302 Found\r\nLocation: /d1", Vec::new()),
        ("/d1", "302 Found\r\nLocation: /d2", Vec::new()),
        ("/d2", "302 Found\r\nLocation: /d3", Vec::new()),
        ("/d3", "302 Found\r\nLocation: /d4", Vec::new()),
        ("/d4", "302 Found\r\nLocation: /latest.json", Vec::new()),
        ("/c0", "302 Found\r\nLocation: /c1", Vec::new()),
        ("/c1", "302 Found\r\nLocation: /c2", Vec::new()),
        ("/c2", "302 Found\r\nLocation: /c3", Vec::new()),
        ("/c3", "302 Found\r\nLocation: /c4", Vec::new()),
        ("/c4", "302 Found\r\nLocation: /c5", Vec::new()),
        ("/c5", "302 Found\r\nLocation: /latest.json", Vec::new()),
        ("/latest.json", "200 OK", manifest),
    ]
}

#[tokio::test]
async fn redirect_policy_follows_five_loopback_hops() {
    let (result, log) = check_with(chain_routes, "/d0", "1.0.0").await;
    assert!(matches!(result, Ok(Some(_))), "got {result:?}");
    assert_eq!(log.lock().unwrap().len(), 6);
}

#[tokio::test]
async fn redirect_policy_refuses_sixth_hop() {
    let (result, _) = check_with(chain_routes, "/c0", "1.0.0").await;
    assert!(
        matches!(result, Err(UpdateError::Network(_))),
        "got {result:?}"
    );
}

#[tokio::test]
async fn redirect_policy_stops_at_remote_host() {
    let (result, log) = check_with(
        |_| {
            vec![(
                "/x",
                "302 Found\r\nLocation: http://updates.example.org/latest.json",
                Vec::new(),
            )]
        },
        "/x",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(result, Err(UpdateError::Status(302))),
        "got {result:?}"
    );
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn install_replaces_appimage_with_signed_payload() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old.AppImage");
    std::fs::write(&old, b"old").unwrap();
    let (listener, port) = bind().await;
    let payload = format!("http://127.0.0.1:{port}/payload.AppImage");
    spawn_server(
        listener,
        vec![
            (
                "/latest.json",
                "200 OK",
                dynamic_manifest("9.9.9", &payload, "appimage"),
            ),
            ("/payload.AppImage", "200 OK", TEST_PAYLOAD.to_vec()),
        ],
    );
    let config = manifest_config(port, "/latest.json");
    let info = check_at(
        &loopback_client(),
        &config,
        "1.0.0",
        "linux-x86_64",
        old.clone(),
    )
    .await
    .unwrap()
    .expect("a newer version");

    let progress = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&progress);
    tokio::task::spawn_blocking(move || {
        download_and_install(&info, move |done, total| {
            seen.lock().unwrap().push((done, total));
        })
    })
    .await
    .unwrap()
    .unwrap();

    assert_eq!(std::fs::read(&old).unwrap(), TEST_PAYLOAD);
    let len = TEST_PAYLOAD.len() as u64;
    assert_eq!(
        progress.lock().unwrap().last().copied(),
        Some((len, Some(len)))
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn install_rejects_bad_signature() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old.AppImage");
    std::fs::write(&old, b"old").unwrap();
    let (listener, port) = bind().await;
    let payload = format!("http://127.0.0.1:{port}/payload.AppImage");
    let mut tampered = TEST_PAYLOAD.to_vec();
    tampered[0] ^= 0x01;
    spawn_server(
        listener,
        vec![
            (
                "/latest.json",
                "200 OK",
                dynamic_manifest("9.9.9", &payload, "appimage"),
            ),
            ("/payload.AppImage", "200 OK", tampered),
        ],
    );
    let config = manifest_config(port, "/latest.json");
    let info = check_at(
        &loopback_client(),
        &config,
        "1.0.0",
        "linux-x86_64",
        old.clone(),
    )
    .await
    .unwrap()
    .expect("a newer version");

    let result = tokio::task::spawn_blocking(move || download_and_install(&info, |_, _| {}))
        .await
        .unwrap();
    assert!(
        matches!(result, Err(UpdateError::Download(_))),
        "got {result:?}"
    );
    assert_eq!(std::fs::read(&old).unwrap(), b"old");
}

/// The manifest written by `packaging/tools/make_update_manifest.py` is what the updater reads:
/// its URLs, signature and format go through [`check_at`], the download, the signature check
/// and the install. The fake release has the layout of a GitHub release
/// (`/releases/download/<tag>/<asset>`) on a loopback server.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn manifest_tool_output_is_accepted_by_the_updater() {
    let packages = tempfile::tempdir().unwrap();
    for name in [
        "lattice_9.9.9_amd64.AppImage",
        "lattice_9.9.9_x64-setup.exe",
        "Lattice.app.tar.gz",
    ] {
        std::fs::write(packages.path().join(name), TEST_PAYLOAD).unwrap();
        let sig = packages.path().join(format!("{name}.sig"));
        std::fs::write(sig, format!("{TEST_SIGNATURE}\n")).unwrap();
    }
    let (listener, port) = bind().await;
    let repo = format!("http://127.0.0.1:{port}");
    let manifest_file = packages.path().join("latest.json");
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packaging/tools/make_update_manifest.py");
    let made = std::process::Command::new("python3")
        .arg("-I")
        .arg(&script)
        .args([
            "--tag",
            "v9.9.9",
            "--repo-url",
            &repo,
            "--pubkey",
            TEST_PUBKEY,
        ])
        .arg("--out")
        .arg(&manifest_file)
        .arg(packages.path())
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );

    spawn_server(
        listener,
        vec![
            (
                "/releases/latest/download/latest.json",
                "200 OK",
                std::fs::read(&manifest_file).unwrap(),
            ),
            (
                "/releases/download/v9.9.9/lattice_9.9.9_amd64.AppImage",
                "200 OK",
                TEST_PAYLOAD.to_vec(),
            ),
        ],
    );
    let old = packages.path().join("installed.AppImage");
    std::fs::write(&old, b"old").unwrap();
    let config = UpdaterConfig {
        manifest_url: format!("{repo}/releases/latest/download/latest.json"),
        pubkey: TEST_PUBKEY.to_owned(),
    };
    let info = check_at(
        &loopback_client(),
        &config,
        "1.0.0",
        "linux-x86_64",
        old.clone(),
    )
    .await
    .unwrap()
    .expect("a newer version");
    assert_eq!(info.version, "9.9.9");

    tokio::task::spawn_blocking(move || download_and_install(&info, |_, _| {}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(std::fs::read(&old).unwrap(), TEST_PAYLOAD);

    // The windows and macOS entries parse and name their own format.
    for (target, wrong_os) in [("windows-x86_64", "windows"), ("macos-aarch64", "macos")] {
        let text = std::fs::read(&manifest_file).unwrap();
        let release: RemoteRelease = serde_json::from_slice(&text).unwrap();
        let format = release.format(target).unwrap();
        assert!(suits_os(wrong_os, format), "{target}: {format}");
    }
}

/// The local end-to-end run (`packaging/tools/local_update_e2e.sh`): the real [`check`] and
/// [`download_and_install`] against a manifest and payload signed by a throw-away
/// cargo-packager key and served over loopback HTTP. Ignored: it needs that script's
/// environment (`APPIMAGE` names the file to replace).
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "run by packaging/tools/local_update_e2e.sh"]
async fn local_update_e2e() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let installed = PathBuf::from(var("APPIMAGE"));
    let before = std::fs::read(&installed).unwrap();
    let config = config(
        Some(&var("LATTICE_E2E_MANIFEST_URL")),
        Some(&var("LATTICE_E2E_PUBKEY")),
    )
    .unwrap()
    .expect("config");
    assert_eq!(availability(), Availability::Allowed);

    let client = client(None).unwrap();
    let info = check(&client, &config, "1.0.0")
        .await
        .unwrap()
        .expect("a newer version");
    assert_eq!(info.version, var("LATTICE_E2E_VERSION"));
    println!("check: update {} offered", info.version);
    // The current version is not older than the manifest's: nothing to offer.
    assert!(
        check(&client, &config, &info.version)
            .await
            .unwrap()
            .is_none()
    );

    let result = tokio::task::spawn_blocking(move || download_and_install(&info, |_, _| {}))
        .await
        .unwrap();
    match var("LATTICE_E2E_EXPECT").as_str() {
        "installed" => {
            result.unwrap();
            let after = std::fs::read(&installed).unwrap();
            assert_eq!(after, std::fs::read(var("LATTICE_E2E_PAYLOAD")).unwrap());
            println!("download + verify + install: ok ({} bytes)", after.len());
        }
        "rejected" => {
            assert!(
                matches!(result, Err(UpdateError::Download(_))),
                "got {result:?}"
            );
            assert_eq!(std::fs::read(&installed).unwrap(), before);
            println!("tampered payload: rejected, installed file untouched");
        }
        other => panic!("LATTICE_E2E_EXPECT={other}"),
    }
}
