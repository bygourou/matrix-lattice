//! User settings tab "Account" (F2b): the user ID, the profile (display name, picture), the email
//! addresses, the password, and the deactivation of the account.
//!
//! The profile and the third-party IDs are read once per open. Each change goes out with its
//! request, kept in `pending` until its answer; an answer the tab does not wait for is ignored.
//! The passwords are [`Password`]s, so their `Debug` never prints them.

use std::collections::HashMap;

use iced::alignment::Vertical;
use iced::widget::{column, row, text};
use iced::{Element, Length};
use lattice_core::api::session::{
    AvatarImage, EmailValidation, Password, Threepid, ThreepidMedium,
};
use lattice_core::api::{
    Command, ErrorKind, Event, MxcUri, RequestId, SessionCmd, SessionEvt, UserId,
};

use super::{Intent, heading, line, loading};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::copy_button::copy_button;
use crate::widgets::error_text::error_text;
use crate::widgets::text_field::text_field;

/// Side of the profile picture, in logical pixels (Element's 88 px; the avatar sizes stop at 96).
const PROFILE_AVATAR_SIZE: f32 = 88.0;

/// Tab state.
#[derive(Debug, Default)]
pub struct State {
    /// The profile, read on open.
    profile: Load<Profile>,
    /// The display name being typed (the saved one once the profile is read).
    name_draft: String,
    /// The last save of the display name failed.
    name_failed: bool,
    /// The last change of the picture failed, or the picked file could not be used.
    avatar_failed: bool,
    /// The third-party IDs, read on open.
    threepids: Load<Vec<Row>>,
    /// The read sent after a change of the IDs, while it is in flight.
    threepids_reload: Option<RequestId>,
    /// The read after a change failed: the list shown is the one before the change.
    threepids_refresh_failed: bool,
    /// The address or phone number waiting for its removal to be confirmed.
    remove_asked: Option<Threepid>,
    /// The last removal failed, for an address or for a phone number.
    remove_failed: Option<ThreepidMedium>,
    /// Adding an email address.
    email: EmailForm,
    /// Changing the password.
    password: PasswordForm,
    /// The deactivation, while its confirm step is shown.
    deactivate: Option<Deactivate>,
    /// The changes the core has not answered yet, by request.
    pending: HashMap<RequestId, Action>,
}

/// The state of a read from the core.
#[derive(Debug, Default)]
enum Load<T> {
    /// Not sent yet.
    #[default]
    Idle,
    /// Waiting for the answer to this request.
    Loading(RequestId),
    /// The answer.
    Loaded(T),
    /// The read failed.
    Failed,
}

impl<T> Load<T> {
    /// Whether this read waits for `request`.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self, Load::Loading(pending) if *pending == request)
    }
}

/// Our profile, as the core read it.
#[derive(Debug, Clone)]
struct Profile {
    /// The saved display name, `None` when unset.
    display_name: Option<String>,
    /// Whether a picture is set.
    has_avatar: bool,
    /// The picture's address, `None` when unset.
    avatar: Option<MxcUri>,
}

/// A third-party ID of the list, with the text shown for it.
#[derive(Debug, Clone)]
struct Row {
    threepid: Threepid,
    /// The address, or the phone number with its `+`.
    label: String,
}

/// The rows of the list, with their text.
fn rows(threepids: &[Threepid]) -> Vec<Row> {
    threepids
        .iter()
        .map(|threepid| Row {
            label: match threepid.medium {
                ThreepidMedium::Email => threepid.address.clone(),
                ThreepidMedium::Msisdn => format!("+{}", threepid.address),
            },
            threepid: threepid.clone(),
        })
        .collect()
}

/// Why a password-checked change failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// The password was refused.
    Wrong,
    /// Anything else.
    Other,
}

/// A change waiting for its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    /// The display name sent.
    SetName(String),
    SetAvatar,
    AddEmail,
    ConfirmEmail,
    RemoveThreepid(Threepid),
    ChangePassword,
    Deactivate,
}

/// The form to add an email address: the address, then the password once its link was sent.
#[derive(Debug)]
struct EmailForm {
    /// The address being typed.
    draft: String,
    /// The typed address is not a valid email address.
    invalid: bool,
    /// Sending the link failed.
    add_failed: bool,
    /// The link was sent; the address is added once it is confirmed.
    validation: Option<EmailValidation>,
    /// The account password, for the confirmation.
    password: Password,
    /// The confirmation failed.
    confirm_failure: Option<Failure>,
}

impl Default for EmailForm {
    fn default() -> Self {
        Self {
            draft: String::new(),
            invalid: false,
            add_failed: false,
            validation: None,
            password: blank(),
            confirm_failure: None,
        }
    }
}

/// The form to change the password.
#[derive(Debug)]
struct PasswordForm {
    current: Password,
    new: Password,
    repeat: Password,
    /// The new password and its repeat differ: nothing was sent.
    mismatch: bool,
    /// The last change failed.
    failure: Option<Failure>,
    /// The last change succeeded.
    changed: bool,
}

impl Default for PasswordForm {
    fn default() -> Self {
        Self {
            current: blank(),
            new: blank(),
            repeat: blank(),
            mismatch: false,
            failure: None,
            changed: false,
        }
    }
}

/// The confirm step of the deactivation.
#[derive(Debug)]
struct Deactivate {
    password: Password,
    /// Also ask the server to forget the messages we sent.
    erase: bool,
    /// The deactivation failed.
    failure: Option<Failure>,
}

impl Default for Deactivate {
    fn default() -> Self {
        Self {
            password: blank(),
            erase: false,
            failure: None,
        }
    }
}

/// An empty password.
fn blank() -> Password {
    Password(String::new())
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Copy this text (the user ID) to the clipboard. Handled by the screen.
    Copy(String),
    /// Picks a new picture. Handled by the screen.
    PickAvatar,
    /// Reads again what failed to load.
    Retry,
    /// The display name field changed.
    NameDraft(String),
    /// Saves the display name in the field.
    SaveName,
    /// Removes the picture.
    RemoveAvatar,
    /// The email address field changed.
    EmailDraft(String),
    /// Sends the validation link to the address in the field.
    AddEmail,
    /// The password field of the confirmation changed.
    EmailPassword(Password),
    /// Adds the address once its link was clicked.
    ConfirmEmail,
    /// Drops the address being added.
    CancelValidation,
    /// Asks to confirm the removal of the address or phone number at this row of the list.
    AskRemove(usize),
    /// Keeps the address or phone number.
    CancelRemove,
    /// Removes the address or phone number at this row of the list.
    Remove(usize),
    /// The current password field changed.
    CurrentPassword(Password),
    /// The new password field changed.
    NewPassword(Password),
    /// The repeat of the new password changed.
    RepeatPassword(Password),
    /// Changes the password.
    ChangePassword,
    /// Opens the deactivation confirm step.
    AskDeactivate,
    /// Closes the deactivation confirm step.
    CancelDeactivate,
    /// The password field of the deactivation changed.
    DeactivatePassword(Password),
    /// Sets whether the messages sent are erased on deactivation.
    DeactivateErase(bool),
    /// Deactivates the account.
    Deactivate,
}

impl State {
    /// Queues the reads of the tab: the profile and the third-party IDs.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        self.fetch_profile(outbox);
        self.fetch_threepids(outbox);
    }

    /// Applies a core event: the answers to the reads and the changes, and their errors.
    pub fn on_event(&mut self, event: &Event, outbox: &mut Vec<Command>) {
        match event {
            Event::Session(SessionEvt::OwnProfile {
                request,
                display_name,
                avatar,
            }) => {
                let loading = self.profile.is_loading(*request);
                let saved = self.pending.remove(request);
                if loading || saved.is_some() {
                    let name = display_name.clone().unwrap_or_default();
                    match saved {
                        Some(Action::SetName(sent)) => {
                            self.name_failed = false;
                            // The user may have typed on since: only the name still shown is replaced.
                            if self.name_draft == sent {
                                self.name_draft = name.clone();
                            }
                        }
                        Some(Action::SetAvatar) => self.avatar_failed = false,
                        _ => {}
                    }
                    if loading {
                        self.name_draft = name;
                    }
                    self.profile = Load::Loaded(Profile {
                        display_name: display_name.clone(),
                        has_avatar: avatar.is_some(),
                        avatar: avatar.clone(),
                    });
                }
            }
            Event::Session(SessionEvt::Threepids { request, threepids }) => {
                if self.threepids.is_loading(*request) {
                    self.threepids = Load::Loaded(rows(threepids));
                } else if self.threepids_reload == Some(*request) {
                    self.threepids_reload = None;
                    self.threepids_refresh_failed = false;
                    self.threepids = Load::Loaded(rows(threepids));
                }
            }
            Event::Session(SessionEvt::EmailValidationSent {
                request,
                validation,
            }) => {
                if self.pending.remove(request) == Some(Action::AddEmail) {
                    self.email.add_failed = false;
                    self.email.validation = Some(validation.clone());
                    self.email.password = blank();
                    self.email.confirm_failure = None;
                }
            }
            Event::Session(SessionEvt::AccountDone { request }) => {
                match self.pending.remove(request) {
                    Some(Action::ConfirmEmail) => {
                        self.email = EmailForm::default();
                        self.reload_threepids(outbox);
                    }
                    Some(Action::RemoveThreepid(_)) => {
                        self.remove_failed = None;
                        self.reload_threepids(outbox);
                    }
                    Some(Action::ChangePassword) => {
                        self.password = PasswordForm {
                            changed: true,
                            ..PasswordForm::default()
                        };
                    }
                    _ => {}
                }
            }
            // The account is gone: the screen closes with the session.
            Event::Session(SessionEvt::LoggedOut {
                request: Some(request),
            }) => {
                self.pending.remove(request);
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => self.on_error(*request, kind),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `outbox`. Returns the request to the screen when
    /// the message needs the app (the clipboard, the file picker).
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) -> Option<Intent> {
        match message {
            Message::Copy(text) => return Some(Intent::Copy(text)),
            Message::PickAvatar => return Some(Intent::PickOwnAvatar),
            Message::Retry => self.retry(outbox),
            Message::NameDraft(draft) => self.name_draft = draft,
            Message::SaveName => self.save_name(outbox),
            Message::RemoveAvatar => {
                if !self.is_busy(&Action::SetAvatar) {
                    self.avatar_failed = false;
                    self.send(Action::SetAvatar, outbox, |request| {
                        SessionCmd::SetOwnAvatar {
                            request,
                            image: None,
                        }
                    });
                }
            }
            Message::EmailDraft(draft) => {
                self.email.draft = draft;
                self.email.invalid = false;
            }
            Message::AddEmail => self.add_email(outbox),
            Message::EmailPassword(password) => self.email.password = password,
            Message::ConfirmEmail => self.confirm_email(outbox),
            Message::CancelValidation => self.email = EmailForm::default(),
            Message::AskRemove(index) => self.remove_asked = self.threepid_at(index).cloned(),
            Message::CancelRemove => self.remove_asked = None,
            Message::Remove(index) => self.remove_threepid(index, outbox),
            Message::CurrentPassword(password) => {
                self.password.current = password;
                self.password.mismatch = false;
            }
            Message::NewPassword(password) => {
                self.password.new = password;
                self.password.mismatch = false;
            }
            Message::RepeatPassword(password) => {
                self.password.repeat = password;
                self.password.mismatch = false;
            }
            Message::ChangePassword => self.change_password(outbox),
            Message::AskDeactivate => self.deactivate = Some(Deactivate::default()),
            Message::CancelDeactivate => self.deactivate = None,
            Message::DeactivatePassword(password) => {
                if let Some(form) = self.deactivate.as_mut() {
                    form.password = password;
                }
            }
            Message::DeactivateErase(erase) => {
                if let Some(form) = self.deactivate.as_mut() {
                    form.erase = erase;
                }
            }
            Message::Deactivate => self.deactivate_account(outbox),
        }
        None
    }

    /// Shows the picture chosen for the avatar, as its MIME type and bytes; `None` when the file
    /// could not be used. Queues the upload.
    pub fn set_avatar(&mut self, picked: Option<(String, Vec<u8>)>, outbox: &mut Vec<Command>) {
        if self.is_busy(&Action::SetAvatar) {
            return;
        }
        let Some((mime, data)) = picked else {
            self.avatar_failed = true;
            return;
        };
        self.avatar_failed = false;
        self.send(Action::SetAvatar, outbox, move |request| {
            SessionCmd::SetOwnAvatar {
                request,
                image: Some(AvatarImage { mime, data }),
            }
        });
    }

    /// Renders the tab for `own_user` (`None` while it is not known).
    pub fn view(&self, own_user: Option<&UserId>) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(&tokens, t!("w6-user-settings-account-title")),
            user_id_row(&tokens, own_user),
            self.profile_view(&tokens, own_user),
            self.emails_view(&tokens),
        ];
        items.extend(self.phones_view(&tokens));
        items.push(self.password_view(&tokens));
        items.push(self.deactivate_view(&tokens));
        column(items)
            .spacing(tokens.space.x4)
            .width(Length::Fill)
            .into()
    }

    /// Queues the read of the profile.
    fn fetch_profile(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.profile = Load::Loading(request);
        outbox.push(Command::Session(SessionCmd::GetOwnProfile { request }));
    }

    /// Queues the read of the third-party IDs.
    fn fetch_threepids(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.threepids = Load::Loading(request);
        outbox.push(Command::Session(SessionCmd::GetThreepids { request }));
    }

    /// Queues the read of the third-party IDs after a change, keeping the list shown.
    fn reload_threepids(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.threepids_reload = Some(request);
        outbox.push(Command::Session(SessionCmd::GetThreepids { request }));
    }

    /// Reads again what failed to load, and the list after a change that could not be read back.
    fn retry(&mut self, outbox: &mut Vec<Command>) {
        if matches!(self.profile, Load::Failed) {
            self.fetch_profile(outbox);
        }
        if matches!(self.threepids, Load::Failed) {
            self.fetch_threepids(outbox);
        } else if self.threepids_refresh_failed && self.threepids_reload.is_none() {
            self.threepids_refresh_failed = false;
            self.reload_threepids(outbox);
        }
    }

    /// Whether a change without a payload (picture, address, password, deactivation) waits for
    /// its answer.
    fn is_busy(&self, action: &Action) -> bool {
        self.pending.values().any(|pending| pending == action)
    }

    /// Whether the display name waits for its answer.
    fn name_busy(&self) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Action::SetName(_)))
    }

    /// Whether the removal of this address or phone number waits for its answer.
    fn is_removing(&self, threepid: &Threepid) -> bool {
        self.pending.values().any(
            |pending| matches!(pending, Action::RemoveThreepid(removed) if removed == threepid),
        )
    }

    /// The address or phone number at this row of the list; `None` for an unknown row.
    fn threepid_at(&self, index: usize) -> Option<&Threepid> {
        match &self.threepids {
            Load::Loaded(rows) => rows.get(index).map(|row| &row.threepid),
            _ => None,
        }
    }

    /// Queues `make`'s command under a new request, which `action` waits for.
    fn send(
        &mut self,
        action: Action,
        outbox: &mut Vec<Command>,
        make: impl FnOnce(RequestId) -> SessionCmd,
    ) {
        let request = RequestId::next();
        self.pending.insert(request, action);
        outbox.push(Command::Session(make(request)));
    }

    /// Saves the display name in the field, as typed (the core trims it). Nothing is sent before
    /// the profile is read, or when the field still shows the saved name.
    fn save_name(&mut self, outbox: &mut Vec<Command>) {
        let Load::Loaded(profile) = &self.profile else {
            return;
        };
        if self.name_busy()
            || self.name_draft == profile.display_name.as_deref().unwrap_or_default()
        {
            return;
        }
        self.name_failed = false;
        let name = self.name_draft.clone();
        self.send(Action::SetName(name.clone()), outbox, move |request| {
            SessionCmd::SetDisplayName { request, name }
        });
    }

    /// Sends the validation link to the address in the field, when it looks like an address.
    fn add_email(&mut self, outbox: &mut Vec<Command>) {
        if self.is_busy(&Action::AddEmail) {
            return;
        }
        let email = self.email.draft.trim().to_owned();
        if !is_email(&email) {
            self.email.invalid = true;
            return;
        }
        self.email.invalid = false;
        self.email.add_failed = false;
        self.send(Action::AddEmail, outbox, move |request| {
            SessionCmd::AddEmail { request, email }
        });
    }

    /// Adds the address of the sent link, with the account password.
    fn confirm_email(&mut self, outbox: &mut Vec<Command>) {
        if self.is_busy(&Action::ConfirmEmail) || self.email.password.0.is_empty() {
            return;
        }
        let Some(validation) = self.email.validation.clone() else {
            return;
        };
        self.email.confirm_failure = None;
        let password = self.email.password.clone();
        self.send(Action::ConfirmEmail, outbox, move |request| {
            SessionCmd::ConfirmEmail {
                request,
                validation,
                password,
            }
        });
    }

    /// Removes an address or a phone number, once its removal was confirmed.
    fn remove_threepid(&mut self, index: usize, outbox: &mut Vec<Command>) {
        let Some(threepid) = self.threepid_at(index).cloned() else {
            return;
        };
        if self.is_removing(&threepid) {
            return;
        }
        self.remove_asked = None;
        self.remove_failed = None;
        let action = Action::RemoveThreepid(threepid.clone());
        self.send(action, outbox, move |request| SessionCmd::RemoveThreepid {
            request,
            threepid,
        });
    }

    /// Changes the password, when the new one is typed twice the same and the fields are filled.
    fn change_password(&mut self, outbox: &mut Vec<Command>) {
        if self.is_busy(&Action::ChangePassword) {
            return;
        }
        self.password.changed = false;
        if self.password.current.0.is_empty()
            || self.password.new.0.is_empty()
            || self.password.repeat.0.is_empty()
        {
            return;
        }
        if self.password.new != self.password.repeat {
            self.password.mismatch = true;
            return;
        }
        self.password.failure = None;
        let current = self.password.current.clone();
        let new = self.password.new.clone();
        self.send(Action::ChangePassword, outbox, move |request| {
            SessionCmd::ChangePassword {
                request,
                current,
                new,
            }
        });
    }

    /// Deactivates the account, once the confirm step has its password.
    fn deactivate_account(&mut self, outbox: &mut Vec<Command>) {
        if self.is_busy(&Action::Deactivate) {
            return;
        }
        let Some(form) = self.deactivate.as_mut() else {
            return;
        };
        if form.password.0.is_empty() {
            return;
        }
        form.failure = None;
        let password = form.password.clone();
        let erase = form.erase;
        self.send(Action::Deactivate, outbox, move |request| {
            SessionCmd::DeactivateAccount {
                request,
                password,
                erase,
            }
        });
    }

    /// Applies the error of a request: a read failed, or a change was refused.
    fn on_error(&mut self, request: RequestId, kind: &ErrorKind) {
        let failure = if matches!(kind, ErrorKind::Auth) {
            Failure::Wrong
        } else {
            Failure::Other
        };
        if self.profile.is_loading(request) {
            self.profile = Load::Failed;
            return;
        }
        if self.threepids.is_loading(request) {
            self.threepids = Load::Failed;
            return;
        }
        if self.threepids_reload == Some(request) {
            self.threepids_reload = None;
            self.threepids_refresh_failed = true;
            return;
        }
        let Some(action) = self.pending.remove(&request) else {
            return;
        };
        match action {
            Action::SetName(_) => self.name_failed = true,
            Action::SetAvatar => self.avatar_failed = true,
            Action::AddEmail => self.email.add_failed = true,
            Action::ConfirmEmail => self.email.confirm_failure = Some(failure),
            Action::RemoveThreepid(threepid) => self.remove_failed = Some(threepid.medium),
            Action::ChangePassword => self.password.failure = Some(failure),
            Action::Deactivate => {
                if let Some(form) = self.deactivate.as_mut() {
                    form.failure = Some(failure);
                }
            }
        }
    }

    /// The profile section: the picture, the display name, the picture buttons.
    fn profile_view(&self, tokens: &Tokens, own_user: Option<&UserId>) -> Element<'_, Message> {
        let mut items: Vec<Element<'_, Message>> =
            vec![heading(tokens, t!("w11-account-profile-title"))];
        match &self.profile {
            Load::Idle | Load::Loading(_) => items.push(loading_line(tokens)),
            Load::Failed => items.push(failed_line(tokens)),
            Load::Loaded(profile) => {
                let busy_name = self.name_busy();
                let busy_avatar = self.is_busy(&Action::SetAvatar);
                let id = own_user.map_or("", UserId::as_str);
                items.push(
                    Avatar::new(id, profile.display_name.as_deref())
                        .mxc(profile.avatar.as_ref())
                        .size(PROFILE_AVATAR_SIZE)
                        .view(),
                );
                items.push(
                    text_field(
                        Some(&t!("w11-account-name-label")),
                        &self.name_draft,
                        &t!("w11-account-name-placeholder"),
                        Message::NameDraft,
                    )
                    .on_submit(Message::SaveName)
                    .into(),
                );
                let saved = profile.display_name.clone().unwrap_or_default();
                let changed = self.name_draft != saved;
                let save_label = if busy_name {
                    t!("w11-account-saving")
                } else {
                    t!("w11-account-name-save")
                };
                items.push(
                    button::primary(
                        &save_label,
                        (changed && !busy_name).then_some(Message::SaveName),
                    )
                    .into(),
                );
                if self.name_failed {
                    items.push(alert_line(t!("w11-account-name-failed")));
                }
                let mut pictures: Vec<Element<'_, Message>> = vec![
                    button::secondary(
                        &t!("w11-account-avatar-change"),
                        (!busy_avatar).then_some(Message::PickAvatar),
                    )
                    .into(),
                ];
                if profile.has_avatar {
                    pictures.push(
                        button::secondary(
                            &t!("w11-account-avatar-remove"),
                            (!busy_avatar).then_some(Message::RemoveAvatar),
                        )
                        .into(),
                    );
                }
                items.push(row(pictures).spacing(tokens.space.x2).into());
                if self.avatar_failed {
                    items.push(alert_line(t!("w11-account-avatar-failed")));
                }
            }
        }
        column(items).spacing(tokens.space.x2).into()
    }

    /// The email section: the addresses with their removal, and the form to add one.
    fn emails_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let mut items: Vec<Element<'_, Message>> =
            vec![heading(tokens, t!("w11-account-emails-title"))];
        match &self.threepids {
            Load::Idle | Load::Loading(_) => items.push(loading_line(tokens)),
            Load::Failed => items.push(failed_line(tokens)),
            Load::Loaded(rows) => {
                let mut addresses = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row.threepid.medium == ThreepidMedium::Email)
                    .peekable();
                if addresses.peek().is_none() {
                    items.push(line(
                        tokens,
                        tokens.colors.text_secondary,
                        t!("w11-account-emails-none"),
                    ));
                }
                for (index, row) in addresses {
                    items.push(self.threepid_view(tokens, index, row));
                }
                if self.threepids_refresh_failed {
                    items.push(
                        column![
                            alert_line(t!("w11-account-emails-refresh-failed")),
                            button::secondary(&t!("w11-account-retry"), Some(Message::Retry)),
                        ]
                        .spacing(tokens.space.x2)
                        .into(),
                    );
                }
                if self.remove_failed == Some(ThreepidMedium::Email) {
                    items.push(alert_line(t!("w11-account-email-remove-failed")));
                }
                items.push(self.add_email_view(tokens));
            }
        }
        column(items).spacing(tokens.space.x2).into()
    }

    /// The phone numbers section, after the email section, when the account has any. Each
    /// number has the same removal as an address.
    fn phones_view(&self, tokens: &Tokens) -> Option<Element<'_, Message>> {
        let Load::Loaded(rows) = &self.threepids else {
            return None;
        };
        let phones: Vec<(usize, &Row)> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.threepid.medium == ThreepidMedium::Msisdn)
            .collect();
        if phones.is_empty() {
            return None;
        }
        let mut items: Vec<Element<'_, Message>> =
            vec![heading(tokens, t!("w11-account-phones-title"))];
        for (index, row) in phones {
            items.push(self.threepid_view(tokens, index, row));
        }
        if self.remove_failed == Some(ThreepidMedium::Msisdn) {
            items.push(alert_line(t!("w11-account-phone-remove-failed")));
        }
        Some(column(items).spacing(tokens.space.x2).into())
    }

    /// One row of the list, with its removal: a button, then the confirm step, then the wait.
    /// Addresses and phone numbers are removed the same way.
    fn threepid_view(&self, tokens: &Tokens, index: usize, row: &Row) -> Element<'_, Message> {
        let mut items: Vec<Element<'_, Message>> =
            vec![line(tokens, tokens.colors.text_primary, row.label.clone())];
        if self.is_removing(&row.threepid) {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-account-email-removing"),
            ));
        } else if self.remove_asked.as_ref() == Some(&row.threepid) {
            items.push(line(
                tokens,
                tokens.colors.text_primary,
                t!("w11-account-email-remove-ask", address = row.label.as_str()),
            ));
            items.push(
                row![
                    button::destructive_primary(
                        &t!("w11-account-email-remove"),
                        Some(Message::Remove(index)),
                    ),
                    button::secondary(&t!("w11-account-cancel"), Some(Message::CancelRemove)),
                ]
                .spacing(tokens.space.x2)
                .into(),
            );
        } else {
            items.push(
                button::secondary(
                    &t!("w11-account-email-remove"),
                    Some(Message::AskRemove(index)),
                )
                .into(),
            );
        }
        column(items).spacing(tokens.space.x2).into()
    }

    /// The form to add an address: the address field, or, once the link is sent, the password
    /// that confirms it.
    fn add_email_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let mut items: Vec<Element<'_, Message>> = Vec::new();
        if let Some(validation) = &self.email.validation {
            let busy = self.is_busy(&Action::ConfirmEmail);
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!(
                    "w11-account-email-sent",
                    address = validation.email.as_str()
                ),
            ));
            items.push(
                text_field(
                    Some(&t!("w11-account-email-password-label")),
                    self.email.password.0.as_str(),
                    "",
                    |value| Message::EmailPassword(Password(value)),
                )
                .secure()
                .on_submit(Message::ConfirmEmail)
                .into(),
            );
            let ready = !busy && !self.email.password.0.is_empty();
            items.push(
                row![
                    button::primary(
                        &t!("w11-account-email-confirm"),
                        ready.then_some(Message::ConfirmEmail),
                    ),
                    button::secondary(&t!("w11-account-cancel"), Some(Message::CancelValidation),),
                ]
                .spacing(tokens.space.x2)
                .into(),
            );
            match self.email.confirm_failure {
                Some(Failure::Wrong) => {
                    items.push(alert_line(t!("w11-account-password-wrong")));
                }
                Some(Failure::Other) => {
                    items.push(alert_line(t!("w11-account-email-confirm-failed")));
                }
                None => {}
            }
        } else {
            let busy = self.is_busy(&Action::AddEmail);
            let mut field = text_field(
                Some(&t!("w11-account-email-add-label")),
                &self.email.draft,
                &t!("w11-account-email-placeholder"),
                Message::EmailDraft,
            )
            .on_submit(Message::AddEmail);
            if self.email.invalid {
                field = field.error(&t!("w11-account-email-invalid"));
            }
            items.push(field.into());
            items.push(
                button::primary(
                    &if busy {
                        t!("w11-account-saving")
                    } else {
                        t!("w11-account-email-add")
                    },
                    (!busy).then_some(Message::AddEmail),
                )
                .into(),
            );
            if self.email.add_failed {
                items.push(alert_line(t!("w11-account-email-add-failed")));
            }
        }
        column(items).spacing(tokens.space.x2).into()
    }

    /// The password section: the three fields, the change, and its outcome.
    fn password_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let form = &self.password;
        let busy = self.is_busy(&Action::ChangePassword);
        let ready =
            !form.current.0.is_empty() && !form.new.0.is_empty() && !form.repeat.0.is_empty();
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(tokens, t!("w11-account-password-title")),
            text_field(
                Some(&t!("w11-account-password-current")),
                form.current.0.as_str(),
                "",
                |value| Message::CurrentPassword(Password(value)),
            )
            .secure()
            .into(),
            text_field(
                Some(&t!("w11-account-password-new")),
                form.new.0.as_str(),
                "",
                |value| Message::NewPassword(Password(value)),
            )
            .secure()
            .into(),
            text_field(
                Some(&t!("w11-account-password-repeat")),
                form.repeat.0.as_str(),
                "",
                |value| Message::RepeatPassword(Password(value)),
            )
            .secure()
            .on_submit(Message::ChangePassword)
            .into(),
            button::primary(
                &if busy {
                    t!("w11-account-saving")
                } else {
                    t!("w11-account-password-change")
                },
                (ready && !busy).then_some(Message::ChangePassword),
            )
            .into(),
        ];
        if form.mismatch {
            items.push(alert_line(t!("w11-account-password-mismatch")));
        }
        match form.failure {
            Some(Failure::Wrong) => items.push(alert_line(t!("w11-account-password-wrong"))),
            Some(Failure::Other) => items.push(alert_line(t!("w11-account-password-failed"))),
            None => {}
        }
        if form.changed {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-account-password-changed"),
            ));
        }
        column(items).spacing(tokens.space.x2).into()
    }

    /// The deactivation: a button, then its confirm step (password and erase choice).
    fn deactivate_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(tokens, t!("w11-account-deactivate-title")),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-account-deactivate-text"),
            ),
        ];
        match &self.deactivate {
            None => items.push(
                button::destructive_secondary(
                    &t!("w11-account-deactivate-start"),
                    Some(Message::AskDeactivate),
                )
                .into(),
            ),
            Some(form) => {
                let busy = self.is_busy(&Action::Deactivate);
                let ready = !busy && !form.password.0.is_empty();
                items.push(
                    text_field(
                        Some(&t!("w11-account-deactivate-password-label")),
                        form.password.0.as_str(),
                        "",
                        |value| Message::DeactivatePassword(Password(value)),
                    )
                    .secure()
                    .on_submit(Message::Deactivate)
                    .into(),
                );
                items.push(checkbox(
                    t!("w11-account-deactivate-erase"),
                    form.erase,
                    Some(Message::DeactivateErase),
                ));
                items.push(
                    row![
                        button::destructive_primary(
                            &t!("w11-account-deactivate-confirm"),
                            ready.then_some(Message::Deactivate),
                        ),
                        button::secondary(
                            &t!("w11-account-cancel"),
                            Some(Message::CancelDeactivate),
                        ),
                    ]
                    .spacing(tokens.space.x2)
                    .into(),
                );
                match form.failure {
                    Some(Failure::Wrong) => {
                        items.push(alert_line(t!("w11-account-password-wrong")));
                    }
                    Some(Failure::Other) => {
                        items.push(alert_line(t!("w11-account-deactivate-failed")));
                    }
                    None => {}
                }
            }
        }
        column(items).spacing(tokens.space.x2).into()
    }
}

/// The user ID, with a button that copies it. Without a user ID, a dash and no copy button.
fn user_id_row(tokens: &Tokens, own_user: Option<&UserId>) -> Element<'static, Message> {
    let id = match own_user {
        Some(user) => user.as_str().to_owned(),
        None => t!("w6-user-settings-no-user"),
    };
    let copy: Option<Element<'static, Message>> =
        own_user.map(|user| copy_button(user.as_str().to_owned()));
    let mut value = row![
        text(id)
            .size(tokens.font.size_root)
            .color(tokens.colors.text_primary)
            .width(Length::Fill),
    ]
    .spacing(tokens.space.x2)
    .align_y(Vertical::Center);
    if let Some(copy) = copy {
        value = value.push(copy);
    }
    column![
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w6-user-settings-account-user-id"),
        ),
        value,
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// The line shown while a read is in flight.
fn loading_line(tokens: &Tokens) -> Element<'static, Message> {
    loading(tokens, t!("w11-account-loading"))
}

/// The line shown when a read failed, with the button that reads again.
fn failed_line(tokens: &Tokens) -> Element<'static, Message> {
    column![
        alert_line(t!("w11-account-load-failed")),
        button::secondary(&t!("w11-account-retry"), Some(Message::Retry)),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// A line of error text.
fn alert_line(content: String) -> Element<'static, Message> {
    error_text(content)
}

/// Whether `address` looks like an email address: a local part, an `@`, and a domain of at least
/// two non-empty labels, with no spaces.
fn is_email(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !address.chars().any(char::is_whitespace)
        && !domain.contains('@')
        && domain.contains('.')
        && domain.split('.').all(|label| !label.is_empty())
}

#[cfg(test)]
mod tests {
    use lattice_core::api::Area;

    use super::*;

    fn email(address: &str) -> Threepid {
        Threepid {
            medium: ThreepidMedium::Email,
            address: address.to_owned(),
        }
    }

    fn secret(value: &str) -> Password {
        Password(value.to_owned())
    }

    /// The session commands in `outbox`.
    fn session_cmds(outbox: Vec<Command>) -> Vec<SessionCmd> {
        outbox
            .into_iter()
            .filter_map(|command| match command {
                Command::Session(cmd) => Some(cmd),
                _ => None,
            })
            .collect()
    }

    /// The one session command in `outbox`.
    fn only(outbox: Vec<Command>) -> SessionCmd {
        let mut cmds = session_cmds(outbox);
        assert_eq!(cmds.len(), 1, "{cmds:?}");
        cmds.remove(0)
    }

    /// The request of a command of this tab.
    fn request_of(cmd: &SessionCmd) -> RequestId {
        match cmd {
            SessionCmd::GetOwnProfile { request }
            | SessionCmd::GetThreepids { request }
            | SessionCmd::SetDisplayName { request, .. }
            | SessionCmd::SetOwnAvatar { request, .. }
            | SessionCmd::AddEmail { request, .. }
            | SessionCmd::ConfirmEmail { request, .. }
            | SessionCmd::RemoveThreepid { request, .. }
            | SessionCmd::ChangePassword { request, .. }
            | SessionCmd::DeactivateAccount { request, .. } => *request,
            other => panic!("no request in {other:?}"),
        }
    }

    /// A state with the profile and the third-party IDs loaded (and the reads taken).
    fn loaded() -> (State, Vec<Command>) {
        let mut state = State::default();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let answers: Vec<Event> = session_cmds(std::mem::take(&mut outbox))
            .iter()
            .map(|cmd| match cmd {
                SessionCmd::GetOwnProfile { request } => Event::Session(SessionEvt::OwnProfile {
                    request: *request,
                    display_name: Some("Alice".to_owned()),
                    avatar: None,
                }),
                other => Event::Session(SessionEvt::Threepids {
                    request: request_of(other),
                    threepids: vec![email("alice@example.org")],
                }),
            })
            .collect();
        for event in &answers {
            state.on_event(event, &mut outbox);
        }
        (state, outbox)
    }

    #[test]
    fn load_reads_profile_and_threepids_once() {
        let mut state = State::default();
        let mut outbox = Vec::new();

        state.load(&mut outbox);

        let cmds = session_cmds(outbox);
        assert_eq!(cmds.len(), 2, "{cmds:?}");
        assert!(
            cmds.iter()
                .any(|cmd| matches!(cmd, SessionCmd::GetOwnProfile { .. }))
        );
        assert!(
            cmds.iter()
                .any(|cmd| matches!(cmd, SessionCmd::GetThreepids { .. }))
        );
    }

    #[test]
    fn answers_fill_the_tab() {
        let (state, _) = loaded();

        assert_eq!(state.name_draft, "Alice");
        assert!(matches!(state.profile, Load::Loaded(_)));
        assert!(matches!(&state.threepids, Load::Loaded(list) if list.len() == 1));
    }

    #[test]
    fn failed_read_retries_only_that_read() {
        let mut state = State::default();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let request = request_of(&session_cmds(std::mem::take(&mut outbox))[0]);
        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Network,
            },
            &mut outbox,
        );
        assert!(matches!(state.profile, Load::Failed));

        let _ = state.update(Message::Retry, &mut outbox);

        let cmds = session_cmds(outbox);
        assert_eq!(cmds.len(), 1, "{cmds:?}");
        assert!(matches!(cmds[0], SessionCmd::GetOwnProfile { .. }));
    }

    #[test]
    fn late_answers_are_ignored() {
        let (mut state, _) = loaded();
        let before = format!("{state:?}");

        state.on_event(
            &Event::Session(SessionEvt::OwnProfile {
                request: RequestId::next(),
                display_name: Some("Mallory".to_owned()),
                avatar: None,
            }),
            &mut Vec::new(),
        );

        assert_eq!(format!("{state:?}"), before);
    }

    #[test]
    fn save_name_sends_the_draft() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::NameDraft("Alice B".to_owned()), &mut outbox);

        let _ = state.update(Message::SaveName, &mut outbox);

        match only(outbox) {
            SessionCmd::SetDisplayName { name, .. } => assert_eq!(name, "Alice B"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn save_name_failure_is_shown() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::NameDraft("Bob".to_owned()), &mut outbox);
        let _ = state.update(Message::SaveName, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Network,
            },
            &mut outbox,
        );

        assert!(state.name_failed);
        assert_eq!(state.name_draft, "Bob");
    }

    #[test]
    fn invalid_address_is_refused_without_a_command() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::EmailDraft("alice@".to_owned()), &mut outbox);

        let _ = state.update(Message::AddEmail, &mut outbox);

        assert!(outbox.is_empty());
        assert!(state.email.invalid);
    }

    #[test]
    fn address_is_added_once_its_link_is_confirmed() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(
            Message::EmailDraft(" bob@example.org ".to_owned()),
            &mut outbox,
        );
        let _ = state.update(Message::AddEmail, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));
        let validation = EmailValidation {
            email: "bob@example.org".to_owned(),
            client_secret: "secret".to_owned(),
            sid: "sid".to_owned(),
        };
        state.on_event(
            &Event::Session(SessionEvt::EmailValidationSent {
                request,
                validation: validation.clone(),
            }),
            &mut outbox,
        );
        assert!(state.email.validation.is_some());

        let _ = state.update(Message::EmailPassword(secret("pw")), &mut outbox);
        let _ = state.update(Message::ConfirmEmail, &mut outbox);

        match only(std::mem::take(&mut outbox)) {
            SessionCmd::ConfirmEmail {
                validation: sent,
                password,
                ..
            } => {
                assert_eq!(sent, validation);
                assert_eq!(password, secret("pw"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn confirmed_address_reloads_the_list() {
        let (mut state, _) = loaded();
        state.email.validation = Some(EmailValidation {
            email: "bob@example.org".to_owned(),
            client_secret: "secret".to_owned(),
            sid: "sid".to_owned(),
        });
        let mut outbox = Vec::new();
        let _ = state.update(Message::EmailPassword(secret("pw")), &mut outbox);
        let _ = state.update(Message::ConfirmEmail, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Session(SessionEvt::AccountDone { request }),
            &mut outbox,
        );

        let reload = request_of(&only(std::mem::take(&mut outbox)));
        assert_eq!(state.threepids_reload, Some(reload));
        assert!(state.email.validation.is_none());
        assert!(state.email.password.0.is_empty());
    }

    #[test]
    fn removal_waits_for_the_confirm_step() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();

        let _ = state.update(Message::AskRemove(0), &mut outbox);
        assert!(outbox.is_empty());
        assert!(state.remove_asked.is_some());

        let _ = state.update(Message::Remove(0), &mut outbox);
        match only(outbox) {
            SessionCmd::RemoveThreepid { threepid, .. } => {
                assert_eq!(threepid, email("alice@example.org"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn password_mismatch_sends_nothing() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::CurrentPassword(secret("old")), &mut outbox);
        let _ = state.update(Message::NewPassword(secret("new1")), &mut outbox);
        let _ = state.update(Message::RepeatPassword(secret("new2")), &mut outbox);

        let _ = state.update(Message::ChangePassword, &mut outbox);

        assert!(outbox.is_empty());
        assert!(state.password.mismatch);
    }

    #[test]
    fn wrong_password_keeps_the_fields() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::CurrentPassword(secret("old")), &mut outbox);
        let _ = state.update(Message::NewPassword(secret("new")), &mut outbox);
        let _ = state.update(Message::RepeatPassword(secret("new")), &mut outbox);
        let _ = state.update(Message::ChangePassword, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Auth,
            },
            &mut outbox,
        );

        assert_eq!(state.password.failure, Some(Failure::Wrong));
        assert_eq!(state.password.current, secret("old"));
    }

    #[test]
    fn password_change_clears_the_fields() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::CurrentPassword(secret("old")), &mut outbox);
        let _ = state.update(Message::NewPassword(secret("new")), &mut outbox);
        let _ = state.update(Message::RepeatPassword(secret("new")), &mut outbox);
        let _ = state.update(Message::ChangePassword, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Session(SessionEvt::AccountDone { request }),
            &mut outbox,
        );

        assert!(state.password.current.0.is_empty());
        assert!(state.password.new.0.is_empty());
        assert!(state.password.repeat.0.is_empty());
        assert!(state.password.changed);
    }

    #[test]
    fn deactivation_needs_the_confirm_step() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();

        let _ = state.update(Message::AskDeactivate, &mut outbox);
        assert!(outbox.is_empty());
        assert!(state.deactivate.is_some());

        let _ = state.update(Message::DeactivatePassword(secret("pw")), &mut outbox);
        let _ = state.update(Message::DeactivateErase(true), &mut outbox);
        let _ = state.update(Message::Deactivate, &mut outbox);

        match only(outbox) {
            SessionCmd::DeactivateAccount {
                password, erase, ..
            } => {
                assert_eq!(password, secret("pw"));
                assert!(erase);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A validation of an address, as the core sends it once the link is out.
    fn sent_validation() -> EmailValidation {
        EmailValidation {
            email: "bob@example.org".to_owned(),
            client_secret: "secret".to_owned(),
            sid: "sid".to_owned(),
        }
    }

    #[test]
    fn confirm_email_auth_shows_incorrect_other_shows_generic() {
        let (mut state, _) = loaded();
        state.email.validation = Some(sent_validation());
        let mut outbox = Vec::new();
        let _ = state.update(Message::EmailPassword(secret("pw")), &mut outbox);
        let _ = state.update(Message::ConfirmEmail, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Auth,
            },
            &mut outbox,
        );
        assert_eq!(state.email.confirm_failure, Some(Failure::Wrong));

        let _ = state.update(Message::ConfirmEmail, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));
        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Network,
            },
            &mut outbox,
        );
        assert_eq!(state.email.confirm_failure, Some(Failure::Other));
    }

    #[test]
    fn deactivate_wrong_password_shows_incorrect() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::AskDeactivate, &mut outbox);
        let _ = state.update(Message::DeactivatePassword(secret("pw")), &mut outbox);
        let _ = state.update(Message::Deactivate, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Auth,
            },
            &mut outbox,
        );

        assert_eq!(
            state.deactivate.as_ref().and_then(|form| form.failure),
            Some(Failure::Wrong)
        );
    }

    #[test]
    fn deactivate_empty_password_sends_nothing() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::AskDeactivate, &mut outbox);

        let _ = state.update(Message::Deactivate, &mut outbox);

        assert!(outbox.is_empty());
        assert!(state.deactivate.is_some());
    }

    #[test]
    fn retry_failed_threepids_rereads() {
        let mut state = State::default();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let cmds = session_cmds(std::mem::take(&mut outbox));
        let request = cmds
            .iter()
            .find(|cmd| matches!(cmd, SessionCmd::GetThreepids { .. }))
            .map(request_of)
            .unwrap_or_else(|| panic!("no read of the IDs in {cmds:?}"));
        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Network,
            },
            &mut outbox,
        );
        assert!(matches!(state.threepids, Load::Failed));

        let _ = state.update(Message::Retry, &mut outbox);

        let cmds = session_cmds(outbox);
        assert_eq!(cmds.len(), 1, "{cmds:?}");
        assert!(matches!(cmds[0], SessionCmd::GetThreepids { .. }));
    }

    #[test]
    fn avatar_remove_failure_shows_error() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::RemoveAvatar, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Network,
            },
            &mut outbox,
        );

        assert!(state.avatar_failed);
    }

    /// A state whose only third-party ID is this phone number.
    fn with_phone() -> State {
        let (mut state, _) = loaded();
        state.threepids = Load::Loaded(rows(&[Threepid {
            medium: ThreepidMedium::Msisdn,
            address: "33612345678".to_owned(),
        }]));
        state
    }

    #[test]
    fn phone_removal_is_asked_then_sent() {
        let mut state = with_phone();
        let mut outbox = Vec::new();

        let _ = state.update(Message::AskRemove(0), &mut outbox);
        assert!(outbox.is_empty());
        assert!(state.remove_asked.is_some());

        let _ = state.update(Message::Remove(0), &mut outbox);
        match only(outbox) {
            SessionCmd::RemoveThreepid { threepid, .. } => {
                assert_eq!(threepid.medium, ThreepidMedium::Msisdn);
                assert_eq!(threepid.address, "33612345678");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn phone_removal_failure_is_shown_with_the_phones() {
        let mut state = with_phone();
        let mut outbox = Vec::new();
        let _ = state.update(Message::AskRemove(0), &mut outbox);
        let _ = state.update(Message::Remove(0), &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Network,
            },
            &mut outbox,
        );

        assert_eq!(state.remove_failed, Some(ThreepidMedium::Msisdn));
    }

    #[test]
    fn email_removal_failure_is_not_a_phone_failure() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::AskRemove(0), &mut outbox);
        let _ = state.update(Message::Remove(0), &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Network,
            },
            &mut outbox,
        );

        assert_eq!(state.remove_failed, Some(ThreepidMedium::Email));
    }

    #[test]
    fn save_name_answer_keeps_newer_draft() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::NameDraft("Bob".to_owned()), &mut outbox);
        let _ = state.update(Message::SaveName, &mut outbox);
        let request = request_of(&only(std::mem::take(&mut outbox)));
        let _ = state.update(Message::NameDraft("Bobby".to_owned()), &mut outbox);

        state.on_event(
            &Event::Session(SessionEvt::OwnProfile {
                request,
                display_name: Some("Bob".to_owned()),
                avatar: None,
            }),
            &mut outbox,
        );

        assert_eq!(state.name_draft, "Bobby");
    }

    #[test]
    fn save_name_is_refused_when_unchanged() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();

        let _ = state.update(Message::SaveName, &mut outbox);

        assert!(outbox.is_empty());
    }

    #[test]
    fn threepids_reload_failure_keeps_list() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::AskRemove(0), &mut outbox);
        let _ = state.update(Message::Remove(0), &mut outbox);
        let removal = request_of(&only(std::mem::take(&mut outbox)));
        state.on_event(
            &Event::Session(SessionEvt::AccountDone { request: removal }),
            &mut outbox,
        );
        let reload = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Error {
                area: Area::Session,
                request: Some(reload),
                kind: ErrorKind::Network,
            },
            &mut outbox,
        );

        assert!(state.threepids_refresh_failed);
        assert!(matches!(&state.threepids, Load::Loaded(list) if list.len() == 1));

        let _ = state.update(Message::Retry, &mut outbox);

        let cmds = session_cmds(outbox);
        assert_eq!(cmds.len(), 1, "{cmds:?}");
        assert!(matches!(cmds[0], SessionCmd::GetThreepids { .. }));
        assert!(!state.threepids_refresh_failed);
    }

    #[test]
    fn picture_is_uploaded_and_removed() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();

        state.set_avatar(Some(("image/png".to_owned(), vec![1, 2])), &mut outbox);
        let upload = only(std::mem::take(&mut outbox));
        match &upload {
            SessionCmd::SetOwnAvatar {
                image: Some(image), ..
            } => {
                assert_eq!(image.mime, "image/png");
                assert_eq!(image.data, vec![1, 2]);
            }
            other => panic!("unexpected {other:?}"),
        }
        // The core answers the upload with the profile; the removal waits for that answer.
        state.on_event(
            &Event::Session(SessionEvt::OwnProfile {
                request: request_of(&upload),
                display_name: Some("Alice".to_owned()),
                avatar: None,
            }),
            &mut outbox,
        );

        let _ = state.update(Message::RemoveAvatar, &mut outbox);
        assert!(matches!(
            only(outbox),
            SessionCmd::SetOwnAvatar { image: None, .. }
        ));
    }

    #[test]
    fn new_picture_from_the_core_is_the_one_shown() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        state.set_avatar(Some(("a.png".to_owned(), vec![1, 2])), &mut outbox);
        let upload = request_of(&only(std::mem::take(&mut outbox)));

        state.on_event(
            &Event::Session(SessionEvt::OwnProfile {
                request: upload,
                display_name: Some("Alice".to_owned()),
                avatar: Some(MxcUri::from("mxc://example.org/new")),
            }),
            &mut outbox,
        );

        match &state.profile {
            Load::Loaded(profile) => {
                assert_eq!(profile.avatar, Some(MxcUri::from("mxc://example.org/new")));
                assert!(profile.has_avatar);
            }
            other => panic!("profile not loaded: {other:?}"),
        }
    }

    #[test]
    fn unusable_picture_is_reported_without_a_command() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();

        state.set_avatar(None, &mut outbox);

        assert!(outbox.is_empty());
        assert!(state.avatar_failed);
    }

    #[test]
    fn copy_is_an_intent() {
        let mut state = State::default();

        let intent = state.update(
            Message::Copy("@alice:lattice.test".to_owned()),
            &mut Vec::new(),
        );

        assert_eq!(intent, Some(Intent::Copy("@alice:lattice.test".to_owned())));
    }

    #[test]
    fn a_change_waits_for_its_answer() {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();

        let _ = state.update(Message::AddEmail, &mut outbox);
        let _ = state.update(
            Message::EmailDraft("bob@example.org".to_owned()),
            &mut outbox,
        );
        let _ = state.update(Message::AddEmail, &mut outbox);
        let _ = state.update(Message::AddEmail, &mut outbox);

        assert_eq!(session_cmds(outbox).len(), 1);
    }

    #[test]
    fn passwords_are_hidden_in_debug_output() {
        let mut state = State::default();
        let mut outbox = Vec::new();
        let _ = state.update(Message::CurrentPassword(secret("hunter2")), &mut outbox);

        assert!(!format!("{:?}", Message::CurrentPassword(secret("hunter2"))).contains("hunter2"));
        assert!(!format!("{:?}", Message::EmailPassword(secret("hunter2"))).contains("hunter2"));
        assert!(!format!("{state:?}").contains("hunter2"));
    }

    #[test]
    fn addresses_are_checked() {
        assert!(is_email("alice@example.org"));
        assert!(is_email("a@b.c"));
        assert!(!is_email("alice@"));
        assert!(!is_email("@example.org"));
        assert!(!is_email("alice example.org"));
        assert!(!is_email("alice@example"));
        assert!(!is_email("alice@example."));
        assert!(!is_email("alice@@example.org"));
        assert!(!is_email("alice"));
    }
}
