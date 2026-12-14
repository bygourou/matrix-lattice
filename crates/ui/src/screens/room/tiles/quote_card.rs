//! Quote cards (W10.11, the MessageLinkPreviews mod): under a message whose body links to an
//! event of a room, the quoted message, read by the core (`TimelineCmd::FetchQuote`).
//!
//! Asks: at most [`MAX_IN_FLIGHT`] at a time, at most [`ASKS_PER_FLUSH`] new ones per flush (a
//! sync or a toggle), and only for the rows loaded, nearest the bottom first. Answers are kept up
//! to [`MAX_LINKS`], a hard bound. A request with no answer after [`REQUEST_TIMEOUT`] frees its
//! slot. A transient failure (network, rate limit, timeout) is retried once after
//! [`RETRY_AFTER`], while its row is shown. A link the core cannot read shows a card that says so.
//! A click on a loaded card opens the event. Turning the cards off drops the asks in progress, so
//! their answers are ignored.
//!
//! The timeout and the retry are checked on the next flush or answer: the timeline has no tick
//! for them. A request that is never answered and no flush follows keeps its slot until then.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use iced::widget::{Column, container};
use iced::{Background, Border, Element, Length, Theme};
use lattice_core::api::timeline::{
    MessageKind, QuotePreview, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};
use lattice_core::api::{Command, ErrorKind, EventId, RequestId, RoomId, TimelineCmd};

use super::decorations::reply_excerpt;
use crate::screens::extras::{event_links, streamer};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::rich_text::{find_urls, may_hold_url};

/// Most quotes asked to the core at a time. The others wait their turn.
const MAX_IN_FLIGHT: usize = 4;

/// Most new asks in one flush. The bottom of the timeline is asked first.
const ASKS_PER_FLUSH: usize = 8;

/// Most quotes kept in the cache. The bound is hard: past it, the oldest answer no row shows is
/// evicted, and when there is none, the new ask waits until a row goes away.
const MAX_LINKS: usize = 200;

/// How long an asked quote may wait for its answer before its slot is freed.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a transient failure waits before its one retry, while its row is shown.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// The event a link names: the room as the link writes it (an id or an alias), and the event.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Target {
    room: String,
    event: EventId,
}

/// What is known about a quoted event.
#[derive(Debug)]
enum Entry {
    /// Asked (or waiting to be asked), not answered yet. `retry` tells it is the one retry.
    Pending { retry: bool },
    /// Answered: the quoted message.
    Ready(QuotePreview),
    /// A transient failure at `at`: retried once after [`RETRY_AFTER`], shown as unavailable.
    Failed { at: Instant },
    /// The core could not read the event.
    Unavailable,
}

/// An entry with the order of its last change, which orders the eviction.
#[derive(Debug)]
struct Slot {
    entry: Entry,
    stamp: u64,
}

/// A request in flight: the event it asks, and when it was sent.
struct Asked {
    target: Target,
    at: Instant,
}

/// The quotes of the timeline: the events each message links to, the answers by event, and the
/// requests in flight.
#[derive(Default)]
pub struct Quotes {
    /// Whether the cards are on. Set by the tiles from the feature.
    enabled: bool,
    /// Whether the card's room is encrypted. Set by the tiles from the room.
    into_encrypted: bool,
    /// The events each message links to, by message.
    rows: HashMap<TimelineItemId, Vec<Target>>,
    /// The fingerprint of the body each row was read from: a row is read again only when its
    /// body changed, not on each diff of the timeline.
    prints: HashMap<TimelineItemId, u64>,
    /// The messages with links, from the top of the timeline down.
    order: Vec<TimelineItemId>,
    /// What is known about each event asked.
    entries: HashMap<Target, Slot>,
    /// The requests in flight.
    requests: HashMap<RequestId, Asked>,
    /// The events asked and not sent yet, in the order they were asked.
    queued: VecDeque<Target>,
    /// The order of the last change of an entry.
    seq: u64,
    /// Whether the last flush left events unasked (its budget ran out, or the cache was full): a
    /// flush over the whole timeline is needed to ask them, not only over the new rows.
    backlog: bool,
    /// Commands to send to the core, taken by the tiles.
    outbox: Vec<Command>,
}

// The answers hold quoted text: only their count is printed.
impl std::fmt::Debug for Quotes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Quotes")
            .field("enabled", &self.enabled)
            .field("events", &self.entries.len())
            .field("requests", &self.requests.len())
            .finish()
    }
}

impl Quotes {
    /// Takes the rows of `items` and sets whether the cards are on. The events not asked yet
    /// are asked when they are on.
    pub fn sync(&mut self, items: &[TimelineItem], on: bool) {
        let mut before = std::mem::take(&mut self.rows);
        let mut before_prints = std::mem::take(&mut self.prints);
        self.order.clear();
        for item in items {
            // Most rows link to nothing: a byte scan skips them.
            let Some(body) = super::link_preview::body_of(item)
                .filter(|body| may_hold_url(body) || body.contains("matrix:"))
            else {
                continue;
            };
            let print = super::link_preview::body_print(body);
            let kept = match (before.remove(&item.id), before_prints.remove(&item.id)) {
                (Some(targets), Some(old)) if old == print => Some(targets),
                _ => None,
            };
            let targets = kept.unwrap_or_else(|| targets_of(item));
            if !targets.is_empty() {
                self.prints.insert(item.id.clone(), print);
                self.order.push(item.id.clone());
                self.rows.insert(item.id.clone(), targets);
            }
        }
        self.set_enabled(on);
    }

    /// Like [`Quotes::sync`] for `items` that only grew at the end: the rows from `from` on are
    /// new, the rows before it are unchanged. Reads and asks only the new rows, unless a flush
    /// over the whole timeline is due (an event left unasked, or a failed one to retry).
    pub fn append(&mut self, items: &[TimelineItem], from: usize, on: bool) {
        if on != self.enabled {
            self.sync(items, on);
            return;
        }
        let first = self.order.len();
        for item in items.iter().skip(from) {
            let Some(body) = super::link_preview::body_of(item)
                .filter(|body| may_hold_url(body) || body.contains("matrix:"))
            else {
                continue;
            };
            let targets = targets_of(item);
            if !targets.is_empty() {
                self.prints
                    .insert(item.id.clone(), super::link_preview::body_print(body));
                self.order.push(item.id.clone());
                self.rows.insert(item.id.clone(), targets);
            }
        }
        if !self.enabled {
            return;
        }
        let full = self.backlog
            || self
                .entries
                .values()
                .any(|slot| matches!(slot.entry, Entry::Failed { .. }));
        if full {
            self.track(clock());
            return;
        }
        let targets: Vec<Target> = self.order[first..]
            .iter()
            .rev()
            .filter_map(|id| self.rows.get(id))
            .flatten()
            .cloned()
            .collect();
        self.track_targets(targets, clock());
    }

    /// Sets whether the cards are on. On, the events of the rows not asked yet are asked. Off,
    /// the asks in progress are dropped.
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        if on {
            self.track(clock());
        } else {
            self.drop_asks();
        }
    }

    /// Sets whether the card's room is encrypted. A change forgets every answer, because a quote
    /// read for one kind of room is not shown in the other, and asks the rows again.
    pub fn set_into_encrypted(&mut self, on: bool) {
        if self.into_encrypted == on {
            return;
        }
        self.into_encrypted = on;
        self.drop_asks();
        self.entries.clear();
        self.track(clock());
    }

    /// Forgets the rows of the previous room, and turns the cards off until the tiles say
    /// otherwise. The answers are kept; the asks in progress are dropped.
    pub fn clear_room(&mut self) {
        self.enabled = false;
        self.rows.clear();
        self.prints.clear();
        self.order.clear();
        self.drop_asks();
    }

    /// Drops the asks waiting or in flight: their answers, when they come, are ignored. The
    /// pending entries go, so the events are asked again when the cards are on.
    fn drop_asks(&mut self) {
        self.queued.clear();
        self.requests.clear();
        // The outbox holds only the fetches of this cache.
        self.outbox.clear();
        self.entries
            .retain(|_, slot| !matches!(slot.entry, Entry::Pending { .. }));
    }

    /// Asks the events of the rows, nearest the bottom first, up to [`ASKS_PER_FLUSH`] new asks.
    /// A failed event whose retry is due is asked again. Nothing is asked while the cards are
    /// off.
    fn track(&mut self, now: Instant) {
        if !self.enabled {
            return;
        }
        let targets: Vec<Target> = self
            .order
            .iter()
            .rev()
            .filter_map(|id| self.rows.get(id))
            .flatten()
            .cloned()
            .collect();
        self.track_targets(targets, now);
    }

    /// Asks the `targets` (nearest the bottom first), then sends what is queued.
    fn track_targets(&mut self, targets: Vec<Target>, now: Instant) {
        let mut budget = ASKS_PER_FLUSH;
        self.backlog = false;
        for target in targets {
            if budget == 0 {
                self.backlog = true;
                break;
            }
            let retry = match self.entries.get(&target).map(|slot| &slot.entry) {
                None => false,
                Some(Entry::Failed { at }) if now.saturating_duration_since(*at) >= RETRY_AFTER => {
                    true
                }
                Some(_) => continue,
            };
            if self.ask(target, retry) {
                budget -= 1;
            } else {
                self.backlog = true;
            }
        }
        self.pump(now);
    }

    /// Queues the event `target` to be asked. A new event needs room in the cache: the oldest
    /// answer no row shows is evicted to make it. Returns false when the cache is full and no
    /// answer can go; the event is then not asked.
    fn ask(&mut self, target: Target, retry: bool) -> bool {
        if !self.entries.contains_key(&target)
            && self.entries.len() >= MAX_LINKS
            && !self.make_room()
        {
            return false;
        }
        self.set(target.clone(), Entry::Pending { retry });
        self.queued.push_back(target);
        true
    }

    /// Evicts the oldest answer that no row shows: a Ready or Failed one first, then an
    /// Unavailable one. False when there is none (the asks in progress are never evicted).
    fn make_room(&mut self) -> bool {
        let shown: HashSet<&Target> = self.rows.values().flatten().collect();
        let victim = self
            .entries
            .iter()
            .filter(|(target, slot)| {
                !shown.contains(target) && !matches!(slot.entry, Entry::Pending { .. })
            })
            .min_by_key(|(_, slot)| {
                let rank = u8::from(matches!(slot.entry, Entry::Unavailable));
                (rank, slot.stamp)
            })
            .map(|(target, _)| target.clone());
        match victim {
            Some(target) => {
                self.entries.remove(&target);
                true
            }
            None => false,
        }
    }

    /// Sets the entry of `target`, and stamps it as the latest change.
    fn set(&mut self, target: Target, entry: Entry) {
        self.seq += 1;
        self.entries.insert(
            target,
            Slot {
                entry,
                stamp: self.seq,
            },
        );
    }

    /// Frees the slots of the requests past their timeout, then sends the queued events while
    /// fewer than [`MAX_IN_FLIGHT`] are in flight. Nothing is sent while the cards are off.
    fn pump(&mut self, now: Instant) {
        if !self.enabled {
            return;
        }
        self.expire(now);
        while self.requests.len() < MAX_IN_FLIGHT {
            let Some(target) = self.queued.pop_front() else {
                break;
            };
            let request = RequestId::next();
            self.outbox.push(Command::Timeline(TimelineCmd::FetchQuote {
                request,
                room: target.room.clone(),
                event: target.event.clone(),
                into_encrypted: self.into_encrypted,
            }));
            self.requests.insert(request, Asked { target, at: now });
        }
    }

    /// Gives up the requests older than [`REQUEST_TIMEOUT`]: their events fail (transiently), and
    /// a late answer to them is ignored.
    fn expire(&mut self, now: Instant) {
        let late: Vec<RequestId> = self
            .requests
            .iter()
            .filter(|(_, asked)| now.saturating_duration_since(asked.at) >= REQUEST_TIMEOUT)
            .map(|(request, _)| *request)
            .collect();
        for request in late {
            if let Some(asked) = self.requests.remove(&request) {
                self.fail(asked.target, true, now);
            }
        }
    }

    /// Records a failed event. A transient failure becomes `Failed` (retried once), unless it
    /// was the retry itself; anything else becomes `Unavailable`.
    fn fail(&mut self, target: Target, transient: bool, now: Instant) {
        let retry = matches!(
            self.entries.get(&target).map(|slot| &slot.entry),
            Some(Entry::Pending { retry: true })
        );
        let entry = if transient && !retry {
            Entry::Failed { at: now }
        } else {
            Entry::Unavailable
        };
        self.set(target, entry);
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// The answer to a fetch: the quoted message. An answer to a request this cache does not
    /// know (dropped, timed out, or a second one) is ignored.
    pub fn on_quote(&mut self, request: &RequestId, preview: &QuotePreview) {
        let Some(asked) = self.requests.remove(request) else {
            return;
        };
        self.set(asked.target, Entry::Ready(preview.clone()));
        self.pump(clock());
    }

    /// A fetch failed with `kind`. A network or rate-limit failure is transient; any other is
    /// final. A request this cache does not know is ignored.
    pub fn on_error(&mut self, request: &RequestId, kind: &ErrorKind) {
        let Some(asked) = self.requests.remove(request) else {
            return;
        };
        let transient = matches!(kind, ErrorKind::Network | ErrorKind::RateLimited { .. });
        let now = clock();
        self.fail(asked.target, transient, now);
        self.pump(now);
    }

    /// The quote cards of message `id`. Nothing while the cards are off, or for a message that
    /// links to no event. `current` is the room of the timeline: a quote from another room
    /// shows the room's name.
    pub fn view<'a>(
        &'a self,
        id: &TimelineItemId,
        current: Option<&RoomId>,
        tokens: &Tokens,
    ) -> Option<Element<'a, super::Message>> {
        if !self.enabled {
            return None;
        }
        let targets = self.rows.get(id)?;
        let mut stack = Column::new().spacing(tokens.space.x1);
        for target in targets {
            stack = stack.push(self.card(target, current, tokens));
        }
        Some(stack.into())
    }

    /// One card: the quoted message, a loading line, or the unavailable line.
    fn card<'a>(
        &'a self,
        target: &Target,
        current: Option<&RoomId>,
        tokens: &Tokens,
    ) -> Element<'a, super::Message> {
        match self.entries.get(target).map(|slot| &slot.entry) {
            Some(Entry::Ready(preview)) => {
                let content = loaded(preview, current, tokens);
                button::content(content, Some(jump(preview))).into()
            }
            Some(Entry::Failed { .. } | Entry::Unavailable) => frame(
                text(t!("w10-quote-unavailable"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
                tokens,
            ),
            Some(Entry::Pending { .. }) | None => frame(
                text(t!("w10-quote-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
                tokens,
            ),
        }
    }
}

/// The clock of the cache. Tests set it, to check the timeout and the retry without waiting.
#[cfg(not(test))]
fn clock() -> Instant {
    Instant::now()
}

#[cfg(test)]
thread_local! {
    static CLOCK: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn clock() -> Instant {
    CLOCK.with(|clock| clock.get()).unwrap_or_else(Instant::now)
}

#[cfg(test)]
fn set_clock(at: Instant) {
    CLOCK.with(|clock| clock.set(Some(at)));
}

/// The message a click on a loaded card sends: the room and the event of the quote.
fn jump(preview: &QuotePreview) -> super::Message {
    super::Message::Quote(preview.room.clone(), preview.event.clone())
}

/// The lines of a loaded card, as they are shown (the streamer mode masks the names and the
/// excerpt).
#[derive(Debug, PartialEq)]
struct Shown {
    /// The sender's name.
    sender: String,
    /// The room's name, when the quote is from another room than the current one.
    room: Option<String>,
    /// The start of the quoted text, on one line.
    excerpt: String,
}

fn shown(preview: &QuotePreview, current: Option<&RoomId>) -> Shown {
    let other_room = current.is_none_or(|room| *room != preview.room);
    Shown {
        sender: streamer::name(&preview.sender_name).into_owned(),
        room: other_room.then(|| {
            t!(
                "w10-quote-room",
                room = streamer::name(&preview.room_name).as_ref()
            )
        }),
        excerpt: reply_excerpt(&streamer::preview(&preview.body)),
    }
}

/// A loaded card: the sender, the room when it is another one, and the excerpt.
fn loaded<'a>(
    preview: &QuotePreview,
    current: Option<&RoomId>,
    tokens: &Tokens,
) -> Element<'a, super::Message> {
    let lines = shown(preview, current);
    let mut content = Column::new().spacing(tokens.space.x1).push(
        text(lines.sender)
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_primary),
    );
    if let Some(room) = lines.room {
        content = content.push(
            text(room)
                .size(tokens.font.size_body_xs)
                .color(tokens.colors.text_secondary),
        );
    }
    content = content.push(
        text(lines.excerpt)
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary),
    );
    frame(content, tokens)
}

/// The surface of a card around its content.
fn frame<'a>(
    content: impl Into<Element<'a, super::Message>>,
    tokens: &Tokens,
) -> Element<'a, super::Message> {
    let surface = tokens.colors.bg_subtle_primary;
    let radius = tokens.radius.md;
    container(content)
        .padding(tokens.space.x2)
        .width(Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(surface)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// The events a message links to, in order, without duplicates. Only text, notice and emote
/// bodies are read. Both the `https://matrix.to` links and the plain `matrix:` URIs are read.
fn targets_of(item: &TimelineItem) -> Vec<Target> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return Vec::new();
    };
    let TimelineContent::Message(message) = &event.content else {
        return Vec::new();
    };
    if !matches!(
        message.kind,
        MessageKind::Text | MessageKind::Notice | MessageKind::Emote
    ) {
        return Vec::new();
    }
    let mut out: Vec<Target> = Vec::new();
    for url in find_urls(&message.body) {
        push_link(&mut out, &url);
    }
    if message.body.contains("matrix:") {
        for uri in matrix_uris(&message.body) {
            push_link(&mut out, uri);
        }
    }
    out
}

/// Adds the event `url` links to, when it is an event link and not yet listed.
fn push_link(out: &mut Vec<Target>, url: &str) {
    let Some(link) = event_links::parse(url) else {
        return;
    };
    let target = Target {
        room: link.room,
        event: link.event,
    };
    if !out.contains(&target) {
        out.push(target);
    }
}

/// The plain `matrix:` URIs of a body: the words that start with `matrix:`, without the
/// punctuation that ends a sentence or a bracket.
fn matrix_uris(body: &str) -> impl Iterator<Item = &str> {
    body.split_whitespace()
        .filter(|word| word.starts_with("matrix:"))
        .map(|word| word.trim_end_matches(['.', ',', ';', ')', ']', '>', '"', '\'']))
}

#[cfg(test)]
mod tests {
    use lattice_core::api::UserId;
    use lattice_core::api::timeline::{MessageContent, MessageKind, TimelineContent};

    use super::super::Message;
    use super::super::testing::item_with_id;
    use super::*;
    use crate::widgets::avatar::set_streamer_mode;

    fn message_item(id: &str, body: &str) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            None,
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        )
    }

    fn link(room: &str, event: &str) -> String {
        format!("https://matrix.to/#/{room}/{event}")
    }

    fn target(room: &str, event: &str) -> Target {
        Target {
            room: room.to_owned(),
            event: EventId::from(event),
        }
    }

    fn quote(room: &str, body: &str) -> QuotePreview {
        QuotePreview {
            room: RoomId::from(room),
            room_name: "Room B".to_owned(),
            sender: UserId::from("@bob:x"),
            sender_name: "Bob".to_owned(),
            body: body.to_owned(),
            event: EventId::from("$ev"),
        }
    }

    /// The fetches the cache sent, with their request ids.
    fn asked(quotes: &mut Quotes) -> Vec<(RequestId, String, String)> {
        quotes
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Timeline(TimelineCmd::FetchQuote {
                    request,
                    room,
                    event,
                    ..
                }) => Some((request, room, event.0)),
                _ => None,
            })
            .collect()
    }

    /// `count` messages, each linking to its own event `$e<n>` of `!b:x`.
    fn messages(count: usize) -> Vec<TimelineItem> {
        (0..count)
            .map(|n| message_item(&format!("m{n}"), &link("!b:x", &format!("$e{n}"))))
            .collect()
    }

    fn entry_of<'a>(quotes: &'a Quotes, target: &Target) -> Option<&'a Entry> {
        quotes.entries.get(target).map(|slot| &slot.entry)
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_link_is_asked_once_when_on_and_never_when_off() {
        let mut quotes = Quotes::default();
        let items = [message_item("a", &link("!b:x", "$ev"))];
        quotes.sync(&items, false);
        assert!(asked(&mut quotes).is_empty(), "off: nothing is asked");
        quotes.set_enabled(true);
        assert_eq!(asked(&mut quotes).len(), 1);
        quotes.sync(&items, true);
        assert!(asked(&mut quotes).is_empty(), "asked once");
    }

    #[test]
    fn an_answer_fills_the_card() {
        let mut quotes = Quotes::default();
        quotes.sync(&[message_item("a", &link("!b:x", "$ev"))], true);
        let (request, room, event) = asked(&mut quotes).remove(0);
        assert_eq!((room.as_str(), event.as_str()), ("!b:x", "$ev"));
        quotes.on_quote(&request, &quote("!b:x", "hello"));
        assert!(matches!(
            entry_of(&quotes, &target("!b:x", "$ev")),
            Some(Entry::Ready(_))
        ));
    }

    #[test]
    fn a_refusal_shows_the_unavailable_card() {
        let mut quotes = Quotes::default();
        quotes.sync(&[message_item("a", &link("!b:x", "$ev"))], true);
        let (request, _, _) = asked(&mut quotes).remove(0);
        quotes.on_error(&request, &ErrorKind::NotFound);
        assert!(matches!(
            entry_of(&quotes, &target("!b:x", "$ev")),
            Some(Entry::Unavailable)
        ));
    }

    #[test]
    fn a_stale_or_repeated_answer_is_ignored() {
        let mut quotes = Quotes::default();
        quotes.sync(&[message_item("a", &link("!b:x", "$ev"))], true);
        let (request, _, _) = asked(&mut quotes).remove(0);
        quotes.on_error(&RequestId::next(), &ErrorKind::NotFound);
        quotes.on_quote(&request, &quote("!b:x", "first"));
        quotes.on_quote(&request, &quote("!b:x", "second"));
        quotes.on_error(&request, &ErrorKind::NotFound);
        match entry_of(&quotes, &target("!b:x", "$ev")) {
            Some(Entry::Ready(preview)) => assert_eq!(preview.body, "first"),
            other => panic!("the first answer is kept: {other:?}"),
        }
    }

    #[test]
    fn a_transient_failure_is_retried_once_after_a_minute() {
        let t0 = Instant::now();
        set_clock(t0);
        let mut quotes = Quotes::default();
        let items = [message_item("a", &link("!b:x", "$ev"))];
        quotes.sync(&items, true);
        let (request, _, _) = asked(&mut quotes).remove(0);
        quotes.on_error(&request, &ErrorKind::Network);
        assert!(matches!(
            entry_of(&quotes, &target("!b:x", "$ev")),
            Some(Entry::Failed { .. })
        ));

        set_clock(t0 + secs(59));
        quotes.sync(&items, true);
        assert!(asked(&mut quotes).is_empty(), "not before a minute");

        set_clock(t0 + secs(61));
        quotes.sync(&items, true);
        let (retry, _, _) = asked(&mut quotes).remove(0);
        quotes.on_error(
            &retry,
            &ErrorKind::RateLimited {
                retry_after_ms: None,
            },
        );
        assert!(matches!(
            entry_of(&quotes, &target("!b:x", "$ev")),
            Some(Entry::Unavailable)
        ));

        set_clock(t0 + secs(180));
        quotes.sync(&items, true);
        assert!(asked(&mut quotes).is_empty(), "retried once only");
    }

    #[test]
    fn a_request_past_its_timeout_frees_its_slot() {
        let t0 = Instant::now();
        set_clock(t0);
        let mut quotes = Quotes::default();
        let items = messages(6);
        quotes.sync(&items, true);
        assert_eq!(asked(&mut quotes).len(), MAX_IN_FLIGHT);

        set_clock(t0 + REQUEST_TIMEOUT);
        quotes.sync(&items, true);

        assert_eq!(
            asked(&mut quotes).len(),
            2,
            "the waiting events take the slots"
        );
        assert!(matches!(
            entry_of(&quotes, &target("!b:x", "$e5")),
            Some(Entry::Failed { .. })
        ));
    }

    #[test]
    fn switching_off_drops_queued_asks_and_stale_answers() {
        let mut quotes = Quotes::default();
        let items = messages(6);
        quotes.sync(&items, true);
        let before = asked(&mut quotes);
        assert_eq!(before.len(), MAX_IN_FLIGHT);

        quotes.set_enabled(false);
        quotes.on_quote(&before[0].0, &quote("!b:x", "stale"));
        quotes.set_enabled(true);

        let after = asked(&mut quotes);
        assert_eq!(after.len(), MAX_IN_FLIGHT, "the events are asked again");
        assert!(
            after
                .iter()
                .all(|(request, _, _)| before.iter().all(|(old, _, _)| old != request)),
            "new requests only"
        );
        assert!(
            !matches!(
                entry_of(&quotes, &target("!b:x", "$e5")),
                Some(Entry::Ready(_))
            ),
            "the stale answer is not applied"
        );
    }

    #[test]
    fn clearing_the_room_drops_its_asks() {
        let mut quotes = Quotes::default();
        quotes.sync(&messages(6), true);
        let before = asked(&mut quotes);

        quotes.clear_room();
        quotes.on_quote(&before[0].0, &quote("!b:x", "stale"));
        quotes.sync(&[message_item("z", &link("!c:x", "$other"))], true);

        let after = asked(&mut quotes);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].1, "!c:x");
        assert!(!matches!(
            entry_of(&quotes, &target("!b:x", "$e5")),
            Some(Entry::Ready(_))
        ));
    }

    #[test]
    fn at_most_four_fetches_are_in_flight() {
        let mut quotes = Quotes::default();
        let items = messages(6);
        quotes.sync(&items, true);
        let first = asked(&mut quotes);
        assert_eq!(first.len(), MAX_IN_FLIGHT);
        quotes.on_quote(&first[0].0, &quote("!b:x", "one"));
        assert_eq!(
            asked(&mut quotes).len(),
            1,
            "the next waiting event is sent"
        );
    }

    #[test]
    fn at_most_eight_new_asks_per_flush_nearest_the_bottom_first() {
        let mut quotes = Quotes::default();
        quotes.sync(&messages(20), true);
        let names: Vec<String> = asked(&mut quotes).into_iter().map(|(_, _, e)| e).collect();
        assert_eq!(
            names,
            ["$e19", "$e18", "$e17", "$e16"],
            "in flight, bottom first"
        );
        assert_eq!(quotes.entries.len(), ASKS_PER_FLUSH);
        assert!(entry_of(&quotes, &target("!b:x", "$e11")).is_none());
    }

    #[test]
    fn the_cache_is_a_hard_bound_when_every_entry_is_shown() {
        let mut quotes = Quotes::default();
        for n in 0..MAX_LINKS {
            quotes.set(target("!b:x", &format!("$e{n}")), Entry::Unavailable);
        }
        quotes.sync(&messages(MAX_LINKS + 1), true);
        assert_eq!(quotes.entries.len(), MAX_LINKS);
        assert!(entry_of(&quotes, &target("!b:x", &format!("$e{MAX_LINKS}"))).is_none());
        assert!(asked(&mut quotes).is_empty());
    }

    #[test]
    fn a_full_cache_evicts_its_oldest_answer_no_row_shows() {
        let mut quotes = Quotes::default();
        for n in 0..MAX_LINKS {
            let old = quote("!old:x", "old");
            quotes.set(target("!old:x", &format!("$o{n}")), Entry::Ready(old));
        }
        quotes.sync(&[message_item("a", &link("!b:x", "$new"))], true);
        assert_eq!(quotes.entries.len(), MAX_LINKS);
        assert!(
            entry_of(&quotes, &target("!old:x", "$o0")).is_none(),
            "the oldest went"
        );
        assert!(entry_of(&quotes, &target("!old:x", "$o1")).is_some());
        assert!(matches!(
            entry_of(&quotes, &target("!b:x", "$new")),
            Some(Entry::Pending { .. })
        ));
    }

    #[test]
    fn a_change_of_the_card_room_encryption_asks_again() {
        let mut quotes = Quotes::default();
        let items = [message_item("a", &link("!b:x", "$ev"))];
        quotes.sync(&items, true);
        let (request, _, _) = asked(&mut quotes).remove(0);
        quotes.on_quote(&request, &quote("!b:x", "hello"));

        quotes.set_into_encrypted(true);
        let commands = quotes.take_outbox();
        assert!(
            matches!(
                commands.as_slice(),
                [Command::Timeline(TimelineCmd::FetchQuote {
                    into_encrypted: true,
                    ..
                })]
            ),
            "asked again, for an encrypted card room"
        );

        quotes.set_into_encrypted(true);
        assert!(quotes.take_outbox().is_empty(), "no change, no ask");
    }

    #[test]
    fn a_click_on_a_loaded_card_opens_its_event() {
        let preview = quote("!b:x", "hello");
        assert!(matches!(
            jump(&preview),
            Message::Quote(room, event) if room == RoomId::from("!b:x") && event == EventId::from("$ev")
        ));
    }

    #[test]
    fn the_room_name_shows_only_for_another_room() {
        let preview = quote("!b:x", "hello");
        assert_eq!(
            shown(&preview, Some(&RoomId::from("!a:x"))).room.as_deref(),
            Some("In Room B")
        );
        assert_eq!(shown(&preview, Some(&RoomId::from("!b:x"))).room, None);
    }

    #[test]
    fn names_and_excerpt_are_masked_in_streamer_mode() {
        // The streamer flag is per thread in tests, so no serialising guard is needed.
        set_streamer_mode(true);
        let preview = quote("!b:x", "the secret plan");
        let lines = shown(&preview, Some(&RoomId::from("!a:x")));
        set_streamer_mode(false);
        assert_eq!(lines.sender, streamer::MASK);
        assert!(!lines.excerpt.contains("secret"), "{}", lines.excerpt);
        assert_eq!(
            lines.room.as_deref().map(|room| room.contains("Room B")),
            Some(false)
        );
    }

    #[test]
    fn only_event_links_of_text_messages_are_quoted() {
        let items = [
            message_item(
                "a",
                &format!("{} and https://example.org/x", link("!b:x", "$ev")),
            ),
            message_item("b", "https://matrix.to/#/!b:x"),
        ];
        let rows: Vec<Vec<Target>> = items.iter().map(targets_of).collect();
        assert_eq!(rows[0], vec![target("!b:x", "$ev")]);
        assert!(rows[1].is_empty());
    }

    #[test]
    fn a_plain_matrix_uri_in_the_body_is_quoted() {
        let item = message_item(
            "a",
            "see matrix:roomid/b:x/e/ev, and matrix:roomid/b:x/e/ev.",
        );
        assert_eq!(targets_of(&item), vec![target("!b:x", "$ev")]);
    }
}
