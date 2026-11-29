//! User settings tab "Notifications" (6.12b): the account notification settings (push rules).
//!
//! Every change is optimistic: the value shown changes at once and the command goes out with its
//! request, kept in `pending` until [`RoomsEvt::ActionDone`]. When the core answers a change with
//! an error, the tab shows an error line and reads the settings again; the copy shown stays as it
//! is until that read answers, and then it is replaced by what the server says.
//!
//! The email switches are the email addresses of the account (its third-party IDs), read on open
//! next to the settings; the settings list the ones that get notifications.

use std::collections::HashSet;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, row};
use iced::{Element, Length};
use lattice_core::api::rooms::{
    AccountNotificationSettings, ChatCategory, NotifyMode, NotifyRule, RoomsCmd, RoomsEvt,
};
use lattice_core::api::session::{Threepid, ThreepidMedium};
use lattice_core::api::{Command, Event, RequestId, SessionCmd, SessionEvt};

use super::{heading, line, loading};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::error_text::error_text;
use crate::widgets::radio::radio_group_disabled;
use crate::widgets::text_field::text_field;
use crate::widgets::toggle::toggle;

/// Tab state.
#[derive(Debug, Default)]
pub struct State {
    /// Where the load stands.
    status: Status,
    /// The changes the core has not answered yet, by request.
    pending: HashSet<RequestId>,
    /// The read sent after a failed change, while it is in flight.
    reload: Option<RequestId>,
    /// The last change failed (and the settings were read again).
    failed: bool,
    /// The keyword being typed.
    keyword_draft: String,
    /// The email addresses of the account, read on open.
    emails: Emails,
}

/// The state of the read of the email addresses.
#[derive(Debug, Default)]
enum Emails {
    /// Not sent yet.
    #[default]
    Idle,
    /// Waiting for the answer to `request`.
    Loading(RequestId),
    /// The email addresses of the account, in the server's order.
    Loaded(Vec<String>),
    /// The read failed: the email section shows that there is none.
    Failed,
}

/// The state of the load.
#[derive(Debug, Default)]
enum Status {
    /// Not loaded yet.
    #[default]
    Idle,
    /// Waiting for the answer to `request`.
    Loading { request: RequestId },
    /// The settings in effect, changed optimistically since the last answer.
    Loaded(AccountNotificationSettings),
    /// The load failed, or the read after a failed change did.
    Failed,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Loads the settings again (after a failed load).
    Retry,
    /// Sets the default mode of a kind of chat.
    SetDefault(ChatCategory, NotifyMode),
    /// Turns one account rule on or off.
    SetRule(NotifyRule, bool),
    /// The keyword field changed.
    KeywordDraft(String),
    /// Adds the keyword in the field.
    AddKeyword,
    /// Removes a keyword.
    RemoveKeyword(String),
    /// Turns the email notifications of an address on or off.
    SetEmail(String, bool),
}

impl State {
    /// A tab with nothing loaded.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues the commands that load the tab.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.status = Status::Loading { request };
        self.pending.clear();
        self.reload = None;
        self.failed = false;
        outbox.push(Command::Rooms(RoomsCmd::GetNotificationSettings {
            request,
        }));
        let request = RequestId::next();
        self.emails = Emails::Loading(request);
        outbox.push(Command::Session(SessionCmd::GetThreepids { request }));
    }

    /// Applies a core event. A failed change queues the read that follows it in `outbox`.
    pub fn on_event(&mut self, event: &Event, outbox: &mut Vec<Command>) {
        match event {
            Event::Rooms(RoomsEvt::NotificationSettings { request, settings })
                if self.is_loading(*request) =>
            {
                self.status = Status::Loaded(settings.clone());
                self.pending.clear();
            }
            Event::Rooms(RoomsEvt::NotificationSettings { request, settings })
                if self.reload == Some(*request) =>
            {
                self.reload = None;
                self.status = Status::Loaded(settings.clone());
            }
            Event::Session(SessionEvt::Threepids { request, threepids })
                if self.is_loading_emails(*request) =>
            {
                self.emails = Emails::Loaded(email_addresses(threepids));
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => {
                self.pending.remove(request);
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request, outbox),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `outbox`.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) {
        match message {
            Message::Retry => self.load(outbox),
            Message::SetDefault(category, mode) => self.set_default(category, mode, outbox),
            Message::SetRule(rule, enabled) => self.set_rule(rule, enabled, outbox),
            Message::KeywordDraft(draft) => self.keyword_draft = draft,
            Message::AddKeyword => self.add_keyword(outbox),
            Message::RemoveKeyword(keyword) => self.remove_keyword(keyword, outbox),
            Message::SetEmail(email, enabled) => self.set_email(email, enabled, outbox),
        }
    }

    /// Renders the tab.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        match &self.status {
            Status::Idle | Status::Loading { .. } => {
                loading(&tokens, t!("w6-user-settings-notif-loading"))
            }
            Status::Failed => {
                let items: Vec<Element<'_, Message>> = vec![
                    line(
                        &tokens,
                        tokens.colors.text_critical_primary,
                        t!("w6-user-settings-notif-load-failed"),
                    ),
                    button::secondary(&t!("w6-user-settings-notif-retry"), Some(Message::Retry))
                        .into(),
                ];
                column(items).spacing(tokens.space.x2).into()
            }
            Status::Loaded(settings) => loaded(
                settings,
                &self.emails,
                self.failed,
                self.editable(),
                &self.keyword_draft,
                &tokens,
            ),
        }
    }

    /// Whether `request` is the pending load.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self.status, Status::Loading { request: pending } if pending == request)
    }

    /// Whether `request` is the pending read of the email addresses.
    fn is_loading_emails(&self, request: RequestId) -> bool {
        matches!(self.emails, Emails::Loading(pending) if pending == request)
    }

    /// Whether the settings can be changed: not while the read after a failed change is in
    /// flight, since its answer replaces the copy.
    fn editable(&self) -> bool {
        self.reload.is_none()
    }

    /// The settings in effect, when loaded and editable.
    fn loaded_mut(&mut self) -> Option<&mut AccountNotificationSettings> {
        if !self.editable() {
            return None;
        }
        match &mut self.status {
            Status::Loaded(settings) => Some(settings),
            _ => None,
        }
    }

    /// Queues a change: remembers its request and clears the error line.
    fn send_change(
        &mut self,
        command: impl FnOnce(RequestId) -> RoomsCmd,
        outbox: &mut Vec<Command>,
    ) {
        let request = RequestId::next();
        self.pending.insert(request);
        self.failed = false;
        outbox.push(Command::Rooms(command(request)));
    }

    /// Sets a default mode at once. Choosing the mode in effect sends nothing.
    fn set_default(&mut self, category: ChatCategory, mode: NotifyMode, outbox: &mut Vec<Command>) {
        let Some(settings) = self.loaded_mut() else {
            return;
        };
        let field = match category {
            ChatCategory::DirectMessages => &mut settings.direct_messages,
            ChatCategory::GroupChats => &mut settings.group_chats,
        };
        if *field == mode {
            return;
        }
        *field = mode;
        self.send_change(
            move |request| RoomsCmd::SetDefaultNotifyMode {
                request,
                category,
                mode,
            },
            outbox,
        );
    }

    /// Turns a rule on or off at once.
    fn set_rule(&mut self, rule: NotifyRule, enabled: bool, outbox: &mut Vec<Command>) {
        let Some(settings) = self.loaded_mut() else {
            return;
        };
        *rule_field(settings, rule) = enabled;
        self.send_change(
            move |request| RoomsCmd::SetNotifyRule {
                request,
                rule,
                enabled,
            },
            outbox,
        );
    }

    /// Adds the trimmed keyword of the field. An empty or known keyword sends nothing and keeps
    /// the field; a sent keyword clears it.
    fn add_keyword(&mut self, outbox: &mut Vec<Command>) {
        let keyword = self.keyword_draft.trim().to_owned();
        if !self.editable() {
            return;
        }
        let Status::Loaded(settings) = &mut self.status else {
            return;
        };
        if keyword.is_empty() || settings.keywords.contains(&keyword) {
            return;
        }
        settings.keywords.push(keyword.clone());
        self.keyword_draft.clear();
        self.send_change(
            move |request| RoomsCmd::AddKeyword { request, keyword },
            outbox,
        );
    }

    /// Removes a keyword at once. A keyword not in the list sends nothing.
    fn remove_keyword(&mut self, keyword: String, outbox: &mut Vec<Command>) {
        let Some(settings) = self.loaded_mut() else {
            return;
        };
        let Some(index) = settings.keywords.iter().position(|known| *known == keyword) else {
            return;
        };
        settings.keywords.remove(index);
        self.send_change(
            move |request| RoomsCmd::RemoveKeyword { request, keyword },
            outbox,
        );
    }

    /// Turns the email notifications of an address on or off at once. The list holds the
    /// addresses that get them, so turning one off removes it from the list.
    fn set_email(&mut self, email: String, enabled: bool, outbox: &mut Vec<Command>) {
        let Some(settings) = self.loaded_mut() else {
            return;
        };
        if enabled {
            if !settings.email_addresses.contains(&email) {
                settings.email_addresses.push(email.clone());
            }
        } else {
            settings.email_addresses.retain(|address| *address != email);
        }
        self.send_change(
            move |request| RoomsCmd::SetEmailNotifications {
                request,
                email,
                enabled,
            },
            outbox,
        );
    }

    /// The answer to a request that failed: a load fails the tab, a read fails the tab, the read
    /// of the email addresses fails that section, and a change fails the change and asks for the
    /// settings again.
    fn on_error(&mut self, request: RequestId, outbox: &mut Vec<Command>) {
        if self.is_loading_emails(request) {
            self.emails = Emails::Failed;
            return;
        }
        if self.is_loading(request) || self.reload == Some(request) {
            self.reload = None;
            self.status = Status::Failed;
            return;
        }
        if self.pending.remove(&request) {
            self.failed = true;
            let reread = RequestId::next();
            self.reload = Some(reread);
            outbox.push(Command::Rooms(RoomsCmd::GetNotificationSettings {
                request: reread,
            }));
        }
    }
}

/// The flag of `rule` in `settings`.
fn rule_field(settings: &mut AccountNotificationSettings, rule: NotifyRule) -> &mut bool {
    match rule {
        NotifyRule::UserMentions => &mut settings.user_mentions,
        NotifyRule::RoomMentions => &mut settings.room_mentions,
        NotifyRule::Invites => &mut settings.invites,
        NotifyRule::Calls => &mut settings.calls,
    }
}

/// The sections of the loaded settings, and the error line when the last change failed. When
/// `editable` is false, the switches and buttons are disabled.
fn loaded<'a>(
    settings: &AccountNotificationSettings,
    emails: &Emails,
    failed: bool,
    editable: bool,
    draft: &str,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let mut items: Vec<Element<'a, Message>> = Vec::new();
    if failed {
        items.push(error_text(t!("w6-user-settings-notif-error")));
    }
    items.push(default_section(settings, editable, tokens));
    items.push(mentions_section(settings, draft, editable, tokens));
    items.push(other_section(settings, editable, tokens));
    items.push(email_section(settings, emails, editable, tokens));
    column(items)
        .spacing(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

/// The email addresses among the third-party IDs of the account. Phone numbers get no
/// notification by email, so they are left out.
fn email_addresses(threepids: &[Threepid]) -> Vec<String> {
    threepids
        .iter()
        .filter(|threepid| threepid.medium == ThreepidMedium::Email)
        .map(|threepid| threepid.address.clone())
        .collect()
}

/// The default mode of direct messages and of group chats.
fn default_section<'a>(
    settings: &AccountNotificationSettings,
    editable: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let all = t!("w6-user-settings-notif-all-messages");
    let mentions = t!("w6-user-settings-notif-mentions-only");
    let options = [
        (NotifyMode::AllMessages, all.as_str()),
        (NotifyMode::MentionsOnly, mentions.as_str()),
    ];
    column![
        heading(tokens, t!("w6-user-settings-notif-default-title")),
        choice_group(
            tokens,
            t!("w6-user-settings-notif-direct-messages"),
            &options,
            settings.direct_messages,
            ChatCategory::DirectMessages,
            editable,
        ),
        choice_group(
            tokens,
            t!("w6-user-settings-notif-group-chats"),
            &options,
            settings.group_chats,
            ChatCategory::GroupChats,
            editable,
        ),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// One kind of chat and its radio group. A mode the options do not offer leaves no radio selected.
/// When not `editable`, the radios are disabled.
fn choice_group<'a>(
    tokens: &Tokens,
    label: String,
    options: &[(NotifyMode, &str)],
    value: NotifyMode,
    category: ChatCategory,
    editable: bool,
) -> Element<'a, Message> {
    let selected = options
        .iter()
        .any(|(mode, _)| *mode == value)
        .then_some(value);
    column![
        line(tokens, tokens.colors.text_primary, label),
        radio_group_disabled(
            options,
            selected,
            move |mode| Message::SetDefault(category, mode),
            !editable,
        ),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// A switch that changes `make(on)` when `editable`, and is disabled otherwise.
fn switch<'a>(
    label: String,
    is_on: bool,
    editable: bool,
    make: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    toggle(label, is_on, editable.then_some(make))
}

/// The rules for mentions, and the keywords with the field to add one.
fn mentions_section<'a>(
    settings: &AccountNotificationSettings,
    draft: &str,
    editable: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, t!("w6-user-settings-notif-mentions-title")),
        switch(
            t!("w6-user-settings-notif-user-mentions"),
            settings.user_mentions,
            editable,
            |on: bool| Message::SetRule(NotifyRule::UserMentions, on),
        ),
        switch(
            t!("w6-user-settings-notif-room-mentions"),
            settings.room_mentions,
            editable,
            |on: bool| Message::SetRule(NotifyRule::RoomMentions, on),
        ),
    ];
    for keyword in &settings.keywords {
        let remove = button::secondary(
            &t!(
                "w6-user-settings-notif-keyword-remove",
                keyword = keyword.as_str()
            ),
            editable.then_some(Message::RemoveKeyword(keyword.clone())),
        );
        items.push(
            row![
                text(keyword.clone())
                    .size(tokens.font.size_root)
                    .color(tokens.colors.text_primary)
                    .width(Length::Fill),
                remove,
            ]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center)
            .into(),
        );
    }
    // The label sits above the row, so the Add button lines up with the input box.
    let label = t!("w6-user-settings-notif-keyword-label");
    let placeholder = t!("w6-user-settings-notif-keyword-placeholder");
    items.push(
        text(label)
            .size(tokens.font.size_root)
            .color(tokens.colors.text_primary)
            .into(),
    );
    items.push(
        row![
            text_field(None, draft, &placeholder, Message::KeywordDraft)
                .on_submit(Message::AddKeyword)
                .width(Length::Fill),
            button::secondary(
                &t!("w6-user-settings-notif-keyword-add"),
                editable.then_some(Message::AddKeyword),
            ),
        ]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center)
        .into(),
    );
    column(items).spacing(tokens.space.x2).into()
}

/// The rules for invites and calls.
fn other_section<'a>(
    settings: &AccountNotificationSettings,
    editable: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    column![
        heading(tokens, t!("w6-user-settings-notif-other-title")),
        switch(
            t!("w6-user-settings-notif-invites"),
            settings.invites,
            editable,
            |on: bool| Message::SetRule(NotifyRule::Invites, on),
        ),
        switch(
            t!("w6-user-settings-notif-calls"),
            settings.calls,
            editable,
            |on: bool| Message::SetRule(NotifyRule::Calls, on),
        ),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// One toggle per email address of the account, on while the address is in the settings. While
/// the addresses are read the section shows its heading only; when there is none, or the read
/// failed, it says so.
fn email_section<'a>(
    settings: &AccountNotificationSettings,
    emails: &Emails,
    editable: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let mut items: Vec<Element<'a, Message>> =
        vec![heading(tokens, t!("w6-user-settings-notif-email-title"))];
    match emails {
        Emails::Idle | Emails::Loading(_) => {}
        Emails::Loaded(addresses) if !addresses.is_empty() => {
            for address in addresses {
                let email = address.clone();
                items.push(switch(
                    address.clone(),
                    settings.email_addresses.contains(address),
                    editable,
                    move |on: bool| Message::SetEmail(email.clone(), on),
                ));
            }
        }
        Emails::Loaded(_) => items.push(line(
            tokens,
            tokens.colors.text_secondary,
            t!("w6-user-settings-notif-email-none"),
        )),
        Emails::Failed => items.push(line(
            tokens,
            tokens.colors.text_critical_primary,
            t!("w11-notif-emails-failed"),
        )),
    }
    column(items).spacing(tokens.space.x2).into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn settings() -> AccountNotificationSettings {
        AccountNotificationSettings {
            direct_messages: NotifyMode::AllMessages,
            group_chats: NotifyMode::MentionsOnly,
            user_mentions: true,
            room_mentions: false,
            invites: true,
            calls: false,
            keywords: vec!["lattice".to_owned(), "release".to_owned()],
            email_addresses: vec!["alice@example.org".to_owned()],
        }
    }

    /// The single command of `out`.
    fn only(out: &[Command]) -> &RoomsCmd {
        match out {
            [Command::Rooms(command)] => command,
            other => panic!("expected one rooms command, got {other:?}"),
        }
    }

    /// The request of the `GetNotificationSettings` in `out`, among the other commands.
    fn get_request(out: &[Command]) -> RequestId {
        let found = out.iter().find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetNotificationSettings { request }) => Some(*request),
            _ => None,
        });
        let Some(request) = found else {
            panic!("expected GetNotificationSettings in {out:?}");
        };
        request
    }

    /// The request of the `GetThreepids` in `out`, among the other commands.
    fn threepids_request(out: &[Command]) -> RequestId {
        let found = out.iter().find_map(|command| match command {
            Command::Session(SessionCmd::GetThreepids { request }) => Some(*request),
            _ => None,
        });
        let Some(request) = found else {
            panic!("expected GetThreepids in {out:?}");
        };
        request
    }

    /// The request of the single change in `out`.
    fn change_request(out: &[Command]) -> RequestId {
        match only(out) {
            RoomsCmd::SetDefaultNotifyMode { request, .. }
            | RoomsCmd::SetNotifyRule { request, .. }
            | RoomsCmd::AddKeyword { request, .. }
            | RoomsCmd::RemoveKeyword { request, .. }
            | RoomsCmd::SetEmailNotifications { request, .. } => *request,
            other => panic!("expected a change, got {other:?}"),
        }
    }

    /// A tab whose loads were answered with `settings()` and one address, `alice@example.org`.
    fn loaded_state() -> State {
        let mut state = State::new();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = get_request(&out);
        state.on_event(
            &Event::Rooms(RoomsEvt::NotificationSettings {
                request,
                settings: settings(),
            }),
            &mut out,
        );
        let threepids = threepids_request(&out);
        state.on_event(
            &Event::Session(SessionEvt::Threepids {
                request: threepids,
                threepids: vec![email("alice@example.org")],
            }),
            &mut out,
        );
        state
    }

    fn email(address: &str) -> Threepid {
        Threepid {
            medium: ThreepidMedium::Email,
            address: address.to_owned(),
        }
    }

    /// The settings shown by a loaded tab.
    fn shown(state: &State) -> &AccountNotificationSettings {
        match &state.status {
            Status::Loaded(settings) => settings,
            other => panic!("expected Loaded, got {other:?}"),
        }
    }

    fn rooms_error(request: RequestId) -> Event {
        Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        }
    }

    #[test]
    fn load_sends_get_settings() {
        let mut state = State::new();
        let mut out = Vec::new();

        state.load(&mut out);

        let request = get_request(&out);
        assert!(matches!(state.status, Status::Loading { request: pending } if pending == request));
    }

    #[test]
    fn settings_answer_applied_only_for_pending_load() {
        let mut state = State::new();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = get_request(&out);

        state.on_event(
            &Event::Rooms(RoomsEvt::NotificationSettings {
                request: RequestId::next(),
                settings: settings(),
            }),
            &mut out,
        );
        assert!(matches!(state.status, Status::Loading { .. }));

        state.on_event(
            &Event::Rooms(RoomsEvt::NotificationSettings {
                request,
                settings: settings(),
            }),
            &mut out,
        );
        assert_eq!(shown(&state), &settings());
    }

    #[test]
    fn load_error_shows_failed() {
        let mut state = State::new();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = get_request(&out);
        out.clear();

        state.on_event(&rooms_error(request), &mut out);

        assert!(matches!(state.status, Status::Failed));
        assert!(out.is_empty());
    }

    #[test]
    fn retry_reloads() {
        let mut state = State::new();
        let mut out = Vec::new();
        state.load(&mut out);
        state.on_event(&rooms_error(get_request(&out)), &mut out);
        out.clear();

        state.update(Message::Retry, &mut out);

        let request = get_request(&out);
        assert!(matches!(state.status, Status::Loading { request: pending } if pending == request));
    }

    #[test]
    fn default_mode_sends_set_default() {
        let mut state = loaded_state();
        let mut out = Vec::new();

        state.update(
            Message::SetDefault(ChatCategory::GroupChats, NotifyMode::AllMessages),
            &mut out,
        );

        match only(&out) {
            RoomsCmd::SetDefaultNotifyMode { category, mode, .. } => {
                assert_eq!(*category, ChatCategory::GroupChats);
                assert_eq!(*mode, NotifyMode::AllMessages);
            }
            other => panic!("expected SetDefaultNotifyMode, got {other:?}"),
        }
        assert_eq!(shown(&state).group_chats, NotifyMode::AllMessages);
        assert_eq!(state.pending.len(), 1);
    }

    #[test]
    fn same_default_mode_sends_nothing() {
        let mut state = loaded_state();
        let mut out = Vec::new();

        state.update(
            Message::SetDefault(ChatCategory::DirectMessages, NotifyMode::AllMessages),
            &mut out,
        );

        assert!(out.is_empty());
        assert!(state.pending.is_empty());
    }

    #[test]
    fn rule_toggle_sends_set_rule() {
        let mut state = loaded_state();
        let mut out = Vec::new();

        state.update(Message::SetRule(NotifyRule::RoomMentions, true), &mut out);

        match only(&out) {
            RoomsCmd::SetNotifyRule { rule, enabled, .. } => {
                assert_eq!(*rule, NotifyRule::RoomMentions);
                assert!(*enabled);
            }
            other => panic!("expected SetNotifyRule, got {other:?}"),
        }
        assert!(shown(&state).room_mentions);
    }

    #[test]
    fn add_keyword_trims_and_sends() {
        let mut state = loaded_state();
        let mut out = Vec::new();
        state.update(Message::KeywordDraft("  hello  ".to_owned()), &mut out);

        state.update(Message::AddKeyword, &mut out);

        match only(&out) {
            RoomsCmd::AddKeyword { keyword, .. } => assert_eq!(keyword, "hello"),
            other => panic!("expected AddKeyword, got {other:?}"),
        }
        assert!(shown(&state).keywords.contains(&"hello".to_owned()));
        assert!(state.keyword_draft.is_empty());
    }

    #[test]
    fn add_keyword_ignores_empty_and_duplicate() {
        let mut state = loaded_state();
        let mut out = Vec::new();

        state.update(Message::KeywordDraft("   ".to_owned()), &mut out);
        state.update(Message::AddKeyword, &mut out);
        assert!(out.is_empty());

        state.update(Message::KeywordDraft("lattice".to_owned()), &mut out);
        state.update(Message::AddKeyword, &mut out);
        assert!(out.is_empty());
        assert_eq!(shown(&state).keywords.len(), 2);
        assert_eq!(state.keyword_draft, "lattice");

        // The match is case-sensitive: "Lattice" is another keyword.
        state.update(Message::KeywordDraft("Lattice".to_owned()), &mut out);
        state.update(Message::AddKeyword, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(shown(&state).keywords.len(), 3);
    }

    #[test]
    fn remove_keyword_sends_and_removes() {
        let mut state = loaded_state();
        let mut out = Vec::new();

        state.update(Message::RemoveKeyword("lattice".to_owned()), &mut out);

        match only(&out) {
            RoomsCmd::RemoveKeyword { keyword, .. } => assert_eq!(keyword, "lattice"),
            other => panic!("expected RemoveKeyword, got {other:?}"),
        }
        assert_eq!(shown(&state).keywords, ["release".to_owned()]);
    }

    #[test]
    fn email_toggle_sends_set_email() {
        let mut state = loaded_state();
        let mut out = Vec::new();

        state.update(
            Message::SetEmail("alice@example.org".to_owned(), false),
            &mut out,
        );

        match only(&out) {
            RoomsCmd::SetEmailNotifications { email, enabled, .. } => {
                assert_eq!(email, "alice@example.org");
                assert!(!*enabled);
            }
            other => panic!("expected SetEmailNotifications, got {other:?}"),
        }
        assert!(shown(&state).email_addresses.is_empty());
    }

    #[test]
    fn error_on_change_rereads_settings() {
        let mut state = loaded_state();
        let mut out = Vec::new();
        state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
        let change = change_request(&out);
        out.clear();

        state.on_event(&rooms_error(change), &mut out);

        let reread = get_request(&out);
        assert!(state.failed);
        assert!(
            shown(&state).calls,
            "the optimistic value is kept until the read answers"
        );
        assert!(matches!(state.status, Status::Loaded(_)));
        assert_eq!(state.reload, Some(reread));
    }

    #[test]
    fn reread_answer_replaces_local_copy() {
        let mut state = loaded_state();
        let mut out = Vec::new();
        state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
        let change = change_request(&out);
        out.clear();
        state.on_event(&rooms_error(change), &mut out);
        let reread = get_request(&out);
        let mut server = settings();
        server.calls = false;
        server.keywords = vec!["server".to_owned()];

        state.on_event(
            &Event::Rooms(RoomsEvt::NotificationSettings {
                request: reread,
                settings: server.clone(),
            }),
            &mut out,
        );

        assert_eq!(shown(&state), &server);
        assert!(state.pending.is_empty());
        assert!(state.reload.is_none());
        assert!(state.failed, "the error line stays until the next change");
    }

    #[test]
    fn reread_error_shows_failed() {
        let mut state = loaded_state();
        let mut out = Vec::new();
        state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
        let change = change_request(&out);
        out.clear();
        state.on_event(&rooms_error(change), &mut out);
        let reread = get_request(&out);
        out.clear();

        state.on_event(&rooms_error(reread), &mut out);

        assert!(matches!(state.status, Status::Failed));
        assert!(out.is_empty());
    }

    #[test]
    fn new_change_clears_failed() {
        let (mut state, reread) = rereading_state();
        let mut out = Vec::new();
        state.on_event(
            &Event::Rooms(RoomsEvt::NotificationSettings {
                request: reread,
                settings: settings(),
            }),
            &mut out,
        );
        assert!(state.failed);

        state.update(Message::SetRule(NotifyRule::Invites, false), &mut out);

        assert!(!state.failed);
    }

    #[test]
    fn action_done_clears_pending() {
        let mut state = loaded_state();
        let mut out = Vec::new();
        state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
        let change = change_request(&out);
        assert!(state.pending.contains(&change));
        out.clear();

        state.on_event(
            &Event::Rooms(RoomsEvt::ActionDone { request: change }),
            &mut out,
        );

        assert!(state.pending.is_empty());
        assert!(out.is_empty());
    }

    #[test]
    fn foreign_error_ignored() {
        let mut state = loaded_state();
        let mut out = Vec::new();
        state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
        out.clear();

        state.on_event(&rooms_error(RequestId::next()), &mut out);
        state.on_event(
            &Event::Error {
                area: Area::Rooms,
                request: None,
                kind: ErrorKind::Network,
            },
            &mut out,
        );

        assert!(out.is_empty());
        assert!(!state.failed);
        assert!(matches!(state.status, Status::Loaded(_)));
        assert!(shown(&state).calls);
    }

    /// A tab whose change `Calls` failed, with the read after it still in flight.
    fn rereading_state() -> (State, RequestId) {
        let mut state = loaded_state();
        let mut out = Vec::new();
        state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
        let change = change_request(&out);
        out.clear();
        state.on_event(&rooms_error(change), &mut out);
        let reread = get_request(&out);
        out.clear();
        (state, reread)
    }

    #[test]
    fn change_blocked_while_rereading() {
        let (mut state, reread) = rereading_state();
        let mut out = Vec::new();

        state.update(Message::SetRule(NotifyRule::Invites, false), &mut out);

        assert!(out.is_empty());
        assert!(shown(&state).invites, "the blocked change is not applied");

        let mut server = settings();
        server.calls = false;
        state.on_event(
            &Event::Rooms(RoomsEvt::NotificationSettings {
                request: reread,
                settings: server,
            }),
            &mut out,
        );
        assert!(state.editable());

        state.update(Message::SetRule(NotifyRule::Invites, false), &mut out);
        let change = change_request(&out);
        assert!(!shown(&state).invites);
        out.clear();

        state.on_event(&rooms_error(change), &mut out);

        let reread = get_request(&out);
        assert!(state.failed);
        assert_eq!(state.reload, Some(reread));
    }

    #[test]
    fn add_keyword_blocked_while_rereading() {
        let (mut state, _reread) = rereading_state();
        let mut out = Vec::new();
        state.update(Message::KeywordDraft("hello".to_owned()), &mut out);

        state.update(Message::AddKeyword, &mut out);
        state.update(Message::RemoveKeyword("lattice".to_owned()), &mut out);

        assert!(out.is_empty());
        assert_eq!(shown(&state).keywords.len(), 2);
        assert_eq!(
            state.keyword_draft, "hello",
            "a blocked add keeps the field"
        );
    }

    #[test]
    fn email_reenable_seen_address() {
        let mut state = loaded_state();
        let mut out = Vec::new();
        state.update(
            Message::SetEmail("alice@example.org".to_owned(), false),
            &mut out,
        );
        out.clear();

        state.update(
            Message::SetEmail("alice@example.org".to_owned(), true),
            &mut out,
        );

        match only(&out) {
            RoomsCmd::SetEmailNotifications { email, enabled, .. } => {
                assert_eq!(email, "alice@example.org");
                assert!(*enabled);
            }
            other => panic!("expected SetEmailNotifications, got {other:?}"),
        }
        assert_eq!(
            shown(&state).email_addresses,
            ["alice@example.org".to_owned()]
        );
    }

    #[test]
    fn notifications_requests_threepids_on_open() {
        let mut state = State::new();
        let mut out = Vec::new();

        state.load(&mut out);

        let request = threepids_request(&out);
        assert!(matches!(state.emails, Emails::Loading(pending) if pending == request));
    }

    #[test]
    fn notifications_lists_threepid_emails() {
        let mut state = State::new();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = threepids_request(&out);

        out.clear();
        state.on_event(
            &Event::Session(SessionEvt::Threepids {
                request,
                threepids: vec![email("alice@example.org"), email("alice@work.example")],
            }),
            &mut out,
        );

        assert!(matches!(
            &state.emails,
            Emails::Loaded(addresses)
                if addresses == &["alice@example.org".to_owned(), "alice@work.example".to_owned()]
        ));
        assert!(out.is_empty());
    }

    #[test]
    fn notifications_ignores_msisdn() {
        let mut state = State::new();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = threepids_request(&out);
        let phone = Threepid {
            medium: ThreepidMedium::Msisdn,
            address: "33612345678".to_owned(),
        };

        state.on_event(
            &Event::Session(SessionEvt::Threepids {
                request,
                threepids: vec![phone, email("alice@example.org")],
            }),
            &mut out,
        );

        assert!(matches!(
            &state.emails,
            Emails::Loaded(addresses) if addresses == &["alice@example.org".to_owned()]
        ));
    }

    #[test]
    fn threepids_error_keeps_section_without_email() {
        let mut state = State::new();
        let mut out = Vec::new();
        state.load(&mut out);
        let threepids = threepids_request(&out);
        out.clear();

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(threepids),
                kind: ErrorKind::Network,
            },
            &mut out,
        );

        assert!(matches!(state.emails, Emails::Failed));
        assert!(matches!(state.status, Status::Loading { .. }));
        assert!(out.is_empty());
    }

    #[test]
    fn remove_unknown_keyword_sends_nothing() {
        let mut state = loaded_state();
        let mut out = Vec::new();

        state.update(Message::RemoveKeyword("nope".to_owned()), &mut out);

        assert!(out.is_empty());
        assert!(state.pending.is_empty());
        assert_eq!(shown(&state).keywords.len(), 2);
    }

    #[test]
    fn mute_default_choosing_sends_only_changes() {
        let mut state = loaded_state();
        if let Status::Loaded(settings) = &mut state.status {
            settings.direct_messages = NotifyMode::Mute;
        }
        let mut out = Vec::new();

        state.update(
            Message::SetDefault(ChatCategory::DirectMessages, NotifyMode::Mute),
            &mut out,
        );
        assert!(out.is_empty());

        state.update(
            Message::SetDefault(ChatCategory::DirectMessages, NotifyMode::AllMessages),
            &mut out,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(shown(&state).direct_messages, NotifyMode::AllMessages);
    }
}
