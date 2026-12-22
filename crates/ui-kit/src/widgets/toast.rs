//! Toasts (W5.3c): short notices at the bottom-right corner, over the screen.
//!
//! The screen owns a [`Toasts`] state. It pushes a [`Toast`], dismisses one by its id, calls
//! [`Toasts::tick`] with the instant of each message of [`Toasts::subscription`], and draws the
//! toasts with [`overlay`] over its view.
//!
//! - At most [`VISIBLE`] toasts are drawn, oldest at the top. The others wait in the queue, in
//!   order, and show when a visible one leaves.
//! - A toast's time starts at the first tick that sees it on screen: [`Toasts::push`] takes no
//!   instant. The subscription ticks only while a toast with a duration is shown or queued.
//! - Info and success toasts last [`Kind::default_duration`]; errors stay until dismissed.
//! - Errors are sticky: while four of them are visible, the timed toasts behind them wait in
//!   the queue until one of them is dismissed. Intended.
//! - A queued toast's time starts when it becomes visible, not when it was pushed. Intended.
//! - The close and action buttons are plain buttons: they take no keyboard focus in iced 0.14
//!   (D24). Not faked here.

use std::time::{Duration, Instant};

use iced::widget::{Space, column, container, row, stack};
use iced::{Background, Border, Element, Length, Subscription};

use super::accessible;
use super::button;
use super::icon::{Icon, icon, icon_button_labelled};
use super::motion;
use super::rich_text::emoji;
use crate::t;
use crate::theme::{self, Tokens};

/// Most toasts drawn at once. The others wait in the queue.
pub const VISIBLE: usize = 4;

/// Interval of [`Toasts::subscription`] (ms): a toast can expire up to this late.
pub const TICK: Duration = Duration::from_millis(250);

/// Width of a toast (px).
const WIDTH: f32 = 360.0;

/// Size of the kind's icon (px).
const ICON_SIZE: f32 = 20.0;

/// Gap from the window edges (px).
const MARGIN: f32 = 16.0;

/// The accessible name of a toast card starts with this, then the toast's text. Not drawn: the
/// drive harness (W15) finds the toasts on screen by it.
pub const ACCESSIBLE_PREFIX: &str = "toast: ";

/// Most actions a toast takes. [`Toast::action`] ignores the ones past it.
pub const MAX_ACTIONS: usize = 2;

/// What a toast says, which sets its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Information: blue icon.
    Info,
    /// Success: green icon.
    Success,
    /// Error: red icon.
    Error,
}

impl Kind {
    /// How long a toast of this kind stays: 5 s for info and success, none for an error.
    pub fn default_duration(self) -> Option<Duration> {
        match self {
            Kind::Info | Kind::Success => Some(Duration::from_secs(5)),
            Kind::Error => None,
        }
    }
}

/// One notice to show.
pub struct Toast<M> {
    /// Identifies the toast for [`Toasts::dismiss`]. The screen chooses it.
    pub id: u64,
    pub kind: Kind,
    pub text: String,
    /// The action buttons after the text, in order: their labels and the messages they send.
    /// At most [`MAX_ACTIONS`].
    pub actions: Vec<(String, M)>,
    /// How long the toast stays once shown. `None` keeps it until it is dismissed.
    pub duration: Option<Duration>,
}

impl<M> Toast<M> {
    /// A toast with the default duration of its kind and no action.
    pub fn new(id: u64, kind: Kind, text: impl Into<String>) -> Self {
        Self {
            id,
            kind,
            text: text.into(),
            actions: Vec::new(),
            duration: kind.default_duration(),
        }
    }

    /// Adds an action button after the existing ones, sending `message` when pressed. A toast
    /// takes at most [`MAX_ACTIONS`]: an action past that is ignored.
    pub fn action(mut self, label: impl Into<String>, message: M) -> Self {
        if self.actions.len() < MAX_ACTIONS {
            self.actions.push((label.into(), message));
        }
        self
    }

    /// Replaces the duration: `None` keeps the toast until it is dismissed.
    pub fn duration(mut self, duration: Option<Duration>) -> Self {
        self.duration = duration;
        self
    }

    /// The same toast with each action's message turned by `f`.
    pub fn map<N>(self, f: impl Fn(M) -> N) -> Toast<N> {
        Toast {
            id: self.id,
            kind: self.kind,
            text: self.text,
            actions: self
                .actions
                .into_iter()
                .map(|(label, message)| (label, f(message)))
                .collect(),
            duration: self.duration,
        }
    }
}

/// A toast in the queue, and when it was first seen on screen.
struct Entry<M> {
    toast: Toast<M>,
    shown_since: Option<Instant>,
}

/// The toasts of a screen: a queue, its first [`VISIBLE`] entries are drawn.
pub struct Toasts<M> {
    queue: Vec<Entry<M>>,
    /// Builds the message of a close button from the toast's id.
    on_dismiss: fn(u64) -> M,
}

impl<M: Clone> Toasts<M> {
    /// Empty state. `on_dismiss` builds the message of a toast's close button.
    pub fn new(on_dismiss: fn(u64) -> M) -> Self {
        Self {
            queue: Vec::new(),
            on_dismiss,
        }
    }

    /// Adds a toast at the end of the queue.
    pub fn push(&mut self, toast: Toast<M>) {
        self.queue.push(Entry {
            toast,
            shown_since: None,
        });
    }

    /// Removes the toast with `id`, shown or queued.
    pub fn dismiss(&mut self, id: u64) {
        self.queue.retain(|entry| entry.toast.id != id);
    }

    /// Expires the shown toasts whose duration has passed at `now`. Call it with the instant of
    /// each tick of [`Toasts::subscription`].
    pub fn tick(&mut self, now: Instant) {
        // Only the toasts shown before this tick can expire. The index counts the queue as it
        // was before the removals, so it is the position the entry had when the tick began.
        let mut index = 0;
        self.queue.retain_mut(|entry| {
            let shown_before = index < VISIBLE;
            index += 1;
            if !shown_before {
                return true;
            }
            let (Some(duration), Some(since)) = (entry.toast.duration, entry.shown_since) else {
                return true;
            };
            now.saturating_duration_since(since) < duration
        });
        // Stamped after the removals: a toast that moved up into view starts its time now.
        self.stamp_visible(now);
    }

    /// Starts the time of every visible toast that has none yet.
    fn stamp_visible(&mut self, now: Instant) {
        for entry in self.queue.iter_mut().take(VISIBLE) {
            entry.shown_since.get_or_insert(now);
        }
    }

    /// Ticks every [`TICK`] while a toast with a duration is shown or queued; nothing otherwise.
    pub fn subscription(&self) -> Subscription<Instant> {
        if self.needs_ticks() {
            iced::time::every(TICK)
        } else {
            Subscription::none()
        }
    }

    /// Whether some toast, shown or queued, expires: the only case that needs ticks.
    fn needs_ticks(&self) -> bool {
        self.queue
            .iter()
            .any(|entry| entry.toast.duration.is_some())
    }

    /// The toasts drawn now: the first [`VISIBLE`] of the queue.
    fn visible(&self) -> &[Entry<M>] {
        &self.queue[..self.queue.len().min(VISIBLE)]
    }

    /// Every toast, shown or queued.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// Whether there is no toast at all.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// The visible toasts as a column, oldest at the top, newest at the bottom.
    pub fn view<'a>(&self) -> Element<'a, M>
    where
        M: 'a,
    {
        let tokens = theme::active();
        let cards = self
            .visible()
            .iter()
            .map(|entry| motion::appear(card(&tokens, &entry.toast, self.on_dismiss)));
        column(cards).spacing(tokens.space.x2).width(WIDTH).into()
    }
}

/// `base` with the visible toasts pinned to its bottom-right corner. The toasts do not take
/// the clicks that land outside them: the base still gets them.
///
/// The root is a stack whether or not there are toasts, so the base keeps its state (scroll
/// offsets, lists) when the first toast appears or the last one leaves.
/// The base may be in a wider message type `B` than the toasts' (a host's): the toasts' messages
/// are turned with `B::from`.
pub fn overlay<'a, M: Clone + 'a, B: From<M> + 'a>(
    base: Element<'a, B>,
    toasts: &Toasts<M>,
) -> Element<'a, B> {
    let layer: Element<'a, B> = if toasts.is_empty() {
        Space::new().width(Length::Fill).height(Length::Fill).into()
    } else {
        container(toasts.view().map(B::from))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom)
            .padding(MARGIN)
            .into()
    };
    // Filling the base keeps the toasts at the window's bottom edge, whatever the base's size.
    let base = container(base).width(Length::Fill).height(Length::Fill);
    stack([base.into(), layer]).into()
}

/// One toast: its icon, text, the actions (if any) and the close button. Every action is a
/// link button, as a single action always was: the first and the second look alike, and each
/// sends its own message. The toast does not close itself on an action: the screen does.
fn card<'a, M: Clone + 'a>(
    tokens: &Tokens,
    toast: &Toast<M>,
    on_dismiss: fn(u64) -> M,
) -> Element<'a, M> {
    let colours = &tokens.colors;
    let (glyph, colour) = match toast.kind {
        Kind::Info => (Icon::Info, colours.icon_info_primary),
        Kind::Success => (Icon::CheckCircle, colours.icon_success_primary),
        Kind::Error => (Icon::Error, colours.icon_critical_primary),
    };
    let ink = colours.text_primary;
    let mut line = row![
        icon(glyph, ICON_SIZE, colour),
        emoji::text(&toast.text)
            .size(tokens.font.size_body_md)
            .color(ink)
            .width(Length::Fill),
    ]
    .spacing(tokens.space.x3)
    .align_y(iced::alignment::Vertical::Center);
    for (label, message) in &toast.actions {
        line = line.push(button::link(label, Some(message.clone())));
    }
    line = line.push(icon_button_labelled(
        Icon::Close,
        ICON_SIZE,
        Some(on_dismiss(toast.id)),
        &t!("w5-action-close"),
    ));

    let surface = colours.bg_canvas_default;
    let outline = colours.separator_primary;
    let radius = tokens.radius.md;
    let card: Element<'a, M> = container(line)
        .width(WIDTH)
        .padding([tokens.space.x3, tokens.space.x4])
        .style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border {
                color: outline,
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into();
    accessible::labelled(card, &format!("{ACCESSIBLE_PREFIX}{}", toast.text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::fonts::text;

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Dismiss(u64),
        Verify,
        Decline,
        Later,
    }

    fn state() -> Toasts<Msg> {
        Toasts::new(Msg::Dismiss)
    }

    fn ids<M>(entries: &[Entry<M>]) -> Vec<u64> {
        entries.iter().map(|entry| entry.toast.id).collect()
    }

    #[test]
    fn toast_expires_after_duration_on_tick() {
        let mut toasts = state();
        let t0 = Instant::now();
        toasts.push(Toast::<Msg>::new(1, Kind::Info, "Saved"));
        toasts.tick(t0);
        toasts.tick(t0 + Duration::from_millis(4_900));
        assert_eq!(toasts.len(), 1, "gone before its 5 s");
        toasts.tick(t0 + Duration::from_secs(5));
        assert!(toasts.is_empty(), "still there after its 5 s");
    }

    #[test]
    fn toast_error_is_sticky() {
        let mut toasts = state();
        let t0 = Instant::now();
        toasts.push(Toast::<Msg>::new(1, Kind::Error, "Could not send"));
        toasts.tick(t0);
        toasts.tick(t0 + Duration::from_secs(3_600));
        assert_eq!(toasts.len(), 1);
        assert!(!toasts.needs_ticks());
    }

    #[test]
    fn toast_queue_caps_visible_at_four_and_keeps_the_rest_queued() {
        let mut toasts = state();
        for id in 0..5 {
            toasts.push(Toast::<Msg>::new(id, Kind::Success, format!("n{id}")));
        }
        assert_eq!(ids(toasts.visible()), [0, 1, 2, 3]);
        assert_eq!(toasts.len(), 5);

        toasts.dismiss(2);
        assert_eq!(
            ids(toasts.visible()),
            [0, 1, 3, 4],
            "queued toast did not move up"
        );
    }

    #[test]
    fn toast_moved_up_starts_its_timer_on_the_tick_it_is_seen() {
        let mut toasts = state();
        let t0 = Instant::now();
        for id in 0..5 {
            toasts.push(Toast::<Msg>::new(id, Kind::Info, "x"));
        }
        toasts.tick(t0);
        toasts.tick(t0 + Duration::from_secs(5));
        assert_eq!(
            ids(toasts.visible()),
            [4],
            "the queued toast moves up at 5 s"
        );
        toasts.tick(t0 + Duration::from_secs(9));
        assert_eq!(toasts.len(), 1, "inside its own 5 s, from the 5 s tick");
        toasts.tick(t0 + Duration::from_secs(10));
        assert!(
            toasts.is_empty(),
            "its 5 s start on the tick it moved up (5 s), not later"
        );
    }

    #[test]
    fn overlay_root_does_not_change_with_the_toasts() {
        use iced::widget::scrollable;
        let base = || -> Element<'static, Msg> { scrollable(text("x")).into() };
        let mut one = state();
        one.push(Toast::<Msg>::new(1, Kind::Info, "x"));
        let base_tag = base().as_widget().tag();
        let without = overlay(base(), &state()).as_widget().tag();
        let with = overlay(base(), &one).as_widget().tag();
        assert_eq!(
            without, with,
            "the root widget changed when a toast appeared"
        );
        assert_ne!(without, base_tag, "the base is the root, not the stack");
    }

    #[test]
    fn toast_dismiss_removes_by_id() {
        let mut toasts = state();
        for id in 0..3 {
            toasts.push(Toast::<Msg>::new(id, Kind::Error, "x"));
        }
        toasts.dismiss(1);
        assert_eq!(ids(toasts.visible()), [0, 2]);
        toasts.dismiss(9);
        assert_eq!(toasts.len(), 2);
    }

    #[test]
    fn toast_subscription_needed_only_with_timed_toasts() {
        let mut toasts = state();
        assert!(!toasts.needs_ticks(), "no toast, no tick");
        toasts.push(Toast::<Msg>::new(1, Kind::Error, "sticky"));
        assert!(!toasts.needs_ticks(), "sticky toast, no tick");
        toasts.push(Toast::<Msg>::new(2, Kind::Info, "timed"));
        assert!(toasts.needs_ticks(), "timed toast needs ticks");
    }

    #[test]
    fn toast_two_actions_keep_their_order_and_messages() {
        let toast = Toast::new(1, Kind::Info, "Verify this session?")
            .action("Verify", Msg::Verify)
            .action("Decline", Msg::Decline);
        let labels: Vec<&str> = toast
            .actions
            .iter()
            .map(|(label, _)| label.as_str())
            .collect();
        assert_eq!(labels, ["Verify", "Decline"]);
        assert_eq!(toast.actions[0].1, Msg::Verify);
        assert_eq!(toast.actions[1].1, Msg::Decline);
    }

    #[test]
    fn toast_third_action_is_ignored() {
        let toast = Toast::new(1, Kind::Info, "x")
            .action("Verify", Msg::Verify)
            .action("Decline", Msg::Decline)
            .action("Later", Msg::Later);
        assert_eq!(toast.actions.len(), MAX_ACTIONS);
        assert!(toast.actions.iter().all(|(label, _)| label != "Later"));
    }

    #[test]
    fn toast_single_action_call_still_works() {
        let toast = Toast::new(1, Kind::Success, "Room created").action("View", Msg::Later);
        assert_eq!(toast.actions, vec![("View".to_owned(), Msg::Later)]);
        assert_eq!(Toast::<Msg>::new(2, Kind::Info, "x").actions.len(), 0);
    }

    #[test]
    fn toast_defaults_follow_the_kind() {
        assert_eq!(Kind::Info.default_duration(), Some(Duration::from_secs(5)));
        assert_eq!(
            Kind::Success.default_duration(),
            Some(Duration::from_secs(5))
        );
        assert_eq!(Kind::Error.default_duration(), None);
        let kept = Toast::<Msg>::new(1, Kind::Info, "x").duration(None);
        assert_eq!(kept.duration, None);
    }
}
