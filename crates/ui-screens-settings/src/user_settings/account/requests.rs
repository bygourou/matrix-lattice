//! The Account tab's requests: the reads on open and after a change, the changes (name, email,
//! password, deactivation) and the answers that fail. Each request is queued on the outbox and its
//! id kept in `pending`.

use super::*;

impl State {
    /// Queues the read of the profile.
    pub(super) fn fetch_profile(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.profile = Load::Loading(request);
        outbox.push(Command::Session(SessionCmd::GetOwnProfile { request }));
    }

    /// Queues the read of the third-party IDs.
    pub(super) fn fetch_threepids(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.threepids = Load::Loading(request);
        outbox.push(Command::Session(SessionCmd::GetThreepids { request }));
    }

    /// Queues the read of the third-party IDs after a change, keeping the list shown.
    pub(super) fn reload_threepids(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.threepids_reload = Some(request);
        outbox.push(Command::Session(SessionCmd::GetThreepids { request }));
    }

    /// Reads again what failed to load, and the list after a change that could not be read back.
    pub(super) fn retry(&mut self, outbox: &mut Vec<Command>) {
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
    pub(super) fn is_busy(&self, action: &Action) -> bool {
        self.pending.values().any(|pending| pending == action)
    }

    /// Whether the display name waits for its answer.
    pub(super) fn name_busy(&self) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Action::SetName(_)))
    }

    /// Whether the removal of this address or phone number waits for its answer.
    pub(super) fn is_removing(&self, threepid: &Threepid) -> bool {
        self.pending.values().any(
            |pending| matches!(pending, Action::RemoveThreepid(removed) if removed == threepid),
        )
    }

    /// The address or phone number at this row of the list; `None` for an unknown row.
    pub(super) fn threepid_at(&self, index: usize) -> Option<&Threepid> {
        match &self.threepids {
            Load::Loaded(rows) => rows.get(index).map(|row| &row.threepid),
            _ => None,
        }
    }

    /// Queues `make`'s command under a new request, which `action` waits for.
    pub(super) fn send(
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
    /// the profile is read, when the field still shows the saved name, or when it is blank (Element
    /// requires a display name, so the saved one is kept).
    pub(super) fn save_name(&mut self, outbox: &mut Vec<Command>) {
        let Load::Loaded(profile) = &self.profile else {
            return;
        };
        if self.name_busy()
            || self.name_draft.trim().is_empty()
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
    pub(super) fn add_email(&mut self, outbox: &mut Vec<Command>) {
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
    pub(super) fn confirm_email(&mut self, outbox: &mut Vec<Command>) {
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
    pub(super) fn remove_threepid(&mut self, index: usize, outbox: &mut Vec<Command>) {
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
    pub(super) fn change_password(&mut self, outbox: &mut Vec<Command>) {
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
    pub(super) fn deactivate_account(&mut self, outbox: &mut Vec<Command>) {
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
    pub(super) fn on_error(&mut self, request: RequestId, kind: &ErrorKind) {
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
}
