//! The interface between the UI and the OS layer. `app` builds a [`Host`] from the platform
//! services and gives it to [`crate::run`]. Plain data and callbacks only: no platform type
//! reaches this crate.

use std::future::Future;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_api::CoreHandle;
use core_api::app_lock::AppLock;
use tokio::sync::mpsc;

/// Whether the app starts at system login (the OS autostart entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartState {
    /// The OS cannot start the app at login on this platform.
    Unsupported,
    /// The app starts at login.
    Enabled,
    /// The app does not start at login.
    Disabled,
}

/// The spell check dictionaries of the system and of the app.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpellLanguages {
    /// Dictionary tags such as `en_US` the system has.
    pub available: Vec<String>,
    /// The tags of the dictionaries loaded now.
    pub active: Vec<String>,
}

/// The kinds of media device the Voice & Video tab chooses from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// An audio input.
    Microphone,
    /// An audio output.
    Speaker,
    /// A video input.
    Camera,
}

/// A microphone, speaker or camera as the OS layer lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaDevice {
    /// The identifier the OS layer opens the device with; stored as the device setting.
    pub id: String,
    /// The name to show to the user.
    pub name: String,
    /// Whether the OS uses this device by default for its kind.
    pub is_default: bool,
}

/// The answer of the host to a listing of one kind of media device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaList {
    /// This build cannot list this kind of device.
    Unsupported,
    /// The OS refused or failed the listing: the OS message.
    Failed(String),
    /// The devices of the kind, possibly none.
    Listed(Vec<MediaDevice>),
}

/// Window settings read at start-up.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowInit {
    /// Initial width in logical pixels.
    pub width: f32,
    /// Initial height in logical pixels.
    pub height: f32,
    /// Initial position in logical pixels; `None` lets the OS place the window.
    pub position: Option<(f32, f32)>,
    /// Whether the window starts maximised.
    pub maximised: bool,
    /// Whether the window starts hidden (tray start or `--hidden`).
    pub start_hidden: bool,
}

/// Geometry of the main window, reported on move and resize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowGeometry {
    /// Left edge in logical pixels; `None` when the platform does not report it.
    pub x: Option<i32>,
    /// Top edge in logical pixels; `None` when the platform does not report it.
    pub y: Option<i32>,
    /// Width in logical pixels.
    pub width: u32,
    /// Height in logical pixels.
    pub height: u32,
    /// Whether the window is maximised.
    pub maximised: bool,
}

/// An RGBA8 image read from the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixels, four bytes each (RGBA), `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// The device position the OS gave, in degrees. Plain data.
#[derive(Clone, Copy, PartialEq)]
pub struct GeoPosition {
    /// Latitude in degrees, north positive.
    pub latitude: f64,
    /// Longitude in degrees, east positive.
    pub longitude: f64,
    /// Accuracy radius in metres, when the OS gives one.
    pub accuracy_m: Option<f64>,
}

impl std::fmt::Debug for GeoPosition {
    /// The coordinates are left out: they are never logged.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeoPosition")
            .field("accuracy_m", &self.accuracy_m)
            .finish_non_exhaustive()
    }
}

/// Why the OS gave no device position: see [`Host::current_position`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionError {
    /// This build cannot read the position.
    Unsupported,
    /// The position was refused, by the user or by the system.
    Denied,
    /// The position service is missing or failed.
    Unavailable,
    /// The position service did not answer in time.
    Timeout,
}

/// An event from the OS layer (tray, second launch, notification click) for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// Show the window when hidden, hide it when shown (tray click or menu item).
    ToggleWindow,
    /// Show the window and give it focus.
    ShowWindow,
    /// Close the app lock (tray item).
    Lock,
    /// Quit the app.
    Quit,
    /// Deep links received from the command line or from a second launch.
    DeepLinks(Vec<String>),
    /// Show the window and open this room: the user clicked its desktop notification. `account` is
    /// the account the notification was for (its [`HostNotification::account_id`]), when known.
    /// `event` is the event the room opens at, when the notification was about one in particular
    /// (its [`HostNotification::event_id`]).
    OpenRoom {
        account: Option<String>,
        room: String,
        event: Option<String>,
    },
    /// The spell check dictionaries changed: the composers check their text again.
    SpellCheckReady,
}

/// A desktop notification the UI asks the OS to show. Plain text only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostNotification {
    /// The account the notification is for, as a label to name it by (phase 2b: user id hidden in
    /// streamer mode). Empty when no account is signed in.
    pub account: String,
    /// The account's user id: a click sends it back in [`HostEvent::OpenRoom`]. Empty when no
    /// account is signed in.
    pub account_id: String,
    /// The room the message is in, so a click can open it.
    pub room_id: String,
    /// The event a click opens the room at; `None` opens the room as a click on its row does.
    pub event_id: Option<String>,
    /// The room's display name, shown as the title.
    pub room_name: String,
    /// The sender's display name.
    pub sender_name: String,
    /// The message body as plain text.
    pub body: String,
    /// When `true`, the notification plays no sound.
    pub silent: bool,
}

/// The answer of a native file dialog, awaited off the UI thread (`Task::perform`).
pub type DialogFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// A bug report the Submit debug logs dialog asks the host to upload with the recent logs.
#[derive(Clone)]
pub struct RageshakeReport {
    /// What the user wrote about the problem. Never printed by `Debug`.
    pub text: String,
    /// The Matrix user id, when signed in.
    pub user_id: Option<String>,
    /// The Matrix device id, when signed in.
    pub device_id: Option<String>,
}

impl std::fmt::Debug for RageshakeReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RageshakeReport")
            .field("text", &format_args!("{} bytes", self.text.len()))
            .field("user_id", &self.user_id)
            .field("device_id", &self.device_id)
            .finish()
    }
}

/// Status of a recording in progress.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordingProgress {
    /// Length recorded so far, in milliseconds.
    pub duration_ms: u64,
    /// Loudness of the latest frame, in `0..=1`, for the live meter.
    pub level: f32,
    /// The recording reached its maximum length: the UI stops it now.
    pub full: bool,
}

/// A finished voice recording, ready to upload.
#[derive(Clone, PartialEq)]
pub struct RecordedVoice {
    /// The Ogg Opus file. Never printed by `Debug`.
    pub ogg: Vec<u8>,
    /// Length of the recorded audio, in milliseconds.
    pub duration_ms: u64,
    /// The bars of the waveform, each in `0..=1`.
    pub waveform: Vec<f32>,
}

impl std::fmt::Debug for RecordedVoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordedVoice")
            .field("ogg", &format_args!("{} bytes", self.ogg.len()))
            .field("duration_ms", &self.duration_ms)
            .field("waveform_len", &self.waveform.len())
            .finish()
    }
}

/// Status of a playback.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaybackProgress {
    /// Position of the playback head, in milliseconds.
    pub position_ms: u64,
    /// Length of the audio, in milliseconds.
    pub duration_ms: u64,
    /// Not paused and not finished.
    pub playing: bool,
    /// The audio ran out. A seek brings the playback back.
    pub finished: bool,
}

/// A recording in progress, held by the UI until it stops or cancels it. Polled from the UI
/// thread: `progress` is cheap.
pub trait HostRecording: Send {
    /// Current state.
    fn progress(&self) -> RecordingProgress;
    /// Ends the recording and returns the voice message. `Err` carries the message to show.
    fn stop(self: Box<Self>) -> Result<RecordedVoice, String>;
    /// Ends the recording and discards the audio.
    fn cancel(self: Box<Self>);
}

/// A playback in progress, held by the UI until it stops it. Polled from the UI thread:
/// `progress` is cheap.
pub trait HostPlayback: Send {
    /// Current state.
    fn progress(&self) -> PlaybackProgress;
    /// Silences the output, keeping the position.
    fn pause(&self);
    /// Resumes after `pause`.
    fn resume(&self);
    /// Moves the playback head to `position_ms`, clamped to the length. Also clears `finished`.
    fn seek(&self, position_ms: u64);
    /// Changes the playback speed (1.0 is normal; the player clamps it to a usable range).
    fn set_speed(&self, speed: f32);
    /// Stops the sound and releases the speaker.
    fn stop(self: Box<Self>);
}

/// The message of the voice calls of a build without audio support.
const UNSUPPORTED_AUDIO: &str = "voice messages are not supported in this build";

/// What the app asks the host to start and stop the cores of the accounts it runs (W14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountSlotReq {
    /// The saved account with this id (its index entry in the data directory).
    Saved(String),
    /// A new account: a core with no session, for the sign-in of the auth screen.
    Fresh,
}

/// Starts and stops the cores of the accounts the app runs. Used when the app adds or signs out
/// an account (phase 2b); the host builds the cores, since it owns the data directory.
pub struct AccountsPort {
    /// Starts the core of an account slot and returns its handle.
    pub start: Arc<dyn Fn(AccountSlotReq) -> CoreHandle + Send + Sync>,
    /// Stops a core: it is drained in the background, and nothing is sent to it afterwards.
    pub stop: Arc<dyn Fn(CoreHandle) + Send + Sync>,
}

/// The OS services the UI uses, given to [`crate::run`]. Headless when built with
/// [`Default`]: no events, no-op callbacks, no clipboard image reader or writer.
pub struct Host {
    /// Starts and stops accounts. `None` when the host runs one account only (headless, tests,
    /// gallery): adding and signing out accounts is then not offered.
    pub accounts: Option<AccountsPort>,
    /// Window settings read at start-up.
    pub window: WindowInit,
    /// The system font family the app renders with at start-up (Appearance, "Use a system font").
    /// `None` for the bundled font. A change in Appearance applies live (see
    /// `theme::fonts::set_text_family`).
    pub system_font: Option<String>,
    /// Whether the renderer of this run is the hardware (GPU) one, as the hardware acceleration
    /// setting was at start. The renderer is fixed when the window opens: the Desktop tab offers
    /// a restart when the setting no longer matches.
    pub hardware_acceleration: bool,
    /// Asks the host to start the app again once it has exited. The UI quits right after calling
    /// it. For the few settings only a new process applies (the renderer, the network proxy,
    /// the search index deletion).
    pub restart: Arc<dyn Fn() + Send + Sync>,
    /// The store of the app lock (17.12). `None` when the host has none (headless, tests, gallery):
    /// the app is then never locked and the settings do not offer it. Its calls are blocking: the UI
    /// makes them on `spawn_blocking`.
    pub app_lock: Option<Arc<dyn AppLock>>,
    /// Asks for every account to be erased at the next start (the forgotten passcode). The UI signs
    /// the accounts out, then restarts the app. Blocking: the UI calls it on `spawn_blocking`.
    pub erase_accounts: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    /// Host events (tray, second instance). Taken once by the subscription.
    pub events: Mutex<Option<mpsc::UnboundedReceiver<HostEvent>>>,
    /// Called on every move or resize of the main window.
    pub on_geometry: Arc<dyn Fn(WindowGeometry) + Send + Sync>,
    /// Called with `(count, highlight)` when the unread state changes.
    pub on_unread: Arc<dyn Fn(u32, bool) + Send + Sync>,
    /// Reads the clipboard image. Blocking: the UI calls it off the UI thread.
    pub read_clipboard_image: Arc<dyn Fn() -> Option<ClipboardImage> + Send + Sync>,
    /// Writes an image to the clipboard. Blocking: the UI calls it off the UI thread.
    pub write_clipboard_image: Arc<dyn Fn(ClipboardImage) -> Result<(), String> + Send + Sync>,
    /// Called with each desktop notification the UI wants shown. Must not block the UI thread.
    pub on_notification: Arc<dyn Fn(HostNotification) + Send + Sync>,
    /// Whether closing the window hides it (the app keeps running) instead of quitting.
    pub close_to_tray: bool,
    /// Opens the OS file picker with this title; the chosen files, empty when cancelled.
    pub pick_files: Arc<dyn Fn(String) -> DialogFuture<Vec<PathBuf>> + Send + Sync>,
    /// Opens the OS save dialog with `(title, suggested file name)`; `None` when cancelled.
    pub save_file: Arc<dyn Fn(String, String) -> DialogFuture<Option<PathBuf>> + Send + Sync>,
    /// Writes bytes to a path the user chose, readable by the current user only (secrets such
    /// as a recovery key). Blocking: the UI calls it on `spawn_blocking`.
    pub write_private_file: Arc<PrivateFileWriter>,
    /// Reads whether the app starts at system login; `Err` with the OS message when it cannot be
    /// read. Blocking: the UI calls it on `spawn_blocking`.
    pub read_autostart: Arc<dyn Fn() -> Result<AutostartState, String> + Send + Sync>,
    /// Sets whether the app starts at system login; `Err` with the OS message when refused.
    /// Blocking: the UI calls it on `spawn_blocking`.
    pub write_autostart: Arc<dyn Fn(bool) -> Result<(), String> + Send + Sync>,
    /// Whether the OS layer has a tray icon, so that closing the window can hide it there.
    pub tray_supported: bool,
    /// Shows or hides the tray icon.
    pub set_tray_visible: Arc<dyn Fn(bool) + Send + Sync>,
    /// Whether this run can list itself in the desktop's app menu (Linux, not installed by a
    /// package): the Desktop tab shows the switch only then.
    pub app_menu_supported: bool,
    /// Writes or removes the app menu entry. Does not block: the host does the file work in the
    /// background.
    pub set_app_menu_entry: Arc<dyn Fn(bool) + Send + Sync>,
    /// Lists the spell check dictionaries of the system and the ones loaded now. Blocking: it
    /// scans the dictionary folders, the UI calls it on `spawn_blocking`.
    pub spell_languages: Arc<dyn Fn() -> SpellLanguages + Send + Sync>,
    /// Applies the spell check settings: whether it is on, and the dictionary tags to load (`None`
    /// for the system languages). Loads the dictionaries in the background, then sends
    /// [`HostEvent::SpellCheckReady`]. Does not block.
    pub configure_spell_check: Arc<dyn Fn(bool, Option<Vec<String>>) + Send + Sync>,
    /// Byte ranges of the misspelled words of a text. Fast, in memory: called while a composer
    /// draws.
    pub spell_check: Arc<SpellChecker>,
    /// Up to `limit` replacements for a misspelled word, best first. In memory: called once per
    /// click on a misspelled word, not per frame.
    pub spell_suggest: Arc<SpellSuggester>,
    /// The spell check switch and dictionary tags (`None` for the system languages) stored at
    /// start, which the composers and the Desktop tab start with. `(true, None)` by default.
    pub spell_check_init: (bool, Option<Vec<String>>),
    /// Lists the microphones, speakers or cameras of one kind. Blocking: it asks the OS, the UI
    /// calls it on `spawn_blocking`. Answered by the Voice & Video tab.
    pub list_media_devices: Arc<dyn Fn(MediaKind) -> MediaList + Send + Sync>,
    /// Whether a bug report server is configured: the Help tab offers Submit debug logs only then.
    pub rageshake_enabled: bool,
    /// Uploads the report with the recent logs. `Err` carries the message to show. Does not block.
    pub submit_rageshake:
        Arc<dyn Fn(RageshakeReport) -> DialogFuture<Result<(), String>> + Send + Sync>,
    /// Whether voice recording and playback work in this build; false without the `audio` feature.
    pub audio_supported: bool,
    /// Opens the microphone chosen in settings (the default one when none is chosen) and starts a
    /// recording. Blocking: the UI calls it on `spawn_blocking`.
    pub start_recording: Arc<StartRecordingFn>,
    /// Decodes the bytes (Ogg Opus, mp3, m4a...) and starts playing them on the speaker chosen in
    /// settings. Blocking: the UI calls it on `spawn_blocking`.
    pub play_audio: Arc<PlayAudioFn>,
    /// Decodes the bytes and starts playing them at `volume` percent, on the speaker chosen in
    /// settings (custom notification sounds and their Play test). Blocking: the UI calls it on
    /// `spawn_blocking`.
    pub play_sound: Arc<PlaySoundFn>,
    /// Decodes `bytes` to check them and returns the audio length (custom notification sounds are
    /// validated on pick). Blocking: the UI calls it on `spawn_blocking`.
    pub validate_audio: Arc<ValidateAudioFn>,
    /// Whether this install updates itself (an update manifest is configured). The Help tab shows
    /// the Updates section only then, and the app checks for updates at start and every hour.
    pub updates_enabled: bool,
    /// Asks the update manifest whether a newer version is offered; `Ok(None)` when up to date.
    /// Does not block.
    pub check_update: Arc<CheckUpdateFn>,
    /// Downloads, verifies and installs the offered version (its version string). On `Ok` the UI
    /// quits so that the app can relaunch.
    pub install_update: Arc<InstallUpdateFn>,
    /// Asks the OS once for the device position. Does not block: the answer comes through the
    /// future, which may take up to about 20 s.
    pub current_position:
        Arc<dyn Fn() -> DialogFuture<Result<GeoPosition, PositionError>> + Send + Sync>,
    /// The raster tile server of the map pictures of location messages, from `config.json`. `None`
    /// (the default) draws locations without a picture: there is no default tile server.
    pub map_tiles: Option<MapTiles>,
}

/// The tile server of the map pictures: see [`Host::map_tiles`]. Its URL may hold an API key: it
/// is never shown nor logged.
#[derive(Clone, PartialEq, Eq)]
pub struct MapTiles {
    /// The XYZ URL template, with `{z}`, `{x}` and `{y}`.
    pub url_template: String,
    /// The credit under the picture, as the tile server asks. Empty when the config has none.
    pub attribution: String,
}

// The template may hold an API key: only the shape of the config is printed.
impl std::fmt::Debug for MapTiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapTiles")
            .field("attribution", &self.attribution)
            .finish_non_exhaustive()
    }
}

/// An update the manifest offers: the version to install and its release notes, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateOffer {
    /// The version offered, as written in the manifest.
    pub version: String,
    /// The release notes of this version, if the manifest has them.
    pub notes: Option<String>,
}

/// Looks for an update: see [`Host::check_update`].
pub type CheckUpdateFn =
    dyn Fn() -> DialogFuture<Result<Option<UpdateOffer>, String>> + Send + Sync;

/// Installs an offered version: see [`Host::install_update`].
pub type InstallUpdateFn = dyn Fn(String) -> DialogFuture<Result<(), String>> + Send + Sync;

/// Opens a microphone and starts a recording: see [`Host::start_recording`].
pub type StartRecordingFn = dyn Fn() -> Result<Box<dyn HostRecording>, String> + Send + Sync;

/// Decodes and plays audio bytes: see [`Host::play_audio`].
pub type PlayAudioFn = dyn Fn(Vec<u8>) -> Result<Box<dyn HostPlayback>, String> + Send + Sync;

/// Decodes and plays audio bytes at a volume in percent: see [`Host::play_sound`].
pub type PlaySoundFn = dyn Fn(Vec<u8>, u8) -> Result<Box<dyn HostPlayback>, String> + Send + Sync;

/// Decodes audio bytes and returns their length: see [`Host::validate_audio`].
pub type ValidateAudioFn = dyn Fn(&[u8]) -> Result<Duration, String> + Send + Sync;

/// Writes a file readable by the current user only: see [`Host::write_private_file`].
pub type PrivateFileWriter = dyn Fn(&Path, &[u8]) -> std::io::Result<()> + Send + Sync;

/// Finds the misspelled words of a text: see [`Host::spell_check`].
pub type SpellChecker = dyn Fn(&str) -> Vec<Range<usize>> + Send + Sync;

/// Suggests replacements for a misspelled word, at most the limit: see [`Host::spell_suggest`].
pub type SpellSuggester = dyn Fn(&str, usize) -> Vec<String> + Send + Sync;

impl Default for Host {
    fn default() -> Self {
        Self {
            accounts: None,
            window: WindowInit {
                width: 1280.0,
                height: 800.0,
                position: None,
                maximised: false,
                start_hidden: false,
            },
            system_font: None,
            hardware_acceleration: true,
            restart: Arc::new(|| {}),
            app_lock: None,
            erase_accounts: Arc::new(|| Err("unsupported".to_owned())),
            events: Mutex::new(None),
            on_geometry: Arc::new(|_| {}),
            on_unread: Arc::new(|_, _| {}),
            read_clipboard_image: Arc::new(|| None),
            write_clipboard_image: Arc::new(|_| {
                Err("writing an image to the clipboard is not supported".to_owned())
            }),
            on_notification: Arc::new(|_| {}),
            close_to_tray: false,
            pick_files: Arc::new(|_| Box::pin(async { Vec::new() })),
            save_file: Arc::new(|_, _| Box::pin(async { None })),
            write_private_file: Arc::new(|path, bytes| std::fs::write(path, bytes)),
            read_autostart: Arc::new(|| Ok(AutostartState::Unsupported)),
            write_autostart: Arc::new(|_| Err("unsupported".to_owned())),
            tray_supported: false,
            set_tray_visible: Arc::new(|_| {}),
            app_menu_supported: false,
            set_app_menu_entry: Arc::new(|_| {}),
            spell_languages: Arc::new(SpellLanguages::default),
            configure_spell_check: Arc::new(|_, _| {}),
            spell_check: Arc::new(|_| Vec::new()),
            spell_suggest: Arc::new(|_, _| Vec::new()),
            spell_check_init: (true, None),
            list_media_devices: Arc::new(|_| MediaList::Unsupported),
            rageshake_enabled: false,
            submit_rageshake: Arc::new(|_| {
                let failed: DialogFuture<Result<(), String>> =
                    Box::pin(async { Err("no bug report server".to_owned()) });
                failed
            }),
            audio_supported: false,
            start_recording: Arc::new(|| -> Result<Box<dyn HostRecording>, String> {
                Err(UNSUPPORTED_AUDIO.to_owned())
            }),
            play_audio: Arc::new(|_: Vec<u8>| -> Result<Box<dyn HostPlayback>, String> {
                Err(UNSUPPORTED_AUDIO.to_owned())
            }),
            play_sound: Arc::new(
                |_: Vec<u8>, _: u8| -> Result<Box<dyn HostPlayback>, String> {
                    Err(UNSUPPORTED_AUDIO.to_owned())
                },
            ),
            validate_audio: Arc::new(|_: &[u8]| Err(UNSUPPORTED_AUDIO.to_owned())),
            updates_enabled: false,
            check_update: Arc::new(|| {
                let failed: DialogFuture<Result<Option<UpdateOffer>, String>> =
                    Box::pin(async { Err("updates are off".to_owned()) });
                failed
            }),
            install_update: Arc::new(|_| {
                let failed: DialogFuture<Result<(), String>> =
                    Box::pin(async { Err("updates are off".to_owned()) });
                failed
            }),
            current_position: Arc::new(|| {
                let unsupported: DialogFuture<Result<GeoPosition, PositionError>> =
                    Box::pin(async { Err(PositionError::Unsupported) });
                unsupported
            }),
            map_tiles: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_voice_debug_hides_bytes() {
        let voice = RecordedVoice {
            ogg: vec![0x4f, 0x67, 0x67, 0x53],
            duration_ms: 1500,
            waveform: vec![0.5; 3],
        };
        let text = format!("{voice:?}");
        assert!(text.contains("4 bytes"));
        assert!(text.contains("duration_ms: 1500"));
        assert!(!text.contains("[79"));
    }

    #[test]
    fn default_host_has_no_audio() {
        let host = Host::default();
        assert!(!host.audio_supported);
        let recording = (host.start_recording)();
        assert!(recording.is_err());
        let playback = (host.play_audio)(Vec::new());
        assert!(playback.is_err());
        let sound = (host.play_sound)(Vec::new(), 100);
        assert!(sound.is_err());
        assert!((host.validate_audio)(&[]).is_err());
    }
}
