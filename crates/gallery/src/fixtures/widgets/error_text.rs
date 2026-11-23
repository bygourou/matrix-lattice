//! Fixtures for the error text page (W11 QA): the message of an error in a dialog. Plain data,
//! no network.

/// The fixture with a one-line message: the default.
pub const SHORT: &str = "short";

/// The fixture with a three-line message, one line with a long URL-like token.
pub const LONG: &str = "long";

/// The message of the `short` fixture.
pub const SHORT_MESSAGE: &str = "Something went wrong with recovery. Close this and try again.";

/// The message of the `long` fixture: three lines.
pub const LONG_MESSAGE: &str = "Could not back up the room keys.\n\
    The server refused the request.\n\
    M_UNKNOWN: https://matrix.example.org/_matrix/client/v3/room_keys/version failed";

/// The message of `fixture`: the long one for `long`, the short one otherwise.
pub fn message(fixture: &str) -> &'static str {
    if fixture == LONG {
        LONG_MESSAGE
    } else {
        SHORT_MESSAGE
    }
}
