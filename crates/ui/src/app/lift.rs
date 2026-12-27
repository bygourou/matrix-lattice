//! How a screen's message becomes the app's: each screen's view returns its own `Message`, and
//! these conversions route it. A screen's own messages go to its variant; what it carries for
//! another screen or for the app (an extension entry's message, an extras message, a request of
//! the app) is unwrapped here, so `App::update` sees the same messages as when the screens built
//! app messages themselves.

use super::*;
use crate::model::AppRequest;

impl From<screens::room::Message> for Message {
    fn from(message: screens::room::Message) -> Self {
        match message {
            screens::room::Message::Ext(message) => Message::from(message),
            message => Message::Room(message),
        }
    }
}

impl From<screens::thread::Message> for Message {
    fn from(message: screens::thread::Message) -> Self {
        match message {
            screens::thread::Message::Room(message) => Message::from(message),
            message => Message::Thread(message),
        }
    }
}

impl From<screens::composer::Message> for Message {
    fn from(message: screens::composer::Message) -> Self {
        match message {
            screens::composer::Message::Extras(message) => Message::Extras(message),
            screens::composer::Message::Ext(message) => Message::from(message),
            message => Message::Composer(message),
        }
    }
}

impl From<AppRequest> for Message {
    fn from(request: AppRequest) -> Self {
        match request {
            AppRequest::SwitchAccount(key) => Message::SwitchAccount(key),
            AppRequest::AddAccount => Message::AddAccount,
            AppRequest::OpenQuickSwitcher => Message::OpenQuickSwitcher,
        }
    }
}

impl From<screens::shell::Message> for Message {
    fn from(message: screens::shell::Message) -> Self {
        match message {
            screens::shell::Message::App(request) => Message::from(request),
            screens::shell::Message::Host(message) => Message::from(message),
            message => Message::Shell(message),
        }
    }
}

impl From<screens::room_list::Message> for Message {
    fn from(message: screens::room_list::Message) -> Self {
        match message {
            screens::room_list::Message::App(request) => Message::from(request),
            screens::room_list::Message::Ext(message) => Message::from(message),
            screens::room_list::Message::ToExtras(message) => Message::Extras(message),
            message => Message::RoomList(message),
        }
    }
}

impl From<screens::user_settings::Message> for Message {
    fn from(message: screens::user_settings::Message) -> Self {
        match message {
            screens::user_settings::Message::Ext(message) => Message::from(message),
            message => Message::UserSettings(message),
        }
    }
}

impl From<screens::room_settings::Message> for Message {
    fn from(message: screens::room_settings::Message) -> Self {
        match message {
            screens::room_settings::Message::Ext(message) => Message::from(message),
            message => Message::RoomSettings(message),
        }
    }
}
