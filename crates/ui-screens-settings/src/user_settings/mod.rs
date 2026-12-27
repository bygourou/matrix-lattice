//! User settings (W6, task 6.12a): the body of the dialog. A vertical tab list (Account,
//! Notifications, Security & Privacy, Appearance, Keyboard, Labs, Help & About, and Extensions when
//! an extension has a view) beside the tab. Commands to the core go out through
//! [`State::take_outbox`]; what the app does for the dialog (the clipboard) through
//! [`State::take_intents`].

pub mod account;
pub mod app_lock;
pub mod appearance;
pub mod desktop;
pub mod encryption;
pub mod help;
pub mod invite_rules;
mod keyboard;
pub mod labs;
pub mod notifications;
pub mod preferences;
pub mod qr_link;
pub mod security;
pub mod sessions;
pub mod voice;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, container, row};
use std::path::PathBuf;

use core_api::app_lock::LockError;
use core_api::crypto::CryptoStatus;
use core_api::session::ServerCapabilities;
use core_api::{Command, Event, RoomId, SessionCmd, SessionEvt, UserId};
use iced::{Color, Element, Length, Padding, Task};

use crate::model::extensions::{ExtCtx, ExtMessage, Extensions, SettingsScope, SettingsTarget};
use crate::screens::user_settings;
use crate::screens::verification::Entry;
use crate::t;
use crate::theme::{self, Tokens, fonts};
use crate::widgets::icon::Icon;
use crate::widgets::scroll;
use crate::widgets::spinner;
use crate::widgets::tabs::{self, Tab};
use crate::widgets::toggle::toggle;

/// Width of the tab list, in logical pixels (Element's settings dialogs).
const SIDEBAR_WIDTH: f32 = 220.0;

/// Screen state. Empty while the dialog is closed.
#[derive(Debug, Default)]
pub struct State {
    /// The open dialog, with its tabs. `None` while the dialog is closed.
    session: Option<Session>,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
    /// Whether a bug report server is configured (the Help tab offers Submit debug logs). Set by
    /// the app at start-up, kept across the dialog's openings.
    rageshake: bool,
    /// The Updates section of the Help tab: `None` when the host has no updates. Set by the app,
    /// kept across the dialog's openings.
    update: Option<help::UpdateStatus>,
    /// The homeserver URL of the account, shown by the Help tab's Advanced section. `None` while
    /// logged out. Set from the session events, kept across the dialog's openings.
    homeserver: Option<String>,
    /// Desktop notifications turned off by the Notifications tab's "for this session" switch. Kept
    /// across the dialog's openings: the switch lasts as long as the app runs.
    desktop_off: bool,
    /// What the account's homeserver supports, as the core announced it. `None` while
    /// unknown: every entry shows. Kept across the dialog's openings.
    capabilities: Option<ServerCapabilities>,
    /// The app lock as the app knows it. Kept across the dialog's openings.
    app_lock: app_lock::Info,
}

/// What is open: the user, the tab shown, and the state of each tab.
#[derive(Debug)]
struct Session {
    /// The own user, shown by the Account tab. `None` until it is known.
    own_user: Option<UserId>,
    /// The tab shown.
    section: Section,
    /// The Account tab.
    account: account::State,
    /// The Notifications tab.
    notifications: notifications::State,
    /// The Preferences and the Sidebar tabs.
    preferences: preferences::State,
    /// The Security & Privacy tab.
    security: security::State,
    /// The app lock, in the Security & Privacy tab.
    app_lock: app_lock::State,
    /// The Appearance tab.
    appearance: appearance::State,
    /// The Encryption tab.
    encryption: encryption::State,
    /// The Sessions tab.
    sessions: sessions::State,
    /// The Labs tab.
    labs: labs::State,
    /// The Desktop tab.
    desktop: desktop::State,
    /// The Voice & Video tab.
    voice: voice::State,
}

/// The tabs of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// The user ID.
    Account,
    /// Our notification settings.
    Notifications,
    /// The account preferences: the switches of the composer, the timeline and the rest.
    Preferences,
    /// Which spaces the sidebar shows, and Home.
    Sidebar,
    /// The users we ignore.
    Security,
    /// This device, recovery and the other encryption settings.
    Encryption,
    /// Our devices: rename them, sign the others out.
    Sessions,
    /// The look of the app.
    Appearance,
    /// The settings of this device as the desktop app has them: startup, tray, spell check.
    Desktop,
    /// The microphone, the speaker and the camera this device uses.
    Voice,
    /// The keyboard shortcuts.
    Keyboard,
    /// The developer switches of the labs.
    Labs,
    /// The version of the app, and the attributions.
    Help,
    /// The views the extensions add to the dialog.
    Extensions,
}

impl Section {
    /// The label of the tab.
    fn label(self) -> String {
        match self {
            Section::Account => t!("w6-user-settings-tab-account"),
            Section::Notifications => t!("w6-user-settings-tab-notifications"),
            Section::Preferences => t!("w11-user-settings-tab-preferences"),
            Section::Sidebar => t!("w11-user-settings-tab-sidebar"),
            Section::Security => t!("w11-user-settings-tab-security"),
            Section::Encryption => t!("w11-user-settings-tab-encryption"),
            Section::Sessions => t!("w11-user-settings-tab-sessions"),
            Section::Appearance => t!("w6-user-settings-tab-appearance"),
            Section::Desktop => t!("w11-user-settings-tab-desktop"),
            Section::Voice => t!("w11-user-settings-tab-voice"),
            Section::Keyboard => t!("w6-user-settings-tab-keyboard"),
            Section::Labs => t!("w11-user-settings-tab-labs"),
            Section::Help => t!("w11-user-settings-tab-help"),
            Section::Extensions => t!("w6-user-settings-tab-extensions"),
        }
    }

    /// The icon of the tab, `None` when no icon of the set fits it.
    fn icon(self) -> Option<Icon> {
        match self {
            Section::Account => Some(Icon::User),
            Section::Notifications => Some(Icon::Notifications),
            Section::Preferences => Some(Icon::Settings),
            Section::Sidebar => Some(Icon::LeftPanelClose),
            Section::Security => Some(Icon::Shield),
            Section::Encryption => Some(Icon::Lock),
            Section::Sessions => Some(Icon::Devices),
            Section::Appearance => Some(Icon::VisibilityOn),
            Section::Desktop => Some(Icon::Computer),
            Section::Voice => Some(Icon::MicOn),
            Section::Keyboard => Some(Icon::Keyboard),
            Section::Labs => Some(Icon::Explore),
            Section::Help => Some(Icon::Help),
            Section::Extensions => Some(Icon::Favourite),
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of an extension's settings view, for the app.
    Ext(ExtMessage),
    /// Shows another tab.
    Select(Section),
    /// A message of the Account tab.
    Account(account::Message),
    /// A message of the Notifications tab.
    Notifications(notifications::Message),
    /// The Notifications tab's "for this session" switch: desktop notifications on or off.
    DesktopNotifications(bool),
    /// A message of the Preferences or the Sidebar tab.
    Preferences(preferences::Message),
    /// A message of the Security & Privacy tab.
    Security(security::Message),
    /// A message of the app lock, in the Security & Privacy tab.
    AppLock(app_lock::Message),
    /// A message of the Encryption tab.
    Encryption(encryption::Message),
    /// A message of the Sessions tab.
    Sessions(sessions::Message),
    /// A message of the Appearance tab.
    Appearance(appearance::Message),
    /// A message of the Labs tab.
    Labs(labs::Message),
    /// A message of the Desktop tab.
    Desktop(desktop::Message),
    /// A message of the Voice & Video tab.
    Voice(voice::Message),
    /// A message of the Help & About tab.
    Help(help::Message),
}

/// What the dialog asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Copy this text to the clipboard.
    Copy(String),
    /// Ask for a picture to use as the own avatar; answer with [`State::set_avatar`].
    PickOwnAvatar,
    /// Open a verification flow over the dialog.
    OpenVerification(Entry),
    /// Ask for the file the room keys are imported from; answer with [`State::set_import_path`].
    PickKeysFile,
    /// Ask where the room keys are exported to; answer with [`State::set_export_path`].
    SaveKeysFile,
    /// Ask the host for the start at login and the spell check dictionaries; answer with
    /// [`desktop::Message::HostLoaded`].
    LoadDesktop,
    /// Ask the host to set the start at login; answer with [`desktop::Message::AutostartWritten`].
    SetAutostart(bool),
    /// Ask the host for the microphones, speakers and cameras; answer with
    /// [`voice::Message::Listed`] carrying the same generation.
    ListMediaDevices(u64),
    /// Open the submit debug logs dialog in place of these settings; the app closes the settings.
    OpenRageshake,
    /// Look for an update now; the answer comes back through [`State::set_update`].
    CheckForUpdate,
    /// Install the offered version (its version string); the app quits when it is installed.
    InstallUpdate(String),
    /// Change the app lock; answer with [`State::app_lock_answer`].
    AppLock(app_lock::Request),
    /// Quit so that the host starts the app again (Restart now): a setting needs a new process.
    RestartApp,
}

impl State {
    /// Sets whether a bug report server is configured, so that the Help tab offers Submit debug
    /// logs. Kept when the dialog reopens.
    pub fn set_rageshake(&mut self, enabled: bool) {
        self.rageshake = enabled;
    }

    /// Gives the Security & Privacy tab the app lock. Kept when the dialog reopens.
    pub fn set_app_lock(&mut self, info: app_lock::Info) {
        self.app_lock = info;
    }

    /// Answers an [`Intent::AppLock`].
    pub fn app_lock_answer(&mut self, result: Result<(), LockError>) {
        if let Some(session) = self.session.as_mut() {
            session.app_lock.answer(result);
        }
    }

    /// Whether desktop notifications are shown: on, unless the Notifications tab turned them off
    /// for this session.
    pub fn desktop_notifications(&self) -> bool {
        !self.desktop_off
    }

    /// Sets the Updates section of the Help tab: `None` when the host has no updates, otherwise
    /// the status to show. Kept when the dialog reopens.
    pub fn set_update(&mut self, status: Option<help::UpdateStatus>) {
        self.update = status;
    }

    /// The Updates section's status, as set by the app.
    #[cfg(any(test, feature = "test-util"))]
    pub fn update_status(&self) -> Option<&help::UpdateStatus> {
        self.update.as_ref()
    }

    /// Opens the dialog as `own_user` (`None` while it is not known), on the Account tab, and
    /// queues the loads of the tabs.
    pub fn open(&mut self, own_user: Option<UserId>) {
        let mut session = Session {
            own_user,
            section: Section::Account,
            account: account::State::default(),
            notifications: notifications::State::new(),
            preferences: preferences::State::new(),
            security: security::State::default(),
            app_lock: app_lock::State::default(),
            appearance: appearance::State::new(),
            encryption: encryption::State::default(),
            sessions: sessions::State::default(),
            labs: labs::State::new(),
            desktop: desktop::State::new(),
            voice: voice::State::new(),
        };
        // The Sessions tab hides its QR link when the server cannot do QR linking.
        session
            .sessions
            .set_link_hidden(self.capabilities.is_some_and(|caps| !caps.qr_login));
        session.account.load(&mut self.outbox);
        session.notifications.load(&mut self.outbox);
        session.appearance.load(&mut self.outbox);
        self.session = Some(session);
    }

    /// Closes the dialog. An open link of the Sessions tab is cancelled. Answers that come later
    /// are ignored.
    pub fn close(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session.sessions.leave(&mut self.outbox);
        }
        self.session = None;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// Applies a core event to every tab.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Session(
                SessionEvt::Restored { account, .. } | SessionEvt::LoggedIn { account, .. },
            ) => {
                self.homeserver = Some(account.homeserver_url.clone());
            }
            Event::Session(SessionEvt::Capabilities { capabilities }) => {
                self.capabilities = Some(*capabilities);
                if let Some(session) = self.session.as_mut() {
                    session.sessions.set_link_hidden(!capabilities.qr_login);
                }
            }
            Event::Session(SessionEvt::LoggedOut { .. }) => {
                self.homeserver = None;
                self.capabilities = None;
                // An open link does not outlive the session it was made from.
                if let Some(session) = self.session.as_mut() {
                    session.sessions.leave(&mut self.outbox);
                }
            }
            _ => {}
        }
        if let Some(session) = self.session.as_mut() {
            session.account.on_event(event, &mut self.outbox);
            session.notifications.on_event(event, &mut self.outbox);
            session.preferences.on_event(event);
            session.security.on_event(event, &mut self.outbox);
            session.appearance.on_event(event);
            session.encryption.on_event(event);
            session.sessions.on_event(event, &mut self.outbox);
            session.labs.on_event(event);
            session.desktop.on_event(event);
            session.voice.on_event(event);
        }
    }

    /// Forgets the announced capabilities: the shown account changed, so they describe
    /// another homeserver. The next announcement fills them again.
    pub fn forget_capabilities(&mut self) {
        self.capabilities = None;
        if let Some(session) = self.session.as_mut() {
            session.sessions.set_link_hidden(false);
        }
    }

    /// Gives the Encryption tab the crypto state the app knows. Called when the dialog opens and
    /// when the status changes.
    pub fn set_crypto_status(&mut self, status: Option<CryptoStatus>) {
        if let Some(session) = self.session.as_mut() {
            session.encryption.set_status(status);
        }
    }

    /// Gives the Encryption tab the key backup upload the app knows (see
    /// [`encryption::State::set_upload`]). Called when the dialog opens.
    pub fn set_backup_upload(&mut self, upload: Option<(u64, u64)>) {
        if let Some(session) = self.session.as_mut() {
            session.encryption.set_upload(upload);
        }
    }

    /// Gives the Security & Privacy tab the invites the bulk options answer. Called when the
    /// dialog opens.
    pub fn set_invites(&mut self, invites: Vec<RoomId>) {
        if let Some(session) = self.session.as_mut() {
            session.security.set_invites(invites);
        }
    }

    /// Answers a [`Intent::SaveKeysFile`]: `path` is where to write the export, `None` when the
    /// save was cancelled. Queues the export.
    pub fn set_export_path(&mut self, path: Option<PathBuf>) {
        if let Some(session) = self.session.as_mut() {
            session.encryption.set_export_path(path, &mut self.outbox);
        }
    }

    /// Answers a [`Intent::PickKeysFile`]: `path` is the file to import, `None` when the pick was
    /// cancelled.
    pub fn set_import_path(&mut self, path: Option<PathBuf>) {
        if let Some(session) = self.session.as_mut() {
            session.encryption.set_import_path(path);
        }
    }

    /// Answers a [`Intent::PickOwnAvatar`]: `picked` is the MIME type and bytes of the chosen
    /// picture, `None` when the file could not be used. Queues the upload.
    pub fn set_avatar(&mut self, picked: Option<(String, Vec<u8>)>) {
        if let Some(session) = self.session.as_mut() {
            session.account.set_avatar(picked, &mut self.outbox);
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        // The app takes these before the screen (see `app::lift`).
        if let Message::Ext(_) = message {
            return Task::none();
        }
        let Some(session) = self.session.as_mut() else {
            return Task::none();
        };
        match message {
            Message::Ext(_) => {}
            Message::Select(section) => {
                // The list is read each time the tab is entered, so it is never stale.
                if matches!(section, Section::Preferences | Section::Sidebar) {
                    session.preferences.load(&mut self.outbox);
                }
                if section == Section::Security {
                    session.security.load(&mut self.outbox);
                    session.security.load_search(&mut self.outbox);
                    session.security.load_invites(&mut self.outbox);
                }
                if section == Section::Encryption {
                    session.encryption.load(&mut self.outbox);
                }
                if section == Section::Sessions {
                    session.sessions.load(&mut self.outbox);
                }
                if section == Section::Labs {
                    session.labs.load(&mut self.outbox);
                }
                if section == Section::Desktop {
                    session.desktop.load(&mut self.outbox, &mut self.intents);
                }
                if section == Section::Voice {
                    session.voice.load(&mut self.outbox, &mut self.intents);
                }
                if session.section == Section::Sessions && section != Section::Sessions {
                    session.sessions.leave(&mut self.outbox);
                }
                session.section = section;
            }
            Message::Encryption(message) => {
                if let Some(intent) = session.encryption.update(message, &mut self.outbox) {
                    self.intents.push(intent);
                }
            }
            Message::Account(message) => {
                if let Some(intent) = session.account.update(message, &mut self.outbox) {
                    self.intents.push(intent);
                }
            }
            Message::DesktopNotifications(on) => {
                self.desktop_off = !on;
            }
            Message::Notifications(message) => {
                session.notifications.update(message, &mut self.outbox);
            }
            Message::Preferences(message) => {
                session.preferences.update(message, &mut self.outbox);
            }
            Message::Security(security::Message::RestartNow) => {
                self.intents.push(Intent::RestartApp);
            }
            Message::Security(message) => {
                session.security.update(message, &mut self.outbox);
            }
            Message::AppLock(message) => {
                if let Some(request) = session.app_lock.update(message) {
                    self.intents.push(Intent::AppLock(request));
                }
            }
            Message::Sessions(message) => {
                if let Some(intent) = session.sessions.update(message, &mut self.outbox) {
                    self.intents.push(intent);
                }
            }
            Message::Appearance(message) => {
                session.appearance.update(message, &mut self.outbox);
            }
            Message::Labs(message) => {
                session.labs.update(message, &mut self.outbox);
            }
            Message::Desktop(message) => {
                session
                    .desktop
                    .update(message, &mut self.outbox, &mut self.intents);
            }
            Message::Voice(message) => {
                session
                    .voice
                    .update(message, &mut self.outbox, &mut self.intents);
            }
            Message::Help(message) => match message {
                help::Message::OpenLink(url) => {
                    self.outbox
                        .push(Command::Session(SessionCmd::OpenUrl { url }));
                }
                help::Message::ShowKeyboard => {
                    return self.update(Message::Select(Section::Keyboard));
                }
                message => {
                    if let Some(intent) = help::update(message) {
                        self.intents.push(intent);
                    }
                }
            },
        }
        Task::none()
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the dialog asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Renders the dialog body: the tab list and the tab shown. `extensions` and `ctx` give the
    /// Extensions tab its views. Empty while the dialog is closed.
    pub fn view<'a>(
        &'a self,
        extensions: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, user_settings::Message> {
        let Some(session) = self.session.as_ref() else {
            return column(Vec::<Element<'a, user_settings::Message>>::new()).into();
        };
        let tokens = theme::active();
        let extension_views: Vec<Element<'a, user_settings::Message>> = extensions
            .settings_tabs
            .views(
                ctx,
                &SettingsTarget {
                    scope: SettingsScope::User,
                },
            )
            .into_iter()
            .map(|view| view.map(user_settings::Message::Ext))
            .collect();
        let mut sections = vec![
            Section::Account,
            Section::Notifications,
            Section::Preferences,
            Section::Sidebar,
            Section::Security,
            Section::Encryption,
            Section::Sessions,
            Section::Appearance,
            Section::Desktop,
            Section::Voice,
            Section::Keyboard,
            Section::Labs,
            Section::Help,
        ];
        if !extension_views.is_empty() {
            sections.push(Section::Extensions);
        }
        let labels: Vec<(Section, String)> = sections
            .iter()
            .map(|section| (*section, section.label()))
            .collect();
        let items: Vec<Tab<'_, Section>> = labels
            .iter()
            .map(|(section, label)| Tab::new(*section, label.as_str(), section.icon()))
            .collect();
        let sidebar: Element<'a, user_settings::Message> =
            scroll::vertical(tabs::vertical(&items, &session.section, Message::Select))
                .height(Length::Fill)
                .into();

        let body: Element<'a, user_settings::Message> = match session.section {
            Section::Account => session
                .account
                .view(session.own_user.as_ref())
                .map(Message::Account),
            Section::Notifications => {
                let desktop = toggle(
                    t!("w6-user-settings-notif-desktop-session"),
                    !self.desktop_off,
                    Some(|on: bool| Message::DesktopNotifications(on)),
                );
                let tab: Element<'_, Message> = column![
                    desktop,
                    session.notifications.view().map(Message::Notifications)
                ]
                .spacing(theme::active().space.x2)
                .into();
                tab
            }
            Section::Preferences => session
                .preferences
                .view_preferences()
                .map(Message::Preferences),
            Section::Sidebar => session.preferences.view_sidebar().map(Message::Preferences),
            // The app lock first: it is about the whole app, and the lists below can be long.
            Section::Security => column![
                session
                    .app_lock
                    .view(&tokens, self.app_lock)
                    .map(Message::AppLock),
                session.security.view().map(Message::Security),
            ]
            .spacing(tokens.space.x4)
            .into(),
            Section::Encryption => session.encryption.view().map(Message::Encryption),
            Section::Sessions => session.sessions.view().map(Message::Sessions),
            Section::Appearance => {
                let target = SettingsTarget {
                    scope: SettingsScope::Appearance,
                };
                let mut parts = vec![session.appearance.view_theme().map(Message::Appearance)];
                parts.extend(
                    extensions
                        .settings_tabs
                        .views(ctx, &target)
                        .into_iter()
                        .map(|view| view.map(Message::Ext)),
                );
                parts.push(session.appearance.view().map(Message::Appearance));
                column(parts).spacing(tokens.space.x4).into()
            }
            Section::Desktop => session.desktop.view().map(Message::Desktop),
            Section::Voice => session.voice.view().map(Message::Voice),
            Section::Keyboard => keyboard::view::<Message>(),
            Section::Labs => session.labs.view().map(Message::Labs),
            Section::Help => help::view(
                self.rageshake,
                self.update.as_ref(),
                self.homeserver.as_deref(),
            )
            .map(Message::Help),
            Section::Extensions => column(extension_views)
                .spacing(tokens.space.x4)
                .width(Length::Fill)
                .into(),
        };

        row![
            container(sidebar).width(Length::Fixed(SIDEBAR_WIDTH)),
            scroll::vertical(
                container(body)
                    .padding(Padding {
                        top: tokens.space.x2,
                        right: tokens.space.x4,
                        ..Padding::ZERO
                    })
                    .width(Length::Fill)
            )
            .width(Length::Fill)
            .height(Length::Fill),
        ]
        .spacing(tokens.space.x15)
        .into()
    }
}

/// One line of text in `color`, at the body size.
fn line<'a, M: 'a>(tokens: &Tokens, color: Color, content: String) -> Element<'a, M> {
    text(content)
        .size(tokens.font.size_body_md)
        .color(color)
        .into()
}

/// A section heading: semibold, in the primary text colour.
fn heading<'a, M: 'a>(tokens: &Tokens, content: String) -> Element<'a, M> {
    text(content)
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .into()
}

/// Side of the spinner shown before a loading line, in logical pixels.
const LOADING_SPINNER_SIZE: f32 = 16.0;

/// A line shown while something loads: a spinner turning before the text, the text in
/// secondary colour.
fn loading<'a, M: 'a>(tokens: &Tokens, content: String) -> Element<'a, M> {
    row![
        spinner::spinner_static(LOADING_SPINNER_SIZE),
        line(tokens, tokens.colors.text_secondary, content),
    ]
    .spacing(tokens.space.x2)
    .align_y(Vertical::Center)
    .into()
}

#[cfg(test)]
mod tests;
