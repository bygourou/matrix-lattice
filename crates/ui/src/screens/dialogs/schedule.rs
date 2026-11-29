//! Schedule message dialog (W16.1): when the composer's text is sent. The presets are in one hour
//! and tomorrow at 9:00 (local time). Custom takes a date (`YYYY-MM-DD`) and a time (`HH:MM`); a
//! time that is not in the future is refused.
//!
//! The dialog never talks to the core: Schedule queues `ScheduledCmd::Schedule`, the app sends what
//! [`State::take_outbox`] returns, and the answer comes back to [`State::on_event`]. The dialog
//! ends on [`Outcome::Scheduled`] (the app then clears the composer) or [`Outcome::Closed`].

use crate::theme::fonts::text;
use chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeDelta, TimeZone};
use iced::widget::{Column, Row};
use iced::{Element, Length};
use lattice_core::api::timeline::TextMessage;
use lattice_core::api::{Command, ErrorKind, Event, RequestId, RoomId, ScheduledCmd, ScheduledEvt};

use crate::t;
use crate::theme;
use crate::widgets::modal::Dialog;
use crate::widgets::radio;
use crate::widgets::text_field;
use crate::widgets::time::{self, ClockFormat};

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 420.0;

/// The hour the "tomorrow" preset sends at, local time.
const MORNING_HOUR: u32 = 9;

/// How far ahead the "in one hour" preset sends.
const SOON: TimeDelta = TimeDelta::hours(1);

/// When the message is sent: one of the presets, or a typed time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    /// An hour from now.
    #[default]
    InOneHour,
    /// Tomorrow at 9:00, local time.
    TomorrowMorning,
    /// The date and time typed in the dialog.
    Custom,
}

impl Preset {
    /// The presets, in the order the dialog lists them.
    const ALL: [Preset; 3] = [Preset::InOneHour, Preset::TomorrowMorning, Preset::Custom];

    /// The option's label.
    fn label(self) -> String {
        match self {
            Self::InOneHour => t!("w16-scheduled-picker-in-hour"),
            Self::TomorrowMorning => t!("w16-scheduled-picker-tomorrow"),
            Self::Custom => t!("w16-scheduled-picker-custom"),
        }
    }
}

/// The dialog's state.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// The room the message goes to.
    room: Option<RoomId>,
    /// The message to send, as the composer sends it at once.
    message: Option<TextMessage>,
    /// Whether the times are shown on a 12-hour clock.
    twelve_hour: bool,
    /// The option picked.
    preset: Preset,
    /// The typed day, `YYYY-MM-DD` (Custom).
    date: String,
    /// The typed time, `HH:MM` (Custom).
    time: String,
    /// The moment the dialog was opened: the presets count from it.
    now: Option<DateTime<Local>>,
    /// The request of the schedule in flight.
    pending: Option<RequestId>,
    /// Why the last schedule was refused, shown until the next change.
    failed: Option<ErrorKind>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Pick one of the options.
    Pick(Preset),
    /// The typed day changed.
    Date(String),
    /// The typed time changed.
    Time(String),
    /// Schedule the message at the chosen time.
    Confirm,
    /// Close the dialog without scheduling.
    Close,
}

/// How the dialog ended; the app closes it on either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The message is scheduled: the app clears the composer.
    Scheduled,
    /// Closed without scheduling.
    Closed,
}

impl State {
    /// Opens the dialog for `message` in `room`, on the current time.
    pub fn open(&mut self, room: RoomId, message: TextMessage, twelve_hour: bool) {
        self.open_at(room, message, twelve_hour, Local::now());
    }

    /// [`State::open`] with the moment given.
    fn open_at(
        &mut self,
        room: RoomId,
        message: TextMessage,
        twelve_hour: bool,
        now: DateTime<Local>,
    ) {
        self.reset();
        self.room = Some(room);
        self.message = Some(message);
        self.twelve_hour = twelve_hour;
        self.now = Some(now);
        self.date = time::format_day(now.date_naive().succ_opt().unwrap_or(now.date_naive()));
        self.time = format!("{MORNING_HOUR:02}:00");
        self.open = true;
        self.outcome = None;
    }

    /// Closes the dialog without an outcome (the session ended).
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Closes the dialog and records that it was closed.
    pub fn cancel(&mut self) {
        if !self.open {
            return;
        }
        self.reset();
        self.outcome = Some(Outcome::Closed);
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The option picked.
    pub fn preset(&self) -> Preset {
        self.preset
    }

    /// Takes the commands the app must send.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The moment the message is sent, when the chosen time is in the future. `None` for a
    /// custom time that is past, or not typed as a day and a time.
    pub fn send_at(&self) -> Option<DateTime<Local>> {
        let now = self.now?;
        let at = match self.preset {
            Preset::InOneHour => now.checked_add_signed(SOON),
            Preset::TomorrowMorning => {
                let morning = NaiveTime::from_hms_opt(MORNING_HOUR, 0, 0)?;
                at_local(now.date_naive().succ_opt()?, morning)
            }
            Preset::Custom => custom_time(&self.date, &self.time),
        }?;
        (at > now).then_some(at)
    }

    /// The core is not connected, so the schedule was not sent: the dialog stays open and says so.
    pub fn send_failed(&mut self) {
        if self.pending.take().is_some() {
            self.failed = Some(ErrorKind::Network);
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::Pick(preset) => {
                self.preset = preset;
                self.failed = None;
            }
            Message::Date(date) => {
                self.date = date;
                self.failed = None;
            }
            Message::Time(time) => {
                self.time = time;
                self.failed = None;
            }
            Message::Confirm => self.confirm(),
            Message::Close => self.cancel(),
        }
    }

    /// Queues the schedule of the message at the chosen time, unless one is in flight or the time
    /// is not in the future.
    fn confirm(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (Some(room), Some(message), Some(at)) =
            (self.room.clone(), self.message.clone(), self.send_at())
        else {
            return;
        };
        let Ok(send_at_ms) = u64::try_from(at.timestamp_millis()) else {
            return;
        };
        let request = RequestId::next();
        self.pending = Some(request);
        self.failed = None;
        self.outbox.push(Command::Scheduled(ScheduledCmd::Schedule {
            request,
            room,
            message,
            send_at_ms,
        }));
    }

    /// Applies a core event: the answer to the schedule closes the dialog; a refusal keeps it open
    /// and says why.
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Scheduled(ScheduledEvt::Scheduled { request, .. })
                if self.pending == Some(*request) =>
            {
                self.reset();
                self.outcome = Some(Outcome::Scheduled);
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.pending == Some(*request) => {
                self.pending = None;
                self.failed = Some(kind.clone());
            }
            _ => {}
        }
    }

    /// The options, the typed day and time when Custom is picked, what the message says, and
    /// Schedule (on while the chosen time is in the future) and Close. `wrap` turns the dialog's
    /// messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let confirm = self.send_at().is_some() && self.pending.is_none();
        Dialog::new(t!("w16-scheduled-picker-title"), self.body().map(wrap))
            .secondary(t!("w5-action-close"), Some(wrap(Message::Close)))
            .primary(
                t!("w16-scheduled-picker-confirm"),
                confirm.then(|| wrap(Message::Confirm)),
            )
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// Clears the dialog. The outcome is left alone.
    fn reset(&mut self) {
        self.open = false;
        self.room = None;
        self.message = None;
        self.date.clear();
        self.time.clear();
        self.preset = Preset::default();
        self.now = None;
        self.pending = None;
        self.failed = None;
    }

    /// The body: the options, the custom fields, and what the message says.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let labels: Vec<(Preset, String)> = Preset::ALL
            .iter()
            .map(|preset| (*preset, preset.label()))
            .collect();
        let options: Vec<(Preset, &str)> = labels
            .iter()
            .map(|(preset, label)| (*preset, label.as_str()))
            .collect();
        let mut body = Column::new()
            .spacing(tokens.space.x3)
            .width(Length::Fill)
            .push(radio::radio_group(
                &options,
                Some(self.preset),
                Message::Pick,
            ));
        if self.preset == Preset::Custom {
            let date_label = t!("w16-scheduled-picker-date");
            let time_label = t!("w16-scheduled-picker-time");
            let date_hint = t!("w16-scheduled-picker-date-hint");
            let time_hint = t!("w16-scheduled-picker-time-hint");
            body = body.push(
                Row::new()
                    .spacing(tokens.space.x2)
                    .push(text_field::text_field(
                        Some(&date_label),
                        &self.date,
                        &date_hint,
                        Message::Date,
                    ))
                    .push(text_field::text_field(
                        Some(&time_label),
                        &self.time,
                        &time_hint,
                        Message::Time,
                    )),
            );
        }
        body.push(self.preview()).into()
    }

    /// What the message says: when it is sent, or why it cannot be scheduled.
    fn preview(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let (line, color) = match (self.send_at(), self.failed.is_some()) {
            (_, true) => (t!("w16-scheduled-failed"), colors.text_critical_primary),
            (Some(at), false) => {
                let when = at.timestamp_millis();
                let when = u64::try_from(when).unwrap_or_default();
                let clock = if self.twelve_hour {
                    ClockFormat::H12
                } else {
                    ClockFormat::H24
                };
                let when = time::full_timestamp(when, &time::local_zone(), clock);
                (
                    t!("w16-scheduled-preview", when = when),
                    colors.text_secondary,
                )
            }
            (None, false) if self.preset == Preset::Custom => (
                t!("w16-scheduled-picker-past"),
                colors.text_critical_primary,
            ),
            (None, false) => (String::new(), colors.text_secondary),
        };
        text(line)
            .size(tokens.font.size_body_sm)
            .color(color)
            .into()
    }
}

/// The local moment of `day` at `clock`, when the clock reads that way once (a DST gap has none).
fn at_local(day: NaiveDate, clock: NaiveTime) -> Option<DateTime<Local>> {
    Local.from_local_datetime(&day.and_time(clock)).earliest()
}

/// The local moment typed as a day (`YYYY-MM-DD`) and a time (`HH:MM`). `None` when either is not
/// written that way.
pub fn custom_time(day: &str, clock: &str) -> Option<DateTime<Local>> {
    let day = NaiveDate::parse_from_str(day.trim(), time::DAY_FORMAT).ok()?;
    let clock = NaiveTime::parse_from_str(clock.trim(), "%H:%M").ok()?;
    at_local(day, clock)
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::TextFormat;
    use lattice_core::api::{Area, ScheduleMode, ScheduledId, ScheduledMessage, ScheduledState};

    use super::*;

    const ROOM: &str = "!design:lattice.test";

    /// 28 Nov 2026, 20:30 local.
    fn now() -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 11, 28, 20, 30, 0)
            .earliest()
            .expect("a local time")
    }

    /// The dialog open on a message, at [`now`].
    fn opened() -> State {
        let mut state = State::default();
        let message = TextMessage {
            body: "lunch?".to_owned(),
            format: TextFormat::Plain,
            kind: Default::default(),
            emoticons: Vec::new(),
        };
        state.open_at(RoomId::from(ROOM), message, false, now());
        state
    }

    /// The schedule commands queued so far.
    fn schedules(state: &mut State) -> Vec<(RequestId, u64)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Scheduled(ScheduledCmd::Schedule {
                    request,
                    send_at_ms,
                    ..
                }) => Some((request, send_at_ms)),
                _ => None,
            })
            .collect()
    }

    fn ms(at: DateTime<Local>) -> u64 {
        u64::try_from(at.timestamp_millis()).expect("after the epoch")
    }

    #[test]
    fn in_one_hour_is_an_hour_after_now() {
        let state = opened();
        assert_eq!(state.send_at(), Some(now() + SOON));
    }

    #[test]
    fn tomorrow_is_nine_in_the_morning_of_the_next_day() {
        let mut state = opened();
        state.update(Message::Pick(Preset::TomorrowMorning));
        let expected = Local
            .with_ymd_and_hms(2026, 11, 29, 9, 0, 0)
            .earliest()
            .expect("a local time");
        assert_eq!(state.send_at(), Some(expected));
    }

    #[test]
    fn custom_time_must_be_in_the_future() {
        let mut state = opened();
        state.update(Message::Pick(Preset::Custom));
        state.update(Message::Date("2026-11-27".to_owned()));
        state.update(Message::Time("09:00".to_owned()));
        assert_eq!(state.send_at(), None, "a past day is refused");

        state.update(Message::Date("2026-12-01".to_owned()));
        assert!(state.send_at().is_some(), "a future day is accepted");
    }

    #[test]
    fn custom_time_must_be_typed_as_day_and_clock() {
        assert!(custom_time("2026-12-01", "09:30").is_some());
        assert!(custom_time("01/12/2026", "09:30").is_none());
        assert!(custom_time("2026-12-01", "9h30").is_none());
    }

    #[test]
    fn confirm_queues_the_schedule_at_the_chosen_time() {
        let mut state = opened();
        state.update(Message::Confirm);

        let queued = schedules(&mut state);

        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].1, ms(now() + SOON));
        assert!(state.is_open(), "the dialog waits for the answer");
    }

    #[test]
    fn confirm_with_a_past_custom_time_queues_nothing() {
        let mut state = opened();
        state.update(Message::Pick(Preset::Custom));
        state.update(Message::Date("2026-11-01".to_owned()));
        state.update(Message::Confirm);
        assert!(schedules(&mut state).is_empty());
    }

    #[test]
    fn confirm_is_ignored_while_a_schedule_is_in_flight() {
        let mut state = opened();
        state.update(Message::Confirm);
        state.update(Message::Confirm);
        assert_eq!(schedules(&mut state).len(), 1);
    }

    #[test]
    fn scheduled_answer_closes_the_dialog_with_an_outcome() {
        let mut state = opened();
        state.update(Message::Confirm);
        let (request, _) = schedules(&mut state)[0];
        let item = ScheduledMessage {
            id: ScheduledId("txn_1".to_owned()),
            room: RoomId::from(ROOM),
            message: TextMessage {
                body: "lunch?".to_owned(),
                format: TextFormat::Plain,
                kind: Default::default(),
                emoticons: Vec::new(),
            },
            send_at_ms: ms(now() + SOON),
            mode: ScheduleMode::Local,
            state: ScheduledState::Pending,
        };

        state.on_event(&Event::Scheduled(ScheduledEvt::Scheduled { request, item }));

        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Scheduled));
    }

    #[test]
    fn refused_schedule_keeps_the_dialog_open_for_a_retry() {
        let mut state = opened();
        state.update(Message::Confirm);
        let (request, _) = schedules(&mut state)[0];

        state.on_event(&Event::Error {
            area: Area::Scheduled,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.is_open());
        assert_eq!(state.failed, Some(ErrorKind::Network));
        state.update(Message::Confirm);
        assert_eq!(schedules(&mut state).len(), 1, "a retry is queued");
    }

    #[test]
    fn close_records_that_it_was_closed() {
        let mut state = opened();
        state.update(Message::Close);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn answers_for_another_request_are_ignored() {
        let mut state = opened();
        state.update(Message::Confirm);
        let (request, _) = schedules(&mut state)[0];
        let other = RequestId::next();
        assert_ne!(other, request);

        state.on_event(&Event::Error {
            area: Area::Scheduled,
            request: Some(other),
            kind: ErrorKind::Network,
        });

        assert!(state.is_open());
        assert_eq!(state.failed, None);
    }
}
