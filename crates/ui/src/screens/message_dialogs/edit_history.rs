//! Edit history dialog (W11, F51): lists the versions of an edited message, newest first, under
//! their day, the oldest one labelled as the original. The core answers with every version; a
//! failed request shows an error with a Retry. Each version after the oldest shows its changes
//! against the version before it: inserted words highlighted, deleted words struck through (see
//! [`word_diff`]). The oldest one is shown as it is.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::text::Span;
use iced::widget::{column, container, row, span};
use iced::{Element, Length};
use lattice_core::api::timeline::{EditRevision, TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, RequestId};

use super::MessageRef;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::error_text::error_text;
use crate::widgets::rich_text::{Doc, Target, parse_mentions, rich_text};
use crate::widgets::scroll;
use crate::widgets::spinner;
use crate::widgets::time::{ClockFormat, date_separator, local_zone, now_ms, timeline_time};

/// Side of the spinner shown while the versions are awaited, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Tallest the list of versions gets before it scrolls, in logical pixels.
const HISTORY_HEIGHT: f32 = 360.0;

/// Most words, per side, that get a word diff; longer texts are shown plain.
const MAX_DIFF_WORDS: usize = 500;

/// One step of a word diff: a word the two versions share, one only the new version has, or one
/// only the old version has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffOp<'a> {
    /// A word both versions have.
    Equal(&'a str),
    /// A word only the new version has.
    Insert(&'a str),
    /// A word only the old version has.
    Delete(&'a str),
}

/// The token of a line break. A line break is a token of its own, so a diff keeps the lines.
const LINE_BREAK: &str = "\n";

/// The tokens of a text: its whitespace-separated words, with a [`LINE_BREAK`] between two lines.
fn tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            tokens.push(LINE_BREAK);
        }
        tokens.extend(line.split_whitespace());
    }
    tokens
}

/// Whether a text is too long to diff: more than [`MAX_DIFF_WORDS`] words or line breaks.
fn over_cap(tokens: &[&str]) -> bool {
    let breaks = tokens.iter().filter(|token| **token == LINE_BREAK).count();
    breaks > MAX_DIFF_WORDS || tokens.len() - breaks > MAX_DIFF_WORDS
}

/// The word diff from `old` to `new`, in reading order. The tokens are the words (the
/// whitespace-separated pieces of a text) and the line breaks between lines, compared as they
/// are; the longest common subsequence of the two token lists gives the tokens kept, and the
/// others are deleted or inserted. A deletion comes before the insertion that replaces it. When
/// either side is over the cap (see [`over_cap`]), the diff is a single `Equal` of the new text,
/// which shows it plain.
pub fn word_diff<'a>(old: &'a str, new: &'a str) -> Vec<DiffOp<'a>> {
    let before = tokens(old);
    let after = tokens(new);
    if over_cap(&before) || over_cap(&after) {
        return vec![DiffOp::Equal(new)];
    }
    // `lcs[i * width + j]` is the length of the longest common subsequence of `before[i..]` and
    // `after[j..]`. The lengths fit in `u16` because both sides are capped.
    let width = after.len() + 1;
    let mut lcs = vec![0_u16; (before.len() + 1) * width];
    for i in (0..before.len()).rev() {
        for j in (0..after.len()).rev() {
            lcs[i * width + j] = if before[i] == after[j] {
                lcs[(i + 1) * width + j + 1] + 1
            } else {
                lcs[(i + 1) * width + j].max(lcs[i * width + j + 1])
            };
        }
    }
    let mut ops = Vec::with_capacity(before.len() + after.len());
    let (mut i, mut j) = (0, 0);
    while i < before.len() && j < after.len() {
        if before[i] == after[j] {
            ops.push(DiffOp::Equal(after[j]));
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * width + j] >= lcs[i * width + j + 1] {
            ops.push(DiffOp::Delete(before[i]));
            i += 1;
        } else {
            ops.push(DiffOp::Insert(after[j]));
            j += 1;
        }
    }
    ops.extend(before[i..].iter().map(|word| DiffOp::Delete(word)));
    ops.extend(after[j..].iter().map(|word| DiffOp::Insert(word)));
    ops
}

/// What a change of a diff does to a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangeKind {
    /// A word both versions have.
    Kept,
    /// A word only the new version has.
    Inserted,
    /// A word only the old version has.
    Deleted,
}

/// One token of a diff, owned, so that a version keeps its changes from one render to the next.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    kind: ChangeKind,
    /// The word, or a [`LINE_BREAK`].
    text: String,
}

/// The changes from `old` to `new`, in reading order (see [`word_diff`]).
fn changes_between(old: &str, new: &str) -> Vec<Change> {
    word_diff(old, new)
        .into_iter()
        .map(|op| {
            let (kind, text) = match op {
                DiffOp::Equal(text) => (ChangeKind::Kept, text),
                DiffOp::Insert(text) => (ChangeKind::Inserted, text),
                DiffOp::Delete(text) => (ChangeKind::Deleted, text),
            };
            Change {
                kind,
                text: text.to_owned(),
            }
        })
        .collect()
}

/// The spans of changes, built from the active theme on each render so that a theme change
/// recolours them: kept words as they are, inserted words on the success background and
/// underlined, deleted words struck through. Words are joined by single spaces, but not around a
/// line break.
fn change_spans(changes: &[Change]) -> Vec<Span<'_>> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let mut spans = Vec::with_capacity(changes.len() * 2);
    for (index, change) in changes.iter().enumerate() {
        if index > 0 && changes[index - 1].text != LINE_BREAK && change.text != LINE_BREAK {
            spans.push(span(" ").color(colors.text_primary));
        }
        let word = change.text.as_str();
        spans.push(match change.kind {
            ChangeKind::Kept => span(word).color(colors.text_primary),
            ChangeKind::Inserted => span(word)
                .color(colors.text_success_primary)
                .background(colors.bg_success_subtle)
                .underline(true),
            ChangeKind::Deleted => span(word)
                .color(colors.text_critical_primary)
                .strikethrough(true),
        });
    }
    spans
}

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The message shown, `None` while the dialog is closed.
    message: Option<MessageRef>,
    /// The request whose answer is awaited.
    request: Option<RequestId>,
    /// What the dialog shows.
    history: History,
    /// Whether the times are shown on a 12-hour clock (the account's display setting).
    twelve_hour: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// What the dialog shows for the message.
#[derive(Debug, Default)]
enum History {
    /// The core's answer is awaited.
    #[default]
    Loading,
    /// The versions, newest first.
    Loaded(Vec<Version>),
    /// The core failed to answer, or answered with no version.
    Failed,
}

/// One version of the message, as shown.
///
/// A version with a `rich` doc (a formatted body, or a plain body with a URL or a whole-word
/// `@room` mention) is shown with the timeline's rich renderer (bold, italic, links, pills), so it
/// has no `changes`. The other versions after the oldest are shown as their word diff against the
/// version before.
#[derive(Debug)]
struct Version {
    /// When the version was sent, ms since the epoch.
    timestamp_ms: u64,
    /// The plain body, shown when there is no rich one.
    body: String,
    /// The parsed body (see the type doc), parsed when the answer arrives.
    rich: Option<Doc>,
    /// Whether this is the first version of the message.
    original: bool,
    /// The word diff against the version before, built when the answer arrives. `None` for the
    /// original and for a version with a rich doc (see the type doc).
    changes: Option<Vec<Change>>,
}

/// Messages of the dialog.
#[derive(Debug, Clone)]
pub enum Message {
    /// Asks the core for the versions again.
    Retry,
    /// A link of a version was clicked. The dialog does not follow links.
    Link(Target),
}

impl State {
    /// Opens the dialog for `message` and asks the core for its versions. `twelve_hour` is the
    /// account's clock setting for the times of the versions.
    pub fn open(&mut self, message: MessageRef, twelve_hour: bool) {
        self.message = Some(message);
        self.twelve_hour = twelve_hour;
        self.request_versions();
    }

    /// Asks the core for the versions of the shown message, and waits for the answer.
    fn request_versions(&mut self) {
        let Some(message) = &self.message else {
            return;
        };
        let request = RequestId::next();
        self.outbox
            .push(Command::Timeline(TimelineCmd::FetchEditHistory {
                request,
                room: message.room.clone(),
                event: message.event.clone(),
            }));
        self.request = Some(request);
        self.history = History::Loading;
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.message = None;
        self.request = None;
        self.history = History::Loading;
    }

    /// The clock format of the times of the versions.
    fn clock(&self) -> ClockFormat {
        if self.twelve_hour {
            ClockFormat::H12
        } else {
            ClockFormat::H24
        }
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.message.is_some()
    }

    /// Applies a message of the dialog.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Retry => self.request_versions(),
            // The dialog does not follow links: a click on one changes nothing.
            Message::Link(_) => {}
        }
    }

    /// Applies a core event: the answer to the versions request.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::EditHistory {
                request, revisions, ..
            }) if self.request == Some(*request) => {
                self.request = None;
                self.history = versions(revisions);
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.request == Some(*request) => {
                self.request = None;
                self.history = History::Failed;
            }
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Renders the dialog body: the versions (or the loading line, or the error with Retry)
    /// in a box that scrolls past [`HISTORY_HEIGHT`].
    pub fn view(&self) -> Element<'_, Message> {
        if self.message.is_none() {
            return text("").into();
        }
        let tokens = theme::active();
        let colors = &tokens.colors;
        let body: Element<'_, Message> = match &self.history {
            History::Loading => row![
                spinner::spinner_static(SPINNER_SIZE),
                text(t!("w11-edit-history-loading")).color(colors.text_secondary),
            ]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center)
            .into(),
            History::Failed => column![
                error_text(t!("w11-edit-history-error")),
                button::secondary(&t!("w11-edit-history-retry"), Some(Message::Retry)),
            ]
            .spacing(tokens.space.x2)
            .into(),
            History::Loaded(versions) => versions_view(versions, self.clock()),
        };
        container(scroll::vertical(body).width(Length::Fill))
            .width(Length::Fill)
            .max_height(HISTORY_HEIGHT)
            .into()
    }
}

/// The versions of an answer, newest first. The core lists them oldest first, so the first one
/// is the original, and each other one is diffed against the one before it. An answer with no
/// version is a failure.
fn versions(revisions: &[EditRevision]) -> History {
    if revisions.is_empty() {
        return History::Failed;
    }
    let mut versions: Vec<Version> = revisions
        .iter()
        .enumerate()
        .map(|(index, revision)| {
            let rich = crate::screens::room::tiles::rich_text_source(
                &revision.body,
                revision.formatted_html.as_deref(),
                revision.mentions_room,
            )
            .map(|source| parse_mentions(&source.html, source.room_mention));
            let changes = match (&rich, index.checked_sub(1).and_then(|p| revisions.get(p))) {
                (None, Some(before)) => Some(changes_between(&before.body, &revision.body)),
                _ => None,
            };
            Version {
                timestamp_ms: revision.timestamp_ms,
                body: revision.body.clone(),
                rich,
                original: index == 0,
                changes,
            }
        })
        .collect();
    versions.reverse();
    History::Loaded(versions)
}

/// The versions, newest first, each day under its own header. Each version shows its time, a
/// label on the original, and its body: the changes against the version before, for the others.
fn versions_view<'a>(versions: &'a [Version], clock: ClockFormat) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let now = now_ms();
    let zone = local_zone();
    let mut list = column![].spacing(tokens.space.x3);
    let mut day: Option<String> = None;
    for version in versions {
        let label = date_separator(version.timestamp_ms, now, &zone);
        if day.as_ref() != Some(&label) {
            list = list.push(
                text(label.clone())
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
            day = Some(label);
        }
        let time = timeline_time(version.timestamp_ms, &zone, clock);
        let mut head = row![
            text(time)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary)
        ]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
        if version.original {
            head = head.push(
                text(t!("w11-edit-history-original"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        }
        let content: Element<'a, Message> = match (&version.changes, &version.rich) {
            (Some(changes), _) => iced::widget::rich_text(change_spans(changes))
                .font(crate::theme::fonts::text_font())
                .size(tokens.font.size_root)
                .into(),
            (None, Some(doc)) => rich_text(doc, |_| false, Message::Link),
            (None, None) => text(version.body.as_str())
                .size(tokens.font.size_root)
                .color(colors.text_primary)
                .into(),
        };
        list = list.push(column![head, content].spacing(tokens.space.x1));
    }
    list.into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::EditRevision;
    use lattice_core::api::{Area, ErrorKind, EventId, RoomId};

    use super::*;

    fn message() -> MessageRef {
        MessageRef {
            room: RoomId::from("!from:example.org"),
            event: EventId::from("$msg"),
            thread: None,
        }
    }

    fn revision(body: &str, timestamp_ms: u64) -> EditRevision {
        EditRevision {
            body: body.to_owned(),
            formatted_html: None,
            mentions_room: false,
            timestamp_ms,
        }
    }

    /// The request of the single command in `state`'s outbox.
    fn asked(state: &mut State) -> RequestId {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::FetchEditHistory { request, .. }) => *request,
            other => panic!("unexpected command {other:?}"),
        }
    }

    fn answer(state: &mut State, request: RequestId, revisions: Vec<EditRevision>) {
        state.on_event(&Event::Timeline(TimelineEvt::EditHistory {
            request,
            event: EventId::from("$msg"),
            revisions,
        }));
    }

    /// The bodies of the loaded versions, newest first, with their original flag.
    fn loaded(state: &State) -> Vec<(String, bool)> {
        match &state.history {
            History::Loaded(versions) => versions
                .iter()
                .map(|version| (version.body.clone(), version.original))
                .collect(),
            other => panic!("loaded versions expected: {other:?}"),
        }
    }

    #[test]
    fn open_asks_for_the_history_and_loads_until_answered() {
        let mut state = State::default();
        state.open(message(), false);
        assert!(state.is_open());
        let commands = state.take_outbox();
        match &commands[..] {
            [Command::Timeline(TimelineCmd::FetchEditHistory { room, event, .. })] => {
                assert_eq!(room, &RoomId::from("!from:example.org"));
                assert_eq!(event, &EventId::from("$msg"));
            }
            other => panic!("one fetch expected: {other:?}"),
        }
        assert!(matches!(state.history, History::Loading));
    }

    #[test]
    fn the_clock_follows_the_account_setting() {
        let mut state = State::default();
        state.open(message(), true);
        assert!(matches!(state.clock(), ClockFormat::H12));
        state.close();
        state.open(message(), false);
        assert!(matches!(state.clock(), ClockFormat::H24));
    }

    #[test]
    fn versions_are_newest_first_and_the_oldest_is_the_original() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(
            &mut state,
            request,
            vec![
                revision("first", 1_000),
                revision("second", 2_000),
                revision("third", 3_000),
            ],
        );
        assert_eq!(
            loaded(&state),
            vec![
                ("third".to_owned(), false),
                ("second".to_owned(), false),
                ("first".to_owned(), true),
            ]
        );
    }

    #[test]
    fn formatted_versions_are_parsed() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(
            &mut state,
            request,
            vec![
                EditRevision {
                    formatted_html: Some("<b>bold</b>".to_owned()),
                    ..revision("bold", 1_000)
                },
                revision("plain", 2_000),
            ],
        );
        let History::Loaded(versions) = &state.history else {
            panic!("loaded versions expected");
        };
        assert!(versions[0].rich.is_none());
        assert!(versions[1].rich.is_some());
    }

    #[test]
    fn room_mentions_are_pills_like_the_timeline() {
        use crate::widgets::rich_text::{Block, Inline, PillKind};

        let has_room_pill = |doc: &Doc| {
            doc.blocks.iter().any(|block| match block {
                Block::Paragraph(inlines) => inlines.iter().any(|inline| {
                    matches!(
                        inline,
                        Inline::Pill {
                            kind: PillKind::RoomMention,
                            ..
                        }
                    )
                }),
                _ => false,
            })
        };
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(
            &mut state,
            request,
            vec![
                EditRevision {
                    mentions_room: true,
                    ..revision("hi @room", 1_000)
                },
                EditRevision {
                    formatted_html: Some("<p>hi @room</p>".to_owned()),
                    mentions_room: true,
                    ..revision("hi @room", 2_000)
                },
            ],
        );
        let History::Loaded(versions) = &state.history else {
            panic!("loaded versions expected");
        };
        assert!(
            versions[0].rich.as_ref().is_some_and(has_room_pill),
            "the formatted version draws @room as a pill"
        );
        assert!(
            versions[1].rich.as_ref().is_some_and(has_room_pill),
            "the plain version draws @room as a pill too"
        );
    }

    #[test]
    fn error_shows_failure_and_retry_asks_again() {
        let mut state = State::default();
        state.open(message(), false);
        let first = asked(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(first),
            kind: ErrorKind::Network,
        });
        assert!(matches!(state.history, History::Failed));

        state.update(Message::Retry);
        let second = asked(&mut state);
        assert_ne!(first, second);
        assert!(matches!(state.history, History::Loading));

        answer(&mut state, second, vec![revision("only", 1_000)]);
        assert_eq!(loaded(&state), vec![("only".to_owned(), true)]);
    }

    #[test]
    fn empty_answer_is_a_failure() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(&mut state, request, Vec::new());
        assert!(matches!(state.history, History::Failed));
    }

    #[test]
    fn answers_for_another_request_are_ignored() {
        let mut state = State::default();
        state.open(message(), false);
        let _ = asked(&mut state);

        answer(
            &mut state,
            RequestId::next(),
            vec![revision("stale", 1_000)],
        );
        assert!(matches!(state.history, History::Loading));
    }

    #[test]
    fn a_click_on_a_link_changes_nothing() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(&mut state, request, vec![revision("plain", 1_000)]);
        state.update(Message::Link(Target::Href(
            "https://example.org".to_owned(),
        )));
        assert_eq!(loaded(&state), vec![("plain".to_owned(), true)]);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn only_the_later_versions_carry_changes() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(
            &mut state,
            request,
            vec![revision("first", 1_000), revision("second", 2_000)],
        );
        let History::Loaded(versions) = &state.history else {
            panic!("loaded versions expected");
        };
        assert!(versions[0].changes.is_some(), "the newest is diffed");
        assert!(versions[1].changes.is_none(), "the original is plain");
    }

    #[test]
    fn word_diff_identical() {
        assert_eq!(
            word_diff("lunch at noon", "lunch at noon"),
            vec![
                DiffOp::Equal("lunch"),
                DiffOp::Equal("at"),
                DiffOp::Equal("noon"),
            ]
        );
    }

    #[test]
    fn word_diff_insert() {
        assert_eq!(
            word_diff("lunch noon", "lunch at noon"),
            vec![
                DiffOp::Equal("lunch"),
                DiffOp::Insert("at"),
                DiffOp::Equal("noon"),
            ]
        );
    }

    #[test]
    fn word_diff_delete() {
        assert_eq!(
            word_diff("lunch at noon", "lunch noon"),
            vec![
                DiffOp::Equal("lunch"),
                DiffOp::Delete("at"),
                DiffOp::Equal("noon"),
            ]
        );
    }

    #[test]
    fn word_diff_replace() {
        assert_eq!(
            word_diff("lunch at noon", "lunch at one"),
            vec![
                DiffOp::Equal("lunch"),
                DiffOp::Equal("at"),
                DiffOp::Delete("noon"),
                DiffOp::Insert("one"),
            ]
        );
    }

    #[test]
    fn word_diff_empty_old() {
        assert_eq!(
            word_diff("", "lunch noon"),
            vec![DiffOp::Insert("lunch"), DiffOp::Insert("noon")]
        );
    }

    #[test]
    fn word_diff_over_cap_falls_back() {
        let old = "word ".repeat(MAX_DIFF_WORDS);
        let new = "other ".repeat(MAX_DIFF_WORDS + 1);
        let new = new.trim_end();
        assert_eq!(word_diff(&old, new), vec![DiffOp::Equal(new)]);

        // Over the cap on the old side only, it falls back too.
        let old = "word ".repeat(MAX_DIFF_WORDS + 1);
        let old = old.trim_end();
        assert_eq!(word_diff(old, "word"), vec![DiffOp::Equal("word")]);
    }

    #[test]
    fn word_diff_at_cap_is_still_diffed() {
        // Exactly the cap on each side: the diff is made, word by word.
        let old = "word ".repeat(MAX_DIFF_WORDS);
        let old = old.trim_end();
        let new = "word ".repeat(MAX_DIFF_WORDS - 1);
        let new = new.trim_end();
        let mut expected = vec![DiffOp::Equal("word"); MAX_DIFF_WORDS - 1];
        expected.push(DiffOp::Delete("word"));
        assert_eq!(word_diff(old, new), expected);
    }

    #[test]
    fn word_diff_keeps_line_breaks() {
        assert_eq!(
            word_diff("one\ntwo", "one\nthree"),
            vec![
                DiffOp::Equal("one"),
                DiffOp::Equal(LINE_BREAK),
                DiffOp::Delete("two"),
                DiffOp::Insert("three"),
            ]
        );
        assert_eq!(
            word_diff("a\n\nb", "a\nb"),
            vec![
                DiffOp::Equal("a"),
                DiffOp::Equal(LINE_BREAK),
                DiffOp::Delete(LINE_BREAK),
                DiffOp::Equal("b"),
            ]
        );
    }

    #[test]
    fn change_spans_join_words_but_not_around_a_line_break() {
        let changes = changes_between("one\ntwo", "one\nthree");
        let texts: Vec<&str> = changes.iter().map(|change| change.text.as_str()).collect();
        assert_eq!(texts, ["one", "\n", "two", "three"]);
        // One span per token, and one separator between the words of a line only.
        let spans = change_spans(&changes);
        assert_eq!(spans.len(), changes.len() + 1);
    }

    #[test]
    fn formatted_versions_have_no_changes() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(
            &mut state,
            request,
            vec![
                revision("plain", 1_000),
                EditRevision {
                    formatted_html: Some("<b>bold</b>".to_owned()),
                    ..revision("bold", 2_000)
                },
            ],
        );
        let History::Loaded(versions) = &state.history else {
            panic!("loaded versions expected");
        };
        // Newest first: the formatted version, then the plain original.
        assert!(
            versions[0].rich.is_some(),
            "the newest keeps its formatting"
        );
        assert!(
            versions[0].changes.is_none(),
            "a formatted version is not diffed"
        );
        assert!(versions[1].rich.is_none() && versions[1].changes.is_none());
    }
}
