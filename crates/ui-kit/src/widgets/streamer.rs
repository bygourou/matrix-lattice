//! Streamer mode (W10.7): what the screens show in place of the names and the message previews
//! while the StreamerMode feature is on, so the screen can be shared. The avatars are hidden by
//! [`Avatar::view`](crate::widgets::avatar::Avatar::view) itself. The bodies of the messages of the
//! open timeline stay visible: the user is reading them.
//!
//! Over-masking, accepted: the avatar of the user's own account is hidden too (the user menu
//! header, the account settings), since the avatar is drawn by the same widget everywhere.
//!
//! While the feature state is unknown (before the Features answer, and after a logout) the flag
//! is on: see `extras::State::streamer_hides`. The masks are applied per call site with
//! [`name`] and [`preview`], so a screen that is not masked is a leak to report, not a default.

use std::borrow::Cow;

use crate::t;
use crate::widgets::avatar::streamer_mode;

/// What replaces a hidden name, in the room list, the timeline and the notifications.
pub const MASK: &str = "••••••";

/// `name` as the screens show it: [`MASK`] while the streamer mode is on, else `name` itself.
pub fn name(name: &str) -> Cow<'_, str> {
    if streamer_mode() {
        Cow::Borrowed(MASK)
    } else {
        Cow::Borrowed(name)
    }
}

/// `text` as a preview shows it (a last message, a reply excerpt, the first line of a thread
/// reply): "Hidden" while the streamer mode is on. Empty text stays empty, so the screens keep
/// their layout without a preview line.
pub fn preview(text: &str) -> Cow<'_, str> {
    if !streamer_mode() || text.is_empty() {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(t!("w10-streamer-hidden"))
    }
}

/// The room name, the sender name and the body of a desktop notification, as they are shown:
/// the masks and a generic body while `on`, else the inputs. Equal room and sender names stay
/// equal, so the notification keeps the direct message layout.
pub fn notification(
    room_name: &str,
    sender_name: &str,
    body: &str,
    on: bool,
) -> (String, String, String) {
    if on {
        (
            MASK.to_owned(),
            MASK.to_owned(),
            t!("w10-streamer-notification-body"),
        )
    } else {
        (
            room_name.to_owned(),
            sender_name.to_owned(),
            body.to_owned(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::avatar::set_streamer_mode;

    #[test]
    fn name_is_masked_only_while_streamer_mode_is_on() {
        set_streamer_mode(false);
        assert_eq!(name("Alice"), "Alice");
        set_streamer_mode(true);
        assert_eq!(name("Alice"), MASK);
        assert_eq!(name(""), MASK, "a hidden name hides blank names too");
        set_streamer_mode(false);
    }

    #[test]
    fn preview_is_hidden_only_while_streamer_mode_is_on() {
        set_streamer_mode(false);
        assert_eq!(preview("See you at noon"), "See you at noon");
        set_streamer_mode(true);
        assert_eq!(preview("See you at noon"), "Hidden");
        assert_eq!(preview(""), "", "no text, no preview line");
        set_streamer_mode(false);
    }

    #[test]
    fn notification_is_masked_when_on() {
        assert_eq!(
            notification("Design", "Alice", "hi", true),
            (MASK.to_owned(), MASK.to_owned(), "New message".to_owned())
        );
    }

    #[test]
    fn notification_is_unchanged_when_off() {
        assert_eq!(
            notification("Design", "Alice", "hi", false),
            ("Design".to_owned(), "Alice".to_owned(), "hi".to_owned())
        );
    }

    #[test]
    fn notification_keeps_the_direct_message_rule() {
        // A direct message has its sender as room name: the masked names stay equal.
        let (room, sender, _) = notification("Alice", "Alice", "hi", true);
        assert_eq!(room, sender);
        let (room, sender, _) = notification("Design", "Alice", "hi", true);
        assert_eq!(room, sender);
    }
}
