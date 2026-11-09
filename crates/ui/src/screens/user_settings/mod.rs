//! User settings (W6, task 6.12a): the body of the dialog. A vertical tab list (Account,
//! Notifications, Appearance, Keyboard, and Extensions when an extension has a view) beside the
//! tab. Commands to the core go out through [`State::take_outbox`]; what the app does for the
//! dialog (the clipboard) through [`State::take_intents`].

mod account;
pub mod appearance;
mod keyboard;
mod notifications;

use iced::widget::{column, container, row, scrollable, text};
use iced::{Color, Element, Length, Task};
use lattice_core::api::{Command, Event, UserId};

use crate::app;
use crate::extensions::{ExtCtx, Extensions, SettingsScope, SettingsTarget};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::tabs::{self, Tab};

/// Width of the tab list, in logical pixels.
const SIDEBAR_WIDTH: f32 = 200.0;

/// Screen state. Empty while the dialog is closed.
#[derive(Debug, Default)]
pub struct State {
    /// The open dialog, with its tabs. `None` while the dialog is closed.
    session: Option<Session>,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
}

/// What is open: the user, the tab shown, and the state of each tab.
#[derive(Debug)]
struct Session {
    /// The own user, shown by the Account tab. `None` until it is known.
    own_user: Option<UserId>,
    /// The tab shown.
    section: Section,
    /// The Notifications tab.
    notifications: notifications::State,
    /// The Appearance tab.
    appearance: appearance::State,
}

/// The tabs of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// The user ID.
    Account,
    /// Our notification settings.
    Notifications,
    /// The look of the app.
    Appearance,
    /// The keyboard shortcuts.
    Keyboard,
    /// The views the extensions add to the dialog.
    Extensions,
}

impl Section {
    /// The label of the tab.
    fn label(self) -> String {
        match self {
            Section::Account => t!("w6-user-settings-tab-account"),
            Section::Notifications => t!("w6-user-settings-tab-notifications"),
            Section::Appearance => t!("w6-user-settings-tab-appearance"),
            Section::Keyboard => t!("w6-user-settings-tab-keyboard"),
            Section::Extensions => t!("w6-user-settings-tab-extensions"),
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
    /// A message of the Appearance tab.
    Appearance(appearance::Message),
}

/// What the dialog asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Copy this text to the clipboard.
    Copy(String),
}

impl State {
    /// Opens the dialog as `own_user` (`None` while it is not known), on the Account tab, and
    /// queues the loads of the tabs.
    pub fn open(&mut self, own_user: Option<UserId>) {
        let mut session = Session {
            own_user,
            section: Section::Account,
            notifications: notifications::State::new(),
            appearance: appearance::State::new(),
        };
        session.notifications.load(&mut self.outbox);
        session.appearance.load(&mut self.outbox);
        self.session = Some(session);
    }

    /// Closes the dialog. Answers that come later are ignored.
    pub fn close(&mut self) {
        self.session = None;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// Applies a core event to every tab.
    pub fn on_event(&mut self, event: &Event) {
        if let Some(session) = self.session.as_mut() {
            session.notifications.on_event(event, &mut self.outbox);
            session.appearance.on_event(event);
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let Some(session) = self.session.as_mut() else {
            return Task::none();
        };
        match message {
            Message::Select(section) => session.section = section,
            Message::Account(account::Message::Copy(text)) => {
                self.intents.push(Intent::Copy(text));
            }
            Message::Notifications(message) => {
                session.notifications.update(message, &mut self.outbox);
            }
            Message::Appearance(message) => {
                session.appearance.update(message, &mut self.outbox);
            }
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
            Section::Appearance,
            Section::Keyboard,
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
            .map(|(section, label)| Tab::new(*section, label.as_str(), None))
            .collect();
        let sidebar: Element<'a, app::Message> =
            tabs::vertical(&items, &session.section, Message::Select)
                .map(app::Message::UserSettings);

        let body: Element<'a, app::Message> = match session.section {
            Section::Account => account::view(session.own_user.as_ref())
                .map(Message::Account)
                .map(app::Message::UserSettings),
            Section::Notifications => session
                .notifications
                .view()
                .map(Message::Notifications)
                .map(app::Message::UserSettings),
            Section::Appearance => session
                .appearance
                .view()
                .map(Message::Appearance)
                .map(app::Message::UserSettings),
            Section::Keyboard => keyboard::view::<Message>().map(app::Message::UserSettings),
            Section::Extensions => column(extension_views)
                .spacing(tokens.space.x4)
                .width(Length::Fill)
                .into(),
        };

        row![
            container(sidebar).width(Length::Fixed(SIDEBAR_WIDTH)),
            scrollable(container(body).padding(tokens.space.x4).width(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .spacing(tokens.space.x4)
        .into()
    }
}

/// One line of text in `color`, at the body size.
fn line<'a, M: 'a>(tokens: &Tokens, color: Color, content: String) -> Element<'a, M> {
    text(content)
        .size(tokens.font.size_root)
        .color(color)
        .into()
}

/// A section heading.
fn heading<'a, M: 'a>(tokens: &Tokens, content: String) -> Element<'a, M> {
    text(content)
        .size(tokens.font.size_heading_md)
        .color(tokens.colors.text_primary)
        .into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind, SettingsCmd};

    use super::*;

    fn alice() -> UserId {
        UserId::from("@alice:lattice.test")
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
        assert_eq!(
            outbox
                .iter()
                .filter(|command| matches!(command, Command::Settings(SettingsCmd::Get { .. })))
                .count(),
            3,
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
    fn close_drops_session() {
        let mut state = State::default();
        state.open(Some(alice()));

        state.close();

        assert!(!state.is_open());
        assert!(state.session.is_none());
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
}
