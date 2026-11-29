//! User settings tab "Sessions" (F7b): our devices, the current one and the others. Each other
//! device can be checked, renamed, and signed out with the account password. On an OIDC account
//! the devices are managed by the provider: the tab only offers a button to its sessions page.
//!
//! The list is read each time the tab is entered. Each change goes out with its request, kept
//! until its answer; an answer the tab does not wait for is ignored. The password is a
//! [`Password`], so its `Debug` never prints it. Linking a new device by QR code is in
//! [`qr_link`](super::qr_link): an open link is cancelled when the tab or the dialog is left.

use std::collections::HashSet;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, row};
use iced::{Element, Length};
use lattice_core::api::crypto::DeviceVerification;
use lattice_core::api::session::{OwnDevice, OwnDevices, Password};
use lattice_core::api::{Command, DeviceId, ErrorKind, Event, RequestId, SessionCmd, SessionEvt};

use super::qr_link::{self, CheckCode, Grant};
use super::{Intent, heading, line};
use crate::screens::verification::Entry;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::error_text::error_text;
use crate::widgets::text_field::text_field;
use crate::widgets::time::{self, ClockFormat};

/// Tab state.
#[derive(Debug, Default)]
pub struct State {
    /// Where the read of the devices stands.
    status: Status,
    /// The other devices checked for a sign-out.
    selected: HashSet<DeviceId>,
    /// The sign-out form, while it is shown.
    sign_out: Option<SignOut>,
    /// The sign-out waiting for its answer.
    sign_out_request: Option<RequestId>,
    /// The device being renamed, while its form is shown.
    rename: Option<Rename>,
    /// The rename waiting for its answer.
    rename_request: Option<RequestId>,
    /// The Link new device flow, while it is open.
    link: Option<Grant>,
}

/// The state of the read of the devices.
#[derive(Debug, Default)]
enum Status {
    /// Not read yet.
    #[default]
    Idle,
    /// Waiting for the answer to `request`.
    Loading(RequestId),
    /// Our devices, the current one included.
    Loaded(OwnDevices),
    /// The read failed.
    Failed,
}

/// The sign-out form: the password, then the outcome of the last try.
#[derive(Debug)]
struct SignOut {
    password: Password,
    failure: Option<Failure>,
}

/// Why a password-checked sign-out failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// The password was refused.
    Wrong,
    /// Anything else.
    Other,
}

/// The rename form of one device.
#[derive(Debug)]
struct Rename {
    device: DeviceId,
    /// The name being typed.
    draft: String,
    /// The last rename failed.
    failed: bool,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Reads the devices again (after a failed read).
    Retry,
    /// Checks or unchecks another device for the sign-out.
    Toggle(DeviceId, bool),
    /// Checks only this other device and shows the sign-out form.
    RemoveOne(DeviceId),
    /// Shows the sign-out form for the checked devices.
    AskSignOut,
    /// Checks every other device and shows the sign-out form.
    SignOutAll,
    /// The password typed in the sign-out form.
    SignOutPassword(Password),
    /// Signs out the checked devices with the typed password.
    ConfirmSignOut,
    /// Hides the sign-out form.
    CancelSignOut,
    /// Shows the rename form of a device.
    StartRename(DeviceId),
    /// The name typed in the rename form.
    RenameDraft(String),
    /// Renames the device with the typed name.
    SaveRename,
    /// Hides the rename form.
    CancelRename,
    /// Opens the sessions page of the account provider (OIDC accounts).
    Manage,
    /// Starts linking a new device: this device shows a QR code for it to scan.
    StartLink,
    /// The check code typed by the user, shown by the new device.
    LinkCheckCode(CheckCode),
    /// Sends the check code typed.
    SubmitLinkCode,
    /// Opens the approval page of the new device's sign-in in the browser.
    OpenLinkApproval,
    /// The approval page is open and the sign-in is approved: the link goes on.
    LinkApproved,
    /// Cancels the link.
    CancelLink,
    /// Closes the link once it is done or has failed.
    CloseLink,
    /// Starts verifying the device of the row: the flow opens over the dialog (the Verify button
    /// of an unverified device). On the current device it verifies this session instead.
    Verify(DeviceId),
}

impl State {
    /// Queues the read of the devices. The selection, the forms and the requests in flight are
    /// dropped: a reopened tab starts from the list the core reads.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.status = Status::Loading(request);
        self.selected.clear();
        self.sign_out = None;
        self.sign_out_request = None;
        self.rename = None;
        self.rename_request = None;
        outbox.push(Command::Session(SessionCmd::GetDevices { request }));
    }

    /// Applies a core event: the list, the answers to the sign-out and the rename, and the steps of
    /// the link. A step or an answer the tab does not wait for is ignored.
    pub fn on_event(&mut self, event: &Event, outbox: &mut Vec<Command>) {
        match event {
            Event::Session(SessionEvt::Devices { request, devices }) if self.expects(*request) => {
                self.status = Status::Loaded(devices.clone());
                self.selected.clear();
                if self.sign_out_request == Some(*request) {
                    self.sign_out_request = None;
                    self.sign_out = None;
                }
                if self.rename_request == Some(*request) {
                    self.rename_request = None;
                    self.rename = None;
                }
            }
            Event::Session(SessionEvt::QrGrantProgress { request, progress }) => {
                if let Some(grant) = self.link_for(*request) {
                    grant.progress(progress.clone(), outbox);
                }
            }
            Event::Session(SessionEvt::QrGrantDone { request }) => {
                if let Some(grant) = self.link_for(*request) {
                    grant.done();
                }
            }
            Event::Session(SessionEvt::LoginCancelled { request }) => {
                let answered = self
                    .link
                    .as_ref()
                    .is_some_and(|grant| grant.is(*request) && !grant.finished());
                if answered {
                    self.link = None;
                }
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => self.on_error(*request, kind),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `outbox`. Returns what the tab asks the dialog to
    /// do: the verification flow opens over it.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) -> Option<Intent> {
        match message {
            Message::Verify(device) => {
                return Some(Intent::OpenVerification(self.verify_entry(device)));
            }
            Message::Retry => self.load(outbox),
            Message::Toggle(device, on) => self.toggle(device, on),
            Message::RemoveOne(device) => self.remove_one(device),
            Message::AskSignOut => self.ask_sign_out(),
            Message::SignOutAll => self.sign_out_all(),
            Message::SignOutPassword(password) => {
                if let Some(form) = self.sign_out.as_mut() {
                    form.password = password;
                }
            }
            Message::ConfirmSignOut => self.confirm_sign_out(outbox),
            Message::CancelSignOut => self.sign_out = None,
            Message::StartRename(device) => self.start_rename(device),
            Message::RenameDraft(draft) => {
                if let Some(rename) = self.rename.as_mut() {
                    rename.draft = draft;
                    rename.failed = false;
                }
            }
            Message::SaveRename => self.save_rename(outbox),
            Message::CancelRename => self.rename = None,
            Message::Manage => self.manage(outbox),
            Message::StartLink => self.start_link(outbox),
            Message::LinkCheckCode(code) => {
                if let Some(grant) = self.link.as_mut() {
                    grant.check_code_changed(code.0);
                }
            }
            Message::SubmitLinkCode => {
                if let Some(grant) = self.link.as_mut() {
                    grant.submit_code(outbox);
                }
            }
            Message::OpenLinkApproval => {
                if let Some(grant) = self.link.as_mut() {
                    grant.open_approval(outbox);
                }
            }
            Message::LinkApproved => {
                if let Some(grant) = self.link.as_mut() {
                    grant.approved(outbox);
                }
            }
            Message::CancelLink => {
                if let Some(grant) = self.link.as_mut() {
                    grant.cancel(outbox);
                }
            }
            Message::CloseLink => {
                if self.link.as_ref().is_some_and(Grant::finished) {
                    self.link = None;
                }
            }
        }
        None
    }

    /// Leaves the tab, or the dialog: an open link is cancelled, once, and forgotten. The new
    /// device is then not linked.
    pub fn leave(&mut self, outbox: &mut Vec<Command>) {
        if let Some(grant) = self.link.as_mut() {
            grant.cancel(outbox);
        }
        self.link = None;
    }

    /// Renders the tab.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(&tokens, t!("w11-sessions-title")),
            line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-explain"),
            ),
        ];
        items.push(self.link_view(&tokens));
        match &self.status {
            Status::Idle | Status::Loading(_) => items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-loading"),
            )),
            Status::Failed => {
                items.push(error_text(t!("w11-sessions-load-failed")));
                items.push(
                    button::secondary(&t!("w11-sessions-retry"), Some(Message::Retry)).into(),
                );
            }
            Status::Loaded(devices) => items.extend(self.loaded_view(devices, &tokens)),
        }
        column(items)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }

    /// The list: the current device, then the other ones, with the actions on them.
    fn loaded_view<'a>(
        &'a self,
        devices: &'a OwnDevices,
        tokens: &Tokens,
    ) -> Vec<Element<'a, Message>> {
        let editable = devices.manage_url.is_none();
        let mut items: Vec<Element<'a, Message>> = Vec::new();
        if !editable {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-manage-explain"),
            ));
            items.push(button::secondary(&t!("w11-sessions-manage"), Some(Message::Manage)).into());
        }
        items.push(heading(tokens, t!("w11-sessions-current-title")));
        match devices
            .devices
            .iter()
            .find(|device| device.id == devices.current)
        {
            Some(device) => items.push(self.device_row(device, true, editable, tokens)),
            None => items.push(line(
                tokens,
                tokens.colors.text_primary,
                t!("w11-sessions-id", id = devices.current.as_str()),
            )),
        }
        items.push(heading(tokens, t!("w11-sessions-other-title")));
        let others: Vec<&'a OwnDevice> = devices
            .devices
            .iter()
            .filter(|device| device.id != devices.current)
            .collect();
        if others.is_empty() {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-no-sessions"),
            ));
        } else {
            if editable {
                items.push(self.sign_out_actions(others.len(), tokens));
            }
            for device in others {
                items.push(self.device_row(device, false, editable, tokens));
            }
        }
        if let Some(form) = self.sign_out.as_ref().filter(|_| editable) {
            items.push(self.sign_out_form(form, tokens));
        }
        items
    }

    /// The buttons that open the sign-out form: for the checked devices, and for all the others.
    fn sign_out_actions<'a>(&'a self, others: usize, tokens: &Tokens) -> Element<'a, Message> {
        let busy = self.sign_out_request.is_some();
        let mut buttons: Vec<Element<'a, Message>> = Vec::new();
        if !self.selected.is_empty() {
            buttons.push(
                button::destructive_secondary(
                    &t!(
                        "w11-sessions-sign-out-selected",
                        count = self.selected.len()
                    ),
                    (!busy).then_some(Message::AskSignOut),
                )
                .into(),
            );
        }
        buttons.push(
            button::destructive_secondary(
                &t!("w11-sessions-sign-out-all", count = others),
                (!busy).then_some(Message::SignOutAll),
            )
            .into(),
        );
        row(buttons).spacing(tokens.space.x2).into()
    }

    /// The sign-out form: the password, the confirm and cancel buttons, and the outcome of the
    /// last try.
    fn sign_out_form<'a>(&'a self, form: &'a SignOut, tokens: &Tokens) -> Element<'a, Message> {
        let busy = self.sign_out_request.is_some();
        let ready = !form.password.0.is_empty() && !busy;
        let mut items: Vec<Element<'a, Message>> = vec![
            heading(tokens, t!("w11-sessions-sign-out-title")),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-sign-out-explain"),
            ),
            text_field(
                Some(&t!("w11-sessions-password")),
                form.password.0.as_str(),
                "",
                |value| Message::SignOutPassword(Password(value)),
            )
            .secure()
            .into(),
            row![
                button::destructive_primary(
                    &if busy {
                        t!("w11-sessions-sign-out-busy")
                    } else {
                        t!("w11-sessions-sign-out-confirm")
                    },
                    ready.then_some(Message::ConfirmSignOut),
                ),
                button::secondary(
                    &t!("w11-sessions-sign-out-cancel"),
                    Some(Message::CancelSignOut),
                ),
            ]
            .spacing(tokens.space.x2)
            .into(),
        ];
        match form.failure {
            Some(Failure::Wrong) => items.push(error_text(t!("w11-sessions-wrong-password"))),
            Some(Failure::Other) => items.push(error_text(t!("w11-sessions-sign-out-failed"))),
            None => {}
        }
        column(items).spacing(tokens.space.x2).into()
    }

    /// One device: the name (a checkbox on the other devices when editable), its ID, its last
    /// activity, its IP address, its verification, and the rename form when it is open.
    fn device_row<'a>(
        &'a self,
        device: &'a OwnDevice,
        current: bool,
        editable: bool,
        tokens: &Tokens,
    ) -> Element<'a, Message> {
        let name = device
            .name
            .clone()
            .unwrap_or_else(|| device.id.as_str().to_owned());
        let title: Element<'a, Message> = if editable && !current {
            let id = device.id.clone();
            checkbox(
                name,
                self.selected.contains(&device.id),
                Some(move |on: bool| Message::Toggle(id.clone(), on)),
            )
        } else {
            text(name)
                .size(tokens.font.size_root)
                .color(tokens.colors.text_primary)
                .width(Length::Fill)
                .wrapping(Wrapping::WordOrGlyph)
                .into()
        };
        // The name takes the space the buttons leave and wraps; the buttons keep their size.
        let mut head: Vec<Element<'a, Message>> = vec![container(title).width(Length::Fill).into()];
        if editable {
            let rename = self
                .rename_request
                .is_none()
                .then(|| Message::StartRename(device.id.clone()));
            head.push(button::secondary(&t!("w11-sessions-rename"), rename).into());
        }
        if offers_verify(device.verification) {
            let verify = Message::Verify(device.id.clone());
            head.push(button::secondary(&t!("w11-sessions-verify"), Some(verify)).into());
        }
        if editable && !current {
            let busy = self.sign_out_request.is_some();
            let remove = (!busy).then(|| Message::RemoveOne(device.id.clone()));
            head.push(button::destructive_secondary(&t!("w11-sessions-remove"), remove).into());
        }
        let mut items: Vec<Element<'a, Message>> = vec![
            row(head)
                .spacing(tokens.space.x2)
                .align_y(Vertical::Center)
                .into(),
        ];
        items.push(line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-sessions-id", id = device.id.as_str()),
        ));
        if let Some(ms) = device.last_seen_ms {
            let when =
                time::room_list_label(ms, time::now_ms(), &time::local_zone(), ClockFormat::H24);
            if !when.is_empty() {
                items.push(line(
                    tokens,
                    tokens.colors.text_secondary,
                    t!("w11-sessions-last-activity", time = when),
                ));
            }
        }
        if let Some(ip) = device.last_seen_ip.as_deref() {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-ip", ip = ip),
            ));
        }
        match device.verification {
            DeviceVerification::Verified => items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-verified"),
            )),
            DeviceVerification::Unverified => items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-unverified"),
            )),
            DeviceVerification::Unknown => {}
        }
        if let Some(rename) = self
            .rename
            .as_ref()
            .filter(|rename| editable && rename.device == device.id)
        {
            items.push(self.rename_form(rename, tokens));
        }
        column(items).spacing(tokens.space.x1).into()
    }

    /// The rename form of a device: the name, Save (off while the name is blank or the rename is
    /// in flight) and Cancel, and the outcome of the last try.
    fn rename_form<'a>(&'a self, rename: &'a Rename, tokens: &Tokens) -> Element<'a, Message> {
        let busy = self.rename_request.is_some();
        let ready = !rename.draft.trim().is_empty() && !busy;
        let mut items: Vec<Element<'a, Message>> = vec![
            text_field(
                Some(&t!("w11-sessions-rename-title")),
                rename.draft.as_str(),
                "",
                Message::RenameDraft,
            )
            .on_submit(Message::SaveRename)
            .into(),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-sessions-rename-caption"),
            ),
            row![
                button::primary(
                    &if busy {
                        t!("w11-sessions-rename-saving")
                    } else {
                        t!("w11-sessions-rename-save")
                    },
                    ready.then_some(Message::SaveRename),
                ),
                button::secondary(
                    &t!("w11-sessions-rename-cancel"),
                    Some(Message::CancelRename),
                ),
            ]
            .spacing(tokens.space.x2)
            .into(),
        ];
        if rename.failed {
            items.push(error_text(t!("w11-sessions-rename-failed")));
        }
        column(items).spacing(tokens.space.x2).into()
    }

    /// The loaded list, when there is one.
    fn loaded(&self) -> Option<&OwnDevices> {
        match &self.status {
            Status::Loaded(devices) => Some(devices),
            _ => None,
        }
    }

    /// Whether `request` is one the tab waits for: the read, the sign-out or the rename.
    fn expects(&self, request: RequestId) -> bool {
        matches!(self.status, Status::Loading(pending) if pending == request)
            || self.sign_out_request == Some(request)
            || self.rename_request == Some(request)
    }

    /// Checks or unchecks an other device. The current device and the OIDC lists cannot be
    /// checked.
    fn toggle(&mut self, device: DeviceId, on: bool) {
        let eligible = self.loaded().is_some_and(|devices| {
            devices.manage_url.is_none()
                && device != devices.current
                && devices.devices.iter().any(|known| known.id == device)
        });
        if !eligible {
            return;
        }
        if on {
            self.selected.insert(device);
        } else {
            self.selected.remove(&device);
        }
    }

    /// Checks only `device` and shows the sign-out form, unless it is not one of the other
    /// devices of an editable list.
    fn remove_one(&mut self, device: DeviceId) {
        if self.sign_out_request.is_some() {
            return;
        }
        let eligible = self.loaded().is_some_and(|devices| {
            devices.manage_url.is_none()
                && device != devices.current
                && devices.devices.iter().any(|known| known.id == device)
        });
        if !eligible {
            return;
        }
        self.selected = HashSet::from([device]);
        self.sign_out = None;
        self.open_sign_out();
    }

    /// Shows the sign-out form, when some other devices are checked.
    fn ask_sign_out(&mut self) {
        if self.selected.is_empty() || self.loaded().is_none() {
            return;
        }
        self.open_sign_out();
    }

    /// Checks every other device, then shows the sign-out form.
    fn sign_out_all(&mut self) {
        let Some(devices) = self.loaded() else {
            return;
        };
        if devices.manage_url.is_some() {
            return;
        }
        let others: HashSet<DeviceId> = devices
            .devices
            .iter()
            .filter(|device| device.id != devices.current)
            .map(|device| device.id.clone())
            .collect();
        if others.is_empty() {
            return;
        }
        self.selected = others;
        self.open_sign_out();
    }

    /// Shows the sign-out form with an empty password, unless it is shown already.
    fn open_sign_out(&mut self) {
        if self.sign_out.is_none() {
            self.sign_out = Some(SignOut {
                password: Password(String::new()),
                failure: None,
            });
        }
    }

    /// Signs out the checked devices with the typed password, when there is one and nothing is
    /// in flight.
    fn confirm_sign_out(&mut self, outbox: &mut Vec<Command>) {
        if self.sign_out_request.is_some() {
            return;
        }
        let Some(form) = self.sign_out.as_ref() else {
            return;
        };
        if form.password.0.is_empty() {
            return;
        }
        let password = form.password.clone();
        let Some(devices) = self.loaded() else {
            return;
        };
        let ids: Vec<DeviceId> = devices
            .devices
            .iter()
            .filter(|device| self.selected.contains(&device.id))
            .map(|device| device.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let request = RequestId::next();
        self.sign_out_request = Some(request);
        if let Some(form) = self.sign_out.as_mut() {
            form.failure = None;
        }
        outbox.push(Command::Session(SessionCmd::SignOutDevices {
            request,
            devices: ids,
            password,
        }));
    }

    /// Opens the rename form of a device, unless a rename is in flight or the list is the
    /// provider's.
    /// The verification entry for the device of a row: this session for the current device, the
    /// device itself for the others (named as the row shows it).
    fn verify_entry(&self, device: DeviceId) -> Entry {
        let known = match &self.status {
            Status::Loaded(devices) if device == devices.current => return Entry::VerifyDevice,
            Status::Loaded(devices) => devices.devices.iter().find(|own| own.id == device),
            _ => None,
        };
        let name = known
            .and_then(|own| own.name.clone())
            .unwrap_or_else(|| device.as_str().to_owned());
        Entry::VerifyOtherDevice { device, name }
    }

    fn start_rename(&mut self, device: DeviceId) {
        if self.rename_request.is_some() {
            return;
        }
        let Some(devices) = self.loaded() else {
            return;
        };
        if devices.manage_url.is_some() {
            return;
        }
        let Some(found) = devices.devices.iter().find(|known| known.id == device) else {
            return;
        };
        let draft = found.name.clone().unwrap_or_default();
        self.rename = Some(Rename {
            device,
            draft,
            failed: false,
        });
    }

    /// Sends the rename of the open form, with the name trimmed, when it is not blank.
    fn save_rename(&mut self, outbox: &mut Vec<Command>) {
        if self.rename_request.is_some() {
            return;
        }
        let Some(rename) = self.rename.as_mut() else {
            return;
        };
        let name = rename.draft.trim().to_owned();
        if name.is_empty() {
            return;
        }
        rename.failed = false;
        let device = rename.device.clone();
        let request = RequestId::next();
        self.rename_request = Some(request);
        outbox.push(Command::Session(SessionCmd::RenameDevice {
            request,
            device,
            name,
        }));
    }

    /// Asks the core to open the provider's sessions page, on OIDC accounts.
    fn manage(&self, outbox: &mut Vec<Command>) {
        let Some(url) = self.loaded().and_then(|devices| devices.manage_url.clone()) else {
            return;
        };
        outbox.push(Command::Session(SessionCmd::OpenUrl { url }));
    }

    /// Starts linking a new device: the core makes the QR code. One link at a time.
    fn start_link(&mut self, outbox: &mut Vec<Command>) {
        if self.link.is_some() {
            return;
        }
        let request = RequestId::next();
        outbox.push(Command::Session(SessionCmd::GrantQrGenerate { request }));
        self.link = Some(Grant::new(request));
    }

    /// The open link, when `request` is its request.
    fn link_for(&mut self, request: RequestId) -> Option<&mut Grant> {
        self.link.as_mut().filter(|grant| grant.is(request))
    }

    /// The Link new device part: the button that starts it, or the panel of the flow while it is
    /// open.
    fn link_view<'a>(&'a self, tokens: &Tokens) -> Element<'a, Message> {
        let Some(grant) = self.link.as_ref() else {
            let items: Vec<Element<'a, Message>> = vec![
                heading(tokens, t!("w11-sessions-link-start")),
                line(
                    tokens,
                    tokens.colors.text_secondary,
                    t!("w11-sessions-link-explain"),
                ),
                button::secondary(&t!("w11-sessions-link-button"), Some(Message::StartLink)).into(),
            ];
            return column(items)
                .spacing(tokens.space.x2)
                .width(Length::Fill)
                .into();
        };
        qr_link::view(grant, tokens)
    }

    /// The answer to a request that failed: the read fails the tab, a link step fails the link, a
    /// rename or a sign-out marks its form. A wrong password is kept apart from the other
    /// failures.
    fn on_error(&mut self, request: RequestId, kind: &ErrorKind) {
        if self.link.as_ref().is_some_and(|grant| grant.is(request)) {
            // An error ends the grant: the cancel is over too, so the link is simply closed.
            if self.link.as_ref().is_some_and(Grant::is_cancelling) {
                self.link = None;
            } else if let Some(grant) = self.link.as_mut() {
                grant.fail(kind);
            }
            return;
        }
        if matches!(self.status, Status::Loading(pending) if pending == request) {
            self.status = Status::Failed;
            return;
        }
        if self.rename_request == Some(request) {
            self.rename_request = None;
            if let Some(rename) = self.rename.as_mut() {
                rename.failed = true;
            }
            return;
        }
        if self.sign_out_request == Some(request) {
            self.sign_out_request = None;
            if let Some(form) = self.sign_out.as_mut() {
                form.failure = Some(if matches!(kind, ErrorKind::Auth) {
                    Failure::Wrong
                } else {
                    Failure::Other
                });
            }
        }
    }
}

/// Whether a device of this verification offers the Verify button: only an unverified one.
fn offers_verify(verification: DeviceVerification) -> bool {
    verification == DeviceVerification::Unverified
}

#[cfg(test)]
mod tests {
    use lattice_core::api::Area;
    use lattice_core::api::session::{QR_GRANT_NEEDS_CROSS_SIGNING, QrGrantProgress};

    use super::*;

    /// The current device of the test list.
    const CURRENT: &str = "CURRENT";

    /// The other devices of the test list.
    const BOB: &str = "BOB1";
    const CAROL: &str = "CAROL2";

    /// A device with `name`, of the given verification.
    fn own(id: &str, name: Option<&str>, verification: DeviceVerification) -> OwnDevice {
        OwnDevice {
            id: DeviceId::from(id),
            name: name.map(str::to_owned),
            last_seen_ip: None,
            last_seen_ms: None,
            verification,
        }
    }

    /// The list: the current device and two others, with `manage_url` for OIDC accounts.
    fn devices(manage_url: Option<&str>) -> OwnDevices {
        OwnDevices {
            current: DeviceId::from(CURRENT),
            devices: vec![
                own(
                    CURRENT,
                    Some("Alice's desktop"),
                    DeviceVerification::Verified,
                ),
                own(BOB, Some("Bob's laptop"), DeviceVerification::Unverified),
                own(CAROL, None, DeviceVerification::Unknown),
            ],
            manage_url: manage_url.map(str::to_owned),
        }
    }

    /// The request of the single command of `out`, which must be a read of the devices.
    fn get_request(out: &[Command]) -> RequestId {
        match out {
            [Command::Session(SessionCmd::GetDevices { request })] => *request,
            other => panic!("expected GetDevices, got {other:?}"),
        }
    }

    /// A tab whose list was read as `list`.
    fn listed_with(list: OwnDevices) -> State {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = get_request(&out);
        state.on_event(
            &Event::Session(SessionEvt::Devices {
                request,
                devices: list,
            }),
            &mut out,
        );
        state
    }

    /// A tab whose list was read as [`devices`] without OIDC.
    fn listed_state() -> State {
        listed_with(devices(None))
    }

    fn session_error(request: RequestId, kind: ErrorKind) -> Event {
        Event::Error {
            area: Area::Session,
            request: Some(request),
            kind,
        }
    }

    #[test]
    fn load_sends_get_devices() {
        let mut state = State::default();
        let mut out = Vec::new();

        state.load(&mut out);

        let request = get_request(&out);
        assert!(matches!(state.status, Status::Loading(pending) if pending == request));
    }

    #[test]
    fn devices_shown_after_answer() {
        let state = listed_state();

        let Status::Loaded(list) = &state.status else {
            panic!("the list is not loaded");
        };
        assert_eq!(list.devices.len(), 3);
        assert_eq!(list.current, DeviceId::from(CURRENT));
    }

    #[test]
    fn answer_clears_selection() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);
        state.update(Message::AskSignOut, &mut out);
        state.load(&mut out);
        let request = get_request(&out);

        state.on_event(
            &Event::Session(SessionEvt::Devices {
                request,
                devices: devices(None),
            }),
            &mut out,
        );

        assert!(state.selected.is_empty());
    }

    #[test]
    fn sign_out_sends_selected_ids_and_password() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);
        state.update(Message::AskSignOut, &mut out);
        state.update(
            Message::SignOutPassword(Password("hunter2".to_owned())),
            &mut out,
        );

        state.update(Message::ConfirmSignOut, &mut out);

        match out.as_slice() {
            [
                Command::Session(SessionCmd::SignOutDevices {
                    devices, password, ..
                }),
            ] => {
                assert_eq!(devices, &[DeviceId::from(BOB)]);
                assert_eq!(password, &Password("hunter2".to_owned()));
            }
            other => panic!("expected SignOutDevices, got {other:?}"),
        }
    }

    #[test]
    fn current_device_cannot_be_checked() {
        let mut state = listed_state();
        let mut out = Vec::new();

        state.update(Message::Toggle(DeviceId::from(CURRENT), true), &mut out);

        assert!(state.selected.is_empty());
    }

    #[test]
    fn sign_out_all_selects_all_others() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::SignOutAll, &mut out);
        state.update(
            Message::SignOutPassword(Password("hunter2".to_owned())),
            &mut out,
        );

        state.update(Message::ConfirmSignOut, &mut out);

        assert_eq!(
            state.selected,
            HashSet::from([DeviceId::from(BOB), DeviceId::from(CAROL)])
        );
        match out.as_slice() {
            [Command::Session(SessionCmd::SignOutDevices { devices, .. })] => {
                assert_eq!(devices, &[DeviceId::from(BOB), DeviceId::from(CAROL)]);
            }
            other => panic!("expected SignOutDevices, got {other:?}"),
        }
    }

    #[test]
    fn wrong_password_keeps_form_and_shows_error() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::SignOutAll, &mut out);
        state.update(
            Message::SignOutPassword(Password("nope".to_owned())),
            &mut out,
        );
        state.update(Message::ConfirmSignOut, &mut out);
        let request = match out.as_slice() {
            [Command::Session(SessionCmd::SignOutDevices { request, .. })] => *request,
            other => panic!("expected SignOutDevices, got {other:?}"),
        };
        out.clear();

        state.on_event(&session_error(request, ErrorKind::Auth), &mut out);

        let form = state.sign_out.as_ref().expect("the form stays open");
        assert_eq!(form.failure, Some(Failure::Wrong));
        assert_eq!(form.password, Password("nope".to_owned()));
        assert!(matches!(state.status, Status::Loaded(_)));
        assert!(state.sign_out_request.is_none());
    }

    #[test]
    fn other_sign_out_error_shows_generic_failure() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::SignOutAll, &mut out);
        state.update(
            Message::SignOutPassword(Password("pw".to_owned())),
            &mut out,
        );
        state.update(Message::ConfirmSignOut, &mut out);
        let request = match out.as_slice() {
            [Command::Session(SessionCmd::SignOutDevices { request, .. })] => *request,
            other => panic!("expected SignOutDevices, got {other:?}"),
        };

        state.on_event(&session_error(request, ErrorKind::Network), &mut out);

        let form = state.sign_out.as_ref().expect("the form stays open");
        assert_eq!(form.failure, Some(Failure::Other));
    }

    #[test]
    fn rename_sends_trimmed_name() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::StartRename(DeviceId::from(BOB)), &mut out);
        state.update(Message::RenameDraft("  Work laptop  ".to_owned()), &mut out);

        state.update(Message::SaveRename, &mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Session(SessionCmd::RenameDevice { device, name, .. })]
                if *device == DeviceId::from(BOB) && name == "Work laptop"
        ));
    }

    #[test]
    fn blank_rename_is_disabled() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::StartRename(DeviceId::from(BOB)), &mut out);
        state.update(Message::RenameDraft("   ".to_owned()), &mut out);

        state.update(Message::SaveRename, &mut out);

        assert!(out.is_empty());
        assert!(state.rename_request.is_none());
    }

    #[test]
    fn rename_error_marks_the_form() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::StartRename(DeviceId::from(BOB)), &mut out);
        state.update(Message::RenameDraft("Work".to_owned()), &mut out);
        state.update(Message::SaveRename, &mut out);
        let request = match out.as_slice() {
            [Command::Session(SessionCmd::RenameDevice { request, .. })] => *request,
            other => panic!("expected RenameDevice, got {other:?}"),
        };

        state.on_event(
            &session_error(request, ErrorKind::Other("refused".to_owned())),
            &mut out,
        );

        assert!(state.rename.as_ref().is_some_and(|rename| rename.failed));
        assert!(state.rename_request.is_none());
    }

    #[test]
    fn oidc_shows_manage_and_sends_open_url() {
        let url = "https://auth.example.org/account/sessions";
        let mut state = listed_with(devices(Some(url)));
        let mut out = Vec::new();

        state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);
        state.update(Message::StartRename(DeviceId::from(BOB)), &mut out);
        state.update(Message::SignOutAll, &mut out);
        assert!(state.selected.is_empty());
        assert!(state.rename.is_none());
        assert!(state.sign_out.is_none());
        assert!(out.is_empty());

        state.update(Message::Manage, &mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Session(SessionCmd::OpenUrl { url: sent })] if sent == url
        ));
    }

    #[test]
    fn foreign_answers_ignored() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);

        state.on_event(
            &Event::Session(SessionEvt::Devices {
                request: RequestId::next(),
                devices: OwnDevices {
                    current: DeviceId::from(CURRENT),
                    devices: Vec::new(),
                    manage_url: None,
                },
            }),
            &mut out,
        );
        state.on_event(
            &session_error(RequestId::next(), ErrorKind::Network),
            &mut out,
        );

        assert!(state.selected.contains(&DeviceId::from(BOB)));
        assert!(matches!(&state.status, Status::Loaded(list) if list.devices.len() == 3));
        assert!(state.sign_out.is_none());
        assert!(state.rename.is_none());
    }

    #[test]
    fn remove_selects_only_that_device() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::Toggle(DeviceId::from(CAROL), true), &mut out);

        state.update(Message::RemoveOne(DeviceId::from(BOB)), &mut out);

        assert_eq!(state.selected, HashSet::from([DeviceId::from(BOB)]));
        assert!(state.sign_out.is_some());
        assert!(out.is_empty());
    }

    #[test]
    fn remove_ignores_the_current_device() {
        let mut state = listed_state();
        let mut out = Vec::new();

        state.update(Message::RemoveOne(DeviceId::from(CURRENT)), &mut out);

        assert!(state.sign_out.is_none());
        assert!(state.selected.is_empty());
    }

    #[test]
    fn failed_load_retries() {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = get_request(&out);
        out.clear();

        state.on_event(&session_error(request, ErrorKind::Network), &mut out);
        assert!(matches!(state.status, Status::Failed));
        assert!(out.is_empty());

        state.update(Message::Retry, &mut out);

        let retry = get_request(&out);
        assert!(matches!(state.status, Status::Loading(pending) if pending == retry));
    }

    /// A tab with a link started: the request of its grant.
    fn linking() -> (State, RequestId) {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::StartLink, &mut out);
        let request = match out.as_slice() {
            [Command::Session(SessionCmd::GrantQrGenerate { request })] => *request,
            other => panic!("expected GrantQrGenerate, got {other:?}"),
        };
        (state, request)
    }

    /// A step of the grant `request`.
    fn step(request: RequestId, progress: QrGrantProgress) -> Event {
        Event::Session(SessionEvt::QrGrantProgress { request, progress })
    }

    /// The stage of the open link, which must be open.
    fn stage_of(state: &State) -> &qr_link::Stage {
        match state.link.as_ref() {
            Some(grant) => &grant.stage,
            None => panic!("the link is not open"),
        }
    }

    #[test]
    fn button_starts_grant_generate() {
        let mut state = listed_state();
        let mut out = Vec::new();

        state.update(Message::StartLink, &mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Session(SessionCmd::GrantQrGenerate { .. })]
        ));
        assert!(state.link.is_some());
        out.clear();

        state.update(Message::StartLink, &mut out);

        assert!(out.is_empty());
    }

    #[test]
    fn qr_ready_shows_qr() {
        let (mut state, request) = linking();
        let mut out = Vec::new();

        state.on_event(
            &step(
                request,
                QrGrantProgress::QrReady {
                    data: b"MATRIX".to_vec(),
                },
            ),
            &mut out,
        );

        assert_eq!(stage_of(&state), &qr_link::Stage::Ready);
        assert!(state.link.as_ref().is_some_and(|grant| grant.qr.is_some()));
    }

    #[test]
    fn check_code_two_digits_only() {
        let (mut state, request) = linking();
        let mut out = Vec::new();
        state.on_event(&step(request, QrGrantProgress::QrScanned), &mut out);

        state.update(
            Message::LinkCheckCode(qr_link::CheckCode("1a2345".to_owned())),
            &mut out,
        );
        assert_eq!(
            state.link.as_ref().map(|grant| grant.check_code.as_str()),
            Some("12")
        );
        state.update(
            Message::LinkCheckCode(qr_link::CheckCode("7".to_owned())),
            &mut out,
        );
        state.update(Message::SubmitLinkCode, &mut out);
        assert!(out.is_empty());

        state.update(
            Message::LinkCheckCode(qr_link::CheckCode("07".to_owned())),
            &mut out,
        );
        state.update(Message::SubmitLinkCode, &mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Session(SessionCmd::GrantQrCheckCode {
                code: 7,
                ..
            })]
        ));
    }

    #[test]
    fn single_submit() {
        let (mut state, request) = linking();
        let mut out = Vec::new();
        state.on_event(&step(request, QrGrantProgress::QrScanned), &mut out);
        state.update(
            Message::LinkCheckCode(qr_link::CheckCode("42".to_owned())),
            &mut out,
        );

        state.update(Message::SubmitLinkCode, &mut out);
        state.update(Message::SubmitLinkCode, &mut out);

        assert_eq!(out.len(), 1);
        assert_eq!(stage_of(&state), &qr_link::Stage::Checking);
    }

    #[test]
    fn cancel_once() {
        let (mut state, request) = linking();
        let mut out = Vec::new();

        state.update(Message::CancelLink, &mut out);
        state.update(Message::CancelLink, &mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Session(SessionCmd::CancelLogin { login })] if *login == request
        ));
        assert_eq!(stage_of(&state), &qr_link::Stage::Cancelling);
        out.clear();

        state.on_event(
            &Event::Session(SessionEvt::LoginCancelled { request }),
            &mut out,
        );

        assert!(state.link.is_none());
        assert!(out.is_empty());
    }

    #[test]
    fn leave_cancels_an_open_link() {
        let (mut state, request) = linking();
        let mut out = Vec::new();

        state.leave(&mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Session(SessionCmd::CancelLogin { login })] if *login == request
        ));
        assert!(state.link.is_none());
        out.clear();

        state.leave(&mut out);

        assert!(out.is_empty());
    }

    #[test]
    fn waiting_for_auth_opens_url_then_continue() {
        let url = "https://auth.example.org/device";
        let (mut state, request) = linking();
        let mut out = Vec::new();
        state.on_event(
            &step(
                request,
                QrGrantProgress::WaitingForAuth {
                    uri: url.to_owned(),
                },
            ),
            &mut out,
        );

        state.update(Message::OpenLinkApproval, &mut out);
        assert!(matches!(
            out.as_slice(),
            [Command::Session(SessionCmd::OpenUrl { url: sent })] if sent == url
        ));
        out.clear();

        state.update(Message::LinkApproved, &mut out);
        state.update(Message::LinkApproved, &mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Session(SessionCmd::GrantQrContinue { login })] if *login == request
        ));
    }

    #[test]
    fn approve_before_the_page_is_opened_sends_nothing() {
        let (mut state, request) = linking();
        let mut out = Vec::new();
        state.on_event(
            &step(
                request,
                QrGrantProgress::WaitingForAuth {
                    uri: "https://auth.example.org/device".to_owned(),
                },
            ),
            &mut out,
        );

        state.update(Message::LinkApproved, &mut out);

        assert!(out.is_empty());
        assert!(state.link.as_ref().is_some_and(|grant| !grant.continued));
    }

    #[test]
    fn cancel_then_error_closes_the_link() {
        let (mut state, request) = linking();
        let mut out = Vec::new();
        state.update(Message::CancelLink, &mut out);
        out.clear();

        state.on_event(&session_error(request, ErrorKind::Network), &mut out);

        assert!(state.link.is_none());
        assert!(out.is_empty());
    }

    #[test]
    fn done_shows_success() {
        let (mut state, request) = linking();
        let mut out = Vec::new();

        state.on_event(
            &Event::Session(SessionEvt::QrGrantDone { request }),
            &mut out,
        );

        assert_eq!(stage_of(&state), &qr_link::Stage::Done);
        assert!(out.is_empty());

        state.update(Message::CloseLink, &mut out);

        assert!(state.link.is_none());
    }

    #[test]
    fn needs_cross_signing_message() {
        let (mut state, request) = linking();
        let mut out = Vec::new();

        state.on_event(
            &session_error(
                request,
                ErrorKind::Other(QR_GRANT_NEEDS_CROSS_SIGNING.to_owned()),
            ),
            &mut out,
        );

        assert_eq!(
            stage_of(&state),
            &qr_link::Stage::Failed(qr_link::Failure::NeedsCrossSigning)
        );
    }

    #[test]
    fn other_request_ignored() {
        let (mut state, _request) = linking();
        let mut out = Vec::new();

        state.on_event(
            &step(
                RequestId::next(),
                QrGrantProgress::QrReady {
                    data: b"MATRIX".to_vec(),
                },
            ),
            &mut out,
        );
        state.on_event(
            &session_error(RequestId::next(), ErrorKind::Network),
            &mut out,
        );

        assert_eq!(stage_of(&state), &qr_link::Stage::Starting);
        assert!(out.is_empty());
    }

    #[test]
    fn monotonic_progress() {
        let (mut state, request) = linking();
        let mut out = Vec::new();

        state.on_event(&step(request, QrGrantProgress::QrScanned), &mut out);
        state.on_event(
            &step(
                request,
                QrGrantProgress::QrReady {
                    data: b"MATRIX".to_vec(),
                },
            ),
            &mut out,
        );
        assert_eq!(stage_of(&state), &qr_link::Stage::Scanned);

        state.on_event(&step(request, QrGrantProgress::SyncingSecrets), &mut out);
        state.on_event(
            &step(
                request,
                QrGrantProgress::WaitingForAuth {
                    uri: "https://auth.example.org/device".to_owned(),
                },
            ),
            &mut out,
        );

        assert_eq!(stage_of(&state), &qr_link::Stage::Syncing);
        assert!(out.is_empty());
    }

    #[test]
    fn verify_on_another_device_targets_that_device() {
        let mut state = listed_state();
        let mut out = Vec::new();

        let intent = state.update(Message::Verify(DeviceId::from(BOB)), &mut out);

        assert_eq!(
            intent,
            Some(Intent::OpenVerification(Entry::VerifyOtherDevice {
                device: DeviceId::from(BOB),
                name: "Bob's laptop".to_owned(),
            }))
        );
        assert!(out.is_empty());
    }

    #[test]
    fn verify_on_a_device_without_name_uses_its_id() {
        let mut state = listed_state();
        let mut out = Vec::new();

        let intent = state.update(Message::Verify(DeviceId::from(CAROL)), &mut out);

        assert_eq!(
            intent,
            Some(Intent::OpenVerification(Entry::VerifyOtherDevice {
                device: DeviceId::from(CAROL),
                name: CAROL.to_owned(),
            }))
        );
    }

    #[test]
    fn verify_on_the_current_device_verifies_this_session() {
        let mut state = listed_state();
        let mut out = Vec::new();

        let intent = state.update(Message::Verify(DeviceId::from(CURRENT)), &mut out);

        assert_eq!(intent, Some(Intent::OpenVerification(Entry::VerifyDevice)));
        assert!(out.is_empty());
    }

    #[test]
    fn only_unverified_devices_offer_verify() {
        assert!(offers_verify(DeviceVerification::Unverified));
        assert!(!offers_verify(DeviceVerification::Verified));
        assert!(!offers_verify(DeviceVerification::Unknown));
    }

    #[test]
    fn other_messages_ask_nothing_of_the_dialog() {
        let mut state = listed_state();
        let mut out = Vec::new();

        let intent = state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);

        assert_eq!(intent, None);
    }

    /// A 200-character device name (one unbroken word) wraps; the buttons of its row keep
    /// their size instead of being squeezed to 0 px.
    #[test]
    fn long_device_name_keeps_the_buttons_laid_out() {
        let long = "x".repeat(200);
        let state = listed_with(OwnDevices {
            current: DeviceId::from(CURRENT),
            devices: vec![
                own(
                    CURRENT,
                    Some("Alice's desktop"),
                    DeviceVerification::Verified,
                ),
                own(BOB, Some(&long), DeviceVerification::Unverified),
            ],
            manage_url: None,
        });
        let mut sim = iced_test::simulator(state.view());
        for label in ["Verify", "Remove"] {
            let bounds = sim.find(label).expect("the button is shown").bounds();
            assert!(bounds.width > 0.0, "{label} keeps its width");
        }
    }
}
