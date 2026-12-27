//! The app lock in the Security & Privacy tab (17.12): sets, changes and removes the passcode, and
//! says when the app locks. It is a setting of the device, for every account.
//!
//! The app owns the lock and calls the host: the section hands out an [`Request`], one at a time,
//! and shows the [`Info`] the app gives it.

use std::time::{Duration, Instant};

use core_api::app_lock::{LockError, LockPolicy, MIN_PASSCODE_CHARS, Passcode};
use iced::widget::{column, row};
use iced::{Element, Length};

use super::{heading, line};
use crate::keymap::{self, Action};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::text_field::text_field;
use crate::widgets::{button, dropdown, toggle};

/// The widest the passcode form and the choices get, in logical pixels.
const FORM_WIDTH: f32 = 420.0;

/// The lock as the app knows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Info {
    /// Whether the host can keep a passcode.
    pub supported: bool,
    /// The settings of the lock, when a passcode is set.
    pub policy: Option<LockPolicy>,
    /// Whether the window can be hidden to a tray icon.
    pub tray: bool,
}

/// What the section asks the app to do. Every one but [`Request::LockNow`] is answered with
/// [`State::answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Set the passcode, or replace the current one.
    Set {
        /// The current passcode; empty when none is set.
        current: Passcode,
        /// The new one.
        new: Passcode,
    },
    /// Turn the lock off.
    Clear {
        /// The current passcode.
        current: Passcode,
    },
    /// Store other settings.
    Policy(LockPolicy),
    /// Lock the app now.
    LockNow,
}

/// The passcode fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The current passcode.
    Current,
    /// The new passcode.
    New,
    /// The new passcode again.
    Repeat,
}

/// The form that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormKind {
    /// Sets the first passcode.
    Set,
    /// Replaces the passcode.
    Change,
    /// Turns the lock off.
    Clear,
}

/// Section messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Opens a form.
    Open(FormKind),
    /// Closes the form.
    Cancel,
    /// A field changed.
    Typed(Field, Passcode),
    /// Sends the form.
    Submit,
    /// Other settings were chosen.
    Policy(LockPolicy),
    /// Locks the app.
    LockNow,
}

/// Why the form was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Problem {
    TooShort,
    Mismatch,
    Wrong,
    Wait(Instant),
    Keyring,
}

#[derive(Debug)]
struct Form {
    kind: FormKind,
    current: Passcode,
    new: Passcode,
    repeat: Passcode,
    problem: Option<Problem>,
}

/// Section state.
#[derive(Debug, Default)]
pub struct State {
    form: Option<Form>,
    /// A request waits for its answer.
    busy: bool,
    /// The settings could not be stored.
    policy_failed: bool,
}

impl State {
    /// Handles a message. Returns what the app has to do.
    pub fn update(&mut self, message: Message) -> Option<Request> {
        if self.busy && !matches!(message, Message::LockNow) {
            return None;
        }
        match message {
            Message::Open(kind) => {
                self.form = Some(Form {
                    kind,
                    current: Passcode::default(),
                    new: Passcode::default(),
                    repeat: Passcode::default(),
                    problem: None,
                });
                None
            }
            Message::Cancel => {
                self.form = None;
                None
            }
            Message::Typed(field, passcode) => {
                if let Some(form) = self.form.as_mut() {
                    match field {
                        Field::Current => form.current = passcode,
                        Field::New => form.new = passcode,
                        Field::Repeat => form.repeat = passcode,
                    }
                    form.problem = None;
                }
                None
            }
            Message::Submit => {
                let request = self.form.as_mut().and_then(Form::submit);
                self.busy = request.is_some();
                request
            }
            Message::Policy(policy) => {
                self.busy = true;
                self.policy_failed = false;
                Some(Request::Policy(policy))
            }
            Message::LockNow => Some(Request::LockNow),
        }
    }

    /// The app answers the last request.
    pub fn answer(&mut self, result: Result<(), LockError>) {
        self.busy = false;
        let Some(form) = self.form.as_mut() else {
            self.policy_failed = result.is_err();
            return;
        };
        match result {
            Ok(()) => self.form = None,
            Err(LockError::Wrong { wait }) if wait.is_zero() => form.problem = Some(Problem::Wrong),
            Err(LockError::Wrong { wait } | LockError::Wait(wait)) => {
                form.problem = Some(Problem::Wait(Instant::now() + wait));
            }
            Err(LockError::Keyring | LockError::Erasing) => form.problem = Some(Problem::Keyring),
        }
    }

    /// Renders the section.
    pub fn view<'a>(&'a self, tokens: &Tokens, info: Info) -> Element<'a, Message> {
        let mut items: Vec<Element<'a, Message>> = vec![
            heading(tokens, t!("w11-lock-settings-title")),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-lock-settings-explain"),
            ),
        ];
        if !info.supported {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-lock-settings-unsupported"),
            ));
        } else if let Some(form) = &self.form {
            items.push(self.form_view(form, tokens));
        } else if let Some(policy) = info.policy {
            items.push(self.buttons(tokens));
            items.extend(self.choices(tokens, policy, info.tray));
        } else {
            items.push(
                button::secondary(
                    &t!("w11-lock-settings-set"),
                    Some(Message::Open(FormKind::Set)),
                )
                .into(),
            );
        }
        column(items)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }

    fn buttons(&self, tokens: &Tokens) -> Element<'_, Message> {
        let keys = keymap::defaults()
            .iter()
            .find(|binding| binding.action == Action::LockApp)
            .map(|binding| keymap::combo_text(binding.keys))
            .unwrap_or_default();
        let ready = |message: Message| (!self.busy).then_some(message);
        row![
            button::secondary(
                &t!("w11-lock-settings-now", keys = keys.as_str()),
                Some(Message::LockNow)
            ),
            button::secondary(
                &t!("w11-lock-settings-change"),
                ready(Message::Open(FormKind::Change))
            ),
            button::destructive_secondary(
                &t!("w11-lock-settings-off"),
                ready(Message::Open(FormKind::Clear))
            ),
        ]
        .spacing(tokens.space.x2)
        .wrap()
        .into()
    }

    /// When the app locks, and what the notifications show meanwhile.
    fn choices(
        &self,
        tokens: &Tokens,
        policy: LockPolicy,
        tray: bool,
    ) -> Vec<Element<'_, Message>> {
        let help = |key: String| line(tokens, tokens.colors.text_secondary, key);
        let switch = |label: String, on: bool, set: fn(LockPolicy, bool) -> LockPolicy| {
            toggle::toggle(
                label,
                on,
                (!self.busy).then_some(move |on| Message::Policy(set(policy, on))),
            )
        };
        let mut items = vec![
            line(
                tokens,
                tokens.colors.text_primary,
                t!("w11-lock-settings-idle"),
            ),
            iced::widget::container(dropdown::dropdown(
                LockPolicy::IDLE_MINUTES.map(Idle).to_vec(),
                Some(Idle(policy.idle_minutes)),
                "",
                move |Idle(idle_minutes)| {
                    Message::Policy(LockPolicy {
                        idle_minutes,
                        ..policy
                    })
                },
            ))
            .max_width(FORM_WIDTH)
            .into(),
            help(t!("w11-lock-settings-idle-help")),
        ];
        if tray {
            items.push(switch(
                t!("w11-lock-settings-hide"),
                policy.on_hide,
                |policy, on_hide| LockPolicy { on_hide, ..policy },
            ));
        }
        items.push(switch(
            t!("w11-lock-settings-minimise"),
            policy.on_minimise,
            |policy, on_minimise| LockPolicy {
                on_minimise,
                ..policy
            },
        ));
        items.push(help(t!("w11-lock-settings-minimise-help")));
        items.push(switch(
            t!("w11-lock-settings-start"),
            policy.at_start,
            |policy, at_start| LockPolicy { at_start, ..policy },
        ));
        items.push(help(t!("w11-lock-settings-start-help")));
        items.push(switch(
            t!("w11-lock-settings-notifications"),
            policy.hide_notifications,
            |policy, hide_notifications| LockPolicy {
                hide_notifications,
                ..policy
            },
        ));
        if self.policy_failed {
            items.push(line(
                tokens,
                tokens.colors.text_critical_primary,
                t!("w11-lock-settings-failed"),
            ));
        }
        items
    }

    fn form_view<'a>(&'a self, form: &'a Form, tokens: &Tokens) -> Element<'a, Message> {
        let count = i64::try_from(MIN_PASSCODE_CHARS).unwrap_or_default();
        let mut items: Vec<Element<'a, Message>> = Vec::new();
        let field = |label: String, field: Field, value: &'a Passcode| {
            text_field(Some(label.as_str()), value.as_str(), "", move |text| {
                Message::Typed(field, Passcode::new(text))
            })
            .secure()
            .on_submit(Message::Submit)
        };
        if form.kind != FormKind::Set {
            let mut current = field(
                t!("w11-lock-settings-current"),
                Field::Current,
                &form.current,
            );
            match form.problem {
                Some(Problem::Wrong) => current = current.error(&t!("w11-lock-wrong")),
                Some(Problem::Wait(until)) => {
                    let wait = until.saturating_duration_since(Instant::now());
                    // The time is not counted down here: it is shown again at each try.
                    let wait = wait.max(Duration::from_secs(1));
                    let secs = wait.as_secs();
                    let time = format!("{}:{:02}", secs / 60, secs % 60);
                    current = current.error(&t!("w11-lock-wait", time = time.as_str()));
                }
                _ => {}
            }
            items.push(current.into());
        }
        if form.kind != FormKind::Clear {
            let mut new = field(t!("w11-lock-settings-new"), Field::New, &form.new)
                .help(&t!("w11-lock-settings-hint", count = count));
            if form.problem == Some(Problem::TooShort) {
                new = new.error(&t!("w11-lock-settings-too-short", count = count));
            }
            items.push(new.into());
            let mut repeat = field(t!("w11-lock-settings-repeat"), Field::Repeat, &form.repeat);
            if form.problem == Some(Problem::Mismatch) {
                repeat = repeat.error(&t!("w11-lock-settings-mismatch"));
            }
            items.push(repeat.into());
        }
        if form.problem == Some(Problem::Keyring) {
            items.push(line(
                tokens,
                tokens.colors.text_critical_primary,
                t!("w11-lock-settings-failed"),
            ));
        }
        let submit = (!self.busy).then_some(Message::Submit);
        let send = if form.kind == FormKind::Clear {
            button::destructive_primary(&t!("w11-lock-settings-confirm-off"), submit)
        } else {
            button::primary(&t!("w11-lock-settings-save"), submit)
        };
        items.push(
            row![
                button::secondary(
                    &t!("w11-lock-settings-cancel"),
                    (!self.busy).then_some(Message::Cancel)
                ),
                send,
            ]
            .spacing(tokens.space.x2)
            .into(),
        );
        column(items)
            .spacing(tokens.space.x3)
            .max_width(FORM_WIDTH)
            .into()
    }
}

impl Form {
    /// Checks the form; the request when it can be sent.
    fn submit(&mut self) -> Option<Request> {
        self.problem = match self.kind {
            FormKind::Clear => None,
            _ if self.new.too_short() => Some(Problem::TooShort),
            _ if self.new != self.repeat => Some(Problem::Mismatch),
            _ => None,
        };
        if self.problem.is_some() {
            return None;
        }
        Some(match self.kind {
            FormKind::Clear => Request::Clear {
                current: self.current.clone(),
            },
            FormKind::Set | FormKind::Change => Request::Set {
                current: self.current.clone(),
                new: self.new.clone(),
            },
        })
    }
}

/// An idle time in the dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Idle(Option<u32>);

impl std::fmt::Display for Idle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&match self.0 {
            None => t!("w11-lock-settings-idle-never"),
            Some(60) => t!("w11-lock-settings-idle-hour"),
            Some(minutes) => t!("w11-lock-settings-idle-minutes", count = i64::from(minutes)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(text: &str) -> Passcode {
        Passcode::new(text.to_owned())
    }

    fn typed(state: &mut State, field: Field, text: &str) {
        assert_eq!(state.update(Message::Typed(field, code(text))), None);
    }

    #[test]
    fn a_new_passcode_is_long_enough_and_typed_twice() {
        let mut state = State::default();
        state.update(Message::Open(FormKind::Set));
        typed(&mut state, Field::New, "123");
        typed(&mut state, Field::Repeat, "123");
        assert_eq!(state.update(Message::Submit), None);
        typed(&mut state, Field::New, "1234");
        assert_eq!(state.update(Message::Submit), None, "not the same twice");
        typed(&mut state, Field::Repeat, "1234");
        assert_eq!(
            state.update(Message::Submit),
            Some(Request::Set {
                current: Passcode::default(),
                new: code("1234"),
            })
        );
        assert_eq!(state.update(Message::Submit), None, "one at a time");
        state.answer(Ok(()));
        assert!(state.form.is_none());
    }

    #[test]
    fn turning_it_off_keeps_the_form_on_a_wrong_passcode() {
        let mut state = State::default();
        state.update(Message::Open(FormKind::Clear));
        typed(&mut state, Field::Current, "0000");
        assert_eq!(
            state.update(Message::Submit),
            Some(Request::Clear {
                current: code("0000")
            })
        );
        state.answer(Err(LockError::Wrong {
            wait: Duration::ZERO,
        }));
        let form = state.form.as_ref().unwrap();
        assert_eq!(form.problem, Some(Problem::Wrong));
    }

    #[test]
    fn settings_that_were_not_stored_say_so() {
        let mut state = State::default();
        assert!(
            state
                .update(Message::Policy(LockPolicy::default()))
                .is_some()
        );
        state.answer(Err(LockError::Keyring));
        assert!(state.policy_failed && !state.busy);
    }
}
