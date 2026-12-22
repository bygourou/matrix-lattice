//! How a screen's message becomes the app's: each screen's view returns its own `Message`, and
//! these conversions route it. A screen's own messages go to its variant; what it carries for
//! another screen or for the app (an extension entry's message, an extras message, a request of
//! the app) is unwrapped here, so `App::update` sees the same messages as when the screens built
//! app messages themselves.

use super::*;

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
