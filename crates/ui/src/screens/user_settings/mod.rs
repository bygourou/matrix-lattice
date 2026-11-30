//! User settings (W6, task 6.12a): the body of the dialog. A vertical tab list (Account,
//! Notifications, Security & Privacy, Appearance, Keyboard, Labs, Help & About, and Extensions when
//! an extension has a view) beside the tab. Commands to the core go out through
//! [`State::take_outbox`]; what the app does for the dialog (the clipboard) through
//! [`State::take_intents`].

pub mod account;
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

use iced::{Color, Element, Length, Padding, Task};
use lattice_core::api::crypto::CryptoStatus;
use lattice_core::api::{Command, Event, RoomId, SessionCmd, SessionEvt, UserId};

use crate::app;
use crate::extensions::{ExtCtx, Extensions, SettingsScope, SettingsTarget};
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
    /// Quit so that the host starts the app again (Restart now): a setting needs a new process.
    RestartApp,
}

impl State {
    /// Sets whether a bug report server is configured, so that the Help tab offers Submit debug
    /// logs. Kept when the dialog reopens.
    pub fn set_rageshake(&mut self, enabled: bool) {
        self.rageshake = enabled;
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
    #[cfg(test)]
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
            appearance: appearance::State::new(),
            encryption: encryption::State::default(),
            sessions: sessions::State::default(),
            labs: labs::State::new(),
            desktop: desktop::State::new(),
            voice: voice::State::new(),
        };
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
            Event::Session(SessionEvt::LoggedOut { .. }) => {
                self.homeserver = None;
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
        let Some(session) = self.session.as_mut() else {
            return Task::none();
        };
        match message {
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
    ) -> Element<'a, app::Message> {
        let Some(session) = self.session.as_ref() else {
            return column(Vec::<Element<'a, app::Message>>::new()).into();
        };
        let tokens = theme::active();
        let extension_views = extensions.settings_tabs.views(
            ctx,
            &SettingsTarget {
                scope: SettingsScope::User,
            },
        );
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
        let sidebar: Element<'a, app::Message> = scroll::vertical(
            tabs::vertical(&items, &session.section, Message::Select)
                .map(app::Message::UserSettings),
        )
        .height(Length::Fill)
        .into();

        let body: Element<'a, app::Message> = match session.section {
            Section::Account => session
                .account
                .view(session.own_user.as_ref())
                .map(Message::Account)
                .map(app::Message::UserSettings),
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
                tab.map(app::Message::UserSettings)
            }
            Section::Preferences => session
                .preferences
                .view_preferences()
                .map(Message::Preferences)
                .map(app::Message::UserSettings),
            Section::Sidebar => session
                .preferences
                .view_sidebar()
                .map(Message::Preferences)
                .map(app::Message::UserSettings),
            Section::Security => session
                .security
                .view()
                .map(Message::Security)
                .map(app::Message::UserSettings),
            Section::Encryption => session
                .encryption
                .view()
                .map(Message::Encryption)
                .map(app::Message::UserSettings),
            Section::Sessions => session
                .sessions
                .view()
                .map(Message::Sessions)
                .map(app::Message::UserSettings),
            Section::Appearance => session
                .appearance
                .view()
                .map(Message::Appearance)
                .map(app::Message::UserSettings),
            Section::Desktop => session
                .desktop
                .view()
                .map(Message::Desktop)
                .map(app::Message::UserSettings),
            Section::Voice => session
                .voice
                .view()
                .map(Message::Voice)
                .map(app::Message::UserSettings),
            Section::Keyboard => keyboard::view::<Message>().map(app::Message::UserSettings),
            Section::Labs => session
                .labs
                .view()
                .map(Message::Labs)
                .map(app::Message::UserSettings),
            Section::Help => help::view(
                self.rageshake,
                self.update.as_ref(),
                self.homeserver.as_deref(),
            )
            .map(Message::Help)
            .map(app::Message::UserSettings),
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
mod tests {
    use lattice_core::api::crypto::SecretString;
    use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
    use lattice_core::api::search::SearchCmd;
    use lattice_core::api::session::Account;
    use lattice_core::api::session::Password;
    use lattice_core::api::session::QrGrantProgress;
    use lattice_core::api::settings::EXCLUDE_INSECURE_DEVICES;
    use lattice_core::api::{
        Area, DeviceId, ErrorKind, RequestId, SessionCmd, SessionEvt, SettingsCmd,
    };

    use super::*;

    fn alice() -> UserId {
        UserId::from("@alice:lattice.test")
    }

    fn bob() -> UserId {
        UserId::from("@bob:lattice.test")
    }

    #[test]
    fn open_starts_on_account() {
        let mut state = State::default();

        state.open(Some(alice()));

        assert_eq!(
            state.session.as_ref().map(|session| session.section),
            Some(Section::Account)
        );
        let outbox = state.take_outbox();
        assert!(outbox.iter().any(|command| matches!(
            command,
            Command::Rooms(lattice_core::api::rooms::RoomsCmd::GetNotificationSettings { .. })
        )));
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Session(SessionCmd::GetOwnProfile { .. })
            ))
        );
        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Session(SessionCmd::GetThreepids { .. })
            ))
        );
        assert_eq!(
            outbox
                .iter()
                .filter(|command| matches!(command, Command::Settings(SettingsCmd::Get { .. })))
                .count(),
            6,
            "one get per appearance setting"
        );
    }

    #[test]
    fn select_changes_section() {
        let mut state = State::default();
        state.open(Some(alice()));

        let _ = state.update(Message::Select(Section::Keyboard));

        assert_eq!(
            state.session.as_ref().map(|session| session.section),
            Some(Section::Keyboard)
        );
    }

    #[test]
    fn help_advanced_hidden_after_logout() {
        let mut state = State::default();
        state.open(Some(alice()));
        state.on_event(&Event::Session(SessionEvt::Restored {
            request: RequestId::next(),
            account: Account {
                user_id: alice(),
                device_id: DeviceId::from("LATTICE"),
                homeserver_url: "https://matrix.example.org".to_owned(),
            },
        }));
        assert_eq!(
            state.homeserver.as_deref(),
            Some("https://matrix.example.org"),
            "the Advanced section shows the homeserver while logged in"
        );

        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));

        assert_eq!(
            state.homeserver, None,
            "no homeserver is shown after logout"
        );
    }

    #[test]
    fn select_preferences_reads_account_settings() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.take_outbox();

        let _ = state.update(Message::Select(Section::Sidebar));

        let outbox = state.take_outbox();
        assert!(matches!(
            outbox.as_slice(),
            [
                Command::Settings(SettingsCmd::GetAll {
                    level: lattice_core::api::settings::SettingLevel::Account,
                    ..
                }),
                Command::Settings(SettingsCmd::GetAll {
                    level: lattice_core::api::settings::SettingLevel::Device,
                    ..
                })
            ]
        ));
    }

    #[test]
    fn select_security_requests_ignored_users() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.take_outbox();

        let _ = state.update(Message::Select(Section::Security));

        let outbox = state.take_outbox();
        assert_eq!(
            outbox
                .iter()
                .filter(|command| matches!(
                    command,
                    Command::Rooms(RoomsCmd::GetIgnoredUsers { .. })
                ))
                .count(),
            1,
            "one read of the ignored users"
        );
        assert!(
            outbox
                .iter()
                .any(|command| matches!(command, Command::Search(SearchCmd::WatchIndex)))
        );
    }

    #[test]
    fn select_encryption_reads_exclude_insecure() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.take_outbox();

        let _ = state.update(Message::Select(Section::Encryption));

        let outbox = state.take_outbox();
        assert!(matches!(
            outbox.as_slice(),
            [Command::Settings(SettingsCmd::Get { key, .. })] if key == EXCLUDE_INSECURE_DEVICES
        ));
    }

    #[test]
    fn encryption_intents_reach_the_app() {
        let mut state = State::default();
        state.open(Some(alice()));

        for message in [
            encryption::Message::ExportPassphrase(SecretString::from("hunter2")),
            encryption::Message::ExportConfirm(SecretString::from("hunter2")),
            encryption::Message::ExportKeys,
        ] {
            let _ = state.update(Message::Encryption(message));
        }
        assert_eq!(state.take_intents(), [Intent::SaveKeysFile]);
        state.set_export_path(None);

        let _ = state.update(Message::Encryption(encryption::Message::ChooseImportFile));
        assert_eq!(state.take_intents(), [Intent::PickKeysFile]);
    }

    #[test]
    fn restart_now_of_the_search_index_asks_the_app_to_restart() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.update(Message::Select(Section::Security));

        let _ = state.update(Message::Security(security::Message::RestartNow));

        assert_eq!(state.take_intents(), [Intent::RestartApp]);
    }

    #[test]
    fn close_drops_passphrases() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.update(Message::Select(Section::Encryption));
        for message in [
            encryption::Message::ExportPassphrase(SecretString::from("hunter2")),
            encryption::Message::ExportConfirm(SecretString::from("hunter2")),
        ] {
            let _ = state.update(Message::Encryption(message));
        }

        state.close();
        state.open(Some(alice()));
        let _ = state.update(Message::Encryption(encryption::Message::ExportKeys));

        assert!(
            state.take_intents().is_empty(),
            "a new dialog starts with no passphrase, so the export is not ready"
        );
    }

    #[test]
    fn copy_user_id_queues_intent() {
        let mut state = State::default();
        state.open(Some(alice()));

        let _ = state.update(Message::Account(account::Message::Copy(
            "@alice:lattice.test".to_owned(),
        )));

        assert_eq!(
            state.take_intents(),
            [Intent::Copy("@alice:lattice.test".to_owned())]
        );
    }

    #[test]
    fn help_copy_sends_version_intent() {
        let mut state = State::default();
        state.open(Some(alice()));

        let _ = state.update(Message::Help(help::Message::CopyVersion));

        assert_eq!(state.take_intents(), [Intent::Copy(help::version_line())]);
    }

    #[test]
    fn pick_avatar_asks_the_app() {
        let mut state = State::default();
        state.open(Some(alice()));

        let _ = state.update(Message::Account(account::Message::PickAvatar));

        assert_eq!(state.take_intents(), [Intent::PickOwnAvatar]);
    }

    #[test]
    fn picked_avatar_is_uploaded() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.take_outbox();

        state.set_avatar(Some(("image/png".to_owned(), vec![1, 2, 3])));

        let outbox = state.take_outbox();
        assert!(outbox.iter().any(|command| matches!(
            command,
            Command::Session(SessionCmd::SetOwnAvatar { image: Some(_), .. })
        )));
    }

    #[test]
    fn reopen_after_close_clears_passwords_and_ignores_old_answers() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.take_outbox();
        let _ = state.update(Message::Account(account::Message::CurrentPassword(
            Password("old".to_owned()),
        )));
        let _ = state.update(Message::Account(account::Message::NewPassword(Password(
            "new".to_owned(),
        ))));
        let _ = state.update(Message::Account(account::Message::RepeatPassword(
            Password("new".to_owned()),
        )));
        let _ = state.update(Message::Account(account::Message::ChangePassword));
        let old = state
            .take_outbox()
            .iter()
            .find_map(|command| match command {
                Command::Session(SessionCmd::ChangePassword { request, .. }) => Some(*request),
                _ => None,
            });
        let Some(old) = old else {
            panic!("the password change was not sent");
        };

        state.close();
        state.open(Some(alice()));
        let _ = state.take_outbox();
        let before = format!("{:?}", state.session);

        // The answer to the change of the closed dialog arrives on the reopened one.
        state.on_event(&Event::Session(SessionEvt::AccountDone { request: old }));

        assert_eq!(format!("{:?}", state.session), before);
        let _ = state.update(Message::Account(account::Message::ChangePassword));
        assert!(state.take_outbox().is_empty());
    }

    /// The Sessions tab of an open dialog, with a link started: the request of its grant. The
    /// outbox is emptied.
    fn linking() -> (State, RequestId) {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.update(Message::Select(Section::Sessions));
        let _ = state.update(Message::Sessions(sessions::Message::StartLink));
        let request = state
            .take_outbox()
            .iter()
            .find_map(|command| match command {
                Command::Session(SessionCmd::GrantQrGenerate { request }) => Some(*request),
                _ => None,
            });
        match request {
            Some(request) => (state, request),
            None => panic!("the link did not start"),
        }
    }

    /// The commands of the outbox that cancel the login `request`.
    fn cancels_of(outbox: &[Command], request: RequestId) -> usize {
        outbox
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    Command::Session(SessionCmd::CancelLogin { login }) if *login == request
                )
            })
            .count()
    }

    /// Whether the Sessions tab holds a link: starting one then queues nothing.
    fn link_held(state: &mut State) -> bool {
        let _ = state.update(Message::Sessions(sessions::Message::StartLink));
        !state.take_outbox().iter().any(|command| {
            matches!(
                command,
                Command::Session(SessionCmd::GrantQrGenerate { .. })
            )
        })
    }

    #[test]
    fn close_cancels_an_open_link_once() {
        let (mut state, request) = linking();

        state.close();
        let outbox = state.take_outbox();

        assert_eq!(cancels_of(&outbox, request), 1);
        state.close();
        assert_eq!(cancels_of(&state.take_outbox(), request), 0);
    }

    #[test]
    fn sessions_verify_asks_the_dialog_for_that_device() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.update(Message::Select(Section::Sessions));

        let _ = state.update(Message::Sessions(sessions::Message::Verify(
            DeviceId::from("BOB1"),
        )));

        assert_eq!(
            state.take_intents(),
            [Intent::OpenVerification(Entry::VerifyOtherDevice {
                device: DeviceId::from("BOB1"),
                name: "BOB1".to_owned(),
            })]
        );
    }

    #[test]
    fn leaving_the_sessions_tab_cancels_an_open_link_once() {
        let (mut state, request) = linking();

        let _ = state.update(Message::Select(Section::Keyboard));
        let outbox = state.take_outbox();

        assert_eq!(cancels_of(&outbox, request), 1);
        let _ = state.update(Message::Select(Section::Account));
        assert_eq!(cancels_of(&state.take_outbox(), request), 0);
    }

    #[test]
    fn logout_cancels_an_open_link_once() {
        let (mut state, request) = linking();

        state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
        let outbox = state.take_outbox();

        assert_eq!(cancels_of(&outbox, request), 1);
        assert!(!link_held(&mut state));
    }

    #[test]
    fn cancelling_then_an_error_closes_the_link() {
        let (mut state, request) = linking();
        let _ = state.update(Message::Sessions(sessions::Message::CancelLink));
        assert_eq!(cancels_of(&state.take_outbox(), request), 1);

        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.take_outbox().is_empty());
        assert!(!link_held(&mut state));
    }

    #[test]
    fn oversized_qr_code_stops_the_grant() {
        let (mut state, request) = linking();

        // Too big for any QR code: the new device could not read it.
        state.on_event(&Event::Session(SessionEvt::QrGrantProgress {
            request,
            progress: QrGrantProgress::QrReady {
                data: vec![b'a'; 4000],
            },
        }));

        assert_eq!(cancels_of(&state.take_outbox(), request), 1);
        let _ = state.update(Message::Sessions(sessions::Message::CancelLink));
        assert!(state.take_outbox().is_empty());
        let _ = state.update(Message::Sessions(sessions::Message::CloseLink));
        assert!(!link_held(&mut state));
    }

    #[test]
    fn close_drops_session() {
        let mut state = State::default();
        state.open(Some(alice()));

        state.close();

        assert!(!state.is_open());
        assert!(state.session.is_none());
    }

    #[test]
    fn close_drops_pending_unignores() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.take_outbox();
        let _ = state.update(Message::Select(Section::Security));
        let load = state
            .take_outbox()
            .iter()
            .find_map(|command| match command {
                Command::Rooms(RoomsCmd::GetIgnoredUsers { request }) => Some(*request),
                _ => None,
            });
        let Some(load) = load else {
            panic!("the ignored users were not read");
        };
        state.on_event(&Event::Rooms(RoomsEvt::IgnoredUsers {
            request: load,
            users: vec![bob()],
        }));
        let _ = state.update(Message::Security(security::Message::Unignore(bob())));
        let unignore = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnignoreUser { request, .. })] => *request,
            other => panic!("expected UnignoreUser, got {other:?}"),
        };

        state.close();
        state.open(Some(alice()));
        let _ = state.update(Message::Select(Section::Security));
        let _ = state.take_outbox();
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request: unignore }));

        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn events_ignored_when_closed() {
        let mut state = State::default();
        state.open(Some(alice()));
        state.close();
        // The loads queued by open are not what this test is about.
        let _ = state.take_outbox();

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: None,
            kind: ErrorKind::Forbidden,
        });

        assert!(!state.is_open());
        assert!(state.take_outbox().is_empty());
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn desktop_notifications_switch_is_kept_across_openings() {
        let mut state = State::default();
        assert!(state.desktop_notifications(), "on by default");
        state.open(Some(alice()));
        let _ = state.update(Message::DesktopNotifications(false));
        assert!(!state.desktop_notifications());
        state.close();
        state.open(Some(alice()));
        assert!(
            !state.desktop_notifications(),
            "the switch lasts as long as the app runs"
        );
        let _ = state.update(Message::DesktopNotifications(true));
        assert!(state.desktop_notifications());
    }
}
