//! The iced application: holds every screen, routes messages, and bridges the core's
//! events into the UI as subscriptions.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use core_api::calls::{CallIntent, VideoFrames};
use core_api::crypto::{BackupStatus, VerificationFlow};
use core_api::extras::{ComposerText, THEME_MAX_BYTES, ThemeText};
use core_api::media::{MediaCmd, MediaEvt, MediaRef};
use core_api::rooms::{
    Member, Membership, NotificationItem, RoomSummary, SpaceChild, SpaceScope, SpaceSummary,
    UnreadThreadRoom,
};
use core_api::search::SearchCmd;
use core_api::session::PresenceState;
use core_api::settings::{
    APP_MENU_ENTRY, EVENT_INDEXING, MINIMISE_TO_TRAY, SPELL_CHECK, SPELL_CHECK_LANGUAGES,
};
use core_api::timeline::{EventKey, TimelineCmd, TimelineContent, TimelineItem};
use core_api::{
    Command, CoreHandle, CryptoEvt, Event, EventId, ListDiff, ListKey, MxcUri, RequestId, RoomId,
    RoomsCmd, RoomsEvt, SessionCmd, SessionEvt, SettingLevel, SettingsCmd, SettingsEvt, UserId,
};
use futures_util::stream::{self, Stream, StreamExt};
use iced::keyboard::{self, Key, key::Named};
use iced::{Element, Point, Rectangle, Size, Subscription, Task, window};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use crate::display_prefs::DisplayPrefs;
use crate::extensions::{ExtCtx, ExtMessage, Extensions, SpaceBarTarget, UserMenuTarget};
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

/// Device setting holding the rooms opened from the quick switcher (the "Recent searches" list).
/// element-web's key; here the value is the array of room summaries as JSON.
pub(super) const RECENT_SEARCHES_KEY: &str = "SpotlightSearch.recentSearches";

/// Rooms kept in the recently viewed list (the breadcrumbs account data holds 20; the quick
/// switcher shows at most 9).
pub(super) const MAX_RECENTLY_VIEWED: usize = 20;

pub mod accounts;
mod calls;
mod deep_link;
mod dialogs;
mod files;
mod history;
mod intents;
mod lifecycle;
mod lift;
mod lock;
mod media;
mod navigation;
mod reminders;
mod room;
mod route;
mod session;
mod subscriptions;
mod tabs;
mod types;
mod view;
pub use types::{Message, Overlay, Screen};

use accounts::{AccountKey, Accounts, Slot};
pub use calls::IncomingAction;
use calls::*;
use deep_link::*;
use files::*;
pub use lock::LockMessage;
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

/// Width of the quick switcher dialog (the Ctrl+K spotlight), in logical pixels. Element's
/// Spotlight is about 800 px wide.
const QUICK_SWITCHER_WIDTH: f32 = 800.0;

/// Share of the window height the quick switcher may take (Element's Spotlight is at most 80vh).
const QUICK_SWITCHER_HEIGHT_SHARE: f32 = 0.8;

/// Height of the quick switcher dialog outside its body, in logical pixels: the glass ring, the
/// box padding, the title row and the gap under it. Estimated from the tokens, with some slack.
const QUICK_SWITCHER_CHROME_HEIGHT: f32 = 150.0;

/// The tallest the quick switcher body may get in a window of `window` logical pixels: 80% of the
/// window height less the dialog chrome, at least 80 px so it stays usable on a very short window.
fn quick_switcher_body_max_height(window: Size) -> f32 {
    (window.height * QUICK_SWITCHER_HEIGHT_SHARE - QUICK_SWITCHER_CHROME_HEIGHT).max(80.0)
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

/// The whole application state.
pub struct App {
    /// The accounts the app runs, one slot each; the active one is shown.
    accounts: Accounts,
    /// The OS services. Its event receiver moved to `host_events` at start-up.
    host: Host,
    /// The host event receiver, taken once by the host subscription.
    host_events: HostEvents,
    /// The app lock (17.12): whether the window is covered, and what waits for the unlock.
    lock: lock::Lock,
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
    /// The toast raised for each incoming verification request, so its end dismisses it.
    incoming_toasts: HashMap<VerificationFlow, u64>,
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
    /// A room opened before the room list had it (a room just upgraded), or hidden by the
    /// current scope or filter. It opens as soon as the room list brings it in or the core
    /// answers its live summary. A new explicit open of another room forgets it.
    pending_open: Option<RoomId>,
    /// The event `pending_open` opens at, with its room: it counts only for that room.
    pending_event: Option<(RoomId, EventId)>,
    /// The live summary asked for `pending_open` when the room is not in the room list, with the
    /// room it is for. Its answer opens the room even when the list filter hides it.
    pending_summary: Option<(RequestId, RoomId)>,
    /// The room of a link that waits in `pending_open`, with the last look for it: a link to a room
    /// the account does not have is given up and says so (see [`App::look_for_link_room`]).
    pending_link_room: Option<(RoomId, Option<RequestId>)>,
    /// The back/forward history of each account (17.14).
    histories: HashMap<AccountKey, history::NavHistory>,
    /// The room tabs of each account, while the Room tabs mod is on (17.13).
    tabs: HashMap<AccountKey, tabs::Tabs>,
    /// The event an open through the funnel asked for, until its room is shown and recorded.
    nav_event: Option<(RoomId, EventId)>,
    /// The history entry a back/forward step is opening: its arrival is not recorded again.
    nav_replay: Option<history::NavTarget>,
    /// The room the quick switcher is opening, until it opens, so it joins the recent searches.
    switcher_room: Option<RoomId>,
    /// The last rooms opened, newest first (the quick switcher's "Recently viewed" row).
    recently_viewed: Vec<RoomSummary>,
    /// The recently viewed room IDs from the breadcrumbs account data, newest first.
    recently_viewed_ids: Vec<RoomId>,
    /// The read of the breadcrumbs account data, until answered.
    breadcrumbs_read: Option<RequestId>,
    /// The rooms last opened from the quick switcher, newest first ("Recent searches").
    recent_searches: Vec<RoomSummary>,
    /// The read of the recent searches setting, until it is answered.
    recent_searches_read: Option<RequestId>,
    /// Whether the recent searches setting was read for this session.
    recent_searches_loaded: bool,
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
    /// The custom commands revision the composers hold (see
    /// [`screens::extras::State::custom_commands_revision`]).
    custom_commands_revision: Option<u64>,
    /// Whether the display prefs the views hold were adjusted for hiding the activity (see
    /// [`App::ghost_hides_activity`]).
    ghost_applied: bool,
    /// The media saves asked of the core and not answered yet.
    saves: HashSet<RequestId>,
    /// The copy of an image to the clipboard asked of the core and not answered yet.
    copy_image: Option<RequestId>,
    /// The picture of the lightbox, while it is open (`Overlay::Lightbox`).
    lightbox: Option<Lightbox>,
    /// The video of the video view, while it is open (`Overlay::Video`).
    video: Option<VideoView>,
    /// The voice recording in progress, from the attach menu to its send or cancel.
    recording: Option<ActiveRecording>,
    /// The voice message playing: one at a time.
    playback: Option<ActivePlayback>,
    /// The playback speed last given to the timelines and the player (`None` while the
    /// PlaybackSpeed feature is off).
    playback_speed: Option<f32>,
    /// The custom notification sound playing (a notification or a Play test), polled by the
    /// audio tick until it ends.
    sound_playback: Option<Shared<dyn HostPlayback>>,
    /// The custom notification sounds to start playing, queued by `send_notification` and
    /// drained by `flush` as tasks: path, volume and account (to refresh its settings on failure).
    pending_sounds: Vec<(PathBuf, u8, AccountKey)>,
    /// Counts the custom notification sound playbacks: a new one, a stop or a logout makes an
    /// older result stale and its player is stopped.
    sound_generation: u64,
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
    /// The slash-command sends the app made (`/invite`, `/roomavatar`) and has no answer for yet:
    /// a refusal is toasted with the server's reason.
    slash_sends: Vec<RequestId>,
    /// The leaves the room list sent with "forget this room too", not answered yet: the room is
    /// forgotten once its leave is answered.
    leave_forgets: Vec<(RequestId, RoomId)>,
    /// The forgets the app sent after a leave, not answered yet: a refusal is toasted, and a
    /// forget that succeeds closes the room when it is the open one.
    forget_sends: Vec<(RequestId, RoomId)>,
    /// The leaves sent from any entry point, not answered yet: a leave that succeeds closes the
    /// room when it is the open one.
    leave_sends: Vec<(RequestId, RoomId)>,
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
    /// What the active homeserver supports, as the core announced it. `None` while
    /// unknown: every feature shows. Cleared at logout.
    capabilities: Option<core_api::session::ServerCapabilities>,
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
    scheduled: Vec<core_api::ScheduledMessage>,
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
            let lock = app.load_lock();
            (app, lock)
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
        icon: crate::widgets::logo::window_icon(),
        platform_specific: platform_window_settings(),
        ..window::Settings::default()
    }
}

/// The app id as the X11 `WM_CLASS` and the Wayland `app_id`, so the shell maps the window to
/// `<APP_ID>.desktop`. iced sets it from [`app_settings`] first, then overwrites it with this
/// field, which is empty by default: without it the window has no app id at all.
#[cfg(target_os = "linux")]
fn platform_window_settings() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific {
        application_id: brand::APP_ID.to_owned(),
        ..window::settings::PlatformSpecific::default()
    }
}

/// Elsewhere iced has no such field to fix (it applies the settings id itself on the BSDs).
#[cfg(not(target_os = "linux"))]
fn platform_window_settings() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific::default()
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
