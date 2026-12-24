//! The slash commands of the composer (F19b): the message commands (`/shrug`, `/html`,
//! `/rainbow`...) and the room and member commands (`/join`, `/op`, `/nick`...). Names,
//! arguments and descriptions follow element-web's `SlashCommands.tsx`.

use core_api::extras::CustomCommand;
use core_api::rooms::RoomsCmd;
use core_api::session::SessionCmd;
use core_api::timeline::{TextFormat, TextKind};
use core_api::{Command, ErrorKind, MxcUri, RequestId, RoomId, UserId};

use crate::t;
use crate::widgets::effects::Kind;

/// The faces `/shrug`, `/tableflip`, `/unflip` and `/lenny` prepend.
const SHRUG: &str = r"¯\_(ツ)_/¯";
const TABLEFLIP: &str = "(╯°□°）╯︵ ┻━┻";
const UNFLIP: &str = "┬──┬ ノ( ゜-゜ノ)";
const LENNY: &str = "( ͡° ͜ʖ ͡°)";

/// What a line starting with `/` is.
#[derive(Debug, Clone, PartialEq)]
pub enum Slash {
    /// A message to send the usual way, in this format and with this `msgtype`.
    Send {
        body: String,
        format: TextFormat,
        kind: TextKind,
    },
    /// A command for the core, sent instead of a message.
    Run(Command),
    /// A name that is no command. The text may still be sent as a message.
    Unknown(String),
    /// A command with missing or invalid arguments. `usage` is the line that says how to call it.
    Invalid { usage: String },
    /// `/help`: the list of the commands, shown in a read-only dialog.
    Help,
    /// `/devtools`: the composer asks the app to open the developer tools of the room. Any
    /// argument is ignored.
    Devtools,
    /// `/roomavatar`: the composer asks the app to pick the picture of the room.
    PickRoomAvatar,
    /// `/roomavatar <mxc://server/id>`: the composer asks the app to set this `mxc://` URL as the
    /// picture of the room.
    SetRoomAvatarUrl(MxcUri),
    /// `/invite <@user:server> [reason]`: the composer asks the app to invite the person. The app
    /// looks the profile up first when the Preferences ask for it.
    Invite {
        user: UserId,
        reason: Option<String>,
    },
    /// A custom command in insert mode: the expanded text replaces the composer text.
    Insert(String),
}

/// What the composer does with a line starting with `/`: `None` for any other text.
///
/// `//x` sends `/x` as a message, and `/me` is kept as an emote. `default_format` is the format
/// of the composer, for the commands that send a message as typed.
pub fn parse(text: &str, room: &RoomId, default_format: TextFormat) -> Option<Slash> {
    parse_with(text, room, default_format, &[], None, "")
}

/// Parses a line starting with `/`, also resolving the account's custom commands. Built-in
/// commands win on a name clash. `me` is the own user ID (for `{me}`) and `date` the date text
/// (for `{date}`).
pub fn parse_with(
    text: &str,
    room: &RoomId,
    default_format: TextFormat,
    custom: &[CustomCommand],
    me: Option<&UserId>,
    date: &str,
) -> Option<Slash> {
    let rest = text.strip_prefix('/')?;
    // "//x" is an escaped slash: "/x" is sent as typed.
    if rest.starts_with('/') {
        return Some(send(rest, default_format, TextKind::Text));
    }
    let (name, args) = match rest.split_once(char::is_whitespace) {
        Some((name, args)) => (name, args.trim()),
        None => (rest, ""),
    };
    if let Some(kind) = Kind::from_command(name) {
        return Some(effect(kind, args, default_format));
    }
    let slash = match name {
        "me" if args.is_empty() => send(text, default_format, TextKind::Text),
        "me" => send(args, default_format, TextKind::Emote),
        "shrug" => face(SHRUG, args, default_format),
        "tableflip" => face(TABLEFLIP, args, default_format),
        "unflip" => face(UNFLIP, args, default_format),
        "lenny" => face(LENNY, args, default_format),
        "plain" => message(args, "/plain <message>", TextFormat::Plain, TextKind::Text),
        "html" => message(args, "/html <message>", TextFormat::Html, TextKind::Text),
        "rainbow" => message(
            args,
            "/rainbow <message>",
            TextFormat::Rainbow,
            TextKind::Text,
        ),
        "rainbowme" => message(
            args,
            "/rainbowme <action>",
            TextFormat::Rainbow,
            TextKind::Emote,
        ),
        "spoiler" => spoiler(args),
        "join" => join(args),
        "part" | "leave" => Slash::Run(Command::Rooms(RoomsCmd::Leave {
            request: RequestId::next(),
            room: room.clone(),
        })),
        "invite" => match user_and_reason(args) {
            Some((user, reason)) => Slash::Invite { user, reason },
            None => usage("/invite <@user:server> [reason]"),
        },
        "kick" => match user_and_reason(args) {
            Some((user, reason)) => Slash::Run(Command::Rooms(RoomsCmd::KickUser {
                request: RequestId::next(),
                room: room.clone(),
                user,
                reason,
            })),
            None => usage("/kick <@user:server> [reason]"),
        },
        "ban" => match user_and_reason(args) {
            Some((user, reason)) => Slash::Run(Command::Rooms(RoomsCmd::BanUser {
                request: RequestId::next(),
                room: room.clone(),
                user,
                reason,
            })),
            None => usage("/ban <@user:server> [reason]"),
        },
        "unban" => match user_and_reason(args) {
            Some((user, reason)) => Slash::Run(Command::Rooms(RoomsCmd::UnbanUser {
                request: RequestId::next(),
                room: room.clone(),
                user,
                reason,
            })),
            None => usage("/unban <@user:server> [reason]"),
        },
        "op" => op(args, room),
        "deop" => match user_id(args) {
            Some(user) => Slash::Run(Command::Rooms(RoomsCmd::SetUserPowerLevel {
                request: RequestId::next(),
                room: room.clone(),
                user,
                level: 0,
            })),
            None => usage("/deop <@user:server>"),
        },
        "nick" if !args.is_empty() => Slash::Run(Command::Session(SessionCmd::SetDisplayName {
            request: RequestId::next(),
            name: args.to_owned(),
        })),
        "nick" => usage("/nick <name>"),
        "myroomnick" if !args.is_empty() => Slash::Run(Command::Rooms(RoomsCmd::SetRoomNick {
            request: RequestId::next(),
            room: room.clone(),
            name: Some(args.to_owned()),
        })),
        "myroomnick" => usage("/myroomnick <display_name>"),
        "roomavatar" if args.is_empty() => Slash::PickRoomAvatar,
        "roomavatar" => match mxc_uri(args) {
            Some(url) => Slash::SetRoomAvatarUrl(url),
            None => usage("/roomavatar [mxc://server/id]"),
        },
        "converttodm" => Slash::Run(Command::Rooms(RoomsCmd::SetDirect {
            request: RequestId::next(),
            room: room.clone(),
            is_direct: true,
        })),
        "converttoroom" => Slash::Run(Command::Rooms(RoomsCmd::SetDirect {
            request: RequestId::next(),
            room: room.clone(),
            is_direct: false,
        })),
        "help" => Slash::Help,
        "devtools" => Slash::Devtools,
        "topic" if !args.is_empty() => Slash::Run(Command::Rooms(RoomsCmd::SetRoomTopic {
            request: RequestId::next(),
            room: room.clone(),
            topic: args.to_owned(),
        })),
        "topic" => usage("/topic <text>"),
        "roomname" if !args.is_empty() => Slash::Run(Command::Rooms(RoomsCmd::SetRoomName {
            request: RequestId::next(),
            room: room.clone(),
            name: args.to_owned(),
        })),
        "roomname" => usage("/roomname <name>"),
        "ignore" => match user_id(args) {
            Some(user) => Slash::Run(Command::Rooms(RoomsCmd::IgnoreUser {
                request: RequestId::next(),
                user,
            })),
            None => usage("/ignore <@user:server>"),
        },
        "unignore" => match user_id(args) {
            Some(user) => Slash::Run(Command::Rooms(RoomsCmd::UnignoreUser {
                request: RequestId::next(),
                user,
            })),
            None => usage("/unignore <@user:server>"),
        },
        _ => {
            if let Some(command) = custom
                .iter()
                .find(|command| command.name.eq_ignore_ascii_case(name))
            {
                let expanded = expand(&command.expansion.0, args, room, me, date);
                if command.send_immediately {
                    return Some(send(&expanded, default_format, TextKind::Text));
                }
                return Some(Slash::Insert(expanded));
            }
            Slash::Unknown(name.to_owned())
        }
    };
    Some(slash)
}

/// Expands the placeholders of a custom command: `{args}`, `{room}`, `{me}` and `{date}`.
pub fn expand(
    expansion: &str,
    args: &str,
    room: &RoomId,
    me: Option<&UserId>,
    date: &str,
) -> String {
    let mut out = String::with_capacity(expansion.len());
    let mut rest = expansion;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        let Some(end) = after.find('}') else {
            out.push_str(after);
            return out;
        };
        let value = match &after[1..end] {
            "args" => Some(args),
            "room" => Some(room.as_str()),
            "me" => Some(me.map(UserId::as_str).unwrap_or("")),
            "date" => Some(date),
            _ => None,
        };
        match value {
            Some(value) => out.push_str(value),
            None => out.push_str(&after[..=end]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// A message sent as `body`, in `format`.
fn send(body: &str, format: TextFormat, kind: TextKind) -> Slash {
    Slash::Send {
        body: body.to_owned(),
        format,
        kind,
    }
}

/// An effect command: the arguments, then the emoji of the effect, which starts the effect in
/// every client that shows the message. The core sends text only, so the effect's own `msgtype`
/// is not set.
fn effect(kind: Kind, args: &str, format: TextFormat) -> Slash {
    let body = if args.is_empty() {
        kind.emoji().to_owned()
    } else {
        format!("{args} {}", kind.emoji())
    };
    send(&body, format, TextKind::Text)
}

/// A face, alone or followed by the arguments.
fn face(face: &str, args: &str, format: TextFormat) -> Slash {
    let body = if args.is_empty() {
        face.to_owned()
    } else {
        format!("{face} {args}")
    };
    send(&body, format, TextKind::Text)
}

/// A message whose arguments are required: `args` as the body, else the usage `syntax`.
fn message(args: &str, syntax: &str, format: TextFormat, kind: TextKind) -> Slash {
    if args.is_empty() {
        usage(syntax)
    } else {
        send(args, format, kind)
    }
}

/// `/spoiler message`: the message in a spoiler span, its HTML escaped.
fn spoiler(args: &str) -> Slash {
    if args.is_empty() {
        return usage("/spoiler <message>");
    }
    let body = format!("<span data-mx-spoiler>{}</span>", escape(args));
    send(&body, TextFormat::Html, TextKind::Text)
}

/// `/join #alias:server` or `/join !room:server`.
fn join(args: &str) -> Slash {
    let is_target =
        (args.starts_with('#') || args.starts_with('!')) && !args.contains(char::is_whitespace);
    if !is_target {
        return usage("/join <#alias:server | !room:server>");
    }
    Slash::Run(Command::Rooms(RoomsCmd::JoinRoom {
        request: RequestId::next(),
        target: args.to_owned(),
        via: Vec::new(),
    }))
}

/// The request of a command a slash command runs, if it has one the composer toasts on failure.
pub(super) fn request_of(command: &Command) -> Option<RequestId> {
    match command {
        Command::Session(SessionCmd::SetDisplayName { request, .. }) => Some(*request),
        Command::Rooms(
            RoomsCmd::Leave { request, .. }
            | RoomsCmd::JoinRoom { request, .. }
            | RoomsCmd::KickUser { request, .. }
            | RoomsCmd::BanUser { request, .. }
            | RoomsCmd::UnbanUser { request, .. }
            | RoomsCmd::SetUserPowerLevel { request, .. }
            | RoomsCmd::SetRoomNick { request, .. }
            | RoomsCmd::SetRoomTopic { request, .. }
            | RoomsCmd::SetRoomName { request, .. }
            | RoomsCmd::SetDirect { request, .. }
            | RoomsCmd::IgnoreUser { request, .. }
            | RoomsCmd::UnignoreUser { request, .. },
        ) => Some(*request),
        _ => None,
    }
}

/// The toast for a slash command the core refused. The core sends the server's message only with
/// `ErrorKind::Other`; a refusal or a missing target gets a plain reason.
pub fn failure_text(kind: &ErrorKind) -> String {
    let reason = match kind {
        ErrorKind::Other(message) => message.clone(),
        ErrorKind::Forbidden => t!("w11-composer-command-forbidden"),
        ErrorKind::NotFound => t!("w11-composer-command-not-found"),
        _ => t!("w11-composer-command-failed-generic"),
    };
    t!("w11-composer-command-failed", reason = reason.as_str())
}

/// `/op @user level`: the power level is an integer.
fn op(args: &str, room: &RoomId) -> Slash {
    const SYNTAX: &str = "/op <@user:server> <power level>";
    let Some((user, level)) = args.split_once(char::is_whitespace) else {
        return usage(SYNTAX);
    };
    let (Some(user), Ok(level)) = (user_id(user), level.trim().parse::<i64>()) else {
        return usage(SYNTAX);
    };
    Slash::Run(Command::Rooms(RoomsCmd::SetUserPowerLevel {
        request: RequestId::next(),
        room: room.clone(),
        user,
        level,
    }))
}

/// An invalid command, with the usage line for `syntax` (its translation when it has one).
fn usage(syntax: &str) -> Slash {
    Slash::Invalid {
        usage: usage_text(syntax),
    }
}

/// The usage line for a command: translated from its `w11-slash-usage-*` key, else `syntax`.
fn usage_text(syntax: &str) -> String {
    let name = syntax.trim_start_matches('/').split_whitespace().next();
    match name {
        Some("plain") => t!("w11-slash-usage-plain"),
        Some("html") => t!("w11-slash-usage-html"),
        Some("rainbow") => t!("w11-slash-usage-rainbow"),
        Some("rainbowme") => t!("w11-slash-usage-rainbowme"),
        Some("spoiler") => t!("w11-slash-usage-spoiler"),
        Some("join") => t!("w11-slash-usage-join"),
        Some("invite") => t!("w11-slash-usage-invite"),
        Some("kick") => t!("w11-slash-usage-kick"),
        Some("ban") => t!("w11-slash-usage-ban"),
        Some("unban") => t!("w11-slash-usage-unban"),
        Some("op") => t!("w11-slash-usage-op"),
        Some("deop") => t!("w11-slash-usage-deop"),
        Some("nick") => t!("w11-slash-usage-nick"),
        Some("topic") => t!("w11-slash-usage-topic"),
        Some("roomname") => t!("w11-slash-usage-roomname"),
        Some("ignore") => t!("w11-slash-usage-ignore"),
        Some("unignore") => t!("w11-slash-usage-unignore"),
        Some("myroomnick") => t!("w11-slash-usage-myroomnick"),
        Some("roomavatar") => t!("w11-slash-usage-roomavatar"),
        _ => syntax.to_owned(),
    }
}

/// A user ID as the first word, then the optional reason.
fn user_and_reason(args: &str) -> Option<(UserId, Option<String>)> {
    let (user, reason) = match args.split_once(char::is_whitespace) {
        Some((user, reason)) => (
            user,
            Some(reason.trim()).filter(|reason| !reason.is_empty()),
        ),
        None => (args, None),
    };
    Some((user_id(user)?, reason.map(str::to_owned)))
}

/// `args` as a user ID (`@localpart:server`), or `None`.
fn user_id(args: &str) -> Option<UserId> {
    let valid = args.starts_with('@') && args.contains(':') && !args.contains(char::is_whitespace);
    valid.then(|| UserId::from(args))
}

/// `args` as an `mxc://server/media-id` content URI, or `None`.
fn mxc_uri(args: &str) -> Option<MxcUri> {
    let (server, media) = args.strip_prefix("mxc://")?.split_once('/')?;
    let valid = !server.is_empty() && !media.is_empty() && !args.contains(char::is_whitespace);
    valid.then(|| MxcUri::from(args))
}

/// Escapes text for HTML.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:example.org")
    }

    fn parse_with(text: &str) -> Option<Slash> {
        parse(text, &room(), TextFormat::Markdown)
    }

    fn sent(text: &str) -> (String, TextFormat, TextKind) {
        match parse_with(text) {
            Some(Slash::Send { body, format, kind }) => (body, format, kind),
            other => panic!("a message expected for {text:?}: {other:?}"),
        }
    }

    fn run(text: &str) -> Command {
        match parse_with(text) {
            Some(Slash::Run(command)) => command,
            other => panic!("a command expected for {text:?}: {other:?}"),
        }
    }

    #[test]
    fn parse_none_without_slash() {
        assert_eq!(parse_with("hello"), None);
        assert_eq!(parse_with(""), None);
        assert_eq!(parse_with("a /shrug"), None);
    }

    #[test]
    fn parse_double_slash_escapes() {
        assert_eq!(
            sent("//shrug"),
            ("/shrug".to_owned(), TextFormat::Markdown, TextKind::Text)
        );
        assert_eq!(sent("//x").0, "/x");
    }

    #[test]
    fn parse_shrug_prefixes() {
        assert_eq!(sent("/shrug").0, SHRUG);
        assert_eq!(sent("/shrug hi there").0, format!("{SHRUG} hi there"));
        assert_eq!(sent("/tableflip").0, TABLEFLIP);
        assert_eq!(sent("/unflip ok").0, format!("{UNFLIP} ok"));
        assert_eq!(sent("/lenny").0, LENNY);
        // The faces are text, in the composer's own format.
        assert_eq!(sent("/lenny").1, TextFormat::Markdown);
        assert_eq!(sent("/lenny").2, TextKind::Text);
    }

    #[test]
    fn parse_plain_html_rainbow_formats() {
        assert_eq!(
            sent("/plain **x**"),
            ("**x**".to_owned(), TextFormat::Plain, TextKind::Text)
        );
        assert_eq!(sent("/html <b>x</b>").1, TextFormat::Html);
        assert_eq!(
            sent("/rainbow hi"),
            ("hi".to_owned(), TextFormat::Rainbow, TextKind::Text)
        );
        assert_eq!(
            sent("/rainbowme hi"),
            ("hi".to_owned(), TextFormat::Rainbow, TextKind::Emote)
        );
        assert_eq!(
            sent("/me waves"),
            ("waves".to_owned(), TextFormat::Markdown, TextKind::Emote)
        );
        assert_eq!(sent("/me").2, TextKind::Text);
    }

    #[test]
    fn parse_effect_commands_send_their_emoji() {
        assert_eq!(sent("/confetti").0, Kind::Confetti.emoji());
        assert_eq!(
            sent("/hearts for you").0,
            format!("for you {}", Kind::Hearts.emoji())
        );
        assert_eq!(
            sent("/rainfall storm").0,
            format!("storm {}", Kind::Rainfall.emoji())
        );
        assert_eq!(sent("/fireworks").0, Kind::Fireworks.emoji());
        assert_eq!(sent("/snowfall").0, Kind::Snowfall.emoji());
        assert_eq!(sent("/spaceinvaders").0, Kind::SpaceInvaders.emoji());
        assert_eq!(sent("/hearts").1, TextFormat::Markdown);
        assert_eq!(sent("/hearts").2, TextKind::Text);
    }

    #[test]
    fn effect_commands_start_their_effect_from_the_body() {
        for kind in Kind::ALL {
            let (body, _, _) = sent(&format!("/{} hi", kind.command()));
            assert_eq!(crate::widgets::effects::detect(None, &body), Some(kind));
        }
    }

    #[test]
    fn parse_spoiler_escapes_html() {
        let (body, format, kind) = sent("/spoiler <b>x</b> & y");
        assert_eq!(format, TextFormat::Html);
        assert_eq!(kind, TextKind::Text);
        assert_eq!(
            body,
            "<span data-mx-spoiler>&lt;b&gt;x&lt;/b&gt; &amp; y</span>"
        );
    }

    #[test]
    fn parse_room_commands_map() {
        assert!(matches!(
            run("/join #general:example.org"),
            Command::Rooms(RoomsCmd::JoinRoom { target, via, .. })
                if target == "#general:example.org" && via.is_empty()
        ));
        assert!(matches!(
            run("/part"),
            Command::Rooms(RoomsCmd::Leave { room, .. }) if room == self::room()
        ));
        assert!(matches!(
            run("/leave"),
            Command::Rooms(RoomsCmd::Leave { room, .. }) if room == self::room()
        ));
        assert_eq!(
            parse_with("/invite @alice:example.org welcome"),
            Some(Slash::Invite {
                user: UserId::from("@alice:example.org"),
                reason: Some("welcome".to_owned()),
            })
        );
        assert!(matches!(
            run("/op @alice:example.org 50"),
            Command::Rooms(RoomsCmd::SetUserPowerLevel { user, level: 50, .. })
                if user.as_str() == "@alice:example.org"
        ));
        assert!(matches!(
            run("/deop @alice:example.org"),
            Command::Rooms(RoomsCmd::SetUserPowerLevel { level: 0, .. })
        ));
        assert!(matches!(
            run("/nick Alice"),
            Command::Session(SessionCmd::SetDisplayName { name, .. }) if name == "Alice"
        ));
        assert!(matches!(
            run("/topic all hands"),
            Command::Rooms(RoomsCmd::SetRoomTopic { topic, .. }) if topic == "all hands"
        ));
        assert!(matches!(
            run("/kick @bob:example.org spam"),
            Command::Rooms(RoomsCmd::KickUser { reason: Some(reason), .. }) if reason == "spam"
        ));
    }

    #[test]
    fn parse_missing_args_is_invalid() {
        for text in [
            "/join",
            "/op @alice:example.org",
            "/op @alice:example.org many",
            "/nick",
            "/ban bob",
            "/topic",
            "/html",
        ] {
            assert!(
                matches!(parse_with(text), Some(Slash::Invalid { .. })),
                "{text}: {:?}",
                parse_with(text)
            );
        }
    }

    #[test]
    fn parse_unknown_command() {
        assert_eq!(
            parse_with("/frobnicate now"),
            Some(Slash::Unknown("frobnicate".to_owned()))
        );
        assert_eq!(parse_with("/help"), Some(Slash::Help));
    }

    #[test]
    fn myroomnick_sets_room_nick() {
        assert!(matches!(
            run("/myroomnick Alice in Wonderland"),
            Command::Rooms(RoomsCmd::SetRoomNick { room, name: Some(name), .. })
                if room == self::room() && name == "Alice in Wonderland"
        ));
    }

    #[test]
    fn myroomnick_without_name_is_invalid() {
        assert!(matches!(
            parse_with("/myroomnick"),
            Some(Slash::Invalid { usage }) if usage == "/myroomnick <display_name>"
        ));
    }

    #[test]
    fn converttodm_marks_direct() {
        assert!(matches!(
            run("/converttodm"),
            Command::Rooms(RoomsCmd::SetDirect {
                is_direct: true,
                ..
            })
        ));
    }

    #[test]
    fn converttoroom_unmarks_direct() {
        assert!(matches!(
            run("/converttoroom"),
            Command::Rooms(RoomsCmd::SetDirect {
                is_direct: false,
                ..
            })
        ));
    }

    #[test]
    fn roomavatar_asks_picker() {
        assert_eq!(parse_with("/roomavatar"), Some(Slash::PickRoomAvatar));
    }

    #[test]
    fn roomavatar_with_mxc_sets_url() {
        assert_eq!(
            parse_with("/roomavatar mxc://example.org/abc123"),
            Some(Slash::SetRoomAvatarUrl(MxcUri::from(
                "mxc://example.org/abc123"
            )))
        );
    }

    #[test]
    fn roomavatar_with_other_args_shows_usage() {
        for text in [
            "/roomavatar cat.png",
            "/roomavatar https://example.org/cat.png",
            "/roomavatar mxc://example.org",
            "/roomavatar mxc://example.org/",
            "/roomavatar mxc:///abc123",
            "/roomavatar mxc://example.org/a b",
        ] {
            match parse_with(text) {
                Some(Slash::Invalid { usage }) => {
                    assert_eq!(usage, usage_text("/roomavatar [mxc://server/id]"), "{text}");
                }
                other => panic!("usage expected for {text:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn help_shows_help() {
        assert_eq!(parse_with("/help"), Some(Slash::Help));
        assert_eq!(parse_with("/help me"), Some(Slash::Help));
    }

    #[test]
    fn devtools_parses() {
        assert_eq!(parse_with("/devtools"), Some(Slash::Devtools));
        // The arguments are ignored.
        assert_eq!(parse_with("/devtools x"), Some(Slash::Devtools));
    }
}
