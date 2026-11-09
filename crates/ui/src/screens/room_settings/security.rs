//! Room settings tab "Security & Privacy" (6.11a): who may join, guest access, the visible
//! history and encryption.
//!
//! Changes are optimistic: the setting shown changes at once and the value it replaces comes back
//! with an error line when the core answers with an error. [`RoomsEvt::ActionDone`] forgets the
//! change. Encryption cannot be turned off, so the tab only offers to turn it on, after a
//! confirmation. Guest access only means something for a public room, and the history of a
//! public room can be read by anyone; the other choices are not offered.

use iced::Element;
use iced::widget::{column, row};
use lattice_core::api::rooms::{
    HistoryVisibilitySetting, JoinRuleSetting, RoomsCmd, RoomsEvt, SecuritySettings,
};
use lattice_core::api::{Command, Event, RequestId, RoomId};

use super::{Load, heading, line};
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::radio::radio_group;
use crate::widgets::toggle::toggle;

/// The join rules offered in the radio group. `Restricted` is offered only when it is the
/// current rule: the contract has no list of spaces to pick from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinChoice {
    /// Only invited users.
    Invite,
    /// Anyone.
    Public,
    /// Anyone may ask to join.
    Knock,
    /// Members of the spaces the rule names.
    Restricted,
}

/// The value a change replaces, kept for the error of its request.
#[derive(Debug)]
enum Undo {
    /// The join rule before a change.
    Join(Option<JoinRuleSetting>),
    /// The guest access before a change.
    Guest(bool),
    /// The history visibility before a change.
    History(Option<HistoryVisibilitySetting>),
    /// The encryption before a change.
    Encrypted(bool),
}

impl Undo {
    /// Whether both change the same setting.
    fn same_field(&self, other: &Undo) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// Tab state, for one room.
#[derive(Debug)]
pub struct State {
    /// The room.
    room: RoomId,
    /// The settings, once loaded.
    settings: Load<SecuritySettings>,
    /// The value each change still waiting for the core replaces, in the order of the changes,
    /// with its request.
    undo: Vec<(RequestId, Undo)>,
    /// The encryption confirmation is shown.
    confirm_encryption: bool,
    /// The last change failed.
    failed: bool,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Choose who may join.
    Join(JoinChoice),
    /// Turn guest access on or off.
    Guest(bool),
    /// Choose which history new members see.
    History(HistoryVisibilitySetting),
    /// Ask for the confirmation before turning encryption on.
    AskEncryption,
    /// Turn encryption on, after the confirmation.
    ConfirmEncryption,
    /// Keep encryption off: close the confirmation.
    CancelEncryption,
}

impl State {
    /// A tab for `room`, nothing loaded yet.
    pub fn new(room: RoomId) -> Self {
        Self {
            room,
            settings: Load::Idle,
            undo: Vec::new(),
            confirm_encryption: false,
            failed: false,
        }
    }

    /// Queues the command that loads the tab.
    pub fn load(&mut self, out: &mut Vec<Command>) {
        let request = RequestId::next();
        self.settings = Load::Loading(request);
        self.undo.clear();
        self.confirm_encryption = false;
        self.failed = false;
        out.push(Command::Rooms(RoomsCmd::GetSecuritySettings {
            request,
            room: self.room.clone(),
        }));
    }

    /// Applies a core event (answers to the tab's requests).
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::SecuritySettings { request, settings })
                if self.settings.is_loading(*request) =>
            {
                self.settings = Load::Loaded(settings.clone());
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => {
                self.undo.retain(|(pending, _)| pending != request);
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `out`. A change the settings do not offer is
    /// ignored (see [`guest_offered`] and [`history_offered`]).
    pub fn update(&mut self, message: Message, out: &mut Vec<Command>) {
        match message {
            Message::Join(choice) => self.set_join(choice, out),
            Message::Guest(allowed) => {
                if self.settings.loaded().is_some_and(guest_offered) {
                    self.change(
                        out,
                        move |request, room| {
                            Command::Rooms(RoomsCmd::SetGuestAccess {
                                request,
                                room,
                                allowed,
                            })
                        },
                        |settings| {
                            Undo::Guest(std::mem::replace(&mut settings.guest_access, allowed))
                        },
                    );
                }
            }
            Message::History(visibility) => {
                if self
                    .settings
                    .loaded()
                    .is_some_and(|settings| history_offered(visibility, settings))
                {
                    self.change(
                        out,
                        move |request, room| {
                            Command::Rooms(RoomsCmd::SetHistoryVisibility {
                                request,
                                room,
                                visibility,
                            })
                        },
                        |settings| Undo::History(settings.history_visibility.replace(visibility)),
                    );
                }
            }
            Message::AskEncryption => {
                if self
                    .settings
                    .loaded()
                    .is_some_and(|settings| !settings.encrypted)
                {
                    self.confirm_encryption = true;
                }
            }
            Message::CancelEncryption => self.confirm_encryption = false,
            Message::ConfirmEncryption => {
                let asked = self.confirm_encryption;
                self.confirm_encryption = false;
                if asked
                    && self
                        .settings
                        .loaded()
                        .is_some_and(|settings| !settings.encrypted)
                {
                    self.change(
                        out,
                        |request, room| {
                            Command::Rooms(RoomsCmd::EnableEncryption { request, room })
                        },
                        |settings| {
                            Undo::Encrypted(std::mem::replace(&mut settings.encrypted, true))
                        },
                    );
                }
            }
        }
    }

    /// Renders the tab. `can` tells whether the own user may change a state event; the controls
    /// of a change not allowed are disabled.
    pub fn view(&self, can: impl Fn(&str) -> bool) -> Element<'_, Message> {
        let tokens = theme::active();
        let settings = match &self.settings {
            Load::Idle | Load::Loading(_) => {
                return line(
                    &tokens,
                    tokens.colors.text_secondary,
                    t!("w6-room-settings-loading"),
                );
            }
            Load::Failed => {
                return line(
                    &tokens,
                    tokens.colors.text_critical_primary,
                    t!("w6-room-settings-load-failed"),
                );
            }
            Load::Loaded(settings) => settings,
        };
        let join_may = can("m.room.join_rules");
        let guest_may = can("m.room.guest_access");
        let history_may = can("m.room.history_visibility");
        let encryption_may = can("m.room.encryption");

        let mut items: Vec<Element<'_, Message>> = vec![
            heading(&tokens, t!("w6-room-settings-join-title")),
            join_group(settings, join_may),
        ];
        if guest_offered(settings) {
            items.push(toggle(
                t!("w6-room-settings-guest"),
                settings.guest_access,
                guest_may.then_some(Message::Guest),
            ));
        }
        items.push(heading(&tokens, t!("w6-room-settings-history-title")));
        items.push(history_group(settings, history_may));
        items.push(heading(&tokens, t!("w6-room-settings-encryption-title")));
        if settings.encrypted {
            items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w6-room-settings-encryption-on"),
            ));
        } else if self.confirm_encryption {
            items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w6-room-settings-encryption-confirm"),
            ));
            items.push(
                row![
                    button::primary(
                        &t!("w6-room-settings-encryption-enable"),
                        encryption_may.then_some(Message::ConfirmEncryption),
                    ),
                    button::secondary(
                        &t!("w6-room-settings-cancel"),
                        Some(Message::CancelEncryption),
                    ),
                ]
                .spacing(tokens.space.x2)
                .into(),
            );
        } else {
            items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w6-room-settings-encryption-warning"),
            ));
            items.push(
                button::secondary(
                    &t!("w6-room-settings-encryption-enable"),
                    encryption_may.then_some(Message::AskEncryption),
                )
                .into(),
            );
        }
        if self.failed {
            items.push(line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w6-room-settings-error"),
            ));
        }
        column(items).spacing(tokens.space.x3).into()
    }

    /// Applies `apply` to the settings at once and queues `command` with a request of its own;
    /// the value `apply` replaces is kept for the error.
    fn change(
        &mut self,
        out: &mut Vec<Command>,
        command: impl FnOnce(RequestId, RoomId) -> Command,
        apply: impl FnOnce(&mut SecuritySettings) -> Undo,
    ) {
        let Some(settings) = self.settings.loaded_mut() else {
            return;
        };
        let undo = apply(settings);
        let request = RequestId::next();
        self.undo.push((request, undo));
        self.failed = false;
        out.push(command(request, self.room.clone()));
    }

    /// Sets the join rule. Choosing the rule already in effect, or `Restricted` (only ever the
    /// current rule), changes nothing.
    fn set_join(&mut self, choice: JoinChoice, out: &mut Vec<Command>) {
        let Some(current) = self.settings.loaded() else {
            return;
        };
        if join_choice(current.join_rule.as_ref()) == Some(choice)
            || choice == JoinChoice::Restricted
        {
            return;
        }
        let rule = match choice {
            JoinChoice::Invite => JoinRuleSetting::Invite,
            JoinChoice::Public => JoinRuleSetting::Public,
            JoinChoice::Knock => JoinRuleSetting::Knock,
            JoinChoice::Restricted => return,
        };
        let sent = rule.clone();
        self.change(
            out,
            move |request, room| {
                Command::Rooms(RoomsCmd::SetJoinRule {
                    request,
                    room,
                    rule: sent,
                })
            },
            |settings| Undo::Join(settings.join_rule.replace(rule)),
        );
    }

    /// The answer to a request that failed: a load fails the tab, a change is reverted.
    ///
    /// A later change of the same setting still waiting for the core keeps the value shown: it
    /// takes over the value this change replaced, so that its own error reverts to the right one.
    fn on_error(&mut self, request: RequestId) {
        if self.settings.is_loading(request) {
            self.settings = Load::Failed;
            return;
        }
        let mut reverted = false;
        while let Some(index) = self
            .undo
            .iter()
            .position(|(pending, _)| *pending == request)
        {
            let (_, undo) = self.undo.remove(index);
            reverted = true;
            match self.undo[index..]
                .iter_mut()
                .find(|(_, later)| later.same_field(&undo))
            {
                Some((_, later)) => *later = undo,
                None => self.restore(undo),
            }
        }
        if reverted {
            self.failed = true;
        }
    }

    /// Puts back the value `undo` holds.
    fn restore(&mut self, undo: Undo) {
        let Some(settings) = self.settings.loaded_mut() else {
            return;
        };
        match undo {
            Undo::Join(rule) => settings.join_rule = rule,
            Undo::Guest(allowed) => settings.guest_access = allowed,
            Undo::History(visibility) => settings.history_visibility = visibility,
            Undo::Encrypted(encrypted) => settings.encrypted = encrypted,
        }
    }
}

/// The join choice of a join rule, `None` when the core gave no rule.
fn join_choice(rule: Option<&JoinRuleSetting>) -> Option<JoinChoice> {
    match rule? {
        JoinRuleSetting::Invite => Some(JoinChoice::Invite),
        JoinRuleSetting::Public => Some(JoinChoice::Public),
        JoinRuleSetting::Knock => Some(JoinChoice::Knock),
        JoinRuleSetting::Restricted { .. } => Some(JoinChoice::Restricted),
    }
}

/// Whether the guest access is offered: it only means something for a public room.
fn guest_offered(settings: &SecuritySettings) -> bool {
    join_choice(settings.join_rule.as_ref()) == Some(JoinChoice::Public)
}

/// Whether the history visibility `visibility` is offered. Anyone may read the history only in
/// a public room, so that choice is offered only there, or when it is the current one.
fn history_offered(visibility: HistoryVisibilitySetting, settings: &SecuritySettings) -> bool {
    visibility != HistoryVisibilitySetting::WorldReadable
        || settings.history_visibility == Some(HistoryVisibilitySetting::WorldReadable)
        || guest_offered(settings)
}

/// The choices offered for the current join rule: the three plain rules, and `Restricted` when
/// it is the rule in effect.
fn join_options(current: Option<JoinChoice>) -> Vec<JoinChoice> {
    let mut options = vec![JoinChoice::Invite, JoinChoice::Public, JoinChoice::Knock];
    if current == Some(JoinChoice::Restricted) {
        options.push(JoinChoice::Restricted);
    }
    options
}

/// The label of a join choice.
fn join_label(choice: JoinChoice) -> String {
    match choice {
        JoinChoice::Invite => t!("w6-room-settings-join-invite"),
        JoinChoice::Public => t!("w6-room-settings-join-public"),
        JoinChoice::Knock => t!("w6-room-settings-join-knock"),
        JoinChoice::Restricted => t!("w6-room-settings-join-restricted"),
    }
}

/// The label of a history visibility.
fn history_label(visibility: HistoryVisibilitySetting) -> String {
    match visibility {
        HistoryVisibilitySetting::WorldReadable => t!("w6-room-settings-history-world"),
        HistoryVisibilitySetting::Shared => t!("w6-room-settings-history-shared"),
        HistoryVisibilitySetting::Invited => t!("w6-room-settings-history-invited"),
        HistoryVisibilitySetting::Joined => t!("w6-room-settings-history-joined"),
    }
}

/// The join rule as a radio group, or as text when `may` is false.
fn join_group<'a>(settings: &SecuritySettings, may: bool) -> Element<'a, Message> {
    let current = join_choice(settings.join_rule.as_ref());
    let options: Vec<(JoinChoice, String)> = join_options(current)
        .into_iter()
        .map(|choice| (choice, join_label(choice)))
        .collect();
    choice_group(&options, current, may, Message::Join)
}

/// The history visibility as a radio group, or as text when `may` is false.
fn history_group<'a>(settings: &SecuritySettings, may: bool) -> Element<'a, Message> {
    let options: Vec<(HistoryVisibilitySetting, String)> = [
        HistoryVisibilitySetting::WorldReadable,
        HistoryVisibilitySetting::Shared,
        HistoryVisibilitySetting::Invited,
        HistoryVisibilitySetting::Joined,
    ]
    .into_iter()
    .filter(|visibility| history_offered(*visibility, settings))
    .map(|visibility| (visibility, history_label(visibility)))
    .collect();
    choice_group(&options, settings.history_visibility, may, Message::History)
}

/// A radio group of `options` with `current` marked. A radio group cannot be disabled, so when
/// `may` is false the label of `current` is shown as text instead.
fn choice_group<'a, V>(
    options: &[(V, String)],
    current: Option<V>,
    may: bool,
    on_select: fn(V) -> Message,
) -> Element<'a, Message>
where
    V: Eq + Copy + 'a,
{
    if may {
        let labels: Vec<(V, &str)> = options
            .iter()
            .map(|(value, label)| (*value, label.as_str()))
            .collect();
        return radio_group(&labels, current, on_select);
    }
    let tokens = theme::active();
    let shown = options
        .iter()
        .find(|(value, _)| Some(*value) == current)
        .map_or_else(String::new, |(_, label)| label.clone());
    line(&tokens, tokens.colors.text_primary, shown)
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:lattice.test")
    }

    fn security(join_rule: Option<JoinRuleSetting>) -> SecuritySettings {
        SecuritySettings {
            room: room(),
            join_rule,
            guest_access: false,
            history_visibility: Some(HistoryVisibilitySetting::Shared),
            encrypted: false,
        }
    }

    /// A tab whose load was answered with `settings`.
    fn loaded_state(settings: SecuritySettings) -> State {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = match out.as_slice() {
            [Command::Rooms(RoomsCmd::GetSecuritySettings { request, .. })] => *request,
            other => panic!("expected one GetSecuritySettings, got {other:?}"),
        };
        state.on_event(&Event::Rooms(RoomsEvt::SecuritySettings {
            request,
            settings,
        }));
        state
    }

    /// The request of the single command in `out`.
    fn single_request(out: &[Command]) -> RequestId {
        match out {
            [Command::Rooms(RoomsCmd::SetJoinRule { request, .. })]
            | [Command::Rooms(RoomsCmd::SetGuestAccess { request, .. })]
            | [Command::Rooms(RoomsCmd::SetHistoryVisibility { request, .. })]
            | [Command::Rooms(RoomsCmd::EnableEncryption { request, .. })] => *request,
            other => panic!("expected one security change, got {other:?}"),
        }
    }

    /// The answer of the core to `request` when it failed.
    fn failed_answer(request: RequestId) -> Event {
        Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        }
    }

    fn join_rule(state: &State) -> Option<JoinRuleSetting> {
        state.settings.loaded().and_then(|s| s.join_rule.clone())
    }

    #[test]
    fn security_load_queues_get() {
        let mut state = State::new(room());
        let mut out = Vec::new();

        state.load(&mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::GetSecuritySettings { .. })]
        ));
    }

    #[test]
    fn join_change_is_optimistic_and_sent() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Invite)));
        let mut out = Vec::new();

        state.update(Message::Join(JoinChoice::Public), &mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::SetJoinRule {
                rule: JoinRuleSetting::Public,
                ..
            })]
        ));
        assert_eq!(join_rule(&state), Some(JoinRuleSetting::Public));
    }

    #[test]
    fn join_error_restores_the_rule() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Invite)));
        let mut out = Vec::new();
        state.update(Message::Join(JoinChoice::Knock), &mut out);
        let request = single_request(&out);

        state.on_event(&failed_answer(request));

        assert_eq!(join_rule(&state), Some(JoinRuleSetting::Invite));
        assert!(state.failed);
    }

    #[test]
    fn same_field_first_fails_keeps_second() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Invite)));
        let mut out = Vec::new();
        state.update(Message::Join(JoinChoice::Knock), &mut out);
        state.update(Message::Join(JoinChoice::Public), &mut out);
        let (first, second) = match out.as_slice() {
            [
                Command::Rooms(RoomsCmd::SetJoinRule { request: first, .. }),
                Command::Rooms(RoomsCmd::SetJoinRule {
                    request: second, ..
                }),
            ] => (*first, *second),
            other => panic!("expected two SetJoinRule, got {other:?}"),
        };

        state.on_event(&failed_answer(first));
        assert_eq!(join_rule(&state), Some(JoinRuleSetting::Public));

        state.on_event(&failed_answer(second));
        assert_eq!(join_rule(&state), Some(JoinRuleSetting::Invite));
    }

    #[test]
    fn restricted_is_never_sent_and_only_offered_when_current() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Invite)));
        let mut out = Vec::new();
        state.update(Message::Join(JoinChoice::Restricted), &mut out);
        assert!(out.is_empty());

        assert_eq!(
            join_options(Some(JoinChoice::Invite)),
            [JoinChoice::Invite, JoinChoice::Public, JoinChoice::Knock]
        );
        assert!(join_options(Some(JoinChoice::Restricted)).contains(&JoinChoice::Restricted));
    }

    #[test]
    fn guest_toggle_hidden_unless_public() {
        let mut invite = loaded_state(security(Some(JoinRuleSetting::Invite)));
        assert!(!invite.settings.loaded().is_some_and(guest_offered));
        let mut out = Vec::new();
        invite.update(Message::Guest(true), &mut out);
        assert!(out.is_empty());

        let public = loaded_state(security(Some(JoinRuleSetting::Public)));
        assert!(public.settings.loaded().is_some_and(guest_offered));
    }

    #[test]
    fn history_world_readable_only_when_public_or_current() {
        let invite = security(Some(JoinRuleSetting::Invite));
        assert!(!history_offered(
            HistoryVisibilitySetting::WorldReadable,
            &invite
        ));
        assert!(history_offered(HistoryVisibilitySetting::Joined, &invite));

        let public = security(Some(JoinRuleSetting::Public));
        assert!(history_offered(
            HistoryVisibilitySetting::WorldReadable,
            &public
        ));

        let mut current = security(Some(JoinRuleSetting::Invite));
        current.history_visibility = Some(HistoryVisibilitySetting::WorldReadable);
        assert!(history_offered(
            HistoryVisibilitySetting::WorldReadable,
            &current
        ));
    }

    #[test]
    fn guest_and_history_send_their_values() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Public)));
        let mut out = Vec::new();

        state.update(Message::Guest(true), &mut out);
        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::SetGuestAccess {
                allowed: true,
                ..
            })]
        ));
        out.clear();
        state.update(Message::History(HistoryVisibilitySetting::Joined), &mut out);
        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::SetHistoryVisibility {
                visibility: HistoryVisibilitySetting::Joined,
                ..
            })]
        ));
        assert_eq!(
            state.settings.loaded().and_then(|s| s.history_visibility),
            Some(HistoryVisibilitySetting::Joined)
        );
    }

    #[test]
    fn security_guest_then_history_first_fails() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Public)));
        let mut out = Vec::new();
        state.update(Message::Guest(true), &mut out);
        let guest = single_request(&out);
        out.clear();
        state.update(Message::History(HistoryVisibilitySetting::Joined), &mut out);

        state.on_event(&failed_answer(guest));

        let settings = state.settings.loaded();
        assert!(settings.is_some_and(|s| !s.guest_access));
        assert_eq!(
            settings.and_then(|s| s.history_visibility),
            Some(HistoryVisibilitySetting::Joined)
        );
    }

    #[test]
    fn encryption_first_click_sends_nothing() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Invite)));
        let mut out = Vec::new();

        state.update(Message::AskEncryption, &mut out);

        assert!(out.is_empty());
        assert!(state.confirm_encryption);
        assert!(state.settings.loaded().is_some_and(|s| !s.encrypted));
    }

    #[test]
    fn encryption_confirm_sends_enable() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Invite)));
        let mut out = Vec::new();
        state.update(Message::AskEncryption, &mut out);

        state.update(Message::ConfirmEncryption, &mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::EnableEncryption { .. })]
        ));
        assert!(state.settings.loaded().is_some_and(|s| s.encrypted));
        assert!(!state.confirm_encryption);
    }

    #[test]
    fn encryption_cancel_sends_nothing() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Invite)));
        let mut out = Vec::new();
        state.update(Message::AskEncryption, &mut out);
        state.update(Message::CancelEncryption, &mut out);

        state.update(Message::ConfirmEncryption, &mut out);

        assert!(out.is_empty());
        assert!(state.settings.loaded().is_some_and(|s| !s.encrypted));
    }

    #[test]
    fn action_done_forgets_the_change() {
        let mut state = loaded_state(security(Some(JoinRuleSetting::Public)));
        let mut out = Vec::new();
        state.update(Message::Guest(true), &mut out);
        let request = single_request(&out);

        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        state.on_event(&failed_answer(request));

        assert!(state.settings.loaded().is_some_and(|s| s.guest_access));
        assert!(!state.failed);
    }
}
