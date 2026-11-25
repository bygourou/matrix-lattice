//! The iced application: holds every screen, routes messages, and bridges the core's
//! events into the UI as subscriptions.

use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use futures_util::stream::{self, Stream, StreamExt};
use iced::keyboard::{self, Key};
use iced::{Element, Point, Rectangle, Size, Subscription, Task, window};
use lattice_core::api::crypto::BackupStatus;
use lattice_core::api::extras::{THEME_MAX_BYTES, ThemeText};
use lattice_core::api::media::{MediaCmd, MediaEvt, MediaRef};
use lattice_core::api::rooms::{
    Member, Membership, NotificationItem, RoomSummary, SpaceChild, SpaceScope, SpaceSummary,
};
use lattice_core::api::search::SearchCmd;
use lattice_core::api::session::PresenceState;
use lattice_core::api::settings::{
    EVENT_INDEXING, MINIMISE_TO_TRAY, SPELL_CHECK, SPELL_CHECK_LANGUAGES,
};
use lattice_core::api::timeline::{EventKey, TimelineCmd, TimelineContent, TimelineItem};
use lattice_core::api::{
    Command, CoreHandle, CryptoEvt, DeviceId, Event, EventId, ListDiff, ListKey, MxcUri, RequestId,
    RoomId, RoomsCmd, RoomsEvt, SessionCmd, SessionEvt, SettingLevel, SettingsCmd, SettingsEvt,
    UserId,
};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use crate::display_prefs::DisplayPrefs;
use crate::extensions::{ExtCtx, Extensions, SpaceBarTarget, UserMenuTarget};
use crate::host::{
    ClipboardImage, GeoPosition, Host, HostEvent, HostNotification, HostPlayback, HostRecording,
    MediaKind, MediaList, PositionError, RageshakeReport, RecordedVoice, UpdateOffer,
    WindowGeometry, WindowInit,
};
use crate::keymap::{self, Action};
use crate::permalink;
use crate::presence::{PresenceController, ResumeDetector};
use crate::screens;
use crate::screens::auth::Outcome as AuthOutcome;
use crate::screens::dialogs::Finished;
use crate::screens::dialogs::create_room::Outcome as CreateRoomOutcome;
use crate::screens::dialogs::devtools::Outcome as DevtoolsOutcome;
use crate::screens::dialogs::explore_rooms::Outcome as ExploreRoomsOutcome;
use crate::screens::dialogs::feedback::Outcome as FeedbackOutcome;
use crate::screens::dialogs::invite_unknown::{Invite, Outcome as InviteUnknownOutcome};
use crate::screens::dialogs::quick_switcher::Outcome as SwitcherOutcome;
use crate::screens::dialogs::rageshake::Outcome as RageshakeOutcome;
use crate::screens::dialogs::room_preview::Outcome as RoomPreviewOutcome;
use crate::screens::dialogs::share_room::Outcome as ShareRoomOutcome;
use crate::screens::dialogs::sign_out::Outcome as SignOutOutcome;
use crate::screens::dialogs::start_dm::Outcome as StartDmOutcome;
use crate::screens::extras::autocorrect::ComposerSlot;
use crate::screens::extras::streamer;
use crate::screens::room::tiles::VoiceAction;
use crate::screens::user_settings::appearance::{
    FONT_SCALE_KEY, HIGH_CONTRAST_KEY, Prefs, THEME_KEY,
};
use crate::screens::user_settings::desktop::{self, DesktopHost};
use crate::screens::user_settings::help::UpdateStatus;
use crate::screens::user_settings::voice;
use crate::t;
use crate::theme::{self, Mode, Variant};
use crate::widgets::avatar;
use crate::widgets::avatar_cache::{AvatarMsg, Avatars, event_avatars, list_avatars};
use crate::widgets::composer::{Attachment, MAX_ATTACHMENT_BYTES};
use crate::widgets::emoji_picker;
use crate::widgets::media::lightbox::{self, Lightbox, Picture};
use crate::widgets::media::video_player::{
    SharedPlayer, VideoClip, VideoPlayer, VideoSource, VideoView, VideoViewMessage,
};
use crate::widgets::media::voice_tile::VoiceProgress;
use crate::widgets::modal::{self, Dialog};
use crate::widgets::time::{local_zone, now_ms};
use crate::widgets::toast::{Kind, Toast};

/// The file name the recovery key is saved under; the user can change it in the save dialog.
const RECOVERY_KEY_FILE_NAME: &str = "recovery-key.txt";

/// Width of the room and user settings dialogs (their tab list and tab body), in logical pixels.
/// Element's settings dialogs are at most 980 px wide.
const SETTINGS_WIDTH: f32 = 980.0;

/// Share of the window width the settings dialogs take (Element's `90vw`).
const SETTINGS_WIDTH_SHARE: f32 = 0.9;

/// Share of the window height the settings dialogs take (Element's `80vh`).
const SETTINGS_HEIGHT_SHARE: f32 = 0.8;

/// Height of a settings dialog outside its body, in logical pixels: the glass ring, the box
/// padding, the title row and the gap under it. Estimated from the tokens, with some slack.
const SETTINGS_CHROME_HEIGHT: f32 = 160.0;

/// The shortest body of a settings dialog, in logical pixels.
const SETTINGS_MIN_BODY_HEIGHT: f32 = 320.0;

/// The size of the room and user settings dialogs in a window of `window` logical pixels: the
/// width is 90% of the window's, at most [`SETTINGS_WIDTH`]; the height is the body's, 80% of the
/// window's less the dialog chrome, at least [`SETTINGS_MIN_BODY_HEIGHT`].
fn settings_dialog_size(window: Size) -> Size {
    let width = (window.width * SETTINGS_WIDTH_SHARE).min(SETTINGS_WIDTH);
    let body = (window.height * SETTINGS_HEIGHT_SHARE - SETTINGS_CHROME_HEIGHT)
        .max(SETTINGS_MIN_BODY_HEIGHT);
    Size::new(width, body)
}

/// The display prefs the views get: while the GhostMode feature is on, our read receipts and our
/// typing notifications are off. A receipt is then sent private (the timelines send private
/// receipts when the pref is off), and no typing is sent. The account prefs are kept as they are.
fn ghost_adjusted(prefs: DisplayPrefs, ghost: bool) -> DisplayPrefs {
    DisplayPrefs {
        send_read_receipts: prefs.send_read_receipts && !ghost,
        send_typing_notifications: prefs.send_typing_notifications && !ghost,
        ..prefs
    }
}

/// How often the presence is checked, and the period the resume detection measures against.
const PRESENCE_TICK: Duration = Duration::from_secs(30);

/// How often the recording bar and the playing voice message follow the host.
const VOICE_TICK: Duration = Duration::from_millis(100);

/// The tick of a playing video: about 30 frames a second.
const VIDEO_TICK: Duration = Duration::from_millis(33);

/// How often the app looks for an update, once the first check at start is done.
const UPDATE_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// A core event receiver subscribed when the app is built, before its first command, so that
/// the events answering the first commands are not lost. Taken once by the event stream.
type EarlyEvents = Arc<Mutex<Option<broadcast::Receiver<Event>>>>;

/// The host event receiver of the app. Taken once by the host events stream.
type HostEvents = Arc<Mutex<Option<mpsc::UnboundedReceiver<HostEvent>>>>;

/// The screens of the app. Each variant has a module of the same name under `screens`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    /// Server information (`screens::server_info`).
    ServerInfo,
    /// Login, registration, SSO (`screens::auth`). Where the app starts.
    #[default]
    Auth,
    /// Window shell and navigation (`screens::shell`).
    Shell,
    /// Room list (`screens::room_list`).
    RoomList,
    /// Room timeline (`screens::room`).
    Room,
    /// Message composer (`screens::composer`).
    Composer,
    /// Device and identity verification (`screens::verification`).
    Verification,
    /// Right-hand panel (`screens::right_panel`).
    RightPanel,
    /// Threads (`screens::thread`).
    Thread,
    /// Spaces (`screens::spaces`).
    Spaces,
    /// Dialogs (`screens::dialogs`).
    Dialogs,
    /// Room settings (`screens::room_settings`).
    RoomSettings,
    /// User settings (`screens::user_settings`).
    UserSettings,
    /// Notifications (`screens::notifications`).
    Notifications,
    /// Message search (`screens::search`).
    Search,
    /// Miscellaneous screens (`screens::misc`).
    Misc,
    /// Calls (`screens::call`).
    Call,
    /// Native mods (`screens::extras`).
    Extras,
}

/// Dialogs opened over the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    /// User settings.
    UserSettings,
    /// Device verification.
    Verification,
    /// The Ctrl+K quick switcher (`screens::dialogs::quick_switcher`).
    QuickSwitcher,
    /// The create-a-room dialog (`screens::dialogs::create_room`).
    CreateRoom,
    /// The start-chat dialog (`screens::dialogs::start_dm`).
    StartDm,
    /// The explore-rooms dialog, the public room directory (`screens::dialogs::explore_rooms`).
    ExploreRooms,
    /// The preview of a room an alias link names, when we are not in it
    /// (`screens::dialogs::room_preview`).
    RoomPreview,
    /// The share-room dialog: the link of a room, to copy (`screens::dialogs::share_room`).
    ShareRoom,
    /// The debug logs dialog: notes and the recent logs sent to the bug report server
    /// (`screens::dialogs::rageshake`).
    Rageshake,
    /// The developer tools dialog of a room: its state and account data, opened by `/devtools`
    /// (`screens::dialogs::devtools`).
    Devtools,
    /// The feedback dialog: the issue tracker, and the debug logs when bug reports are configured
    /// (`screens::dialogs::feedback`).
    Feedback,
    /// The sign-out dialog: a confirmation, or a warning about the encrypted messages when key
    /// backup is not active (`screens::dialogs::sign_out`).
    SignOut,
    /// The invite-anyway warning of `/invite`: the person's profile was not found
    /// (`screens::dialogs::invite_unknown`).
    InviteUnknown,
    /// The settings of one room or space (`screens::room_settings`).
    RoomSettings,
    /// A message dialog: forward, view source, report, or create or end a poll
    /// (`screens::message_dialogs`).
    MessageDialog,
    /// The saved messages dialog, opened from the space bar (`screens::extras::saved_messages`).
    Extras,
    /// The image lightbox: a picture of the timeline, full-window (`widgets::media::lightbox`).
    Lightbox,
    /// The video view: a video of the timeline, full-window (`widgets::media::video_player`).
    Video,
}

/// A message for the app: a core event, the core stopping, or a message for one screen.
#[derive(Debug, Clone)]
pub enum Message {
    /// An event from the core.
    Core(Event),
    /// The core has stopped; nothing sent to it is handled any more.
    CoreStopped,
    /// A message of the avatar fetcher (a picture read or decoded).
    Avatar(AvatarMsg),
    /// A diff of the room list stream.
    RoomListDiff(ListDiff<RoomSummary>),
    /// An event from the OS layer (tray, second launch).
    Host(HostEvent),
    /// An event of the window, with its id: moved, resized, close requested.
    WindowEvent(window::Id, window::Event),
    /// A resize of the main window, with whether it is maximised (asked before recording, so a
    /// maximised size never replaces the normal one).
    WindowResized(iced::Size, bool),
    /// The clipboard image read for the composer, as PNG bytes; `None` when there is none.
    ClipboardImage(Option<Vec<u8>>),
    /// Dropped files were read: the attachments, then the names of the files that could not be
    /// read or are too big.
    FilesRead(Vec<Attachment>, Vec<String>),
    /// The files chosen in the file picker; empty when the dialog was cancelled.
    FilesPicked(Vec<PathBuf>),
    /// The destination chosen for a media file to save, `None` when the dialog was cancelled.
    SaveMediaTo(MediaRef, Option<PathBuf>),
    /// The destination chosen for the room keys export, `None` when the dialog was cancelled.
    KeysExportPath(Option<PathBuf>),
    /// The file chosen to import room keys from; empty when the dialog was cancelled.
    KeysImportPicked(Vec<PathBuf>),
    /// The destination chosen for the recovery key, `None` when the dialog was cancelled.
    RecoveryKeyPath(Option<PathBuf>),
    /// Whether the recovery key was written to the chosen file.
    RecoveryKeySaved(bool),
    /// A diff of a room's timeline stream, with the room it belongs to. The app drops it unless
    /// that room is the open, joined one.
    TimelineDiff(RoomId, ListDiff<TimelineItem>),
    /// A diff of the event list of a thread, with the room and the root it belongs to. The app
    /// drops it unless that thread is the open one.
    ThreadDiff(RoomId, EventId, ListDiff<TimelineItem>),
    /// A diff of the member list of a room (the open one, unless it just changed).
    MembersDiff(RoomId, ListDiff<Member>),
    /// A diff of the joined spaces, for the space bar.
    SpacesDiff(ListDiff<SpaceSummary>),
    /// A diff of the hierarchy of the explored space.
    SpaceChildrenDiff(RoomId, ListDiff<SpaceChild>),
    /// The picture chosen as the avatar of a room, as its MIME type and bytes; `None` when the
    /// file could not be used.
    RoomAvatarRead(RoomId, Option<(String, Vec<u8>)>),
    /// The picture chosen with `/roomavatar` for this room, as its MIME type and bytes; `None`
    /// when the file could not be used.
    SlashAvatarRead(RoomId, Option<(String, Vec<u8>)>),
    /// A keyboard scroll of the command help dialog, while it is open.
    HelpScroll(screens::message_dialogs::help::Scroll),
    /// The picture chosen as our own avatar, as its MIME type and bytes; `None` when the file
    /// could not be used.
    OwnAvatarRead(Option<(String, Vec<u8>)>),
    /// The quick switcher shortcut (Ctrl+K, Cmd+K on macOS) was pressed.
    OpenQuickSwitcher,
    /// An action of the toast with this id: the toast is dismissed, then the message routed.
    ToastAction(u64, Box<Message>),
    /// The open overlay is closed (scrim, close button).
    CloseOverlay,
    /// An Escape key press. `captured` tells whether a widget used the key first.
    Escape { captured: bool },
    /// A message for the image lightbox (open while `Overlay::Lightbox` is).
    Lightbox(lightbox::Message),
    /// A message for the video view (open while `Overlay::Video` is).
    Video(VideoViewMessage),
    /// The video of the video view plays: its controls and its frame follow it.
    VideoTick,
    /// The player of the video view is opened, off the UI thread, for the request its file was
    /// fetched under.
    VideoOpened(RequestId, Result<SharedPlayer, String>),
    /// The recording or the playback of a voice message runs: its bar and progress follow it.
    AudioTick,
    /// The host recorder opened for `room`; `Err` carries the message to show.
    RecordingStarted(RoomId, Result<Shared<dyn HostRecording>, String>),
    /// The recording stopped to be sent to `room`, as a reply to `in_reply_to` when there is
    /// one; `Err` carries the message to show.
    VoiceRecorded {
        room: RoomId,
        in_reply_to: Option<EventId>,
        /// The recording generation when the recording was stopped.
        generation: u64,
        result: Result<RecordedVoice, String>,
    },
    /// The player of the voice message `EventKey` opened, for the voice generation `u64` it was
    /// asked in; `Err` carries the message to show.
    VoicePlaying(EventKey, u64, Result<Shared<dyn HostPlayback>, String>),
    /// A message for the server info screen.
    ServerInfo(screens::server_info::Message),
    /// A message for the auth screen.
    Auth(screens::auth::Message),
    /// A message for the shell screen.
    Shell(screens::shell::Message),
    /// A message for the room list screen.
    RoomList(screens::room_list::Message),
    /// A message for the room screen.
    Room(screens::room::Message),
    /// A message for the composer screen.
    Composer(screens::composer::Message),
    /// A message for the composer of the open thread.
    ThreadComposer(screens::composer::Message),
    /// A message for the verification screen.
    Verification(screens::verification::Message),
    /// A message for the right panel screen.
    RightPanel(screens::right_panel::Message),
    /// A message for the thread screen.
    Thread(screens::thread::Message),
    /// A message for the spaces screen.
    Spaces(screens::spaces::Message),
    /// A message for the dialogs screen.
    Dialogs(screens::dialogs::Message),
    /// The host's answer to the debug logs upload: `Err` carries the message to show.
    RageshakeSent(u64, Result<(), String>),
    /// A message for the message dialogs (forward, view source, report).
    MessageDialogs(screens::message_dialogs::Message),
    /// The device position the share location dialog asked the host for, with the number of its
    /// ask. It carries coordinates: it is never logged.
    SharePosition(u64, Result<GeoPosition, PositionError>),
    /// A beacon of the live shares is due: the device position is asked, under a number.
    BeaconTick,
    /// The device position asked for the beacons of the live shares, under the number of its ask.
    BeaconPosition(u64, Result<GeoPosition, PositionError>),
    /// A message for the room settings screen.
    RoomSettings(screens::room_settings::Message),
    /// A message for the user settings screen.
    UserSettings(screens::user_settings::Message),
    /// A message for the notifications screen.
    Notifications(screens::notifications::Message),
    /// A message for the search screen.
    Search(screens::search::Message),
    /// Ctrl+F (Cmd+F on macOS): opens the message search when the setting allows it.
    SearchShortcut,
    /// Alt+Shift+Down (`true`) or Alt+Shift+Up (`false`): opens the next or previous room with
    /// unread messages.
    UnreadRoom(bool),
    /// The user gave input: a key press, a mouse button press, a wheel scroll, or the window
    /// gained focus. Sets the presence back to Online (see [`crate::presence`]).
    UserActivity,
    /// The presence timer ticked: sends the automatic presence, and restarts the sync after the
    /// machine slept.
    PresenceTick,
    /// The hourly update check timer ticked (see [`UPDATE_INTERVAL`]).
    UpdateTick,
    /// The update check answered. `manual` tells whether the user asked for it: only then does
    /// the Help tab show the outcome of a success or a failure.
    UpdateChecked {
        manual: bool,
        result: Result<Option<UpdateOffer>, String>,
    },
    /// The install answered: `Ok` quits the app, which the app relaunches.
    UpdateInstalled(Result<(), String>),
    /// Installs the offered version (its version string), from the toast or the Help tab.
    InstallUpdate(String),
    /// A message for the misc screen.
    Misc(screens::misc::Message),
    /// A message for the call screen.
    Call(screens::call::Message),
    /// A message for the extras screen.
    Extras(screens::extras::Message),
    /// The OS light/dark setting changed (followed while the theme is `system`).
    SystemTheme(Variant),
}

/// The whole application state.
pub struct App {
    core: Option<CoreHandle>,
    early_events: EarlyEvents,
    core_stopped: bool,
    /// The OS services. Its event receiver moved to `host_events` at start-up.
    host: Host,
    /// The host event receiver, taken once by the host subscription.
    host_events: HostEvents,
    /// Whether the main window is shown, as the app last set it.
    window_visible: bool,
    /// Whether the main window has focus, from the window events.
    window_focused: bool,
    /// Last known geometry of the main window, reported to the host on each change.
    window_geometry: WindowGeometry,
    /// Last known size of the main window in logical pixels, maximised or not (the geometry
    /// keeps the restored size while maximised).
    window_size: Size,
    /// The unread count and highlight state last reported to the host.
    last_unread: Option<(u32, bool)>,
    /// The id of the next toast this app raises (toasts need unique ids).
    next_toast_id: u64,
    /// The screen currently shown.
    pub screen: Screen,
    /// The dialog open over the shell, if any.
    pub overlay: Option<Overlay>,
    /// Extension registries (menus, tabs, slots) filled by the workstreams.
    pub extensions: Extensions,
    /// State of the server info screen.
    pub server_info: screens::server_info::State,
    /// State of the auth screen.
    pub auth: screens::auth::State,
    /// State of the shell screen.
    pub shell: screens::shell::State,
    /// State of the room list screen.
    pub room_list: screens::room_list::State,
    /// A room opened before the room list had it (a room just upgraded). It is opened when a
    /// room-list diff brings it in. A new explicit open of another room forgets it.
    pending_open: Option<RoomId>,
    /// The room preview asked for by an alias permalink, with the alias and the servers of the
    /// link. A new click replaces it.
    pending_alias: Option<(RequestId, String, Vec<String>)>,
    /// The room whose link the room list's "Copy room link" asked the alias of, with the servers
    /// of the link. The answer (or an error) copies the link; a new copy replaces it.
    pending_link: Option<(RequestId, RoomId, Vec<String>)>,
    /// State of the room screen.
    pub room: screens::room::State,
    /// State of the composer screen.
    pub composer: screens::composer::State,
    /// State of the composer of the open thread (its room and root are the thread's).
    pub thread_composer: screens::composer::State,
    /// The text revision of each composer (room, thread) last given to the Autocorrect check.
    autocorrect_revisions: [Option<u64>; 2],
    /// The text replacement rules revision last given to the composers (see
    /// [`screens::extras::State::text_rules_revision`]).
    text_rules_revision: Option<u64>,
    /// Whether the display prefs the views hold were adjusted for hiding the activity (see
    /// [`App::ghost_hides_activity`]).
    ghost_applied: bool,
    /// The media saves asked of the core and not answered yet.
    saves: HashSet<RequestId>,
    /// The picture of the lightbox, while it is open (`Overlay::Lightbox`).
    lightbox: Option<Lightbox>,
    /// The video of the video view, while it is open (`Overlay::Video`).
    video: Option<VideoView>,
    /// The voice recording in progress, from the attach menu to its send or cancel.
    recording: Option<ActiveRecording>,
    /// The voice message playing: one at a time.
    playback: Option<ActivePlayback>,
    /// The download of a voice message to play, asked of the core and not answered yet.
    voice_fetch: Option<(RequestId, EventKey)>,
    /// Counts the voice targets (a new message to play, a stop, a room change): an answer from an
    /// older generation is stale and its player is stopped.
    voice_generation: u64,
    /// Counts the recording stops (logout, room change): a clip stopped before it counts as
    /// stale and is dropped.
    recording_generation: u64,
    /// A recorder is being opened: no second one starts until it answers.
    recording_pending: bool,
    /// The room the voice state belongs to, as the last flush saw it.
    voice_room: Option<RoomId>,
    /// The signed-in user, once the session is known (room settings need its server).
    own_user: Option<UserId>,
    /// The device of the signed-in session, once known (sent with a bug report).
    own_device: Option<DeviceId>,
    /// Our display name, read after login and kept up to date by the profile events. Shown in
    /// the user menu.
    own_name: Option<String>,
    /// Our avatar, from the same profile reads as the display name. Used by the home page.
    own_avatar: Option<MxcUri>,
    /// The avatars the screens show, asked of the core once each. Their pictures are read from
    /// the store of `avatar_cache` when a screen is drawn.
    avatars: Avatars,
    /// The read of the saved message search setting, sent after login, until it is answered.
    indexing_read: Option<RequestId>,
    /// The message search value last sent to the core, to skip an identical one. Reset at logout.
    indexing_sent: Option<bool>,
    /// The account display settings the timelines read (see [`crate::display_prefs`]). Reset at
    /// logout, read again after login.
    display_prefs: DisplayPrefs,
    /// The read of the account settings sent after login, until it is answered.
    display_read: Option<RequestId>,
    /// The read of the device settings (the link previews) sent after login, until it is answered.
    display_device_read: Option<RequestId>,
    /// The spell check setting as the last change set it (the default until a change comes).
    spell_check_enabled: bool,
    /// The spell check dictionaries as the last change set them; `None` for the system languages.
    spell_check_languages: Option<Vec<String>>,
    /// State of the verification screen.
    pub verification: screens::verification::State,
    /// State of the right panel screen.
    pub right_panel: screens::right_panel::State,
    /// State of the thread screen.
    pub thread: screens::thread::State,
    /// State of the spaces screen.
    pub spaces: screens::spaces::State,
    /// State of the dialogs screen.
    pub dialogs: screens::dialogs::State,
    /// State of the message dialogs (forward, view source, report).
    pub message_dialogs: screens::message_dialogs::State,
    /// The live location shares the user runs: their beacons (M5d). `flush` starts them from the
    /// share location dialog.
    pub live_shares: screens::room::live_share::LiveShares,
    /// The profile look-ups of `/invite` the app waits for, with the invite each one is for. The
    /// look-up is sent when the Preferences ask for it (see `App::invite`).
    invite_checks: Vec<(RequestId, Invite)>,
    /// State of the room settings screen.
    pub room_settings: screens::room_settings::State,
    /// State of the user settings screen.
    pub user_settings: screens::user_settings::State,
    /// State of the notifications screen.
    pub notifications: screens::notifications::State,
    /// State of the search screen.
    pub search: screens::search::State,
    /// State of the misc screen.
    pub misc: screens::misc::State,
    /// State of the call screen.
    pub call: screens::call::State,
    /// State of the extras screen.
    pub extras: screens::extras::State,
    /// The appearance settings (theme, high contrast, text size), as applied to the views.
    pub appearance: Prefs,
    /// The OS light/dark setting, used while the theme is `system`.
    system_variant: Variant,
    /// Our presence, sent as the user goes idle or active (see [`crate::presence`]).
    presence: PresenceController,
    /// Notices a resume after the machine slept, to restart the sync.
    resume: ResumeDetector,
    /// The update status, `None` when the host has no updates. The Help tab shows it.
    update: Option<UpdateStatus>,
    /// Whether the first update check ran: it runs at the first entry into the shell.
    update_started: bool,
    /// The version the last update toast was raised for, so that each version gets one toast.
    update_toasted: Option<String>,
    /// The last offer the manifest made, kept apart from the status: an install checks it.
    update_offer: Option<UpdateOffer>,
    /// Whether a check is running: at most one runs at a time.
    update_in_flight: bool,
    /// Whether a manual check asked while an automatic one ran: its answer counts as manual.
    update_manual_pending: bool,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("screen", &self.screen)
            .field("core_stopped", &self.core_stopped)
            .finish_non_exhaustive()
    }
}

/// A host recorder or player, shared between the update loop and the background job that stops
/// it. The job takes it out with [`Shared::take`]; an empty slot means it was already stopped.
pub struct Shared<T: ?Sized>(Arc<Mutex<Option<Box<T>>>>);

impl<T: ?Sized> Shared<T> {
    fn new(object: Box<T>) -> Self {
        Self(Arc::new(Mutex::new(Some(object))))
    }

    /// Runs `read` on the object, `None` once it was taken.
    fn with<R>(&self, read: impl FnOnce(&T) -> R) -> Option<R> {
        let slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.as_deref().map(read)
    }

    fn take(&self) -> Option<Box<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl<T: ?Sized> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: ?Sized> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared").finish_non_exhaustive()
    }
}

/// The voice recording in progress: its recorder and the room the message goes to.
struct ActiveRecording {
    recorder: Shared<dyn HostRecording>,
    room: RoomId,
}

/// The voice message playing, and its player.
struct ActivePlayback {
    key: EventKey,
    player: Shared<dyn HostPlayback>,
}

/// Opens the player of a fetched video on a blocking thread: GStreamer starts and scans its plugins
/// on the first open, which takes seconds. The result comes back as `Message::VideoOpened`.
fn open_video_player(request: RequestId, source: VideoSource) -> Task<Message> {
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || VideoPlayer::open(source)).await {
                Ok(Ok(player)) => Ok(SharedPlayer::new(player)),
                Ok(Err(error)) => Err(error),
                Err(error) => Err(error.to_string()),
            }
        },
        move |result| Message::VideoOpened(request, result),
    )
}

/// Stops a recorder that is no longer wanted. Closing the microphone may block, so it runs off
/// the update loop, detached.
fn cancel_host_recorder(recorder: &Shared<dyn HostRecording>) {
    if let Some(recorder) = recorder.take() {
        tokio::task::spawn_blocking(move || recorder.cancel());
    }
}

/// Stops a player that is no longer wanted, off the update loop, detached.
fn stop_host_player(player: &Shared<dyn HostPlayback>) {
    if let Some(player) = player.take() {
        tokio::task::spawn_blocking(move || player.stop());
    }
}

/// Waits for a player opened off the update loop, then makes it the voice message of `key`, if
/// the voice generation `generation` is still the current one.
fn playback_task(
    job: tokio::task::JoinHandle<Result<Shared<dyn HostPlayback>, String>>,
    key: EventKey,
    generation: u64,
) -> Task<Message> {
    Task::perform(
        async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
        move |result| Message::VoicePlaying(key, generation, result),
    )
}

impl App {
    /// A new app on the auth screen, connected to `core` when there is one, with no OS services.
    pub fn new(core: Option<CoreHandle>) -> Self {
        Self::with_host(core, Host::default())
    }

    /// A new app on the auth screen, connected to `core` when there is one, with the OS services
    /// of `host`. Takes the host event receiver out of `host`.
    pub fn with_host(core: Option<CoreHandle>, mut host: Host) -> Self {
        let early_events = Arc::new(Mutex::new(core.as_ref().map(CoreHandle::subscribe)));
        let host_events = Arc::new(Mutex::new(
            host.events
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        ));
        let init = &host.window;
        let window_geometry = WindowGeometry {
            x: init.position.map(|(x, _)| x.round() as i32),
            y: init.position.map(|(_, y)| y.round() as i32),
            width: init.width.round() as u32,
            height: init.height.round() as u32,
            maximised: init.maximised,
        };
        let window_size = Size::new(init.width, init.height);
        let window_visible = !init.start_hidden;
        // The OS is asked only when there is a core (the real run): tests stay off the OS.
        let system_variant = if core.is_some() {
            theme::detect_system()
        } else {
            Variant::Light
        };
        let (spell_check_enabled, spell_check_languages) = host.spell_check_init.clone();
        let mut app = Self {
            core,
            early_events,
            core_stopped: false,
            host,
            host_events,
            window_visible,
            window_focused: false,
            window_geometry,
            window_size,
            last_unread: None,
            next_toast_id: 0,
            screen: Screen::default(),
            overlay: None,
            extensions: Extensions::new(),
            server_info: Default::default(),
            auth: Default::default(),
            shell: Default::default(),
            room_list: Default::default(),
            pending_open: None,
            pending_alias: None,
            pending_link: None,
            room: Default::default(),
            composer: Default::default(),
            thread_composer: screens::composer::State::for_thread(),
            autocorrect_revisions: [None, None],
            text_rules_revision: None,
            ghost_applied: false,
            saves: HashSet::new(),
            lightbox: None,
            video: None,
            recording: None,
            playback: None,
            voice_fetch: None,
            voice_generation: 0,
            recording_generation: 0,
            recording_pending: false,
            voice_room: None,
            own_user: None,
            own_device: None,
            own_name: None,
            own_avatar: None,
            avatars: Avatars::default(),
            indexing_read: None,
            indexing_sent: None,
            display_prefs: DisplayPrefs::default(),
            display_read: None,
            display_device_read: None,
            spell_check_enabled,
            spell_check_languages,
            verification: Default::default(),
            right_panel: Default::default(),
            thread: Default::default(),
            spaces: Default::default(),
            dialogs: Default::default(),
            message_dialogs: Default::default(),
            live_shares: screens::room::live_share::LiveShares::default(),
            invite_checks: Vec::new(),
            room_settings: Default::default(),
            user_settings: Default::default(),
            notifications: Default::default(),
            search: Default::default(),
            misc: Default::default(),
            call: Default::default(),
            extras: Default::default(),
            appearance: Prefs::default(),
            system_variant,
            presence: PresenceController::new(Instant::now()),
            resume: ResumeDetector::new(SystemTime::now()),
            update: None,
            update_started: false,
            update_toasted: None,
            update_offer: None,
            update_in_flight: false,
            update_manual_pending: false,
        };
        app.user_settings.set_rageshake(app.host.rageshake_enabled);
        app.room.set_map_tiles(app.host.map_tiles.clone());
        let update = app.host.updates_enabled.then_some(UpdateStatus::Idle);
        app.set_update_status(update);
        app.composer
            .set_spell_checker(Some(app.host.spell_check.clone()));
        app.thread_composer
            .set_spell_checker(Some(app.host.spell_check.clone()));
        app.composer
            .set_spell_suggester(Some(app.host.spell_suggest.clone()));
        app.thread_composer
            .set_spell_suggester(Some(app.host.spell_suggest.clone()));
        if app.core.is_some() {
            // The appearance settings are read before the first view, the auth screen included.
            for key in [THEME_KEY, HIGH_CONTRAST_KEY, FONT_SCALE_KEY] {
                app.send(Command::Settings(SettingsCmd::Get {
                    request: RequestId::next(),
                    key: key.to_owned(),
                    level: SettingLevel::Device,
                }));
            }
            app.auth.init();
            // No intent can be queued before the first message, so the startup flush starts no task.
            let _ = app.flush();
        }
        app
    }

    /// Sends a command to the core. Returns `false` (with a warning) when there is no core or
    /// the core has stopped: the command is dropped.
    pub fn send(&self, cmd: Command) -> bool {
        match &self.core {
            Some(core) => match core.send(cmd) {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!(%err, "command dropped");
                    false
                }
            },
            None => {
                tracing::warn!("command dropped: no core connected");
                false
            }
        }
    }

    /// Forgets the live shares of the rooms the user is no longer joined to (left, kicked or banned
    /// elsewhere). Nothing is sent for them: the room is out of the user's reach.
    fn end_shares_of_unjoined_rooms(&mut self) {
        for room in self.live_shares.rooms() {
            let joined = self
                .room_list
                .rooms()
                .iter()
                .any(|summary| summary.id == room && summary.membership == Membership::Joined);
            if !joined {
                self.live_shares.leave(&room);
            }
        }
    }

    /// Sends a command a screen queued. A room the user leaves stops the live share run there
    /// first: the stop is sent before the leave, while the core still knows the room.
    fn send_queued(&mut self, cmd: Command) {
        if let Command::Rooms(RoomsCmd::Leave { room, .. }) = &cmd {
            self.live_shares.stop(room);
            for stop in self.live_shares.take_outbox() {
                self.send(stop);
            }
        }
        self.send(cmd);
    }

    /// Sends the presence the controller returned, if any. Nothing waits for the answer: a failed
    /// one is not tracked, and only shows in the trace.
    fn send_presence(&self, state: Option<PresenceState>) {
        if let Some(state) = state {
            self.send(Command::Session(SessionCmd::SetPresence {
                request: RequestId::next(),
                state,
                status_msg: None,
            }));
        }
    }

    /// Forces the presence the status control chose (W10 10.6), with its status message, or gives
    /// the presence back to the idle logic with `None`. The controller only tracks the state, and
    /// Away and Busy are both Unavailable: the state is always sent again, so the message is too.
    fn apply_forced_presence(&mut self, forced: Option<(PresenceState, Option<String>)>) {
        let now = Instant::now();
        self.presence.reset(now);
        let state = self
            .presence
            .force(now, forced.as_ref().map(|(state, _)| *state));
        let status_msg = forced.and_then(|(_, status_msg)| status_msg);
        if let Some(state) = state {
            self.send(Command::Session(SessionCmd::SetPresence {
                request: RequestId::next(),
                state,
                status_msg,
            }));
        }
    }

    /// Clears the forced presence at logout: nothing stays forced for the next account, and
    /// nothing is sent at logout.
    fn clear_forced_presence(&mut self) {
        let now = Instant::now();
        let _ = self.presence.force(now, None);
        self.presence.reset(now);
    }

    /// Handles a message and returns the follow-up work.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.route(message);
        let outcome = self.auth_outcome();
        let flushed = self.flush();
        Task::batch([task, outcome, flushed])
    }

    /// Switches screen when the auth flow has ended: into the shell when signed in, back to
    /// the auth screen when the session is gone.
    fn auth_outcome(&mut self) -> Task<Message> {
        match self.auth.take_outcome() {
            Some(AuthOutcome::SignedIn(_)) => self.enter_shell(),
            Some(AuthOutcome::ShowAuth) => {
                self.screen = Screen::Auth;
                self.overlay = None;
                self.extras.overlay_closed();
                self.shell.reset_session();
                self.room.close();
                self.thread.close();
                self.thread_composer.set_room(None);
                self.dialogs.quick_switcher.close();
                self.dialogs.create_room.close();
                self.dialogs.start_dm.close();
                self.dialogs.explore_rooms.close();
                self.dialogs.room_preview.close();
                self.dialogs.sign_out.close();
                self.room_settings.close();
                self.user_settings.close();
                self.spaces.reset();
                self.clear_forced_presence();
                self.live_shares.clear();
                Task::none()
            }
            None => Task::none(),
        }
    }

    /// Enters the shell: starts the sync and asks the shell and the room list for what they
    /// need to show. Does nothing when the shell is already shown.
    pub fn enter_shell(&mut self) -> Task<Message> {
        if self.screen == Screen::Shell {
            return Task::none();
        }
        self.screen = Screen::Shell;
        // Time spent outside the shell is not a sleep: the wall clock is taken again.
        self.resume = ResumeDetector::new(SystemTime::now());
        self.send(Command::Rooms(RoomsCmd::StartSync));
        self.shell.init();
        self.room_list.init();
        self.extras.init();
        // The features are unknown again for this session: the views hide the activity until read.
        self.push_display_prefs();
        self.composer.load_prefs();
        // The emoji catalogue is parsed off the UI thread, before the first `:` or picker.
        let prewarm = Task::future(async {
            let _ = tokio::task::spawn_blocking(emoji_picker::data::prewarm).await;
        })
        .discard();
        // The first update check runs once, at the first entry into the shell.
        let update = if self.update_started {
            Task::none()
        } else {
            self.update_started = true;
            self.check_for_update(false)
        };
        Task::batch([prewarm, update, self.flush()])
    }

    /// Applies an appearance setting that a core event carries (answer or change) to the
    /// settings, and to the active tokens when it changed the look.
    fn apply_appearance(&mut self, event: &Event) {
        let (key, value) = match event {
            Event::Settings(
                SettingsEvt::Value {
                    key,
                    level: SettingLevel::Device,
                    value,
                    ..
                }
                | SettingsEvt::Changed {
                    key,
                    level: SettingLevel::Device,
                    value,
                },
            ) => (key, value),
            _ => return,
        };
        if self.appearance.apply(key, value.as_ref()) {
            self.apply_theme();
        }
    }

    /// Asks the saved message search setting, once the account is known. Its answer starts or
    /// stops the local index (see [`App::apply_indexing`]).
    /// Queues the read of our own profile, for the user menu. Its answer is
    /// [`SessionEvt::OwnProfile`].
    fn read_own_profile(&mut self) {
        self.send(Command::Session(SessionCmd::GetOwnProfile {
            request: RequestId::next(),
        }));
    }

    fn read_indexing(&mut self) {
        let request = RequestId::next();
        self.indexing_read = Some(request);
        self.send(Command::Settings(SettingsCmd::Get {
            request,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
        }));
    }

    /// Sends the message search setting to the core: the saved value after login (the answer to
    /// [`App::read_indexing`]), then each change of it. A failed read counts as the default (on),
    /// and a value identical to the one sent last is not sent again.
    fn apply_indexing(&mut self, event: &Event) {
        let enabled = match event {
            Event::Settings(SettingsEvt::Value {
                request,
                key,
                level: SettingLevel::Device,
                value,
            }) if key == EVENT_INDEXING && self.indexing_read == Some(*request) => {
                self.indexing_read = None;
                screens::user_settings::security::indexing_enabled(value.as_ref())
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.indexing_read == Some(*request) => {
                self.indexing_read = None;
                screens::user_settings::security::indexing_enabled(None)
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value,
            }) if key == EVENT_INDEXING => {
                screens::user_settings::security::indexing_enabled(value.as_ref())
            }
            _ => return,
        };
        if self.indexing_sent == Some(enabled) {
            return;
        }
        self.indexing_sent = Some(enabled);
        self.send(Command::Search(SearchCmd::SetIndexing { enabled }));
    }

    /// Asks the account and the device display settings, once the account is known. Their answers,
    /// or failed reads, set them (see [`App::apply_display_prefs`]).
    fn read_display_prefs(&mut self) {
        let request = RequestId::next();
        self.display_read = Some(request);
        self.send(Command::Settings(SettingsCmd::GetAll {
            request,
            level: SettingLevel::Account,
        }));
        let request = RequestId::next();
        self.display_device_read = Some(request);
        self.send(Command::Settings(SettingsCmd::GetAll {
            request,
            level: SettingLevel::Device,
        }));
    }

    /// Applies a display setting that a core event carries: the answers to
    /// [`App::read_display_prefs`] (a failed read keeps the defaults of its fields) or a change of
    /// one setting, of the account or of the device. The views get the new values at once.
    fn apply_display_prefs(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Account,
                values,
            }) if self.display_read == Some(*request) => {
                self.display_read = None;
                self.display_prefs.set_account_values(values);
            }
            Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Device,
                values,
            }) if self.display_device_read == Some(*request) => {
                self.display_device_read = None;
                self.display_prefs.from_device_values(values);
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.display_read == Some(*request) => {
                self.display_read = None;
                self.display_prefs.set_account_values(&BTreeMap::new());
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.display_device_read == Some(*request) => {
                self.display_device_read = None;
                self.display_prefs.from_device_values(&BTreeMap::new());
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Account,
                value,
            }) => {
                if !self.display_prefs.apply(key, value.as_ref()) {
                    return;
                }
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value,
            }) => {
                if !self.display_prefs.apply_device(key, value.as_ref()) {
                    return;
                }
            }
            _ => return,
        }
        self.push_display_prefs();
    }

    /// Hands the account display settings to the room and the thread views, and to the room and
    /// thread composers, adjusted by the GhostMode feature. The room list's "mark as read" receipt
    /// follows the same adjusted setting.
    ///
    /// A request-less features push wins over a change still in flight (see the extras screen).
    fn push_display_prefs(&mut self) {
        let ghost = self.ghost_hides_activity();
        let prefs = ghost_adjusted(self.display_prefs, ghost);
        self.ghost_applied = ghost;
        self.room.set_prefs(prefs);
        self.thread.set_prefs(prefs);
        self.composer.set_prefs(prefs);
        self.thread_composer.set_prefs(prefs);
        self.search.set_prefs(prefs);
        self.room_list
            .set_private_receipts(!prefs.send_read_receipts);
        self.spaces.set_private_receipts(!prefs.send_read_receipts);
        self.room_list
            .set_developer_mode(self.display_prefs.developer_mode);
        self.dialogs
            .explore_rooms
            .set_show_nsfw(self.display_prefs.show_nsfw_public_rooms);
    }

    /// Whether our read receipts and typing notifications are hidden now. Fails closed: until the
    /// features are read after login, they are hidden as if GhostMode were on, so the first moments
    /// of a session never leak them. The trade-off: a user with GhostMode off loses the typing
    /// notices and gets private receipts for that short window. Once the features are answered, or
    /// the read failed for good, the last known GhostMode value counts (off by default). Presence
    /// does not use this: it follows the GhostMode value only.
    fn ghost_hides_activity(&self) -> bool {
        self.extras.ghost_mode_on() || self.extras.ghost_unknown()
    }

    /// Hands the display prefs again when the activity hiding changed since they were last given
    /// (the toggle, the features read or answered, a refused change).
    fn sync_ghost_mode(&mut self) {
        if self.ghost_hides_activity() != self.ghost_applied {
            self.push_display_prefs();
        }
    }

    /// The invites of the room list: the bulk options of the Security & Privacy tab answer them.
    fn invites(&self) -> Vec<RoomId> {
        self.room_list
            .rooms()
            .iter()
            .filter(|room| room.membership == Membership::Invited)
            .map(|room| room.id.clone())
            .collect()
    }

    /// Applies a device setting of the Desktop tab that a change carries: the tray icon (and close
    /// to tray), the spell check and its dictionaries. The values read when the tab opens are not
    /// applied here: only changes are.
    fn apply_desktop(&mut self, event: &Event) {
        let Event::Settings(SettingsEvt::Changed {
            key,
            level: SettingLevel::Device,
            value,
        }) = event
        else {
            return;
        };
        if key == MINIMISE_TO_TRAY.key {
            let on = MINIMISE_TO_TRAY.read(value.as_ref());
            // Closing hides the window only where there is a tray icon to bring it back.
            self.host.close_to_tray = on && self.host.tray_supported;
            (self.host.set_tray_visible)(on);
        } else if key == SPELL_CHECK.key {
            self.spell_check_enabled = SPELL_CHECK.read(value.as_ref());
            self.configure_spell_check();
        } else if key == SPELL_CHECK_LANGUAGES {
            self.spell_check_languages = desktop::stored_languages(value.as_ref());
            self.configure_spell_check();
        }
    }

    /// Gives the host the spell check settings: whether it is on, and the dictionaries to load.
    fn configure_spell_check(&self) {
        (self.host.configure_spell_check)(
            self.spell_check_enabled,
            self.spell_check_languages.clone(),
        );
    }

    /// Makes the tokens of the appearance settings the active ones. Views built after the call
    /// use them, and iced draws with the matching theme (see [`run`]).
    fn apply_theme(&mut self) {
        // The Themes mod stacks its themes over the base tokens: it keeps that result for the
        // base given here, so the stacking is not repeated on each view (see `themes::State`).
        let base = self.appearance.tokens(self.system_variant);
        self.extras.set_theme_base(&base);
        // The active tokens are process-wide: unit tests run in parallel and read them, so
        // they never change them from here.
        if cfg!(test) {
            return;
        }
        theme::set_active(self.theme_tokens());
    }

    /// The tokens to show: those the appearance settings give (the theme (`system` follows the
    /// OS variant), high contrast and the text size), with the enabled Themes stacked over them.
    fn theme_tokens(&self) -> theme::Tokens {
        self.extras
            .themed(self.appearance.tokens(self.system_variant))
    }

    /// Passes a message to the screen it is for.
    fn route(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Core(event) => {
                // The debug form of a decrypted voice message would print its audio bytes.
                if !matches!(event, Event::Media(MediaEvt::FetchedBytes { .. })) {
                    tracing::trace!(?event, "core event");
                }
                // The mods read every event (features, room names, badges), not only Extras.
                self.extras.on_event(&event);
                if let Event::Rooms(RoomsEvt::Notification(item)) = &event {
                    self.show_notification(item);
                }
                self.save_answer(&event);
                self.upgrade_invites_answer(&event);
                let alias = self.alias_answer(&event);
                let link = self.link_answer(&event);
                let lightbox = self.lightbox_answer(&event);
                let video = self.video_answer(&event);
                let voice = self.voice_answer(&event);
                self.apply_appearance(&event);
                self.apply_indexing(&event);
                self.apply_display_prefs(&event);
                self.apply_desktop(&event);
                let avatar = self.avatar_answer(&event);
                self.want_avatars(event_avatars(&event));
                if matches!(event, Event::Session(SessionEvt::LoggedOut { .. })) {
                    self.indexing_sent = None;
                    self.own_name = None;
                    self.own_avatar = None;
                    self.avatars.clear();
                    // A bug report sent after the logout must not name the last account.
                    self.own_device = None;
                    self.display_prefs = DisplayPrefs::default();
                    self.display_read = None;
                    self.display_device_read = None;
                    self.clear_forced_presence();
                    self.live_shares.clear();
                    self.push_display_prefs();
                    // The results of the last account are not kept.
                    self.search = screens::search::State::default();
                    // Recordings and playbacks of the last account stop with it.
                    self.stop_voice();
                    // The video of the last account is not played on.
                    self.close_video();
                }
                // The people list needs the own user's power level for kick and ban.
                if let Event::Session(
                    SessionEvt::Restored { account, .. } | SessionEvt::LoggedIn { account, .. },
                ) = &event
                {
                    self.right_panel.set_own_user(Some(account.user_id.clone()));
                    self.spaces.set_own_user(Some(&account.user_id));
                    // The live shares of a previous user are not the new user's: they are dropped.
                    if self.own_user.as_ref() != Some(&account.user_id) {
                        self.live_shares.clear();
                    }
                    self.own_user = Some(account.user_id.clone());
                    self.own_device = Some(account.device_id.clone());
                    self.read_indexing();
                    self.read_display_prefs();
                    self.read_own_profile();
                }
                if let Event::Session(SessionEvt::OwnProfile {
                    display_name,
                    avatar,
                    ..
                }) = &event
                {
                    self.own_name = display_name.clone();
                    self.own_avatar = avatar.clone();
                }
                // The home page greets the session: its user and display name, none after the logout.
                if matches!(
                    event,
                    Event::Session(
                        SessionEvt::Restored { .. }
                            | SessionEvt::LoggedIn { .. }
                            | SessionEvt::LoggedOut { .. }
                            | SessionEvt::OwnProfile { .. }
                    )
                ) {
                    self.room.set_me(self.session_me());
                }
                self.server_info.on_event(&event);
                self.auth.on_event(&event);
                self.shell.on_event(&event);
                self.room_list.on_event(&event);
                let room = self.room.on_event(&event).map(Message::Room);
                if matches!(event, Event::Rooms(RoomsEvt::PinnedEvents { .. })) {
                    self.thread.set_pinned(self.room.pinned().clone());
                }
                let thread = self.thread.on_event(&event).map(Message::Thread);
                self.dialogs.quick_switcher.on_event(&event);
                self.dialogs.on_event(&event);
                self.answer_invite_check(&event);
                self.message_dialogs.on_event(&event);
                self.live_shares.on_answer(&event);
                self.verification.on_event(&event);
                let composer = self.composer.on_event(&event).map(Message::Composer);
                let thread_composer = self
                    .thread_composer
                    .on_event(&event)
                    .map(Message::ThreadComposer);
                self.right_panel.on_event(&event);
                self.room_settings.on_event(&event);
                if let Event::Crypto(CryptoEvt::Status(status)) = &event {
                    self.user_settings.set_crypto_status(Some(*status));
                }
                self.user_settings.on_event(&event);
                self.spaces.on_event(&event);
                let search = self.search.on_event(&event).map(Message::Search);
                Task::batch([
                    room,
                    thread,
                    composer,
                    thread_composer,
                    search,
                    alias,
                    link,
                    lightbox,
                    video,
                    voice,
                    avatar,
                ])
            }
            Message::ToastAction(id, message) => {
                let dismissed = self
                    .shell
                    .update(screens::shell::Message::DismissToast(id))
                    .map(Message::Shell);
                Task::batch([dismissed, self.route(*message)])
            }
            Message::CoreStopped => {
                self.core_stopped = true;
                // A logout in flight will not be answered: the sign-out dialog stops waiting.
                self.dialogs.sign_out.core_stopped();
                tracing::error!("the core has stopped");
                Task::none()
            }
            Message::SystemTheme(variant) => {
                self.system_variant = variant;
                // Only a theme that follows the system changes the look.
                if self.appearance.mode == Mode::System {
                    self.apply_theme();
                }
                Task::none()
            }
            Message::Avatar(msg) => self.avatars.update(msg).map(Message::Avatar),
            Message::RoomListDiff(diff) => {
                self.want_avatars(list_avatars(&diff));
                let task = self.room_list.on_diff(diff).map(Message::RoomList);
                self.end_shares_of_unjoined_rooms();
                if self.search.is_open() {
                    self.search.set_rooms(self.room_list.rooms());
                }
                let opening = self.open_pending();
                self.refresh_open_room();
                self.notify_unread();
                Task::batch([task, opening])
            }
            Message::Host(event) => self.host_event(event),
            Message::WindowEvent(id, event) => self.window_event(id, event),
            Message::WindowResized(size, maximised) => {
                // A minimised window reports 0x0: keep the last real size.
                if size.width < 1.0 || size.height < 1.0 {
                    return Task::none();
                }
                self.window_size = size;
                if !maximised {
                    self.window_geometry.width = size.width.round() as u32;
                    self.window_geometry.height = size.height.round() as u32;
                }
                self.window_geometry.maximised = maximised;
                self.report_geometry();
                Task::none()
            }
            Message::ClipboardImage(Some(png)) => self
                .composer
                .add_attachment(Attachment::new("clipboard.png", "image/png", png))
                .map(Message::Composer),
            Message::FilesRead(read, failed) => {
                if !failed.is_empty() {
                    let names = failed.join(", ");
                    self.error_toast(t!("w6-app-files-unreadable", names = names.as_str()));
                }
                let tasks: Vec<_> = read
                    .into_iter()
                    .map(|file| self.composer.add_attachment(file).map(Message::Composer))
                    .collect();
                Task::batch(tasks)
            }
            Message::ClipboardImage(None) => {
                tracing::debug!("the clipboard has no image");
                Task::none()
            }
            Message::FilesPicked(paths) if paths.is_empty() => Task::none(),
            Message::FilesPicked(paths) => read_files(paths),
            Message::Lightbox(message) => self.lightbox_message(message),
            Message::Video(message) => self.video_message(message),
            Message::VideoOpened(request, result) => self.video_opened(request, result),
            Message::VideoTick => {
                if let Some(video) = &mut self.video {
                    video.tick();
                }
                Task::none()
            }
            Message::AudioTick => self.voice_tick(),
            Message::RecordingStarted(room, result) => self.recording_started(room, result),
            Message::VoiceRecorded {
                room,
                in_reply_to,
                generation,
                result,
            } => self.voice_recorded(room, in_reply_to, generation, result),
            Message::VoicePlaying(key, generation, result) => {
                self.voice_playing(key, generation, result)
            }
            Message::SaveMediaTo(source, Some(destination)) => {
                let request = RequestId::next();
                self.saves.insert(request);
                self.send(Command::Media(MediaCmd::SaveTo {
                    request,
                    source,
                    destination,
                }));
                Task::none()
            }
            Message::SaveMediaTo(_, None) => Task::none(),
            Message::RecoveryKeyPath(Some(path)) => self.write_recovery_key(path),
            Message::RecoveryKeyPath(None) => Task::none(),
            Message::RecoveryKeySaved(true) => {
                self.success_toast(t!("w6-app-recovery-key-saved"));
                Task::none()
            }
            Message::RecoveryKeySaved(false) => {
                self.error_toast(t!("w6-app-recovery-key-failed"));
                Task::none()
            }
            // Like timeline diffs, a member diff of the previous room is dropped.
            Message::MembersDiff(room, diff) => {
                if self.right_panel.room() == Some(&room) {
                    self.want_avatars(list_avatars(&diff));
                    self.right_panel.on_members(diff);
                }
                Task::none()
            }
            Message::SpacesDiff(diff) => {
                self.want_avatars(list_avatars(&diff));
                self.spaces.on_spaces(diff);
                Task::none()
            }
            // The screen drops a diff of a space that is no longer the explored one.
            Message::SpaceChildrenDiff(space, diff) => {
                self.want_avatars(list_avatars(&diff));
                self.spaces.on_children(&space, diff);
                Task::none()
            }
            // The dialog drops a picture picked for a room it no longer shows.
            Message::RoomAvatarRead(room, Some((mime, data))) => {
                self.room_settings.set_avatar(&room, mime, data);
                Task::none()
            }
            // A cancelled picker sends nothing: `None` is a file that could not be used.
            Message::RoomAvatarRead(_, None) => {
                self.error_toast(t!("w6-app-avatar-unreadable"));
                Task::none()
            }
            // `/roomavatar`: the picture goes to the room as it is picked.
            Message::SlashAvatarRead(room, Some((mime, data))) => {
                self.send(Command::Rooms(RoomsCmd::SetRoomAvatar {
                    request: RequestId::next(),
                    room,
                    mime,
                    data,
                }));
                Task::none()
            }
            Message::SlashAvatarRead(_, None) => {
                self.error_toast(t!("w6-app-avatar-unreadable"));
                Task::none()
            }
            // The keys scroll the help dialog only while it is the one shown.
            Message::HelpScroll(scroll) if self.message_dialogs.help_is_open() => {
                screens::message_dialogs::help::scroll_task(scroll)
            }
            Message::HelpScroll(_) => Task::none(),
            // The Account tab shows an unusable file itself; the picture is uploaded otherwise.
            Message::OwnAvatarRead(picked) => {
                self.user_settings.set_avatar(picked);
                Task::none()
            }
            Message::KeysExportPath(path) => {
                self.user_settings.set_export_path(path);
                Task::none()
            }
            Message::KeysImportPicked(paths) => {
                self.user_settings.set_import_path(paths.into_iter().next());
                Task::none()
            }
            // A diff of a room that is no longer the open one can still arrive after a switch.
            Message::TimelineDiff(room, diff) => {
                if self.room.timeline_room() == Some(&room) {
                    self.want_avatars(list_avatars(&diff));
                    self.room.on_diff(diff).map(Message::Room)
                } else {
                    Task::none()
                }
            }
            // Like timeline diffs: a diff of a thread that is no longer the open one is dropped.
            Message::ThreadDiff(room, root, diff) => {
                if self.thread.key() == Some((&room, &root)) {
                    self.want_avatars(list_avatars(&diff));
                    self.thread.on_diff(diff).map(Message::Thread)
                } else {
                    Task::none()
                }
            }
            // Ignored while another dialog is open, so it is never replaced.
            Message::OpenQuickSwitcher if self.overlay.is_none() => {
                self.dialogs.quick_switcher.open(self.room_list.rooms());
                self.overlay = Some(Overlay::QuickSwitcher);
                screens::dialogs::quick_switcher::State::focus_task()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::QuickSwitcher(m)))
            }
            Message::OpenQuickSwitcher => Task::none(),
            // Ignored while a dialog is open, and while the search is open (its query stays).
            Message::SearchShortcut
                if self.display_prefs.ctrl_f_for_search
                    && self.overlay.is_none()
                    && !self.search.is_open() =>
            {
                self.open_search();
                Task::none()
            }
            Message::SearchShortcut => Task::none(),
            // Ignored while a dialog is open, so it is never replaced.
            Message::UnreadRoom(forward) if self.overlay.is_none() => {
                match self.room_list.unread_neighbour(forward) {
                    Some(room) => {
                        self.close_explore();
                        self.open_room(&room)
                    }
                    None => Task::none(),
                }
            }
            Message::UnreadRoom(_) => Task::none(),
            Message::UserActivity => {
                if self.screen == Screen::Shell {
                    let state = self.presence.on_activity(Instant::now());
                    self.send_presence(state);
                }
                Task::none()
            }
            Message::UpdateTick => self.check_for_update(false),
            Message::UpdateChecked { manual, result } => {
                self.update_checked(manual, result);
                Task::none()
            }
            Message::UpdateInstalled(result) => self.update_installed(result),
            Message::InstallUpdate(version) => self.install_update(version),
            Message::PresenceTick => {
                if self.screen == Screen::Shell {
                    let state = self.presence.tick(Instant::now());
                    self.send_presence(state);
                    if self.resume.tick(SystemTime::now(), PRESENCE_TICK) {
                        tracing::info!("resumed after sleep: restarting the sync");
                        self.send(Command::Rooms(RoomsCmd::StopSync));
                        self.send(Command::Rooms(RoomsCmd::StartSync));
                    }
                }
                Task::none()
            }
            Message::Escape { captured } => {
                // One level per press: the open dialog, else the search, else the create form.
                if self.overlay.is_some() {
                    return self.route(Message::CloseOverlay);
                }
                if self.extras.gif_picker_open() {
                    self.extras.close_gif_picker();
                    return Task::none();
                }
                if self.search.is_open() {
                    self.search.close();
                } else if !self.spaces.close_create() {
                    if let Some(task) = self.leave_composer_mode(captured) {
                        return task;
                    }
                    // Nothing to close: a captured Escape belongs to the widget that took it.
                    tracing::trace!(captured, "Escape with nothing to close");
                }
                Task::none()
            }
            Message::CloseOverlay => {
                match self.overlay {
                    Some(Overlay::QuickSwitcher) => {
                        self.dialogs.quick_switcher.close();
                        self.overlay = None;
                    }
                    // Refused while the room is created: the dialog stays open.
                    Some(Overlay::CreateRoom) => {
                        self.dialogs.create_room.cancel();
                        if !self.dialogs.create_room.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while the direct message opens: the dialog stays open.
                    Some(Overlay::StartDm) => {
                        self.dialogs.start_dm.cancel();
                        if !self.dialogs.start_dm.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while a join runs: the dialog stays open.
                    Some(Overlay::ExploreRooms) => {
                        self.dialogs.explore_rooms.cancel();
                        if !self.dialogs.explore_rooms.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while the room is joined: the dialog stays open.
                    Some(Overlay::RoomPreview) => {
                        self.dialogs.room_preview.cancel();
                        if !self.dialogs.room_preview.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::ShareRoom) => {
                        self.dialogs.share_room.cancel();
                        if !self.dialogs.share_room.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::Rageshake) => {
                        self.dialogs.rageshake.cancel();
                        if !self.dialogs.rageshake.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::Devtools) => {
                        self.dialogs.devtools.close();
                        self.overlay = None;
                    }
                    Some(Overlay::Feedback) => {
                        self.dialogs.feedback.cancel();
                        if !self.dialogs.feedback.is_open() {
                            self.overlay = None;
                        }
                    }
                    // Refused while signing out: the dialog stays open.
                    Some(Overlay::SignOut) => {
                        self.dialogs.sign_out.cancel();
                        if !self.dialogs.sign_out.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::InviteUnknown) => {
                        self.dialogs.invite_unknown.cancel();
                        if !self.dialogs.invite_unknown.is_open() {
                            self.overlay = None;
                        }
                    }
                    // The dialog decides: it cancels the flow, and its close intent (flushed
                    // after this message) hides it. While a recovery key is shown, it stays.
                    Some(Overlay::Verification) => self.verification.dismiss(),
                    Some(Overlay::RoomSettings) => {
                        self.room_settings.close();
                        self.overlay = None;
                    }
                    Some(Overlay::UserSettings) => {
                        self.user_settings.close();
                        self.overlay = None;
                    }
                    Some(Overlay::MessageDialog) => {
                        self.message_dialogs.close();
                        self.overlay = None;
                    }
                    Some(Overlay::Lightbox) => {
                        self.lightbox = None;
                        self.overlay = None;
                    }
                    Some(Overlay::Video) => self.close_video(),
                    Some(Overlay::Extras) => {
                        self.extras.overlay_closed();
                        self.overlay = None;
                    }
                    _ => self.overlay = None,
                }
                Task::none()
            }
            Message::ServerInfo(m) => self.server_info.update(m).map(Message::ServerInfo),
            Message::Auth(m) => self.auth.update(m).map(Message::Auth),
            Message::Shell(m) => self.shell.update(m).map(Message::Shell),
            Message::RoomList(m) => {
                // Opening a room from the list leaves the space home shown in the room pane.
                if matches!(m, screens::room_list::Message::Open(_)) {
                    self.close_explore();
                    self.pending_open = None;
                }
                self.room_list.update(m).map(Message::RoomList)
            }
            Message::Room(m) => self.room.update(m).map(Message::Room),
            Message::Composer(m) => self.composer.update(m).map(Message::Composer),
            Message::ThreadComposer(m) => {
                self.thread_composer.update(m).map(Message::ThreadComposer)
            }
            Message::Verification(m) => self.verification.update(m).map(Message::Verification),
            Message::RightPanel(m) => self.right_panel.update(m).map(Message::RightPanel),
            Message::Thread(m) => self.thread.update(m).map(Message::Thread),
            Message::Spaces(m) => self.spaces.update(m).map(Message::Spaces),
            Message::Dialogs(m) => {
                let task = self.dialogs.update(m).map(Message::Dialogs);
                let task = match self.dialogs.take_clipboard() {
                    Some(text) => Task::batch([task, iced::clipboard::write(text)]),
                    None => task,
                };
                match self.dialogs.rageshake.take_request() {
                    Some(request) => Task::batch([task, self.submit_rageshake(&request)]),
                    None => task,
                }
            }
            Message::RageshakeSent(ticket, result) => {
                self.dialogs.rageshake.on_result(ticket, result);
                Task::none()
            }
            Message::MessageDialogs(m) => {
                self.message_dialogs.update(m);
                Task::none()
            }
            Message::SharePosition(ask, result) => {
                self.message_dialogs.on_position(ask, result);
                Task::none()
            }
            Message::BeaconTick => match self.live_shares.tick(Instant::now()) {
                Some(ask) => Task::perform((self.host.current_position)(), move |result| {
                    Message::BeaconPosition(ask, result)
                }),
                None => Task::none(),
            },
            Message::BeaconPosition(ask, result) => {
                self.live_shares.on_position(ask, result, Instant::now());
                Task::none()
            }
            Message::RoomSettings(m) => self.room_settings.update(m).map(Message::RoomSettings),
            Message::UserSettings(m) => self.user_settings.update(m).map(Message::UserSettings),
            Message::Notifications(m) => self.notifications.update(m).map(Message::Notifications),
            Message::Search(m) => self.search.update(m).map(Message::Search),
            Message::Misc(m) => self.misc.update(m).map(Message::Misc),
            Message::Call(m) => self.call.update(m).map(Message::Call),
            Message::Extras(m) => self.extras.update(m).map(Message::Extras),
        }
    }

    /// Sends the commands the screens queued and opens the dialogs they asked for. Runs after
    /// each update. The intents come first, since they may queue commands; the outboxes are
    /// drained last. Returns the tasks the intents started.
    fn flush(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        self.open_selected_room();
        self.voice_room_changed();
        // Before the composer intents: its suggestions read the panel's member list.
        self.sync_right_panel();
        for intent in self.room.take_intents() {
            tasks.push(self.room_intent(intent));
        }
        for intent in self.room_list.take_intents() {
            tasks.push(self.room_list_intent(intent));
        }
        for intent in self.shell.take_intents() {
            self.open_intent(intent);
        }
        for intent in self.extras.take_intents() {
            tasks.push(self.extras_intent(intent));
        }
        tasks.push(self.extras.take_tasks().map(Message::Extras));
        for intent in self.composer.take_intents() {
            tasks.push(self.composer_intent(intent));
        }
        for intent in self.thread.take_intents() {
            tasks.push(self.thread_intent(intent));
        }
        for intent in self.thread_composer.take_intents() {
            tasks.push(self.thread_composer_intent(intent));
        }
        for intent in self.verification.take_intents() {
            tasks.push(self.verification_intent(intent));
        }
        if let Some(outcome) = self.dialogs.quick_switcher.take_outcome() {
            tasks.push(self.quick_switcher_outcome(outcome));
        }
        while let Some(finished) = self.dialogs.take_outcome() {
            tasks.push(self.finish_dialog(finished));
        }
        for intent in self.search.take_intents() {
            tasks.push(self.search_intent(intent));
        }
        self.open_selected_room();
        self.sync_right_panel();
        for intent in self.right_panel.take_intents() {
            tasks.push(self.right_panel_intent(intent));
        }
        for intent in self.spaces.take_intents() {
            tasks.push(self.spaces_intent(intent));
        }
        for intent in self.room_settings.take_intents() {
            tasks.push(self.room_settings_intent(intent));
        }
        for intent in self.user_settings.take_intents() {
            tasks.push(self.user_settings_intent(intent));
        }
        let open = self.room.timeline_room().cloned();
        if self.composer.room() != open.as_ref() {
            self.composer.set_room(open);
        }
        self.sync_thread();
        // A reply draft becomes the banner once its message is loaded; otherwise the room's is
        // dropped. The thread's waits for its message: the thread page may still be loading.
        if let Some(id) = self.composer.take_pending_reply()
            && let Some(event) = self.room.event(&EventKey::Remote(id))
        {
            tasks.push(self.composer.reply_to(event).map(Message::Composer));
        }
        if let Some(id) = self.thread_composer.pending_reply().cloned()
            && let Some(event) = self.thread.event(&EventKey::Remote(id))
        {
            let _ = self.thread_composer.take_pending_reply();
            tasks.push(
                self.thread_composer
                    .reply_to(event)
                    .map(Message::ThreadComposer),
            );
        }

        // After the composers' intents and the room switch, so the text checked is the one the
        // composers hold now. Its decorations are set in this same flush.
        tasks.extend(self.sync_autocorrect());
        self.sync_blur_media();
        self.sync_quote_links();
        self.sync_streamer_mode();
        self.sync_ghost_mode();
        for intent in self.extras.take_intents() {
            tasks.push(self.extras_intent(intent));
        }

        for cmd in self.server_info.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.auth.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.shell.take_outbox() {
            self.send(cmd);
        }
        // The confirmed live shares come first, so their first beacon goes out in this flush.
        while let Some(start) = self.message_dialogs.take_live_start() {
            self.live_shares.start(start, Instant::now());
        }
        for cmd in self.live_shares.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.room_list.take_outbox() {
            self.send_queued(cmd);
        }
        for cmd in self.room.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.search.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.dialogs.quick_switcher.take_outbox() {
            self.send(cmd);
        }
        for (kind, cmd) in self.dialogs.take_outbox() {
            if !self.send(cmd) {
                self.dialogs.send_failed(kind);
            }
        }
        let composer_cmds = self.composer.take_outbox();
        // The composer sends to the open room only: a message it queued is the user's own.
        if composer_cmds.iter().any(|cmd| {
            matches!(
                cmd,
                Command::Timeline(
                    TimelineCmd::SendText { .. }
                        | TimelineCmd::Reply { .. }
                        | TimelineCmd::SendAttachment { .. }
                )
            )
        }) {
            self.room.on_own_send();
        }
        for cmd in composer_cmds {
            self.send_queued(cmd);
        }
        for cmd in self.thread.take_outbox() {
            // A pin or unpin from a reply: the open room lists its pinned events again.
            let pin_room = match &cmd {
                Command::Rooms(
                    RoomsCmd::PinEvent { room, .. } | RoomsCmd::UnpinEvent { room, .. },
                ) => Some(room.clone()),
                _ => None,
            };
            self.send(cmd);
            if let Some(room) = pin_room {
                self.room.request_pinned(room);
                for cmd in self.room.take_outbox() {
                    self.send(cmd);
                }
            }
        }
        for cmd in self.thread_composer.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.extras.take_outbox() {
            self.send(cmd);
        }
        if let Some(room) = self.room.take_pins_requested() {
            self.right_panel.pins_changed(&room);
        }
        for cmd in self.right_panel.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.verification.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.spaces.take_outbox() {
            self.send_queued(cmd);
        }
        for cmd in self.room_settings.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.user_settings.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.message_dialogs.take_outbox() {
            self.send_queued(cmd);
        }
        if let Some(ask) = self.message_dialogs.take_position_request() {
            tasks.push(Task::perform(
                (self.host.current_position)(),
                move |result| Message::SharePosition(ask, result),
            ));
        }
        // The room bar follows the shares after the intents, so a Stop shows in this same flush.
        let banner = self.live_shares.banner(self.room.current());
        self.room.set_live_share(banner);
        // A report that was received closes its dialog.
        if self.overlay == Some(Overlay::MessageDialog) && !self.message_dialogs.is_open() {
            self.overlay = None;
        }
        Task::batch(tasks)
    }

    /// Attaches a GIF the picker downloaded to the main composer of its room. The GIF is dropped
    /// when that room is no longer the composer's, or when the picker was opened in a thread.
    fn attach_gif(
        &mut self,
        target: screens::extras::gif_picker::GifTarget,
        attachment: Attachment,
    ) -> Task<Message> {
        if target.thread.is_some() || self.composer.room() != Some(&target.room) {
            tracing::debug!("a downloaded GIF has no main composer of its room to go to");
            return Task::none();
        }
        self.composer
            .add_attachment(attachment)
            .map(Message::Composer)
    }

    /// Saves the drafts of both composers and sends the commands they queued, before the app
    /// exits. The save is only sent, not confirmed: the core may not finish the write before the
    /// process exits.
    fn flush_drafts(&mut self) {
        self.composer.save_now();
        self.thread_composer.save_now();
        for cmd in self.composer.take_outbox() {
            self.send(cmd);
        }
        for cmd in self.thread_composer.take_outbox() {
            self.send(cmd);
        }
    }

    /// Opens the room selected in the room list, unless it is open already. Only on the shell:
    /// after a logout the selection is left alone, and the next `enter_shell` clears it.
    fn open_selected_room(&mut self) {
        if self.screen != Screen::Shell {
            return;
        }
        let Some(selected) = self.room_list.selected() else {
            return;
        };
        if self.room.current() == Some(selected) {
            return;
        }
        let Some(summary) = self
            .room_list
            .rooms()
            .iter()
            .find(|room| &room.id == selected)
        else {
            return;
        };
        // However the room was chosen (list, switcher, notification, link), it replaces the
        // space home in the room pane.
        let summary = summary.clone();
        self.close_explore();
        // The GIF picker is a popover of the composer of the room it was opened in: it closes
        // with that room, so that an invisible picker does not take the Escape of the new one.
        self.extras.close_gif_picker();
        self.room.open(summary);
        // The search looks in the room it was opened in: another room closes it.
        self.search.close();
    }

    /// Refreshes the open room's summary from the room list, when the list holds it.
    fn refresh_open_room(&mut self) {
        let Some(open) = self.room.current().cloned() else {
            return;
        };
        let Some(summary) = self.room_list.rooms().iter().find(|room| room.id == open) else {
            return;
        };
        self.room.set_summary(summary.clone());
    }

    /// Opens the message search: in the open room, or in all the rooms without one.
    fn open_search(&mut self) {
        self.search.set_rooms(self.room_list.rooms());
        self.search.open(self.room.current().cloned());
    }

    /// Handles what the message search asks for: closes the explore view, then jumps to the
    /// hit's event and opens its room. The jump is set first, since opening the room takes it.
    fn search_intent(&mut self, intent: screens::search::Intent) -> Task<Message> {
        match intent {
            screens::search::Intent::OpenEvent { room, event } => self.open_event(room, event),
            // The search closes first: the settings dialog is drawn over the shell.
            screens::search::Intent::OpenIndexSettings => {
                self.search.close();
                self.open_intent(screens::shell::Intent::OpenUserSettingsAt(
                    screens::user_settings::Section::Security,
                ));
                Task::none()
            }
        }
    }

    /// Closes the explore view, then jumps to `event` and opens `room`: a search hit or a
    /// notification. The jump is set first, since opening the room takes it. Does nothing when
    /// the room is not in the room list.
    fn open_event(&mut self, room: RoomId, event: EventId) -> Task<Message> {
        self.close_explore();
        if !self.room_is_listed(&room) {
            return Task::none();
        }
        let jump = self.room.jump_to(room.clone(), event).map(Message::Room);
        let open = self.open_room(&room);
        Task::batch([jump, open])
    }

    /// Handles what the room list asks for: its settings, notifications and dialogs, and its
    /// compose menu entries. The home page's buttons come here too (see [`Self::room_intent`]),
    /// so they do what the compose menu does.
    fn room_list_intent(&mut self, intent: screens::room_list::Intent) -> Task<Message> {
        use screens::room_list::Intent;
        match intent {
            Intent::OpenSettings(room) => {
                let is_space = self.room_is_space(&room);
                self.open_room_settings(room, is_space);
                Task::none()
            }
            Intent::CopyLink(room) => self.copy_room_link(room),
            Intent::ReportRoom(room) => {
                self.report_room(room);
                Task::none()
            }
            Intent::OpenDevtools(room) => self.show_devtools(room),
            Intent::OpenNotifications => self.open_notifications(),
            Intent::NewRoom => self.open_create_room(),
            Intent::StartChat => self.open_start_dm(),
            Intent::ExploreRooms => self.open_explore_rooms(),
        }
    }

    /// Handles what the room view asks for. Its composer and upload intents are 6.5.
    fn room_intent(&mut self, intent: screens::room::Intent) -> Task<Message> {
        use screens::room::Intent;
        match intent {
            Intent::StartChat => self.room_list_intent(screens::room_list::Intent::StartChat),
            Intent::ExploreRooms => self.room_list_intent(screens::room_list::Intent::ExploreRooms),
            Intent::NewRoom => self.room_list_intent(screens::room_list::Intent::NewRoom),
            Intent::ToggleRightPanel => self
                .shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::Shell),
            Intent::OpenSearch => {
                self.open_search();
                Task::none()
            }
            Intent::OpenNotifications => self.open_notifications(),
            Intent::OpenPermalink(link) => self.open_permalink(&link),
            Intent::OpenEvent(room, event) => self.open_event(room, event),
            Intent::UploadFiles(paths) => read_files(paths),
            Intent::Reply(key) => match self.room.event(&key) {
                Some(event) => self.composer.reply_to(event).map(Message::Composer),
                None => Task::none(),
            },
            Intent::Edit(key) => match self.room.event(&key) {
                Some(event) => self.composer.edit(event).map(Message::Composer),
                None => Task::none(),
            },
            Intent::Quote(text) => self.composer.quote(&text).map(Message::Composer),
            Intent::SaveMedia { source, name } => self.save_media(source, name),
            Intent::OpenImage(picture) => self.open_lightbox(picture),
            Intent::OpenVideo(clip) => self.open_video(clip),
            Intent::Voice {
                key,
                source,
                action,
            } => self.voice_action(key, source, action),
            Intent::OpenThread(root) => self.open_thread(root),
            Intent::Forward(message) => {
                self.forward_message(message);
                Task::none()
            }
            Intent::ViewSource(message) => {
                self.view_source(message);
                Task::none()
            }
            Intent::EditHistory(message) => {
                self.edit_history(message);
                Task::none()
            }
            Intent::Report { message, sender } => {
                self.report_message(message, sender);
                Task::none()
            }
            Intent::EndPoll(message) => {
                self.end_poll(message);
                Task::none()
            }
            Intent::EditPoll(message) => {
                self.edit_poll(message);
                Task::none()
            }
            Intent::JumpNotice(notice) => {
                self.jump_notice(notice);
                Task::none()
            }
            Intent::StopLiveLocation(room) => {
                self.live_shares.stop(&room);
                Task::none()
            }
        }
    }

    /// Tells the user a jump by date did not happen.
    fn jump_notice(&mut self, notice: screens::room::jump::Notice) {
        use screens::room::jump::Notice;
        match notice {
            Notice::NoMessages(Some(day)) => {
                self.info_toast(t!("w11-jump-no-messages", date = day))
            }
            Notice::NoMessages(None) => self.info_toast(t!("w11-jump-no-messages-room")),
            Notice::Failed => self.error_toast(t!("w11-jump-failed")),
            Notice::EventUnavailable => self.error_toast(t!("w11-jump-event-unavailable")),
            Notice::PresentFailed => self.error_toast(t!("w11-jump-present-failed")),
        }
    }

    /// Opens the dialog that ends a poll the user sent. Ignored while another overlay is open.
    fn end_poll(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_none() {
            self.message_dialogs.open_end_poll(message);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the create poll dialog in edit mode, for a poll the user sent that nobody has voted
    /// on yet. The poll is read from the open room, or from the open thread for a thread reply.
    /// Ignored while another overlay is open, and when the poll is not editable any more.
    fn edit_poll(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_some() {
            return;
        }
        let key = EventKey::Remote(message.event.clone());
        let event = match &message.thread {
            Some(_) => self.thread.event(&key),
            None => self.room.event(&key),
        };
        let Some(TimelineContent::Poll(poll)) = event.map(|event| &event.content) else {
            return;
        };
        if poll.ended || poll.total_votes > 0 {
            return;
        }
        self.message_dialogs.open_edit_poll(&message, poll);
        self.overlay = Some(Overlay::MessageDialog);
    }

    /// Opens the dialog that creates a poll: in the open room (`thread` is `None`), or in the
    /// open thread (`thread` is its root). Ignored while another overlay is open, and without an
    /// open room or thread.
    fn create_poll(&mut self, thread: Option<EventId>) {
        if self.overlay.is_some() {
            return;
        }
        let room = match &thread {
            Some(_) => self.thread.key().map(|(room, _)| room.clone()),
            None => self.room.timeline_room().cloned(),
        };
        let Some(room) = room else {
            return;
        };
        self.message_dialogs.open_create_poll(room, thread);
        self.overlay = Some(Overlay::MessageDialog);
    }

    /// Opens the share location dialog for a location in `thread`, or in the room's timeline.
    fn share_location(&mut self, thread: Option<EventId>) {
        if self.overlay.is_some() {
            return;
        }
        let room = match &thread {
            Some(_) => self.thread.key().map(|(room, _)| room.clone()),
            None => self.room.timeline_room().cloned(),
        };
        let Some(room) = room else {
            return;
        };
        self.message_dialogs.open_share_location(room, thread);
        self.overlay = Some(Overlay::MessageDialog);
    }

    /// Opens the forward dialog for a message. Ignored while another overlay is open, so it is
    /// never replaced.
    fn forward_message(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_none() {
            self.message_dialogs
                .open_forward(message, self.room_list.rooms());
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the source dialog of a message. Ignored while another overlay is open.
    fn view_source(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_none() {
            self.message_dialogs.open_source(message);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the edit history dialog of a message. Ignored while another overlay is open.
    fn edit_history(&mut self, message: screens::message_dialogs::MessageRef) {
        if self.overlay.is_none() {
            let twelve_hour = self.display_prefs.twelve_hour_timestamps;
            self.message_dialogs.open_edit_history(message, twelve_hour);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the report dialog of a message. Ignored while another overlay is open.
    fn report_message(
        &mut self,
        message: screens::message_dialogs::MessageRef,
        sender: lattice_core::api::UserId,
    ) {
        if self.overlay.is_none() {
            self.message_dialogs.open_report(message, sender);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the report dialog of a room, which can also leave it. Ignored while another overlay
    /// is open.
    fn report_room(&mut self, room: RoomId) {
        if self.overlay.is_none() {
            self.message_dialogs.open_report_room(room);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Opens the report dialog of a user, which can also ignore them. Ignored while another
    /// overlay is open.
    fn report_user(&mut self, user: UserId) {
        if self.overlay.is_none() {
            self.message_dialogs.open_report_user(user);
            self.overlay = Some(Overlay::MessageDialog);
        }
    }

    /// Asks where to save a media file. The choice comes back as [`Message::SaveMediaTo`].
    fn save_media(&self, source: MediaRef, name: String) -> Task<Message> {
        let save = (self.host.save_file)(t!("w6-app-save-media-title"), name);
        Task::perform(save, move |destination| {
            Message::SaveMediaTo(source, destination)
        })
    }

    /// Opens the lightbox of a picture. The full file is fetched (no thumbnail): the picture
    /// shows its placeholder until the file is decoded. Does nothing while another overlay is
    /// open.
    fn open_lightbox(&mut self, picture: Picture) -> Task<Message> {
        if self.overlay.is_some() {
            return Task::none();
        }
        let request = RequestId::next();
        let source = picture.source.clone();
        let twelve_hour = self.display_prefs.twelve_hour_timestamps;
        self.lightbox = Some(Lightbox::new(picture, request).with_twelve_hour(twelve_hour));
        self.overlay = Some(Overlay::Lightbox);
        self.send(Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: None,
        }));
        // Drop the keyboard focus of the widgets: a focused text input would take `+`, `-` and
        // Escape. The lightbox replaces the base view, so the composer is not in the tree it walks.
        iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
    }

    /// Opens the microphone for a voice message to the open room. The recorder opens off the
    /// update loop; the bar shows once it answers.
    fn start_recording(&mut self) -> Task<Message> {
        if self.recording.is_some() || self.recording_pending {
            return Task::none();
        }
        let Some(room) = self.room.timeline_room().cloned() else {
            return Task::none();
        };
        self.recording_pending = true;
        let start = self.host.start_recording.clone();
        let job = tokio::task::spawn_blocking(move || start().map(Shared::new));
        Task::perform(
            async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
            move |result| Message::RecordingStarted(room, result),
        )
    }

    /// Shows the bar once the recorder is open, when its room is still open and nothing else
    /// records. A recorder that comes too late is cancelled.
    fn recording_started(
        &mut self,
        room: RoomId,
        result: Result<Shared<dyn HostRecording>, String>,
    ) -> Task<Message> {
        self.recording_pending = false;
        match result {
            Ok(recorder)
                if self.recording.is_none() && self.room.timeline_room() == Some(&room) =>
            {
                self.composer
                    .set_recording(Some(screens::composer::RecordingView::default()));
                self.recording = Some(ActiveRecording { recorder, room });
            }
            Ok(recorder) => cancel_host_recorder(&recorder),
            Err(text) => self.error_toast(text),
        }
        Task::none()
    }

    /// Stops the recording and sends it as a voice message, as a reply when the composer is
    /// replying. The reply banner stays as it was.
    fn send_recording(&mut self) -> Task<Message> {
        let Some((room, in_reply_to, recorder)) = self.take_recording() else {
            return Task::none();
        };
        let generation = self.recording_generation;
        let job = tokio::task::spawn_blocking(move || recorder.stop());
        Task::perform(
            async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
            move |result| Message::VoiceRecorded {
                room,
                in_reply_to,
                generation,
                result,
            },
        )
    }

    /// Ends the recording for a send: the bar hides, and the room, the reply in progress and the
    /// recorder to stop come out. `None` when nothing records.
    fn take_recording(&mut self) -> Option<(RoomId, Option<EventId>, Box<dyn HostRecording>)> {
        let active = self.recording.take()?;
        self.composer.set_recording(None);
        let in_reply_to = self.composer.reply_target();
        let recorder = active.recorder.take()?;
        Some((active.room, in_reply_to, recorder))
    }

    /// Sends the recording the host stopped: the timeline sends it to the room it was started in.
    /// A clip stopped before a logout or a room change is dropped.
    fn voice_recorded(
        &mut self,
        room: RoomId,
        in_reply_to: Option<EventId>,
        generation: u64,
        result: Result<RecordedVoice, String>,
    ) -> Task<Message> {
        if generation != self.recording_generation {
            return Task::none();
        }
        match result {
            Ok(voice) => {
                self.room.on_own_send();
                self.send(Command::Timeline(TimelineCmd::SendVoice {
                    request: RequestId::next(),
                    room,
                    ogg: voice.ogg,
                    duration_ms: voice.duration_ms,
                    waveform: voice.waveform,
                    in_reply_to,
                }));
            }
            Err(text) => self.error_toast(text),
        }
        Task::none()
    }

    /// Discards the recording in progress and hides the bar.
    fn cancel_recording(&mut self) {
        self.composer.set_recording(None);
        if let Some(active) = self.recording.take() {
            cancel_host_recorder(&active.recorder);
        }
    }

    /// When the open room changes, the voice state of the old room ends: the recording and the
    /// playback stop, a recorder being opened is not waited for, and the clip being stopped is
    /// dropped when it answers.
    fn voice_room_changed(&mut self) {
        let room = self.room.timeline_room().cloned();
        if room == self.voice_room {
            return;
        }
        self.voice_room = room;
        self.recording_pending = false;
        // A clip already being sent keeps going: it was addressed to the room it was recorded in.
        // Only a logout drops it (`stop_voice`).
        self.cancel_recording();
        self.voice_generation += 1;
        self.stop_playback();
    }

    /// Moves the bar and the playing tile: the recorder's length and level, the player's
    /// position. A recording that reached its limit is sent; a playback that ended stops.
    fn voice_tick(&mut self) -> Task<Message> {
        let recording = self
            .recording
            .as_ref()
            .and_then(|active| active.recorder.with(|recorder| recorder.progress()));
        if let Some(progress) = recording {
            self.composer
                .set_recording(Some(screens::composer::RecordingView {
                    duration_ms: progress.duration_ms,
                    level: progress.level,
                }));
            if progress.full {
                return self.send_recording();
            }
        }
        if self.playback.is_some() {
            let progress = self.playback.as_ref().and_then(|active| {
                active
                    .player
                    .with(|playback| playback.progress())
                    .map(|progress| (active.key.clone(), progress))
            });
            match progress {
                Some((key, progress)) if !progress.finished => self.room.set_voice(Some((
                    key,
                    VoiceProgress {
                        playing: progress.playing,
                        position_ms: progress.position_ms,
                        // A length of 0 is a file the player has not read yet.
                        duration_ms: (progress.duration_ms > 0).then_some(progress.duration_ms),
                    },
                ))),
                _ => self.stop_playback(),
            }
        }
        Task::none()
    }

    /// The play button and the waveform of a voice tile. The message plays when it is the one
    /// playing; any other starts its download, and plays when the download answers.
    fn voice_action(
        &mut self,
        key: EventKey,
        source: MediaRef,
        action: VoiceAction,
    ) -> Task<Message> {
        let playing = self
            .playback
            .as_ref()
            .filter(|active| active.key == key)
            .map(|active| active.player.clone());
        match (playing, action) {
            (Some(player), VoiceAction::Toggle) => {
                player.with(|playback| {
                    let progress = playback.progress();
                    if progress.finished {
                        playback.seek(0);
                        playback.resume();
                    } else if progress.playing {
                        playback.pause();
                    } else {
                        playback.resume();
                    }
                });
            }
            (Some(player), VoiceAction::Seek(fraction)) => {
                player.with(|playback| {
                    let duration = playback.progress().duration_ms as f64;
                    playback.seek((f64::from(fraction.clamp(0.0, 1.0)) * duration) as u64);
                });
            }
            (None, VoiceAction::Toggle) => {
                self.stop_playback();
                return self.fetch_voice(key, source);
            }
            // Seeking needs the message playing: a click on a tile that is not playing does nothing.
            (None, VoiceAction::Seek(_)) => {}
        }
        Task::none()
    }

    /// Asks the core for the audio of a voice message; its answer starts the playback.
    fn fetch_voice(&mut self, key: EventKey, source: MediaRef) -> Task<Message> {
        let request = RequestId::next();
        // A new voice target: the answers to the previous ones are stale.
        self.voice_generation += 1;
        self.voice_fetch = Some((request, key));
        self.send(Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: None,
        }));
        Task::none()
    }

    /// Plays the audio the core answered for the download in progress. Encrypted media answers
    /// with bytes, plain media with a cache file. A failed download is logged, not shown.
    fn voice_answer(&mut self, event: &Event) -> Task<Message> {
        let Some((request, key)) = self.voice_fetch.clone() else {
            return Task::none();
        };
        let generation = self.voice_generation;
        match event {
            Event::Media(MediaEvt::FetchedBytes {
                request: answer,
                bytes,
            }) if *answer == request => {
                self.voice_fetch = None;
                let play = self.host.play_audio.clone();
                let bytes = bytes.clone();
                let job = tokio::task::spawn_blocking(move || play(bytes).map(Shared::new));
                playback_task(job, key, generation)
            }
            Event::Media(MediaEvt::Fetched {
                request: answer,
                path,
            }) if *answer == request => {
                self.voice_fetch = None;
                let play = self.host.play_audio.clone();
                let path = path.clone();
                let job = tokio::task::spawn_blocking(move || {
                    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
                    play(bytes).map(Shared::new)
                });
                playback_task(job, key, generation)
            }
            Event::Error {
                request: Some(answer),
                kind,
                ..
            } if *answer == request => {
                self.voice_fetch = None;
                tracing::warn!(?kind, "a voice message could not be downloaded");
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Makes the player the voice message playing, from the start. The one before stops. An
    /// answer from an older voice generation is stale: its player is stopped and it is ignored.
    fn voice_playing(
        &mut self,
        key: EventKey,
        generation: u64,
        result: Result<Shared<dyn HostPlayback>, String>,
    ) -> Task<Message> {
        if generation != self.voice_generation {
            if let Ok(player) = result {
                stop_host_player(&player);
            }
            return Task::none();
        }
        match result {
            Ok(player) => {
                self.stop_playback();
                self.room.set_voice(Some((
                    key.clone(),
                    VoiceProgress {
                        playing: true,
                        position_ms: 0,
                        duration_ms: None,
                    },
                )));
                self.playback = Some(ActivePlayback { key, player });
            }
            Err(text) => self.error_toast(text),
        }
        Task::none()
    }

    /// Stops the playback in progress and clears its tile. The player is stopped off the update
    /// loop.
    fn stop_playback(&mut self) {
        self.room.set_voice(None);
        if let Some(active) = self.playback.take() {
            stop_host_player(&active.player);
        }
    }

    /// Stops the recording and the playback, and drops the download: the account is gone. The
    /// generations move on, so a stop or an answer still in flight is dropped.
    fn stop_voice(&mut self) {
        self.recording_generation += 1;
        self.voice_generation += 1;
        self.recording_pending = false;
        self.cancel_recording();
        self.stop_playback();
        self.voice_fetch = None;
    }

    /// Applies the answers to the full file of the open lightbox. The bytes or the cache file are
    /// decoded in a task, off the UI thread; a failed fetch shows the failure.
    fn lightbox_answer(&mut self, event: &Event) -> Task<Message> {
        let Some(lightbox) = self.lightbox.as_mut() else {
            return Task::none();
        };
        let request = lightbox.request();
        match event {
            Event::Media(MediaEvt::Fetched {
                request: answer,
                path,
            }) if *answer == request => {
                Lightbox::read(request, path.clone()).map(Message::Lightbox)
            }
            Event::Media(MediaEvt::FetchedBytes {
                request: answer,
                bytes,
            }) if *answer == request => {
                Lightbox::decode(request, bytes.clone()).map(Message::Lightbox)
            }
            Event::Error {
                request: Some(answer),
                ..
            } if *answer == request => {
                lightbox.update(lightbox::Message::Failed(request));
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Routes a message of the lightbox: Close closes the overlay, Save runs the save path, the
    /// rest changes the view.
    fn lightbox_message(&mut self, message: lightbox::Message) -> Task<Message> {
        match message {
            lightbox::Message::Close => self.route(Message::CloseOverlay),
            lightbox::Message::Save => match &self.lightbox {
                Some(lightbox) => {
                    let picture = lightbox.picture();
                    self.save_media(picture.source.clone(), picture.name.clone())
                }
                None => Task::none(),
            },
            // The forward dialog does not open over another overlay: the lightbox closes first.
            lightbox::Message::Forward => {
                let forward = self
                    .lightbox
                    .as_ref()
                    .and_then(|lightbox| lightbox.picture().forward.clone());
                match forward {
                    Some(message) => {
                        let closed = self.route(Message::CloseOverlay);
                        self.forward_message(message);
                        closed
                    }
                    None => Task::none(),
                }
            }
            message => {
                if let Some(lightbox) = &mut self.lightbox {
                    lightbox.update(message);
                }
                Task::none()
            }
        }
    }

    /// Opens the video view of a video. The full file is fetched (no poster): the view shows a
    /// spinner until the file is ready. Does nothing while another overlay is open.
    fn open_video(&mut self, clip: VideoClip) -> Task<Message> {
        if self.overlay.is_some() {
            return Task::none();
        }
        let request = RequestId::next();
        let source = clip.source.clone();
        let twelve_hour = self.display_prefs.twelve_hour_timestamps;
        self.video = Some(VideoView::new(clip, request).with_twelve_hour(twelve_hour));
        self.overlay = Some(Overlay::Video);
        self.send(Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: None,
        }));
        // Drop the keyboard focus of the widgets: a focused text input would take the keys of
        // the video. The view replaces the base view, so the composer is not in the tree it walks.
        iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
    }

    /// Closes the video view, if it is the open overlay, and drops its player (which stops it).
    fn close_video(&mut self) {
        // Dropping a playing view stops its pipeline, which may wait on GStreamer: off the UI
        // thread. A plain thread, so no runtime is needed.
        if let Some(video) = self.video.take() {
            std::thread::spawn(move || drop(video));
        }
        if self.overlay == Some(Overlay::Video) {
            self.overlay = None;
        }
    }

    /// Applies the answers to the full file of the open video. A cache file opens from its path,
    /// bytes from memory, off the UI thread; a failed fetch shows the failure.
    fn video_answer(&mut self, event: &Event) -> Task<Message> {
        let Some(video) = self.video.as_mut() else {
            return Task::none();
        };
        let request = video.request();
        match event {
            Event::Media(MediaEvt::Fetched {
                request: answer,
                path,
            }) if *answer == request => open_video_player(request, VideoSource::File(path.clone())),
            Event::Media(MediaEvt::FetchedBytes {
                request: answer,
                bytes,
            }) if *answer == request => {
                open_video_player(request, VideoSource::Bytes(Arc::from(bytes.clone())))
            }
            Event::Error {
                request: Some(answer),
                ..
            } if *answer == request => {
                video.failed();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Applies the opened player to the open video, when it is still the one it was opened for.
    /// A player that arrives after the view moved on is dropped off the UI thread (its drop stops
    /// the pipeline, which may block).
    fn video_opened(
        &mut self,
        request: RequestId,
        result: Result<SharedPlayer, String>,
    ) -> Task<Message> {
        let player = result.map(|shared| shared.take());
        match self
            .video
            .as_mut()
            .filter(|video| video.request() == request)
        {
            Some(video) => match player {
                Ok(Some(player)) => video.opened(Ok(player)),
                Ok(None) => video.opened(Err("the player was already taken".to_owned())),
                Err(error) => video.opened(Err(error)),
            },
            None => {
                if let Ok(Some(player)) = player {
                    // The closure ends with the player, so its drop runs off the UI thread.
                    tokio::task::spawn_blocking(move || {
                        let _player = player;
                    });
                }
            }
        }
        Task::none()
    }

    /// Routes a message of the video view: Close closes the overlay, Save runs the save path, the
    /// rest goes to the player.
    fn video_message(&mut self, message: VideoViewMessage) -> Task<Message> {
        match message {
            VideoViewMessage::Close => self.route(Message::CloseOverlay),
            VideoViewMessage::Save => match &self.video {
                Some(video) => {
                    let clip = video.clip();
                    self.save_media(clip.source.clone(), clip.name.clone())
                }
                None => Task::none(),
            },
            message => {
                if let Some(video) = &mut self.video {
                    video.update(message);
                }
                Task::none()
            }
        }
    }

    /// Escape leaves a reply or an edit in the thread composer first (the thread is drawn over
    /// the room), then in the main composer. A captured Escape belongs to the widget that took
    /// it, and returns None. Returns None when neither composer is in a reply or an edit.
    fn leave_composer_mode(&mut self, captured: bool) -> Option<Task<Message>> {
        if captured {
            return None;
        }
        if let Some(task) = self.thread_composer.leave_mode() {
            return Some(task.map(Message::ThreadComposer));
        }
        self.composer
            .leave_mode()
            .map(|task| task.map(Message::Composer))
    }

    /// Opens the thread rooted on `root` in the open room, and shows the right panel if it is
    /// hidden: the thread takes the panel's place. Does nothing without an open room.
    fn open_thread(&mut self, root: EventId) -> Task<Message> {
        let Some(room) = self.room.timeline_room().cloned() else {
            return Task::none();
        };
        self.thread.open(room, root);
        self.thread.set_pinned(self.room.pinned().clone());
        if self.shell.right_panel_open() {
            Task::none()
        } else {
            self.shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::Shell)
        }
    }

    /// Shows the notifications page of the right panel, and shows the panel when it is hidden.
    /// An open thread is closed: the thread is drawn first in the panel, so the page would be
    /// hidden behind it. When the page is already shown, the bell closes the panel.
    fn open_notifications(&mut self) -> Task<Message> {
        let page_shown = self.shell.right_panel_open()
            && self.right_panel.page() == &screens::right_panel::Page::Notifications
            && self.thread.key().is_none();
        if page_shown {
            return self
                .shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::Shell);
        }
        self.thread.close();
        self.open_right_panel_page(screens::right_panel::Message::OpenNotifications)
    }

    /// The title of the room list: the name of the selected space, "Home" when none is.
    fn room_list_title(&self) -> String {
        match self.spaces.scope() {
            SpaceScope::Space(id) => self
                .spaces
                .spaces()
                .iter()
                .find(|space| &space.id == id)
                .map(|space| space.name.clone())
                .unwrap_or_else(|| t!("w6-spaces-home")),
            SpaceScope::Home { .. } => t!("w6-spaces-home"),
        }
    }

    /// Applies `message` to the right panel, and shows the panel when it is hidden (see
    /// [`Self::open_notifications`]).
    fn open_right_panel_page(&mut self, message: screens::right_panel::Message) -> Task<Message> {
        let page = self.right_panel.update(message).map(Message::RightPanel);
        if self.shell.right_panel_open() {
            page
        } else {
            let show = self
                .shell
                .update(screens::shell::Message::ToggleRightPanel)
                .map(Message::Shell);
            Task::batch([page, show])
        }
    }

    /// Handles what the thread view asks for: its close button, the save of a media file, the
    /// jump to an event of the room, and the message dialogs of a reply.
    fn thread_intent(&mut self, intent: screens::thread::Intent) -> Task<Message> {
        use screens::thread::Intent;
        match intent {
            Intent::Close => {
                self.thread.close();
                Task::none()
            }
            Intent::SaveMedia { source, name } => self.save_media(source, name),
            Intent::OpenImage(picture) => self.open_lightbox(picture),
            Intent::OpenVideo(clip) => self.open_video(clip),
            Intent::JumpTo(event) => match self.room.current().cloned() {
                Some(room) => self.room.jump_to(room, event).map(Message::Room),
                None => Task::none(),
            },
            Intent::OpenEvent(room, event) => self.open_event(room, event),
            Intent::JumpByChoice(choice) => self
                .room
                .jump_by_choice(choice, now_ms(), &local_zone())
                .map(Message::Room),
            Intent::Forward(message) => {
                self.forward_message(message);
                Task::none()
            }
            Intent::ViewSource(message) => {
                self.view_source(message);
                Task::none()
            }
            Intent::EditHistory(message) => {
                self.edit_history(message);
                Task::none()
            }
            Intent::Report { message, sender } => {
                self.report_message(message, sender);
                Task::none()
            }
            Intent::EndPoll(message) => {
                self.end_poll(message);
                Task::none()
            }
            Intent::EditPoll(message) => {
                self.edit_poll(message);
                Task::none()
            }
            Intent::Reply(key) => match self.thread.event(&key) {
                Some(event) => self
                    .thread_composer
                    .reply_to(event)
                    .map(Message::ThreadComposer),
                None => Task::none(),
            },
            Intent::Edit(key) => match self.thread.event(&key) {
                Some(event) => self
                    .thread_composer
                    .edit(event)
                    .map(Message::ThreadComposer),
                None => Task::none(),
            },
            Intent::Quote(text) => self
                .thread_composer
                .quote(&text)
                .map(Message::ThreadComposer),
        }
    }

    /// Handles what the thread's composer asks for.
    fn thread_composer_intent(&mut self, intent: screens::composer::Intent) -> Task<Message> {
        use screens::composer::Intent;
        match intent {
            Intent::Notify(text) => {
                self.error_toast(text);
                Task::none()
            }
            Intent::Suggest { kind, query } => {
                self.thread_composer.suggest(
                    kind,
                    query,
                    self.right_panel.members(),
                    self.room_list.rooms(),
                );
                Task::none()
            }
            Intent::DecorationClicked { source, id, anchor } => {
                self.decoration_clicked(ComposerSlot::Thread, source, id, anchor);
                Task::none()
            }
            Intent::External(message) => self.extras.update(message).map(Message::Extras),
            // Edit of the last message is for the main timeline only.
            Intent::EditLast => {
                tracing::debug!(?intent, "not available in a thread");
                Task::none()
            }
            // Files cannot be sent in a thread: SendAttachment has no thread, so the clipboard
            // and the file picker are not offered there and their requests are dropped.
            Intent::ReadClipboard | Intent::PickFiles => {
                tracing::debug!(?intent, "files cannot be sent in a thread");
                Task::none()
            }
            // The poll is created in the thread: its root is the thread of the poll.
            Intent::CreatePoll => {
                let root = self.thread.key().map(|(_, root)| root.clone());
                self.create_poll(root);
                Task::none()
            }
            // The location is shared in the thread: its root is the thread of the location.
            Intent::ShareLocation => {
                let root = self.thread.key().map(|(_, root)| root.clone());
                self.share_location(root);
                Task::none()
            }
            // Recording is wired with the host's recorder (M1e).
            Intent::StartRecording | Intent::CancelRecording | Intent::SendRecording => {
                Task::none()
            }
            // The thread panel has no timeline of its own to scroll: only the room one.
            Intent::Sent => Task::none(),
            Intent::ShowHelp => {
                self.show_help();
                Task::none()
            }
            Intent::ShowDevtools(room) => self.show_devtools(room),
            Intent::PickRoomAvatar(room) => {
                self.pick_picture(move |picked| Message::SlashAvatarRead(room.clone(), picked))
            }
            Intent::SetRoomAvatarUrl { room, url } => {
                self.send(Command::Rooms(RoomsCmd::SetRoomAvatarUrl {
                    request: RequestId::next(),
                    room,
                    url,
                }));
                Task::none()
            }
            Intent::Invite { room, user, reason } => {
                self.invite(Invite { room, user, reason });
                Task::none()
            }
        }
    }

    /// Handles an intent of the extras screen and its mods.
    fn extras_intent(&mut self, intent: screens::extras::Intent) -> Task<Message> {
        match intent {
            screens::extras::Intent::Decorations { slot, text, items } => {
                self.autocorrect_composer(slot).set_external_decorations(
                    screens::extras::autocorrect::SOURCE,
                    &text.0,
                    items,
                );
                Task::none()
            }
            screens::extras::Intent::OpenRoom(room) => self.open_room(&room),
            screens::extras::Intent::OpenOverlay => {
                match self.overlay {
                    None => self.overlay = Some(Overlay::Extras),
                    // The settings "Open" button of a subscription: its matches replace the
                    // settings dialog.
                    Some(Overlay::UserSettings) => {
                        self.user_settings.close();
                        self.overlay = Some(Overlay::Extras);
                    }
                    Some(_) => {}
                }
                Task::none()
            }
            // The "+N" button: the Subscriptions settings page, in the user settings. Another
            // dialog stays and the intent is dropped (open_intent does nothing then).
            screens::extras::Intent::OpenSubscriptionSettings => {
                if self.overlay == Some(Overlay::Extras) {
                    self.extras.overlay_closed();
                    self.overlay = None;
                }
                self.open_intent(screens::shell::Intent::OpenUserSettingsAt(
                    screens::user_settings::Section::Extensions,
                ));
                Task::none()
            }
            screens::extras::Intent::AttachGif { target, attachment } => {
                self.attach_gif(target, attachment)
            }
            screens::extras::Intent::JumpToEvent { room, event } => {
                // Jump closes the saved messages dialog first.
                if self.overlay == Some(Overlay::Extras) {
                    self.extras.overlay_closed();
                    self.overlay = None;
                }
                self.open_event(room, event)
            }
            screens::extras::Intent::ApplyPresence(forced) => {
                self.apply_forced_presence(forced);
                Task::none()
            }
            screens::extras::Intent::ThemeChanged => {
                self.apply_theme();
                Task::none()
            }
            screens::extras::Intent::PickThemeFile => {
                let pick = (self.host.pick_files)(t!("w10-themes-pick-title"));
                Task::perform(pick, |paths| paths).then(read_theme_file)
            }
            screens::extras::Intent::PickThemeImage { blurred } => {
                tracing::info!(blurred, "theme image: file dialog opened");
                let pick = (self.host.pick_files)(t!("w10-themes-image-pick-title"));
                Task::perform(pick, |paths| paths)
                    .then(move |paths| prepare_theme_image(paths, blurred))
            }
        }
    }

    /// The composer of an Autocorrect slot.
    fn autocorrect_composer(&mut self, slot: ComposerSlot) -> &mut screens::composer::State {
        match slot {
            ComposerSlot::Room => &mut self.composer,
            ComposerSlot::Thread => &mut self.thread_composer,
        }
    }

    /// Gives the composers' texts to the Autocorrect check, and the native spellcheck setting to
    /// both composers. Nothing is sent while the feature is off.
    fn sync_autocorrect(&mut self) -> Vec<Task<Message>> {
        let native_off = self.extras.native_spellcheck_off();
        self.composer.set_native_spelling(!native_off);
        self.thread_composer.set_native_spelling(!native_off);
        let clean_urls = self.extras.clean_urls_on();
        self.composer.set_clean_urls(clean_urls);
        self.thread_composer.set_clean_urls(clean_urls);
        // The rules are given again only when they changed (compiled by the extras state).
        let revision = self.extras.text_rules_revision();
        if self.text_rules_revision != Some(revision) {
            self.text_rules_revision = Some(revision);
            let rules = self.extras.text_rules().to_vec();
            self.composer.set_text_rules(rules.clone());
            self.thread_composer.set_text_rules(rules);
        }
        let anonymise = self.extras.anonymise_uploads_on();
        self.composer.set_anonymise_uploads(anonymise);
        self.thread_composer.set_anonymise_uploads(anonymise);
        if !self.extras.autocorrect_on() {
            // Turned on again later: both texts are given again then.
            self.autocorrect_revisions = [None, None];
            return Vec::new();
        }
        let mut tasks = Vec::new();
        for slot in [ComposerSlot::Room, ComposerSlot::Thread] {
            let revision = self.autocorrect_composer(slot).text_revision();
            let seen = *self.autocorrect_revision(slot);
            // The text is cloned only when it changed, or when the settings were read since.
            if seen == Some(revision) && !self.extras.wants_text(slot) {
                continue;
            }
            *self.autocorrect_revision(slot) = Some(revision);
            let text = self.autocorrect_composer(slot).text();
            tasks.push(self.extras.composer_text(slot, text).map(Message::Extras));
        }
        tasks
    }

    /// Tells the room and thread timelines whether their pictures and videos are blurred: the
    /// BlurMedia mod is on and its scope covers the open room (a direct message or not).
    fn sync_blur_media(&mut self) {
        let blur = self.extras.blur_media(self.room.is_direct());
        self.room.set_blur(blur);
        self.thread.set_blur(blur);
    }

    /// Tells the room and thread timelines whether their quote cards are on: the
    /// MessageLinkPreviews mod is on.
    fn sync_quote_links(&mut self) {
        let on = self.extras.message_link_previews_on();
        self.room.set_quote_links(on);
        self.thread.set_quote_links(on);
    }

    /// Tells the avatars and the screens whether the streamer mode hides the names, the avatars
    /// and the previews: they read the flag when they are drawn. It is on while the StreamerMode
    /// feature is on, and while the features are not known yet (see `streamer_hides`).
    fn sync_streamer_mode(&self) {
        avatar::set_streamer_mode(self.extras.streamer_hides());
    }

    /// The revision of a composer's text last given to the Autocorrect check.
    fn autocorrect_revision(&mut self, slot: ComposerSlot) -> &mut Option<u64> {
        match slot {
            ComposerSlot::Room => &mut self.autocorrect_revisions[0],
            ComposerSlot::Thread => &mut self.autocorrect_revisions[1],
        }
    }

    /// A click on a decoration of a composer. The Autocorrect mod's matches open their popover,
    /// for the text the composer holds; other sources are only logged (their text is not).
    fn decoration_clicked(
        &mut self,
        slot: ComposerSlot,
        source: &'static str,
        id: u64,
        anchor: Rectangle,
    ) {
        if source != screens::extras::autocorrect::SOURCE {
            tracing::debug!(source, id, "decoration clicked");
            return;
        }
        let text = self.autocorrect_composer(slot).text();
        if let Some(items) = self.extras.autocorrect_popover(slot, id, &text) {
            self.autocorrect_composer(slot)
                .open_external_popover(anchor, items);
        }
    }

    /// Handles what the composer asks for. Clipboard files and uploads are 6.5b.
    fn composer_intent(&mut self, intent: screens::composer::Intent) -> Task<Message> {
        use screens::composer::Intent;
        match intent {
            Intent::DecorationClicked { source, id, anchor } => {
                self.decoration_clicked(ComposerSlot::Room, source, id, anchor);
                Task::none()
            }
            Intent::External(message) => self.extras.update(message).map(Message::Extras),
            Intent::EditLast => match self.room.last_editable() {
                Some(event) => self.composer.edit(event).map(Message::Composer),
                None => Task::none(),
            },
            Intent::ReadClipboard => self.read_clipboard_image(),
            Intent::PickFiles => self.pick_files(),
            Intent::Notify(text) => {
                self.error_toast(text);
                Task::none()
            }
            Intent::Suggest { kind, query } => {
                self.composer.suggest(
                    kind,
                    query,
                    self.right_panel.members(),
                    self.room_list.rooms(),
                );
                Task::none()
            }
            Intent::CreatePoll => {
                self.create_poll(None);
                Task::none()
            }
            Intent::ShareLocation => {
                self.share_location(None);
                Task::none()
            }
            Intent::StartRecording => self.start_recording(),
            Intent::CancelRecording => {
                self.cancel_recording();
                Task::none()
            }
            Intent::SendRecording => self.send_recording(),
            Intent::Sent => self
                .room
                .update(screens::room::Message::JumpToBottom)
                .map(Message::Room),
            Intent::ShowHelp => {
                self.show_help();
                Task::none()
            }
            Intent::ShowDevtools(room) => self.show_devtools(room),
            Intent::PickRoomAvatar(room) => {
                self.pick_picture(move |picked| Message::SlashAvatarRead(room.clone(), picked))
            }
            Intent::SetRoomAvatarUrl { room, url } => {
                self.send(Command::Rooms(RoomsCmd::SetRoomAvatarUrl {
                    request: RequestId::next(),
                    room,
                    url,
                }));
                Task::none()
            }
            Intent::Invite { room, user, reason } => {
                self.invite(Invite { room, user, reason });
                Task::none()
            }
        }
    }

    /// Sends `/invite`. With the Preferences switch on, the profile of the person is looked up
    /// first and the answer comes back to [`Self::answer_invite_check`]; else the invite goes at
    /// once.
    fn invite(&mut self, invite: Invite) {
        if !self.display_prefs.prompt_before_invite_unknown {
            self.send_invite(invite);
            return;
        }
        let request = RequestId::next();
        let user = invite.user.clone();
        if self.send(Command::Rooms(RoomsCmd::GetUserProfile { request, user })) {
            self.invite_checks.push((request, invite));
        } else {
            self.error_toast(t!(
                "w11-invite-failed",
                users = invite.user.as_str().to_owned()
            ));
        }
    }

    /// Sends the invite to the core.
    fn send_invite(&self, invite: Invite) {
        self.send(Command::Rooms(RoomsCmd::InviteUser {
            request: RequestId::next(),
            room: invite.room,
            user: invite.user,
            reason: invite.reason,
        }));
    }

    /// Applies the core's answer to a profile look-up of `/invite`: the person exists, so the
    /// invite is sent; the person is not found, so the warning opens; another failure is a toast
    /// and nothing is sent. Answers to other requests are ignored.
    fn answer_invite_check(&mut self, event: &Event) {
        let request = match event {
            Event::Rooms(RoomsEvt::UserProfile { request, .. }) => *request,
            Event::Error {
                request: Some(request),
                ..
            } => *request,
            _ => return,
        };
        let Some(index) = self
            .invite_checks
            .iter()
            .position(|(pending, _)| *pending == request)
        else {
            return;
        };
        let (_, invite) = self.invite_checks.remove(index);
        match event {
            Event::Rooms(RoomsEvt::UserProfile { .. }) => self.send_invite(invite),
            Event::Error {
                kind: lattice_core::api::ErrorKind::NotFound,
                ..
            } => self.warn_unknown_invite(invite),
            _ => self.error_toast(t!(
                "w11-invite-failed",
                users = invite.user.as_str().to_owned()
            )),
        }
    }

    /// Opens the warning about a person whose profile was not found. With another overlay open
    /// the warning has no place: a toast says the person may not exist, and nothing is sent.
    fn warn_unknown_invite(&mut self, invite: Invite) {
        if self.overlay.is_some() {
            self.error_toast(t!(
                "w11-invite-unknown",
                users = invite.user.as_str().to_owned()
            ));
            return;
        }
        self.dialogs.invite_unknown.open(invite);
        self.overlay = Some(Overlay::InviteUnknown);
    }

    /// Opens the command help dialog (`/help`). With another overlay open, says so in a toast
    /// and keeps that overlay: the composer has already cleared the command.
    fn show_help(&mut self) {
        if self.overlay.is_some() {
            self.info_toast(t!("w11-slash-help-busy"));
            return;
        }
        self.message_dialogs.open_help();
        self.overlay = Some(Overlay::MessageDialog);
    }

    /// Opens the developer tools dialog of `room` (`/devtools`), named as the room header names
    /// it. Ignored while another overlay is open, as the other dialogs are.
    fn show_devtools(&mut self, room: RoomId) -> Task<Message> {
        let name = self.room_name(&room);
        self.open_dialog(Overlay::Devtools, |dialogs| {
            dialogs.devtools.open(room, name);
            Task::none()
        })
    }

    /// Asks the user for a picture, then reads it: `done` wraps the result (see
    /// [`read_picture`]). Used by the room settings and by `/roomavatar`.
    fn pick_picture(
        &self,
        done: impl Fn(Option<(String, Vec<u8>)>) -> Message + Clone + Send + 'static,
    ) -> Task<Message> {
        let pick = (self.host.pick_files)(t!("w6-app-avatar-pick-title"));
        Task::future(pick).then(move |paths| read_picture(paths, done.clone()))
    }

    /// Handles what the right panel asks for. Its dialogs are 6.10a, 6.6 and F50.
    fn right_panel_intent(&mut self, intent: screens::right_panel::Intent) -> Task<Message> {
        match intent {
            screens::right_panel::Intent::Invite(room) => self.open_invite(room),
            screens::right_panel::Intent::ShareRoom(room) => self.open_share_room(room),
            screens::right_panel::Intent::CopyRoomLink(room) => self.copy_room_link(room),
            screens::right_panel::Intent::ReportRoom(room) => {
                self.report_room(room);
                Task::none()
            }
            screens::right_panel::Intent::ReportUser(user) => {
                self.report_user(user);
                Task::none()
            }
            screens::right_panel::Intent::CopyUserId(user) => {
                self.copy_text(user.as_str().to_owned(), t!("w11-copied"))
            }
            screens::right_panel::Intent::Verify(user) => {
                self.open_user_verification(user);
                Task::none()
            }
            screens::right_panel::Intent::OpenSettings(room) => {
                let is_space = self.room_is_space(&room);
                self.open_room_settings(room, is_space);
                Task::none()
            }
            screens::right_panel::Intent::OpenThread(root) => self.open_thread(root),
            screens::right_panel::Intent::OpenEvent { room, event } => self.open_event(room, event),
            screens::right_panel::Intent::SaveFile { source, name } => {
                self.save_media(source, name)
            }
            screens::right_panel::Intent::Close => {
                if self.shell.right_panel_open() {
                    self.shell
                        .update(screens::shell::Message::ToggleRightPanel)
                        .map(Message::Shell)
                } else {
                    Task::none()
                }
            }
        }
    }

    /// Opens the share-room dialog of `room`, which asks the core for its alias. Ignored while
    /// another dialog is open, so it is never replaced.
    fn open_share_room(&mut self, room: RoomId) -> Task<Message> {
        let via = self.room_via(&room);
        self.open_dialog(Overlay::ShareRoom, |dialogs| {
            dialogs.share_room.open(room, via);
            Task::none()
        })
    }

    /// Copies the link of `room` to the clipboard (the room list's "Copy room link" and the right
    /// panel's "Copy link"). The link names the room by its alias when the core has one, which
    /// is asked for first (see [`Self::link_answer`]); without a core, the room ID link is copied.
    fn copy_room_link(&mut self, room: RoomId) -> Task<Message> {
        let via = self.room_via(&room);
        let request = RequestId::next();
        let asked = self.send(Command::Rooms(RoomsCmd::GetAliases {
            request,
            room: room.clone(),
        }));
        if asked {
            self.pending_link = Some((request, room, via));
            Task::none()
        } else {
            self.copy_text(
                permalink::room_link(&room, None, &via),
                t!("w11-link-copied"),
            )
        }
    }

    /// Answers the alias lookup asked for by [`Self::copy_room_link`]: the link names the room by
    /// its alias, or by its ID when the lookup fails. Other answers are left to the screens.
    fn link_answer(&mut self, event: &Event) -> Task<Message> {
        let Some((pending, room, via)) = self.pending_link.clone() else {
            return Task::none();
        };
        match event {
            Event::Rooms(RoomsEvt::Aliases { request, aliases }) if *request == pending => {
                self.pending_link = None;
                let link = permalink::room_link(&room, aliases.canonical.as_deref(), &via);
                self.copy_text(link, t!("w11-link-copied"))
            }
            Event::Error {
                request: Some(request),
                ..
            } if *request == pending => {
                self.pending_link = None;
                self.copy_text(
                    permalink::room_link(&room, None, &via),
                    t!("w11-link-copied"),
                )
            }
            _ => Task::none(),
        }
    }

    /// Writes `text` to the clipboard and says so with the `confirmation` toast. The room link
    /// copies and the user ID copy both go through here.
    fn copy_text(&mut self, text: String, confirmation: String) -> Task<Message> {
        self.success_toast(confirmation);
        iced::clipboard::write(text)
    }

    /// The servers a link to `room` names: the members of the open room when the right panel shows
    /// it, and the own user's server (see [`permalink::via_servers`]).
    fn room_via(&self, room: &RoomId) -> Vec<String> {
        let members = if self.right_panel.room() == Some(room) {
            self.right_panel.members()
        } else {
            &[]
        };
        permalink::via_servers(room, members, self.own_user.as_ref())
    }

    /// Opens the invite dialog (the start-chat dialog in invite mode) for `room`, with the
    /// members of the room the right panel shows, when it shows this room. Ignored while another
    /// dialog is open, so it is never replaced.
    fn open_invite(&mut self, room: RoomId) -> Task<Message> {
        let name = self.room_name(&room);
        let members = if self.right_panel.room() == Some(&room) {
            self.right_panel.members().to_vec()
        } else {
            Vec::new()
        };
        let prompt = self.display_prefs.prompt_before_invite_unknown;
        self.open_dialog(Overlay::StartDm, |dialogs| {
            dialogs.start_dm.set_prompt_unknown(prompt);
            dialogs.start_dm.open_invite(room, name, &members);
            screens::dialogs::start_dm::State::focus_task().map(screens::dialogs::Message::StartDm)
        })
    }

    /// Starts the verification of `user` (the right panel's Verify) and shows its dialog.
    /// Ignored while another dialog is open, so it is never replaced.
    fn open_user_verification(&mut self, user: UserId) {
        if self.overlay.is_some() {
            return;
        }
        self.open_verification(screens::verification::Entry::VerifyUser(user));
    }

    /// Opens the settings dialog of a room or space (`is_space`: its tabs). Ignored while another
    /// dialog is open, so it is never replaced.
    fn open_room_settings(&mut self, room: RoomId, is_space: bool) {
        if self.overlay.is_some() {
            return;
        }
        self.room_settings
            .open(room, self.own_user.clone(), is_space);
        self.overlay = Some(Overlay::RoomSettings);
    }

    /// Whether `room` is a space, as the room list or the right panel knows it. A room they do
    /// not know is a room.
    fn room_is_space(&self, room: &RoomId) -> bool {
        self.room_list
            .rooms()
            .iter()
            .find(|summary| &summary.id == room)
            .map(|summary| summary.is_space)
            .or_else(|| {
                self.right_panel
                    .summary()
                    .filter(|summary| &summary.id == room)
                    .map(|summary| summary.is_space)
            })
            .unwrap_or(false)
    }

    /// The name of a room or space for a dialog title: from the room list, else the space bar,
    /// else the room id.
    fn room_name(&self, room: &RoomId) -> String {
        self.room_list
            .rooms()
            .iter()
            .find(|summary| &summary.id == room)
            .map(|summary| summary.name.clone())
            .or_else(|| {
                self.spaces
                    .spaces()
                    .iter()
                    .find(|space| &space.id == room)
                    .map(|space| space.name.clone())
            })
            .unwrap_or_else(|| room.as_str().to_owned())
    }

    /// Leaves the space home, if one is shown in the room pane.
    fn close_explore(&mut self) {
        if self.spaces.main_page_open() {
            let _ = self.spaces.update(screens::spaces::Message::CloseExplore);
        }
    }

    /// Handles what the space bar and the space home ask for. The hierarchy subscription
    /// follows [`screens::spaces::State::explored`], so explore intents need nothing here.
    fn spaces_intent(&mut self, intent: screens::spaces::Intent) -> Task<Message> {
        match intent {
            screens::spaces::Intent::Explore(_) | screens::spaces::Intent::CloseExplore => {
                Task::none()
            }
            screens::spaces::Intent::AddExisting(_) => {
                self.spaces.open_add_existing(self.room_list.rooms());
                Task::none()
            }
            screens::spaces::Intent::Error(text) => {
                self.error_toast(text);
                Task::none()
            }
            screens::spaces::Intent::OpenRoom(room) => {
                self.close_explore();
                self.open_room(&room)
            }
            screens::spaces::Intent::OpenSettings(space) => {
                self.open_room_settings(space, true);
                Task::none()
            }
        }
    }

    /// Handles what the room settings dialog asks for: the avatar picker, the clipboard.
    fn room_settings_intent(&mut self, intent: screens::room_settings::Intent) -> Task<Message> {
        match intent {
            screens::room_settings::Intent::PickAvatar(room) => {
                self.pick_picture(move |picked| Message::RoomAvatarRead(room.clone(), picked))
            }
            screens::room_settings::Intent::Copy(text) => iced::clipboard::write(text),
            screens::room_settings::Intent::OpenRoom(room) => {
                self.room_settings.close();
                self.overlay = None;
                self.open_room(&room)
            }
        }
    }

    /// Handles what the user settings dialog asks for: the avatar picker, the clipboard, the file
    /// dialogs of the room keys.
    fn user_settings_intent(&mut self, intent: screens::user_settings::Intent) -> Task<Message> {
        match intent {
            screens::user_settings::Intent::PickOwnAvatar => {
                let pick = (self.host.pick_files)(t!("w11-account-avatar-pick-title"));
                Task::perform(pick, |paths| paths)
                    .then(|paths| read_picture(paths, Message::OwnAvatarRead))
            }
            screens::user_settings::Intent::Copy(text) => iced::clipboard::write(text),
            // The dialog replaces the settings: only one overlay is open at a time.
            screens::user_settings::Intent::OpenRageshake => {
                self.user_settings.close();
                self.overlay = None;
                self.open_dialog(Overlay::Rageshake, |dialogs| {
                    dialogs.rageshake.open();
                    Task::none()
                })
            }
            screens::user_settings::Intent::CheckForUpdate => self.check_for_update(true),
            screens::user_settings::Intent::InstallUpdate(version) => self.install_update(version),
            screens::user_settings::Intent::PickKeysFile => {
                let pick = (self.host.pick_files)(t!("w11-encryption-import-pick-title"));
                Task::perform(pick, Message::KeysImportPicked)
            }
            screens::user_settings::Intent::SaveKeysFile => {
                let save = (self.host.save_file)(
                    t!("w11-encryption-export-save-title"),
                    "element-keys.txt".to_owned(),
                );
                Task::perform(save, Message::KeysExportPath)
            }
            // The host reads both at once, off the UI thread; the tab gets them as one answer.
            screens::user_settings::Intent::LoadDesktop => {
                let read = self.host.read_autostart.clone();
                let autostart_job = tokio::task::spawn_blocking(move || read());
                let dictionaries = self.host.spell_languages.clone();
                let languages_job = tokio::task::spawn_blocking(move || dictionaries());
                let tray = self.host.tray_supported;
                Task::perform(
                    async move {
                        DesktopHost {
                            autostart: autostart_job
                                .await
                                .unwrap_or_else(|err| Err(err.to_string())),
                            languages: languages_job.await.unwrap_or_default(),
                            tray,
                        }
                    },
                    |host| {
                        Message::UserSettings(screens::user_settings::Message::Desktop(
                            desktop::Message::HostLoaded(host),
                        ))
                    },
                )
            }
            screens::user_settings::Intent::SetAutostart(on) => {
                let write = self.host.write_autostart.clone();
                let job = tokio::task::spawn_blocking(move || write(on));
                Task::perform(
                    async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
                    move |result| {
                        Message::UserSettings(screens::user_settings::Message::Desktop(
                            desktop::Message::AutostartWritten(on, result),
                        ))
                    },
                )
            }
            // The host lists the three kinds at once, each off the UI thread; the tab gets them as
            // one answer.
            screens::user_settings::Intent::ListMediaDevices(generation) => {
                let list = self.host.list_media_devices.clone();
                let jobs =
                    [MediaKind::Microphone, MediaKind::Speaker, MediaKind::Camera].map(|kind| {
                        let list = list.clone();
                        tokio::task::spawn_blocking(move || list(kind))
                    });
                let [microphones, speakers, cameras] = jobs;
                Task::perform(
                    async move {
                        voice::Message::Listed {
                            generation,
                            microphones: media_list(microphones.await),
                            speakers: media_list(speakers.await),
                            cameras: media_list(cameras.await),
                        }
                    },
                    |listed| Message::UserSettings(screens::user_settings::Message::Voice(listed)),
                )
            }
            // The flow replaces the settings dialog, which closes: its state is not kept hidden.
            // A setting write still pending is dropped with it: the core answers it regardless,
            // and the tab shows the stored value when it is opened again.
            screens::user_settings::Intent::OpenVerification(entry) => {
                self.user_settings.close();
                self.open_verification(entry);
                Task::none()
            }
        }
    }

    /// Gives the right panel the open room and its summary from the room list. Also on a summary
    /// change of the same room (name, topic): the panel then keeps its page and members.
    fn sync_right_panel(&mut self) {
        let open = self.room.timeline_room();
        let summary = open.and_then(|id| self.room_list.rooms().iter().find(|room| &room.id == id));
        if self.right_panel.room() != open || self.right_panel.summary() != summary {
            self.right_panel.set_room(open.cloned(), summary.cloned());
        }
    }

    /// Reads the clipboard image on a blocking thread and encodes it as PNG. The result comes back
    /// as [`Message::ClipboardImage`]. Needs the tokio runtime of the binary on the UI thread.
    fn read_clipboard_image(&self) -> Task<Message> {
        let read = self.host.read_clipboard_image.clone();
        let job = tokio::task::spawn_blocking(move || read().and_then(encode_png));
        Task::perform(
            async move { job.await.ok().flatten() },
            Message::ClipboardImage,
        )
    }

    /// Handles an event from the OS layer.
    fn host_event(&mut self, event: HostEvent) -> Task<Message> {
        match event {
            HostEvent::ToggleWindow if self.window_visible => self.hide_window(),
            HostEvent::ToggleWindow | HostEvent::ShowWindow => self.show_window(),
            HostEvent::Quit => {
                self.flush_drafts();
                iced::exit()
            }
            // The window is not shown here: a second launch shows it itself, unless it was --hidden.
            HostEvent::DeepLinks(links) => self.deep_links(&links),
            HostEvent::OpenRoom(room) => {
                Task::batch([self.show_window(), self.open_room(&RoomId::from(room))])
            }
            // The dictionaries are loaded: the composers mark their misspelled words again.
            HostEvent::SpellCheckReady => {
                self.composer.recheck_spelling();
                self.thread_composer.recheck_spelling();
                Task::none()
            }
        }
    }

    /// Handles the deep links of the command line or of a second launch. A room opens as a
    /// notification click does. Aliases and users are not supported yet.
    fn deep_links(&mut self, links: &[String]) -> Task<Message> {
        let mut tasks = Vec::new();
        for link in links {
            match parse_deep_link(link) {
                Some(DeepLink::Room(room)) => tasks.push(self.open_room(&RoomId::from(room))),
                Some(DeepLink::Alias(_, _)) => {
                    tracing::info!("alias deep link: not supported yet");
                }
                Some(DeepLink::User(_)) => {
                    tracing::info!("user deep link: not supported yet");
                }
                None => tracing::info!("deep link not recognised, ignored"),
            }
        }
        Task::batch(tasks)
    }

    /// Whether `room` is in the room list.
    fn room_is_listed(&self, room: &RoomId) -> bool {
        self.room_list
            .rooms()
            .iter()
            .any(|summary| &summary.id == room)
    }

    /// Opens `room` the way a click on its room-list row does. A room not in the room list yet
    /// (not loaded, or just upgraded) is remembered and opened when a room-list diff brings it in.
    fn open_room(&mut self, room: &RoomId) -> Task<Message> {
        if !self.room_is_listed(room) {
            tracing::info!(
                room = room.as_str(),
                "the room is not in the room list yet, it opens when it is"
            );
            self.pending_open = Some(room.clone());
            return Task::none();
        }
        self.pending_open = None;
        self.room_list
            .update(screens::room_list::Message::Open(room.clone()))
            .map(Message::RoomList)
    }

    /// Opens the room remembered by [`Self::open_room`] once the room list has it. Nothing when
    /// no room is waiting or the list still lacks it.
    fn open_pending(&mut self) -> Task<Message> {
        let Some(room) = self.pending_open.clone() else {
            return Task::none();
        };
        if !self.room_is_listed(&room) {
            return Task::none();
        }
        self.open_room(&room)
    }

    /// Routes a permalink clicked in a timeline (a pill or a link to an event): a room opens the
    /// room, a user opens its member page in the right panel, an alias asks the core for the room
    /// (see [`Self::alias_answer`]). A link that is not a permalink is logged and ignored.
    fn open_permalink(&mut self, link: &str) -> Task<Message> {
        match parse_deep_link(link) {
            Some(DeepLink::Room(room)) => self.open_room(&RoomId::from(room)),
            Some(DeepLink::User(user)) => self.open_right_panel_page(
                screens::right_panel::Message::OpenMember(UserId::from(user)),
            ),
            Some(DeepLink::Alias(alias, via)) => {
                let request = RequestId::next();
                self.pending_alias = Some((request, alias.clone(), via.clone()));
                self.send(Command::Rooms(RoomsCmd::GetRoomPreview {
                    request,
                    target: alias,
                    via,
                }));
                Task::none()
            }
            None => {
                tracing::info!("permalink not recognised, ignored");
                Task::none()
            }
        }
    }

    /// Answers the room preview asked for by an alias permalink. A room the user is in opens; any
    /// other room opens its preview dialog, which joins it through the servers of the link. When
    /// another overlay is open, the preview is not opened and an info toast says so. A failed
    /// request is an error toast. Other answers are left to the screens.
    fn alias_answer(&mut self, event: &Event) -> Task<Message> {
        let Some((pending, alias, via)) = self.pending_alias.clone() else {
            return Task::none();
        };
        match event {
            Event::Rooms(RoomsEvt::RoomPreview { request, preview }) if *request == pending => {
                self.pending_alias = None;
                if preview.membership == Some(Membership::Joined)
                    || self.room_is_listed(&preview.room)
                {
                    return self.open_room(&preview.room);
                }
                if self.overlay.is_some() {
                    self.info_toast(t!("w11-alias-preview-busy", alias = alias.as_str()));
                    return Task::none();
                }
                let preview = preview.clone();
                self.open_dialog(Overlay::RoomPreview, |dialogs| {
                    dialogs.room_preview.open(preview, alias, via);
                    Task::none()
                })
            }
            Event::Error {
                request: Some(request),
                ..
            } if *request == pending => {
                self.pending_alias = None;
                self.error_toast(t!("w11-alias-not-found", alias = alias.as_str()));
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Asks the host for a desktop notification of a new message. Skipped when the window has
    /// focus and the message is in the open room: the user is already reading it.
    fn show_notification(&self, item: &NotificationItem) {
        let reading = self.window_focused && self.room.current() == Some(&item.room);
        if reading {
            return;
        }
        // The StreamerMode feature hides the names and the body from the desktop, too.
        let (room_name, sender_name, body) = streamer::notification(
            &item.room_name,
            &item.sender_name,
            &item.body,
            self.extras.streamer_hides(),
        );
        (self.host.on_notification)(HostNotification {
            room_id: item.room.as_str().to_owned(),
            room_name,
            sender_name,
            body,
            silent: !item.is_noisy,
        });
    }

    /// Handles an event of the window: reports moves and resizes, asks for the maximised state
    /// after a resize, and hides or quits on close.
    fn window_event(&mut self, id: window::Id, event: window::Event) -> Task<Message> {
        match event {
            // Moves while maximised, and the far-off position Windows gives a minimised window,
            // are not the normal position.
            window::Event::Moved(point) => {
                if !self.window_geometry.maximised && point.x > -10_000.0 && point.y > -10_000.0 {
                    self.window_geometry.x = Some(point.x.round() as i32);
                    self.window_geometry.y = Some(point.y.round() as i32);
                    self.report_geometry();
                }
                Task::none()
            }
            window::Event::Resized(size) => window::is_maximized(id)
                .map(move |maximised| Message::WindowResized(size, maximised)),
            window::Event::Focused => {
                self.window_focused = true;
                Task::none()
            }
            window::Event::Unfocused => {
                self.window_focused = false;
                Task::none()
            }
            window::Event::CloseRequested if self.host.close_to_tray => self.hide_window(),
            window::Event::CloseRequested => {
                self.flush_drafts();
                iced::exit()
            }
            _ => Task::none(),
        }
    }

    /// Shows the main window and gives it focus.
    /// Only a hidden window gets its mode set, so showing never drops fullscreen.
    fn show_window(&mut self) -> Task<Message> {
        let was_hidden = !self.window_visible;
        self.window_visible = true;
        window::latest().and_then(move |id| {
            if was_hidden {
                Task::batch([
                    window::set_mode(id, window::Mode::Windowed),
                    window::gain_focus(id),
                ])
            } else {
                window::gain_focus(id)
            }
        })
    }

    /// Hides the main window; the app keeps running.
    fn hide_window(&mut self) -> Task<Message> {
        self.window_visible = false;
        window::latest().and_then(|id| window::set_mode(id, window::Mode::Hidden))
    }

    /// Reports the geometry of the main window to the host.
    fn report_geometry(&self) {
        (self.host.on_geometry)(self.window_geometry);
    }

    /// Reports the unread state to the host, when it changed since the last report.
    fn notify_unread(&mut self) {
        let state = unread_state(self.room_list.rooms());
        if self.last_unread != Some(state) {
            self.last_unread = Some(state);
            (self.host.on_unread)(state.0, state.1);
        }
    }

    /// Shows an error toast.
    fn error_toast(&mut self, text: String) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.shell.push_toast(Toast::new(id, Kind::Error, text));
    }

    /// Shows a success toast.
    fn success_toast(&mut self, text: String) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.shell.push_toast(Toast::new(id, Kind::Success, text));
    }

    /// Shows an info toast.
    fn info_toast(&mut self, text: String) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        self.shell.push_toast(Toast::new(id, Kind::Info, text));
    }

    /// Opens what the shell asked for: the user settings, or a verification flow.
    fn open_intent(&mut self, intent: screens::shell::Intent) {
        use screens::shell::Intent;
        use screens::verification::Entry;
        match intent {
            // Another dialog stays: opening would reset the settings behind it.
            Intent::OpenUserSettings if self.overlay.is_some() => {}
            Intent::OpenUserSettings => {
                self.user_settings.open(self.own_user.clone());
                self.user_settings.set_crypto_status(self.shell.crypto());
                self.user_settings.set_invites(self.invites());
                self.overlay = Some(Overlay::UserSettings);
            }
            // The section is picked after the open, which resets the settings to the account tab.
            Intent::OpenUserSettingsAt(_) if self.overlay.is_some() => {}
            Intent::OpenUserSettingsAt(section) => {
                self.user_settings.open(self.own_user.clone());
                self.user_settings.set_crypto_status(self.shell.crypto());
                self.user_settings.set_invites(self.invites());
                // The loads it queues go out with the other settings commands.
                let _ = self
                    .user_settings
                    .update(screens::user_settings::Message::Select(section));
                self.overlay = Some(Overlay::UserSettings);
            }
            // Another dialog stays: the feedback dialog is only opened over the shell.
            Intent::OpenFeedback if self.overlay.is_some() => {}
            Intent::OpenFeedback => {
                self.dialogs.feedback.open(self.host.rageshake_enabled);
                self.overlay = Some(Overlay::Feedback);
            }
            Intent::OpenSignOut if self.overlay.is_some() => {}
            Intent::OpenSignOut => {
                // Without a known backup state, the warning is shown: it is the safe side.
                let backup_active = self
                    .shell
                    .crypto()
                    .is_some_and(|crypto| matches!(crypto.backup, BackupStatus::Enabled));
                self.dialogs.sign_out.open(backup_active);
                self.overlay = Some(Overlay::SignOut);
            }
            Intent::OpenVerification => self.open_verification(Entry::VerifyDevice),
            Intent::OpenRecoverySetup => self.open_verification(Entry::SetUpRecovery),
            Intent::OpenRecoveryEnter => self.open_verification(Entry::EnterRecoveryKey),
        }
    }

    /// Starts a verification flow at `entry` and shows its dialog.
    fn open_verification(&mut self, entry: screens::verification::Entry) {
        self.verification.start(entry);
        self.overlay = Some(Overlay::Verification);
    }

    /// Handles what the verification screen asks for.
    fn verification_intent(&mut self, intent: screens::verification::Intent) -> Task<Message> {
        use screens::verification::Intent;
        match intent {
            // Ignored while another dialog is open: it is never replaced.
            Intent::Open if matches!(self.overlay, None | Some(Overlay::Verification)) => {
                self.overlay = Some(Overlay::Verification);
                Task::none()
            }
            Intent::Open => Task::none(),
            Intent::Close => {
                if self.overlay == Some(Overlay::Verification) {
                    self.overlay = None;
                }
                Task::none()
            }
            Intent::IncomingRequest { flow, from } => {
                self.push_incoming_request(flow, &from);
                Task::none()
            }
            Intent::SaveRecoveryKey => self.save_recovery_key(),
        }
    }

    /// Asks where to save the recovery key. The key itself is not in the message: it is read
    /// from the verification screen once the user has chosen the file.
    fn save_recovery_key(&self) -> Task<Message> {
        let save = (self.host.save_file)(
            t!("w6-app-recovery-key-save-title"),
            RECOVERY_KEY_FILE_NAME.to_owned(),
        );
        Task::perform(save, Message::RecoveryKeyPath)
    }

    /// Writes the recovery key to `path` on the blocking pool. The answer comes back as
    /// [`Message::RecoveryKeySaved`], without the key. Nothing is written without a key.
    fn write_recovery_key(&self, path: PathBuf) -> Task<Message> {
        let Some(key) = self.verification.recovery_key().map(str::to_owned) else {
            return Task::none();
        };
        // Owner-only on Unix: the key unlocks the account's encrypted history.
        let write = self.host.write_private_file.clone();
        let job = tokio::task::spawn_blocking(move || write(&path, key.as_bytes()).is_ok());
        Task::perform(
            async move { job.await.unwrap_or(false) },
            Message::RecoveryKeySaved,
        )
    }

    /// Asks the user for the files to attach. The choice comes back as [`Message::FilesPicked`].
    fn pick_files(&self) -> Task<Message> {
        let pick = (self.host.pick_files)(t!("w6-app-files-pick-title"));
        Task::perform(pick, Message::FilesPicked)
    }

    /// Toasts the answer to a media save the app asked for. Other answers are left to the screens.
    fn save_answer(&mut self, event: &Event) {
        match event {
            Event::Media(MediaEvt::Saved { request, path }) if self.saves.remove(request) => {
                let name = file_label(path);
                self.success_toast(t!("w6-app-save-media-done", name = name.as_str()));
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.saves.remove(request) => {
                self.error_toast(t!("w6-app-save-media-failed"));
            }
            _ => {}
        }
    }

    /// Toasts the members that could not be invited to the room an upgrade created. Other events
    /// are left to the screens.
    fn upgrade_invites_answer(&mut self, event: &Event) {
        if let Event::Rooms(RoomsEvt::UpgradeInvitesFailed { users, .. }) = event {
            self.error_toast(t!("w11-upgrade-invites-failed", count = users.len()));
        }
    }

    /// Keeps the thread composer on the open thread. A thread that is no longer in the open room
    /// is closed. A draft belongs to one thread: switching to another thread starts it empty.
    fn sync_thread(&mut self) {
        let stale = self
            .thread
            .key()
            .is_some_and(|(room, _)| self.room.timeline_room() != Some(room));
        if stale {
            self.thread.close();
        }
        let Some((room, root)) = self.thread.key() else {
            return;
        };
        if self.thread_composer.room() == Some(room) && self.thread_composer.thread() == Some(root)
        {
            return;
        }
        let (room, root) = (room.clone(), root.clone());
        self.thread_composer.set_room(None);
        self.thread_composer.set_thread(Some(room), Some(root));
    }

    /// Shows a toast for an incoming verification request. Its action accepts that flow; the
    /// toast's close button leaves the request waiting until it is cancelled or expires.
    fn push_incoming_request(
        &mut self,
        flow: lattice_core::api::crypto::VerificationFlow,
        from: &str,
    ) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let text = t!("w6-app-verify-request", from = from);
        let answer = |message| Message::ToastAction(id, Box::new(Message::Verification(message)));
        let accept = answer(screens::verification::Message::AcceptIncoming(flow.clone()));
        let decline = answer(screens::verification::Message::DeclineIncoming(flow));
        self.shell.push_toast(
            Toast::new(id, Kind::Info, text)
                .action(t!("w6-app-verify"), accept)
                .action(t!("w6-app-decline"), decline)
                .duration(None),
        );
    }

    /// Applies the outcome of the quick switcher: opens the chosen room, then closes the
    /// dialog whatever the outcome.
    fn quick_switcher_outcome(&mut self, outcome: SwitcherOutcome) -> Task<Message> {
        let task = match outcome {
            SwitcherOutcome::OpenRoom(room) => {
                self.close_explore();
                self.open_room(&room)
            }
            SwitcherOutcome::Closed => Task::none(),
        };
        self.dialogs.quick_switcher.close();
        if self.overlay == Some(Overlay::QuickSwitcher) {
            self.overlay = None;
        }
        task
    }

    /// Opens one of the dialogs that talk to the core over the shell. `open` sets the dialog up
    /// and returns the task that focuses its field. Ignored while another overlay is open, so it
    /// is never replaced.
    fn open_dialog(
        &mut self,
        overlay: Overlay,
        open: impl FnOnce(&mut screens::dialogs::State) -> Task<screens::dialogs::Message>,
    ) -> Task<Message> {
        if self.overlay.is_some() {
            return Task::none();
        }
        self.overlay = Some(overlay);
        open(&mut self.dialogs).map(Message::Dialogs)
    }

    /// The session the home page greets: the own user and display name, while a session runs.
    /// `own_user` outlives a logout and `own_device` does not, so the device says whether one runs.
    fn session_me(&self) -> Option<screens::room::home::Me> {
        let user_id = self.own_device.as_ref().and(self.own_user.as_ref())?;
        Some(screens::room::home::Me {
            user_id: user_id.clone(),
            name: self.own_name.clone(),
            avatar: self.own_avatar.clone(),
        })
    }

    /// Asks the core for the avatars of `uris` that are not kept yet; the answers come back as
    /// [`Message::Avatar`].
    fn want_avatars(&mut self, uris: Vec<MxcUri>) {
        for command in self.avatars.want(uris) {
            self.send(command);
        }
    }

    /// Applies the media answers and the failed fetches to the avatars. The task decodes the
    /// pictures of the avatars asked for.
    fn avatar_answer(&mut self, event: &Event) -> Task<Message> {
        if let Event::Error {
            request: Some(request),
            ..
        } = event
        {
            self.avatars.on_error(request);
        }
        match event {
            Event::Media(media) => self.avatars.on_evt(media).map(Message::Avatar),
            _ => Task::none(),
        }
    }

    /// Uploads the debug logs the dialog asked for, with the ids of the session. The host is
    /// called here; its answer comes back as [`Message::RageshakeSent`].
    fn submit_rageshake(&self, request: &screens::dialogs::rageshake::Request) -> Task<Message> {
        // `own_user` outlives a logout; `own_device` does not, so it says whether a session runs.
        let report = RageshakeReport {
            text: request.text(),
            user_id: self
                .own_device
                .as_ref()
                .and(self.own_user.as_ref())
                .map(ToString::to_string),
            device_id: self.own_device.as_ref().map(ToString::to_string),
        };
        let ticket = request.ticket;
        let upload = (self.host.submit_rageshake)(report);
        Task::perform(async move { (ticket, upload.await) }, |(ticket, result)| {
            Message::RageshakeSent(ticket, result)
        })
    }

    /// Sets the update status, here and in the Help tab. `None` when the host has no updates.
    fn set_update_status(&mut self, status: Option<UpdateStatus>) {
        self.user_settings.set_update(status.clone());
        self.update = status;
    }

    /// Looks for an update. A manual check shows Checking in the Help tab, then its outcome. An
    /// automatic one (at start, then hourly) leaves the status alone unless it finds an update.
    /// At most one check runs: a manual ask during a running check waits for its answer, which
    /// then counts as manual. Nothing runs while the host has no updates or an install runs.
    fn check_for_update(&mut self, manual: bool) -> Task<Message> {
        if matches!(self.update, None | Some(UpdateStatus::Installing)) {
            return Task::none();
        }
        if self.update_in_flight {
            if manual {
                self.update_manual_pending = true;
                self.set_update_status(Some(UpdateStatus::Checking));
            }
            return Task::none();
        }
        if manual {
            self.set_update_status(Some(UpdateStatus::Checking));
        }
        self.update_in_flight = true;
        let check = (self.host.check_update)();
        Task::perform(check, move |result| Message::UpdateChecked {
            manual,
            result,
        })
    }

    /// Applies the answer of a check. An offered version raises one sticky toast per version.
    /// A failure shows in the Help tab only when the user asked for the check. An answer that
    /// arrives while an install runs changes nothing but the check's own flags.
    fn update_checked(&mut self, manual: bool, result: Result<Option<UpdateOffer>, String>) {
        self.update_in_flight = false;
        let manual = manual || std::mem::take(&mut self.update_manual_pending);
        if self.update == Some(UpdateStatus::Installing) {
            return;
        }
        match result {
            Ok(Some(offer)) => {
                if self.update_toasted.as_deref() != Some(offer.version.as_str()) {
                    self.update_toasted = Some(offer.version.clone());
                    self.push_update_toast(&offer.version);
                }
                self.update_offer = Some(offer.clone());
                self.set_update_status(Some(UpdateStatus::Available(offer)));
            }
            Ok(None) => {
                // The manifest withdrew the offer: the Restart button must not outlive it.
                self.update_offer = None;
                if manual {
                    self.set_update_status(Some(UpdateStatus::UpToDate));
                } else if matches!(self.update, Some(UpdateStatus::Available(_))) {
                    self.set_update_status(Some(UpdateStatus::Idle));
                }
            }
            Err(error) if manual => self.set_update_status(Some(UpdateStatus::Failed(error))),
            Err(error) => tracing::warn!("update check failed: {error}"),
        }
    }

    /// Raises the sticky update toast, with the Restart to update action for `version`.
    fn push_update_toast(&mut self, version: &str) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let text = t!(
            "w10-update-toast",
            version = version,
            brand = brand::APP_NAME
        );
        let restart =
            Message::ToastAction(id, Box::new(Message::InstallUpdate(version.to_owned())));
        self.shell.push_toast(
            Toast::new(id, Kind::Info, text)
                .action(t!("w10-update-restart"), restart)
                .duration(None),
        );
    }

    /// Installs `version`, when it is the version offered. The host installs it, then answers
    /// with [`Message::UpdateInstalled`].
    fn install_update(&mut self, version: String) -> Task<Message> {
        if self.update == Some(UpdateStatus::Installing) {
            return Task::none();
        }
        let offered = self
            .update_offer
            .as_ref()
            .is_some_and(|offer| offer.version == version);
        if !offered {
            self.info_toast(t!("w10-update-none"));
            return Task::none();
        }
        self.set_update_status(Some(UpdateStatus::Installing));
        let install = (self.host.install_update)(version);
        Task::perform(install, Message::UpdateInstalled)
    }

    /// Applies the answer of an install: a success quits the app, which relaunches it; a failure
    /// shows the error in the Help tab and as a toast.
    fn update_installed(&mut self, result: Result<(), String>) -> Task<Message> {
        match result {
            Ok(()) => {
                self.flush_drafts();
                iced::exit()
            }
            Err(error) => {
                self.error_toast(t!("w10-update-install-failed", error = error.as_str()));
                self.set_update_status(Some(UpdateStatus::Failed(error)));
                Task::none()
            }
        }
    }

    /// Opens the create-a-room dialog and focuses its name field.
    fn open_create_room(&mut self) -> Task<Message> {
        self.open_dialog(Overlay::CreateRoom, |dialogs| {
            dialogs.create_room.open();
            screens::dialogs::create_room::State::focus_task()
                .map(screens::dialogs::Message::CreateRoom)
        })
    }

    /// Opens the start-chat dialog and focuses its search field.
    fn open_start_dm(&mut self) -> Task<Message> {
        let prompt = self.display_prefs.prompt_before_invite_unknown;
        self.open_dialog(Overlay::StartDm, |dialogs| {
            dialogs.start_dm.set_prompt_unknown(prompt);
            dialogs.start_dm.open();
            screens::dialogs::start_dm::State::focus_task().map(screens::dialogs::Message::StartDm)
        })
    }

    /// Opens the explore-rooms dialog (the public room directory) and focuses its search field.
    /// The rooms we are in are given to it, so that their rows say View.
    fn open_explore_rooms(&mut self) -> Task<Message> {
        let joined: HashSet<RoomId> = self
            .room_list
            .rooms()
            .iter()
            .filter(|summary| summary.membership == Membership::Joined)
            .map(|summary| summary.id.clone())
            .collect();
        self.open_dialog(Overlay::ExploreRooms, |dialogs| {
            dialogs.explore_rooms.open(joined);
            screens::dialogs::explore_rooms::State::focus_task()
                .map(screens::dialogs::Message::ExploreRooms)
        })
    }

    /// Applies how a dialog ended: closes its overlay, then opens the room it chose, if any.
    fn finish_dialog(&mut self, finished: Finished) -> Task<Message> {
        let (overlay, room) = match finished {
            Finished::CreateRoom(CreateRoomOutcome::OpenRoom(room)) => {
                (Overlay::CreateRoom, Some(room))
            }
            Finished::CreateRoom(CreateRoomOutcome::Closed) => (Overlay::CreateRoom, None),
            Finished::StartDm(StartDmOutcome::OpenRoom(room)) => (Overlay::StartDm, Some(room)),
            Finished::StartDm(StartDmOutcome::Invited(count)) => {
                self.info_toast(t!("w11-invite-done", count = count));
                (Overlay::StartDm, None)
            }
            Finished::StartDm(StartDmOutcome::Closed) => (Overlay::StartDm, None),
            Finished::ExploreRooms(ExploreRoomsOutcome::OpenRoom(room)) => {
                (Overlay::ExploreRooms, Some(room))
            }
            Finished::ExploreRooms(ExploreRoomsOutcome::Closed) => (Overlay::ExploreRooms, None),
            Finished::RoomPreview(RoomPreviewOutcome::OpenRoom(room)) => {
                (Overlay::RoomPreview, Some(room))
            }
            Finished::RoomPreview(RoomPreviewOutcome::Closed) => (Overlay::RoomPreview, None),
            Finished::ShareRoom(ShareRoomOutcome::Closed) => (Overlay::ShareRoom, None),
            Finished::Rageshake(RageshakeOutcome::Closed) => (Overlay::Rageshake, None),
            Finished::Devtools(DevtoolsOutcome::Closed) => (Overlay::Devtools, None),
            // The debug logs are asked for from the feedback dialog: its place is taken by them.
            Finished::Feedback(FeedbackOutcome::DebugLogs) => {
                self.dialogs.rageshake.open();
                self.overlay = Some(Overlay::Rageshake);
                return Task::none();
            }
            Finished::Feedback(FeedbackOutcome::Closed) => (Overlay::Feedback, None),
            Finished::InviteUnknown(InviteUnknownOutcome::Invite(invite)) => {
                self.send_invite(invite);
                (Overlay::InviteUnknown, None)
            }
            Finished::InviteUnknown(InviteUnknownOutcome::Closed) => (Overlay::InviteUnknown, None),
            Finished::SignOut(SignOutOutcome::Closed) => (Overlay::SignOut, None),
            // Set up key backup first: the sign-out dialog is replaced by the encryption settings.
            Finished::SignOut(SignOutOutcome::SetUpBackup) => {
                self.overlay = None;
                self.open_intent(screens::shell::Intent::OpenUserSettingsAt(
                    screens::user_settings::Section::Encryption,
                ));
                return Task::none();
            }
        };
        if self.overlay == Some(overlay) {
            self.overlay = None;
        }
        match room {
            Some(room) => {
                self.close_explore();
                self.open_room(&room)
            }
            None => Task::none(),
        }
    }

    /// The shell with its panes, and the open dialog over it.
    fn shell_view(&self) -> Element<'_, Message> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        // The spaces come first in the space bar, the extension slots after them.
        let mut space_bar_slots = vec![self.spaces.view_bar().map(Message::Spaces)];
        space_bar_slots.extend(self.extensions.space_bar.views(&ctx, &SpaceBarTarget));
        // The space home (or the create form) takes the room pane while a spaces page is open.
        let room = if self.search.is_open() {
            self.search.view().map(Message::Search)
        } else if self.spaces.main_page_open() {
            self.spaces.view_explore().map(Message::Spaces)
        } else {
            self.room.view(
                &self.extensions,
                &ctx,
                self.composer.view(&self.extensions, &ctx),
            )
        };
        // The user menu: our name and avatar, then the extension items after the built-in ones
        // and the extension badges over the avatar.
        let (user_id, name, avatar, extra_items, badges) = match &self.own_user {
            Some(user) => {
                let target = UserMenuTarget { user: user.clone() };
                (
                    user.as_str(),
                    self.own_name.as_deref(),
                    self.own_avatar.as_ref(),
                    self.extensions.user_menu.menu_items(&ctx, &target),
                    self.extensions.user_avatar.views(&ctx, &target),
                )
            }
            None => ("", None, None, Vec::new(), Vec::new()),
        };
        let user_menu = self
            .shell
            .user_menu(user_id, name, avatar, extra_items, badges);
        let panes = screens::shell::Panes {
            space_bar_slots,
            user_menu,
            room_list: self
                .room_list
                .view(&self.extensions, &ctx, self.room_list_title()),
            room,
            right_panel: self.shell.right_panel_open().then(|| self.right_side()),
        };
        let base = self.shell.view(panes);
        // A gradient of the Themes mod is painted behind the shell.
        let base = match self.extras.theme_background::<Message>() {
            Some(background) => iced::widget::stack(vec![background, base]).into(),
            None => base,
        };
        match self.overlay {
            None => base,
            // Full-window: the lightbox covers the shell (it draws its own background).
            Some(Overlay::Lightbox) => match &self.lightbox {
                Some(lightbox) => lightbox.view().map(Message::Lightbox),
                None => base,
            },
            // Full-window too: the video view draws its own scrim.
            Some(Overlay::Video) => match &self.video {
                Some(video) => video.view().map(Message::Video),
                None => base,
            },
            // The close X is off while the dialog works: its own button is then the way out.
            Some(Overlay::CreateRoom) => {
                let busy = self.dialogs.create_room.busy();
                let dialog = self
                    .dialogs
                    .create_room
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::CreateRoom(m)));
                modal::modal(base, dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::StartDm) => {
                let busy = self.dialogs.start_dm.busy();
                let dialog = self
                    .dialogs
                    .start_dm
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::StartDm(m)));
                modal::modal(base, dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::ExploreRooms) => {
                let busy = self.dialogs.explore_rooms.busy();
                let dialog = self
                    .dialogs
                    .explore_rooms
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::ExploreRooms(m)));
                modal::modal(base, dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::RoomPreview) => {
                let busy = self.dialogs.room_preview.busy();
                let dialog = self
                    .dialogs
                    .room_preview
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::RoomPreview(m)));
                modal::modal(base, dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(Overlay::ShareRoom) => {
                let dialog = self
                    .dialogs
                    .share_room
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::ShareRoom(m)));
                modal::modal(base, dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::Rageshake) => {
                let dialog = self
                    .dialogs
                    .rageshake
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::Rageshake(m)));
                modal::modal(base, dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::Devtools) => {
                let dialog = self
                    .dialogs
                    .devtools
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::Devtools(m)));
                modal::modal(base, dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::Feedback) => {
                let dialog = self
                    .dialogs
                    .feedback
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::Feedback(m)));
                modal::modal(base, dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::InviteUnknown) => {
                let dialog = self
                    .dialogs
                    .invite_unknown
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::InviteUnknown(m)));
                modal::modal(base, dialog, Some(Message::CloseOverlay))
            }
            Some(Overlay::SignOut) => {
                let busy = self.dialogs.sign_out.busy();
                let dialog = self
                    .dialogs
                    .sign_out
                    .dialog(|m| Message::Dialogs(screens::dialogs::Message::SignOut(m)));
                // Refused while signing out: the scrim and the close button do nothing then.
                modal::modal(base, dialog, (!busy).then_some(Message::CloseOverlay))
            }
            Some(overlay) => {
                let (title, body): (String, Element<'_, Message>) = match overlay {
                    Overlay::UserSettings => (
                        t!("shell-settings"),
                        self.user_settings.view(&self.extensions, &ctx),
                    ),
                    Overlay::Verification => {
                        let title = self.verification.title();
                        let title = if title.is_empty() {
                            t!("shell-verify-device")
                        } else {
                            title
                        };
                        (title, self.verification.view().map(Message::Verification))
                    }
                    Overlay::QuickSwitcher => (
                        t!("w6-app-quick-switcher"),
                        self.dialogs.view().map(Message::Dialogs),
                    ),
                    // Built above: the three dialogs are their own modals.
                    Overlay::CreateRoom
                    | Overlay::StartDm
                    | Overlay::ExploreRooms
                    | Overlay::RoomPreview
                    | Overlay::ShareRoom
                    | Overlay::Rageshake
                    | Overlay::Devtools
                    | Overlay::Feedback
                    | Overlay::SignOut
                    | Overlay::InviteUnknown => (String::new(), iced::widget::Space::new().into()),
                    Overlay::MessageDialog => (
                        self.message_dialogs.title(),
                        self.message_dialogs.view().map(Message::MessageDialogs),
                    ),
                    Overlay::Extras => (
                        self.extras.overlay_title(),
                        self.extras.overlay_view().map(Message::Extras),
                    ),
                    // Full-window, drawn by its own arm above: it is never framed here.
                    Overlay::Lightbox => (String::new(), iced::widget::Space::new().into()),
                    Overlay::Video => (String::new(), iced::widget::Space::new().into()),
                    Overlay::RoomSettings => {
                        let is_space = self.room_settings.is_space();
                        let title = self
                            .room_settings
                            .room()
                            .map(|room| {
                                // The name of an unknown room is its ID: no space title then.
                                let name = self.room_name(room);
                                let known = name != room.as_str();
                                screens::room_settings::title(&name, is_space && known)
                            })
                            .unwrap_or_default();
                        (title, self.room_settings.view(&self.extensions, &ctx))
                    }
                };
                let mut dialog = Dialog::new(title, body).close_button(true);
                match overlay {
                    Overlay::RoomSettings | Overlay::UserSettings | Overlay::Extras => {
                        let size = settings_dialog_size(self.window_size);
                        dialog = dialog.width(size.width).body_height(size.height);
                    }
                    _ => {}
                }
                modal::modal(base, dialog, Some(Message::CloseOverlay))
            }
        }
    }

    /// The right pane: the open thread in place of the right panel while a thread is open.
    fn right_side(&self) -> Element<'_, Message> {
        if self.thread.key().is_some() {
            self.thread_view()
        } else {
            self.right_panel.view().map(Message::RightPanel)
        }
    }

    /// The open thread, with the composer of its replies. Empty while no thread is open.
    fn thread_view(&self) -> Element<'_, Message> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let composer = self
            .thread_composer
            .view(&self.extensions, &ctx)
            .map(thread_composer_message);
        self.thread.view(&self.extensions, &ctx, composer)
    }

    /// Renders the current screen.
    pub fn view(&self) -> Element<'_, Message> {
        match self.screen {
            Screen::ServerInfo => self.server_info.view().map(Message::ServerInfo),
            Screen::Auth => self.auth.view().map(Message::Auth),
            Screen::Shell => self.shell_view(),
            Screen::RoomList => self.room_list.view(
                &self.extensions,
                &ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                },
                self.room_list_title(),
            ),
            Screen::Room => {
                let ctx = ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                };
                self.room.view(
                    &self.extensions,
                    &ctx,
                    self.composer.view(&self.extensions, &ctx),
                )
            }
            Screen::Composer => self.composer.view(
                &self.extensions,
                &ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                },
            ),
            Screen::Verification => self.verification.view().map(Message::Verification),
            Screen::RightPanel => self.right_panel.view().map(Message::RightPanel),
            Screen::Thread => self.thread_view(),
            Screen::Spaces => self.spaces.view().map(Message::Spaces),
            Screen::Dialogs => self.dialogs.view().map(Message::Dialogs),
            Screen::RoomSettings => {
                let ctx = ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                };
                self.room_settings.view(&self.extensions, &ctx)
            }
            Screen::UserSettings => {
                let ctx = ExtCtx {
                    extras: &self.extras,
                    call: &self.call,
                };
                self.user_settings.view(&self.extensions, &ctx)
            }
            Screen::Notifications => self.notifications.view().map(Message::Notifications),
            Screen::Search => self.search.view().map(Message::Search),
            Screen::Misc => self.misc.view().map(Message::Misc),
            Screen::Call => self.call.view().map(Message::Call),
            Screen::Extras => self.extras.view().map(Message::Extras),
        }
    }

    /// Host events and window events, then core events and core shutdown when there is a core.
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run_with(HostSource(self.host_events.clone()), host_sub),
            window::events().map(|(id, event)| Message::WindowEvent(id, event)),
        ];
        subs.push(theme::system_theme_changes().map(Message::SystemTheme));
        subs.push(iced::event::listen_with(quit_shortcut));
        let Some(core) = &self.core else {
            return Subscription::batch(subs);
        };
        let source = CoreSource(core.clone(), self.early_events.clone());
        subs.push(Subscription::run_with(source.clone(), core_events_sub));
        subs.push(Subscription::run_with(source, core_stopped_sub));
        subs.push(Subscription::run_with(
            RoomListSource(core.clone()),
            room_list_sub,
        ));
        if self.screen == Screen::Shell {
            subs.push(self.shell.subscription().map(Message::Shell));
            subs.push(self.room_list.subscription().map(Message::RoomList));
            subs.push(self.room.subscription().map(Message::Room));
            subs.push(self.thread.subscription().map(Message::Thread));
            subs.push(self.composer.subscription().map(Message::Composer));
            // The GIF picker is a popover of the composer, not an overlay: its frame clock runs
            // whatever the overlay.
            subs.push(self.extras.subscription().map(Message::Extras));
            // The global shortcuts stop while an overlay or the help dialog owns the keys.
            if self.overlay.is_none() && !self.message_dialogs.help_is_open() {
                subs.push(iced::event::listen_with(global_shortcut));
            }
            subs.push(iced::event::listen_with(user_activity));
            subs.push(iced::time::every(PRESENCE_TICK).map(|_| Message::PresenceTick));
            // The position beacons run only while the user shares a live location.
            if self.live_shares.is_active() {
                subs.push(
                    iced::time::every(screens::room::live_share::BEACON_INTERVAL)
                        .map(|_| Message::BeaconTick),
                );
            }
            if self.update.is_some() {
                subs.push(iced::time::every(UPDATE_INTERVAL).map(|_| Message::UpdateTick));
            }
            // The bar and the playing tile move only while a recording or a playback runs.
            if self.recording.is_some() || self.playback.is_some() {
                subs.push(iced::time::every(VOICE_TICK).map(|_| Message::AudioTick));
            }
            // The quick switcher and the developer tools take Escape from their own subscriptions:
            // while they are open, the press must not reach the app too, or it would also close
            // the dialog after the screen went back.
            if !matches!(
                self.overlay,
                Some(Overlay::QuickSwitcher | Overlay::Devtools)
            ) {
                subs.push(iced::event::listen_with(escape_shortcut));
            }
            if self.overlay == Some(Overlay::Devtools) {
                subs.push(
                    self.dialogs
                        .devtools
                        .subscription()
                        .map(|m| Message::Dialogs(screens::dialogs::Message::Devtools(m))),
                );
            }
            if self.message_dialogs.help_is_open() {
                subs.push(iced::event::listen_with(help_shortcut));
            }
            if self.overlay == Some(Overlay::Lightbox) {
                subs.push(iced::event::listen_with(lightbox::key_shortcut).map(Message::Lightbox));
                // The frames drive an animation only while it moves: a still picture is drawn once.
                if self.lightbox.as_ref().is_some_and(Lightbox::is_animated) {
                    subs.push(
                        window::frames().map(|now| Message::Lightbox(lightbox::Message::Tick(now))),
                    );
                }
            }
            // The video ticks while it plays, and for a moment after it is ready or sought.
            if self.overlay == Some(Overlay::Video)
                && self.video.as_ref().is_some_and(VideoView::needs_tick)
            {
                subs.push(iced::time::every(VIDEO_TICK).map(|_| Message::VideoTick));
            }
            subs.push(
                self.dialogs
                    .quick_switcher
                    .subscription()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::QuickSwitcher(m))),
            );
            subs.push(
                self.dialogs
                    .create_room
                    .subscription()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::CreateRoom(m))),
            );
            subs.push(
                self.dialogs
                    .start_dm
                    .subscription()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::StartDm(m))),
            );
            subs.push(
                self.dialogs
                    .explore_rooms
                    .subscription()
                    .map(|m| Message::Dialogs(screens::dialogs::Message::ExploreRooms(m))),
            );
            if let Some(room) = self.room.timeline_room() {
                let source = TimelineSource {
                    core: core.clone(),
                    room: room.clone(),
                };
                subs.push(Subscription::run_with(source.clone(), timeline_sub));
                subs.push(Subscription::run_with(MembersSource(source), members_sub));
            }
            subs.push(Subscription::run_with(
                SpacesSource(core.clone()),
                spaces_sub,
            ));
            if let Some((space, generation)) = self.spaces.explored_key() {
                let source = SpaceChildrenSource {
                    core: core.clone(),
                    space: space.clone(),
                    generation,
                };
                subs.push(Subscription::run_with(source, space_children_sub));
            }
            if let Some((room, root)) = self.thread.key() {
                let source = ThreadSource {
                    core: core.clone(),
                    room: room.clone(),
                    root: root.clone(),
                };
                subs.push(Subscription::run_with(source, thread_sub));
                subs.push(
                    self.thread_composer
                        .subscription()
                        .map(Message::ThreadComposer),
                );
            }
        }
        Subscription::batch(subs)
    }

    /// The window title.
    pub fn title(&self) -> String {
        brand::APP_NAME.to_owned()
    }
}

/// The host event receiver as the input of the host subscription. Its identity is a constant.
#[derive(Clone)]
struct HostSource(HostEvents);

impl Hash for HostSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-host".hash(state);
    }
}

/// Builder for the host subscription (`run_with` needs a fn taking the data). Takes the receiver
/// once; a stream built later, or with no receiver, ends at once.
fn host_sub(source: &HostSource) -> impl Stream<Item = Message> + use<> {
    let taken = source
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    stream::unfold(taken, |events| async move {
        let mut events = events?;
        let event = events.recv().await?;
        Some((Message::Host(event), Some(events)))
    })
}

/// A Matrix link the app understands. An alias is resolved through a room preview first.
#[derive(Debug, Clone, PartialEq, Eq)]
enum DeepLink {
    /// A room ID, `!id:server`. An event in the link is dropped: the room opens, not the event.
    Room(String),
    /// A room alias, `#alias:server`, with the servers of the link (`via`).
    Alias(String, Vec<String>),
    /// A user ID, `@user:server`.
    User(String),
}

/// Parses a `https://matrix.to/#/…` permalink or a `matrix:` URI (MSC2312, where the sigil is
/// left out: `matrix:roomid/abc:server`). The `via=` servers of the query string are kept for an
/// alias; a room ID takes none, and event IDs are ignored. `None` for anything else.
fn parse_deep_link(link: &str) -> Option<DeepLink> {
    let link = link.trim();
    let via = query_via(link);
    if let Some(rest) = link.strip_prefix("https://matrix.to/#/") {
        let target = percent_decode(rest.split(['?', '/']).next()?)?;
        return classify_id(&target, via);
    }
    let rest = link.strip_prefix("matrix:")?;
    let mut parts = rest.split(['?', '/']);
    let sigil = match parts.next()? {
        "roomid" => '!',
        "r" => '#',
        "u" => '@',
        _ => return None,
    };
    let id = percent_decode(parts.next()?)?;
    if id.starts_with(['!', '#', '@']) {
        return None;
    }
    classify_id(&format!("{sigil}{id}"), via)
}

/// The servers named by the `via=` parameters of the query string of `link`, decoded and in
/// order. A bad or empty value is dropped.
fn query_via(link: &str) -> Vec<String> {
    let Some((_, query)) = link.split_once('?') else {
        return Vec::new();
    };
    query
        .split('&')
        .filter_map(|pair| pair.strip_prefix("via="))
        .filter_map(percent_decode)
        .filter(|server| !server.is_empty())
        .collect()
}

/// The kind of a Matrix identifier, from its sigil. Needs a local part and a server name.
fn classify_id(id: &str, via: Vec<String>) -> Option<DeepLink> {
    let mut chars = id.chars();
    let sigil = chars.next()?;
    let (local, server) = chars.as_str().split_once(':')?;
    if local.is_empty() || server.is_empty() || id.chars().any(char::is_whitespace) {
        return None;
    }
    match sigil {
        '!' => Some(DeepLink::Room(id.to_owned())),
        '#' => Some(DeepLink::Alias(id.to_owned(), via)),
        '@' => Some(DeepLink::User(id.to_owned())),
        _ => None,
    }
}

/// Decodes the `%XX` escapes of a link part (matrix.to encodes `!` and `:`). `None` for a bad
/// escape or for bytes that are not UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The unread count of the joined rooms (saturated at `u32::MAX`), and whether one of them has
/// a highlight.
fn unread_state(rooms: &[RoomSummary]) -> (u32, bool) {
    let mut count: u64 = 0;
    let mut highlight = false;
    for room in rooms
        .iter()
        .filter(|room| room.membership == Membership::Joined)
    {
        count = count.saturating_add(room.unread_count);
        highlight |= room.highlight_count > 0;
    }
    (u32::try_from(count).unwrap_or(u32::MAX), highlight)
}

/// Reads dropped files on the blocking pool; they come back as [`Message::FilesRead`] and go to
/// the composer as attachments. A file that cannot be read, or is above the attachment limit
/// (checked from its metadata, so it is never read whole), is named in a toast instead.
fn read_files(paths: Vec<PathBuf>) -> Task<Message> {
    let job = tokio::task::spawn_blocking(move || {
        let mut read = Vec::new();
        let mut failed = Vec::new();
        for path in paths {
            let name = file_label(&path);
            let too_big = std::fs::metadata(&path)
                .map(|meta| meta.len() > MAX_ATTACHMENT_BYTES as u64)
                .unwrap_or(false);
            match (too_big, std::fs::read(&path)) {
                (false, Ok(bytes)) => read.push(Attachment::new(name, mime_for(&path), bytes)),
                _ => failed.push(name),
            }
        }
        (read, failed)
    });
    Task::perform(
        async move { job.await.unwrap_or_default() },
        |(read, failed)| Message::FilesRead(read, failed),
    )
}

/// The answer of a listing job on the blocking pool. A job that panicked or was cancelled counts
/// as a failed listing.
fn media_list(job: Result<MediaList, tokio::task::JoinError>) -> MediaList {
    job.unwrap_or_else(|err| MediaList::Failed(err.to_string()))
}

/// Reads the first picked file as a theme on the blocking pool, and gives its text to the Themes
/// mod. The text is not read above the theme size limit. Nothing comes back when nothing was
/// picked.
fn read_theme_file(paths: Vec<PathBuf>) -> Task<Message> {
    let Some(path) = paths.into_iter().next() else {
        return Task::none();
    };
    let job = tokio::task::spawn_blocking(move || {
        let too_big = std::fs::metadata(&path)
            .map(|meta| meta.len() > THEME_MAX_BYTES as u64)
            .unwrap_or(true);
        if too_big {
            return None;
        }
        std::fs::read_to_string(&path).ok()
    });
    Task::perform(async move { job.await.ok().flatten() }, |text| {
        Message::Extras(screens::extras::Message::Themes(
            screens::extras::themes::Message::File(text.map(ThemeText)),
        ))
    })
}

/// Prepares the first picked image on the blocking pool: its palette theme and its background
/// (see `theme::custom::image`). The Themes mod is told first that the preparing starts
/// (`ImageStarted`), or that the dialog returned nothing (`ImageCancelled`). The result comes back
/// as the Themes message `ImagePrepared`. A failed job is a read failure.
fn prepare_theme_image(paths: Vec<PathBuf>, blurred: bool) -> Task<Message> {
    tracing::info!(count = paths.len(), "theme image: dialog returned");
    let Some(path) = paths.into_iter().next() else {
        return Task::done(Message::Extras(screens::extras::Message::Themes(
            screens::extras::themes::Message::ImageCancelled,
        )));
    };
    Task::done(Message::Extras(screens::extras::Message::Themes(
        screens::extras::themes::Message::ImageStarted,
    )))
    .then(move |_| {
        let path = path.clone();
        tracing::info!("theme image: preparing started");
        let job = tokio::task::spawn_blocking(move || {
            crate::theme::custom::image::prepare_file(&path, blurred)
        });
        Task::perform(
            async move {
                let result = match job.await {
                    Ok(result) => result,
                    Err(err) => {
                        tracing::warn!(%err, "theme image: preparing job did not finish");
                        Err(crate::theme::custom::image::PrepareError::Read)
                    }
                };
                match &result {
                    Ok(_) => tracing::info!("theme image: prepared"),
                    Err(err) => tracing::warn!(%err, "theme image: not prepared"),
                }
                result
            },
            |result| {
                Message::Extras(screens::extras::Message::Themes(
                    screens::extras::themes::Message::ImagePrepared(result),
                ))
            },
        )
    })
}

/// Reads the first picked file as a picture on the blocking pool; `done` wraps the result as the
/// MIME type and bytes, or `None` when the file is not an image, is above the attachment limit or
/// cannot be read. Nothing comes back when nothing was picked.
fn read_picture(
    paths: Vec<PathBuf>,
    done: impl FnOnce(Option<(String, Vec<u8>)>) -> Message + Send + 'static,
) -> Task<Message> {
    let Some(path) = paths.into_iter().next() else {
        return Task::none();
    };
    let mime = mime_for(&path);
    if !mime.starts_with("image/") {
        return Task::done(done(None));
    }
    let job = tokio::task::spawn_blocking(move || {
        let too_big = std::fs::metadata(&path)
            .map(|meta| meta.len() > MAX_ATTACHMENT_BYTES as u64)
            .unwrap_or(true);
        if too_big {
            return None;
        }
        std::fs::read(&path).ok()
    });
    Task::perform(async move { job.await.ok().flatten() }, move |bytes| {
        done(bytes.map(|bytes| (mime.to_owned(), bytes)))
    })
}

/// The MIME type of a file from its extension; `application/octet-stream` when unknown.
fn mime_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Encodes a clipboard image as PNG bytes. `None` when the pixels do not match the size.
fn encode_png(image: ClipboardImage) -> Option<Vec<u8>> {
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.rgba)?;
    let mut png = Cursor::new(Vec::new());
    buffer.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// The core handle, and the receiver subscribed at startup, as subscription inputs. Their
/// identity is a constant: one core per app.
#[derive(Clone)]
struct CoreSource(CoreHandle, EarlyEvents);

impl Hash for CoreSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-core".hash(state);
    }
}

/// The core handle as the input of the room list subscription. Its identity is a constant.
#[derive(Clone)]
struct RoomListSource(CoreHandle);

impl Hash for RoomListSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-room-list".hash(state);
    }
}

/// Builder for the room list subscription (`run_with` needs a fn taking the data).
fn room_list_sub(source: &RoomListSource) -> impl Stream<Item = Message> + use<> {
    source
        .0
        .subscribe_list::<RoomSummary>(ListKey::RoomList)
        .map(Message::RoomListDiff)
}

/// The core handle as the input of the space list subscription. Its identity is a constant.
#[derive(Clone)]
struct SpacesSource(CoreHandle);

impl Hash for SpacesSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-spaces".hash(state);
    }
}

/// Builder for the space list subscription (`run_with` needs a fn taking the data).
fn spaces_sub(source: &SpacesSource) -> impl Stream<Item = Message> + use<> {
    source
        .0
        .subscribe_list::<SpaceSummary>(ListKey::Spaces)
        .map(Message::SpacesDiff)
}

/// The core handle and the explored space as the input of the hierarchy subscription. Its
/// identity is the space and the generation of its hierarchy: exploring another space switches
/// the stream, and a refresh of the hierarchy restarts it.
#[derive(Clone)]
struct SpaceChildrenSource {
    core: CoreHandle,
    space: RoomId,
    generation: u64,
}

impl Hash for SpaceChildrenSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-space-children".hash(state);
        self.space.hash(state);
        self.generation.hash(state);
    }
}

/// Builder for the hierarchy subscription (`run_with` needs a fn taking the data).
fn space_children_sub(source: &SpaceChildrenSource) -> impl Stream<Item = Message> + use<> {
    let space = source.space.clone();
    source
        .core
        .subscribe_list::<SpaceChild>(ListKey::SpaceChildren(space.clone()))
        .map(move |diff| Message::SpaceChildrenDiff(space.clone(), diff))
}

/// The core handle and the open room as the input of the timeline subscription. Its identity
/// is the room: switching rooms switches the stream.
#[derive(Clone)]
struct TimelineSource {
    core: CoreHandle,
    room: RoomId,
}

impl Hash for TimelineSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-timeline".hash(state);
        self.room.hash(state);
    }
}

/// Builder for the timeline subscription (`run_with` needs a fn taking the data).
fn timeline_sub(source: &TimelineSource) -> impl Stream<Item = Message> + use<> {
    let room = source.room.clone();
    source
        .core
        .subscribe_list::<TimelineItem>(ListKey::Timeline(source.room.clone()))
        .map(move |diff| Message::TimelineDiff(room.clone(), diff))
}

/// The core handle and the open room as the input of the member list subscription (the people
/// list and the composer's autocomplete). Its identity is the room.
#[derive(Clone)]
struct MembersSource(TimelineSource);

impl Hash for MembersSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-members".hash(state);
        self.0.room.hash(state);
    }
}

/// Builder for the member list subscription (`run_with` needs a fn taking the data).
fn members_sub(source: &MembersSource) -> impl Stream<Item = Message> + use<> {
    let room = source.0.room.clone();
    source
        .0
        .core
        .subscribe_list::<Member>(ListKey::Members(room.clone()))
        .map(move |diff| Message::MembersDiff(room.clone(), diff))
}

/// The core handle and the open thread as the input of the thread subscription. Its identity is
/// the room and the root: opening another thread switches the stream.
#[derive(Clone)]
struct ThreadSource {
    core: CoreHandle,
    room: RoomId,
    root: EventId,
}

impl Hash for ThreadSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "lattice-thread".hash(state);
        self.room.hash(state);
        self.root.hash(state);
    }
}

/// Builder for the thread subscription (`run_with` needs a fn taking the data).
fn thread_sub(source: &ThreadSource) -> impl Stream<Item = Message> + use<> {
    let room = source.room.clone();
    let root = source.root.clone();
    source
        .core
        .subscribe_list::<TimelineItem>(ListKey::Thread {
            room: source.room.clone(),
            root: source.root.clone(),
        })
        .map(move |diff| Message::ThreadDiff(room.clone(), root.clone(), diff))
}

/// Maps a message of the thread's composer to its own variant, so the app can tell it from the
/// composer of the main timeline.
fn thread_composer_message(message: Message) -> Message {
    match message {
        Message::Composer(message) => Message::ThreadComposer(message),
        other => other,
    }
}

/// The name of a file for the user: its last path component.
fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The global keyboard shortcuts, from the keymap (see `keymap::action_for`). Subscribed only
/// while no overlay and no help dialog is open. The status is only checked for the end-of-timeline
/// key: a focused composer keeps Ctrl+End to move its cursor.
fn global_shortcut(
    event: iced::Event,
    status: iced::event::Status,
    window: iced::window::Id,
) -> Option<Message> {
    unread_shortcut(event.clone(), status, window).or_else(|| keymap_shortcut(event, status))
}

/// The shortcuts of the keymap that act on the app, mapped to the message of their target. The
/// quick switcher is Ctrl+K here, where Element filters the room list with it.
fn keymap_shortcut(event: iced::Event, status: iced::event::Status) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    match keymap::action_for(&key, modifiers)? {
        Action::FilterRooms => Some(Message::OpenQuickSwitcher),
        Action::SearchInRoom => Some(Message::SearchShortcut),
        Action::ToggleRoomSidePanel => {
            Some(Message::Shell(screens::shell::Message::ToggleRightPanel))
        }
        Action::ShowKeyboardSettings => Some(Message::Shell(
            screens::shell::Message::OpenSettingsAt(screens::user_settings::Section::Keyboard),
        )),
        Action::UploadFile => Some(Message::Composer(screens::composer::Message::PickFiles)),
        Action::JumpToLatestMessage if status == iced::event::Status::Ignored => {
            Some(Message::Room(screens::room::Message::JumpToPresent))
        }
        _ => None,
    }
}

/// The user input that counts as activity for the presence: a key press, a mouse button press, a
/// wheel scroll, or the window gaining focus. Mouse moves do not count: each one would rebuild the
/// view. The status is not checked: input a widget captured is still input.
fn user_activity(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { .. })
        | iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_))
        | iced::Event::Mouse(iced::mouse::Event::WheelScrolled { .. })
        | iced::Event::Window(window::Event::Focused) => Some(Message::UserActivity),
        _ => None,
    }
}

/// The quit shortcut: Ctrl+Q (Cmd+Q on macOS) quits on every screen, as in Element. It fires
/// even when a widget captured the key, so it works from the composer.
fn quit_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character(key),
            modifiers,
            ..
        }) if modifiers.command() && !modifiers.shift() && key.eq_ignore_ascii_case("q") => {
            Some(Message::Host(HostEvent::Quit))
        }
        _ => None,
    }
}

/// The unread room shortcut: Alt+Shift+Down opens the next room with unread messages, Alt+Shift+Up
/// the previous one. The open dialog is checked by the app. It fires even when a widget captured
/// the key: the composer has the focus most of the time, and Element's shortcut works from it.
fn unread_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            match keymap::action_for(&key, modifiers)? {
                Action::SelectNextUnreadRoom => Some(Message::UnreadRoom(true)),
                Action::SelectPrevUnreadRoom => Some(Message::UnreadRoom(false)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The Escape key: closes the open dialog, else the search, else the create-space form (see
/// `Message::Escape`). Every press maps to a message; whether a widget captured it travels with it.
fn escape_shortcut(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
            if keymap::action_for(&key, modifiers) == Some(Action::Escape) =>
        {
            Some(Message::Escape {
                captured: status == iced::event::Status::Captured,
            })
        }
        _ => None,
    }
}

/// The keys that scroll the command help dialog (see `screens::message_dialogs::help`). Only
/// subscribed while it is open. The press is taken whatever the widgets did with it: the list
/// must scroll while the composer keeps the focus.
fn help_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(key),
            modifiers,
            ..
        }) if modifiers.is_empty() => {
            screens::message_dialogs::help::scroll_for(key).map(Message::HelpScroll)
        }
        _ => None,
    }
}

/// Builder for the event subscription (`run_with` needs a fn taking the data).
fn core_events_sub(source: &CoreSource) -> impl Stream<Item = Message> + use<> {
    core_events(source.0.clone(), source.1.clone())
}

/// Builder for the stop subscription (`run_with` needs a fn taking the data).
fn core_stopped_sub(source: &CoreSource) -> impl Stream<Item = Message> + use<> {
    core_stopped(source.0.clone())
}

/// Core events as messages. Starts from the receiver subscribed at startup (see `EarlyEvents`),
/// or subscribes now if it was already taken or its lock is poisoned. Skips lagged events
/// with a warning.
fn core_events(core: CoreHandle, early: EarlyEvents) -> impl Stream<Item = Message> {
    let taken = match early.lock() {
        Ok(mut slot) => slot.take(),
        Err(_) => None,
    };
    let events = taken.unwrap_or_else(|| core.subscribe());
    stream::unfold(events, |mut events| async move {
        loop {
            match events.recv().await {
                Ok(event) => return Some((Message::Core(event), events)),
                Err(RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "core events lagged, some were dropped");
                }
                // Effectively unreachable while a handle exists: the handle owns a
                // broadcast Sender, so the channel never closes. Kept for exhaustiveness.
                Err(RecvError::Closed) => return None,
            }
        }
    })
}

/// Yields one `CoreStopped` once the core has stopped, then ends.
fn core_stopped(core: CoreHandle) -> impl Stream<Item = Message> {
    stream::once(async move {
        core.closed().await;
        Message::CoreStopped
    })
}

/// Runs the app on `core`, with the OS services of `host`, until the window closes. The window
/// does not close by itself on a close request: the app hides it (tray) or quits.
pub fn run(core: CoreHandle, host: Host) -> iced::Result {
    let settings = window_settings(&host.window);
    let host = Mutex::new(Some(host));
    iced::application(
        move || {
            let mut app = App::with_host(Some(core.clone()), take_host(&host));
            // The defaults are applied before the first frame: a dark system starts dark.
            app.apply_theme();
            app
        },
        App::update,
        App::view,
    )
    .window(settings)
    .title(App::title)
    .theme(|_: &App| theme::active_iced_theme())
    .subscription(App::subscription)
    .exit_on_close_request(false)
    .settings(app_settings())
    .run()
}

/// The application settings: the app id is the window class on X11 and the Wayland `app_id`, so
/// the shell can match the window to `<APP_ID>.desktop` (taskbar icon, grouping). The bundled
/// fonts (Inter, Twemoji) are registered and Inter is the default, as in the gallery: without
/// them the text and the emoji fall back to whatever the system has (D23).
fn app_settings() -> iced::Settings {
    iced::Settings {
        id: Some(brand::APP_ID.to_owned()),
        fonts: theme::fonts::bundled(),
        default_font: theme::fonts::SANS,
        ..iced::Settings::default()
    }
}

/// The main window settings from the start-up settings of the host.
fn window_settings(init: &WindowInit) -> window::Settings {
    window::Settings {
        size: Size::new(init.width, init.height),
        maximized: init.maximised,
        visible: !init.start_hidden,
        position: init.position.map_or(window::Position::Default, |(x, y)| {
            window::Position::Specific(Point::new(x, y))
        }),
        ..window::Settings::default()
    }
}

/// Takes the host out of its slot. The boot function runs once; a second call gets the default.
fn take_host(slot: &Mutex<Option<Host>>) -> Host {
    slot.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::host::{PlaybackProgress, RecordingProgress};
    use futures_util::StreamExt;
    use lattice_core::api::crypto::{
        BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
    };
    use lattice_core::api::extras::{
        AutocorrectKind, AutocorrectMatch, AutocorrectSettings, ComposerText, Gif, GifBytes,
        GifImage, GifProvider, ServerUrl, StatusMode, StoredTheme, ThemeText, Username,
    };
    use lattice_core::api::rooms::{Membership, RoomPreviewInfo, RoomsCmd, RoomsEvt, UserHit};
    use lattice_core::api::session::{Account, PresenceState};
    use lattice_core::api::timeline::{LiveLocationError, TimelineCmd, TimelineEvt};
    use lattice_core::api::{
        CryptoCmd, CryptoEvt, DeviceId, EVENT_CAPACITY, Event, EventId, ExtrasCmd, ExtrasEvt,
        FeatureId, RequestId, SessionCmd, SessionEvt, UserId,
    };
    use screens::shell::{Banner, Message as ShellMessage};

    use super::*;

    const WAIT: Duration = Duration::from_secs(1);

    fn crypto(device: DeviceVerification, recovery: RecoveryStatus) -> CryptoStatus {
        CryptoStatus {
            cross_signing: CrossSigningStatus::SetUp,
            device,
            backup: BackupStatus::Enabled,
            recovery,
        }
    }

    /// Feeds a crypto status to the app as the core would.
    fn feed_crypto(app: &mut App, status: CryptoStatus) {
        let _ = app.update(Message::Core(Event::Crypto(CryptoEvt::Status(status))));
    }

    /// The commands the app sent to the core so far.
    fn sent(endpoint: &mut lattice_core::api::CoreEndpoint) -> Vec<Command> {
        std::iter::from_fn(|| endpoint.commands.try_recv().ok()).collect()
    }

    #[test]
    fn an_own_avatar_is_asked_once_and_again_when_it_changes() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::with_host(Some(handle), Host::default());
        let profile = |name: &str| {
            Event::Session(SessionEvt::OwnProfile {
                request: RequestId::next(),
                display_name: Some("Alice".to_owned()),
                avatar: Some(MxcUri::from(format!("mxc://lattice.test/{name}").as_str())),
            })
        };
        let fetches = |endpoint: &mut lattice_core::api::CoreEndpoint| {
            sent(endpoint)
                .iter()
                .filter(|command| matches!(command, Command::Media(MediaCmd::Fetch { .. })))
                .count()
        };

        let _ = app.update(Message::Core(profile("me-1")));
        assert_eq!(fetches(&mut endpoint), 1);
        assert_eq!(
            app.own_avatar.as_ref().map(MxcUri::as_str),
            Some("mxc://lattice.test/me-1")
        );

        let _ = app.update(Message::Core(profile("me-1")));
        assert_eq!(fetches(&mut endpoint), 0);

        let _ = app.update(Message::Core(profile("me-2")));
        assert_eq!(fetches(&mut endpoint), 1);
    }

    /// A GIF of Giphy with the ID `id`, as a search gives it.
    fn gif_of(id: &str) -> Gif {
        let image = |name: &str| GifImage {
            url: format!("https://media.giphy.com/{id}/{name}.gif"),
            width: 200,
            height: 100,
            mime: "image/gif".to_owned(),
        };
        Gif {
            provider: GifProvider::Giphy,
            id: id.to_owned(),
            title: String::new(),
            preview: image("preview"),
            full: image("full"),
        }
    }

    /// The app in the shell, in `room` open in the timeline, with the GIF picker on, a favourite
    /// GIF, and the picker opened for the room's composer, or for `thread` in it.
    fn app_with_gif_picker(
        room: &str,
        thread: Option<EventId>,
    ) -> (App, lattice_core::api::CoreEndpoint) {
        let (handle, endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.room.open(room_summary(room, Membership::Joined));
        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::GifSettings {
            request: None,
            provider: GifProvider::Giphy,
            has_key: vec![GifProvider::Giphy],
            favourites: vec![gif_of("a")],
        })));
        let _ = app.update(Message::Extras(screens::extras::Message::OpenGifPicker(
            RoomId::from(room),
            thread,
        )));
        (app, endpoint)
    }

    /// Picks the first favourite of the open picker, and returns the request of its download.
    fn pick_first_gif(app: &mut App, endpoint: &mut lattice_core::api::CoreEndpoint) -> RequestId {
        let _ = sent(endpoint);
        let _ = app.update(Message::Extras(screens::extras::Message::PickGif(0)));
        sent(endpoint)
            .into_iter()
            .find_map(|command| match command {
                Command::Extras(ExtrasCmd::DownloadGif { request, .. }) => Some(request),
                _ => None,
            })
            .expect("the picked GIF is downloaded")
    }

    /// The core's answer to a download: the bytes of the GIF.
    fn gif_file(request: RequestId) -> Message {
        Message::Core(Event::Extras(ExtrasEvt::GifFile {
            request,
            name: "a.gif".to_owned(),
            mime: "image/gif".to_owned(),
            bytes: GifBytes(Arc::new(vec![1, 2, 3])),
        }))
    }

    /// Whether the commands send the file `a.gif` of `bytes` as an attachment.
    fn sends_gif(commands: &[Command]) -> bool {
        commands.iter().any(|command| {
            matches!(
                command,
                Command::Timeline(TimelineCmd::SendAttachment { name, mime, bytes, .. })
                    if name == "a.gif" && mime == "image/gif" && bytes == &[1, 2, 3]
            )
        })
    }

    #[test]
    fn downloaded_gif_is_attached_to_the_composer_and_sent_on_send() {
        let (mut app, mut endpoint) = app_with_gif_picker("!design:lattice.test", None);
        let download = pick_first_gif(&mut app, &mut endpoint);
        assert!(
            app.extras.gif_picker_open(),
            "the picker waits for the file"
        );

        let _ = app.update(gif_file(download));
        assert!(
            !app.extras.gif_picker_open(),
            "the picker closes once the GIF is attached"
        );
        assert!(
            !sends_gif(&sent(&mut endpoint)),
            "nothing is sent before Send"
        );

        let _ = app.update(Message::Composer(screens::composer::Message::Send));
        assert!(
            sends_gif(&sent(&mut endpoint)),
            "the GIF is sent as an attachment"
        );
    }

    #[test]
    fn gif_answer_for_a_thread_is_not_attached() {
        let thread = EventId::from("$root:lattice.test");
        let (mut app, mut endpoint) = app_with_gif_picker("!design:lattice.test", Some(thread));
        let download = pick_first_gif(&mut app, &mut endpoint);

        let _ = app.update(gif_file(download));
        let _ = app.update(Message::Composer(screens::composer::Message::Send));
        assert!(!sends_gif(&sent(&mut endpoint)));
    }

    #[test]
    fn gif_answer_after_the_picker_closed_is_not_attached() {
        let (mut app, mut endpoint) = app_with_gif_picker("!design:lattice.test", None);
        let download = pick_first_gif(&mut app, &mut endpoint);
        let _ = app.update(Message::Extras(screens::extras::Message::CloseGifPicker));

        let _ = app.update(gif_file(download));
        let _ = app.update(Message::Composer(screens::composer::Message::Send));
        assert!(!sends_gif(&sent(&mut endpoint)));
    }

    #[test]
    fn switching_rooms_closes_the_gif_picker() {
        let (mut app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![
            room_summary("!design:lattice.test", Membership::Joined),
            room_summary("!other:lattice.test", Membership::Joined),
        ]));
        assert!(app.extras.gif_picker_open());

        let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
            RoomId::from("!other:lattice.test"),
        )));
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!other:lattice.test")
        );
        assert!(
            !app.extras.gif_picker_open(),
            "the picker of the room left behind is closed"
        );
        assert!(!app.extras.wants_frames());
    }

    #[test]
    fn the_gif_picker_opens_as_a_popover_without_an_overlay() {
        let (app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
        assert_eq!(app.overlay, None);
        assert!(
            app.extras
                .gif_picker_open_for(&RoomId::from("!design:lattice.test"), None)
        );
    }

    #[test]
    fn escape_closes_the_gif_picker() {
        let (mut app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
        let _ = app.update(Message::Escape { captured: false });
        assert!(!app.extras.gif_picker_open());
    }

    #[test]
    fn the_gif_picker_closes_on_its_own_close_message() {
        let (mut app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
        let _ = app.update(Message::Extras(screens::extras::Message::CloseGifPicker));
        assert!(!app.extras.gif_picker_open());
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn gif_answer_for_another_room_is_not_attached() {
        let (mut app, mut endpoint) = app_with_gif_picker("!design:lattice.test", None);
        let download = pick_first_gif(&mut app, &mut endpoint);
        app.room
            .open(room_summary("!other:lattice.test", Membership::Joined));
        // An update moves the composer to the room now open.
        let _ = app.update(Message::Composer(screens::composer::Message::Send));
        let _ = sent(&mut endpoint);

        let _ = app.update(gif_file(download));
        let _ = app.update(Message::Composer(screens::composer::Message::Send));
        assert!(!sends_gif(&sent(&mut endpoint)));
    }

    #[test]
    fn slash_avatar_unreadable_shows_toast_and_sends_nothing() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let room = RoomId::from("!room:lattice.test");
        let toasts = app.next_toast_id;
        let _ = app.update(Message::SlashAvatarRead(room, None));

        assert_eq!(app.next_toast_id, toasts + 1, "the failure is reported");
        let commands = sent(&mut endpoint);
        assert!(
            !commands
                .iter()
                .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::SetRoomAvatar { .. }))),
            "{commands:?}"
        );
    }

    #[test]
    fn show_help_with_overlay_open_shows_toast() {
        let (handle, _endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.overlay = Some(Overlay::UserSettings);
        let toasts = app.next_toast_id;
        app.show_help();

        assert_eq!(
            app.overlay,
            Some(Overlay::UserSettings),
            "the open overlay stays"
        );
        assert!(!app.message_dialogs.is_open());
        assert_eq!(app.next_toast_id, toasts + 1, "the refusal is said");
    }

    #[test]
    fn devtools_command_opens_dialog() {
        let (handle, _endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let room = RoomId::from("!design:lattice.test");

        let _ = app.composer_intent(screens::composer::Intent::ShowDevtools(room));

        assert_eq!(app.overlay, Some(Overlay::Devtools));
        assert!(app.dialogs.devtools.is_open());
    }

    #[test]
    fn devtools_close_clears_overlay() {
        let (handle, _endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let room = RoomId::from("!design:lattice.test");

        let _ = app.composer_intent(screens::composer::Intent::ShowDevtools(room.clone()));
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.devtools.is_open());

        // The dialog's own close button ends it with an outcome: the overlay is cleared too.
        let _ = app.composer_intent(screens::composer::Intent::ShowDevtools(room));
        let _ = app.finish_dialog(Finished::Devtools(DevtoolsOutcome::Closed));
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn devtools_escape_goes_back_not_closed() {
        let (handle, _endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let room = RoomId::from("!design:lattice.test");
        let back = || {
            Message::Dialogs(screens::dialogs::Message::Devtools(
                screens::dialogs::devtools::Message::Back,
            ))
        };

        let _ = app.composer_intent(screens::composer::Intent::ShowDevtools(room));
        let _ = app.update(Message::Dialogs(screens::dialogs::Message::Devtools(
            screens::dialogs::devtools::Message::ExploreRoomState,
        )));

        // The first Escape leaves the room state for the home screen: the dialog stays open.
        let _ = app.update(back());
        assert_eq!(app.overlay, Some(Overlay::Devtools));
        assert!(app.dialogs.devtools.is_open());

        // On the home screen, Escape closes the dialog.
        let _ = app.update(back());
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.devtools.is_open());
    }

    /// An app with the message subscriptions on, and no dialog open.
    fn app_with_subscriptions() -> App {
        let (handle, _endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::MessageSubscriptions],
        }));
        let _ = app.extras.take_intents();
        app
    }

    /// An app with the Autocorrect feature on and its settings read, and the core's endpoint.
    fn app_with_autocorrect() -> (App, lattice_core::api::CoreEndpoint) {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::Autocorrect],
        }));
        let _ = app.flush();
        let request = sent(&mut endpoint)
            .into_iter()
            .find_map(|command| match command {
                Command::Extras(ExtrasCmd::GetAutocorrectSettings { request }) => Some(request),
                _ => None,
            })
            .expect("the settings are read when the feature turns on");
        app.extras
            .on_event(&Event::Extras(ExtrasEvt::AutocorrectSettings {
                request,
                settings: AutocorrectSettings {
                    server_url: ServerUrl("http://127.0.0.1:8091".to_owned()),
                    language: "auto".to_owned(),
                    username: Username(String::new()),
                    native_spellcheck_off: false,
                    has_api_key: false,
                    ignored: Vec::new(),
                    disabled_rules: Vec::new(),
                },
            }));
        (app, endpoint)
    }

    /// Replaces the room composer's text, as an edit does.
    fn type_into_room(app: &mut App, text: &str) {
        app.composer.enable_for_test();
        let _ = app.update(Message::Composer(
            screens::composer::Message::ReplaceRange {
                range: 0..0,
                with: ComposerText(text.to_owned()),
            },
        ));
    }

    /// The pause of the room composer's check ran out: the first pause since the settings were
    /// read has generation 1.
    fn pause_ran_out(app: &mut App) {
        let _ = app.update(Message::Extras(screens::extras::Message::Autocorrect(
            screens::extras::autocorrect::Message::Due {
                slot: ComposerSlot::Room,
                generation: 1,
            },
        )));
    }

    /// The checks sent to the core, with the text each one checks.
    fn checks_sent(endpoint: &mut lattice_core::api::CoreEndpoint) -> Vec<(RequestId, String)> {
        sent(endpoint)
            .into_iter()
            .filter_map(|command| match command {
                Command::Extras(ExtrasCmd::CheckText { request, text }) => Some((request, text.0)),
                _ => None,
            })
            .collect()
    }

    /// An app whose room composer holds `hello world`, checked, with one spelling match painted
    /// on it.
    fn app_with_a_match() -> (App, lattice_core::api::CoreEndpoint) {
        let (mut app, mut endpoint) = app_with_autocorrect();
        type_into_room(&mut app, "hello world");
        pause_ran_out(&mut app);
        let (request, _) = checks_sent(&mut endpoint)
            .into_iter()
            .next()
            .expect("the pause sends the check");
        app.extras
            .on_event(&Event::Extras(ExtrasEvt::AutocorrectMatches {
                request,
                matches: vec![AutocorrectMatch {
                    start: 0,
                    end: 5,
                    kind: AutocorrectKind::Spelling,
                    rule: "MORFOLOGIK_RULE_EN_US".to_owned(),
                    message: "Possible spelling mistake".to_owned(),
                    replacements: vec!["hello".to_owned()],
                }],
            }));
        let _ = app.flush();
        (app, endpoint)
    }

    #[test]
    fn a_typed_text_is_checked_once_its_pause_runs() {
        let (mut app, mut endpoint) = app_with_autocorrect();
        type_into_room(&mut app, "hello world");
        assert!(
            checks_sent(&mut endpoint).is_empty(),
            "the pause is running"
        );
        pause_ran_out(&mut app);
        let checks = checks_sent(&mut endpoint);
        assert_eq!(checks.len(), 1, "{checks:?}");
        assert_eq!(checks[0].1, "hello world");
    }

    #[test]
    fn the_matches_are_painted_on_the_composer_that_was_checked() {
        let (app, _endpoint) = app_with_a_match();
        assert_eq!(
            app.composer
                .decorations(screens::extras::autocorrect::SOURCE)
                .len(),
            1
        );
        assert!(
            app.thread_composer
                .decorations(screens::extras::autocorrect::SOURCE)
                .is_empty()
        );
    }

    #[test]
    fn a_click_on_a_match_opens_its_popover_on_that_composer() {
        let (mut app, _endpoint) = app_with_a_match();
        app.decoration_clicked(
            ComposerSlot::Room,
            screens::extras::autocorrect::SOURCE,
            0,
            Rectangle {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
        );
        assert!(app.composer.external_popover_open());
        assert!(!app.thread_composer.external_popover_open());
    }

    #[test]
    fn an_external_message_of_the_composer_reaches_the_mod() {
        let (mut app, mut endpoint) = app_with_autocorrect();
        type_into_room(&mut app, "hello world");
        assert!(
            checks_sent(&mut endpoint).is_empty(),
            "the pause is running"
        );
        let _ = app.composer_intent(screens::composer::Intent::External(
            screens::extras::Message::Autocorrect(screens::extras::autocorrect::Message::Due {
                slot: ComposerSlot::Room,
                generation: 1,
            }),
        ));
        let _ = app.flush();
        assert_eq!(checks_sent(&mut endpoint).len(), 1);
    }

    #[test]
    fn with_the_feature_off_nothing_is_sent_to_the_autocorrect_core() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        type_into_room(&mut app, "hello world");
        let _ = app.flush();
        let commands = sent(&mut endpoint);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                Command::Extras(
                    ExtrasCmd::CheckText { .. } | ExtrasCmd::SetAutocorrectSettings { .. }
                )
            )),
            "{commands:?}"
        );
    }

    #[test]
    fn plus_n_opens_the_user_settings_with_no_dialog_open() {
        let mut app = app_with_subscriptions();
        let _ = app.update(Message::Extras(
            screens::extras::Message::OpenSubscriptionSettings,
        ));
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
        assert!(app.user_settings.is_open());
    }

    #[test]
    fn plus_n_closes_the_extras_dialog_then_opens_the_user_settings() {
        let mut app = app_with_subscriptions();
        app.overlay = Some(Overlay::Extras);
        let _ = app.update(Message::Extras(
            screens::extras::Message::OpenSubscriptionSettings,
        ));
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
        assert!(app.user_settings.is_open());
    }

    #[test]
    fn plus_n_with_another_dialog_open_does_nothing() {
        let mut app = app_with_subscriptions();
        app.overlay = Some(Overlay::RoomSettings);
        let _ = app.update(Message::Extras(
            screens::extras::Message::OpenSubscriptionSettings,
        ));
        assert_eq!(app.overlay, Some(Overlay::RoomSettings));
        assert!(!app.user_settings.is_open());
    }

    #[test]
    fn open_from_the_settings_replaces_the_settings_with_the_matches() {
        let mut app = app_with_subscriptions();
        app.user_settings.open(None);
        app.overlay = Some(Overlay::UserSettings);
        let _ = app.update(Message::Extras(screens::extras::Message::OpenSubscription(
            1,
        )));
        assert_eq!(app.overlay, Some(Overlay::Extras));
        assert!(!app.user_settings.is_open());
    }

    #[test]
    fn open_from_the_settings_keeps_another_dialog() {
        let mut app = app_with_subscriptions();
        app.overlay = Some(Overlay::RoomSettings);
        let _ = app.update(Message::Extras(screens::extras::Message::OpenSubscription(
            1,
        )));
        assert_eq!(app.overlay, Some(Overlay::RoomSettings));
    }

    #[test]
    fn slash_avatar_read_sends_set_room_avatar() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let room = RoomId::from("!room:lattice.test");
        let _ = app.update(Message::SlashAvatarRead(
            room.clone(),
            Some(("image/png".to_owned(), vec![1, 2])),
        ));

        let commands = sent(&mut endpoint);
        assert!(
            commands.iter().any(|cmd| matches!(
                cmd,
                Command::Rooms(RoomsCmd::SetRoomAvatar { room: sent_room, mime, data, .. })
                    if *sent_room == room && mime == "image/png" && data == &[1, 2]
            )),
            "{commands:?}"
        );
    }

    #[test]
    fn new_app_starts_on_auth() {
        let app = App::new(None);
        assert_eq!(app.screen, Screen::Auth);
    }

    #[test]
    fn send_without_core_does_not_panic() {
        let app = App::new(None);
        app.send(Command::Session(SessionCmd::Ping {
            request: RequestId::next(),
        }));
    }

    #[test]
    fn core_stopped_sets_flag() {
        let mut app = App::new(None);
        let _ = app.update(Message::CoreStopped);
        assert!(app.core_stopped);
    }

    #[tokio::test]
    async fn lagged_events_do_not_end_the_stream() {
        let (handle, endpoint) = CoreHandle::channel();
        let mut stream = Box::pin(core_events(handle, EarlyEvents::default()));
        // Overflow the broadcast before the stream is polled: its first recv lags.
        let request = RequestId::next();
        for _ in 0..EVENT_CAPACITY + 10 {
            let _ = endpoint
                .events
                .send(Event::Session(SessionEvt::Pong { request }));
        }

        let next = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(matches!(next, Some(Message::Core(_))), "got {next:?}");
    }

    #[tokio::test]
    async fn core_stopped_fires_once_when_endpoint_dropped() {
        let (handle, endpoint) = CoreHandle::channel();
        let mut stream = Box::pin(core_stopped(handle));
        drop(endpoint);

        let first = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(matches!(first, Some(Message::CoreStopped)), "got {first:?}");
        let second = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(second.is_none(), "stream must end after one message");
    }

    #[test]
    fn presence_tick_in_shell_queues_set_presence() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        let _ = app.update(Message::PresenceTick);

        let commands = sent(&mut endpoint);
        assert!(commands.iter().any(|cmd| matches!(
            cmd,
            Command::Session(SessionCmd::SetPresence {
                state: PresenceState::Online,
                status_msg: None,
                ..
            })
        )));
    }

    /// The presence and status message of each SetPresence in `commands`, in order.
    fn set_presence(commands: &[Command]) -> Vec<(PresenceState, Option<String>)> {
        commands
            .iter()
            .filter_map(|cmd| match cmd {
                Command::Session(SessionCmd::SetPresence {
                    state, status_msg, ..
                }) => Some((*state, status_msg.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn forced_busy_then_away_resends_presence_each_time() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::StatusControl],
        }));
        // Enabling the feature queues an un-force intent; the app runs it in the flush of the
        // event, which these tests skip, so it would send the automatic presence on the first
        // update.
        let _ = app.extras.take_intents();
        let set = |mode| Message::Extras(screens::extras::Message::SetStatusMode(mode));

        let _ = app.update(set(StatusMode::Busy));
        assert_eq!(
            set_presence(&sent(&mut endpoint)),
            [(PresenceState::Unavailable, Some("Busy".to_owned()))]
        );

        let _ = app.update(set(StatusMode::Away));
        assert_eq!(
            set_presence(&sent(&mut endpoint)),
            [(PresenceState::Unavailable, None)]
        );
    }

    #[test]
    fn forced_presence_stops_the_automatic_one() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::StatusControl],
        }));
        // Enabling the feature queues an un-force intent; the app runs it in the flush of the
        // event, which these tests skip, so it would send the automatic presence on the first
        // update.
        let _ = app.extras.take_intents();
        let _ = app.update(Message::Extras(screens::extras::Message::SetStatusMode(
            StatusMode::Offline,
        )));
        let _ = sent(&mut endpoint);

        // Without the force, the tick would send Online: the controller was reset to it.
        let _ = app.update(Message::PresenceTick);
        assert!(set_presence(&sent(&mut endpoint)).is_empty());
    }

    #[test]
    fn logout_clears_the_forced_presence_and_sends_nothing() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::StatusControl],
        }));
        let _ = app.extras.take_intents();
        let _ = app.update(Message::Extras(screens::extras::Message::SetStatusMode(
            StatusMode::Busy,
        )));
        assert_eq!(
            set_presence(&sent(&mut endpoint)),
            [(PresenceState::Unavailable, Some("Busy".to_owned()))]
        );

        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: None,
        })));
        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::StatusMode {
            request: None,
            mode: StatusMode::Automatic,
        })));
        assert!(set_presence(&sent(&mut endpoint)).is_empty());
    }

    /// A live share the core confirmed in `room`, lasting an hour.
    fn live_start(room: &str) -> screens::message_dialogs::share_location::LiveStart {
        screens::message_dialogs::share_location::LiveStart {
            request: RequestId::next(),
            room: RoomId::from(room),
            duration_ms: 3_600_000,
            first: crate::host::GeoPosition {
                latitude: 48.8566,
                longitude: 2.3522,
                accuracy_m: None,
            },
        }
    }

    #[test]
    fn logout_clears_live_shares() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.live_shares.start(live_start("!a:x"), Instant::now());
        assert!(app.live_shares.is_active());

        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: None,
        })));
        assert!(!app.live_shares.is_active());
        assert!(
            sent(&mut endpoint)
                .iter()
                .all(|cmd| !matches!(cmd, Command::Timeline(TimelineCmd::StopLiveLocation { .. })))
        );
    }

    #[test]
    fn beacon_tick_only_while_sharing() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        let _ = app.update(Message::BeaconTick);
        assert!(
            sent(&mut endpoint)
                .iter()
                .all(|cmd| !matches!(cmd, Command::Timeline(TimelineCmd::SendBeacon { .. })))
        );

        app.live_shares.start(live_start("!a:x"), Instant::now());
        let _ = app.flush();
        sent(&mut endpoint);
        // The first ask of a fresh app is number 0.
        let _ = app.update(Message::BeaconTick);
        let _ = app.update(Message::BeaconPosition(0, Ok(host_position())));
        assert!(sends_beacon(&sent(&mut endpoint), "!a:x"));
    }

    /// The device position the host gives in the tests.
    fn host_position() -> crate::host::GeoPosition {
        crate::host::GeoPosition {
            latitude: 48.8566,
            longitude: 2.3522,
            accuracy_m: Some(5.0),
        }
    }

    /// Whether `commands` hold a beacon for `room`.
    fn sends_beacon(commands: &[Command], room: &str) -> bool {
        commands.iter().any(|cmd| {
            matches!(
                cmd,
                Command::Timeline(TimelineCmd::SendBeacon { room: sent_room, .. })
                    if sent_room.as_str() == room
            )
        })
    }

    /// The request of the first beacon in `commands`.
    fn beacon_request(commands: &[Command]) -> Option<RequestId> {
        commands.iter().find_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::SendBeacon { request, .. }) => Some(*request),
            _ => None,
        })
    }

    #[test]
    fn live_start_sends_the_first_beacon() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.message_dialogs
            .open_share_location(RoomId::from("!a:x"), None);
        app.message_dialogs
            .update(screens::message_dialogs::Message::ShareLocation(
                screens::message_dialogs::share_location::Message::ChoiceSelected(
                    screens::message_dialogs::share_location::Choice::Live,
                ),
            ));
        let ask = app
            .message_dialogs
            .take_position_request()
            .expect("a position is asked");
        let _ = app.update(Message::SharePosition(ask, Ok(host_position())));
        let _ = app.update(Message::MessageDialogs(
            screens::message_dialogs::Message::ShareLocation(
                screens::message_dialogs::share_location::Message::Send,
            ),
        ));
        let request = sent(&mut endpoint)
            .iter()
            .find_map(|cmd| match cmd {
                Command::Timeline(TimelineCmd::StartLiveLocation { request, .. }) => Some(*request),
                _ => None,
            })
            .expect("a StartLiveLocation");
        let _ = app.update(Message::Core(Event::Timeline(
            TimelineEvt::LiveLocationAnswer {
                request,
                result: Ok(()),
            },
        )));
        let commands = sent(&mut endpoint);
        assert!(matches!(
            commands.iter().find(|cmd| matches!(cmd, Command::Timeline(TimelineCmd::SendBeacon { .. }))),
            Some(Command::Timeline(TimelineCmd::SendBeacon { latitude, longitude, .. }))
                if *latitude == 48.8566 && *longitude == 2.3522
        ));
    }

    #[test]
    fn position_after_logout_sends_nothing() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.live_shares.start(live_start("!a:x"), Instant::now());
        let _ = app.flush();
        sent(&mut endpoint);
        let _ = app.update(Message::BeaconTick);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: None,
        })));
        let _ = app.update(Message::BeaconPosition(0, Ok(host_position())));
        assert!(!sends_beacon(&sent(&mut endpoint), "!a:x"));
    }

    #[test]
    fn stop_intent_sends_stop_live_location() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.live_shares.start(live_start("!a:x"), Instant::now());
        let _ = app.flush();
        sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::StopLiveLocation(RoomId::from(
            "!a:x",
        )));
        let _ = app.flush();
        let commands = sent(&mut endpoint);
        assert!(commands.iter().any(|cmd| matches!(
            cmd,
            Command::Timeline(TimelineCmd::StopLiveLocation { room, .. }) if room.as_str() == "!a:x"
        )));
        assert!(!app.live_shares.is_active());
    }

    #[test]
    fn not_live_answer_ends_the_share_in_the_app() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.live_shares.start(live_start("!a:x"), Instant::now());
        let _ = app.flush();
        sent(&mut endpoint);
        let _ = app.update(Message::BeaconTick);
        let _ = app.update(Message::BeaconPosition(0, Ok(host_position())));
        let request = beacon_request(&sent(&mut endpoint)).expect("a SendBeacon");
        let _ = app.update(Message::Core(Event::Timeline(
            TimelineEvt::LiveLocationAnswer {
                request,
                result: Err(LiveLocationError::NotLive),
            },
        )));
        assert!(!app.live_shares.sharing(&RoomId::from("!a:x")));
    }

    #[test]
    fn leaving_a_room_elsewhere_drops_its_share_without_a_stop() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        let _ = app.update(Message::RoomListDiff(ListDiff::Reset(vec![room_summary(
            "!a:x",
            Membership::Joined,
        )])));
        app.live_shares.start(live_start("!a:x"), Instant::now());
        let _ = app.flush();
        sent(&mut endpoint);
        let _ = app.update(Message::RoomListDiff(ListDiff::Reset(vec![room_summary(
            "!a:x",
            Membership::Left,
        )])));
        assert!(!app.live_shares.sharing(&RoomId::from("!a:x")));
        assert!(
            sent(&mut endpoint)
                .iter()
                .all(|cmd| !matches!(cmd, Command::Timeline(TimelineCmd::StopLiveLocation { .. })))
        );
    }

    #[test]
    fn automatic_gives_presence_back_to_the_idle_logic() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::StatusControl],
        }));
        // Enabling the feature queues an un-force intent; the app runs it in the flush of the
        // event, which these tests skip, so it would send the automatic presence on the first
        // update.
        let _ = app.extras.take_intents();
        let _ = app.update(Message::Extras(screens::extras::Message::SetStatusMode(
            StatusMode::Busy,
        )));
        let _ = sent(&mut endpoint);

        let _ = app.update(Message::Extras(screens::extras::Message::SetStatusMode(
            StatusMode::Automatic,
        )));
        assert_eq!(
            set_presence(&sent(&mut endpoint)),
            [(PresenceState::Online, None)]
        );
    }

    #[test]
    fn enter_shell_starts_sync_and_asks_for_settings_and_crypto() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = app.enter_shell();

        assert_eq!(app.screen, Screen::Shell);
        let commands = sent(&mut endpoint);
        assert!(
            commands
                .iter()
                .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::StartSync)))
        );
        assert!(
            commands
                .iter()
                .any(|cmd| matches!(cmd, Command::Crypto(CryptoCmd::WatchStatus)))
        );
        let gets = commands
            .iter()
            .filter(|cmd| matches!(cmd, Command::Settings(SettingsCmd::Get { .. })))
            .count();
        assert_eq!(
            gets, 8,
            "one get per saved shell layout setting, per composer emoji preference and per \
             appearance setting"
        );
    }

    #[test]
    fn appearance_keys_are_read_at_construction() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let _app = App::with_host(Some(handle), Host::default());

        let keys: Vec<String> = sent(&mut endpoint)
            .into_iter()
            .filter_map(|cmd| match cmd {
                Command::Settings(SettingsCmd::Get {
                    key,
                    level: SettingLevel::Device,
                    ..
                }) => Some(key),
                _ => None,
            })
            .collect();
        for key in [THEME_KEY, HIGH_CONTRAST_KEY, FONT_SCALE_KEY] {
            assert!(keys.iter().any(|sent| sent == key), "no read of {key}");
        }
    }

    #[test]
    fn saved_indexing_setting_is_sent_after_login() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        let read = sent(&mut endpoint).into_iter().find_map(|cmd| match cmd {
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level: SettingLevel::Device,
            }) if key == EVENT_INDEXING => Some(request),
            _ => None,
        });
        let Some(read) = read else {
            panic!("the message search setting was not read after login");
        };

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Value {
            request: read,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(true)),
        })));

        assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
            cmd,
            Command::Search(SearchCmd::SetIndexing { enabled: true })
        )));
    }

    #[test]
    fn indexing_change_is_sent_to_the_core() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(false)),
        })));

        assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
            cmd,
            Command::Search(SearchCmd::SetIndexing { enabled: false })
        )));
    }

    #[test]
    fn absent_indexing_setting_is_sent_as_on() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: None,
        })));

        assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
            cmd,
            Command::Search(SearchCmd::SetIndexing { enabled: true })
        )));
    }

    #[test]
    fn failed_indexing_read_is_sent_as_on() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        let read = sent(&mut endpoint).into_iter().find_map(|cmd| match cmd {
            Command::Settings(SettingsCmd::Get { request, key, .. }) if key == EVENT_INDEXING => {
                Some(request)
            }
            _ => None,
        });
        let Some(read) = read else {
            panic!("the message search setting was not read after login");
        };

        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Settings,
            request: Some(read),
            kind: lattice_core::api::ErrorKind::Network,
        }));

        assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
            cmd,
            Command::Search(SearchCmd::SetIndexing { enabled: true })
        )));
        assert!(app.indexing_read.is_none());
    }

    #[test]
    fn identical_indexing_value_is_not_sent_twice() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let change = |value: bool| {
            Message::Core(Event::Settings(SettingsEvt::Changed {
                key: EVENT_INDEXING.to_owned(),
                level: SettingLevel::Device,
                value: Some(serde_json::json!(value)),
            }))
        };

        let _ = app.update(change(true));
        let _ = app.update(change(true));
        let _ = app.update(change(false));

        let sets: Vec<bool> = sent(&mut endpoint)
            .into_iter()
            .filter_map(|cmd| match cmd {
                Command::Search(SearchCmd::SetIndexing { enabled }) => Some(enabled),
                _ => None,
            })
            .collect();
        assert_eq!(sets, vec![true, false]);
    }

    #[test]
    fn indexing_is_sent_again_after_logout() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let change = Message::Core(Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(true)),
        }));
        let _ = app.update(change.clone());
        let _ = sent(&mut endpoint);

        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: None,
        })));
        let _ = app.update(change);

        assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
            cmd,
            Command::Search(SearchCmd::SetIndexing { enabled: true })
        )));
    }

    #[test]
    fn indexing_change_at_other_levels_is_ignored() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Account,
            value: Some(serde_json::json!(false)),
        })));

        assert!(
            !sent(&mut endpoint)
                .iter()
                .any(|cmd| matches!(cmd, Command::Search(SearchCmd::SetIndexing { .. })))
        );
    }

    #[test]
    fn appearance_change_updates_prefs() {
        let mut app = App::new(None);

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: HIGH_CONTRAST_KEY.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(true)),
        })));

        assert!(app.appearance.high_contrast);
    }

    #[test]
    fn account_settings_reach_room_prefs() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        let read = sent(&mut endpoint).into_iter().find_map(|cmd| match cmd {
            Command::Settings(SettingsCmd::GetAll {
                request,
                level: SettingLevel::Account,
            }) => Some(request),
            _ => None,
        });
        let Some(read) = read else {
            panic!("the account settings were not read after login");
        };

        let values = [("showJoinLeaves".to_owned(), serde_json::json!(false))]
            .into_iter()
            .collect();
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::All {
            request: read,
            level: SettingLevel::Account,
            values,
        })));
        assert!(!app.display_prefs.show_join_leaves);
        // Until the features are read, receipts stay private and typing off (ghost assumed).
        assert_eq!(app.room.prefs(), ghost_adjusted(app.display_prefs, true));
        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        })));
        assert_eq!(app.room.prefs(), app.display_prefs);

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: "sendReadReceipts".to_owned(),
            level: SettingLevel::Account,
            value: Some(serde_json::json!(false)),
        })));
        assert!(!app.room.prefs().send_read_receipts);

        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: None,
        })));
        assert_eq!(
            app.room.prefs(),
            ghost_adjusted(DisplayPrefs::default(), true)
        );
    }

    #[test]
    fn ghost_makes_receipts_private_and_stops_typing() {
        let (handle, _endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::GhostMode],
        })));
        assert!(!app.room.prefs().send_read_receipts);
        assert!(!app.room.prefs().send_typing_notifications);
        // The account prefs are kept: they come back when the feature is off.
        assert!(app.display_prefs.send_read_receipts);
        assert!(app.display_prefs.send_typing_notifications);

        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        })));
        assert_eq!(app.room.prefs(), app.display_prefs);
    }

    #[test]
    fn ghost_overrides_receipts_and_typing() {
        let prefs = DisplayPrefs {
            send_read_receipts: true,
            send_typing_notifications: true,
            ..DisplayPrefs::default()
        };
        let adjusted = ghost_adjusted(prefs, true);
        assert!(!adjusted.send_read_receipts);
        assert!(!adjusted.send_typing_notifications);
        assert_eq!(
            adjusted,
            DisplayPrefs {
                send_read_receipts: false,
                send_typing_notifications: false,
                ..prefs
            }
        );
    }

    #[test]
    fn ghost_off_keeps_prefs() {
        let prefs = DisplayPrefs {
            send_read_receipts: true,
            send_typing_notifications: true,
            show_join_leaves: false,
            ..DisplayPrefs::default()
        };
        assert_eq!(ghost_adjusted(prefs, false), prefs);
    }

    #[test]
    fn ghost_prefs_reach_every_view() {
        let mut app = App::new(None);
        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::GhostMode],
        })));
        assert!(!app.room.prefs().send_read_receipts);
        assert!(!app.thread.send_read_receipts());
        assert!(!app.composer.prefs().send_typing_notifications);
        assert!(!app.thread_composer.prefs().send_typing_notifications);
        assert!(app.room_list.private_receipts());
        assert!(app.spaces.private_receipts());
        assert!(app.display_prefs.send_read_receipts);

        // With the account setting off, the room list's and the spaces' mark as read are private
        // too.
        app.display_prefs.send_read_receipts = false;
        app.push_display_prefs();
        assert!(app.room_list.private_receipts());
        assert!(app.spaces.private_receipts());
        app.display_prefs.send_read_receipts = true;
        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        })));
        assert!(!app.room_list.private_receipts());
        assert!(!app.spaces.private_receipts());
        assert!(app.room.prefs().send_read_receipts);
        assert!(app.thread.send_read_receipts());
        assert!(app.composer.prefs().send_typing_notifications);
        assert!(app.thread_composer.prefs().send_typing_notifications);
    }

    #[test]
    fn ghost_is_assumed_until_the_features_are_read() {
        let mut app = App::new(None);
        // Before the features are answered: receipts private, no typing, as if GhostMode were on.
        app.push_display_prefs();
        assert!(!app.room.prefs().send_read_receipts);
        assert!(!app.room.prefs().send_typing_notifications);
        assert!(!app.thread_composer.prefs().send_typing_notifications);
        assert!(app.room_list.private_receipts());
        assert!(app.spaces.private_receipts());
        // The account prefs are kept.
        assert!(app.display_prefs.send_read_receipts);

        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        })));
        assert!(app.room.prefs().send_read_receipts);
        assert!(app.room.prefs().send_typing_notifications);
        assert!(!app.room_list.private_receipts());
        assert!(!app.spaces.private_receipts());
    }

    #[test]
    fn device_link_previews_reach_room_prefs() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        let reads: Vec<(RequestId, SettingLevel)> = sent(&mut endpoint)
            .into_iter()
            .filter_map(|cmd| match cmd {
                Command::Settings(SettingsCmd::GetAll { request, level }) => Some((request, level)),
                _ => None,
            })
            .collect();
        let Some(device_read) = reads
            .iter()
            .find(|(_, level)| *level == SettingLevel::Device)
            .map(|(request, _)| *request)
        else {
            panic!("the device settings were not read after login: {reads:?}");
        };
        let account_read = reads
            .iter()
            .find(|(_, level)| *level == SettingLevel::Account)
            .map(|(request, _)| *request)
            .expect("the account settings were not read after login");

        let values = [("showJoinLeaves".to_owned(), serde_json::json!(false))]
            .into_iter()
            .collect();
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::All {
            request: account_read,
            level: SettingLevel::Account,
            values,
        })));
        let device_values: BTreeMap<String, serde_json::Value> =
            [("urlPreviewsEnabled".to_owned(), serde_json::json!(false))]
                .into_iter()
                .collect();
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::All {
            request: device_read,
            level: SettingLevel::Device,
            values: device_values,
        })));
        assert!(!app.display_prefs.url_previews);
        assert!(!app.display_prefs.url_previews_e2ee, "absent: the default");
        assert!(!app.room.prefs().url_previews);
        assert!(!app.room.prefs().show_join_leaves, "the account value");

        // An account change keeps the device fields.
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: "showJoinLeaves".to_owned(),
            level: SettingLevel::Account,
            value: Some(serde_json::json!(true)),
        })));
        assert!(!app.room.prefs().url_previews);
        assert!(app.room.prefs().show_join_leaves);

        // A device change reaches the room.
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: "urlPreviewsEnabled".to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(true)),
        })));
        assert!(app.room.prefs().url_previews);
        assert!(app.room.prefs().show_join_leaves);
    }

    /// An app that has asked for the account display settings after login. Returns the app,
    /// its core endpoint and the request of that read.
    fn app_reading_prefs() -> (App, lattice_core::api::CoreEndpoint, RequestId) {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        let read = sent(&mut endpoint)
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Settings(SettingsCmd::GetAll {
                    request,
                    level: SettingLevel::Account,
                }) => Some(request),
                _ => None,
            })
            .expect("the account settings were not read after login");
        (app, endpoint, read)
    }

    #[test]
    fn stale_get_all_answer_is_ignored() {
        let (mut app, _endpoint, _read) = app_reading_prefs();
        let values = [("showJoinLeaves".to_owned(), serde_json::json!(false))]
            .into_iter()
            .collect();
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::All {
            request: RequestId::next(),
            level: SettingLevel::Account,
            values,
        })));

        assert_eq!(app.display_prefs, DisplayPrefs::default());
        assert_eq!(
            app.room.prefs(),
            ghost_adjusted(DisplayPrefs::default(), true)
        );
        assert!(app.display_read.is_some());
    }

    #[test]
    fn failed_get_all_keeps_defaults() {
        let (mut app, _endpoint, read) = app_reading_prefs();
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Settings,
            request: Some(read),
            kind: lattice_core::api::ErrorKind::Forbidden,
        }));

        assert_eq!(app.display_prefs, DisplayPrefs::default());
        assert_eq!(
            app.room.prefs(),
            ghost_adjusted(DisplayPrefs::default(), true)
        );
        assert!(app.display_read.is_none());
    }

    #[test]
    fn unknown_changed_key_changes_nothing() {
        let (mut app, _endpoint, read) = app_reading_prefs();
        let values = [("showJoinLeaves".to_owned(), serde_json::json!(false))]
            .into_iter()
            .collect();
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::All {
            request: read,
            level: SettingLevel::Account,
            values,
        })));
        let before = app.display_prefs;
        assert!(!before.show_join_leaves);

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: "notAPreference".to_owned(),
            level: SettingLevel::Account,
            value: Some(serde_json::json!(true)),
        })));

        assert_eq!(app.display_prefs, before);
        assert_eq!(app.room.prefs(), ghost_adjusted(before, true));
    }

    #[test]
    fn refused_set_keeps_app_prefs() {
        let mut app = App::new(None);
        app.appearance = Prefs {
            mode: Mode::Dark,
            high_contrast: true,
            font_scale: 1.25,
        };

        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Settings,
            request: Some(RequestId::next()),
            kind: lattice_core::api::ErrorKind::Forbidden,
        }));

        assert_eq!(
            app.appearance,
            Prefs {
                mode: Mode::Dark,
                high_contrast: true,
                font_scale: 1.25,
            }
        );
    }

    #[test]
    fn system_theme_updates_variant() {
        let mut app = App::new(None);
        app.system_variant = Variant::Light;

        let _ = app.update(Message::SystemTheme(Variant::Dark));

        assert_eq!(app.system_variant, Variant::Dark);
    }

    #[test]
    fn enabled_theme_is_stacked_on_the_tokens() {
        let mut app = App::new(None);
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::Themes],
        }));
        app.extras.on_event(&Event::Extras(ExtrasEvt::Themes {
            request: None,
            themes: vec![StoredTheme {
                id: "user-a".to_owned(),
                name: "Mine".to_owned(),
                enabled: true,
                bundled: false,
                json: ThemeText(
                    r##"{"id":"user-a","name":"Mine","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#111"}]}"##
                        .to_owned(),
                ),
                background: None,
            }],
        }));
        app.apply_theme();
        let base = app.appearance.tokens(app.system_variant);
        let expected = crate::theme::custom::parse_color("#111").expect("a colour");
        assert_eq!(app.theme_tokens().colors.bg_canvas_default, expected);
        assert_ne!(app.theme_tokens(), base);
    }

    #[test]
    fn theme_tokens_forced_dark_high_contrast_ignores_system() {
        let mut app = App::new(None);
        app.system_variant = Variant::Light;
        app.appearance = Prefs {
            mode: Mode::Dark,
            high_contrast: true,
            font_scale: 1.0,
        };

        assert_eq!(
            app.theme_tokens(),
            theme::Tokens::for_mode(Mode::Dark, Variant::Light, true)
        );
    }

    #[test]
    fn theme_tokens_system_follows_variant() {
        let mut app = App::new(None);
        app.appearance = Prefs::default();

        app.system_variant = Variant::Dark;
        assert_eq!(app.theme_tokens(), theme::Tokens::dark());
        app.system_variant = Variant::Light;
        assert_eq!(app.theme_tokens(), theme::Tokens::light());
    }

    #[test]
    fn core_crypto_status_reaches_the_shell_banners() {
        let mut app = App::new(None);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Unverified, RecoveryStatus::Disabled),
        );

        assert_eq!(app.shell.banners(), vec![Banner::VerifySession]);
    }

    #[test]
    fn enter_shell_twice_sends_start_sync_once() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = app.enter_shell();
        let _ = sent(&mut endpoint);
        let _ = app.enter_shell();

        let commands = sent(&mut endpoint);
        assert!(
            !commands
                .iter()
                .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::StartSync)))
        );
    }

    #[test]
    fn settings_intent_opens_user_settings() {
        let mut app = App::new(None);
        let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
    }

    #[test]
    fn close_overlay_closes_user_settings() {
        let mut app = App::new(None);
        let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
        assert!(app.user_settings.is_open());

        let _ = app.update(Message::CloseOverlay);

        assert_eq!(app.overlay, None);
        assert!(!app.user_settings.is_open());
    }

    #[test]
    fn user_settings_open_verification_switches_overlay() {
        let mut app = App::new(None);
        let _ = app.update(Message::Shell(ShellMessage::OpenSettings));

        let _ = app.user_settings_intent(screens::user_settings::Intent::OpenVerification(
            screens::verification::Entry::VerifyDevice,
        ));

        assert_eq!(app.overlay, Some(Overlay::Verification));
        assert!(!app.user_settings.is_open());
    }

    #[test]
    fn space_settings_intent_opens_room_settings_and_close_clears_it() {
        let mut app = App::new(None);
        let space = RoomId::from("!space:example.org");
        let _ = app.update(Message::Spaces(screens::spaces::Message::Settings(
            space.clone(),
        )));
        assert_eq!(app.overlay, Some(Overlay::RoomSettings));
        assert_eq!(app.room_settings.room(), Some(&space));

        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
        assert_eq!(app.room_settings.room(), None);
    }

    #[test]
    fn space_settings_open_as_space() {
        let mut app = App::new(None);
        let space = RoomId::from("!space:example.org");
        let _ = app.update(Message::Spaces(screens::spaces::Message::Settings(
            space.clone(),
        )));
        assert_eq!(app.overlay, Some(Overlay::RoomSettings));
        assert!(app.room_settings.is_space());

        let _ = app.update(Message::CloseOverlay);
        let room = RoomId::from("!room:example.org");
        let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
            room,
            screens::room_list::RoomAction::Settings,
        )));
        assert_eq!(app.overlay, Some(Overlay::RoomSettings));
        assert!(!app.room_settings.is_space());
    }

    #[test]
    fn room_settings_open_room_intent_closes_the_dialog_and_opens_the_room() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        app.overlay = Some(Overlay::RoomSettings);
        app.room_settings
            .open(RoomId::from("!design:lattice.test"), None, false);
        let _ = app.room_settings_intent(screens::room_settings::Intent::OpenRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.flush();
        assert_eq!(app.overlay, None);
        assert_eq!(app.room_settings.room(), None);
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
    }

    #[test]
    fn space_explorer_open_forgets_the_waiting_room() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.open_room(&RoomId::from("!upgraded:lattice.test"));
        assert!(app.pending_open.is_some());

        let _ = app.spaces_intent(screens::spaces::Intent::OpenRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.update(Message::RoomListDiff(ListDiff::PushBack(room_summary(
            "!upgraded:lattice.test",
            Membership::Joined,
        ))));
        let _ = app.flush();

        assert_eq!(app.pending_open, None);
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test"),
            "the room picked in the explorer stays open"
        );
    }

    #[test]
    fn quick_switcher_open_forgets_the_waiting_room() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.open_room(&RoomId::from("!upgraded:lattice.test"));
        assert!(app.pending_open.is_some());

        let _ = app.quick_switcher_outcome(SwitcherOutcome::OpenRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.update(Message::RoomListDiff(ListDiff::PushBack(room_summary(
            "!upgraded:lattice.test",
            Membership::Joined,
        ))));
        let _ = app.flush();

        assert_eq!(app.pending_open, None);
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test"),
            "the room picked in the switcher stays open"
        );
    }

    #[test]
    fn failed_upgrade_invites_show_a_toast() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let toasts = app.next_toast_id;
        let _ = app.update(Message::Core(Event::Rooms(
            RoomsEvt::UpgradeInvitesFailed {
                old: RoomId::from("!design:lattice.test"),
                new: RoomId::from("!upgraded:lattice.test"),
                users: vec![
                    UserId::from("@alice:lattice.test"),
                    UserId::from("@bob:lattice.test"),
                ],
            },
        )));
        assert_eq!(
            app.next_toast_id,
            toasts + 1,
            "the members that were not invited are reported"
        );
    }

    #[test]
    fn open_of_an_unlisted_room_waits_for_the_room_list_diff() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let upgraded = RoomId::from("!upgraded:lattice.test");
        let _ = app.open_room(&upgraded);
        assert_eq!(app.pending_open, Some(upgraded));

        let _ = app.update(Message::RoomListDiff(ListDiff::PushBack(room_summary(
            "!upgraded:lattice.test",
            Membership::Joined,
        ))));
        let _ = app.flush();

        assert_eq!(app.pending_open, None);
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!upgraded:lattice.test")
        );
    }

    #[test]
    fn explicit_open_of_another_room_forgets_the_waiting_room() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.open_room(&RoomId::from("!upgraded:lattice.test"));

        let _ = app.open_room(&RoomId::from("!design:lattice.test"));
        let _ = app.update(Message::RoomListDiff(ListDiff::PushBack(room_summary(
            "!upgraded:lattice.test",
            Membership::Joined,
        ))));
        let _ = app.flush();

        assert_eq!(app.pending_open, None);
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
    }

    #[test]
    fn room_list_settings_opens_room_settings() {
        let mut app = App::new(None);
        let room = RoomId::from("!room:example.org");
        let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
            room.clone(),
            screens::room_list::RoomAction::Settings,
        )));
        assert_eq!(app.overlay, Some(Overlay::RoomSettings));
        assert_eq!(app.room_settings.room(), Some(&room));
    }

    #[test]
    fn room_settings_do_not_replace_another_dialog() {
        let mut app = App::new(None);
        app.overlay = Some(Overlay::UserSettings);
        let _ = app.update(Message::Spaces(screens::spaces::Message::Settings(
            RoomId::from("!space:example.org"),
        )));
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
        assert_eq!(app.room_settings.room(), None);
    }

    #[test]
    fn verify_banner_opens_verification() {
        let mut app = App::new(None);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Unverified, RecoveryStatus::Enabled),
        );
        let _ = app.update(Message::Shell(ShellMessage::BannerAction(
            Banner::VerifySession,
        )));
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    #[test]
    fn close_overlay_clears_the_overlay() {
        let mut app = App::new(None);
        let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn recovery_banners_open_verification() {
        let mut app = App::new(None);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Verified, RecoveryStatus::Disabled),
        );
        let _ = app.update(Message::Shell(ShellMessage::BannerAction(
            Banner::SetUpRecovery,
        )));
        assert_eq!(app.overlay, Some(Overlay::Verification));

        let _ = app.update(Message::CloseOverlay);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Verified, RecoveryStatus::Incomplete),
        );
        let _ = app.update(Message::Shell(ShellMessage::BannerAction(
            Banner::EnterRecoveryKey,
        )));
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    fn account() -> Account {
        Account {
            user_id: UserId::from("@alice:example.org"),
            device_id: DeviceId::from("LATTICE"),
            homeserver_url: "https://matrix.example.org".to_owned(),
        }
    }

    /// The request the app sent to restore the session at startup.
    fn restore_request(endpoint: &mut lattice_core::api::CoreEndpoint) -> RequestId {
        sent(endpoint)
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Session(SessionCmd::RestoreSession { request }) => Some(request),
                _ => None,
            })
            .expect("startup asks the core to restore the session")
    }

    #[test]
    fn core_event_logged_in_enters_shell() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);

        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Shell);
    }

    #[test]
    fn soft_logout_event_shows_auth() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Shell);

        let _ = app.update(Message::Core(Event::Session(SessionEvt::SoftLogout {
            request: None,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Auth);
        assert_eq!(app.overlay, None);
    }

    /// The calls a fake host object received, in order, by name.
    type Calls = Arc<Mutex<Vec<&'static str>>>;

    fn calls_of(calls: &Calls) -> Vec<&'static str> {
        calls.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Waits for the fake to record `call`: a player or a recorder is stopped off the update
    /// loop, on a blocking thread, so the test polls for it.
    fn wait_for_call(calls: &Calls, call: &str) -> bool {
        for _ in 0..200 {
            if calls_of(calls).contains(&call) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// A recorder that reports `progress` and stops with a short clip; it logs its stop and
    /// its cancel.
    struct FakeRecorder(RecordingProgress, Calls);

    impl HostRecording for FakeRecorder {
        fn progress(&self) -> RecordingProgress {
            self.0
        }

        fn stop(self: Box<Self>) -> Result<RecordedVoice, String> {
            self.1
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push("stop");
            Ok(RecordedVoice {
                ogg: vec![1, 2, 3],
                duration_ms: self.0.duration_ms,
                waveform: vec![0.5],
            })
        }

        fn cancel(self: Box<Self>) {
            self.1
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push("cancel");
        }
    }

    /// A player that reports `progress`; its controls log their call.
    struct FakePlayer(PlaybackProgress, Calls);

    impl FakePlayer {
        fn log(&self, call: &'static str) {
            self.1
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(call);
        }
    }

    impl HostPlayback for FakePlayer {
        fn progress(&self) -> PlaybackProgress {
            self.0
        }

        fn pause(&self) {
            self.log("pause");
        }

        fn resume(&self) {
            self.log("resume");
        }

        fn seek(&self, _position_ms: u64) {
            self.log("seek");
        }

        fn stop(self: Box<Self>) {
            self.log("stop");
        }
    }

    /// A recorder, and the calls it receives.
    fn recorder_logged(duration_ms: u64, full: bool) -> (Shared<dyn HostRecording>, Calls) {
        let calls = Calls::default();
        let object: Box<dyn HostRecording> = Box::new(FakeRecorder(
            RecordingProgress {
                duration_ms,
                level: 0.4,
                full,
            },
            Arc::clone(&calls),
        ));
        (Shared::new(object), calls)
    }

    fn recorder(duration_ms: u64, full: bool) -> Shared<dyn HostRecording> {
        recorder_logged(duration_ms, full).0
    }

    /// A player, and the calls it receives.
    fn player(progress: PlaybackProgress) -> (Shared<dyn HostPlayback>, Calls) {
        let calls = Calls::default();
        let object: Box<dyn HostPlayback> = Box::new(FakePlayer(progress, Arc::clone(&calls)));
        (Shared::new(object), calls)
    }

    /// The app in the shell with `room` open, and the endpoint of the core it sends to.
    fn voice_app(room: &str) -> (App, lattice_core::api::CoreEndpoint) {
        let (handle, endpoint) = CoreHandle::channel();
        let mut app = App::with_host(Some(handle), Host::default());
        app.screen = Screen::Shell;
        app.room.open(room_summary(room, Membership::Joined));
        // The first flush records the room the voice state belongs to.
        let _ = app.flush();
        (app, endpoint)
    }

    #[test]
    fn recording_start_shows_the_bar() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let _ = app.update(Message::RecordingStarted(
            RoomId::from("!design:lattice.test"),
            Ok(recorder(0, false)),
        ));
        assert!(app.composer.is_recording());
        assert!(app.recording.is_some());
    }

    #[tokio::test]
    async fn recording_cancel_clears_the_bar() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let _ = app.update(Message::RecordingStarted(
            RoomId::from("!design:lattice.test"),
            Ok(recorder(900, false)),
        ));
        let _ = app.composer_intent(screens::composer::Intent::CancelRecording);
        assert!(!app.composer.is_recording());
        assert!(app.recording.is_none());
    }

    #[test]
    fn recording_send_sends_the_voice_as_the_reply() {
        use lattice_core::api::timeline::TimelineItemKind;
        let (mut app, mut endpoint) = voice_app("!design:lattice.test");
        let _ = app.flush();
        let TimelineItemKind::Event(event) = message_item("$alice").kind else {
            panic!("an event expected");
        };
        let _ = app.composer.reply_to(&event);
        let _ = app.update(Message::RecordingStarted(
            RoomId::from("!design:lattice.test"),
            Ok(recorder(1500, false)),
        ));
        let Some((room, in_reply_to, _recorder)) = app.take_recording() else {
            panic!("a recording expected");
        };
        assert!(!app.composer.is_recording());
        assert_eq!(in_reply_to, Some(EventId::from("$alice")));
        // The reply banner stays: only the voice message is sent.
        assert!(app.composer.is_replying());

        let generation = app.recording_generation;
        let _ = app.update(Message::VoiceRecorded {
            room,
            in_reply_to,
            generation,
            result: Ok(RecordedVoice {
                ogg: vec![1, 2, 3],
                duration_ms: 1500,
                waveform: vec![0.5],
            }),
        });
        let expected = EventId::from("$alice");
        assert!(
            sent(&mut endpoint).iter().any(|command| matches!(
                command,
                Command::Timeline(TimelineCmd::SendVoice {
                    in_reply_to: Some(id),
                    duration_ms: 1500,
                    ..
                }) if *id == expected
            )),
            "a voice message replying to $alice"
        );
    }

    #[tokio::test]
    async fn recording_at_its_limit_is_sent() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let _ = app.update(Message::RecordingStarted(
            RoomId::from("!design:lattice.test"),
            Ok(recorder(300_000, true)),
        ));
        let _ = app.update(Message::AudioTick);
        assert!(app.recording.is_none(), "the full recording is sent");
        assert!(!app.composer.is_recording());
    }

    #[tokio::test]
    async fn recording_stops_when_the_room_changes() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let _ = app.update(Message::RecordingStarted(
            RoomId::from("!design:lattice.test"),
            Ok(recorder(0, false)),
        ));
        app.room
            .open(room_summary("!other:lattice.test", Membership::Joined));
        let _ = app.flush();
        assert!(app.recording.is_none());
        assert!(!app.composer.is_recording());
    }

    #[tokio::test]
    async fn voice_toggle_fetches_then_plays() {
        use lattice_core::api::MxcUri;
        let (mut app, mut endpoint) = voice_app("!design:lattice.test");
        let key = EventKey::Remote(EventId::from("$voice"));
        let source = MediaRef::plain(MxcUri::from("mxc://lattice.test/voice"));
        let _ = app.room_intent(screens::room::Intent::Voice {
            key: key.clone(),
            source,
            action: VoiceAction::Toggle,
        });
        let request = sent(&mut endpoint)
            .iter()
            .find_map(|command| match command {
                Command::Media(MediaCmd::Fetch { request, .. }) => Some(*request),
                _ => None,
            });
        let Some(request) = request else {
            panic!("a download expected");
        };
        assert!(app.voice_fetch.is_some());

        // The audio answers the download; the playback starts once the player is open.
        let _ = app.update(Message::Core(Event::Media(MediaEvt::FetchedBytes {
            request,
            bytes: vec![1, 2, 3],
        })));
        assert!(app.voice_fetch.is_none());
        let generation = app.voice_generation;
        let (playing, calls) = player(PlaybackProgress {
            position_ms: 0,
            duration_ms: 4000,
            playing: true,
            finished: false,
        });
        let _ = app.update(Message::VoicePlaying(key, generation, Ok(playing)));
        assert!(app.playback.is_some());

        // A second toggle pauses the playing message, without a new download.
        let _ = app.room_intent(screens::room::Intent::Voice {
            key: EventKey::Remote(EventId::from("$voice")),
            source: MediaRef::plain(MxcUri::from("mxc://lattice.test/voice")),
            action: VoiceAction::Toggle,
        });
        assert!(app.playback.is_some());
        assert_eq!(calls_of(&calls), vec!["pause"]);
        assert!(
            !sent(&mut endpoint)
                .iter()
                .any(|command| matches!(command, Command::Media(MediaCmd::Fetch { .. }))),
            "no second download"
        );
    }

    #[tokio::test]
    async fn voice_playback_finished_clears_progress() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let key = EventKey::Remote(EventId::from("$voice"));
        let generation = app.voice_generation;
        let (playing, _calls) = player(PlaybackProgress {
            position_ms: 4000,
            duration_ms: 4000,
            playing: false,
            finished: true,
        });
        let _ = app.update(Message::VoicePlaying(key, generation, Ok(playing)));
        assert!(app.playback.is_some());
        let _ = app.update(Message::AudioTick);
        assert!(app.playback.is_none());
    }

    #[tokio::test]
    async fn stale_voice_playing_is_stopped() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let key = EventKey::Remote(EventId::from("$voice"));
        let stale = app.voice_generation;
        // A stop moves the voice generation on: the player asked before it is stale.
        app.stop_voice();
        let (playing, calls) = player(PlaybackProgress {
            position_ms: 0,
            duration_ms: 4000,
            playing: true,
            finished: false,
        });
        let _ = app.update(Message::VoicePlaying(key, stale, Ok(playing)));
        assert!(wait_for_call(&calls, "stop"), "the stale player is stopped");
        assert!(app.playback.is_none());
    }

    #[tokio::test]
    async fn recording_started_after_room_change_cancels() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let _ = app.flush();
        let _ = app.start_recording();
        assert!(app.recording_pending);
        app.room
            .open(room_summary("!other:lattice.test", Membership::Joined));
        let _ = app.flush();
        assert!(
            !app.recording_pending,
            "the room change ends the pending start"
        );

        let (late, calls) = recorder_logged(0, false);
        let _ = app.update(Message::RecordingStarted(
            RoomId::from("!design:lattice.test"),
            Ok(late),
        ));
        assert!(
            wait_for_call(&calls, "cancel"),
            "the late recorder is cancelled"
        );
        assert!(app.recording.is_none());
        assert!(!app.composer.is_recording());
    }

    #[tokio::test]
    async fn fetch_error_clears_voice_fetch() {
        use lattice_core::api::{Area, ErrorKind, MxcUri};
        let (mut app, mut endpoint) = voice_app("!design:lattice.test");
        let _ = app.room_intent(screens::room::Intent::Voice {
            key: EventKey::Remote(EventId::from("$voice")),
            source: MediaRef::plain(MxcUri::from("mxc://lattice.test/voice")),
            action: VoiceAction::Toggle,
        });
        let request = sent(&mut endpoint)
            .iter()
            .find_map(|command| match command {
                Command::Media(MediaCmd::Fetch { request, .. }) => Some(*request),
                _ => None,
            });
        let Some(request) = request else {
            panic!("a download expected");
        };
        assert!(app.voice_fetch.is_some());

        let _ = app.update(Message::Core(Event::Error {
            area: Area::Media,
            request: Some(request),
            kind: ErrorKind::NotFound,
        }));
        assert!(app.voice_fetch.is_none());
        assert!(app.playback.is_none());
    }

    #[tokio::test]
    async fn logout_stops_voice() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let (recording, recorder_calls) = recorder_logged(900, false);
        let _ = app.update(Message::RecordingStarted(
            RoomId::from("!design:lattice.test"),
            Ok(recording),
        ));
        let key = EventKey::Remote(EventId::from("$voice"));
        let generation = app.voice_generation;
        let (playing, player_calls) = player(PlaybackProgress {
            position_ms: 0,
            duration_ms: 4000,
            playing: true,
            finished: false,
        });
        let _ = app.update(Message::VoicePlaying(key, generation, Ok(playing)));
        assert!(app.recording.is_some() && app.playback.is_some());

        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: None,
        })));
        assert!(app.recording.is_none());
        assert!(app.playback.is_none());
        assert!(wait_for_call(&recorder_calls, "cancel"));
        assert!(wait_for_call(&player_calls, "stop"));
    }

    #[tokio::test]
    async fn room_change_stops_playback() {
        let (mut app, _endpoint) = voice_app("!design:lattice.test");
        let _ = app.flush();
        let key = EventKey::Remote(EventId::from("$voice"));
        let generation = app.voice_generation;
        let (playing, calls) = player(PlaybackProgress {
            position_ms: 0,
            duration_ms: 4000,
            playing: true,
            finished: false,
        });
        let _ = app.update(Message::VoicePlaying(key, generation, Ok(playing)));
        assert!(app.playback.is_some());

        app.room
            .open(room_summary("!other:lattice.test", Membership::Joined));
        let _ = app.flush();
        assert!(app.playback.is_none());
        assert!(
            wait_for_call(&calls, "stop"),
            "the playback stops with the room"
        );
    }

    fn room_summary(id: &str, membership: Membership) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: "Design review".to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            topic: None,
            is_dm: false,
            is_encrypted: true,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            membership,
        }
    }

    /// A timeline item holding one message with the event ID `id`.
    fn message_item(id: &str) -> TimelineItem {
        use lattice_core::api::timeline::{
            EventItem, EventKey, MessageContent, MessageKind, TimelineContent, TimelineItemId,
            TimelineItemKind,
        };
        TimelineItem {
            id: TimelineItemId(id.to_owned()),
            kind: TimelineItemKind::Event(Box::new(EventItem {
                key: EventKey::Remote(EventId::from(id)),
                sender: UserId::from("@alice:lattice.test"),
                sender_name: Some("Alice".to_owned()),
                sender_avatar: None,
                timestamp_ms: 0,
                is_own: false,
                content: TimelineContent::Message(MessageContent {
                    body: "Hello".to_owned(),
                    formatted_html: None,
                    kind: MessageKind::Text,
                }),
                reactions: Vec::new(),
                read_by: Vec::new(),
                send_state: None,
                edited: false,
                in_reply_to: None,
                thread_root: None,
                thread_summary: None,
                shield: None,
                can_edit: false,
                can_reply: true,
                redaction_pending: false,
            })),
        }
    }

    fn marks_read(commands: &[Command], room: &str) -> bool {
        commands.iter().any(|command| {
            matches!(
                command,
                Command::Timeline(TimelineCmd::MarkRead { room: marked, .. })
                    if marked.as_str() == room
            )
        })
    }

    #[test]
    fn timeline_diff_of_the_open_room_reaches_the_room() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.update(Message::TimelineDiff(
            RoomId::from("!design:lattice.test"),
            ListDiff::Reset(vec![message_item("$one")]),
        ));
        assert!(marks_read(&sent(&mut endpoint), "!design:lattice.test"));
    }

    #[test]
    fn stale_timeline_diff_is_ignored_after_switching_rooms() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        app.room
            .open(room_summary("!old:lattice.test", Membership::Joined));
        app.room
            .open(room_summary("!new:lattice.test", Membership::Joined));
        let _ = app.update(Message::TimelineDiff(
            RoomId::from("!old:lattice.test"),
            ListDiff::Reset(vec![message_item("$old")]),
        ));
        assert!(
            !marks_read(&sent(&mut endpoint), "!old:lattice.test"),
            "the diff of the old room is dropped"
        );

        let _ = app.update(Message::TimelineDiff(
            RoomId::from("!new:lattice.test"),
            ListDiff::Reset(vec![message_item("$new")]),
        ));
        assert!(
            marks_read(&sent(&mut endpoint), "!new:lattice.test"),
            "the diff of the open room is applied"
        );
    }

    #[test]
    fn logout_closes_the_open_room() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        app.user_settings.open(None);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::SoftLogout {
            request: None,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Auth);
        assert!(app.room.current().is_none());
        assert!(!app.user_settings.is_open());
    }

    #[test]
    fn user_settings_do_not_replace_another_dialog() {
        let mut app = App::new(None);
        app.overlay = Some(Overlay::RoomSettings);
        let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
        assert_eq!(app.overlay, Some(Overlay::RoomSettings));
        assert!(!app.user_settings.is_open());
    }

    #[test]
    fn quick_switcher_choice_opens_the_room() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
            "!design:lattice.test",
            Membership::Joined,
        )]));
        let _ = app.quick_switcher_outcome(SwitcherOutcome::OpenRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.flush();
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
    }

    #[test]
    fn new_room_intent_opens_the_create_room_dialog() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.room_list_intent(screens::room_list::Intent::NewRoom);
        assert_eq!(app.overlay, Some(Overlay::CreateRoom));
        assert!(app.dialogs.create_room.is_open());
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.create_room.is_open());
    }

    #[test]
    fn explore_rooms_intent_opens_the_explore_dialog() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.room_list_intent(screens::room_list::Intent::ExploreRooms);
        assert_eq!(app.overlay, Some(Overlay::ExploreRooms));
        assert!(app.dialogs.explore_rooms.is_open());
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.explore_rooms.is_open());
    }

    #[test]
    fn start_chat_intent_opens_the_start_dm_dialog() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.room_list_intent(screens::room_list::Intent::StartChat);
        assert_eq!(app.overlay, Some(Overlay::StartDm));
        assert!(app.dialogs.start_dm.is_open());
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.start_dm.is_open());
    }

    #[test]
    fn created_room_closes_the_create_dialog_and_opens_the_room() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
            "!new:lattice.test",
            Membership::Joined,
        )]));
        let _ = app.room_list_intent(screens::room_list::Intent::NewRoom);
        app.dialogs
            .create_room
            .update(screens::dialogs::create_room::Message::NameChanged(
                "Design review".to_owned(),
            ));
        app.dialogs
            .create_room
            .update(screens::dialogs::create_room::Message::Create);
        let request = app
            .dialogs
            .create_room
            .take_outbox()
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Rooms(RoomsCmd::CreateRoom { request, .. }) => Some(request),
                _ => None,
            })
            .expect("the dialog asked the room");
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from("!new:lattice.test"),
        })));
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.create_room.is_open());
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!new:lattice.test")
        );
    }

    #[test]
    fn direct_message_ready_closes_the_start_chat_dialog_and_opens_the_room() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
            "!dm:lattice.test",
            Membership::Joined,
        )]));
        let _ = app.room_list_intent(screens::room_list::Intent::StartChat);
        let _ = app
            .dialogs
            .start_dm
            .update(screens::dialogs::start_dm::Message::Pick(UserId::from(
                "@ann:lattice.test",
            )));
        let _ = app
            .dialogs
            .start_dm
            .update(screens::dialogs::start_dm::Message::Go);
        let lookup = app
            .dialogs
            .start_dm
            .take_outbox()
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Rooms(RoomsCmd::GetUserProfile { request, .. }) => Some(request),
                _ => None,
            })
            .expect("the dialog looked the person up");
        app.dialogs
            .start_dm
            .on_event(&Event::Rooms(RoomsEvt::UserProfile {
                request: lookup,
                user: UserId::from("@ann:lattice.test"),
            }));
        let request = app
            .dialogs
            .start_dm
            .take_outbox()
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Rooms(RoomsCmd::CreateDm { request, .. }) => Some(request),
                _ => None,
            })
            .expect("the dialog asked the direct message");
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::DmReady {
            request,
            room: RoomId::from("!dm:lattice.test"),
            existed: false,
        })));
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.start_dm.is_open());
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!dm:lattice.test")
        );
    }

    #[test]
    fn right_panel_invite_opens_the_invite_dialog() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.right_panel_intent(screens::right_panel::Intent::Invite(RoomId::from(
            "!design:lattice.test",
        )));
        assert_eq!(app.overlay, Some(Overlay::StartDm));
        assert!(app.dialogs.start_dm.is_open());
        assert!(!app.dialogs.start_dm.busy());
    }

    #[test]
    fn invites_sent_close_the_invite_dialog_with_a_toast() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.right_panel_intent(screens::right_panel::Intent::Invite(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app
            .dialogs
            .start_dm
            .update(screens::dialogs::start_dm::Message::QueryChanged(
                "ann".to_owned(),
            ));
        let generation = app.dialogs.start_dm.generation();
        let _ = app
            .dialogs
            .start_dm
            .update(screens::dialogs::start_dm::Message::SearchDue(generation));
        let search = app
            .dialogs
            .start_dm
            .take_outbox()
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Rooms(RoomsCmd::SearchUsers { request, .. }) => Some(request),
                _ => None,
            })
            .expect("the dialog searched the people");
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::UserSearchResults {
            request: search,
            users: vec![UserHit {
                id: UserId::from("@ann:lattice.test"),
                display_name: Some("Ann".to_owned()),
                avatar: None,
            }],
        })));
        let _ = app
            .dialogs
            .start_dm
            .update(screens::dialogs::start_dm::Message::Pick(UserId::from(
                "@ann:lattice.test",
            )));
        let _ = app
            .dialogs
            .start_dm
            .update(screens::dialogs::start_dm::Message::Go);
        let lookup = app
            .dialogs
            .start_dm
            .take_outbox()
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Rooms(RoomsCmd::GetUserProfile { request, .. }) => Some(request),
                _ => None,
            })
            .expect("the dialog looked the person up");
        app.dialogs
            .start_dm
            .on_event(&Event::Rooms(RoomsEvt::UserProfile {
                request: lookup,
                user: UserId::from("@ann:lattice.test"),
            }));
        let invite = app
            .dialogs
            .start_dm
            .take_outbox()
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Rooms(RoomsCmd::InviteUser { request, room, .. }) => {
                    assert_eq!(room, RoomId::from("!design:lattice.test"));
                    Some(request)
                }
                _ => None,
            })
            .expect("the dialog invited the person");
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::ActionDone {
            request: invite,
        })));
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.start_dm.is_open());
    }

    #[test]
    fn right_panel_copy_user_id_confirms_with_a_toast() {
        // The clipboard write is an iced task, so only the toast is observable here.
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let toasts = app.next_toast_id;
        let _ = app.right_panel_intent(screens::right_panel::Intent::CopyUserId(UserId::from(
            "@bob:lattice.test",
        )));
        assert_eq!(app.next_toast_id, toasts + 1, "the copy is confirmed");
        assert_eq!(app.overlay, None, "copying a user ID opens no dialog");
    }

    #[test]
    fn right_panel_verify_starts_the_verification_with_the_user() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.right_panel_intent(screens::right_panel::Intent::Verify(UserId::from(
            "@bob:lattice.test",
        )));
        assert_eq!(app.overlay, Some(Overlay::Verification));
        let outbox = app.verification.take_outbox();
        assert!(
            matches!(
                outbox.as_slice(),
                [Command::Crypto(CryptoCmd::RequestVerification {
                    user: Some(user),
                    ..
                })] if *user == UserId::from("@bob:lattice.test")
            ),
            "{outbox:?}"
        );
    }

    #[test]
    fn joined_room_closes_the_explore_dialog_and_opens_the_room() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let _ = app.room_list_intent(screens::room_list::Intent::ExploreRooms);
        let _ = app
            .dialogs
            .explore_rooms
            .update(screens::dialogs::explore_rooms::Message::Join(
                RoomId::from("!new:lattice.test"),
            ));
        let request = app
            .dialogs
            .explore_rooms
            .take_outbox()
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => Some(request),
                _ => None,
            })
            .expect("the dialog asked the join");
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
            "!new:lattice.test",
            Membership::Joined,
        )]));
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::Joined {
            request,
            room: RoomId::from("!new:lattice.test"),
        })));
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.explore_rooms.is_open());
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!new:lattice.test")
        );
    }

    #[test]
    fn ctrl_k_is_ignored_while_another_overlay_is_open() {
        let mut app = App::new(None);
        app.overlay = Some(Overlay::UserSettings);
        let _ = app.update(Message::OpenQuickSwitcher);
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
        assert!(!app.dialogs.quick_switcher.is_open());
    }

    #[test]
    fn verification_open_opens_the_dialog() {
        let mut app = App::new(None);
        let _ = app.verification_intent(screens::verification::Intent::Open);
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    #[test]
    fn verification_open_does_not_replace_user_settings() {
        let mut app = App::new(None);
        app.overlay = Some(Overlay::UserSettings);
        let _ = app.verification_intent(screens::verification::Intent::Open);
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
    }

    #[test]
    fn verification_close_closes_only_its_own_dialog() {
        let mut app = App::new(None);
        app.overlay = Some(Overlay::Verification);
        let _ = app.verification_intent(screens::verification::Intent::Close);
        assert_eq!(app.overlay, None);

        app.overlay = Some(Overlay::UserSettings);
        let _ = app.verification_intent(screens::verification::Intent::Close);
        assert_eq!(app.overlay, Some(Overlay::UserSettings));
    }

    fn media_ref() -> MediaRef {
        MediaRef {
            uri: lattice_core::api::MxcUri::from("mxc://lattice.test/notes"),
            source_json: "{}".to_owned(),
        }
    }

    /// The save requests among the commands: their request and destination.
    fn save_requests(commands: &[Command]) -> Vec<(RequestId, PathBuf)> {
        commands
            .iter()
            .filter_map(|cmd| match cmd {
                Command::Media(MediaCmd::SaveTo {
                    request,
                    destination,
                    ..
                }) => Some((*request, destination.clone())),
                _ => None,
            })
            .collect()
    }

    /// A picture of the timeline with the full file of `media_ref()`, named `name`.
    fn picture(name: &str) -> Picture {
        Picture {
            forward: None,
            source: media_ref(),
            name: name.to_owned(),
            sender: "Alice".to_owned(),
            timestamp_ms: 0,
            declared: Some((640, 480)),
            blurhash: None,
            preview: None,
        }
    }

    /// A still picture, decoded: one pixel, as the lightbox's decode gives it.
    fn decoded_still() -> lightbox::Decoded {
        let handle = iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
        lightbox::still(handle, (640, 480)).expect("one frame")
    }

    #[test]
    fn opening_a_picture_fetches_the_full_file_and_shows_a_placeholder_until_decoded() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
        assert_eq!(app.overlay, Some(Overlay::Lightbox));

        let commands = sent(&mut endpoint);
        let fetches: Vec<(RequestId, MediaRef, bool)> = commands
            .iter()
            .filter_map(|command| match command {
                Command::Media(MediaCmd::Fetch {
                    request,
                    source,
                    thumbnail,
                }) => Some((*request, source.clone(), thumbnail.is_none())),
                _ => None,
            })
            .collect();
        assert_eq!(fetches.len(), 1, "{commands:?}");
        let (request, source, full) = fetches[0].clone();
        assert_eq!(source, media_ref());
        assert!(full, "the full file is asked, not a thumbnail");

        let lightbox = app.lightbox.as_ref().expect("the lightbox is open");
        assert_eq!(lightbox.request(), request);
        assert_eq!(lightbox.status(), lightbox::Status::Loading);

        // The bytes arrive: the decode runs in a task, so the picture waits for its answer.
        let _ = app.update(Message::Core(Event::Media(MediaEvt::FetchedBytes {
            request,
            bytes: vec![1, 2, 3],
        })));
        assert_eq!(
            app.lightbox.as_ref().map(Lightbox::status),
            Some(lightbox::Status::Loading)
        );

        let _ = app.update(Message::Lightbox(lightbox::Message::Decoded {
            request,
            decoded: Some(decoded_still()),
        }));
        assert_eq!(
            app.lightbox.as_ref().map(Lightbox::status),
            Some(lightbox::Status::Ready)
        );
    }

    #[test]
    fn a_failed_fetch_of_the_lightbox_shows_the_failure() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
        let request = app.lightbox.as_ref().expect("open").request();
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Media,
            request: Some(RequestId::next()),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));
        assert_eq!(
            app.lightbox.as_ref().map(Lightbox::status),
            Some(lightbox::Status::Loading),
            "another request's error is not this picture's"
        );
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Media,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));
        assert_eq!(
            app.lightbox.as_ref().map(Lightbox::status),
            Some(lightbox::Status::Failed)
        );
    }

    #[test]
    fn escape_closes_the_lightbox() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
        assert_eq!(app.overlay, Some(Overlay::Lightbox));
        let _ = app.update(Message::Escape { captured: false });
        assert_eq!(app.overlay, None);
        assert!(app.lightbox.is_none());
    }

    #[test]
    fn close_of_the_lightbox_closes_its_overlay() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
        let _ = app.update(Message::Lightbox(lightbox::Message::Close));
        assert_eq!(app.overlay, None);
        assert!(app.lightbox.is_none());
    }

    #[test]
    fn save_in_the_lightbox_runs_the_save_path_with_the_picture_name() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sink = asked.clone();
        let host = Host {
            save_file: Arc::new(move |title, name| {
                sink.lock().unwrap().push((title, name));
                let none: crate::host::DialogFuture<Option<PathBuf>> = Box::pin(async { None });
                none
            }),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);
        let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
        let _ = app.update(Message::Lightbox(lightbox::Message::Save));
        assert_eq!(
            asked.lock().unwrap().as_slice(),
            [(t!("w6-app-save-media-title"), "photo.png".to_owned())]
        );
    }

    #[test]
    fn a_thread_picture_opens_the_lightbox() {
        let (mut app, mut endpoint) = app_in_thread();
        let _ = sent(&mut endpoint);
        let _ = app.thread_intent(screens::thread::Intent::OpenImage(picture("photo.png")));
        assert_eq!(app.overlay, Some(Overlay::Lightbox));
        let fetched = sent(&mut endpoint).iter().any(|command| {
            matches!(
                command,
                Command::Media(MediaCmd::Fetch {
                    thumbnail: None,
                    ..
                })
            )
        });
        assert!(fetched, "the thread's picture asks for its full file");
    }

    /// A video of the timeline, as the video view gets it.
    fn clip(name: &str) -> VideoClip {
        VideoClip {
            source: MediaRef {
                uri: lattice_core::api::MxcUri::from("mxc://example.org/clip"),
                source_json: "{}".to_owned(),
            },
            name: name.to_owned(),
            sender: "Ada".to_owned(),
            timestamp_ms: 1_700_000_000_000,
        }
    }

    #[test]
    fn opening_a_video_fetches_the_full_file() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
        assert_eq!(app.overlay, Some(Overlay::Video));
        let request = app.video.as_ref().expect("open").request();
        let fetched = sent(&mut endpoint).iter().any(|command| {
            matches!(
                command,
                Command::Media(MediaCmd::Fetch {
                    request: asked,
                    thumbnail: None,
                    ..
                }) if *asked == request
            )
        });
        assert!(fetched, "the video asks for its full file");
    }

    #[test]
    fn a_fetch_answer_for_another_request_is_ignored() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
        let _ = app.update(Message::Core(Event::Media(MediaEvt::Fetched {
            request: RequestId::next(),
            path: PathBuf::from("/clip.webm"),
        })));
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Media,
            request: Some(RequestId::next()),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));
        let video = app.video.as_ref().expect("still open");
        assert!(!video.is_failed());
        assert_eq!(video.status(), None);
    }

    #[test]
    fn fetch_error_shows_failed() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
        let request = app.video.as_ref().expect("open").request();
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Media,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));
        assert!(app.video.as_ref().is_some_and(VideoView::is_failed));
        assert_eq!(app.overlay, Some(Overlay::Video));
    }

    #[test]
    fn close_drops_the_video() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
        let _ = app.update(Message::Video(VideoViewMessage::Close));
        assert!(app.video.is_none());
        assert_eq!(app.overlay, None);

        let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
        let _ = app.update(Message::Escape { captured: false });
        assert!(app.video.is_none());
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn an_opened_player_error_shows_the_failure() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
        let request = app.video.as_ref().expect("open").request();
        let _ = app.update(Message::Core(Event::Media(MediaEvt::Fetched {
            request,
            path: PathBuf::from("/clip.webm"),
        })));
        let video = app.video.as_ref().expect("still open");
        assert!(!video.is_failed(), "the view waits for the player to open");
        let _ = app.update(Message::VideoOpened(
            request,
            Err("video playback is not available in this build".to_owned()),
        ));
        assert!(app.video.as_ref().is_some_and(VideoView::is_failed));
        assert_eq!(app.overlay, Some(Overlay::Video));
    }

    #[test]
    fn an_opened_player_for_a_closed_video_is_dropped() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
        let request = app.video.as_ref().expect("open").request();
        let _ = app.update(Message::Video(VideoViewMessage::Close));
        let _ = app.update(Message::VideoOpened(
            request,
            Err("video playback is not available in this build".to_owned()),
        ));
        assert!(app.video.is_none());
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn cancelled_save_dialog_sends_nothing() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.update(Message::SaveMediaTo(media_ref(), None));
        assert!(save_requests(&sent(&mut endpoint)).is_empty());
    }

    #[test]
    fn chosen_destination_is_saved_and_confirmed_with_a_toast() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let destination = PathBuf::from("notes.pdf");
        let _ = app.update(Message::SaveMediaTo(media_ref(), Some(destination.clone())));
        let requests = save_requests(&sent(&mut endpoint));
        assert_eq!(requests.len(), 1, "one save is asked of the core");
        let (request, asked) = requests[0].clone();
        assert_eq!(asked, destination);

        let toasts = app.next_toast_id;
        let _ = app.update(Message::Core(Event::Media(MediaEvt::Saved {
            request,
            path: destination,
        })));
        assert_eq!(app.next_toast_id, toasts + 1, "the save is confirmed");
    }

    #[test]
    fn failed_save_is_reported_only_for_its_own_request() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.update(Message::SaveMediaTo(
            media_ref(),
            Some(PathBuf::from("notes.pdf")),
        ));
        let (request, _) = save_requests(&sent(&mut endpoint))[0].clone();

        let toasts = app.next_toast_id;
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Media,
            request: Some(RequestId::next()),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));
        assert_eq!(
            app.next_toast_id, toasts,
            "another request's error is not shown here"
        );

        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Media,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));
        assert_eq!(app.next_toast_id, toasts + 1, "the failed save is reported");
    }

    #[test]
    fn recovery_key_save_outcome_is_toasted_and_a_cancel_says_nothing() {
        let mut app = App::new(None);
        let toasts = app.next_toast_id;
        let _ = app.update(Message::RecoveryKeySaved(true));
        assert_eq!(app.next_toast_id, toasts + 1, "the saved key is confirmed");
        let _ = app.update(Message::RecoveryKeySaved(false));
        assert_eq!(app.next_toast_id, toasts + 2, "a failed write is reported");
        let _ = app.update(Message::RecoveryKeyPath(None));
        assert_eq!(
            app.next_toast_id,
            toasts + 2,
            "a cancelled dialog says nothing"
        );
    }

    #[test]
    fn forward_intent_opens_dialog() {
        let mut app = App::new(None);
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
            "!design:lattice.test",
            Membership::Joined,
        )]));
        let message = screens::message_dialogs::MessageRef {
            room: RoomId::from("!from:lattice.test"),
            event: EventId::from("$msg"),
            thread: None,
        };
        let _ = app.room_intent(screens::room::Intent::Forward(message.clone()));
        assert_eq!(app.overlay, Some(Overlay::MessageDialog));
        assert!(app.message_dialogs.is_open());
        assert_eq!(app.message_dialogs.title(), t!("w11-forward-title"));

        // An intent while the dialog is open does not replace it.
        let _ = app.room_intent(screens::room::Intent::ViewSource(message));
        assert_eq!(app.message_dialogs.title(), t!("w11-forward-title"));

        // The dialog closes with the overlay.
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
        assert!(!app.message_dialogs.is_open());
    }

    #[test]
    fn edit_history_intent_opens_dialog() {
        let mut app = App::new(None);
        let message = screens::message_dialogs::MessageRef {
            room: RoomId::from("!from:lattice.test"),
            event: EventId::from("$msg"),
            thread: None,
        };
        let _ = app.room_intent(screens::room::Intent::EditHistory(message.clone()));
        assert_eq!(app.overlay, Some(Overlay::MessageDialog));
        assert!(app.message_dialogs.is_open());
        assert_eq!(app.message_dialogs.title(), t!("w11-edit-history-title"));

        // An intent while the dialog is open does not replace it.
        let _ = app.room_intent(screens::room::Intent::ViewSource(message));
        assert_eq!(app.message_dialogs.title(), t!("w11-edit-history-title"));
    }

    #[test]
    fn thread_reply_actions_open_the_dialogs_once() {
        let mut app = App::new(None);
        let reply = screens::message_dialogs::MessageRef {
            room: RoomId::from("!from:lattice.test"),
            event: EventId::from("$reply"),
            thread: Some(EventId::from("$root")),
        };
        let _ = app.thread_intent(screens::thread::Intent::ViewSource(reply.clone()));
        assert_eq!(app.overlay, Some(Overlay::MessageDialog));
        assert!(app.message_dialogs.is_open());
        assert_eq!(app.message_dialogs.title(), t!("w11-source-title"));

        // Another intent while the dialog is open does not replace it.
        let _ = app.thread_intent(screens::thread::Intent::Report {
            message: reply,
            sender: UserId::from("@alice:lattice.test"),
        });
        assert_eq!(app.message_dialogs.title(), t!("w11-source-title"));
        assert_eq!(app.overlay, Some(Overlay::MessageDialog));
    }

    #[test]
    fn open_thread_asks_for_its_replies_and_shows_the_panel() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
        let _ = app.flush();

        let room = RoomId::from("!design:lattice.test");
        let root = EventId::from("$root");
        assert_eq!(app.thread.key(), Some((&room, &root)));
        assert!(
            app.shell.right_panel_open(),
            "the thread takes the right panel's place"
        );
        assert!(
            sent(&mut endpoint)
                .iter()
                .any(|cmd| matches!(cmd, Command::Timeline(TimelineCmd::PaginateThread { .. })))
        );
    }

    #[test]
    fn open_thread_without_an_open_room_does_nothing() {
        let mut app = App::new(None);
        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
        assert!(app.thread.key().is_none());
    }

    #[test]
    fn switching_rooms_closes_the_open_thread() {
        let mut app = App::new(None);
        app.room
            .open(room_summary("!old:lattice.test", Membership::Joined));
        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
        assert!(app.thread.key().is_some());

        app.room
            .open(room_summary("!new:lattice.test", Membership::Joined));
        let _ = app.flush();
        assert!(app.thread.key().is_none());
    }

    #[test]
    fn close_button_closes_the_thread() {
        let mut app = App::new(None);
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
        let _ = app.update(Message::Thread(screens::thread::Message::Close));
        assert!(app.thread.key().is_none());
    }

    #[test]
    fn signing_out_closes_the_open_thread() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let request = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        })));
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
        assert!(app.thread.key().is_some());

        let _ = app.update(Message::Core(Event::Session(SessionEvt::SoftLogout {
            request: None,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Auth);
        assert!(app.thread.key().is_none());
    }

    #[test]
    fn thread_diff_of_another_thread_is_dropped() {
        let mut app = App::new(None);
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
        let room = RoomId::from("!design:lattice.test");

        let _ = app.update(Message::ThreadDiff(
            room.clone(),
            EventId::from("$other"),
            ListDiff::Reset(vec![message_item("$stray")]),
        ));
        assert!(!format!("{:?}", app.thread).contains("$stray"));

        let _ = app.update(Message::ThreadDiff(
            room,
            EventId::from("$root"),
            ListDiff::Reset(vec![message_item("$reply")]),
        ));
        assert!(format!("{:?}", app.thread).contains("$reply"));
    }

    #[test]
    fn thread_composer_follows_the_open_thread() {
        let mut app = App::new(None);
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
        let _ = app.flush();
        let root = EventId::from("$root");
        assert_eq!(app.thread_composer.thread(), Some(&root));

        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$other")));
        let _ = app.flush();
        let other = EventId::from("$other");
        assert_eq!(app.thread_composer.thread(), Some(&other));
    }

    /// An app with the room open and its thread `$root` open, its draft loads queued. The
    /// commands the app sends are read from the returned endpoint.
    fn app_in_thread() -> (App, lattice_core::api::CoreEndpoint) {
        let (handle, endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.room_intent(screens::room::Intent::OpenThread(EventId::from("$root")));
        let _ = app.flush();
        (app, endpoint)
    }

    /// Answers the thread composer's draft load with a reply draft: "fine", a reply to `$r1`.
    fn answer_thread_reply_draft(app: &mut App, endpoint: &mut lattice_core::api::CoreEndpoint) {
        use lattice_core::api::timeline::{Draft, DraftKind, TimelineCmd, TimelineEvt};
        let request = sent(endpoint)
            .into_iter()
            .find_map(|cmd| match cmd {
                Command::Timeline(TimelineCmd::LoadDraft {
                    request,
                    thread: Some(_),
                    ..
                }) => Some(request),
                _ => None,
            })
            .expect("the thread's draft load");
        let _ = app.update(Message::Core(Event::Timeline(TimelineEvt::Draft {
            request,
            room: RoomId::from("!design:lattice.test"),
            thread: Some(EventId::from("$root")),
            draft: Some(Draft {
                text: "fine".to_owned(),
                html: None,
                kind: DraftKind::Reply(EventId::from("$r1")),
                attachments: Vec::new(),
            }),
        })));
    }

    /// Whether the commands save `text` as the draft of `thread` (`None`: the main timeline).
    fn saves_draft(commands: &[Command], text: &str, thread: Option<&str>) -> bool {
        use lattice_core::api::timeline::TimelineCmd;
        commands.iter().any(|cmd| {
            matches!(
                cmd,
                Command::Timeline(TimelineCmd::SaveDraft {
                    thread: saved_thread,
                    draft: Some(draft),
                    ..
                }) if draft.text == text && saved_thread.as_ref().map(EventId::as_str) == thread
            )
        })
    }

    /// Whether the commands send `body` into the thread as a reply to `reply`.
    fn sent_thread_reply(commands: &[Command], body: &str, reply: &str) -> bool {
        use lattice_core::api::timeline::TimelineCmd;
        commands.iter().any(|cmd| {
            matches!(
                cmd,
                Command::Timeline(TimelineCmd::SendThreadText {
                    body: sent_body,
                    in_reply_to: Some(to),
                    ..
                }) if sent_body == body && to.as_str() == reply
            )
        })
    }

    #[test]
    fn quit_saves_drafts() {
        for close in [false, true] {
            let (mut app, mut endpoint) = app_in_thread();
            app.composer.set_text_unchecked("room draft");
            app.thread_composer.set_text_unchecked("thread draft");
            let _ = sent(&mut endpoint);

            let message = if close {
                Message::WindowEvent(window::Id::unique(), window::Event::CloseRequested)
            } else {
                Message::Host(HostEvent::Quit)
            };
            let _ = app.update(message);
            let commands = sent(&mut endpoint);
            assert!(
                saves_draft(&commands, "room draft", None),
                "close {close}: {commands:?}"
            );
            assert!(
                saves_draft(&commands, "thread draft", Some("$root")),
                "close {close}: {commands:?}"
            );
        }
    }

    /// An app whose host has updates: the status starts Idle.
    fn update_app() -> App {
        let host = Host {
            updates_enabled: true,
            ..Host::default()
        };
        App::with_host(None, host)
    }

    fn offer(version: &str) -> UpdateOffer {
        UpdateOffer {
            version: version.to_owned(),
            notes: None,
        }
    }

    #[test]
    fn update_found_raises_one_toast_per_version() {
        let mut app = update_app();
        let before = app.next_toast_id;
        let found = |version: &str| Message::UpdateChecked {
            manual: false,
            result: Ok(Some(offer(version))),
        };
        let _ = app.update(found("2.0.0"));
        assert_eq!(app.next_toast_id, before + 1);
        let _ = app.update(found("2.0.0"));
        assert_eq!(app.next_toast_id, before + 1);
        let _ = app.update(found("2.0.1"));
        assert_eq!(app.next_toast_id, before + 2);
        assert_eq!(app.update, Some(UpdateStatus::Available(offer("2.0.1"))));
    }

    #[test]
    fn automatic_check_failure_keeps_status() {
        let mut app = update_app();
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Err("offline".to_owned()),
        });
        assert_eq!(app.update, Some(UpdateStatus::Idle));
    }

    #[test]
    fn manual_check_failure_shows_error() {
        let mut app = update_app();
        let _ = app.update(Message::UpdateChecked {
            manual: true,
            result: Err("offline".to_owned()),
        });
        assert_eq!(app.update, Some(UpdateStatus::Failed("offline".to_owned())));
    }

    #[test]
    fn install_ignored_without_matching_offer() {
        let mut app = update_app();
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Ok(Some(offer("2.0.0"))),
        });
        let _ = app.update(Message::InstallUpdate("1.0.0".to_owned()));
        assert_eq!(app.update, Some(UpdateStatus::Available(offer("2.0.0"))));
    }

    #[test]
    fn installed_update_saves_drafts_before_quitting() {
        let (mut app, mut endpoint) = app_in_thread();
        app.composer.set_text_unchecked("room draft");
        let _ = sent(&mut endpoint);
        app.set_update_status(Some(UpdateStatus::Installing));
        let _ = app.update(Message::UpdateInstalled(Ok(())));
        let commands = sent(&mut endpoint);
        assert!(saves_draft(&commands, "room draft", None), "{commands:?}");
    }

    #[test]
    fn failed_install_shows_the_error() {
        let mut app = update_app();
        app.set_update_status(Some(UpdateStatus::Installing));
        let toasts = app.next_toast_id;
        let _ = app.update(Message::UpdateInstalled(Err("disk full".to_owned())));
        assert_eq!(
            app.update,
            Some(UpdateStatus::Failed("disk full".to_owned()))
        );
        // The error toast is one more toast pushed (the shell keeps its queue private).
        assert_eq!(app.next_toast_id, toasts + 1);
    }

    /// Starts an automatic check, which stays in flight: its answer is sent by the test.
    fn start_automatic_check(app: &mut App) {
        let _ = app.check_for_update(false);
        assert!(app.update_in_flight);
    }

    #[test]
    fn check_ignored_while_installing() {
        let mut app = update_app();
        app.set_update_status(Some(UpdateStatus::Installing));
        let _ = app.update(Message::UpdateTick);
        assert!(!app.update_in_flight);
        assert_eq!(app.update, Some(UpdateStatus::Installing));
    }

    #[test]
    fn manual_check_during_automatic_waits_for_it() {
        let mut app = update_app();
        start_automatic_check(&mut app);
        let _ = app.check_for_update(true);
        assert_eq!(app.update, Some(UpdateStatus::Checking));
        assert!(app.update_manual_pending);
        // Still one check in flight: the answer counts as manual.
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Ok(None),
        });
        assert_eq!(app.update, Some(UpdateStatus::UpToDate));
        assert!(!app.update_in_flight);
        assert!(!app.update_manual_pending);
    }

    #[test]
    fn stale_answer_ignored_while_installing() {
        let mut app = update_app();
        app.set_update_status(Some(UpdateStatus::Installing));
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Ok(Some(offer("2.0.0"))),
        });
        assert_eq!(app.update, Some(UpdateStatus::Installing));
    }

    #[test]
    fn second_install_ignored_while_installing() {
        let mut app = update_app();
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Ok(Some(offer("2.0.0"))),
        });
        let _ = app.update(Message::InstallUpdate("2.0.0".to_owned()));
        assert_eq!(app.update, Some(UpdateStatus::Installing));
        let toasts = app.next_toast_id;
        let _ = app.update(Message::InstallUpdate("2.0.0".to_owned()));
        assert_eq!(app.update, Some(UpdateStatus::Installing));
        assert_eq!(app.next_toast_id, toasts, "no notice for a second install");
    }

    #[test]
    fn automatic_no_update_withdraws_offer() {
        let mut app = update_app();
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Ok(Some(offer("2.0.0"))),
        });
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Ok(None),
        });
        assert_eq!(app.update, Some(UpdateStatus::Idle));
        assert_eq!(app.update_offer, None);
    }

    #[test]
    fn install_after_failed_check_uses_last_offer() {
        let mut app = update_app();
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Ok(Some(offer("2.0.0"))),
        });
        let _ = app.update(Message::UpdateChecked {
            manual: true,
            result: Err("offline".to_owned()),
        });
        assert_eq!(app.update, Some(UpdateStatus::Failed("offline".to_owned())));
        let _ = app.update(Message::InstallUpdate("2.0.0".to_owned()));
        assert_eq!(app.update, Some(UpdateStatus::Installing));
    }

    #[test]
    fn install_without_offer_shows_notice() {
        let mut app = update_app();
        let toasts = app.next_toast_id;
        let _ = app.update(Message::InstallUpdate("2.0.0".to_owned()));
        assert_eq!(app.update, Some(UpdateStatus::Idle));
        assert_eq!(app.next_toast_id, toasts + 1);
    }

    #[test]
    fn first_check_runs_once_on_shell() {
        let mut app = update_app();
        let _ = app.enter_shell();
        assert!(app.update_started);
        assert!(app.update_in_flight);
        // Leave the shell and come back: no second check is started by the entry.
        app.update_in_flight = false;
        app.screen = Screen::Auth;
        let _ = app.enter_shell();
        assert!(!app.update_in_flight);
    }

    #[test]
    fn status_reaches_user_settings() {
        let mut app = update_app();
        let _ = app.update(Message::UpdateChecked {
            manual: false,
            result: Ok(Some(offer("2.0.0"))),
        });
        assert_eq!(
            app.user_settings.update_status(),
            Some(&UpdateStatus::Available(offer("2.0.0")))
        );
    }

    #[test]
    fn thread_reply_draft_restores_banner_when_loaded() {
        let (mut app, mut endpoint) = app_in_thread();
        let _ = app.update(Message::ThreadDiff(
            RoomId::from("!design:lattice.test"),
            EventId::from("$root"),
            ListDiff::Reset(vec![message_item("$r1")]),
        ));
        answer_thread_reply_draft(&mut app, &mut endpoint);
        assert!(app.thread_composer.pending_reply().is_none());

        let _ = app.update(Message::ThreadComposer(screens::composer::Message::Send));
        let commands = sent(&mut endpoint);
        assert!(
            sent_thread_reply(&commands, "fine", "$r1"),
            "the restored banner answers $r1: {commands:?}"
        );
    }

    #[test]
    fn thread_reply_draft_waits_for_thread_events() {
        let (mut app, mut endpoint) = app_in_thread();
        answer_thread_reply_draft(&mut app, &mut endpoint);
        assert_eq!(
            app.thread_composer.pending_reply(),
            Some(&EventId::from("$r1")),
            "the reply waits: the thread has no events yet"
        );

        let _ = app.update(Message::ThreadDiff(
            RoomId::from("!design:lattice.test"),
            EventId::from("$root"),
            ListDiff::Reset(vec![message_item("$r1")]),
        ));
        assert!(app.thread_composer.pending_reply().is_none());
        let _ = app.update(Message::ThreadComposer(screens::composer::Message::Send));
        let commands = sent(&mut endpoint);
        assert!(sent_thread_reply(&commands, "fine", "$r1"), "{commands:?}");
    }

    #[test]
    fn thread_save_media_intent_opens_save_dialog() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sink = asked.clone();
        let host = Host {
            save_file: Arc::new(move |title, name| {
                sink.lock().unwrap().push((title, name));
                let none: crate::host::DialogFuture<Option<PathBuf>> = Box::pin(async { None });
                none
            }),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);
        let _ = app.thread_intent(screens::thread::Intent::SaveMedia {
            source: media_ref(),
            name: "notes.pdf".to_owned(),
        });
        assert_eq!(
            asked.lock().unwrap().as_slice(),
            [(t!("w6-app-save-media-title"), "notes.pdf".to_owned())]
        );
    }

    #[test]
    fn thread_jump_choice_runs_the_room_jump() {
        let (mut app, mut endpoint) = app_in_thread();
        let _ = sent(&mut endpoint);
        let _ = app.thread_intent(screens::thread::Intent::JumpByChoice(
            screens::room::jump::Choice::Beginning,
        ));
        let _ = app.flush();
        let room = RoomId::from("!design:lattice.test");
        let jumps = sent(&mut endpoint)
            .into_iter()
            .filter(|command| {
                matches!(
                    command,
                    Command::Timeline(TimelineCmd::FindEventAt { room: target, timestamp_ms: 0, .. })
                        if *target == room
                )
            })
            .count();
        assert_eq!(jumps, 1);
    }

    /// A reply of the open thread: an own open poll with no vote, with two answers.
    fn own_poll_item(id: &str) -> TimelineItem {
        use lattice_core::api::timeline::{Poll, PollAnswer, PollKind, TimelineItemKind};
        let answer = |text: &str| PollAnswer {
            id: text.to_owned(),
            text: text.to_owned(),
            votes: 0,
        };
        let mut item = message_item(id);
        if let TimelineItemKind::Event(event) = &mut item.kind {
            event.is_own = true;
            event.content = TimelineContent::Poll(Poll {
                question: "Lunch?".to_owned(),
                kind: PollKind::Disclosed,
                max_selections: 1,
                answers: vec![answer("pizza"), answer("sushi")],
                total_votes: 0,
                own_votes: Vec::new(),
                ended: false,
                edited: false,
            });
        }
        item
    }

    #[test]
    fn edit_poll_intent_opens_the_edit_dialog_prefilled() {
        let (mut app, mut endpoint) = app_in_thread();
        let _ = sent(&mut endpoint);
        let _ = app
            .thread
            .on_diff(lattice_core::api::ListDiff::Reset(vec![own_poll_item(
                "$poll",
            )]));
        let _ = app.thread_intent(screens::thread::Intent::EditPoll(
            screens::message_dialogs::MessageRef {
                room: RoomId::from("!design:lattice.test"),
                event: EventId::from("$poll"),
                thread: Some(EventId::from("$root")),
            },
        ));
        assert_eq!(app.overlay, Some(Overlay::MessageDialog));
        assert_eq!(app.message_dialogs.title(), t!("w11-poll-edit-title"));
    }

    #[test]
    fn edit_intent_in_thread_puts_the_thread_composer_in_edit_mode() {
        use lattice_core::api::timeline::EventKey;
        let (mut app, mut endpoint) = app_in_thread();
        let _ = sent(&mut endpoint);
        let mut own = message_item("$r1");
        if let lattice_core::api::timeline::TimelineItemKind::Event(event) = &mut own.kind {
            event.is_own = true;
            event.can_edit = true;
        }
        let _ = app
            .thread
            .on_diff(lattice_core::api::ListDiff::Reset(vec![own]));
        let _ = app.thread_intent(screens::thread::Intent::Edit(EventKey::Remote(
            EventId::from("$r1"),
        )));
        assert!(app.thread_composer.is_editing());
        assert!(!app.thread_composer.is_replying());
    }

    #[test]
    fn reply_intent_in_thread_quotes_the_reply_in_thread_composer() {
        use lattice_core::api::timeline::EventKey;
        let (mut app, mut endpoint) = app_in_thread();
        let _ = sent(&mut endpoint);
        let _ = app
            .thread
            .on_diff(lattice_core::api::ListDiff::Reset(vec![message_item(
                "$r1",
            )]));
        let _ = app.thread_intent(screens::thread::Intent::Reply(EventKey::Remote(
            EventId::from("$r1"),
        )));
        assert!(app.thread_composer.is_replying());
        assert!(!app.thread_composer.is_editing());
    }

    #[test]
    fn keys_export_intent_opens_save_dialog() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sink = asked.clone();
        let host = Host {
            save_file: Arc::new(move |title, name| {
                sink.lock().unwrap().push((title, name));
                let none: crate::host::DialogFuture<Option<PathBuf>> = Box::pin(async { None });
                none
            }),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);

        let _ = app.user_settings_intent(screens::user_settings::Intent::SaveKeysFile);

        assert_eq!(
            asked.lock().unwrap().as_slice(),
            [(
                t!("w11-encryption-export-save-title"),
                "element-keys.txt".to_owned()
            )]
        );
    }

    #[test]
    fn keys_import_intent_opens_pick_dialog() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sink = asked.clone();
        let host = Host {
            pick_files: Arc::new(move |title| {
                sink.lock().unwrap().push(title);
                let none: crate::host::DialogFuture<Vec<PathBuf>> = Box::pin(async { Vec::new() });
                none
            }),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);

        let _ = app.user_settings_intent(screens::user_settings::Intent::PickKeysFile);

        assert_eq!(
            asked.lock().unwrap().as_slice(),
            [t!("w11-encryption-import-pick-title")]
        );
    }

    #[test]
    fn quick_switcher_shortcut_opens_overlay() {
        let mut app = App::new(None);
        let _ = app.update(Message::OpenQuickSwitcher);
        assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));
    }

    #[test]
    fn close_overlay_closes_quick_switcher() {
        let mut app = App::new(None);
        let _ = app.update(Message::OpenQuickSwitcher);
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.quick_switcher.is_open());
    }

    #[test]
    fn header_search_opens_search() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::Host(HostEvent::OpenRoom(
            "!design:lattice.test".to_owned(),
        )));
        let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
        assert!(app.search.is_open());
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
    }

    #[test]
    fn ctrl_f_opens_only_with_pref() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::SearchShortcut);
        assert!(!app.search.is_open());

        app.display_prefs.ctrl_f_for_search = true;
        let _ = app.update(Message::SearchShortcut);
        assert!(app.search.is_open());

        app.search.close();
        app.overlay = Some(Overlay::UserSettings);
        let _ = app.update(Message::SearchShortcut);
        assert!(!app.search.is_open());
    }

    #[test]
    fn room_switch_closes_search() {
        let mut app = App::with_host(None, Host::default());
        app.screen = Screen::Shell;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![
            room_summary("!first:lattice.test", Membership::Joined),
            room_summary("!second:lattice.test", Membership::Joined),
        ]));
        let _ = app.update(Message::Host(HostEvent::OpenRoom(
            "!first:lattice.test".to_owned(),
        )));
        let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
        assert!(app.search.is_open());

        let _ = app.update(Message::Host(HostEvent::OpenRoom(
            "!second:lattice.test".to_owned(),
        )));
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!second:lattice.test")
        );
        assert!(!app.search.is_open());
    }

    #[test]
    fn escape_closes_search() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
        assert!(app.search.is_open());
        let _ = app.update(Message::Escape { captured: false });
        assert!(!app.search.is_open());
    }

    #[test]
    fn escape_closes_create_space_form() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::Spaces(screens::spaces::Message::OpenCreateSpace));
        assert!(app.spaces.create_open());
        let _ = app.update(Message::Escape { captured: false });
        assert!(!app.spaces.create_open());
    }

    /// An arrow key press with `modifiers`, as the window reports it.
    fn arrow_press(key: keyboard::key::Named, modifiers: keyboard::Modifiers) -> iced::Event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(key),
            modified_key: Key::Named(key),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn unread_shortcut_maps_alt_shift_arrows() {
        let both = keyboard::Modifiers::ALT | keyboard::Modifiers::SHIFT;
        let map = |event| {
            unread_shortcut(
                event,
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            )
        };

        assert!(matches!(
            map(arrow_press(keyboard::key::Named::ArrowDown, both)),
            Some(Message::UnreadRoom(true))
        ));
        assert!(matches!(
            map(arrow_press(keyboard::key::Named::ArrowUp, both)),
            Some(Message::UnreadRoom(false))
        ));
        // Without Shift, or without Alt, the arrows are left to the room list and the composer.
        assert!(
            map(arrow_press(
                keyboard::key::Named::ArrowDown,
                keyboard::Modifiers::ALT
            ))
            .is_none()
        );
        assert!(
            map(arrow_press(
                keyboard::key::Named::ArrowUp,
                keyboard::Modifiers::SHIFT
            ))
            .is_none()
        );
        assert!(map(arrow_press(keyboard::key::Named::Escape, both)).is_none());
        // Also from the focused composer, which captures the arrows.
        assert!(matches!(
            unread_shortcut(
                arrow_press(keyboard::key::Named::ArrowDown, both),
                iced::event::Status::Captured,
                iced::window::Id::unique(),
            ),
            Some(Message::UnreadRoom(true))
        ));
    }

    #[test]
    fn unread_room_message_opens_the_next_unread_room() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let mut unread = room_summary("!unread:lattice.test", Membership::Joined);
        unread.unread_count = 2;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![
            room_summary("!read:lattice.test", Membership::Joined),
            unread,
        ]));

        let _ = app.update(Message::UnreadRoom(true));
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!unread:lattice.test")
        );
    }

    #[test]
    fn unread_room_message_is_ignored_while_a_dialog_is_open() {
        let mut app = App::new(None);
        app.screen = Screen::Shell;
        let mut unread = room_summary("!unread:lattice.test", Membership::Joined);
        unread.unread_count = 2;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![unread]));
        let _ = app.update(Message::OpenQuickSwitcher);
        assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));

        let _ = app.update(Message::UnreadRoom(true));
        assert!(app.room.current().is_none());
        assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));
    }

    #[test]
    fn notifications_bell_opens_the_page_and_shows_the_panel() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.room.update(screens::room::Message::OpenNotifications);
        let _ = app.flush();

        assert!(
            app.shell.right_panel_open(),
            "the notifications page takes the right panel's place"
        );
        assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
            cmd,
            Command::Rooms(lattice_core::api::rooms::RoomsCmd::ListNotifications { .. })
        )));
    }

    #[test]
    fn room_list_bell_opens_notifications_page() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        assert!(app.room.current().is_none());

        let _ = app.update(Message::RoomList(
            screens::room_list::Message::OpenNotifications,
        ));

        assert_eq!(
            app.right_panel.page(),
            &screens::right_panel::Page::Notifications
        );
        assert!(
            app.shell.right_panel_open(),
            "the panel opens with no room open"
        );
        assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
            cmd,
            Command::Rooms(lattice_core::api::rooms::RoomsCmd::ListNotifications { .. })
        )));

        // An open thread is closed: the page replaces it in the panel.
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.open_thread(EventId::from("$root:lattice.test"));
        assert!(app.thread.key().is_some());
        let _ = app.update(Message::RoomList(
            screens::room_list::Message::OpenNotifications,
        ));
        assert!(app.thread.key().is_none(), "the thread closes");
        assert_eq!(
            app.right_panel.page(),
            &screens::right_panel::Page::Notifications
        );
        assert!(app.shell.right_panel_open());

        // The bell pressed again closes the panel while the page is shown.
        let _ = app.update(Message::RoomList(
            screens::room_list::Message::OpenNotifications,
        ));
        assert!(!app.shell.right_panel_open(), "the bell toggles the panel");
    }

    #[test]
    fn search_index_settings_opens_the_security_section() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::with_host(Some(handle), Host::default());
        app.screen = Screen::Shell;
        app.display_prefs.ctrl_f_for_search = true;
        let _ = sent(&mut endpoint);
        let _ = app.update(Message::SearchShortcut);
        assert!(app.search.is_open());

        let _ = app.update(Message::Search(screens::search::Message::OpenIndexSettings));

        assert!(!app.search.is_open(), "the search closes first");
        assert!(app.user_settings.is_open());
        assert!(
            sent(&mut endpoint).iter().any(|cmd| matches!(
                cmd,
                Command::Rooms(lattice_core::api::rooms::RoomsCmd::GetIgnoredUsers { .. })
            )),
            "the Security section loads its data"
        );
    }

    /// An Escape key press, as the window reports it.
    fn esc_press() -> iced::Event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(keyboard::key::Named::Escape),
            modified_key: Key::Named(keyboard::key::Named::Escape),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        })
    }

    /// A key press of the character `key` with `modifiers`.
    fn char_press(key: &str, modifiers: keyboard::Modifiers) -> iced::Event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character(key.into()),
            modified_key: Key::Character(key.into()),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn ctrl_q_quits() {
        let map = |event| {
            quit_shortcut(
                event,
                iced::event::Status::Captured,
                iced::window::Id::unique(),
            )
        };
        assert!(matches!(
            map(char_press("q", keyboard::Modifiers::COMMAND)),
            Some(Message::Host(HostEvent::Quit))
        ));
        assert!(matches!(
            map(char_press("Q", keyboard::Modifiers::COMMAND)),
            Some(Message::Host(HostEvent::Quit))
        ));
        assert!(map(char_press("q", keyboard::Modifiers::empty())).is_none());
        assert!(map(char_press("w", keyboard::Modifiers::COMMAND)).is_none());
    }

    #[test]
    fn esc_closes_open_dialog() {
        let mut app = App::new(None);
        let _ = app.update(Message::OpenQuickSwitcher);
        let message = escape_shortcut(
            esc_press(),
            iced::event::Status::Ignored,
            iced::window::Id::unique(),
        )
        .expect("Escape maps to a message");
        let _ = app.update(message);
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.quick_switcher.is_open());
    }

    #[test]
    fn esc_without_dialog_does_nothing() {
        let mut app = App::new(None);
        let window = iced::window::Id::unique();
        let message = escape_shortcut(esc_press(), iced::event::Status::Ignored, window);
        assert!(
            matches!(message, Some(Message::Escape { captured: false })),
            "an uncaptured Escape is mapped with captured false"
        );
        let _ = app.update(Message::Escape { captured: false });
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.quick_switcher.is_open());
    }

    #[test]
    fn esc_captured_by_a_widget_is_passed_on_as_captured() {
        let mut app = App::new(None);
        let _ = app.update(Message::OpenQuickSwitcher);
        let message = escape_shortcut(
            esc_press(),
            iced::event::Status::Captured,
            iced::window::Id::unique(),
        );
        assert!(matches!(message, Some(Message::Escape { captured: true })));
        assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));
    }

    #[test]
    fn captured_escape_closes_overlay() {
        let mut app = App::new(None);
        let _ = app.update(Message::OpenQuickSwitcher);
        let _ = app.update(Message::Escape { captured: true });
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.quick_switcher.is_open());
    }

    #[test]
    fn captured_escape_closes_search() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
        assert!(app.search.is_open());
        let _ = app.update(Message::Escape { captured: true });
        assert!(!app.search.is_open());
    }

    #[test]
    fn captured_escape_closes_create_space_form() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::Spaces(screens::spaces::Message::OpenCreateSpace));
        assert!(app.spaces.create_open());
        let _ = app.update(Message::Escape { captured: true });
        assert!(!app.spaces.create_open());
    }

    #[test]
    fn escape_closes_one_level_only() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
        let _ = app.update(Message::OpenQuickSwitcher);
        assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));

        let _ = app.update(Message::Escape { captured: false });
        assert_eq!(app.overlay, None);
        assert!(app.search.is_open(), "the search stays open");

        let _ = app.update(Message::Escape { captured: false });
        assert!(!app.search.is_open());
    }

    #[test]
    fn escape_with_search_open_keeps_the_composer_reply() {
        use lattice_core::api::timeline::TimelineItemKind;
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.flush();
        let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
        assert!(app.search.is_open());
        let TimelineItemKind::Event(event) = message_item("$hello").kind else {
            panic!("an event expected");
        };
        let _ = app.composer.reply_to(&event);
        assert!(app.composer.is_replying());

        let _ = app.update(Message::Escape { captured: false });
        assert!(!app.search.is_open());
        assert!(app.composer.is_replying(), "the reply stays");
    }

    #[test]
    fn escape_cancels_the_composer_reply() {
        use lattice_core::api::timeline::TimelineItemKind;
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.flush();
        let TimelineItemKind::Event(event) = message_item("$hello").kind else {
            panic!("an event expected");
        };
        let _ = app.composer.reply_to(&event);
        assert!(app.composer.is_replying());

        let _ = app.update(Message::Escape { captured: true });
        assert!(app.composer.is_replying(), "a captured Escape is not ours");

        let _ = app.update(Message::Escape { captured: false });
        assert!(!app.composer.is_replying());
    }

    #[test]
    fn escape_cancels_the_thread_composer_reply_first() {
        use lattice_core::api::timeline::TimelineItemKind;
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let _ = app.flush();
        let TimelineItemKind::Event(event) = message_item("$hello").kind else {
            panic!("an event expected");
        };
        let _ = app.composer.reply_to(&event);
        app.thread_composer.set_thread(
            Some(RoomId::from("!design:lattice.test")),
            Some(EventId::from("$root:lattice.test")),
        );
        let _ = app.thread_composer.reply_to(&event);
        assert!(app.thread_composer.is_replying(), "precondition");

        let _ = app.update(Message::Escape { captured: false });
        assert!(
            !app.thread_composer.is_replying(),
            "the thread reply goes first"
        );
        assert!(
            app.composer.is_replying(),
            "the room reply stays for one press"
        );

        let _ = app.update(Message::Escape { captured: false });
        assert!(!app.composer.is_replying());
    }

    #[test]
    fn set_room_avatar_url_intent_sends_the_command() {
        use lattice_core::api::MxcUri;
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let room = RoomId::from("!room:lattice.test");
        let url = MxcUri::from("mxc://lattice.test/avatar");
        let intent = || screens::composer::Intent::SetRoomAvatarUrl {
            room: room.clone(),
            url: url.clone(),
        };
        let _ = app.composer_intent(intent());
        let _ = app.thread_composer_intent(intent());

        let commands = sent(&mut endpoint);
        let sent_urls = commands
            .iter()
            .filter(|cmd| {
                matches!(
                    cmd,
                    Command::Rooms(RoomsCmd::SetRoomAvatarUrl { room: sent_room, url: sent_url, .. })
                        if *sent_room == room && *sent_url == url
                )
            })
            .count();
        assert_eq!(sent_urls, 2, "{commands:?}");
    }

    #[test]
    fn captured_escape_without_anything_open_does_nothing() {
        let mut app = App::new(None);
        let _ = app.update(Message::Escape { captured: true });
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.quick_switcher.is_open());
        assert!(!app.search.is_open());
        assert!(!app.spaces.create_open());
    }

    #[test]
    fn verification_banner_starts_verify_device_flow() {
        let mut app = App::new(None);
        feed_crypto(
            &mut app,
            crypto(DeviceVerification::Unverified, RecoveryStatus::Enabled),
        );
        let _ = app.update(Message::Shell(ShellMessage::BannerAction(
            Banner::VerifySession,
        )));
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    #[test]
    fn members_diff_of_another_room_is_dropped() {
        let mut app = App::new(None);
        let member = Member {
            id: UserId::from("@bob:example.org"),
            display_name: None,
            avatar: None,
            power_level: 0,
            state: lattice_core::api::rooms::MemberState::Joined,
        };
        let _ = app.update(Message::MembersDiff(
            RoomId::from("!other:example.org"),
            ListDiff::Reset(vec![member]),
        ));
        assert!(app.right_panel.members().is_empty());
    }

    #[test]
    fn mime_for_known_and_unknown_extensions() {
        assert_eq!(mime_for(Path::new("a/B.JPG")), "image/jpeg");
        assert_eq!(mime_for(Path::new("notes.pdf")), "application/pdf");
        assert_eq!(mime_for(Path::new("blob")), "application/octet-stream");
    }

    #[test]
    fn room_toggle_intent_toggles_right_panel() {
        let mut app = App::new(None);
        assert!(!app.shell.right_panel_open());
        let _ = app.room_intent(screens::room::Intent::ToggleRightPanel);
        assert!(app.shell.right_panel_open());
        let _ = app.room_intent(screens::room::Intent::ToggleRightPanel);
        assert!(!app.shell.right_panel_open());
    }

    #[test]
    fn ctrl_period_toggles_the_right_panel() {
        let mut app = App::new(None);
        let message = keymap_shortcut(
            char_press(".", keyboard::Modifiers::COMMAND),
            iced::event::Status::Ignored,
        );
        let _ = app.update(message.expect("Ctrl+. maps to a message"));
        assert!(app.shell.right_panel_open());
    }

    #[test]
    fn ctrl_slash_opens_the_keyboard_settings() {
        let message = keymap_shortcut(
            char_press("/", keyboard::Modifiers::COMMAND),
            iced::event::Status::Ignored,
        );
        assert!(matches!(
            message,
            Some(Message::Shell(screens::shell::Message::OpenSettingsAt(
                screens::user_settings::Section::Keyboard
            )))
        ));
    }

    #[test]
    fn ctrl_shift_u_asks_the_composer_for_files() {
        let message = keymap_shortcut(
            char_press(
                "u",
                keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT,
            ),
            iced::event::Status::Ignored,
        );
        assert!(matches!(
            message,
            Some(Message::Composer(screens::composer::Message::PickFiles))
        ));
    }

    #[test]
    fn ctrl_end_jumps_to_the_latest_message_unless_a_widget_took_it() {
        let end = || arrow_press(keyboard::key::Named::End, keyboard::Modifiers::COMMAND);
        assert!(matches!(
            keymap_shortcut(end(), iced::event::Status::Ignored),
            Some(Message::Room(screens::room::Message::JumpToPresent))
        ));
        assert!(keymap_shortcut(end(), iced::event::Status::Captured).is_none());
    }

    #[test]
    fn incoming_request_intent_does_not_open_the_dialog() {
        let mut app = App::new(None);
        let _ = app.verification_intent(screens::verification::Intent::IncomingRequest {
            flow: incoming_flow(),
            from: "@bob:example.org".to_owned(),
        });
        assert_eq!(app.overlay, None);
    }

    /// The flow of the incoming request the tests raise.
    fn incoming_flow() -> lattice_core::api::crypto::VerificationFlow {
        lattice_core::api::crypto::VerificationFlow {
            user: lattice_core::api::UserId::from("@bob:example.org"),
            flow_id: "$incoming".to_owned(),
        }
    }

    #[test]
    fn accepting_an_incoming_request_opens_its_flow() {
        let mut app = App::new(None);
        let _ = app.update(Message::Core(Event::Crypto(
            CryptoEvt::VerificationRequested {
                flow: incoming_flow(),
                we_started: false,
                self_verification: false,
                other_device: None,
            },
        )));
        assert_eq!(app.overlay, None, "the request only raises a toast");
        let _ = app.update(Message::Verification(
            screens::verification::Message::AcceptIncoming(incoming_flow()),
        ));
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    #[test]
    fn close_overlay_dismisses_the_verification_dialog() {
        let mut app = App::new(None);
        app.open_verification(screens::verification::Entry::VerifyDevice);
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn close_overlay_keeps_the_verification_dialog_while_the_key_is_shown() {
        let mut app = App::new(None);
        app.open_verification(screens::verification::Entry::SetUpRecovery);
        let _ = app.update(Message::CloseOverlay);
        assert_eq!(app.overlay, Some(Overlay::Verification));
    }

    #[tokio::test]
    async fn early_events_are_not_lost() {
        let (handle, endpoint) = CoreHandle::channel();
        let app = App::new(Some(handle.clone()));
        // Sent after the app subscribed, before any stream exists.
        let request = RequestId::next();
        let _ = endpoint
            .events
            .send(Event::Session(SessionEvt::Pong { request }));

        let mut stream = Box::pin(core_events(handle, app.early_events.clone()));
        let next = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(matches!(next, Some(Message::Core(_))), "got {next:?}");
    }

    /// The unread reports a test host received, in order.
    type UnreadReports = Arc<Mutex<Vec<(u32, bool)>>>;

    /// A host whose unread reports are collected in the returned list.
    fn host_with_unread() -> (Host, UnreadReports) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let host = Host {
            on_unread: Arc::new(move |count, highlight| {
                sink.lock().unwrap().push((count, highlight));
            }),
            ..Host::default()
        };
        (host, seen)
    }

    fn room_with_unread(
        id: &str,
        membership: Membership,
        unread: u64,
        highlights: u64,
    ) -> RoomSummary {
        RoomSummary {
            unread_count: unread,
            highlight_count: highlights,
            ..room_summary(id, membership)
        }
    }

    #[test]
    fn unread_state_counts_joined_rooms_only() {
        let rooms = [
            room_with_unread("!a:x", Membership::Joined, 3, 0),
            room_with_unread("!b:x", Membership::Joined, 2, 1),
            room_with_unread("!c:x", Membership::Invited, 9, 4),
        ];
        assert_eq!(unread_state(&rooms), (5, true));
        assert_eq!(unread_state(&[]), (0, false));
    }

    #[test]
    fn unread_is_reported_only_when_it_changes() {
        let (host, seen) = host_with_unread();
        let mut app = App::with_host(None, host);
        let joined = vec![room_with_unread("!a:x", Membership::Joined, 1, 0)];
        let _ = app.update(Message::RoomListDiff(ListDiff::Reset(joined.clone())));
        let _ = app.update(Message::RoomListDiff(ListDiff::Reset(joined)));
        assert_eq!(*seen.lock().unwrap(), vec![(1, false)]);

        let highlighted = vec![room_with_unread("!a:x", Membership::Joined, 1, 2)];
        let _ = app.update(Message::RoomListDiff(ListDiff::Reset(highlighted)));
        assert_eq!(*seen.lock().unwrap(), vec![(1, false), (1, true)]);
    }

    #[test]
    fn toggle_window_hides_then_shows() {
        let mut app = App::new(None);
        assert!(app.window_visible);
        let _ = app.update(Message::Host(HostEvent::ToggleWindow));
        assert!(!app.window_visible);
        let _ = app.update(Message::Host(HostEvent::ToggleWindow));
        assert!(app.window_visible);
    }

    #[test]
    fn start_hidden_starts_with_the_window_hidden() {
        let mut host = Host::default();
        host.window.start_hidden = true;
        let app = App::with_host(None, host);
        assert!(!app.window_visible);
    }

    #[test]
    fn close_request_hides_the_window_when_closing_to_tray() {
        let host = Host {
            close_to_tray: true,
            ..Host::default()
        };
        let mut app = App::with_host(None, host);
        let id = window::Id::unique();
        let _ = app.update(Message::WindowEvent(id, window::Event::CloseRequested));
        assert!(!app.window_visible);
    }

    #[test]
    fn tray_setting_change_updates_close_to_tray() {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&shown);
        let host = Host {
            tray_supported: true,
            set_tray_visible: Arc::new(move |on| {
                sink.lock().unwrap_or_else(PoisonError::into_inner).push(on)
            }),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);
        assert!(!app.host.close_to_tray);

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: MINIMISE_TO_TRAY.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(true)),
        })));

        assert!(app.host.close_to_tray);
        assert_eq!(
            *shown.lock().unwrap_or_else(PoisonError::into_inner),
            [true]
        );

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: MINIMISE_TO_TRAY.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(false)),
        })));
        assert!(!app.host.close_to_tray);
    }

    #[test]
    fn spell_setting_change_configures_the_host() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&calls);
        let host = Host {
            configure_spell_check: Arc::new(move |on, languages| {
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((on, languages))
            }),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: SPELL_CHECK.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(false)),
        })));
        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: SPELL_CHECK_LANGUAGES.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(["fr_FR", "en_US"])),
        })));

        assert_eq!(
            *calls.lock().unwrap_or_else(PoisonError::into_inner),
            [
                (false, None),
                (false, Some(vec!["fr_FR".to_owned(), "en_US".to_owned()])),
            ]
        );
    }

    #[test]
    fn languages_change_keeps_the_stored_switch() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&calls);
        let host = Host {
            configure_spell_check: Arc::new(move |on, languages| {
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((on, languages))
            }),
            spell_check_init: (false, None),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);

        let _ = app.update(Message::Core(Event::Settings(SettingsEvt::Changed {
            key: SPELL_CHECK_LANGUAGES.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(["fr_FR"])),
        })));

        assert_eq!(
            *calls.lock().unwrap_or_else(PoisonError::into_inner),
            [(false, Some(vec!["fr_FR".to_owned()]))]
        );
    }

    #[test]
    fn spell_check_ready_rechecks_the_composers() {
        let loaded = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&loaded);
        let host = Host {
            spell_check: Arc::new(move |text: &str| {
                if !flag.load(std::sync::atomic::Ordering::SeqCst) {
                    return Vec::new();
                }
                text.find("teh").map(|at| at..at + 3).into_iter().collect()
            }),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);
        app.composer.set_text_unchecked("teh cat");
        app.thread_composer.set_text_unchecked("teh");
        assert!(app.composer.spelled_ranges().is_empty());

        loaded.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = app.update(Message::Host(HostEvent::SpellCheckReady));

        assert_eq!(app.composer.spelled_ranges(), vec![0..3]);
        assert_eq!(app.thread_composer.spelled_ranges(), vec![0..3]);
    }

    #[test]
    fn maximising_keeps_the_normal_size_and_position() {
        let mut app = App::new(None);
        let id = window::Id::unique();
        let _ = app.update(Message::WindowEvent(
            id,
            window::Event::Moved(iced::Point::new(40.0, 30.0)),
        ));
        let _ = app.update(Message::WindowResized(iced::Size::new(900.0, 700.0), false));
        let _ = app.update(Message::WindowResized(
            iced::Size::new(1920.0, 1080.0),
            true,
        ));
        let _ = app.update(Message::WindowEvent(
            id,
            window::Event::Moved(iced::Point::new(0.0, 0.0)),
        ));
        let _ = app.update(Message::WindowResized(iced::Size::new(0.0, 0.0), false));
        let geometry = app.window_geometry;
        assert_eq!((geometry.width, geometry.height), (900, 700));
        assert_eq!((geometry.x, geometry.y), (Some(40), Some(30)));
        assert!(geometry.maximised);
    }

    #[test]
    fn settings_dialog_size_follows_the_window() {
        // 1920x1080: the width is capped at 980, the body is 80% less the chrome.
        let full = settings_dialog_size(Size::new(1920.0, 1080.0));
        assert_eq!(full.width, SETTINGS_WIDTH);
        assert_eq!(full.height, 1080.0 * 0.8 - SETTINGS_CHROME_HEIGHT);

        // 960x600: the width is 90% of the window, the body is floored.
        let small = settings_dialog_size(Size::new(960.0, 600.0));
        assert_eq!(small.width, 864.0);
        assert_eq!(small.height, SETTINGS_MIN_BODY_HEIGHT);

        // A window just wide enough for the cap keeps the cap.
        assert_eq!(
            settings_dialog_size(Size::new(1200.0, 1000.0)).width,
            SETTINGS_WIDTH
        );
    }

    #[test]
    fn resize_while_maximised_updates_the_window_size() {
        let mut app = App::new(None);
        let _ = app.update(Message::WindowResized(
            iced::Size::new(1920.0, 1080.0),
            true,
        ));
        assert_eq!(app.window_size, iced::Size::new(1920.0, 1080.0));
        let _ = app.update(Message::WindowResized(iced::Size::new(0.0, 0.0), true));
        assert_eq!(app.window_size, iced::Size::new(1920.0, 1080.0));
    }

    #[test]
    fn clipboard_image_encodes_to_png() {
        let image = ClipboardImage {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 255],
        };
        let png = encode_png(image).expect("a PNG of a valid image");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn clipboard_image_with_the_wrong_size_is_refused() {
        let image = ClipboardImage {
            width: 2,
            height: 2,
            rgba: vec![0; 4],
        };
        assert_eq!(encode_png(image), None);
    }

    #[tokio::test]
    async fn host_events_reach_the_stream_once() {
        let (tx, rx) = mpsc::unbounded_channel();
        let host = Host {
            events: Mutex::new(Some(rx)),
            ..Host::default()
        };
        let app = App::with_host(None, host);
        tx.send(HostEvent::ShowWindow).unwrap();

        let mut stream = Box::pin(host_sub(&HostSource(app.host_events.clone())));
        let next = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
        assert!(
            matches!(next, Some(Message::Host(HostEvent::ShowWindow))),
            "got {next:?}"
        );
        assert!(app.host_events.lock().unwrap().is_none());
    }

    /// The desktop notifications a test host received, in order.
    type NotificationReports = Arc<Mutex<Vec<HostNotification>>>;

    /// A host whose desktop notifications are collected in the returned list.
    fn host_with_notifications() -> (Host, NotificationReports) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let host = Host {
            on_notification: Arc::new(move |notification| {
                sink.lock().unwrap().push(notification);
            }),
            ..Host::default()
        };
        (host, seen)
    }

    /// An app on the shell whose room list holds `room`, with nothing open.
    fn shell_with_room(host: Host, room: &str) -> App {
        let mut app = App::with_host(None, host);
        app.screen = Screen::Shell;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
            room,
            Membership::Joined,
        )]));
        app
    }

    /// A core event saying a message of `room` should notify.
    fn notification_event(room: &str, noisy: bool) -> Event {
        Event::Rooms(RoomsEvt::Notification(NotificationItem {
            room: RoomId::from(room),
            room_name: "Design".to_owned(),
            event: EventId::from("$event:lattice.test"),
            sender_name: "Alice".to_owned(),
            body: "hi".to_owned(),
            is_dm: false,
            is_noisy: noisy,
            is_highlight: false,
        }))
    }

    #[test]
    fn notification_is_skipped_while_the_window_is_focused_on_its_room() {
        let (host, reports) = host_with_notifications();
        let mut app = shell_with_room(host, "!design:lattice.test");
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let id = window::Id::unique();
        let _ = app.update(Message::WindowEvent(id, window::Event::Focused));
        let _ = app.update(Message::Core(notification_event(
            "!design:lattice.test",
            true,
        )));
        assert!(reports.lock().unwrap().is_empty());
    }

    #[test]
    fn notification_is_shown_when_unfocused_or_in_another_room() {
        let (host, reports) = host_with_notifications();
        let mut app = shell_with_room(host, "!design:lattice.test");
        // The features are read (none on): until then the names are hidden.
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        }));
        app.room
            .open(room_summary("!design:lattice.test", Membership::Joined));
        let id = window::Id::unique();
        // Not focused yet: the open room's message is shown.
        let _ = app.update(Message::Core(notification_event(
            "!design:lattice.test",
            true,
        )));
        let _ = app.update(Message::WindowEvent(id, window::Event::Focused));
        // Focused, but the message is in another room.
        let _ = app.update(Message::Core(notification_event(
            "!other:lattice.test",
            false,
        )));
        let _ = app.update(Message::WindowEvent(id, window::Event::Unfocused));
        // Unfocused again, back in the open room.
        let _ = app.update(Message::Core(notification_event(
            "!design:lattice.test",
            true,
        )));

        let reports = reports.lock().unwrap();
        assert_eq!(reports.len(), 3);
        assert_eq!(reports[0].room_id, "!design:lattice.test");
        assert_eq!(reports[0].room_name, "Design");
        assert_eq!(reports[0].sender_name, "Alice");
        assert_eq!(reports[0].body, "hi");
        assert!(!reports[0].silent);
        assert_eq!(reports[1].room_id, "!other:lattice.test");
        assert!(reports[1].silent, "a non-noisy event is silent");
    }

    #[test]
    fn streamer_flag_follows_the_features_through_flush() {
        let features = |enabled: Vec<FeatureId>| {
            Event::Extras(ExtrasEvt::Features {
                request: None,
                enabled,
            })
        };
        let mut app = App::with_host(None, Host::default());
        // Unknown until the features are read: the names stay hidden.
        let _ = app.flush();
        assert!(
            avatar::streamer_mode(),
            "hidden while the features are unknown"
        );
        app.extras.on_event(&features(Vec::new()));
        let _ = app.flush();
        assert!(!avatar::streamer_mode(), "off once the features say so");
        app.extras
            .on_event(&features(vec![FeatureId::StreamerMode]));
        let _ = app.flush();
        assert!(avatar::streamer_mode(), "on with the feature");
        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: None,
        })));
        assert!(avatar::streamer_mode(), "unknown again after logout");
        app.extras.on_event(&features(Vec::new()));
        let _ = app.flush();
        assert!(!avatar::streamer_mode());
    }

    #[test]
    fn streamer_mode_masks_the_desktop_notification_only_while_on() {
        let (host, reports) = host_with_notifications();
        let mut app = shell_with_room(host, "!design:lattice.test");
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::StreamerMode],
        }));
        let _ = app.update(Message::Core(notification_event(
            "!design:lattice.test",
            true,
        )));
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        }));
        let _ = app.update(Message::Core(notification_event(
            "!design:lattice.test",
            true,
        )));

        let reports = reports.lock().unwrap();
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].room_id, "!design:lattice.test");
        assert_eq!(reports[0].room_name, streamer::MASK);
        assert_eq!(reports[0].sender_name, streamer::MASK);
        assert_ne!(reports[0].body, "hi", "the body is replaced");
        assert_eq!(reports[1].room_name, "Design");
        assert_eq!(reports[1].sender_name, "Alice");
        assert_eq!(reports[1].body, "hi");
    }

    #[test]
    fn open_room_event_opens_the_room() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::Host(HostEvent::OpenRoom(
            "!design:lattice.test".to_owned(),
        )));
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
    }

    #[test]
    fn app_room_permalink_opens_room() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.room_intent(screens::room::Intent::OpenPermalink(
            "https://matrix.to/#/!design:lattice.test".to_owned(),
        ));
        let _ = app.flush();
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
    }

    #[test]
    fn app_user_permalink_opens_member_page() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        assert!(!app.shell.right_panel_open());
        let _ = app.room_intent(screens::room::Intent::OpenPermalink(
            "https://matrix.to/#/@alice:lattice.test".to_owned(),
        ));
        assert!(app.shell.right_panel_open());
    }

    /// The preview of `room` the core gives for an alias, with `membership` (`None`: not in it).
    fn room_preview(room: &str, membership: Option<Membership>) -> RoomPreviewInfo {
        RoomPreviewInfo {
            room: RoomId::from(room),
            name: Some("Design review".to_owned()),
            topic: None,
            alias: Some("#design:lattice.test".to_owned()),
            avatar: None,
            member_count: Some(3),
            membership,
            can_join: true,
            can_knock: false,
        }
    }

    /// The request of the alias preview the app is waiting for.
    fn pending_alias_request(app: &App) -> RequestId {
        match app.pending_alias.as_ref() {
            Some((request, _, _)) => *request,
            None => panic!("no alias preview is waiting"),
        }
    }

    #[test]
    fn alias_permalink_asks_preview() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test");
        let asked = sent(&mut endpoint);
        let [
            Command::Rooms(RoomsCmd::GetRoomPreview {
                request,
                target,
                via,
            }),
        ] = asked.as_slice()
        else {
            panic!("one preview is asked, got {asked:?}");
        };
        assert_eq!(target, "#design:lattice.test");
        assert!(via.is_empty());
        assert_eq!(
            app.pending_alias,
            Some((*request, "#design:lattice.test".to_owned(), Vec::new()))
        );
    }

    #[test]
    fn alias_permalink_asks_preview_through_its_via() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let _ = sent(&mut endpoint);
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
        let asked = sent(&mut endpoint);
        let [Command::Rooms(RoomsCmd::GetRoomPreview { target, via, .. })] = asked.as_slice()
        else {
            panic!("one preview is asked, got {asked:?}");
        };
        assert_eq!(target, "#design:lattice.test");
        assert_eq!(via, &vec!["lattice.test".to_owned()]);
        assert_eq!(
            app.pending_alias.as_ref().map(|(_, _, via)| via.clone()),
            Some(vec!["lattice.test".to_owned()])
        );
    }

    /// The request of the alias lookup the core was asked for, among `commands`.
    fn alias_lookup_request(commands: &[Command]) -> RequestId {
        commands
            .iter()
            .find_map(|command| match command {
                Command::Rooms(RoomsCmd::GetAliases { request, .. }) => Some(*request),
                _ => None,
            })
            .expect("an alias lookup is asked")
    }

    /// The answer of the core to an alias lookup: `canonical` is the room's alias.
    fn aliases_answer(request: RequestId, canonical: Option<&str>) -> Event {
        Event::Rooms(RoomsEvt::Aliases {
            request,
            aliases: lattice_core::api::rooms::RoomAliases {
                room: RoomId::from("!design:lattice.test"),
                canonical: canonical.map(str::to_owned),
                published: Vec::new(),
                local: Vec::new(),
            },
        })
    }

    /// A shell with a core and the design room in the room list.
    fn shell_with_core() -> (App, lattice_core::api::CoreEndpoint) {
        let (handle, endpoint) = CoreHandle::channel();
        let mut app = App::with_host(Some(handle), Host::default());
        app.screen = Screen::Shell;
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
            "!design:lattice.test",
            Membership::Joined,
        )]));
        (app, endpoint)
    }

    #[test]
    fn share_room_opens_the_dialog_and_asks_the_alias() {
        let (mut app, mut endpoint) = shell_with_core();
        let _ = app.right_panel_intent(screens::right_panel::Intent::ShareRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.flush();
        assert_eq!(app.overlay, Some(Overlay::ShareRoom));
        assert!(app.dialogs.share_room.is_open());
        let _ = alias_lookup_request(&sent(&mut endpoint));
    }

    #[test]
    fn share_room_copy_writes_the_alias_link_and_says_copied() {
        let (mut app, mut endpoint) = shell_with_core();
        let _ = app.right_panel_intent(screens::right_panel::Intent::ShareRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.flush();
        let request = alias_lookup_request(&sent(&mut endpoint));
        let _ = app.update(Message::Core(aliases_answer(
            request,
            Some("#design:lattice.test"),
        )));
        assert_eq!(
            app.dialogs.share_room.link(),
            Some("https://matrix.to/#/#design:lattice.test")
        );

        let _ = app.update(Message::Dialogs(screens::dialogs::Message::ShareRoom(
            screens::dialogs::share_room::Message::Copy,
        )));
        assert!(app.dialogs.share_room.copied());
        assert_eq!(
            app.overlay,
            Some(Overlay::ShareRoom),
            "the dialog stays open"
        );
    }

    #[test]
    fn share_room_close_closes_the_overlay() {
        let (mut app, _endpoint) = shell_with_core();
        let _ = app.right_panel_intent(screens::right_panel::Intent::ShareRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.update(Message::Dialogs(screens::dialogs::Message::ShareRoom(
            screens::dialogs::share_room::Message::Close,
        )));
        let _ = app.flush();
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.share_room.is_open());
    }

    #[test]
    fn report_room_from_the_right_panel_opens_the_room_dialog() {
        let (mut app, _endpoint) = shell_with_core();
        let _ = app.right_panel_intent(screens::right_panel::Intent::ReportRoom(RoomId::from(
            "!design:lattice.test",
        )));
        assert_eq!(app.overlay, Some(Overlay::MessageDialog));
        assert!(app.message_dialogs.is_open());
        assert_eq!(app.message_dialogs.title(), t!("w11-report-room-title"));
    }

    #[test]
    fn report_room_from_the_room_list_opens_the_room_dialog() {
        let (mut app, _endpoint) = shell_with_core();
        let _ = app.room_list_intent(screens::room_list::Intent::ReportRoom(RoomId::from(
            "!design:lattice.test",
        )));
        assert_eq!(app.overlay, Some(Overlay::MessageDialog));
        assert_eq!(app.message_dialogs.title(), t!("w11-report-room-title"));
    }

    #[test]
    fn report_user_from_the_member_panel_opens_the_user_dialog() {
        let (mut app, _endpoint) = shell_with_core();
        let _ = app.right_panel_intent(screens::right_panel::Intent::ReportUser(UserId::from(
            "@alina:lattice.test",
        )));
        assert_eq!(app.overlay, Some(Overlay::MessageDialog));
        assert_eq!(app.message_dialogs.title(), t!("w11-report-user-title"));
    }

    #[test]
    fn report_intent_is_ignored_while_another_overlay_is_open() {
        let (mut app, _endpoint) = shell_with_core();
        let _ = app.right_panel_intent(screens::right_panel::Intent::ShareRoom(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.right_panel_intent(screens::right_panel::Intent::ReportUser(UserId::from(
            "@alina:lattice.test",
        )));
        assert_eq!(app.overlay, Some(Overlay::ShareRoom));
        assert!(!app.message_dialogs.is_open());
    }

    #[test]
    fn submit_debug_logs_replaces_settings_with_the_dialog() {
        let mut app = App::with_host(
            None,
            Host {
                rageshake_enabled: true,
                ..Host::default()
            },
        );
        app.open_intent(screens::shell::Intent::OpenUserSettings);

        let _ = app.update(Message::UserSettings(
            screens::user_settings::Message::Help(
                screens::user_settings::help::Message::SubmitDebugLogs,
            ),
        ));

        assert_eq!(app.overlay, Some(Overlay::Rageshake));
        assert!(app.dialogs.rageshake.is_open());
        assert!(!app.user_settings.is_open());
    }

    #[test]
    fn feedback_opens_issue_tracker() {
        let (mut app, mut endpoint) = shell_with_core();
        app.open_intent(screens::shell::Intent::OpenFeedback);
        assert_eq!(app.overlay, Some(Overlay::Feedback));

        let _ = app.update(Message::Dialogs(screens::dialogs::Message::Feedback(
            screens::dialogs::feedback::Message::OpenIssueTracker,
        )));

        let opened: Vec<String> = sent(&mut endpoint)
            .into_iter()
            .filter_map(|command| match command {
                lattice_core::api::Command::Session(lattice_core::api::SessionCmd::OpenUrl {
                    url,
                }) => Some(url),
                _ => None,
            })
            .collect();
        assert_eq!(opened, vec![format!("{}/issues", brand::APP_URL)]);
        assert_eq!(
            app.overlay,
            Some(Overlay::Feedback),
            "the dialog stays open"
        );
    }

    #[test]
    fn feedback_escape_closes() {
        let mut app = App::with_host(None, Host::default());
        app.open_intent(screens::shell::Intent::OpenFeedback);
        assert_eq!(app.overlay, Some(Overlay::Feedback));

        let _ = app.update(Message::Escape { captured: false });

        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.feedback.is_open());
    }

    #[test]
    fn feedback_ignored_while_other_overlay_open() {
        let mut app = App::with_host(None, Host::default());
        app.open_intent(screens::shell::Intent::OpenUserSettings);

        app.open_intent(screens::shell::Intent::OpenFeedback);

        assert_eq!(app.overlay, Some(Overlay::UserSettings));
        assert!(!app.dialogs.feedback.is_open());
    }

    #[test]
    fn user_menu_sign_out_opens_dialog() {
        let mut app = App::with_host(None, Host::default());

        let _ = app.update(Message::Shell(screens::shell::Message::OpenSignOut));

        assert_eq!(app.overlay, Some(Overlay::SignOut));
        assert!(app.dialogs.sign_out.is_open());
    }

    #[test]
    fn sign_out_sends_logout_and_ends_on_the_answer() {
        let (mut app, mut endpoint) = shell_with_core();
        app.open_intent(screens::shell::Intent::OpenSignOut);
        let _ = app.update(Message::Dialogs(screens::dialogs::Message::SignOut(
            screens::dialogs::sign_out::Message::SignOut,
        )));
        let requests: Vec<RequestId> = sent(&mut endpoint)
            .into_iter()
            .filter_map(|command| match command {
                Command::Session(SessionCmd::Logout { request }) => Some(request),
                _ => None,
            })
            .collect();
        let [request] = requests.as_slice() else {
            panic!("one logout, got {requests:?}");
        };
        assert!(app.dialogs.sign_out.busy());

        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: Some(*request),
        })));

        assert_eq!(app.overlay, None, "the session is gone: the dialog closes");
    }

    #[test]
    fn sign_out_busy_survives_escape_and_close() {
        let (mut app, _endpoint) = shell_with_core();
        app.open_intent(screens::shell::Intent::OpenSignOut);
        let _ = app.update(Message::Dialogs(screens::dialogs::Message::SignOut(
            screens::dialogs::sign_out::Message::SignOut,
        )));

        let _ = app.update(Message::Escape { captured: false });
        let _ = app.update(Message::CloseOverlay);

        assert_eq!(app.overlay, Some(Overlay::SignOut), "still open while busy");
        assert!(app.dialogs.sign_out.busy());
    }

    #[test]
    fn sign_out_core_stopped_gives_the_buttons_back() {
        let (mut app, _endpoint) = shell_with_core();
        app.open_intent(screens::shell::Intent::OpenSignOut);
        let _ = app.update(Message::Dialogs(screens::dialogs::Message::SignOut(
            screens::dialogs::sign_out::Message::SignOut,
        )));

        let _ = app.update(Message::CoreStopped);

        assert_eq!(app.overlay, Some(Overlay::SignOut));
        assert!(!app.dialogs.sign_out.busy(), "the buttons are back");
    }

    #[test]
    fn setup_backup_opens_encryption_settings() {
        let (mut app, mut endpoint) = shell_with_core();
        app.open_intent(screens::shell::Intent::OpenSignOut);

        let _ = app.update(Message::Dialogs(screens::dialogs::Message::SignOut(
            screens::dialogs::sign_out::Message::SetUpBackup,
        )));

        assert_eq!(app.overlay, Some(Overlay::UserSettings));
        assert!(app.user_settings.is_open());
        assert!(
            sent(&mut endpoint)
                .iter()
                .any(|command| matches!(command, Command::Settings(SettingsCmd::Get { .. }))),
            "the Encryption tab reads its settings"
        );
    }

    #[test]
    fn home_greeting_follows_profile_and_logout() {
        let mut app = App::with_host(None, Host::default());
        assert_eq!(app.room.greeting(), "Welcome to Lattice");
        // The features are read (none on): the names are shown, not hidden as unknown.
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        }));

        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request: RequestId::next(),
            account: account(),
        })));
        assert_eq!(app.room.greeting(), "Welcome alice");

        let _ = app.update(Message::Core(Event::Session(SessionEvt::OwnProfile {
            request: RequestId::next(),
            display_name: Some("Alice Martin".to_owned()),
            avatar: None,
        })));
        assert_eq!(app.room.greeting(), "Welcome Alice Martin");

        let _ = app.update(Message::Core(Event::Session(SessionEvt::OwnProfile {
            request: RequestId::next(),
            display_name: Some("Alicia".to_owned()),
            avatar: None,
        })));
        assert_eq!(app.room.greeting(), "Welcome Alicia");

        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedOut {
            request: None,
        })));
        assert_eq!(app.room.greeting(), "Welcome to Lattice");

        let _ = app.update(Message::Core(Event::Session(SessionEvt::LoggedIn {
            request: RequestId::next(),
            account: account(),
        })));
        let _ = app.update(Message::Core(Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        })));
        assert_eq!(
            app.room.greeting(),
            "Welcome alice",
            "the name of the last account does not outlive its logout"
        );
    }

    #[test]
    fn feedback_debug_logs_opens_rageshake() {
        let mut app = App::with_host(
            None,
            Host {
                rageshake_enabled: true,
                ..Host::default()
            },
        );
        app.open_intent(screens::shell::Intent::OpenFeedback);

        let _ = app.update(Message::Dialogs(screens::dialogs::Message::Feedback(
            screens::dialogs::feedback::Message::SendDebugLogs,
        )));

        assert_eq!(app.overlay, Some(Overlay::Rageshake));
        assert!(app.dialogs.rageshake.is_open());
        assert!(!app.dialogs.feedback.is_open());
    }

    #[test]
    fn rageshake_send_uploads_with_ids() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let sink = sent.clone();
        let host = Host {
            submit_rageshake: Arc::new(move |report| {
                sink.lock().unwrap().push(report);
                let ok: crate::host::DialogFuture<Result<(), String>> = Box::pin(async { Ok(()) });
                ok
            }),
            ..Host::default()
        };
        let mut app = App::with_host(None, host);
        app.own_user = Some(UserId::from("@alice:lattice.test"));
        app.own_device = Some(DeviceId::from("ALICEDEVICE"));
        let _ = app.open_dialog(Overlay::Rageshake, |dialogs| {
            dialogs.rageshake.open();
            Task::none()
        });

        let _ = app.update(Message::Dialogs(screens::dialogs::Message::Rageshake(
            screens::dialogs::rageshake::Message::NotesChanged("the sync stopped".to_owned()),
        )));
        let _ = app.update(Message::Dialogs(screens::dialogs::Message::Rageshake(
            screens::dialogs::rageshake::Message::Send,
        )));

        {
            let reports = sent.lock().unwrap();
            assert_eq!(reports.len(), 1, "one upload");
            assert_eq!(reports[0].text, "the sync stopped");
            assert_eq!(reports[0].user_id.as_deref(), Some("@alice:lattice.test"));
            assert_eq!(reports[0].device_id.as_deref(), Some("ALICEDEVICE"));
        }
        assert!(
            app.dialogs.rageshake.take_request().is_none(),
            "the request is taken once"
        );
        assert_eq!(
            app.dialogs.rageshake.phase(),
            &screens::dialogs::rageshake::Phase::Sending
        );

        let ticket = app.dialogs.rageshake.ticket();
        let _ = app.update(Message::RageshakeSent(ticket, Ok(())));

        assert_eq!(
            app.dialogs.rageshake.phase(),
            &screens::dialogs::rageshake::Phase::Sent
        );
    }

    fn invite_for_test() -> Invite {
        Invite {
            room: RoomId::from("!design:lattice.test"),
            user: UserId::from("@ann:lattice.test"),
            reason: Some("welcome".to_owned()),
        }
    }

    fn invite_sent(commands: &[Command]) -> Vec<RoomId> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::InviteUser { room, .. }) => Some(room.clone()),
                _ => None,
            })
            .collect()
    }

    fn profile_request(commands: &[Command]) -> RequestId {
        commands
            .iter()
            .find_map(|command| match command {
                Command::Rooms(RoomsCmd::GetUserProfile { request, .. }) => Some(*request),
                _ => None,
            })
            .expect("a profile look-up is asked")
    }

    #[test]
    fn invite_without_the_prompt_sends_the_invite_at_once() {
        let (mut app, mut endpoint) = shell_with_core();
        app.display_prefs.prompt_before_invite_unknown = false;
        app.invite(invite_for_test());
        let commands = sent(&mut endpoint);
        assert_eq!(
            invite_sent(&commands),
            vec![RoomId::from("!design:lattice.test")]
        );
        assert!(app.invite_checks.is_empty());
    }

    #[test]
    fn invite_with_the_prompt_looks_the_profile_up_then_invites_a_found_user() {
        let (mut app, mut endpoint) = shell_with_core();
        app.display_prefs.prompt_before_invite_unknown = true;
        app.invite(invite_for_test());
        let commands = sent(&mut endpoint);
        assert!(
            invite_sent(&commands).is_empty(),
            "nothing is invited before the answer"
        );
        let request = profile_request(&commands);

        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::UserProfile {
            request,
            user: UserId::from("@ann:lattice.test"),
        })));
        assert_eq!(
            invite_sent(&sent(&mut endpoint)),
            vec![RoomId::from("!design:lattice.test")]
        );
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn invite_with_the_prompt_opens_the_warning_for_a_not_found_user_and_invite_anyway_sends() {
        let (mut app, mut endpoint) = shell_with_core();
        app.display_prefs.prompt_before_invite_unknown = true;
        app.invite(invite_for_test());
        let request = profile_request(&sent(&mut endpoint));

        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));
        assert_eq!(app.overlay, Some(Overlay::InviteUnknown));
        assert!(invite_sent(&sent(&mut endpoint)).is_empty());

        let _ = app.update(Message::Dialogs(screens::dialogs::Message::InviteUnknown(
            screens::dialogs::invite_unknown::Message::InviteAnyway,
        )));
        let _ = app.flush();
        assert_eq!(app.overlay, None);
        assert_eq!(
            invite_sent(&sent(&mut endpoint)),
            vec![RoomId::from("!design:lattice.test")]
        );
    }

    #[test]
    fn invite_warning_cancelled_sends_nothing() {
        let (mut app, mut endpoint) = shell_with_core();
        app.display_prefs.prompt_before_invite_unknown = true;
        app.invite(invite_for_test());
        let request = profile_request(&sent(&mut endpoint));
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));

        let _ = app.update(Message::Dialogs(screens::dialogs::Message::InviteUnknown(
            screens::dialogs::invite_unknown::Message::Close,
        )));
        let _ = app.flush();
        assert_eq!(app.overlay, None);
        assert!(invite_sent(&sent(&mut endpoint)).is_empty());
    }

    #[test]
    fn invite_lookup_failing_for_another_reason_toasts_and_invites_nobody() {
        let (mut app, mut endpoint) = shell_with_core();
        app.display_prefs.prompt_before_invite_unknown = true;
        app.invite(invite_for_test());
        let request = profile_request(&sent(&mut endpoint));
        let toasts = app.next_toast_id;

        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        }));
        assert_eq!(app.next_toast_id, toasts + 1, "the failure is said");
        assert_eq!(app.overlay, None);
        assert!(app.invite_checks.is_empty());
        assert!(invite_sent(&sent(&mut endpoint)).is_empty());
    }

    #[test]
    fn room_list_copy_link_asks_the_alias_then_copies_with_a_toast() {
        let (mut app, mut endpoint) = shell_with_core();
        let toasts = app.next_toast_id;
        let _ = app.room_list_intent(screens::room_list::Intent::CopyLink(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.flush();
        let request = alias_lookup_request(&sent(&mut endpoint));
        assert!(app.pending_link.is_some(), "the copy waits for the answer");
        assert_eq!(app.next_toast_id, toasts, "nothing is copied yet");

        let _ = app.update(Message::Core(aliases_answer(
            request,
            Some("#design:lattice.test"),
        )));
        assert_eq!(app.pending_link, None);
        assert_eq!(app.next_toast_id, toasts + 1, "the copy is confirmed");
        assert_eq!(app.overlay, None, "the room list copy opens no dialog");
    }

    #[test]
    fn room_list_copy_link_without_alias_copies_the_id_link() {
        let (mut app, mut endpoint) = shell_with_core();
        let toasts = app.next_toast_id;
        let _ = app.room_list_intent(screens::room_list::Intent::CopyLink(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.flush();
        let request = alias_lookup_request(&sent(&mut endpoint));
        let _ = app.update(Message::Core(aliases_answer(request, None)));
        assert_eq!(app.pending_link, None);
        assert_eq!(app.next_toast_id, toasts + 1);
    }

    #[test]
    fn room_list_copy_link_failed_lookup_still_copies_the_id_link() {
        let (mut app, mut endpoint) = shell_with_core();
        let toasts = app.next_toast_id;
        let _ = app.room_list_intent(screens::room_list::Intent::CopyLink(RoomId::from(
            "!design:lattice.test",
        )));
        let _ = app.flush();
        let request = alias_lookup_request(&sent(&mut endpoint));
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        }));
        assert_eq!(app.pending_link, None);
        assert_eq!(app.next_toast_id, toasts + 1);
    }

    #[test]
    fn room_list_copy_link_without_core_copies_the_id_link_now() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let toasts = app.next_toast_id;
        let _ = app.room_list_intent(screens::room_list::Intent::CopyLink(RoomId::from(
            "!design:lattice.test",
        )));
        assert_eq!(app.pending_link, None, "nothing waits: no core");
        assert_eq!(app.next_toast_id, toasts + 1, "the copy is confirmed");
    }

    #[test]
    fn alias_preview_joined_opens_room() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test");
        let request = pending_alias_request(&app);
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::RoomPreview {
            request,
            preview: room_preview("!design:lattice.test", Some(Membership::Joined)),
        })));
        let _ = app.flush();
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
        assert_eq!(app.pending_alias, None);
    }

    #[test]
    fn alias_link_to_unjoined_room_opens_preview() {
        let mut app = shell_with_room(Host::default(), "!other:lattice.test");
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
        let request = pending_alias_request(&app);
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::RoomPreview {
            request,
            preview: room_preview("!design:lattice.test", None),
        })));
        let _ = app.flush();
        assert_eq!(app.overlay, Some(Overlay::RoomPreview));
        assert!(app.dialogs.room_preview.is_open());
        assert_eq!(app.pending_alias, None);
        assert_eq!(app.room.current(), None, "no room opens before the join");
    }

    #[test]
    fn preview_joined_opens_the_room() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        app.screen = Screen::Shell;
        let _ = sent(&mut endpoint);
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
        let request = pending_alias_request(&app);
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::RoomPreview {
            request,
            preview: room_preview("!design:lattice.test", None),
        })));
        let _ = app.flush();
        let _ = sent(&mut endpoint);

        let _ = app.update(Message::Dialogs(screens::dialogs::Message::RoomPreview(
            screens::dialogs::room_preview::Message::Join,
        )));
        let _ = app.flush();
        let asked = sent(&mut endpoint);
        let [Command::Rooms(RoomsCmd::JoinRoom { request, via, .. })] = asked.as_slice() else {
            panic!("one join is asked, got {asked:?}");
        };
        assert_eq!(via, &vec!["lattice.test".to_owned()]);

        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::Joined {
            request: *request,
            room: RoomId::from("!design:lattice.test"),
        })));
        let _ = app.flush();
        assert_eq!(
            app.overlay, None,
            "the preview closes once the room is joined"
        );
        assert!(!app.dialogs.room_preview.is_open());
        assert_eq!(
            app.pending_open,
            Some(RoomId::from("!design:lattice.test")),
            "the room is waiting for the room list"
        );

        let _ = app.update(Message::RoomListDiff(ListDiff::PushBack(room_summary(
            "!design:lattice.test",
            Membership::Joined,
        ))));
        let _ = app.flush();
        assert_eq!(app.pending_open, None);
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test"),
            "the joined room opens once the list has it"
        );
    }

    #[test]
    fn logout_while_joining_ignores_the_late_join() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut app = App::new(Some(handle));
        let restore = restore_request(&mut endpoint);
        let _ = app.update(Message::Core(Event::Session(SessionEvt::Restored {
            request: restore,
            account: account(),
        })));
        let _ = app.flush();
        let _ = sent(&mut endpoint);
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
        let request = pending_alias_request(&app);
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::RoomPreview {
            request,
            preview: room_preview("!design:lattice.test", None),
        })));
        let _ = app.flush();
        let _ = app.update(Message::Dialogs(screens::dialogs::Message::RoomPreview(
            screens::dialogs::room_preview::Message::Join,
        )));
        let _ = app.flush();
        let asked: Vec<RequestId> = sent(&mut endpoint)
            .iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => Some(*request),
                _ => None,
            })
            .collect();
        let [join] = asked.as_slice() else {
            panic!("one join is asked, got {asked:?}");
        };

        let _ = app.update(Message::Core(Event::Session(SessionEvt::SoftLogout {
            request: None,
            account: account(),
        })));
        assert_eq!(app.screen, Screen::Auth);
        assert_eq!(app.overlay, None);
        assert!(!app.dialogs.room_preview.is_open());

        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::Joined {
            request: *join,
            room: RoomId::from("!design:lattice.test"),
        })));
        let _ = app.flush();
        assert_eq!(app.room.current(), None, "the late join opens nothing");
        assert_eq!(app.pending_open, None);
        assert_eq!(app.overlay, None);
    }

    #[test]
    fn alias_answer_with_another_overlay_open_shows_a_toast() {
        let mut app = shell_with_room(Host::default(), "!other:lattice.test");
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
        let request = pending_alias_request(&app);
        app.overlay = Some(Overlay::UserSettings);
        let toasts = app.next_toast_id;
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::RoomPreview {
            request,
            preview: room_preview("!design:lattice.test", None),
        })));
        let _ = app.flush();
        assert_eq!(
            app.next_toast_id,
            toasts + 1,
            "the link says why the room does not open"
        );
        assert_eq!(
            app.overlay,
            Some(Overlay::UserSettings),
            "the open dialog stays"
        );
        assert!(!app.dialogs.room_preview.is_open());
        assert_eq!(app.pending_alias, None);
    }

    #[test]
    fn alias_preview_error_shows_toast() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test");
        let request = pending_alias_request(&app);
        let toasts = app.next_toast_id;
        let _ = app.update(Message::Core(Event::Error {
            area: lattice_core::api::Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::NotFound,
        }));
        assert_eq!(
            app.next_toast_id,
            toasts + 1,
            "the failed lookup is reported"
        );
        assert_eq!(app.pending_alias, None);
    }

    #[test]
    fn alias_preview_for_other_request_is_ignored() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test");
        let waiting = pending_alias_request(&app);
        let toasts = app.next_toast_id;
        let _ = app.update(Message::Core(Event::Rooms(RoomsEvt::RoomPreview {
            request: RequestId::next(),
            preview: room_preview("!design:lattice.test", Some(Membership::Joined)),
        })));
        let _ = app.flush();
        assert_eq!(
            app.pending_alias.as_ref().map(|(r, _, _)| *r),
            Some(waiting)
        );
        assert_eq!(
            app.next_toast_id, toasts,
            "another request's answer is not shown"
        );
        assert_eq!(app.room.current(), None, "no room opens");
    }

    #[test]
    fn open_room_event_shows_a_hidden_window() {
        let mut host = Host::default();
        host.window.start_hidden = true;
        let mut app = shell_with_room(host, "!design:lattice.test");
        assert!(!app.window_visible);
        let _ = app.update(Message::Host(HostEvent::OpenRoom(
            "!design:lattice.test".to_owned(),
        )));
        assert!(app.window_visible);
    }

    #[test]
    fn search_hit_in_an_unlisted_room_leaves_no_jump_for_a_later_open() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.search_intent(screens::search::Intent::OpenEvent {
            room: RoomId::from("!late:lattice.test"),
            event: EventId::from("$event:lattice.test"),
        });
        let _ = app.room_list.on_diff(ListDiff::Reset(vec![
            room_summary("!design:lattice.test", Membership::Joined),
            room_summary("!late:lattice.test", Membership::Joined),
        ]));
        let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
            RoomId::from("!late:lattice.test"),
        )));
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!late:lattice.test")
        );
        let focuses = app
            .room
            .take_outbox()
            .into_iter()
            .filter(|command| matches!(command, Command::Timeline(TimelineCmd::Focus { .. })))
            .count();
        assert_eq!(focuses, 0);
    }

    #[test]
    fn open_room_event_for_a_room_not_in_the_list_opens_nothing() {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let _ = app.update(Message::Host(HostEvent::OpenRoom(
            "!unknown:lattice.test".to_owned(),
        )));
        assert!(app.room.current().is_none());
    }

    #[test]
    fn deep_link_opens_a_listed_room_without_showing_the_window() {
        let mut host = Host::default();
        host.window.start_hidden = true;
        let mut app = shell_with_room(host, "!design:lattice.test");
        let links = vec![
            "https://matrix.to/#/!design:lattice.test/$event:lattice.test?via=lattice.test"
                .to_owned(),
            "https://matrix.to/#/#general:lattice.test".to_owned(),
        ];
        let _ = app.update(Message::Host(HostEvent::DeepLinks(links)));
        assert_eq!(
            app.room.current().map(RoomId::as_str),
            Some("!design:lattice.test")
        );
        assert!(!app.window_visible);
    }

    #[test]
    fn matrix_to_permalinks_give_rooms_aliases_and_users() {
        let room = Some(DeepLink::Room("!abc:example.org".to_owned()));
        assert_eq!(
            parse_deep_link("https://matrix.to/#/!abc:example.org"),
            room
        );
        assert_eq!(
            parse_deep_link("https://matrix.to/#/!abc:example.org/$ev:example.org"),
            room
        );
        assert_eq!(
            parse_deep_link("https://matrix.to/#/%21abc%3Aexample.org"),
            room
        );
        assert_eq!(
            parse_deep_link("https://matrix.to/#/#general:example.org"),
            Some(DeepLink::Alias(
                "#general:example.org".to_owned(),
                Vec::new()
            ))
        );
        assert_eq!(
            parse_deep_link("https://matrix.to/#/@alice:example.org"),
            Some(DeepLink::User("@alice:example.org".to_owned()))
        );
    }

    #[test]
    fn matrix_uris_add_the_omitted_sigil() {
        let room = Some(DeepLink::Room("!abc:example.org".to_owned()));
        assert_eq!(parse_deep_link("matrix:roomid/abc:example.org"), room);
        assert_eq!(
            parse_deep_link("matrix:r/general:example.org"),
            Some(DeepLink::Alias(
                "#general:example.org".to_owned(),
                Vec::new()
            ))
        );
        assert_eq!(
            parse_deep_link("matrix:u/alice:example.org"),
            Some(DeepLink::User("@alice:example.org".to_owned()))
        );
    }

    #[test]
    fn permalink_via_is_parsed() {
        let servers = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        assert_eq!(
            parse_deep_link(
                "https://matrix.to/#/!abc:example.org/$ev:example.org?via=example.org&via=b.org"
            ),
            Some(DeepLink::Room("!abc:example.org".to_owned()))
        );
        assert_eq!(
            parse_deep_link(
                "https://matrix.to/#/#general:example.org?via=a.org%3A8448&foo=bar&via="
            ),
            Some(DeepLink::Alias(
                "#general:example.org".to_owned(),
                servers(&["a.org:8448"])
            ))
        );
        assert_eq!(
            parse_deep_link("matrix:r/general:example.org?via=example.org&via=b.org"),
            Some(DeepLink::Alias(
                "#general:example.org".to_owned(),
                servers(&["example.org", "b.org"])
            ))
        );
        assert_eq!(
            parse_deep_link("matrix:roomid/abc:example.org/e/xyz?via=example.org"),
            Some(DeepLink::Room("!abc:example.org".to_owned()))
        );
    }

    #[test]
    fn surrounding_space_is_ignored() {
        assert_eq!(
            parse_deep_link("  matrix:roomid/abc:example.org \n"),
            Some(DeepLink::Room("!abc:example.org".to_owned()))
        );
    }

    #[test]
    fn other_links_are_refused() {
        for link in [
            "",
            "not a link",
            "https://example.org/#/!abc:example.org",
            "https://matrix.to/#/",
            "https://matrix.to/#/!abc",
            "https://matrix.to/#/!:example.org",
            "https://matrix.to/#/!abc:",
            "https://matrix.to/#/%2",
            "https://matrix.to/#/%zz",
            "https://matrix.to/#/!ab%20c:example.org",
            "matrix:roomid/!abc:example.org",
            "matrix:roomid/",
            "matrix:roomid",
            "matrix:x/abc:example.org",
        ] {
            assert_eq!(parse_deep_link(link), None, "{link:?}");
        }
    }
}
