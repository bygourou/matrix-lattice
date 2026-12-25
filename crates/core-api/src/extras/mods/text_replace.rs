//! Text replace: the account's rules, applied to a message just before it is sent.

use super::*;

/// Commands of the Text replace mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TextReplaceCmd {
    /// Reads the text replacement rules of the account, in list order: answered with
    /// [`TextReplaceEvt::Rules`]. The rules are kept whether the TextReplace feature is on or not.
    List {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Adds a rule at the end of the list. Answered with [`TextReplaceEvt::Rules`] (the list after
    /// the change). `FeatureOff` while the TextReplace feature is off; the pattern is 1 to
    /// [`TEXT_RULE_PATTERN_MAX_CHARS`] characters, the replacement at most
    /// [`TEXT_RULE_REPLACEMENT_MAX_CHARS`], and an account keeps at most [`TEXT_RULES_MAX`] rules.
    Add {
        /// Correlates the answer.
        request: RequestId,
        /// The text to find, or the regular expression.
        pattern: RuleText,
        /// The text put in place of each match.
        replacement: RuleText,
        /// Whether the pattern is a regular expression.
        regex: bool,
    },
    /// Changes a rule, keeping its place. Answered with [`TextReplaceEvt::Rules`]. The limits of
    /// [`TextReplaceCmd::Add`] apply, and the feature must be on.
    Update {
        /// Correlates the answer.
        request: RequestId,
        /// The rule to change.
        id: u64,
        /// The new text to find, or regular expression.
        pattern: RuleText,
        /// The new replacement.
        replacement: RuleText,
        /// Whether the new pattern is a regular expression.
        regex: bool,
        /// Whether the rule is applied.
        enabled: bool,
    },
    /// Removes a rule. Answered with [`TextReplaceEvt::Rules`].
    Remove {
        /// Correlates the answer.
        request: RequestId,
        /// The rule to remove.
        id: u64,
    },
    /// Moves a rule one place up (`up`) or down in the list; a rule already at the edge stays
    /// where it is. Answered with [`TextReplaceEvt::Rules`].
    Move {
        /// Correlates the answer.
        request: RequestId,
        /// The rule to move.
        id: u64,
        /// `true` to move it up (earlier, applied before), `false` to move it down.
        up: bool,
    },
}

/// Events of the Text replace mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TextReplaceEvt {
    /// The text replacement rules of the account, in list order. `request` is `Some` when it
    /// answers a command. It is `None` when pushed after login, or empty at logout.
    Rules {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The rules, in the order they apply.
        rules: Vec<TextRule>,
    },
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
