//! Automatic updates: checks a signed update manifest, downloads the update, verifies its minisign
//! signature, installs it and relaunches. Off unless a public key is known (config file, else the
//! one baked in at build time), and never for Flatpak, Snap, deb, pacman or other distro packages
//! (their package manager updates them): on Linux only an AppImage updates itself. A Windows `.msi`
//! install (per machine, deployed by an administrator) never does: see [`machine_installed`].
//! The manifest URL is the config file's, else the one baked in at build time, else
//! [`DEFAULT_MANIFEST_URL`].
//!
//! The download and the install come from `cargo-packager-updater`. `Updater::check` is never
//! called: on Linux it sets an environment variable, which is unsound next to other threads.
//! Nothing here puts the manifest URL, the download URL or the key in an error message.
//!
//! Known limits: the download uses the crate's blocking client, which reads only the environment's
//! proxy settings (not the device proxy), follows its default redirects, and has no size cap beyond
//! [`DOWNLOAD_TIMEOUT`]. The manifest is not signed: a compromised manifest host can offer an older,
//! validly signed build under a higher version. The crate's macOS install puts the app path in an
//! AppleScript shell string, so an app path containing `'` fails to install.

use std::cell::Cell;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cargo_packager_updater::{
    Config, RemoteRelease, Update, UpdateFormat, WindowsConfig, WindowsUpdateInstallMode, semver,
};
use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::ACCEPT;

use lattice_core::api::settings::check_proxy_url;

/// Largest manifest read from the server, in bytes.
pub const MANIFEST_MAX_BYTES: usize = 1024 * 1024;

/// Whole-request timeout for the manifest check.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// Whole-request timeout for the download of the update.
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// The minisign public key baked in at build time (base64 of the `.pub` file), if any.
pub const BUILD_PUBKEY: Option<&str> = option_env!("LATTICE_UPDATE_PUBKEY");

/// The manifest URL baked in at build time, if any (the release workflow sets it).
pub const BUILD_MANIFEST_URL: Option<&str> = option_env!("LATTICE_UPDATE_MANIFEST_URL");

/// The manifest of the latest published release. Used when neither the config file nor the build
/// gives a URL, and only when a public key is known (see [`config`]). Release assets are public
/// once the repository is, so a private repository answers 404 until then.
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/bygourou/matrix-lattice/releases/latest/download/latest.json";

/// Whether this copy of the app may update itself, and why not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// The app updates itself.
    Allowed,
    /// Flatpak updates the app (`FLATPAK_ID` is set).
    Flatpak,
    /// Snap updates the app (`SNAP` is set).
    Snap,
    /// A distro package manager updates the app.
    DistroPackage,
    /// The Windows Installer (per machine, `.msi`) installed the app: the administrator manages its
    /// updates (see [`machine_installed`]).
    MachineInstall,
    /// No update package exists for this OS and architecture.
    UnsupportedOs,
}

/// [`availability_from`] for the real environment and build.
pub fn availability() -> Availability {
    availability_from(
        |key| std::env::var_os(key),
        option_env!("LATTICE_PACKAGED_BY_DISTRO").is_some(),
        machine_installed(),
    )
}

/// The availability rule. A sandbox or a package manager wins over the self-update. On Linux only
/// an AppImage updates itself: the deb, pacman and source builds go through their package manager.
/// A per-machine install (`machine_install`) never updates itself: its administrator deploys it.
pub fn availability_from(
    env: impl Fn(&str) -> Option<OsString>,
    distro_build: bool,
    machine_install: bool,
) -> Availability {
    if env("FLATPAK_ID").is_some() {
        Availability::Flatpak
    } else if env("SNAP").is_some() {
        Availability::Snap
    } else if distro_build
        || (cfg!(target_os = "linux") && env("APPIMAGE").is_none_or(|path| path.is_empty()))
    {
        Availability::DistroPackage
    } else if machine_install {
        Availability::MachineInstall
    } else if cargo_packager_updater::target().is_none() {
        Availability::UnsupportedOs
    } else {
        Availability::Allowed
    }
}

/// The folder the `.msi` creates next to `lattice.exe` (`packaging/wix/machine-install.wxs`). The
/// installer owns it, so it exists only where the Windows Installer put the app, in the folder the
/// administrator chose, and the uninstall removes it. The per-user `.exe` setup never creates it.
const MSI_MARKER_DIR: &str = "installed-by-msi";

/// Whether the Windows Installer (`.msi`, per machine) installed this copy of the app: the marker
/// folder is next to the running exe. Always false off Windows, where no `.msi` is built.
pub fn machine_installed() -> bool {
    #[cfg(target_os = "windows")]
    {
        std::env::current_exe().is_ok_and(|exe| exe.parent().is_some_and(marker_in))
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Whether `dir` holds the marker folder. A file of that name does not count.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn marker_in(dir: &Path) -> bool {
    dir.join(MSI_MARKER_DIR).is_dir()
}

/// The updater settings that are present: a manifest URL and a public key.
#[derive(Clone)]
pub struct UpdaterConfig {
    manifest_url: String,
    pubkey: String,
}

/// Prints no URL and no key.
impl fmt::Debug for UpdaterConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UpdaterConfig { .. }")
    }
}

/// Reads the updater settings. The key is the argument, else the one baked in at build time
/// ([`BUILD_PUBKEY`]). The URL is the argument, else the baked one ([`BUILD_MANIFEST_URL`]), else
/// [`DEFAULT_MANIFEST_URL`]; blank values count as absent. Without any key the updater is off
/// (`Ok(None)`) unless a URL was given, which is then an error ([`UpdateError::MissingKey`]).
pub fn config(
    manifest_url: Option<&str>,
    pubkey: Option<&str>,
) -> Result<Option<UpdaterConfig>, UpdateError> {
    resolve_config(manifest_url, pubkey, BUILD_PUBKEY, BUILD_MANIFEST_URL)
}

/// [`config`] with the build values given, so the tests do not depend on the build environment.
fn resolve_config(
    manifest_url: Option<&str>,
    pubkey: Option<&str>,
    build_pubkey: Option<&str>,
    build_manifest_url: Option<&str>,
) -> Result<Option<UpdaterConfig>, UpdateError> {
    let key = non_blank(pubkey).or(non_blank(build_pubkey));
    let manifest_url = match non_blank(manifest_url).or(non_blank(build_manifest_url)) {
        Some(url) => url,
        // No key and no URL: this build has no update channel (a source or dev build).
        None if key.is_none() => return Ok(None),
        None => DEFAULT_MANIFEST_URL,
    };
    check_manifest_url(manifest_url)?;
    let key = key.ok_or(UpdateError::MissingKey)?;
    if !is_base64(key) {
        return Err(UpdateError::InvalidKey);
    }
    Ok(Some(UpdaterConfig {
        manifest_url: manifest_url.to_owned(),
        pubkey: key.to_owned(),
    }))
}

fn non_blank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

/// True when the key is only base64 characters (the minisign public key, base64 encoded).
fn is_base64(key: &str) -> bool {
    key.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
}

/// The manifest URL with dummy placeholder values, parsed and checked: https, or http on a loopback
/// host, and no user name or password in it.
fn check_manifest_url(raw: &str) -> Result<url::Url, UpdateError> {
    let filled = expand_placeholders(raw, "linux-x86_64", "0.0.0");
    let parsed = url::Url::parse(&filled).map_err(|_| UpdateError::InvalidUrl)?;
    if has_user_info(&parsed) {
        return Err(UpdateError::InvalidUrl);
    }
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if is_loopback(&parsed) => Ok(parsed),
        _ => Err(UpdateError::InsecureUrl),
    }
}

/// Replaces `{{target}}`, `{{arch}}` and `{{current_version}}`, both as written and percent-encoded
/// (the URL parser encodes the braces). `os_arch` is `<os>-<arch>`, like `linux-x86_64`.
fn expand_placeholders(template: &str, os_arch: &str, current_version: &str) -> String {
    let (os, arch) = os_arch.split_once('-').unwrap_or((os_arch, ""));
    let mut expanded = template.to_owned();
    for (name, value) in [
        ("target", os),
        ("arch", arch),
        ("current_version", current_version),
    ] {
        let raw = ["{{", name, "}}"].concat();
        let encoded = format!("%7B%7B{name}%7D%7D");
        expanded = expanded.replace(&raw, value).replace(&encoded, value);
    }
    expanded
}

/// True when the host is `localhost` or a loopback IP address.
fn is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// True when the URL carries a user name or a password.
fn has_user_info(url: &url::Url) -> bool {
    !url.username().is_empty() || url.password().is_some()
}

/// One found update: what it installs and what the user is told about it.
#[derive(Clone)]
pub struct UpdateInfo {
    /// The version the manifest announces.
    pub version: String,
    /// The release notes of the manifest.
    pub notes: Option<String>,
    update: Update,
}

/// Prints the version and the length of the notes only: no URL, no key, no signature.
impl fmt::Debug for UpdateInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateInfo")
            .field("version", &self.version)
            .field("notes_len", &self.notes.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

/// Errors of the updater. The messages never carry a URL or the key.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// No public key is given and none was baked in at build time.
    #[error("no update signing key is configured")]
    MissingKey,
    /// The public key is not base64.
    #[error("the update signing key is not valid base64")]
    InvalidKey,
    /// The manifest URL is not a URL, or carries a user name or password.
    #[error("the update manifest URL is not valid")]
    InvalidUrl,
    /// A URL is plain `http` to a host that is not loopback.
    #[error("the update URL must be https (http only for localhost)")]
    InsecureUrl,
    /// No update package exists for this OS and architecture.
    #[error("automatic updates are not available on this system")]
    UnsupportedOs,
    /// The running app is not in a place it can replace (not an AppImage, not an installed bundle).
    #[error("this copy of the app cannot update itself")]
    NotSelfUpdating,
    /// The app is updated by its sandbox or package manager, or the OS has no update package.
    #[error("updates are managed elsewhere: {0:?}")]
    NotAllowed(Availability),
    /// The request failed before an answer (connection, timeout, bad proxy...).
    #[error("the update server could not be reached: {0}")]
    Network(String),
    /// The server answered with a non-2xx status.
    #[error("the update server answered {0}")]
    Status(u16),
    /// The manifest is larger than [`MANIFEST_MAX_BYTES`].
    #[error("the update manifest is too large")]
    TooLarge,
    /// The manifest is not valid, or has no entry for this platform.
    #[error("the update manifest is invalid: {0}")]
    BadManifest(String),
    /// The running version is not a semantic version.
    #[error("the current version is not a valid version")]
    BadVersion,
    /// The package format does not suit this OS.
    #[error("the update package format does not suit this system")]
    WrongFormat,
    /// The update could not be downloaded or its signature did not verify.
    #[error("the update could not be downloaded or verified: {0}")]
    Download(String),
    /// The update could not be put in place.
    #[error("the update could not be installed: {0}")]
    Install(String),
    /// The updated app could not be started.
    #[error("the updated app could not be started: {0}")]
    Relaunch(String),
}

/// The HTTP client for the manifest check: [`CHECK_TIMEOUT`], the device proxy, and redirects only
/// to https (or to loopback http from a loopback URL). `None` or a blank proxy keeps reqwest's
/// defaults. A proxy that is not usable is logged and ignored, the same as the bug report client.
pub fn client(proxy: Option<&str>) -> Result<reqwest::Client, UpdateError> {
    let builder = reqwest::Client::builder()
        .user_agent(format!("{}/{}", brand::APP_NAME, env!("CARGO_PKG_VERSION")))
        .timeout(CHECK_TIMEOUT)
        .redirect(redirect_policy());
    with_proxy(builder, proxy)
        .build()
        .map_err(|err| UpdateError::Network(err.without_url().to_string()))
}

/// At most five redirects, and only to https, or to loopback http when the URL was loopback http.
fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > 5 {
            return attempt.error("too many redirects");
        }
        let target = attempt.url();
        let allowed = target.scheme() == "https"
            || (target.scheme() == "http"
                && is_loopback(target)
                && attempt.previous().first().is_some_and(is_loopback));
        if allowed {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

/// Gives `builder` the device proxy, the same rule as the other HTTP clients of Lattice.
fn with_proxy(builder: reqwest::ClientBuilder, proxy: Option<&str>) -> reqwest::ClientBuilder {
    match non_blank(proxy) {
        None => builder,
        Some(url) => match check_proxy(url) {
            Ok(proxy) => builder.proxy(proxy),
            Err(err) => {
                tracing::warn!(error = %err, "proxy setting ignored, connecting directly");
                builder
            }
        },
    }
}

/// Parses a proxy setting: the shared rule, then the parser reqwest uses. The errors never carry
/// the URL.
fn check_proxy(url: &str) -> Result<reqwest::Proxy, lattice_core::api::settings::ProxyError> {
    check_proxy_url(url)?;
    reqwest::Proxy::all(url).map_err(|_| lattice_core::api::settings::ProxyError::Invalid)
}

/// Asks the manifest whether a newer version exists for this OS and architecture. `Ok(None)` when
/// the app is up to date or the server has no update (204). Refused with
/// [`UpdateError::NotAllowed`] unless [`availability`] is [`Availability::Allowed`].
pub async fn check(
    client: &reqwest::Client,
    config: &UpdaterConfig,
    current_version: &str,
) -> Result<Option<UpdateInfo>, UpdateError> {
    let availability = availability();
    if availability != Availability::Allowed {
        return Err(UpdateError::NotAllowed(availability));
    }
    let os_arch = cargo_packager_updater::target().ok_or(UpdateError::UnsupportedOs)?;
    let extract_path = extract_path()?;
    check_at(client, config, current_version, &os_arch, extract_path).await
}

/// [`check`] with the platform and the replaced path given, so the tests can inject them.
async fn check_at(
    client: &reqwest::Client,
    config: &UpdaterConfig,
    current_version: &str,
    os_arch: &str,
    extract_path: PathBuf,
) -> Result<Option<UpdateInfo>, UpdateError> {
    let (os, _arch) = os_arch.split_once('-').ok_or(UpdateError::UnsupportedOs)?;
    let manifest = expand_placeholders(&config.manifest_url, os_arch, current_version);
    let endpoint = check_manifest_url(&manifest)?;

    let response = client
        .get(endpoint.clone())
        .header(ACCEPT, "application/json")
        .send()
        .await
        .map_err(|err| UpdateError::Network(err.without_url().to_string()))?;
    let status = response.status();
    if status == StatusCode::NO_CONTENT {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(UpdateError::Status(status.as_u16()));
    }

    let mut body = Vec::new();
    let mut chunks = response.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|err| UpdateError::Network(err.without_url().to_string()))?;
        if body.len() + chunk.len() > MANIFEST_MAX_BYTES {
            return Err(UpdateError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    let release: RemoteRelease =
        serde_json::from_slice(&body).map_err(|err| UpdateError::BadManifest(err.to_string()))?;

    let current = semver::Version::parse(current_version).map_err(|_| UpdateError::BadVersion)?;
    if release.version <= current {
        return Ok(None);
    }

    let missing = || UpdateError::BadManifest(format!("no entry for {os_arch}"));
    let download_url = release
        .download_url(os_arch)
        .map_err(|_| missing())?
        .clone();
    let signature = release.signature(os_arch).map_err(|_| missing())?.clone();
    let format = release.format(os_arch).map_err(|_| missing())?;
    if !suits_os(os, format) {
        return Err(UpdateError::WrongFormat);
    }
    if has_user_info(&download_url) {
        return Err(UpdateError::InvalidUrl);
    }
    if !download_allowed(&download_url, is_loopback(&endpoint)) {
        return Err(UpdateError::InsecureUrl);
    }

    let version = release.version.to_string();
    let notes = release.notes.clone();
    let update = Update {
        config: Config {
            endpoints: vec![endpoint],
            pubkey: config.pubkey.clone(),
            windows: Some(WindowsConfig {
                installer_args: None,
                install_mode: Some(WindowsUpdateInstallMode::Passive),
            }),
        },
        body: notes.clone(),
        current_version: current_version.to_owned(),
        version: version.clone(),
        date: release.pub_date,
        target: os.to_owned(),
        extract_path,
        download_url,
        signature,
        timeout: Some(DOWNLOAD_TIMEOUT),
        headers: Default::default(),
        format,
    };
    Ok(Some(UpdateInfo {
        version,
        notes,
        update,
    }))
}

/// The package format each OS installs.
fn suits_os(os: &str, format: UpdateFormat) -> bool {
    matches!(
        (os, format),
        ("linux", UpdateFormat::AppImage)
            | ("macos", UpdateFormat::App)
            | ("windows", UpdateFormat::Nsis | UpdateFormat::Wix)
    )
}

/// The download must be https. Plain http is allowed only when both the manifest and the download
/// are loopback (tests and local servers).
fn download_allowed(download: &url::Url, manifest_is_loopback: bool) -> bool {
    match download.scheme() {
        "https" => true,
        "http" => manifest_is_loopback && is_loopback(download),
        _ => false,
    }
}

/// Downloads the update, checks its minisign signature, then installs it. The download is blocking:
/// call it from `tokio::task::spawn_blocking`. `on_progress` gets the bytes received so far and the
/// total when the server announces it. A failed signature stops before anything is installed.
///
/// On Windows the installer is started and the process exits inside the install: no later code runs.
pub fn download_and_install(
    info: &UpdateInfo,
    on_progress: impl Fn(u64, Option<u64>),
) -> Result<(), UpdateError> {
    let received = Cell::new(0_u64);
    let bytes = info
        .update
        .download_extended(
            |chunk, total| {
                received.set(received.get() + chunk as u64);
                on_progress(received.get(), total);
            },
            || {},
        )
        .map_err(|err| UpdateError::Download(crate_error_message(err)))?;
    info.update
        .install(bytes)
        .map_err(|err| UpdateError::Install(crate_error_message(err)))
}

/// The message of a crate error, without the URL a reqwest error carries.
fn crate_error_message(err: cargo_packager_updater::Error) -> String {
    match err {
        cargo_packager_updater::Error::Reqwest(err) => err.without_url().to_string(),
        other => other.to_string(),
    }
}

/// Starts the installed version: the AppImage again on Linux, a new instance of the bundle on
/// macOS. Windows needs nothing (the NSIS installer restarts the app). The caller exits the app
/// right after this returns.
///
/// The caller must drop its single-instance guard and finish its shutdown BEFORE calling this:
/// otherwise the new process forwards its start to the old one and exits.
#[cfg(target_os = "linux")]
pub fn relaunch() -> Result<(), UpdateError> {
    let appimage = extract_path()?;
    std::process::Command::new(appimage)
        .args(std::env::args_os().skip(1))
        // Set by the running AppImage's AppRun; the new AppImage sets its own.
        .env_remove("APPDIR")
        .env_remove("OWD")
        .env_remove("ARGV0")
        .spawn()
        .map(|_| ())
        .map_err(|err| UpdateError::Relaunch(err.to_string()))
}

/// Starts a new instance of the bundle with `open -n`. The caller must drop its single-instance
/// guard and finish its shutdown BEFORE calling this, as on Linux.
#[cfg(target_os = "macos")]
pub fn relaunch() -> Result<(), UpdateError> {
    let bundle = extract_path()?;
    let status = std::process::Command::new("open")
        .arg("-n")
        .arg(&bundle)
        .status()
        .map_err(|err| UpdateError::Relaunch(err.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(UpdateError::Relaunch("open refused the bundle".to_owned()))
    }
}

/// Nothing to start: the NSIS installer restarts the app after the update.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn relaunch() -> Result<(), UpdateError> {
    Ok(())
}

/// The file or folder that the update replaces: the AppImage on Linux (`APPIMAGE`), the `.app`
/// bundle on macOS, the install folder on Windows.
#[cfg(target_os = "linux")]
fn extract_path() -> Result<PathBuf, UpdateError> {
    std::env::var_os("APPIMAGE")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or(UpdateError::NotSelfUpdating)
}

/// `<App>.app/Contents/MacOS/<binary>`: the bundle is three levels above the binary.
#[cfg(target_os = "macos")]
fn extract_path() -> Result<PathBuf, UpdateError> {
    let exe = std::env::current_exe().map_err(|_| UpdateError::NotSelfUpdating)?;
    let macos_dir = exe
        .parent()
        .filter(|dir| dir.ends_with("Contents/MacOS"))
        .ok_or(UpdateError::NotSelfUpdating)?;
    let bundle = macos_dir
        .parent()
        .and_then(|contents| contents.parent())
        .ok_or(UpdateError::NotSelfUpdating)?;
    Ok(bundle.to_path_buf())
}

/// The install folder: the NSIS installer replaces the files in it.
#[cfg(target_os = "windows")]
fn extract_path() -> Result<PathBuf, UpdateError> {
    let exe = std::env::current_exe().map_err(|_| UpdateError::NotSelfUpdating)?;
    exe.parent()
        .map(PathBuf::from)
        .ok_or(UpdateError::NotSelfUpdating)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn extract_path() -> Result<PathBuf, UpdateError> {
    Err(UpdateError::UnsupportedOs)
}

#[cfg(test)]
mod tests {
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
}
