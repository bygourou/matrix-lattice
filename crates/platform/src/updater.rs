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

/// The marker folder test: the `.wxs` must create the folder that [`machine_installed`] looks for.
#[cfg(test)]
mod msi_marker_tests {
    use super::MSI_MARKER_DIR;
    use std::path::Path;

    #[test]
    fn msi_marker_dir_matches_wix() -> Result<(), Box<dyn std::error::Error>> {
        let wxs = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/wix/machine-install.wxs"),
        )?;
        let attribute = format!("Name=\"{MSI_MARKER_DIR}\"");
        assert!(
            wxs.contains(&attribute),
            "packaging/wix/machine-install.wxs does not contain {attribute}"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
