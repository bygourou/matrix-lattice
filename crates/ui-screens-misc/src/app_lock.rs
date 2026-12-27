//! The lock screen of the app lock (17.12): it asks for the passcode, and offers the way out when
//! the passcode is forgotten.
//!
//! It names no account, room or person. The app does the work (the passcode is checked by the host,
//! off the UI thread): the screen hands out an [`Intent`] and gets the answer.
//!
//! Everything is reached with the keyboard: Enter in the field unlocks, Tab goes through the field
//! and the buttons, Escape leaves the confirmation.

use std::time::{Duration, Instant};

use core_api::app_lock::{LockError, Passcode};
use iced::alignment::Horizontal;
use iced::keyboard::{self, Key, key::Named};
use iced::widget::text::Wrapping;
use iced::widget::{Column, column, container, row};
use iced::{Alignment, Background, Border, Element, Length, Subscription, Task};

use crate::t;
use crate::theme::fonts::{self, text};
use crate::theme::{self, Tokens};
use crate::widgets::focusable::focusable;
use crate::widgets::icon::{Icon, icon};
use crate::widgets::scroll;
use crate::widgets::spinner::spinner_static;
use crate::widgets::text_field::text_field;
use crate::widgets::{accessible, button};

/// The passcode field.
const FIELD: &str = "app-lock-passcode";
/// The widest the card gets, in logical pixels.
const CARD_WIDTH: f32 = 420.0;
/// Side of the lock icon, in logical pixels.
const ICON_SIZE: f32 = 40.0;

/// A call this device is in or joining, as the lock screen shows it: whether the microphone is on, and
/// nothing of the room or the people in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveCall {
    /// Whether the microphone is muted. While connecting, whether it will be.
    pub mic_muted: bool,
    /// Whether the call is still being joined.
    pub connecting: bool,
}

/// Why the app is covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// The keyring is being read.
    Checking,
    /// Locked: the passcode opens it.
    Locked,
    /// The keyring, which holds the verifier, cannot be read now.
    Keyring,
    /// The verifier is gone or damaged: only signing out opens the app.
    Damaged,
    /// The accounts are being signed out, then the app restarts.
    Erasing,
}

/// What the screen asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Check this passcode; answer with [`State::refused`], or close the screen.
    Unlock(Passcode),
    /// Read the keyring again.
    Reload,
    /// Sign out every account and erase its data; answer with [`State::erase_failed`] when it
    /// cannot start.
    Erase,
    /// Stop the ringtone of the incoming calls.
    Silence,
    /// Mutes the microphone of the call in progress.
    MuteMic,
    /// Hangs up the call in progress.
    HangUp,
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The passcode field changed.
    Typed(Passcode),
    /// Enter in the field, or the Unlock button.
    Submit,
    /// Reads the keyring again.
    Retry,
    /// Shows what a forgotten passcode costs.
    Forgot,
    /// Escape, or Cancel: leaves the confirmation.
    Cancel,
    /// Signs out and erases, once confirmed.
    Erase,
    /// Stops the ringtone.
    Silence,
    /// Mutes the microphone of the call in progress.
    MuteMic,
    /// Hangs up the call in progress.
    HangUp,
    /// A second passed while the screen waits.
    Tick,
    /// Tab, or Shift+Tab: the next control.
    Focus {
        /// Whether Shift was held.
        backward: bool,
    },
}

/// Screen state.
#[derive(Debug, Default)]
pub struct State {
    passcode: Passcode,
    /// The passcode is being checked, or the erase is starting.
    busy: bool,
    /// The last passcode was wrong.
    wrong: bool,
    /// The keyring failed while the passcode was checked.
    keyring_failed: bool,
    /// Until when no passcode can be tried.
    wait_until: Option<Instant>,
    /// The confirmation of the erase is shown.
    forgot: bool,
    /// The erase could not start.
    erase_failed: bool,
    intent: Option<Intent>,
}

impl State {
    /// Empties the screen: the app was just locked or unlocked. The waiting time stays.
    pub fn reset(&mut self) {
        *self = Self {
            wait_until: self.wait_until,
            ..Self::default()
        };
    }

    /// Sets the time until a passcode can be tried.
    pub fn set_wait(&mut self, wait: Duration) {
        self.wait_until = (!wait.is_zero()).then(|| Instant::now() + wait);
    }

    /// The passcode was refused.
    pub fn refused(&mut self, err: LockError) {
        self.busy = false;
        self.wrong = matches!(err, LockError::Wrong { .. });
        self.keyring_failed = err == LockError::Keyring;
        match err {
            LockError::Wrong { wait } | LockError::Wait(wait) => self.set_wait(wait),
            LockError::Keyring | LockError::Erasing => {}
        }
    }

    /// The erase could not start.
    pub fn erase_failed(&mut self) {
        self.busy = false;
        self.erase_failed = true;
    }

    /// Takes what the screen asks the app to do.
    pub fn take_intent(&mut self) -> Option<Intent> {
        self.intent.take()
    }

    /// The time left before a passcode can be tried, if any.
    fn wait(&self) -> Option<Duration> {
        self.wait_until
            .map(|until| until.saturating_duration_since(Instant::now()))
            .filter(|left| !left.is_zero())
    }

    fn can_submit(&self) -> bool {
        !self.busy && !self.passcode.is_empty() && self.wait().is_none()
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Typed(passcode) => {
                if !self.busy {
                    self.passcode = passcode;
                    self.wrong = false;
                    self.keyring_failed = false;
                }
            }
            Message::Submit if self.can_submit() => {
                self.busy = true;
                self.wrong = false;
                self.keyring_failed = false;
                self.intent = Some(Intent::Unlock(std::mem::take(&mut self.passcode)));
            }
            Message::Submit => {}
            Message::Retry => self.intent = Some(Intent::Reload),
            Message::Forgot => {
                self.forgot = true;
                self.erase_failed = false;
            }
            Message::Cancel => {
                if !self.busy {
                    self.forgot = false;
                }
                // Escape takes the cursor out of a field: the passcode gets it back.
                return focus_field();
            }
            Message::Erase if self.busy => {}
            Message::Erase => {
                self.busy = true;
                self.erase_failed = false;
                self.intent = Some(Intent::Erase);
            }
            Message::Silence => self.intent = Some(Intent::Silence),
            Message::MuteMic => self.intent = Some(Intent::MuteMic),
            Message::HangUp => self.intent = Some(Intent::HangUp),
            Message::Tick => {
                if self.wait_until.is_some() && self.wait().is_none() {
                    self.wait_until = None;
                }
            }
            Message::Focus { backward: true } => return iced::widget::operation::focus_previous(),
            Message::Focus { backward: false } => return iced::widget::operation::focus_next(),
        }
        Task::none()
    }

    /// The keys of the screen, and the seconds while it waits.
    pub fn subscription(&self) -> Subscription<Message> {
        let keys = iced::event::listen_with(key_message);
        if self.wait_until.is_some() {
            Subscription::batch([
                keys,
                iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick),
            ])
        } else {
            keys
        }
    }

    /// Renders the screen for `cover`. `ringing` tells whether a call comes in, `call` the call
    /// this device is in. `background` is the picture of the theme, if it has one.
    pub fn view<'a>(
        &'a self,
        cover: Cover,
        ringing: bool,
        call: Option<ActiveCall>,
        background: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let tokens = theme::active();
        let card = container(self.content(&tokens, cover, ringing, call))
            .padding(tokens.space.x8)
            .max_width(CARD_WIDTH)
            .width(Length::Fill)
            .style({
                let tokens = tokens.clone();
                move |_| container::Style {
                    background: Some(Background::Color(tokens.colors.bg_canvas_default)),
                    border: Border {
                        color: tokens.colors.border_disabled,
                        width: 1.0,
                        radius: tokens.radius.xl.into(),
                    },
                    ..container::Style::default()
                }
            });
        // The room around the card comes from the outer container, so a short window scrolls.
        let page = container(scroll::vertical(
            container(card)
                .padding(tokens.space.x4)
                .width(Length::Fill)
                .align_x(Horizontal::Center),
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(iced::alignment::Vertical::Center);
        let plain = tokens.colors.bg_subtle_secondary;
        let base = container(background.unwrap_or_else(|| iced::widget::Space::new().into()))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(plain)),
                ..container::Style::default()
            });
        iced::widget::stack([base.into(), page.into()])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn content(
        &self,
        tokens: &Tokens,
        cover: Cover,
        ringing: bool,
        call: Option<ActiveCall>,
    ) -> Element<'_, Message> {
        let mut items = column![].spacing(tokens.space.x4).width(Length::Fill);
        if ringing {
            items = items.push(ringing_row(tokens));
        }
        let title = match cover {
            Cover::Erasing => t!("w11-lock-erasing-title"),
            Cover::Checking => t!("w11-lock-checking-title"),
            Cover::Keyring => t!("w11-lock-keyring-title"),
            Cover::Locked | Cover::Damaged if self.forgot => t!("w11-lock-forgot-title"),
            Cover::Locked => t!("w11-lock-title", app = brand::APP_NAME),
            Cover::Damaged => t!("w11-lock-damaged-title"),
        };
        items = items.push(
            column![
                icon(
                    Icon::LockSolid,
                    ICON_SIZE,
                    tokens.colors.icon_accent_primary
                ),
                text(title)
                    .size(tokens.font.size_heading_md)
                    .font(fonts::weight(tokens.font.weight_semibold))
                    .color(tokens.colors.text_primary)
                    .align_x(Horizontal::Center)
                    .width(Length::Fill),
            ]
            .spacing(tokens.space.x3)
            .align_x(Alignment::Center)
            .width(Length::Fill),
        );
        let mut body = match cover {
            Cover::Checking | Cover::Erasing => {
                if cover == Cover::Erasing {
                    items = items.push(note(tokens, t!("w11-lock-erasing")));
                }
                items.push(
                    container(spinner_static(tokens.space.x6))
                        .width(Length::Fill)
                        .align_x(Horizontal::Center),
                )
            }
            Cover::Keyring => items
                .push(note(tokens, t!("w11-lock-keyring")))
                .push(action(
                    &t!("w11-lock-retry"),
                    button::Kind::Primary,
                    Some(Message::Retry),
                )),
            Cover::Locked | Cover::Damaged if self.forgot => self.confirmation(tokens, items),
            Cover::Damaged => items
                .push(note(tokens, t!("w11-lock-damaged")))
                .push(action(
                    &t!("w11-lock-forgot-continue"),
                    button::Kind::Primary,
                    Some(Message::Forgot),
                )),
            Cover::Locked => self.passcode_form(items),
        };
        // The call controls follow the passcode field and its buttons in the Tab order.
        if let Some(call) = call {
            body = body.push(call_section(tokens, call));
        }
        body.into()
    }

    fn passcode_form<'a>(&'a self, items: Column<'a, Message>) -> Column<'a, Message> {
        let label = t!("w11-lock-passcode");
        let mut field = text_field(Some(label.as_str()), self.passcode.as_str(), "", |text| {
            Message::Typed(Passcode::new(text))
        })
        .secure()
        .id(FIELD)
        .on_submit(Message::Submit);
        if let Some(wait) = self.wait() {
            field = field.error(&wait_text(wait));
        } else if self.wrong {
            field = field.error(&t!("w11-lock-wrong"));
        } else if self.keyring_failed {
            field = field.error(&t!("w11-lock-keyring-failed"));
        }
        let unlock = if self.busy {
            t!("w11-lock-unlocking")
        } else {
            t!("w11-lock-unlock")
        };
        items
            .push(accessible::labelled(field, &label))
            .push(action(
                &unlock,
                button::Kind::Primary,
                self.can_submit().then_some(Message::Submit),
            ))
            .push(action(
                &t!("w11-lock-forgot"),
                button::Kind::Tertiary,
                (!self.busy).then_some(Message::Forgot),
            ))
    }

    /// What the erase takes, before it is done.
    fn confirmation<'a>(
        &'a self,
        tokens: &Tokens,
        items: Column<'a, Message>,
    ) -> Column<'a, Message> {
        let mut items = items
            .push(note(tokens, t!("w11-lock-forgot-explain")))
            .push(note(tokens, t!("w11-lock-forgot-keys")))
            .push(note(tokens, t!("w11-lock-forgot-local")));
        if self.erase_failed {
            items = items.push(
                text(t!("w11-lock-erase-failed"))
                    .size(tokens.font.size_body_md)
                    .color(tokens.colors.text_critical_primary),
            );
        }
        items
            .push(action(
                &t!("w11-lock-cancel"),
                button::Kind::Secondary,
                (!self.busy).then_some(Message::Cancel),
            ))
            .push(action(
                &t!("w11-lock-erase"),
                button::Kind::DestructivePrimary,
                (!self.busy).then_some(Message::Erase),
            ))
    }
}

/// The task that puts the cursor in the passcode field.
pub fn focus_field() -> Task<Message> {
    iced::widget::operation::focus(FIELD)
}

/// Tab moves the focus, Escape leaves the confirmation.
fn key_message(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    match key {
        Key::Named(Named::Escape) => Some(Message::Cancel),
        Key::Named(Named::Tab)
            if status == iced::event::Status::Ignored
                && !modifiers.command()
                && !modifiers.alt() =>
        {
            Some(Message::Focus {
                backward: modifiers.shift(),
            })
        }
        _ => None,
    }
}

/// "Try again in 1:05."
pub fn wait_text(wait: Duration) -> String {
    // Rounded up: the last second shows 0:01, not 0:00.
    let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    let time = format!("{}:{:02}", secs / 60, secs % 60);
    t!("w11-lock-wait", time = time.as_str())
}

/// A paragraph of the card.
fn note<'a>(tokens: &Tokens, content: String) -> Element<'a, Message> {
    text(content)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_secondary)
        .wrapping(Wrapping::WordOrGlyph)
        .width(Length::Fill)
        .into()
}

/// A button as wide as the card, reached by the Tab key.
fn action<'a>(label: &str, kind: button::Kind, on_press: Option<Message>) -> Element<'a, Message> {
    focusable(
        button::wide(kind, label, on_press.clone(), button::Size::Large),
        label,
        on_press,
    )
}

/// The notice of an incoming call. It says nothing of who calls: the call is answered after the
/// unlock.
fn ringing_row<'a>(tokens: &Tokens) -> Element<'a, Message> {
    let silence = t!("w11-lock-call-silence");
    row![
        icon(
            Icon::VoiceCall,
            tokens.space.x5,
            tokens.colors.icon_accent_primary
        ),
        text(t!("w11-lock-call"))
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_primary)
            .width(Length::Fill),
        focusable(
            button::secondary(&silence, Some(Message::Silence)),
            &silence,
            Some(Message::Silence),
        ),
    ]
    .spacing(tokens.space.x3)
    .align_y(Alignment::Center)
    .into()
}

/// The controls of a call in progress. It names no room and no person: it says whether the
/// microphone is on, with Mute while it is, and Hang up. A muted microphone offers no way to turn
/// it back on from the lock screen, and one of a call being joined cannot be muted yet.
fn call_section<'a>(tokens: &Tokens, call: ActiveCall) -> Element<'a, Message> {
    let line = match (call.connecting, call.mic_muted) {
        (true, true) => t!("w11-lock-call-connecting-muted"),
        (true, false) => t!("w11-lock-call-connecting"),
        (false, true) => t!("w11-lock-call-muted"),
        (false, false) => t!("w11-lock-call-active"),
    };
    let mut buttons: Vec<Element<'a, Message>> = Vec::new();
    if !call.mic_muted && !call.connecting {
        let mute = t!("w11-lock-call-mute");
        buttons.push(focusable(
            button::secondary(&mute, Some(Message::MuteMic)),
            &mute,
            Some(Message::MuteMic),
        ));
    }
    let hang_up = t!("w11-lock-call-hang-up");
    buttons.push(focusable(
        button::destructive_secondary(&hang_up, Some(Message::HangUp)),
        &hang_up,
        Some(Message::HangUp),
    ));
    column![
        row![
            icon(
                Icon::VoiceCall,
                tokens.space.x5,
                tokens.colors.icon_accent_primary
            ),
            text(line)
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_primary)
                .wrapping(Wrapping::WordOrGlyph)
                .width(Length::Fill),
        ]
        .spacing(tokens.space.x3)
        .align_y(Alignment::Center),
        row(buttons)
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center),
    ]
    .spacing(tokens.space.x2)
    .width(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> Message {
        Message::Typed(Passcode::new(text.to_owned()))
    }

    #[test]
    fn enter_asks_to_unlock_once_and_empties_the_field() {
        let mut state = State::default();
        let _ = state.update(Message::Submit);
        assert_eq!(state.take_intent(), None, "nothing typed");
        let _ = state.update(typed("1234"));
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_intent(),
            Some(Intent::Unlock(Passcode::new("1234".to_owned())))
        );
        assert!(state.passcode.is_empty());
        let _ = state.update(typed("5"));
        let _ = state.update(Message::Submit);
        assert_eq!(state.take_intent(), None, "a check runs");
    }

    #[test]
    fn a_wait_refuses_a_passcode_until_it_ends() {
        let mut state = State::default();
        state.refused(LockError::Wrong {
            wait: Duration::from_secs(30),
        });
        let _ = state.update(typed("1234"));
        let _ = state.update(Message::Submit);
        assert_eq!(state.take_intent(), None);
        state.reset();
        assert!(state.wait().is_some(), "locking again does not end it");
        state.set_wait(Duration::ZERO);
        let _ = state.update(typed("1234"));
        let _ = state.update(Message::Submit);
        assert!(state.take_intent().is_some());
    }

    #[test]
    fn the_erase_needs_its_confirmation() {
        let mut state = State::default();
        let _ = state.update(Message::Forgot);
        assert_eq!(state.take_intent(), None);
        let _ = state.update(Message::Cancel);
        assert!(!state.forgot);
        let _ = state.update(Message::Forgot);
        let _ = state.update(Message::Erase);
        assert_eq!(state.take_intent(), Some(Intent::Erase));
        let _ = state.update(Message::Erase);
        assert_eq!(state.take_intent(), None, "once");
        state.erase_failed();
        assert!(state.forgot && state.erase_failed && !state.busy);
    }

    #[test]
    fn the_call_controls_ask_to_mute_and_hang_up() {
        let mut state = State::default();
        let _ = state.update(Message::MuteMic);
        assert_eq!(state.take_intent(), Some(Intent::MuteMic));
        let _ = state.update(Message::HangUp);
        assert_eq!(state.take_intent(), Some(Intent::HangUp));
    }

    #[test]
    fn the_waiting_time_is_in_minutes_and_seconds() {
        assert!(wait_text(Duration::from_secs(65)).contains("1:05"));
        assert!(wait_text(Duration::from_millis(200)).contains("0:01"));
    }
}
