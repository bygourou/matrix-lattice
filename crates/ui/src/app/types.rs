use super::*;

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
    /// The theme editor: a panel beside the shell, which stays in use (`screens::extras::themes`).
    ThemeEditor,
    /// The image editor: a picture of the composer, full-window (`screens::extras::mods::image_editor`).
    ImageEditor,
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
    /// A message of the app lock.
    Lock(super::LockMessage),
    /// Time to look for the room of a link again: the account did not have it yet.
    LinkRoomLook(RoomId),
    /// An event of the window, with its id: moved, resized, close requested.
    WindowEvent(window::Id, window::Event),
    /// A resize of the main window, with whether it is maximised (asked before recording, so a
    /// maximised size never replaces the normal one).
    WindowResized(iced::Size, bool),
    /// The clipboard image read for the composer, as PNG bytes; `None` when there is none.
    ClipboardImage(Option<Vec<u8>>),
    /// The copy of an image to the clipboard finished; `Err` carries the reason it failed.
    ImageCopied(Result<(), String>),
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
    ScheduledDiff(ListDiff<core_api::ScheduledMessage>),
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
    /// A custom notification sound (or its Play test) opened, or could not. `report_error`
    /// shows a Play test failure as a toast.
    SoundPlayed {
        /// The sound generation the player was asked in: an older one is stale and ignored.
        generation: u64,
        /// Whether to show a failure as a toast.
        report_error: bool,
        /// The account whose sound failed, to refresh its settings so later ones fall back.
        account: Option<AccountKey>,
        /// The player, once opened, or why it could not start.
        result: Result<Shared<dyn HostPlayback>, String>,
    },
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
    /// Alt+PageDown (`true`) / Alt+PageUp: the room list shows the next or the previous folder.
    StepFolder(bool),
    /// Alt+Left / Alt+Right (Cmd+[ / Cmd+] on macOS) or the mouse back/forward buttons: a step
    /// in the history of visited rooms (17.14).
    History(super::history::NavStep),
    /// A message of the tab strip, or a shortcut of the room tabs (17.13).
    Tabs(screens::tab_strip::Message),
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
    /// A message of an extension entry that is not a message of the app. Never built by the
    /// contributors (`extensions/<ws>.rs` wrap app messages): it is logged and dropped.
    Ext(ExtMessage),
}

impl From<ExtMessage> for Message {
    /// The app message an extension entry wrapped (see `extensions::w10`).
    fn from(message: ExtMessage) -> Self {
        message.downcast::<Message>().unwrap_or_else(Message::Ext)
    }
}
