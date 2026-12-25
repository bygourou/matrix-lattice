//! Extras events (core to the UI) and the mute, subscription and text-rule types they carry.

use super::*;

/// Events from the extras area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExtrasEvt {
    /// Answer to [`ExtrasCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// The enabled features of the account. `request` is `Some` when it answers a command, and
    /// `None` when it is pushed after the store of a newly logged-in account opens.
    Features {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The enabled features, in [`FeatureId::ALL`] order.
        enabled: Vec<FeatureId>,
    },
    /// The hidden rooms of the account, sorted by name (case-insensitive) then by ID. `request`
    /// is `Some` when it answers a command, and `None` when it is pushed after login (or cleared
    /// at logout).
    HiddenRooms {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The hidden rooms, sorted by name then ID.
        rooms: Vec<HiddenRoom>,
    },
    /// The pinned rooms of the account, in pin order. `request` is `Some` when it answers a
    /// command, and `None` when it is pushed: after login, at logout (with an empty list), and
    /// when a room info update of a pinned room changes its summary. A pinned room that is not
    /// joined is left out.
    PinnedRooms {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The pinned rooms, in pin order.
        rooms: Vec<PinnedRoom>,
    },
    /// The hidden room list sections of the account, in [`RoomListSection::ALL`] order. `request`
    /// is `Some` when it answers a command, and `None` when it is pushed after login (or empty
    /// at logout).
    RoomListSections {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The hidden sections, in [`RoomListSection::ALL`] order.
        hidden: Vec<RoomListSection>,
    },
    /// The saved messages of the account, newest saved first. `request` is `Some` when it answers
    /// a command, and `None` when it is pushed after login (or empty at logout).
    SavedMessages {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The saved messages, newest saved first.
        messages: Vec<SavedMessage>,
    },
    /// The GIF settings of the account. `request` is `Some` when it answers a command, and `None`
    /// when it is pushed after login, or at logout (default provider, no keys, no favourites).
    /// Keys never leave the core: only the providers that have one are listed.
    GifSettings {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The provider the account uses.
        provider: GifProvider,
        /// The providers with a non-empty API key stored, in [`GifProvider::ALL`] order.
        has_key: Vec<GifProvider>,
        /// The favourite GIFs of all providers, newest added first.
        favourites: Vec<Gif>,
    },
    /// The results of a GIF search, in the order the provider gave them.
    GifResults {
        /// The request being answered.
        request: RequestId,
        /// The provider that answered.
        provider: GifProvider,
        /// The trimmed query that was searched.
        query: String,
        /// The GIFs or images found; items without a usable `https://` image are left out.
        gifs: Vec<Gif>,
    },
    /// The bytes of a GIF image asked by [`ExtrasCmd::FetchGifPreview`].
    GifPreview {
        /// The request being answered.
        request: RequestId,
        /// The URL that was fetched.
        url: String,
        /// The image bytes, at most 10 MiB.
        bytes: Vec<u8>,
    },
    /// The full image of a GIF asked by [`ExtrasCmd::DownloadGif`], ready to send.
    GifFile {
        /// The request being answered.
        request: RequestId,
        /// A file name made of the GIF ID and the extension of its MIME type (`gif`, `webp`,
        /// `jpg` or `png`).
        name: String,
        /// The MIME type of the image (`image/gif`, `image/webp`, `image/jpeg` or `image/png`).
        mime: String,
        /// The image bytes, at most 20 MiB.
        bytes: GifBytes,
    },
    /// The forced presence mode of the account. `request` is `Some` when it answers a command, and
    /// `None` when it is pushed after login, or at logout (`Automatic`).
    StatusMode {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The mode the account forces.
        mode: StatusMode,
    },
    /// The choices of the mods of the account, every choice in [`ModChoice::ALL`] order. `request`
    /// is `Some` when it answers a command, and `None` when it is pushed after login, or at logout
    /// (empty: the UI then shows the defaults).
    Choices {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The value of each choice of the account.
        choices: Vec<(ModChoice, String)>,
    },
    /// A message the logger kept was redacted: the original text is shown instead of "Message
    /// deleted". `request` is always `None` (pushed by the logger, not an answer).
    Deleted {
        /// Always `None`: the event is pushed, not answered.
        request: Option<RequestId>,
        /// The redacted message, with the text the logger kept.
        message: DeletedMessage,
    },
    /// The deleted messages kept by the logger, newest first. `request` is `Some` when it answers a
    /// command, and `None` when it is pushed after login (or empty at logout).
    DeletedMessages {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The deleted messages, newest first.
        messages: Vec<DeletedMessage>,
    },
    /// The limits of the message log. `request` is `Some` when it answers a command, and `None`
    /// when it is pushed after login (or at logout, with the defaults).
    LoggerLimits {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The number of messages kept.
        max_entries: u32,
        /// The number of characters kept per body.
        max_body: u32,
    },
    /// The message subscriptions of the account, in creation order. `request` is `Some` when it
    /// answers a command. It is `None` when pushed after login, when the MessageSubscriptions
    /// feature changes, when a match changes, or empty at logout.
    Subscriptions {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The subscriptions, with their counts.
        subscriptions: Vec<Subscription>,
    },
    /// The matches of one subscription, newest first, within its look-back window.
    SubscriptionMatches {
        /// The request being answered.
        request: RequestId,
        /// The subscription.
        id: u64,
        /// The matches, newest first.
        matches: Vec<SubscriptionMatch>,
    },
    /// The settings of the Autocorrect feature, after a read or a change.
    AutocorrectSettings {
        /// The request being answered.
        request: RequestId,
        /// The settings.
        settings: AutocorrectSettings,
    },
    /// The problems found in a checked text: answer to [`ExtrasCmd::CheckText`].
    AutocorrectMatches {
        /// The request being answered.
        request: RequestId,
        /// The matches, in the order the server gave them.
        matches: Vec<AutocorrectMatch>,
    },
    /// The themes of the account, in list order. `request` is `Some` when it answers a command. It
    /// is `None` when pushed after login, or empty at logout.
    Themes {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The themes, in list order.
        themes: Vec<StoredTheme>,
    },
    /// The text of a theme fetched from a URL: answer to [`ExtrasCmd::FetchThemeUrl`].
    ThemeText {
        /// The request being answered.
        request: RequestId,
        /// The theme text, as the server sent it.
        json: ThemeText,
    },
    /// The timed mutes of the account, sorted by room ID. `request` is `Some` when it answers a
    /// mute command. It is `None` when pushed after login, after a mute ends by itself, or empty at
    /// logout.
    TimedMutes {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The timed mutes still in force.
        mutes: Vec<TimedMute>,
    },
    /// The text replacement rules of the account, in list order. `request` is `Some` when it
    /// answers a command. It is `None` when pushed after login, or empty at logout.
    TextRules {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The rules, in the order they apply.
        rules: Vec<TextRule>,
    },
    /// The private user notes of the account, sorted by user ID. `request` is `Some` when it
    /// answers a command, and `None` when it is pushed after login, after a sync change, or empty
    /// at logout.
    UserNotes {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The notes, sorted by user ID.
        notes: Vec<UserNote>,
    },
    /// Answer to [`ExtrasCmd::GetCodePreview`]. `preview` is `None` when the link is not a code
    /// link, has nothing to show, or its host is rate limited.
    CodePreview {
        /// The request being answered.
        request: RequestId,
        /// The link asked for.
        url: String,
        /// What the code host knows about the link, if anything.
        preview: Option<CodePreview>,
    },
    /// The settings of the code link previews: the built-in hosts and the user-added GitLab hosts.
    CodePreviewSettings {
        /// The request being answered.
        request: RequestId,
        /// The hosts, built-in first, then the user-added ones in insertion order.
        hosts: Vec<CodeHost>,
    },
    /// The settings of the Split long messages feature, after a read or a change.
    SplitSettings {
        /// The request being answered.
        request: RequestId,
        /// The settings.
        settings: SplitSettings,
    },
    /// The custom commands of the account, in list order. `request` is `Some` when it answers a
    /// command. It is `None` when pushed after login, or empty at logout.
    CustomCommands {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The commands, in list order.
        commands: Vec<CustomCommand>,
    },
    /// The custom notification sounds of the account. `request` is `Some` when it answers a
    /// command, `None` when pushed after login, at logout (defaults), or after the feature changes.
    NotificationSounds {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The settings of the custom notification sounds.
        settings: NotificationSoundSettings,
    },
}

/// How long a room is muted by [`ExtrasCmd::MuteRoom`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MuteDuration {
    /// One hour.
    OneHour,
    /// Eight hours.
    EightHours,
    /// Twenty-four hours.
    TwentyFourHours,
    /// Until the user turns the notifications back on.
    Forever,
}

impl MuteDuration {
    /// The length of the mute in milliseconds, `None` for [`MuteDuration::Forever`].
    pub fn millis(self) -> Option<u64> {
        match self {
            Self::OneHour => Some(60 * 60 * 1000),
            Self::EightHours => Some(8 * 60 * 60 * 1000),
            Self::TwentyFourHours => Some(24 * 60 * 60 * 1000),
            Self::Forever => None,
        }
    }
}

/// A room muted for a time by the account (TimedMute).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedMute {
    /// The muted room.
    pub room: RoomId,
    /// When the mute ends, in milliseconds since the Unix epoch. `None` until the user turns the
    /// notifications back on.
    pub until_ms: Option<u64>,
}

/// The look-back of a new subscription when the UI does not choose one, in days.
pub const SUBSCRIPTION_DEFAULT_DAYS: u32 = 7;
/// The longest word of a subscription, in characters, once trimmed.
pub const SUBSCRIPTION_WORD_MAX_CHARS: u32 = 100;

/// A word the account follows in one room (MessageSubscriptions). The counts are for the look-back
/// window of the subscription. Its `Debug` prints the IDs and the word length, never the word.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    /// The subscription's ID, for the other commands.
    pub id: u64,
    /// The room the word is followed in.
    pub room: RoomId,
    /// The name of the room, or its ID when the client does not know the name.
    pub room_name: String,
    /// The word as it was added (trimmed, the case kept).
    pub word: SubscriptionWord,
    /// The look-back, in days: `0` means no limit.
    pub days: u32,
    /// The matches within the window.
    pub total: u32,
    /// The matches within the window that arrived after the subscription was last marked seen.
    pub new: u32,
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription")
            .field("id", &self.id)
            .field("room", &self.room)
            .field("word_len", &self.word.0.chars().count())
            .field("days", &self.days)
            .field("total", &self.total)
            .field("new", &self.new)
            .finish()
    }
}

/// A message that matched a subscription. Its `Debug` prints the IDs and the body length, never
/// the text.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscriptionMatch {
    /// The matching message (for an edit: the original message, with the edited text).
    pub event: EventId,
    /// The room of the message.
    pub room: RoomId,
    /// The sender of the message.
    pub sender: UserId,
    /// The display name of the sender in the room, when the client knows it.
    pub sender_name: Option<String>,
    /// The plain text, cut to the first 2000 characters.
    pub body: String,
    /// When the message was sent (`origin_server_ts`), in milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
}

impl std::fmt::Debug for SubscriptionMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubscriptionMatch")
            .field("event", &self.event)
            .field("room", &self.room)
            .field("sender", &self.sender)
            .field("has_sender_name", &self.sender_name.is_some())
            .field("body_len", &self.body.chars().count())
            .field("timestamp_ms", &self.timestamp_ms)
            .finish()
    }
}

/// The longest pattern of a text rule, in characters. A pattern is never trimmed.
pub const TEXT_RULE_PATTERN_MAX_CHARS: u32 = 200;
/// The longest replacement of a text rule, in characters.
pub const TEXT_RULE_REPLACEMENT_MAX_CHARS: u32 = 1000;
/// The most text rules an account keeps.
pub const TEXT_RULES_MAX: u32 = 100;

/// The pattern or the replacement of a text rule. Its `Debug` prints `<redacted>`, so a logged
/// command or event never shows the text the user wrote.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RuleText(pub String);

impl std::fmt::Debug for RuleText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A text replacement rule of the account (TextReplace). Rules apply in list order, each on the
/// result of the previous one. The pattern is a literal text, or a regular expression when `regex`
/// is set (the UI compiles it; the core does not check its syntax). A disabled rule is kept but not
/// applied. Its `Debug` prints the IDs and the flags, never the texts.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRule {
    /// The rule's ID, for the other commands.
    pub id: u64,
    /// The text to find, or the regular expression.
    pub pattern: RuleText,
    /// The text put in place of each match. `$1`-style groups when `regex` is set.
    pub replacement: RuleText,
    /// Whether the pattern is a regular expression.
    pub regex: bool,
    /// Whether the rule is applied.
    pub enabled: bool,
}

impl std::fmt::Debug for TextRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextRule")
            .field("id", &self.id)
            .field("pattern_len", &self.pattern.0.chars().count())
            .field("replacement_len", &self.replacement.0.chars().count())
            .field("regex", &self.regex)
            .field("enabled", &self.enabled)
            .finish()
    }
}
