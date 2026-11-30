//! The iced application: holds every screen, routes messages, and bridges the core's
//! events into the UI as subscriptions.

use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use futures_util::stream::{self, Stream, StreamExt};
use iced::keyboard::{self, Key, key::Named};
use iced::{Element, Point, Rectangle, Size, Subscription, Task, window};
use lattice_core::api::calls::{CallIntent, VideoFrames};
use lattice_core::api::crypto::BackupStatus;
use lattice_core::api::extras::{THEME_MAX_BYTES, ThemeText};
use lattice_core::api::media::{MediaCmd, MediaEvt, MediaRef};
use lattice_core::api::rooms::{
    Member, Membership, NotificationItem, RoomSummary, SpaceChild, SpaceScope, SpaceSummary,
    UnreadThreadRoom,
};
use lattice_core::api::search::SearchCmd;
use lattice_core::api::session::PresenceState;
use lattice_core::api::settings::{
    EVENT_INDEXING, MINIMISE_TO_TRAY, SPELL_CHECK, SPELL_CHECK_LANGUAGES,
};
use lattice_core::api::timeline::{EventKey, TimelineCmd, TimelineContent, TimelineItem};
use lattice_core::api::{
    Command, CoreHandle, CryptoEvt, Event, EventId, ListDiff, ListKey, MxcUri, RequestId, RoomId,
    RoomsCmd, RoomsEvt, SessionCmd, SessionEvt, SettingLevel, SettingsCmd, SettingsEvt, UserId,
};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use crate::display_prefs::DisplayPrefs;
use crate::extensions::{ExtCtx, Extensions, SpaceBarTarget, UserMenuTarget};
use crate::host::{
    ClipboardImage, GeoPosition, Host, HostEvent, HostPlayback, HostRecording, MediaKind,
    MediaList, PositionError, RageshakeReport, RecordedVoice, UpdateOffer, WindowGeometry,
    WindowInit,
};
use crate::keymap::{self, Action};
use crate::permalink;
use crate::presence::{PresenceController, ResumeDetector};
use crate::screens;
use crate::screens::auth::Outcome as AuthOutcome;
use crate::screens::call::{CallMessage, CallScreen};
use crate::screens::dialogs::Finished;
use crate::screens::dialogs::create_room::Outcome as CreateRoomOutcome;
use crate::screens::dialogs::devtools::Outcome as DevtoolsOutcome;
use crate::screens::dialogs::explore_rooms::Outcome as ExploreRoomsOutcome;
use crate::screens::dialogs::export_chat::Outcome as ExportChatOutcome;
use crate::screens::dialogs::feedback::Outcome as FeedbackOutcome;
use crate::screens::dialogs::invite_unknown::{Invite, Outcome as InviteUnknownOutcome};
use crate::screens::dialogs::quick_switcher::Outcome as SwitcherOutcome;
use crate::screens::dialogs::rageshake::Outcome as RageshakeOutcome;
use crate::screens::dialogs::room_preview::Outcome as RoomPreviewOutcome;
use crate::screens::dialogs::share_room::Outcome as ShareRoomOutcome;
use crate::screens::dialogs::sign_out::Outcome as SignOutOutcome;
use crate::screens::dialogs::start_dm::Outcome as StartDmOutcome;
use crate::screens::extras::autocorrect::ComposerSlot;
use crate::screens::room::tiles::VoiceAction;
use crate::screens::user_settings::appearance::{
    FONT_SCALE_KEY, HIGH_CONTRAST_KEY, Prefs, SYSTEM_FONT_KEY, THEME_KEY, USE_SYSTEM_FONT_KEY,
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

pub mod accounts;
mod calls;
mod deep_link;
mod dialogs;
mod files;
mod intents;
mod media;
mod navigation;
mod room;
mod session;
mod subscriptions;
mod view;

use accounts::{AccountKey, Accounts, Slot};
pub use calls::IncomingAction;
use calls::*;
use deep_link::*;
use files::*;
use media::*;
use subscriptions::*;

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
    /// The export chat dialog: the format, the range and the attachments of a room's export
    /// (`screens::dialogs::export_chat`).
    ExportChat,
    /// The schedule message dialog: when the composer's text is sent (`screens::dialogs::schedule`).
    Schedule,
    /// The scheduled messages of the open room: send now or cancel (`screens::dialogs::scheduled_list`).
    ScheduledList,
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
    /// An event from the core of an account. Events of an account the app does not show are
    /// dropped.
    Core(AccountKey, Event),
    /// The core of an account has stopped; nothing sent to it is handled any more.
    CoreStopped(AccountKey),
    /// Shows the account with this key: the shown view is cleared, and the account's session is
    /// restored. Refused while the shown account is in a call or a live location share.
    SwitchAccount(AccountKey),
    /// Starts adding an account from the auth screen. Nobody is signed out; the account becomes the
    /// shown one when it signs in.
    AddAccount,
    /// Cancels the add of an account: its core stops, and the shown account comes back.
    CancelAddAccount,
    /// A message of the avatar fetcher (a picture read or decoded).
    Avatar(AvatarMsg),
    /// A diff of the room list stream of an account. A diff of an account the app does not show is
    /// dropped.
    RoomListDiff(AccountKey, ListDiff<RoomSummary>),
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
    /// The destination chosen for a chat export, `None` when the save dialog was cancelled.
    ExportChatPath(Option<PathBuf>),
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
    /// Diffs of a room's timeline stream that arrived together, in order. Handled like the same
    /// diffs one by one, with one pass over the list for all of them.
    TimelineDiffs(RoomId, Vec<ListDiff<TimelineItem>>),
    /// A diff of the event list of a thread, with the room and the root it belongs to. The app
    /// drops it unless that thread is the open one.
    ThreadDiff(RoomId, EventId, ListDiff<TimelineItem>),
    /// A diff of the member list of a room (the open one, unless it just changed).
    MembersDiff(RoomId, ListDiff<Member>),
    /// A diff of the joined spaces, for the space bar.
    SpacesDiff(ListDiff<SpaceSummary>),
    /// A change of the scheduled messages of the account, every room (W16.1).
    ScheduledDiff(ListDiff<lattice_core::api::ScheduledMessage>),
    /// A diff of the rooms with unread threads, for the threads button of the space bar.
    UnreadThreadsDiff(ListDiff<UnreadThreadRoom>),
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
    /// A Tab press no widget used: the keyboard focus moves to the next field, or to the previous
    /// one with Shift.
    FocusCycle { backward: bool },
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
    /// A key or a mouse button was pressed. Only the focused window gets those, so the window has
    /// the focus even when its `Focused` event was missed (see [`App::reading`]). Then as
    /// `UserActivity`.
    WindowInput,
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
    /// A message for the call screen of the room, which shows its call above the room.
    CallView(RoomId, CallMessage),
    /// The newest video frames of the calls, while a call runs in the app.
    CallFrames(VideoFrames),
    /// An answer of an incoming call toast or of its ringtone.
    IncomingCall(IncomingAction),
    /// A message for the extras screen.
    Extras(screens::extras::Message),
    /// The OS light/dark setting changed (followed while the theme is `system`).
    SystemTheme(Variant),
}

/// The whole application state.
pub struct App {
    /// The accounts the app runs, one slot each; the active one is shown.
    accounts: Accounts,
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
    /// A room opened from the threads popup: its threads panel opens once the room is the open one.
    pending_threads: Option<RoomId>,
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
    /// State of the search screen.
    pub search: screens::search::State,
    /// State of the misc screen.
    pub misc: screens::misc::State,
    /// State of the call screen.
    pub call: screens::call::State,
    /// The call screen of each room whose call the app watches: the open joined room, and the
    /// rooms this device is in a call of.
    call_screens: BTreeMap<RoomId, CallScreen>,
    /// The joined room the call screens follow, as the last flush set it.
    call_room: Option<RoomId>,
    /// The incoming calls shown as toasts, by the notification that started each.
    incoming: BTreeMap<EventId, IncomingRing>,
    /// The 1:1 call that rings, if one does (its toast and ringtone).
    legacy_ring: Option<LegacyRing>,
    /// The declines sent and not answered yet: an error of one of them is shown.
    pending_declines: HashSet<RequestId>,
    /// The lobby a join of an incoming call opens once its room has a call screen: the room and
    /// the intent of the call. A room left for another open room drops it.
    pending_lobby: Option<(RoomId, CallIntent)>,
    /// The join of a ring of another account, which waits for that account's restore: it is done
    /// once the account is shown (see `App::open_pending_join`).
    pending_join: Option<(AccountKey, crate::screens::call::IncomingCall)>,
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
    /// The scheduled messages of the account, every room, as the core's list sends them (W16.1).
    scheduled: Vec<lattice_core::api::ScheduledMessage>,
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
            .field("accounts", &self.accounts.slots.len())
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

impl App {
    /// A new app on the auth screen, connected to `core` when there is one, with no OS services.
    pub fn new(core: Option<CoreHandle>) -> Self {
        Self::with_host(core, Host::default())
    }

    /// A new app on the auth screen, connected to `core` when there is one, with the OS services
    /// of `host`. Takes the host event receiver out of `host`.
    pub fn with_host(core: Option<CoreHandle>, host: Host) -> Self {
        Self::with_cores(core.into_iter().collect(), host)
    }

    /// A new app on the auth screen, with one slot per core: the first core is the account shown.
    /// Takes the host event receiver out of `host`.
    pub fn with_cores(cores: Vec<CoreHandle>, mut host: Host) -> Self {
        let mut accounts = Accounts::default();
        if cores.is_empty() {
            // Headless (tests, gallery): one slot with no core, which keeps the session state.
            accounts.add(Slot::new(None));
        }
        for core in cores {
            accounts.add(Slot::new(Some(core)));
        }
        let connected = accounts
            .active_slot()
            .is_some_and(|slot| slot.core.is_some());
        let host_events = Arc::new(Mutex::new(
            host.events
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        ));
        // The start-up font is the first frame's: the stored answers confirm it.
        let appearance = Prefs {
            system_font: host.system_font.is_some(),
            system_font_name: host.system_font.clone().unwrap_or_default(),
            ..Prefs::default()
        };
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
        let system_variant = if connected {
            theme::detect_system()
        } else {
            Variant::Light
        };
        let (spell_check_enabled, spell_check_languages) = host.spell_check_init.clone();
        let mut app = Self {
            accounts,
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
            pending_threads: None,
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
            search: Default::default(),
            misc: Default::default(),
            call: Default::default(),
            call_screens: BTreeMap::new(),
            call_room: None,
            incoming: BTreeMap::new(),
            legacy_ring: None,
            pending_declines: HashSet::new(),
            pending_lobby: None,
            pending_join: None,
            extras: Default::default(),
            appearance,
            system_variant,
            presence: PresenceController::new(Instant::now()),
            resume: ResumeDetector::new(SystemTime::now()),
            update: None,
            update_started: false,
            update_toasted: None,
            scheduled: Vec::new(),
            update_offer: None,
            update_in_flight: false,
            update_manual_pending: false,
        };
        app.shell.set_window_width(window_size.width);
        app.user_settings.set_rageshake(app.host.rageshake_enabled);
        app.room.set_map_tiles(app.host.map_tiles.clone());
        app.message_dialogs
            .set_map_tiles(app.host.map_tiles.clone());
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
        if connected {
            // The appearance settings are read before the first view, the auth screen included.
            for key in [
                THEME_KEY,
                HIGH_CONTRAST_KEY,
                FONT_SCALE_KEY,
                USE_SYSTEM_FONT_KEY,
                SYSTEM_FONT_KEY,
            ] {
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

    /// Sends a command to the core of the account shown. While an account is being added, that is
    /// still the shown one: only the auth screen's commands go to the adding core (see
    /// `App::serving_key`). Returns `false` (with a warning) when there is no core: the command is
    /// dropped.
    pub fn send(&self, cmd: Command) -> bool {
        self.send_to(self.shown_key(), cmd)
    }

    /// Sends a command to the core of account `key`. As [`App::send`], a missing core drops it.
    pub fn send_to(&self, key: AccountKey, cmd: Command) -> bool {
        let core = self
            .accounts
            .slots
            .get(&key)
            .filter(|slot| !slot.core_stopped)
            .and_then(|slot| slot.core.as_ref());
        Self::send_on(core, cmd)
    }

    /// Sends a command to `core`, or drops it with a warning when there is none.
    fn send_on(core: Option<&CoreHandle>, cmd: Command) -> bool {
        match core {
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
        // The composer's banner counts the open room's scheduled messages.
        let scheduled = self.composer.room().map_or(0, |room| {
            self.scheduled
                .iter()
                .filter(|item| &item.room == room)
                .count()
        });
        self.composer.set_scheduled(scheduled);
        let outcome = self.auth_outcome();
        // A room a switch waits for opens once its shell is shown (see `App::open_room_of`).
        let opening = if self.screen == Screen::Shell {
            Task::batch([self.open_pending(), self.open_pending_join()])
        } else {
            Task::none()
        };
        self.restore_next();
        let flushed = self.flush();
        // The screens follow the open room only after the flush: a waiting lobby opens here.
        let lobby = self.open_pending_lobby();
        Task::batch([task, outcome, opening, flushed, lobby])
    }

    /// Passes a message to the screen it is for.
    fn route(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Core(key, event) if self.accounts.adding == Some(key) => {
                self.adding_event(key, event)
            }
            Message::Core(key, event) if !self.accounts.routes(key) => {
                self.background_event(key, event)
            }
            Message::Core(key, event) => {
                // Signing out the shown account while another is left: the next one is shown.
                if matches!(event, Event::Session(SessionEvt::LoggedOut { .. }))
                    && self.accounts.slots.len() > 1
                {
                    return self.sign_out_active(key);
                }
                self.settle_session(key, &event);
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
                    // A bug report sent after the logout must not name the last account.
                    if let Some(slot) = self.accounts.active_slot_mut() {
                        slot.name = None;
                        slot.avatar = None;
                        slot.device = None;
                    }
                    self.avatars.clear();
                    self.display_prefs = DisplayPrefs::default();
                    self.display_read = None;
                    self.display_device_read = None;
                    self.clear_forced_presence();
                    self.live_shares.clear();
                    self.call_screens.clear();
                    self.call_room = None;
                    self.clear_incoming();
                    self.push_display_prefs();
                    // The results of the last account are not kept.
                    self.search = screens::search::State::default();
                    // Recordings and playbacks of the last account stop with it.
                    self.stop_voice();
                    // The video of the last account is not played on.
                    self.close_video();
                    // The call screens of the last account go with it (its calls stay in the core).
                    self.call_screens.clear();
                    self.call_room = None;
                }
                // The people list needs the own user's power level for kick and ban.
                if let Event::Session(
                    SessionEvt::Restored { account, .. } | SessionEvt::LoggedIn { account, .. },
                ) = &event
                {
                    self.right_panel.set_own_user(Some(account.user_id.clone()));
                    self.spaces.set_own_user(Some(&account.user_id));
                    // The live shares of a previous user are not the new user's: they are dropped.
                    if self.own_user() != Some(&account.user_id) {
                        self.live_shares.clear();
                    }
                    if let Some(slot) = self.accounts.active_slot_mut() {
                        slot.user = Some(account.user_id.clone());
                        slot.device = Some(account.device_id.clone());
                    }
                    self.read_indexing();
                    self.read_display_prefs();
                    self.read_own_profile();
                }
                if let Event::Session(SessionEvt::OwnProfile {
                    display_name,
                    avatar,
                    ..
                }) = &event
                    && let Some(slot) = self.accounts.active_slot_mut()
                {
                    slot.name = display_name.clone();
                    slot.avatar = avatar.clone();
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
                // A scheduled message that could not be sent stays listed as failed: say so once.
                if let Event::Scheduled(lattice_core::api::ScheduledEvt::Failed { .. }) = &event {
                    self.error_toast(t!("w16-scheduled-send-failed"));
                }
                self.dialogs.quick_switcher.on_event(&event);
                self.dialogs.on_event(&event);
                self.answer_invite_check(&event);
                self.message_dialogs.on_event(&event);
                let dialog_map = self
                    .message_dialogs
                    .on_media(&event)
                    .map(Message::MessageDialogs);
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
                let calls = self.calls_event(&event);
                Task::batch([
                    calls,
                    dialog_map,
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
            Message::CoreStopped(key) => {
                tracing::error!(?key, "the core has stopped");
                // A logout in flight will not be answered: the sign-out dialog stops waiting.
                if self.accounts.routes(key) {
                    self.dialogs.sign_out.core_stopped();
                }
                self.core_stopped(key)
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
            Message::RoomListDiff(key, diff) if self.accounts.routes(key) => {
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
            Message::RoomListDiff(key, diff) => self.background_rooms(key, diff),
            Message::SwitchAccount(key) => self.switch_account(key),
            Message::AddAccount => self.add_account(),
            Message::CancelAddAccount => self.cancel_add_account(),
            Message::Host(event) => self.host_event(event),
            Message::WindowEvent(id, event) => self.window_event(id, event),
            Message::WindowResized(size, maximised) => {
                // A minimised window reports 0x0: keep the last real size.
                if size.width < 1.0 || size.height < 1.0 {
                    return Task::none();
                }
                self.window_size = size;
                self.shell.set_window_width(size.width);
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
            Message::ExportChatPath(destination) => {
                self.dialogs.export_chat.path_chosen(destination);
                Task::none()
            }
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
                    self.room.tiles.set_member_names(self.right_panel.members());
                }
                Task::none()
            }
            Message::SpacesDiff(diff) => {
                self.want_avatars(list_avatars(&diff));
                self.spaces.on_spaces(diff);
                Task::none()
            }
            Message::ScheduledDiff(diff) => {
                if let Err(err) = diff.apply(&mut self.scheduled) {
                    tracing::warn!("scheduled list out of step, it is sent again: {err}");
                }
                Task::none()
            }
            Message::UnreadThreadsDiff(diff) => {
                self.want_avatars(list_avatars(&diff));
                self.room_list.on_unread_threads(diff.clone());
                self.spaces.on_unread_threads(diff);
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
            Message::TimelineDiffs(room, diffs) => {
                if self.room.timeline_room() == Some(&room) {
                    for diff in &diffs {
                        self.want_avatars(list_avatars(diff));
                    }
                    self.room.on_diffs(diffs).map(Message::Room)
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
            Message::UserActivity => self.user_activity(),
            Message::WindowInput => {
                self.window_focused = true;
                self.user_activity()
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
            Message::FocusCycle { backward } => {
                if backward {
                    iced::widget::operation::focus_previous()
                } else {
                    iced::widget::operation::focus_next()
                }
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
                    // Refused while the export runs or its save dialog is open: the dialog stays.
                    Some(Overlay::Schedule) => {
                        self.dialogs.schedule.cancel();
                        if !self.dialogs.schedule.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::ScheduledList) => {
                        self.dialogs.scheduled_list.cancel();
                        if !self.dialogs.scheduled_list.is_open() {
                            self.overlay = None;
                        }
                    }
                    Some(Overlay::ExportChat) => {
                        self.dialogs.export_chat.cancel();
                        if !self.dialogs.export_chat.is_open() {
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
            Message::Shell(m) => {
                // Closing the toast of an incoming call silences its ringtone.
                if let screens::shell::Message::DismissToast(id) = &m {
                    self.silence_toast(*id);
                }
                self.shell.update(m).map(Message::Shell)
            }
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
                let task = match self.dialogs.take_export_save() {
                    Some(name) => Task::batch([task, self.export_chat_save(name)]),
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
            Message::Search(m) => self.search.update(m).map(Message::Search),
            Message::Misc(m) => self.misc.update(m).map(Message::Misc),
            Message::Call(m) => self.call.update(m).map(Message::Call),
            Message::CallView(room, m) => self.call_view_message(room, m),
            Message::CallFrames(frames) => {
                self.call_frames(frames);
                Task::none()
            }
            Message::IncomingCall(action) => self.incoming_action(action),
            Message::Extras(m) => self.extras.update(m).map(Message::Extras),
        }
    }
}

/// Runs the app on `cores`, one account each (the first one shown), with the OS services of `host`,
/// until the window closes. The window does not close by itself on a close request: the app hides
/// it (tray) or quits.
pub fn run(cores: Vec<CoreHandle>, host: Host) -> iced::Result {
    application(cores, host).run()
}

/// The app as an iced program that is not run yet: [`run`] runs it in a window, and the drive
/// harness (W15, feature `drive`) hands it to a headless emulator instead.
pub fn application(
    cores: Vec<CoreHandle>,
    host: Host,
) -> iced::Application<impl iced::Program<Theme = iced::Theme>> {
    let settings = window_settings(&host.window);
    // The text family of the first frame (a settings change replaces it live).
    theme::fonts::set_text_family(host.system_font.as_deref());
    let host = Mutex::new(Some(host));
    iced::application(
        move || {
            let mut app = App::with_cores(cores.clone(), take_host(&host));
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
}

/// The application settings: the app id is the window class on X11 and the Wayland `app_id`, so
/// the shell can match the window to `<APP_ID>.desktop` (taskbar icon, grouping). The bundled
/// fonts (Inter, Twemoji) are registered and Inter is the default, as in the gallery: without
/// them the text and the emoji fall back to whatever the system has (D23).
fn app_settings() -> iced::Settings {
    iced::Settings {
        id: Some(brand::APP_ID.to_owned()),
        fonts: theme::fonts::bundled(),
        default_font: theme::fonts::text_font(),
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
mod tests;
