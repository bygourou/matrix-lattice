//! The Account tab's views: the tab itself (`State::view`), the user ID, the profile, the email and
//! phone lists, the add-email form, the password form and the deactivation. Each reads the state.

use iced::widget::{column, row};

use super::*;

impl State {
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
                let changed = self.name_draft != saved && !self.name_draft.trim().is_empty();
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
