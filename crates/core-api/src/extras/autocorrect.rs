//! Autocorrect settings and matches, and the deleted messages the logger keeps.

use super::*;

/// The server of the Autocorrect feature when none was set.
pub const AUTOCORRECT_DEFAULT_SERVER: &str = "http://127.0.0.1:8091";
/// The language of the Autocorrect checks when none was set: `auto` lets the server detect it.
pub const AUTOCORRECT_DEFAULT_LANGUAGE: &str = "auto";
/// The shortest text checked, in characters once trimmed. A shorter text is not sent.
pub const AUTOCORRECT_MIN_CHARS: usize = 3;
/// The longest text checked, in characters. A longer text is not sent.
pub const AUTOCORRECT_MAX_CHARS: usize = 20_000;

/// Composer text: the text sent to be checked, or the matched text of an ignored match. Its `Debug`
/// prints `<redacted>`, so a logged command never shows what the user wrote.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComposerText(pub String);

impl std::fmt::Debug for ComposerText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// The URL of the LanguageTool server. Its `Debug` prints the scheme and the host only: no user
/// name, password, path or query.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ServerUrl(pub String);

impl std::fmt::Debug for ServerUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0.split_once("://") {
            Some((scheme, rest)) => {
                let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
                let host = authority
                    .rsplit_once('@')
                    .map_or(authority, |(_, host)| host);
                write!(f, "ServerUrl({scheme}://{host})")
            }
            None => f.write_str("ServerUrl(<not a URL>)"),
        }
    }
}

/// The user name sent with the LanguageTool checks. Its `Debug` prints the length only.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Username(pub String);

impl std::fmt::Debug for Username {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Username(<{} chars>)", self.0.chars().count())
    }
}

/// What a match is about: a spelling mistake (shown in red) or anything else (shown in blue).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutocorrectKind {
    /// A word the server does not know (its issue type is `misspelling`, or its category is
    /// `TYPOS`).
    Spelling,
    /// A grammar, style or punctuation problem.
    Grammar,
}

/// A match the account chose to ignore for a rule. Its `Debug` never shows the text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocorrectIgnored {
    /// The rule ID of the match.
    pub rule: String,
    /// The matched text the rule is ignored on.
    pub text: ComposerText,
}

/// The settings of the Autocorrect feature, as the UI sees them. The API key is not in them: only
/// whether one is stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocorrectSettings {
    /// The LanguageTool server, without the `/v2` path.
    pub server_url: ServerUrl,
    /// The language code, or `auto`.
    pub language: String,
    /// The user name sent with the checks, empty when none.
    pub username: Username,
    /// Whether the native spellcheck of the composer is turned off while Autocorrect is on.
    pub native_spellcheck_off: bool,
    /// Whether an API key is stored in the keyring for the account.
    pub has_api_key: bool,
    /// The ignored matches, sorted by rule then text.
    pub ignored: Vec<AutocorrectIgnored>,
    /// The disabled rule IDs, sorted.
    pub disabled_rules: Vec<String>,
}

/// A problem found in a checked text. `start` and `end` are UTF-8 byte offsets into the checked
/// text (`end` is excluded), on character boundaries. Its `Debug` prints the offsets, the kind, the
/// rule ID and the number of replacements, never the message or the replacements.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocorrectMatch {
    /// The byte offset where the problem starts.
    pub start: usize,
    /// The byte offset where the problem ends, excluded.
    pub end: usize,
    /// Whether the problem is a spelling mistake or something else.
    pub kind: AutocorrectKind,
    /// The rule ID, for ignoring or disabling the rule.
    pub rule: String,
    /// The explanation given by the server.
    pub message: String,
    /// The suggested replacements, at most five, best first.
    pub replacements: Vec<String>,
}

impl std::fmt::Debug for AutocorrectMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutocorrectMatch")
            .field("start", &self.start)
            .field("end", &self.end)
            .field("kind", &self.kind)
            .field("rule", &self.rule)
            .field("replacements", &self.replacements.len())
            .finish()
    }
}

/// The smallest number of messages the message log keeps (`SetLoggerLimits` is clamped to it).
pub const LOGGER_LIMIT_MIN: u32 = 100;
/// The largest number of messages the message log keeps (`SetLoggerLimits` is clamped to it).
pub const LOGGER_LIMIT_MAX: u32 = 20_000;
/// The number of messages kept when no limit was set.
pub const LOGGER_DEFAULT_ENTRIES: u32 = 2000;
/// The number of characters kept per body (text and HTML) when no limit was set.
pub const LOGGER_DEFAULT_BODY: u32 = 5000;

/// A redacted message the logger kept, with the text it had. Its `Debug` prints the IDs and the
/// body length, never the text.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct DeletedMessage {
    /// The room of the message.
    pub room: RoomId,
    /// The redacted message.
    pub event: EventId,
    /// The sender of the message.
    pub sender: UserId,
    /// The plain text of the message as kept (cut to the body limit).
    pub body: String,
    /// The HTML of the message as kept, when its format is HTML and it was within the limit.
    pub formatted_body: Option<String>,
    /// When the message was sent (`origin_server_ts`), in milliseconds since the Unix epoch.
    pub ts_ms: u64,
}

impl std::fmt::Debug for DeletedMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeletedMessage")
            .field("room", &self.room)
            .field("event", &self.event)
            .field("sender", &self.sender)
            .field("body_len", &self.body.len())
            .field("has_formatted_body", &self.formatted_body.is_some())
            .field("ts_ms", &self.ts_ms)
            .finish()
    }
}
