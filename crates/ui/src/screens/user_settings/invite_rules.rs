//! "Allow users to invite you to rooms" (W16.2): Element's invite rules switch, in the Security
//! & Privacy tab. The core reads and writes the account data; the server enforces the block.

use iced::widget::column;
use iced::{Element, Length};
use lattice_core::api::settings::{SettingsCmd, SettingsEvt};
use lattice_core::api::{Command, Event, RequestId};

use super::{heading, line};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::{button, toggle};

/// Tab state of the switch.
#[derive(Debug, Default)]
pub struct State {
    /// Where the read of the switch stands.
    status: Status,
    /// The write in flight: its request and the value it blocks (`true`) or allows (`false`).
    write: Option<Write>,
    /// The last write was refused: the switch shows the stored value.
    save_failed: bool,
}

/// The read of the switch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Status {
    /// Not read yet.
    #[default]
    Idle,
    /// The read is in flight.
    Loading { request: RequestId },
    /// The read answered.
    Loaded { supported: bool, block_all: bool },
    /// The read was refused.
    Failed,
}

/// A write in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Write {
    /// The request of the write.
    request: RequestId,
    /// The value written: `true` blocks every invite.
    block: bool,
}

/// Messages of the switch.
#[derive(Debug, Clone)]
pub enum Message {
    /// Reads the switch again (after a failed read).
    Retry,
    /// The switch was flipped: `true` allows invites, `false` blocks them.
    SetAllowed(bool),
}

impl State {
    /// Queues the read of the switch.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.status = Status::Loading { request };
        outbox.push(Command::Settings(SettingsCmd::GetInviteRules { request }));
    }

    /// Applies a core event: the read's answer, the changes announced by the core, and the
    /// answers to the write and their errors.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::InviteRules {
                request,
                supported,
                block_all,
            }) if self.is_loading(*request) => {
                self.status = Status::Loaded {
                    supported: *supported,
                    block_all: *block_all,
                };
            }
            Event::Settings(SettingsEvt::InviteRulesChanged { block_all }) => {
                if let Status::Loaded {
                    block_all: shown, ..
                } = &mut self.status
                {
                    *shown = *block_all;
                }
            }
            Event::Settings(SettingsEvt::Done { request })
                if self.write.is_some_and(|write| write.request == *request) =>
            {
                self.write = None;
            }
            Event::Error {
                request: Some(request),
                ..
            } => {
                if self.is_loading(*request) {
                    self.status = Status::Failed;
                } else if self.write.is_some_and(|write| write.request == *request) {
                    self.write = None;
                    self.save_failed = true;
                }
            }
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `outbox`.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) {
        match message {
            Message::Retry => self.load(outbox),
            Message::SetAllowed(allowed) => self.set_allowed(allowed, outbox),
        }
    }

    /// Writes the switch. Nothing is sent before the read answers, when the server supports no
    /// invite rule, while a write is in flight, or when the switch already shows the value.
    fn set_allowed(&mut self, allowed: bool, outbox: &mut Vec<Command>) {
        let Status::Loaded {
            supported: true,
            block_all,
        } = self.status
        else {
            return;
        };
        let block = !allowed;
        if self.write.is_some() || block == block_all {
            return;
        }
        let request = RequestId::next();
        self.save_failed = false;
        self.write = Some(Write { request, block });
        outbox.push(Command::Settings(SettingsCmd::SetInviteRulesBlockAll {
            request,
            block,
        }));
    }

    /// Whether `request` is the pending read.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self.status, Status::Loading { request: pending } if pending == request)
    }

    /// Renders the section: its heading, the switch, and what the read or the write says.
    pub fn view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let mut items: Vec<Element<'_, Message>> = vec![heading(tokens, t!("w16-invite-title"))];
        match self.status {
            Status::Idle | Status::Loading { .. } => items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w16-invite-loading"),
            )),
            Status::Failed => {
                items.push(line(
                    tokens,
                    tokens.colors.text_critical_primary,
                    t!("w16-invite-load-failed"),
                ));
                items.push(button::secondary(&t!("w16-invite-retry"), Some(Message::Retry)).into());
            }
            Status::Loaded {
                supported: false, ..
            } => items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w16-invite-unsupported"),
            )),
            Status::Loaded {
                supported: true,
                block_all,
            } => {
                let busy = self.write.is_some();
                let on_toggle = (!busy).then_some(|allowed: bool| Message::SetAllowed(allowed));
                items.push(toggle::toggle(
                    t!("w16-invite-toggle"),
                    !block_all,
                    on_toggle,
                ));
                if self.save_failed {
                    items.push(line(
                        tokens,
                        tokens.colors.text_critical_primary,
                        t!("w16-invite-save-failed"),
                    ));
                }
            }
        }
        column(items)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state whose read answered with `supported` and `block_all`.
    fn loaded(supported: bool, block_all: bool) -> State {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = read_request(&out);
        state.on_event(&Event::Settings(SettingsEvt::InviteRules {
            request,
            supported,
            block_all,
        }));
        state
    }

    /// The request of the single read command in `out`.
    fn read_request(out: &[Command]) -> RequestId {
        match out {
            [Command::Settings(SettingsCmd::GetInviteRules { request })] => *request,
            other => panic!("expected one read, got {other:?}"),
        }
    }

    /// The request and the `block` value of the single write command in `out`.
    fn write_of(out: &[Command]) -> (RequestId, bool) {
        match out {
            [Command::Settings(SettingsCmd::SetInviteRulesBlockAll { request, block })] => {
                (*request, *block)
            }
            other => panic!("expected one write, got {other:?}"),
        }
    }

    #[test]
    fn load_queues_the_read() {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        read_request(&out);
    }

    #[test]
    fn read_answer_is_applied_only_for_the_pending_read() {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        state.on_event(&Event::Settings(SettingsEvt::InviteRules {
            request: RequestId::next(),
            supported: true,
            block_all: true,
        }));
        assert!(matches!(state.status, Status::Loading { .. }));
    }

    #[test]
    fn flipping_the_switch_blocks_then_allows() {
        let mut state = loaded(true, false);
        let mut out = Vec::new();

        state.update(Message::SetAllowed(false), &mut out);
        let (request, block) = write_of(&out);
        assert!(block);

        state.on_event(&Event::Settings(SettingsEvt::Done { request }));
        out.clear();
        state.update(Message::SetAllowed(true), &mut out);
        assert!(out.is_empty(), "already allowed");

        state.update(Message::SetAllowed(false), &mut out);
        let (_, block) = write_of(&out);
        assert!(block);
    }

    #[test]
    fn switch_on_a_blocked_account_allows_invites() {
        let mut state = loaded(true, true);
        let mut out = Vec::new();
        state.update(Message::SetAllowed(true), &mut out);
        assert!(!write_of(&out).1);
    }

    #[test]
    fn nothing_is_sent_when_the_server_supports_no_rule() {
        let mut state = loaded(false, false);
        let mut out = Vec::new();
        state.update(Message::SetAllowed(false), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn nothing_is_sent_while_the_read_is_pending() {
        let mut state = State::default();
        let mut out = Vec::new();
        state.update(Message::SetAllowed(false), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn second_flip_waits_for_the_write_in_flight() {
        let mut state = loaded(true, false);
        let mut out = Vec::new();
        state.update(Message::SetAllowed(false), &mut out);
        out.clear();
        state.update(Message::SetAllowed(true), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn refused_write_keeps_the_stored_value_and_says_so() {
        let mut state = loaded(true, false);
        let mut out = Vec::new();
        state.update(Message::SetAllowed(false), &mut out);
        let (request, _) = write_of(&out);

        state.on_event(&Event::Error {
            area: lattice_core::api::Area::Settings,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });

        assert!(state.save_failed);
        assert_eq!(
            state.status,
            Status::Loaded {
                supported: true,
                block_all: false
            }
        );
        assert!(state.write.is_none());
    }

    #[test]
    fn change_from_the_core_updates_the_loaded_switch() {
        let mut state = loaded(true, false);
        state.on_event(&Event::Settings(SettingsEvt::InviteRulesChanged {
            block_all: true,
        }));
        assert_eq!(
            state.status,
            Status::Loaded {
                supported: true,
                block_all: true
            }
        );
    }

    #[test]
    fn failed_read_offers_retry() {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = read_request(&out);
        state.on_event(&Event::Error {
            area: lattice_core::api::Area::Settings,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert_eq!(state.status, Status::Failed);

        out.clear();
        state.update(Message::Retry, &mut out);
        read_request(&out);
    }
}
