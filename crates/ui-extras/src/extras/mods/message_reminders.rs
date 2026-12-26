//! The Message reminders mod: its dialog (the reminders, and the choice of a time) and its settings
//! page. The entry of the message menu and the button of the space bar open the dialog; the app
//! shows the reminders that are due (`app/reminders.rs`).
//!
//! Every list of the core replaces the one shown, whatever request it answers: they come in the
//! order the store changed.

use core_api::extras::{
    MessageRemindersCmd, MessageRemindersEvt, MessageRemindersSettings, ModEvt, REMINDERS_MAX,
    Reminder,
};
use core_api::{Area, Command, Event, EventId, ExtrasEvt, FeatureId, RequestId, RoomId};
use iced::widget::{column, row};
use iced::{Alignment, Color, Element, Length, Task};

use super::super::streamer;
use super::{Intent, Page, UiMod};
use crate::t;
use crate::theme::fonts::{self, text};
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::radio::radio_group;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;
use crate::widgets::time::{self, ClockFormat, local_zone};
use crate::widgets::toggle::toggle;

const HOUR_MS: u64 = 3_600_000;
/// The hour of the "This evening" choice.
const EVENING_HOUR: u32 = 18;
/// The hour of the choices of another day.
const MORNING_HOUR: u32 = 9;

/// A time the dialog offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    /// An hour from now.
    #[default]
    InOneHour,
    /// Today at 18:00. Not offered once it is past.
    ThisEvening,
    /// Tomorrow at 9:00.
    Tomorrow,
    /// Monday at 9:00. Not offered on a Sunday, when it is tomorrow.
    NextMonday,
    /// The typed day and time.
    Custom,
}

impl Preset {
    const ALL: [Self; 5] = [
        Self::InOneHour,
        Self::ThisEvening,
        Self::Tomorrow,
        Self::NextMonday,
        Self::Custom,
    ];

    /// The moment of the choice for someone who looks at `now_ms`, on the clocks of this machine.
    /// `None` when it is not offered then, and for `Custom`.
    fn moment(self, now_ms: u64) -> Option<u64> {
        let zone = local_zone();
        match self {
            Self::InOneHour => Some(now_ms + HOUR_MS),
            Self::ThisEvening => {
                time::day_hour(now_ms, 0, EVENING_HOUR, &zone).filter(|at| *at > now_ms)
            }
            Self::Tomorrow => time::day_hour(now_ms, 1, MORNING_HOUR, &zone),
            Self::NextMonday => {
                let days = time::days_to_monday(now_ms, &zone).filter(|days| *days > 1)?;
                time::day_hour(now_ms, days, MORNING_HOUR, &zone)
            }
            Self::Custom => None,
        }
    }

    fn name(self) -> String {
        match self {
            Self::InOneHour => t!("mod-message-reminders-in-hour"),
            Self::ThisEvening => t!("mod-message-reminders-evening"),
            // Its moment names it: "Tomorrow at 09:00".
            Self::Tomorrow => String::new(),
            Self::NextMonday => t!("mod-message-reminders-monday"),
            Self::Custom => t!("mod-message-reminders-custom"),
        }
    }
}

/// The choice of a time for a message.
#[derive(Debug)]
struct Picker {
    room: RoomId,
    event: EventId,
    /// When it was opened: the choices count from it, so what is shown is what is saved.
    opened_ms: u64,
    preset: Preset,
    /// The typed day, `2026-03-31`.
    day: String,
    /// The typed time.
    clock: String,
    /// Whether it was opened from the list, which is shown again after it.
    from_list: bool,
    /// The save awaiting its answer, and its time.
    saving: Option<(RequestId, u64)>,
    /// The removal awaiting its answer.
    removing: Option<RequestId>,
    /// Why the last save did not go through.
    refused: Option<Refused>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    /// The time passed while the dialog was open.
    Past,
    /// The account has too many reminders.
    TooMany,
    /// The core refused.
    Failed,
}

/// State of the mod.
#[derive(Debug, Default)]
pub struct State {
    /// The settings, as the core last answered or as changed since. `None` until the first answer.
    settings: Option<MessageRemindersSettings>,
    /// The last settings request sent, while its answer is awaited: only that answer applies.
    settings_awaited: Option<RequestId>,
    /// Whether the last change of the settings failed.
    settings_failed: bool,
    /// The reminders. `None` until the first list.
    reminders: Option<Vec<Reminder>>,
    /// The last read or change of the list, while its answer is awaited.
    list_awaited: Option<RequestId>,
    /// Whether the last read or change of the list failed.
    list_failed: bool,
    /// The choice of a time, when the dialog shows it instead of the list.
    picker: Option<Picker>,
    /// Whether times are written on a 12-hour clock. Set by the app.
    twelve_hour: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// What the app is asked to do.
    intents: Vec<Intent>,
}

/// Messages of the mod.
#[derive(Clone, Debug)]
pub enum Message {
    /// Opens the dialog on the choice of a time for a message.
    Pick(RoomId, EventId),
    /// Opens the dialog on the list.
    OpenList,
    /// The user chose Change time on a reminder of the list.
    Change(RoomId, EventId),
    /// The user chose Remove on a reminder of the list.
    Remove(RoomId, EventId),
    /// The user chose Open message on a reminder.
    Open(RoomId, EventId),
    /// The user chose to remove the reminders that fired.
    ClearFired,
    /// The user picked one of the times.
    Preset(Preset),
    /// The user typed the day.
    Day(String),
    /// The user typed the time.
    Clock(String),
    /// The user chose Set reminder.
    Save,
    /// The user chose Remove reminder in the choice of a time.
    RemovePicked,
    /// The user went back from the choice of a time to the list, or closed the dialog.
    Back,
    /// The user switched the notifications while the room is open.
    NotifyOpenRoom(bool),
}

impl UiMod for State {
    type Message = Message;
    const FEATURE: FeatureId = FeatureId::MessageReminders;
    const SETTINGS_PAGE: bool = true;

    fn feature_changed(&mut self, on: bool) {
        if !on {
            return;
        }
        if self.settings.is_none() && self.settings_awaited.is_none() {
            self.send_settings(|request| MessageRemindersCmd::GetSettings { request });
        }
        if self.reminders.is_none() && self.list_awaited.is_none() {
            self.send_list(|request| MessageRemindersCmd::List { request });
        }
    }

    fn on_event(&mut self, event: &Event) {
        match event {
            Event::Extras(ExtrasEvt::Mod(ModEvt::MessageReminders(event))) => match event {
                MessageRemindersEvt::Settings { request, settings } => {
                    if *request == self.settings_awaited {
                        self.settings_awaited = None;
                        self.settings = Some(settings.clone());
                    }
                }
                MessageRemindersEvt::List { request, reminders } => {
                    self.reminders = Some(reminders.clone());
                    if request.is_some() {
                        self.answered(*request);
                    }
                }
                // The app shows it.
                MessageRemindersEvt::Due { .. } => {}
            },
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.apply(message, time::now_ms());
        Task::none()
    }

    fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    fn reset(&mut self) {
        *self = Self {
            twelve_hour: self.twelve_hour,
            ..Self::default()
        };
    }

    fn settings_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let mut lines = column![
            note(tokens, t!("mod-message-reminders-description")),
            toggle(
                t!("mod-message-reminders-open-room"),
                self.settings
                    .as_ref()
                    .is_some_and(|settings| settings.notify_open_room),
                self.settings.as_ref().map(|_| Message::NotifyOpenRoom),
            ),
            note(tokens, t!("mod-message-reminders-open-room-help")),
            button::secondary(&t!("mod-message-reminders-show"), Some(Message::OpenList)),
        ]
        .spacing(tokens.space.x4)
        .width(Length::Fill);
        if self.settings_failed {
            lines = lines.push(critical(tokens, t!("mod-message-reminders-failed")));
        }
        lines.into()
    }

    fn dialog_title(&self) -> String {
        match &self.picker {
            Some(picker) if self.waiting(&picker.room, &picker.event).is_some() => {
                t!("mod-message-reminders-change-title")
            }
            Some(_) => t!("mod-message-reminders-pick-title"),
            None => t!("mod-message-reminders-list-title"),
        }
    }

    fn dialog_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let body = match &self.picker {
            Some(picker) => self.picker_view(picker, tokens),
            None => self.list_view(tokens),
        };
        scroll::vertical(
            iced::widget::container(body)
                .padding([0.0, tokens.space.x4])
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .into()
    }

    fn dialog_closed(&mut self) {
        self.picker = None;
        self.list_failed = false;
    }
}

impl State {
    /// Sets how the times are written.
    pub fn set_twelve_hour(&mut self, on: bool) {
        self.twelve_hour = on;
    }

    /// The reminder of a message that still waits.
    pub fn waiting(&self, room: &RoomId, event: &EventId) -> Option<&Reminder> {
        self.reminders.as_deref()?.iter().find(|reminder| {
            reminder.fired_ms.is_none() && &reminder.room == room && &reminder.event == event
        })
    }

    /// Handles a message at `now_ms`.
    fn apply(&mut self, message: Message, now_ms: u64) {
        match message {
            Message::Pick(room, event) => {
                self.open_picker(room, event, false, now_ms);
                self.show_dialog();
            }
            Message::OpenList => {
                self.picker = None;
                self.send_list(|request| MessageRemindersCmd::List { request });
                self.show_dialog();
            }
            Message::Change(room, event) => self.open_picker(room, event, true, now_ms),
            Message::Remove(room, event) => self.send_list(|request| MessageRemindersCmd::Remove {
                request,
                room,
                event,
            }),
            // The app tells the core that the message was opened.
            Message::Open(room, event) => self.intents.push(Intent::OpenReminder { room, event }),
            Message::ClearFired => {
                self.send_list(|request| MessageRemindersCmd::ClearFired { request });
            }
            Message::Preset(preset) => self.edit(|picker| picker.preset = preset),
            Message::Day(day) => self.edit(|picker| picker.day = day),
            Message::Clock(clock) => self.edit(|picker| picker.clock = clock),
            Message::Save => self.save(now_ms),
            Message::RemovePicked => self.remove_picked(),
            Message::Back => self.leave_picker(),
            Message::NotifyOpenRoom(notify_open_room) => {
                let settings = MessageRemindersSettings { notify_open_room };
                self.settings = Some(settings.clone());
                self.send_settings(|request| MessageRemindersCmd::SetSettings {
                    request,
                    settings,
                });
            }
        }
    }

    fn show_dialog(&mut self) {
        self.intents
            .push(Intent::OpenModDialog(Page::MessageReminders));
    }

    /// Shows the choice of a time. A reminder that waits starts on its own time, a new
    /// one in an hour: with the day on tomorrow, a time typed for today would be a day late.
    fn open_picker(&mut self, room: RoomId, event: EventId, from_list: bool, now_ms: u64) {
        let zone = local_zone();
        let waiting = self.waiting(&room, &event).map(|reminder| reminder.due_ms);
        let typed = waiting
            .or_else(|| Preset::InOneHour.moment(now_ms))
            .unwrap_or(now_ms);
        self.picker = Some(Picker {
            room,
            event,
            opened_ms: now_ms,
            preset: if waiting.is_some() {
                Preset::Custom
            } else {
                Preset::default()
            },
            day: time::day_text(typed, &zone),
            clock: time::clock_text(typed, &zone),
            from_list,
            saving: None,
            removing: None,
            refused: None,
        });
    }

    fn edit(&mut self, change: impl FnOnce(&mut Picker)) {
        if let Some(picker) = &mut self.picker {
            picker.refused = None;
            change(picker);
        }
    }

    /// Sends the chosen time, unless it is past or the account has too many reminders.
    fn save(&mut self, now_ms: u64) {
        let waiting = self.reminders.as_deref().unwrap_or_default().iter();
        let waiting = waiting.filter(|reminder| reminder.fired_ms.is_none());
        let full = waiting.count() >= REMINDERS_MAX as usize;
        let Some(picker) = &mut self.picker else {
            return;
        };
        if picker.busy() {
            return;
        }
        let Some(due_ms) = picker.moment() else {
            return;
        };
        let known = self.reminders.as_deref().unwrap_or_default().iter();
        let has_one = known.clone().any(|reminder| {
            reminder.fired_ms.is_none()
                && reminder.room == picker.room
                && reminder.event == picker.event
        });
        picker.refused = if due_ms <= now_ms {
            Some(Refused::Past)
        } else if full && !has_one {
            Some(Refused::TooMany)
        } else {
            None
        };
        if picker.refused.is_some() {
            return;
        }
        let request = RequestId::next();
        picker.saving = Some((request, due_ms));
        let command = MessageRemindersCmd::Set {
            request,
            room: picker.room.clone(),
            event: picker.event.clone(),
            due_ms,
        };
        self.outbox.push(command.into());
    }

    fn remove_picked(&mut self) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        if picker.busy() {
            return;
        }
        let request = RequestId::next();
        picker.removing = Some(request);
        picker.refused = None;
        let command = MessageRemindersCmd::Remove {
            request,
            room: picker.room.clone(),
            event: picker.event.clone(),
        };
        self.outbox.push(command.into());
    }

    /// Goes back to the list the choice was opened from, or closes the dialog.
    fn leave_picker(&mut self) {
        if !self.picker.take().is_some_and(|picker| picker.from_list) {
            self.intents.push(Intent::CloseOverlay);
        }
    }

    /// The core did what `request` asked.
    fn answered(&mut self, request: Option<RequestId>) {
        if self.list_awaited == request {
            self.list_awaited = None;
            self.list_failed = false;
        }
        let Some(picker) = &self.picker else {
            return;
        };
        let done = match picker.saving {
            Some((saving, due_ms)) if Some(saving) == request => {
                let when = self.moment_text(due_ms, time::now_ms());
                t!("mod-message-reminders-set-toast", when = when)
            }
            _ if picker.removing.is_some() && picker.removing == request => {
                t!("mod-message-reminders-removed-toast")
            }
            _ => return,
        };
        self.intents.push(Intent::Toast(done));
        self.leave_picker();
    }

    fn on_error(&mut self, request: RequestId) {
        if self.settings_awaited == Some(request) {
            self.settings_awaited = None;
            // A failed read is not tried again; a failed change shows the stored settings.
            if self.settings.take().is_some() {
                self.send_settings(|request| MessageRemindersCmd::GetSettings { request });
            }
            self.settings_failed = true;
        }
        if self.list_awaited == Some(request) {
            self.list_awaited = None;
            self.list_failed = true;
        }
        if let Some(picker) = &mut self.picker
            && picker.awaits(request)
        {
            picker.saving = None;
            picker.removing = None;
            picker.refused = Some(Refused::Failed);
        }
    }

    fn send_settings(&mut self, command: impl FnOnce(RequestId) -> MessageRemindersCmd) {
        let request = RequestId::next();
        self.settings_awaited = Some(request);
        self.settings_failed = false;
        self.outbox.push(command(request).into());
    }

    fn send_list(&mut self, command: impl FnOnce(RequestId) -> MessageRemindersCmd) {
        let request = RequestId::next();
        self.list_awaited = Some(request);
        self.list_failed = false;
        self.outbox.push(command(request).into());
    }

    fn moment_text(&self, at_ms: u64, now_ms: u64) -> String {
        time::moment_label(at_ms, now_ms, &local_zone(), self.clock_format())
    }

    fn clock_format(&self) -> ClockFormat {
        if self.twelve_hour {
            ClockFormat::H12
        } else {
            ClockFormat::H24
        }
    }

    fn picker_view<'a>(&'a self, picker: &'a Picker, tokens: &Tokens) -> Element<'a, Message> {
        let labels: Vec<(Preset, String)> = Preset::ALL
            .into_iter()
            .filter_map(|preset| {
                let at = match preset.moment(picker.opened_ms) {
                    Some(at) => at,
                    None if preset == Preset::Custom => return Some((preset, preset.name())),
                    None => return None,
                };
                let when = match preset {
                    Preset::InOneHour | Preset::ThisEvening => {
                        time::clock(at, &local_zone(), self.clock_format())
                    }
                    _ => self.moment_text(at, picker.opened_ms),
                };
                Some((
                    preset,
                    if preset == Preset::Tomorrow {
                        when
                    } else {
                        t!(
                            "mod-message-reminders-choice",
                            name = preset.name(),
                            when = when
                        )
                    },
                ))
            })
            .collect();
        let options: Vec<(Preset, &str)> = labels
            .iter()
            .map(|(preset, label)| (*preset, label.as_str()))
            .collect();
        let mut lines = column![radio_group(&options, Some(picker.preset), Message::Preset)]
            .spacing(tokens.space.x4)
            .width(Length::Fill);
        if picker.preset == Preset::Custom {
            let (day, clock) = (
                t!("mod-message-reminders-day"),
                t!("mod-message-reminders-time"),
            );
            lines = lines.push(
                row![
                    text_field(
                        Some(&day),
                        &picker.day,
                        &t!("mod-message-reminders-day-hint"),
                        Message::Day,
                    )
                    .on_submit(Message::Save),
                    text_field(
                        Some(&clock),
                        &picker.clock,
                        &t!("mod-message-reminders-time-hint"),
                        Message::Clock,
                    )
                    .on_submit(Message::Save),
                ]
                .spacing(tokens.space.x3),
            );
            lines = lines.push(match picker.moment() {
                Some(at) => note(tokens, self.moment_text(at, picker.opened_ms)),
                None => critical(tokens, t!("mod-message-reminders-unreadable")),
            });
        }
        if let Some(refused) = picker.refused {
            lines = lines.push(critical(
                tokens,
                match refused {
                    Refused::Past => t!("mod-message-reminders-past"),
                    Refused::TooMany => t!(
                        "mod-message-reminders-too-many",
                        count = REMINDERS_MAX.to_string()
                    ),
                    Refused::Failed => t!("mod-message-reminders-failed"),
                },
            ));
        }
        let ready = !picker.busy() && picker.moment().is_some();
        let has_one = self.waiting(&picker.room, &picker.event).is_some();
        let mut actions = row![
            button::primary(
                &if has_one {
                    t!("mod-message-reminders-save")
                } else {
                    t!("mod-message-reminders-set")
                },
                ready.then_some(Message::Save),
            ),
            button::secondary(
                &if picker.from_list {
                    t!("mod-message-reminders-back")
                } else {
                    t!("mod-message-reminders-cancel")
                },
                Some(Message::Back),
            ),
        ]
        .spacing(tokens.space.x2);
        // The list has its own Remove.
        if has_one && !picker.from_list {
            actions = actions.push(button::destructive_secondary(
                &t!("mod-message-reminders-remove"),
                (!picker.busy()).then_some(Message::RemovePicked),
            ));
        }
        lines
            .push(actions.wrap().vertical_spacing(tokens.space.x2))
            .push(note(tokens, t!("mod-message-reminders-device-note")))
            .into()
    }

    fn list_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let mut lines = column![].spacing(tokens.space.x6).width(Length::Fill);
        if self.list_failed {
            lines = lines.push(critical(
                tokens,
                if self.reminders.is_some() {
                    t!("mod-message-reminders-failed")
                } else {
                    t!("mod-message-reminders-unread")
                },
            ));
        }
        let Some(reminders) = &self.reminders else {
            if !self.list_failed {
                lines = lines.push(note(tokens, t!("mod-message-reminders-loading")));
            }
            return lines.into();
        };
        if reminders.is_empty() {
            return lines
                .push(
                    text(t!("mod-message-reminders-empty"))
                        .size(tokens.font.size_body_md)
                        .color(tokens.colors.text_primary),
                )
                .push(note(tokens, t!("mod-message-reminders-empty-help")))
                .into();
        }
        let now_ms = time::now_ms();
        let (waiting, fired): (Vec<&Reminder>, Vec<&Reminder>) = reminders
            .iter()
            .partition(|reminder| reminder.fired_ms.is_none());
        let has_waiting = !waiting.is_empty();
        for reminder in waiting {
            lines = lines.push(self.reminder_view(reminder, now_ms, tokens));
        }
        if !fired.is_empty() {
            if has_waiting {
                lines = lines.push(heading(tokens, t!("mod-message-reminders-fired")));
            }
            for reminder in fired {
                lines = lines.push(self.reminder_view(reminder, now_ms, tokens));
            }
            lines = lines.push(button::secondary(
                &t!("mod-message-reminders-clear"),
                Some(Message::ClearFired),
            ));
        }
        lines.into()
    }

    /// One reminder: when it is due, the start of the message, who sent it and where, then its
    /// buttons. The spoken labels name the sender.
    fn reminder_view<'a>(
        &self,
        reminder: &'a Reminder,
        now_ms: u64,
        tokens: &Tokens,
    ) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let when = self.moment_text(reminder.due_ms, now_ms);
        let when = if reminder.fired_ms.is_some() {
            t!("mod-message-reminders-was-due", when = when)
        } else {
            when
        };
        let sender = streamer::name(&reminder.sender_name.0).into_owned();
        let room = streamer::name(&reminder.room_name.0).into_owned();
        let place = if reminder.sender_name.0.is_empty() || sender == room {
            room
        } else {
            t!(
                "mod-message-reminders-place",
                sender = sender.as_str(),
                room = room
            )
        };
        let (body, body_colour) = match &reminder.preview {
            _ if reminder.gone => (t!("mod-message-reminders-gone"), colours.text_secondary),
            Some(preview) => (
                streamer::preview(&preview.0).into_owned(),
                colours.text_primary,
            ),
            None => (
                t!("mod-message-reminders-no-preview"),
                colours.text_secondary,
            ),
        };
        let key = || (reminder.room.clone(), reminder.event.clone());
        let action = |label: String, message: fn(RoomId, EventId) -> Message| {
            let (room, event) = key();
            let spoken = t!(
                "mod-message-reminders-action-named",
                action = label.as_str(),
                sender = sender.as_str()
            );
            button::labelled(
                button::secondary(&label, Some(message(room, event))),
                &spoken,
            )
        };
        let mut actions = row![].spacing(tokens.space.x2);
        if !reminder.gone {
            actions = actions.push(action(t!("mod-message-reminders-open"), Message::Open));
            actions = actions.push(action(
                if reminder.fired_ms.is_some() {
                    t!("mod-message-reminders-again")
                } else {
                    t!("mod-message-reminders-change")
                },
                Message::Change,
            ));
        }
        actions = actions.push(action(
            t!("mod-message-reminders-remove-short"),
            Message::Remove,
        ));
        column![
            heading(tokens, when),
            text(body)
                .size(tokens.font.size_body_md)
                .color(body_colour)
                .width(Length::Fill),
            text(place)
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .width(Length::Fill),
            actions
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(tokens.space.x2),
        ]
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
    }
}

impl Picker {
    /// The chosen moment. `None` when the typed one cannot be read.
    fn moment(&self) -> Option<u64> {
        match self.preset {
            Preset::Custom => time::typed_moment(&self.day, &self.clock, &local_zone()),
            preset => preset.moment(self.opened_ms),
        }
    }

    fn busy(&self) -> bool {
        self.saving.is_some() || self.removing.is_some()
    }

    fn awaits(&self, request: RequestId) -> bool {
        self.saving.is_some_and(|(saving, _)| saving == request) || self.removing == Some(request)
    }
}

/// What the notification of a reminder says: a title, and a body.
pub struct DueText {
    /// "Reminder", with the room, or that it was missed.
    pub title: String,
    /// The sender and the start of the message, or what replaces them.
    pub body: String,
}

/// The texts of a reminder that is due. `hidden` leaves out the names and the message (the
/// streamer mode).
pub fn due_text(reminder: &Reminder, missed: bool, hidden: bool, twelve_hour: bool) -> DueText {
    let mut title = if missed {
        t!("mod-message-reminders-due-missed")
    } else {
        t!("mod-message-reminders-due")
    };
    let mut body = match &reminder.preview {
        _ if hidden => t!("mod-message-reminders-due-hidden"),
        _ if reminder.gone => t!("mod-message-reminders-gone"),
        Some(preview) if reminder.sender_name.0.is_empty() => preview.0.clone(),
        Some(preview) => format!("{}: {}", reminder.sender_name.0, preview.0),
        None => t!("mod-message-reminders-due-no-preview"),
    };
    if !hidden && !reminder.room_name.0.is_empty() {
        title = format!("{title} · {}", reminder.room_name.0);
    }
    if missed {
        let clock = State {
            twelve_hour,
            ..State::default()
        };
        let when = clock.moment_text(reminder.due_ms, time::now_ms());
        let due = t!("mod-message-reminders-was-due", when = when);
        body = format!("{due}\n{body}");
    }
    DueText { title, body }
}

fn note<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    small(tokens, line, tokens.colors.text_secondary)
}

fn critical<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    small(tokens, line, tokens.colors.text_critical_primary)
}

fn small<'a>(tokens: &Tokens, line: String, colour: Color) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_sm)
        .color(colour)
        .into()
}

fn heading<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(theme::active().colors.text_primary)
        .into()
}

#[cfg(test)]
mod tests {
    use core_api::extras::{ModCmd, ReminderText};
    use core_api::{ErrorKind, ExtrasCmd};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:example.org")
    }

    fn event() -> EventId {
        EventId::from("$event:example.org")
    }

    fn reminder(due_ms: u64, fired_ms: Option<u64>) -> Reminder {
        Reminder {
            room: room(),
            event: event(),
            room_name: ReminderText("Design".to_owned()),
            sender_name: ReminderText("Alice".to_owned()),
            preview: Some(ReminderText("the plan".to_owned())),
            gone: false,
            due_ms,
            fired_ms,
        }
    }

    fn list(request: Option<RequestId>, reminders: Vec<Reminder>) -> Event {
        MessageRemindersEvt::List { request, reminders }.into()
    }

    fn loaded(reminders: Vec<Reminder>) -> State {
        let mut state = State::default();
        state.on_event(&list(None, reminders));
        state
    }

    /// The time and the request of the save sent, if one was.
    fn saved(state: &mut State) -> Option<(RequestId, u64)> {
        state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Extras(ExtrasCmd::Mod(ModCmd::MessageReminders(
                    MessageRemindersCmd::Set {
                        request, due_ms, ..
                    },
                ))) => Some((request, due_ms)),
                _ => None,
            })
    }

    /// The local moment of a day of December 2026 (the 27th is a Sunday).
    fn at(day: u32, clock: &str) -> u64 {
        time::typed_moment(&format!("2026-12-{day:02}"), clock, &local_zone()).unwrap()
    }

    #[test]
    fn presets_that_are_past_or_repeat_another_are_not_offered() {
        let offered = |now| {
            Preset::ALL
                .into_iter()
                .filter(|preset| preset.moment(now).is_some())
                .collect::<Vec<_>>()
        };
        use Preset::*;
        assert_eq!(
            offered(at(23, "17:59")),
            [InOneHour, ThisEvening, Tomorrow, NextMonday]
        );
        assert_eq!(offered(at(23, "18:00")), [InOneHour, Tomorrow, NextMonday]);
        assert_eq!(offered(at(27, "19:00")), [InOneHour, Tomorrow]);
    }

    #[test]
    fn save_sends_the_time_shown_then_closes_with_a_toast() {
        let now = at(23, "23:58");
        let mut state = loaded(Vec::new());
        state.apply(Message::Pick(room(), event()), now);
        state.take_intents();
        state.apply(Message::Preset(Preset::Tomorrow), now);
        // Saved after midnight: still the day that was shown.
        state.apply(Message::Save, at(24, "00:03"));
        let (request, due_ms) = saved(&mut state).unwrap();
        assert_eq!(due_ms, at(24, "09:00"));
        state.apply(Message::Save, now);
        assert!(saved(&mut state).is_none(), "one save at a time");
        assert!(state.take_intents().is_empty(), "open until the answer");

        state.on_event(&list(Some(request), vec![reminder(due_ms, None)]));
        let intents = state.take_intents();
        assert!(matches!(
            intents.as_slice(),
            [Intent::Toast(_), Intent::CloseOverlay]
        ));
    }

    #[test]
    fn time_typed_for_a_new_reminder_is_today() {
        let now = at(23, "12:00");
        let mut state = loaded(Vec::new());
        state.apply(Message::Pick(room(), event()), now);
        state.apply(Message::Preset(Preset::Custom), now);
        state.apply(Message::Clock("16:30".to_owned()), now);
        let picker = state.picker.as_ref().unwrap();
        assert_eq!(picker.moment(), Some(at(23, "16:30")));
    }

    #[test]
    fn past_or_unreadable_time_is_not_sent() {
        let now = at(23, "12:00");
        let mut state = loaded(Vec::new());
        state.apply(Message::Pick(room(), event()), now);
        state.apply(Message::Preset(Preset::Custom), now);
        state.apply(Message::Day("2026-12-23".to_owned()), now);
        state.apply(Message::Clock("11:00".to_owned()), now);
        state.apply(Message::Save, now);
        assert!(saved(&mut state).is_none());
        assert_eq!(state.picker.as_ref().unwrap().refused, Some(Refused::Past));
        state.apply(Message::Clock("soon".to_owned()), now);
        assert_eq!(state.picker.as_ref().unwrap().refused, None);
        state.apply(Message::Save, now);
        assert!(saved(&mut state).is_none());
    }

    #[test]
    fn failed_save_keeps_the_dialog_and_what_was_typed() {
        let now = at(23, "12:00");
        let mut state = loaded(Vec::new());
        state.apply(Message::Pick(room(), event()), now);
        state.take_intents();
        state.apply(Message::Preset(Preset::Custom), now);
        state.apply(Message::Clock("15:15".to_owned()), now);
        state.apply(Message::Save, now);
        let (request, _) = saved(&mut state).unwrap();
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        let picker = state.picker.as_ref().unwrap();
        assert_eq!(picker.refused, Some(Refused::Failed));
        assert_eq!(picker.clock, "15:15");
        assert!(!picker.busy());
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn change_starts_on_the_time_of_the_reminder_and_returns_to_the_list() {
        let now = at(23, "12:00");
        let mut state = loaded(vec![reminder(at(29, "14:30"), None)]);
        state.apply(Message::Change(room(), event()), now);
        let picker = state.picker.as_ref().unwrap();
        assert_eq!(picker.preset, Preset::Custom);
        assert_eq!(picker.moment(), Some(at(29, "14:30")));
        state.apply(Message::Back, now);
        assert!(state.picker.is_none());
        assert!(
            state.take_intents().is_empty(),
            "the dialog stays, on the list"
        );
    }

    #[test]
    fn full_account_can_still_change_a_reminder() {
        let now = at(23, "12:00");
        let others = (0..REMINDERS_MAX).map(|n| Reminder {
            event: EventId::from(format!("$other{n}:example.org").as_str()),
            ..reminder(at(29, "14:30"), None)
        });
        let mut state = loaded(others.collect());
        state.apply(Message::Pick(room(), event()), now);
        state.apply(Message::Save, now);
        assert!(saved(&mut state).is_none());
        assert_eq!(
            state.picker.as_ref().unwrap().refused,
            Some(Refused::TooMany)
        );
        state.apply(
            Message::Pick(room(), EventId::from("$other1:example.org")),
            now,
        );
        state.apply(Message::Save, at(23, "12:00"));
        assert!(saved(&mut state).is_some());
    }

    #[test]
    fn due_text_hides_everything_in_streamer_mode() {
        let shown = due_text(&reminder(1, None), false, false, false);
        assert_eq!(shown.title, "Reminder · Design");
        assert_eq!(shown.body, "Alice: the plan");
        for missed in [false, true] {
            let hidden = due_text(&reminder(1, None), missed, true, false);
            let all = format!("{}{}", hidden.title, hidden.body);
            for secret in ["Alice", "Design", "plan"] {
                assert!(!all.contains(secret), "{all}");
            }
        }
    }

    #[test]
    fn due_text_of_a_gone_message_or_a_missed_one() {
        let gone = Reminder {
            gone: true,
            preview: None,
            ..reminder(1, None)
        };
        assert_eq!(
            due_text(&gone, false, false, false).body,
            "This message was deleted or can no longer be read."
        );
        let missed = due_text(&reminder(at(1, "14:00"), None), true, false, false);
        assert_eq!(missed.title, "Missed reminder · Design");
        assert!(missed.body.contains("14:00"), "{}", missed.body);
        assert!(missed.body.ends_with("Alice: the plan"));
    }

    #[test]
    fn reset_forgets_the_account_but_not_the_clock() {
        let mut state = loaded(vec![reminder(1, None)]);
        state.set_twelve_hour(true);
        state.apply(Message::Pick(room(), event()), 1);
        state.reset();
        assert!(state.reminders.is_none() && state.picker.is_none());
        assert!(state.take_outbox().is_empty() && state.take_intents().is_empty());
        assert!(state.twelve_hour);
    }
}
