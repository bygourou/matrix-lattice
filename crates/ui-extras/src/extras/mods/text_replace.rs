//! The Text replace mod (W10 6.10): the account's rules, each a pattern and its replacement (plain
//! text, or a regular expression), applied to the text of the composers just before it is sent
//! (see [`text_mods::replace`]). The core keeps the rules whether the feature is on or not; the
//! settings page changes them only while it is on.
//!
//! The rules are compiled when the list arrives or when the feature changes, never per frame.
//! [`State::revision`] counts those compilations, so the app gives the composers the rules again
//! only when they changed.
//!
//! The typed text and the rules' texts are never printed: [`State`] and [`Message`] show their
//! lengths, and the core's [`RuleText`] prints its length only.

use std::fmt;

use crate::theme::fonts::text;
use core_api::extras::{
    ModEvt, RuleText, TEXT_RULE_PATTERN_MAX_CHARS, TEXT_RULE_REPLACEMENT_MAX_CHARS, TEXT_RULES_MAX,
    TextReplaceCmd, TextReplaceEvt, TextRule,
};
use core_api::{Area, Command, ErrorKind, Event, ExtrasEvt, FeatureId, RequestId};
use iced::widget::{column, row};
use iced::{Element, Length, Task};

use super::UiMod;

use super::super::text_mods::{self, CompiledRule, RuleError};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::text_field::text_field;
use crate::widgets::toggle::toggle;

/// Screen state of the Text replace mod.
#[derive(Default)]
pub struct State {
    /// Whether the TextReplace feature is on. Off: the rules are listed but neither applied nor
    /// changed.
    feature_on: bool,
    /// The rules in list order, as the core last answered (or as changed since). `None` until the
    /// first answer.
    rules: Option<Vec<TextRule>>,
    /// Whether the last read of the rules failed: the list is then not known.
    failed: bool,
    /// The compiled enabled rules, applied to the composed text.
    compiled: Vec<CompiledRule>,
    /// The enabled rules that cannot be used, each with its ID and reason.
    failures: Vec<(u64, RuleError)>,
    /// How many times the compiled rules were rebuilt.
    revision: u64,
    /// The change requests awaiting an answer.
    pending: Vec<RequestId>,
    /// The last request queued (a read or a change): only its answer replaces the list.
    latest: Option<RequestId>,
    /// Whether the last change failed. A list answer clears it, except the refetch that follows a
    /// failed change: the stored list is then shown with the error.
    error: bool,
    /// The read queued after a failed change, whose answer keeps the error on screen.
    refetch: Option<RequestId>,
    /// The add of the form awaiting its answer. The form is cleared only when the add succeeds.
    add_request: Option<RequestId>,
    /// The pattern typed in the add form.
    pattern: String,
    /// The replacement typed in the add form.
    replacement: String,
    /// Whether the pattern of the add form is a regular expression.
    regex: bool,
    /// The reason the pattern of the add form is not a usable regular expression, if it is not.
    form_error: Option<RuleError>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("State")
            .field("feature_on", &self.feature_on)
            .field("rules_len", &self.rules.as_ref().map(Vec::len))
            .field("failed", &self.failed)
            .field("compiled_len", &self.compiled.len())
            .field("revision", &self.revision)
            .field("pending", &self.pending)
            .field("latest", &self.latest)
            .field("error", &self.error)
            .field("refetch", &self.refetch)
            .field("add_pending", &self.add_request.is_some())
            .field("pattern_len", &self.pattern.len())
            .field("replacement_len", &self.replacement.len())
            .field("regex", &self.regex)
            .field("outbox_len", &self.outbox.len())
            .finish()
    }
}

/// Messages of the Text replace page. The typed texts are printed as their length, by the
/// core's [`RuleText`].
#[derive(Clone, Debug)]
pub enum Message {
    /// The user typed the pattern of the add form.
    PatternInput(RuleText),
    /// The user typed the replacement of the add form.
    ReplacementInput(RuleText),
    /// The user switched the regular expression flag of the add form.
    RegexToggle(bool),
    /// The user chose Add.
    Add,
    /// The user switched a rule on or off.
    Toggle(u64, bool),
    /// The user moved a rule up the list.
    MoveUp(u64),
    /// The user moved a rule down the list.
    MoveDown(u64),
    /// The user chose Delete on a rule.
    Remove(u64),
}

impl UiMod for State {
    type Message = Message;
    const FEATURE: FeatureId = FeatureId::TextReplace;
    const SETTINGS_PAGE: bool = true;

    /// The rules are read when the feature is on and they are not known yet. The compiled rules
    /// change at once.
    fn feature_changed(&mut self, on: bool) {
        self.feature_on = on;
        if on && self.rules.is_none() && self.latest.is_none() {
            self.read();
        }
        self.recompute();
    }

    fn on_event(&mut self, event: &Event) {
        match event {
            Event::Extras(ExtrasEvt::Mod(ModEvt::TextReplace(TextReplaceEvt::Rules {
                request,
                rules,
            }))) => self.on_list(*request, rules),
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind,
            } if self.awaits(*request) => self.on_error(*request, kind),
            _ => {}
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.apply(message);
        Task::none()
    }

    fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// The compiled rules stop being applied: the revision goes on, so the composers drop them.
    fn reset(&mut self) {
        let revision = self.revision + 1;
        *self = Self {
            revision,
            ..Self::default()
        };
    }

    fn settings_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        self.view(tokens)
    }
}

impl State {
    /// The compiled enabled rules, in list order.
    pub fn compiled(&self) -> &[CompiledRule] {
        &self.compiled
    }

    /// The number of times the compiled rules were rebuilt: it changes when they change.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether `request` is a request of this mod still awaiting its answer.
    fn awaits(&self, request: RequestId) -> bool {
        self.pending.contains(&request) || self.latest == Some(request)
    }

    /// Rebuilds the compiled rules from the list, when the feature is on and the list is known.
    fn recompute(&mut self) {
        let (compiled, failures) = match (&self.rules, self.feature_on) {
            (Some(rules), true) => text_mods::compile(rules),
            _ => (Vec::new(), Vec::new()),
        };
        self.compiled = compiled;
        self.failures = failures;
        self.revision += 1;
    }

    /// Queues the read of the rules; its answer is the latest request.
    fn read(&mut self) {
        let request = RequestId::next();
        self.latest = Some(request);
        self.outbox.push(TextReplaceCmd::List { request }.into());
    }

    /// Queues a change; its answer replaces the list when it is the latest request. Returns the
    /// request, to follow its answer.
    fn queue_change(&mut self, make: impl FnOnce(RequestId) -> TextReplaceCmd) -> RequestId {
        let request = RequestId::next();
        self.pending.push(request);
        self.latest = Some(request);
        self.outbox.push(make(request).into());
        request
    }

    /// Answer to a read or a change of the rules. Only the latest request's answer replaces the
    /// list. A push (no request) replaces it only while no change is in flight, and an empty push
    /// (logout) always does. The answer to the add of the form clears the form, even when a later
    /// change has made it stale.
    fn on_list(&mut self, request: Option<RequestId>, rules: &[TextRule]) {
        if self.add_request.is_some() && self.add_request == request {
            self.add_request = None;
            self.clear_form();
        }
        match request {
            Some(request) => {
                self.pending.retain(|pending| *pending != request);
                if self.latest != Some(request) {
                    return;
                }
                self.latest = None;
            }
            None => {
                if !self.pending.is_empty() && !rules.is_empty() {
                    return;
                }
            }
        }
        let refetch_answer = request.is_some() && request == self.refetch;
        if !refetch_answer {
            self.error = false;
        }
        self.failed = false;
        self.rules = Some(rules.to_vec());
        self.recompute();
    }

    /// A request failed. A failed change shows its error and queues one read, to show the stored
    /// list again. A failed add keeps the form as typed. A failed read shows the list as not loaded.
    fn on_error(&mut self, request: RequestId, _kind: &ErrorKind) {
        self.pending.retain(|pending| *pending != request);
        if self.add_request == Some(request) {
            self.add_request = None;
            self.error = true;
        }
        if self.latest != Some(request) {
            return;
        }
        self.latest = None;
        self.error = true;
        if self.rules.is_none() {
            self.failed = true;
        } else {
            self.read();
            self.refetch = self.latest;
        }
    }

    /// Whether the add form can be sent: the feature is on, the list is known and not full, no add
    /// is awaiting its answer, and the pattern and replacement are usable.
    fn can_add(&self) -> bool {
        self.feature_on
            && self
                .rules
                .as_ref()
                .is_some_and(|rules| rules.len() < TEXT_RULES_MAX as usize)
            && self.add_request.is_none()
            && !self.pattern.is_empty()
            && self.pattern.chars().count() <= TEXT_RULE_PATTERN_MAX_CHARS as usize
            && self.replacement.chars().count() <= TEXT_RULE_REPLACEMENT_MAX_CHARS as usize
            && self.form_error.is_none()
    }

    /// Empties the add form.
    fn clear_form(&mut self) {
        self.pattern.clear();
        self.replacement.clear();
        self.regex = false;
        self.form_error = None;
    }

    /// Checks the pattern of the add form when it is a regular expression.
    fn check_form(&mut self) {
        self.form_error = if self.regex && !self.pattern.is_empty() {
            text_mods::check_pattern(&self.pattern)
        } else {
            None
        };
    }

    /// Handles a message of the page.
    fn apply(&mut self, message: Message) {
        match message {
            Message::PatternInput(pattern) => {
                self.pattern = pattern.0;
                self.check_form();
            }
            Message::ReplacementInput(replacement) => self.replacement = replacement.0,
            Message::RegexToggle(on) => {
                self.regex = on;
                self.check_form();
            }
            Message::Add => self.add(),
            Message::Toggle(id, on) => self.update_rule(id, on),
            Message::MoveUp(id) => self.move_rule(id, true),
            Message::MoveDown(id) => self.move_rule(id, false),
            Message::Remove(id) => self.remove(id),
        }
    }

    /// Queues the add of the form. The form keeps what was typed until the answer: it is cleared
    /// when the add succeeds and kept when it fails.
    fn add(&mut self) {
        if !self.can_add() {
            return;
        }
        let pattern = RuleText(self.pattern.clone());
        let replacement = RuleText(self.replacement.clone());
        let regex = self.regex;
        let request = self.queue_change(|request| TextReplaceCmd::Add {
            request,
            pattern,
            replacement,
            regex,
        });
        self.add_request = Some(request);
    }

    /// Queues the change of a rule's switch, keeping its texts.
    fn update_rule(&mut self, id: u64, enabled: bool) {
        if !self.feature_on {
            return;
        }
        let Some(rule) = self
            .rules
            .as_ref()
            .and_then(|rules| rules.iter().find(|rule| rule.id == id))
        else {
            return;
        };
        let pattern = rule.pattern.clone();
        let replacement = rule.replacement.clone();
        let regex = rule.regex;
        self.queue_change(|request| TextReplaceCmd::Update {
            request,
            id,
            pattern,
            replacement,
            regex,
            enabled,
        });
    }

    /// Queues the move of a rule one place up or down.
    fn move_rule(&mut self, id: u64, up: bool) {
        if self.feature_on && self.rules.is_some() {
            self.queue_change(|request| TextReplaceCmd::Move { request, id, up });
        }
    }

    /// Queues the delete of a rule.
    fn remove(&mut self, id: u64) {
        if self.feature_on && self.rules.is_some() {
            self.queue_change(|request| TextReplaceCmd::Remove { request, id });
        }
    }

    /// Renders the page: the intro, the rules with their switch, their moves and their delete,
    /// then the add form.
    fn view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-text-replace-intro"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        if !self.feature_on {
            lines.push(
                text(t!("w10-text-replace-off"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        match &self.rules {
            None if self.failed => lines.push(critical(tokens, t!("w10-text-replace-failed"))),
            None => lines.push(
                text(t!("w10-text-replace-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            ),
            Some(rules) if rules.is_empty() => lines.push(
                text(t!("w10-text-replace-none"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            ),
            Some(rules) => {
                for rule in rules {
                    lines.push(self.rule_view(tokens, rule));
                }
            }
        }
        if self.error {
            lines.push(critical(tokens, t!("w10-text-replace-action-failed")));
        }
        lines.push(self.form_view(tokens));

        column(lines)
            .spacing(tokens.space.x4)
            .width(Length::Fill)
            .into()
    }

    /// One rule: its text, a regex badge, the reason it cannot be used when it is not, its
    /// switch, and the moves and the delete.
    fn rule_view<'a>(&self, tokens: &Tokens, rule: &TextRule) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let id = rule.id;
        let enabled = self.feature_on;
        let mut details: Vec<Element<'a, Message>> = vec![
            text(format!("{} → {}", rule.pattern.0, rule.replacement.0))
                .size(tokens.font.size_body_md)
                .color(colours.text_primary)
                .into(),
        ];
        if rule.regex {
            details.push(
                text(t!("w10-text-replace-regex-badge"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        if let Some((_, reason)) = self.failures.iter().find(|(failed, _)| *failed == id) {
            details.push(critical(
                tokens,
                t!(
                    "w10-text-replace-rule-invalid",
                    reason = reason_text(*reason)
                ),
            ));
        }
        let on_toggle = enabled.then_some(move |on: bool| Message::Toggle(id, on));
        let switch = toggle(t!("w10-text-replace-enabled"), rule.enabled, on_toggle);

        let up = t!("w10-text-replace-up");
        let down = t!("w10-text-replace-down");
        let delete = t!("w10-text-replace-delete");
        let controls = row![
            button::labelled(
                button::secondary(&up, enabled.then_some(Message::MoveUp(id))),
                &up,
            ),
            button::labelled(
                button::secondary(&down, enabled.then_some(Message::MoveDown(id))),
                &down,
            ),
            button::labelled(
                button::destructive_secondary(&delete, enabled.then_some(Message::Remove(id))),
                &delete,
            ),
        ]
        .spacing(tokens.space.x2);

        column![
            column(details).spacing(tokens.space.x1).width(Length::Fill),
            switch,
            controls,
        ]
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
    }

    /// The add form: the pattern, the replacement, the regular expression flag, the limits, the
    /// reason an expression is refused, and Add.
    fn form_view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let enabled = self.feature_on;
        let pattern_label = t!("w10-text-replace-pattern");
        let mut pattern = text_field(
            Some(pattern_label.as_str()),
            &self.pattern,
            &pattern_label,
            |text| Message::PatternInput(RuleText(text)),
        );
        if !enabled {
            pattern = pattern.disabled();
        }
        let replacement_label = t!("w10-text-replace-replacement");
        let mut replacement = text_field(
            Some(replacement_label.as_str()),
            &self.replacement,
            &replacement_label,
            |text| Message::ReplacementInput(RuleText(text)),
        );
        if !enabled {
            replacement = replacement.disabled();
        }
        let mut lines: Vec<Element<'a, Message>> = vec![
            pattern.into(),
            replacement.into(),
            checkbox(
                t!("w10-text-replace-regex"),
                self.regex,
                enabled.then_some(Message::RegexToggle),
            ),
        ];
        if self.regex {
            lines.push(
                text(t!(
                    "w10-text-replace-dollar-hint",
                    group = "${1}".to_string(),
                    dollar = "$$".to_string()
                ))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
            );
        }
        if let Some(reason) = self.form_error {
            lines.push(critical(
                tokens,
                t!("w10-text-replace-invalid", reason = reason_text(reason)),
            ));
        }
        lines.push(
            text(t!(
                "w10-text-replace-limits",
                pattern = TEXT_RULE_PATTERN_MAX_CHARS.to_string(),
                replacement = TEXT_RULE_REPLACEMENT_MAX_CHARS.to_string(),
                count = TEXT_RULES_MAX.to_string()
            ))
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary)
            .into(),
        );
        let add = t!("w10-text-replace-add");
        lines.push(button::labelled(
            button::primary(&add, (enabled && self.can_add()).then_some(Message::Add)),
            &add,
        ));
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }
}

/// Why a rule cannot be used, in the language of the app.
fn reason_text(reason: RuleError) -> String {
    match reason {
        RuleError::Empty => t!("w10-text-replace-reason-empty"),
        RuleError::EmptyMatch => t!("w10-text-replace-reason-empty-match"),
        RuleError::TooBig => t!("w10-text-replace-reason-too-big"),
        RuleError::Syntax => t!("w10-text-replace-reason-syntax"),
    }
}

/// A line in the error colour.
fn critical<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_critical_primary)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_api::ExtrasCmd;
    use core_api::extras::ModCmd;

    fn rule(id: u64, pattern: &str, regex: bool) -> TextRule {
        TextRule {
            id,
            pattern: RuleText(pattern.to_owned()),
            replacement: RuleText("x".to_owned()),
            regex,
            enabled: true,
        }
    }

    /// A state with the feature on and the list answered.
    fn loaded(rules: &[TextRule]) -> State {
        let mut state = State::default();
        state.feature_changed(true);
        let request = take(&mut state).into_iter().find_map(|cmd| match cmd {
            TextReplaceCmd::List { request } => Some(request),
            _ => None,
        });
        state.on_list(request, rules);
        state
    }

    /// The commands queued so far.
    fn take(state: &mut State) -> Vec<TextReplaceCmd> {
        state
            .take_outbox()
            .into_iter()
            .map(|command| match command {
                Command::Extras(ExtrasCmd::Mod(ModCmd::TextReplace(cmd))) => cmd,
                _ => panic!("the text replace mod only sends its own commands"),
            })
            .collect()
    }

    #[test]
    fn feature_on_reads_the_rules_once() {
        let mut state = State::default();
        state.feature_changed(true);
        let sent = take(&mut state);
        assert_eq!(sent.len(), 1);
        assert!(matches!(sent[0], TextReplaceCmd::List { .. }));
        // The read is still awaited: switching the feature off and on does not read again.
        state.feature_changed(false);
        state.feature_changed(true);
        assert!(take(&mut state).is_empty());
    }

    #[test]
    fn latest_answer_wins() {
        let mut state = loaded(&[rule(1, "a", false)]);
        state.apply(Message::Toggle(1, false));
        let first = match take(&mut state).remove(0) {
            TextReplaceCmd::Update { request, .. } => request,
            _ => panic!("expected an update"),
        };
        state.apply(Message::Toggle(1, true));
        let second = match take(&mut state).remove(0) {
            TextReplaceCmd::Update { request, .. } => request,
            _ => panic!("expected an update"),
        };
        state.on_list(Some(second), &[rule(1, "newer", false)]);
        state.on_list(Some(first), &[rule(1, "older", false)]);
        let shown = state.rules.as_ref().and_then(|rules| rules.first());
        assert_eq!(shown.map(|rule| rule.pattern.0.as_str()), Some("newer"));
    }

    #[test]
    fn compiled_rules_change_only_on_answers_and_feature_toggles() {
        let mut state = loaded(&[rule(1, "a", false)]);
        let revision = state.revision();
        state.apply(Message::PatternInput(RuleText("typed".to_owned())));
        state.apply(Message::RegexToggle(true));
        assert_eq!(state.revision(), revision);
        state.feature_changed(false);
        assert!(state.compiled().is_empty());
        assert!(state.revision() > revision);
    }

    #[test]
    fn invalid_regex_blocks_add_and_shows_the_error() {
        let mut state = loaded(&[]);
        state.apply(Message::PatternInput(RuleText("(".to_owned())));
        state.apply(Message::RegexToggle(true));
        assert!(state.form_error.is_some());
        assert!(!state.can_add());
        state.apply(Message::Add);
        assert!(take(&mut state).is_empty());
    }

    /// The request of a command, when it has one.
    fn request_of(cmd: &TextReplaceCmd) -> Option<RequestId> {
        match cmd {
            TextReplaceCmd::List { request }
            | TextReplaceCmd::Add { request, .. }
            | TextReplaceCmd::Update { request, .. }
            | TextReplaceCmd::Remove { request, .. }
            | TextReplaceCmd::Move { request, .. } => Some(*request),
        }
    }

    /// A state with the form filled in as `teh` → `the`, and its add sent: returns the request.
    fn sent_add(state: &mut State) -> RequestId {
        state.apply(Message::PatternInput(RuleText("teh".to_owned())));
        state.apply(Message::ReplacementInput(RuleText("the".to_owned())));
        state.apply(Message::Add);
        let sent = take(state);
        match sent.first() {
            Some(TextReplaceCmd::Add {
                request,
                pattern,
                replacement,
                regex: false,
            }) if pattern.0 == "teh" && replacement.0 == "the" => *request,
            _ => panic!("expected the add of the typed rule"),
        }
    }

    #[test]
    fn add_keeps_the_form_until_the_answer_then_clears_it() {
        let mut state = loaded(&[]);
        let request = sent_add(&mut state);
        assert_eq!(state.pattern, "teh");
        assert_eq!(state.replacement, "the");
        state.on_list(Some(request), &[rule(1, "teh", false)]);
        assert!(state.pattern.is_empty());
        assert!(state.replacement.is_empty());
    }

    #[test]
    fn add_error_keeps_the_form() {
        let mut state = loaded(&[]);
        let request = sent_add(&mut state);
        state.on_error(request, &ErrorKind::Other("refused".to_owned()));
        assert_eq!(state.pattern, "teh");
        assert!(state.error);
        assert!(state.can_add());
    }

    #[test]
    fn second_add_is_blocked_while_one_is_pending() {
        let mut state = loaded(&[]);
        sent_add(&mut state);
        state.apply(Message::Add);
        assert!(take(&mut state).is_empty());
        assert!(!state.can_add());
    }

    #[test]
    fn error_clears_on_the_next_list_answer_but_not_on_the_refetch() {
        let mut state = loaded(&[rule(3, "a", false)]);
        state.apply(Message::Remove(3));
        let request = request_of(&take(&mut state)[0]).expect("a request");
        state.on_error(request, &ErrorKind::Other("refused".to_owned()));
        assert!(state.error);
        let refetch = request_of(&take(&mut state)[0]).expect("a request");
        state.on_list(Some(refetch), &[rule(3, "a", false)]);
        assert!(state.error, "the stored list is shown with the error");
        state.apply(Message::Toggle(3, false));
        let answer = request_of(&take(&mut state)[0]).expect("a request");
        state.on_list(Some(answer), &[rule(3, "a", false)]);
        assert!(!state.error);
    }

    #[test]
    fn reset_drops_the_commands_waiting_to_be_sent() {
        let mut state = loaded(&[rule(1, "a", false)]);
        state.apply(Message::Toggle(1, false));
        state.reset();
        assert!(take(&mut state).is_empty());
    }

    #[test]
    fn remove_and_move_dispatch_with_the_id() {
        let mut state = loaded(&[rule(3, "a", false)]);
        state.apply(Message::Remove(3));
        state.apply(Message::MoveUp(3));
        state.apply(Message::MoveDown(3));
        let sent = take(&mut state);
        assert!(matches!(sent[0], TextReplaceCmd::Remove { id: 3, .. }));
        assert!(matches!(
            sent[1],
            TextReplaceCmd::Move {
                id: 3,
                up: true,
                ..
            }
        ));
        assert!(matches!(
            sent[2],
            TextReplaceCmd::Move {
                id: 3,
                up: false,
                ..
            }
        ));
    }

    #[test]
    fn feature_off_refuses_the_changes() {
        let mut state = loaded(&[rule(3, "a", false)]);
        state.feature_changed(false);
        state.apply(Message::Remove(3));
        state.apply(Message::Toggle(3, false));
        assert!(take(&mut state).is_empty());
    }

    #[test]
    fn failed_change_refetches_the_list() {
        let mut state = loaded(&[rule(3, "a", false)]);
        state.apply(Message::Remove(3));
        let request = match take(&mut state).remove(0) {
            TextReplaceCmd::Remove { request, .. } => request,
            _ => panic!("expected a remove"),
        };
        state.on_error(request, &ErrorKind::Other("refused".to_owned()));
        assert!(state.error);
        let sent = take(&mut state);
        assert!(matches!(sent[0], TextReplaceCmd::List { .. }));
    }

    #[test]
    fn invalid_rules_are_reported_and_not_compiled() {
        let state = loaded(&[rule(1, "(", true), rule(2, "a", false)]);
        assert_eq!(state.compiled().len(), 1);
        assert_eq!(state.failures.len(), 1);
        assert_eq!(state.failures[0].0, 1);
    }

    #[test]
    fn reset_forgets_the_rules() {
        let mut state = loaded(&[rule(1, "a", false)]);
        assert_eq!(state.compiled().len(), 1);
        state.reset();
        assert!(state.rules.is_none());
        assert!(state.compiled().is_empty());
        assert!(!state.feature_on);
    }

    #[test]
    fn debug_does_not_show_the_texts() {
        let state = loaded(&[rule(1, "secretpattern", false)]);
        let shown = format!("{state:?}");
        assert!(!shown.contains("secretpattern"));
    }
}
