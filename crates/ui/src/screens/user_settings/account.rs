//! User settings tab "Account" (F2b): the user ID, the profile (display name, picture), the email
//! addresses, the password, and the deactivation of the account.
//!
//! The profile and the third-party IDs are read once per open. Each change goes out with its
//! request, kept in `pending` until its answer; an answer the tab does not wait for is ignored.
//! The passwords are [`Password`]s, so their `Debug` never prints them.

use std::collections::HashMap;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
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
mod requests;
mod view;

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
mod tests;
