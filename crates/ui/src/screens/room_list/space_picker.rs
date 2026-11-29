//! The "Add to space" and "Move to space" dialog of a room row (W16.4). It lists the joined spaces
//! the room can go to: the core decides which ones we may edit (`RoomsEvt::SpaceTargets`). Add
//! only adds the room; Move also leaves the space the list is showing. Confirming sends
//! `RoomsCmd::MoveToSpace`, and the dialog stays open until the core answers.

use crate::theme::fonts::text;
use lattice_core::api::rooms::{RoomsCmd, SpaceSummary};
use lattice_core::api::{Command, ErrorKind, RequestId, RoomId};

use super::Message;
use crate::app;
use crate::screens::extras::streamer;
use crate::t;
use crate::widgets::error_text::error_text;
use crate::widgets::modal;
use crate::widgets::radio::radio_group;

/// Which entry opened the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// "Add to space": the room joins the chosen space.
    Add,
    /// "Move to space": the room joins the chosen space and leaves the list's space.
    Move,
}

/// The state of the dialog.
#[derive(Debug, Clone)]
pub struct SpacePicker {
    /// The room to add.
    room: RoomId,
    /// The entry that opened the dialog.
    mode: Mode,
    /// The request the dialog waits for: the targets first, then the move.
    pending: Option<RequestId>,
    /// The list's space, when we may edit it (a move leaves it).
    current: Option<RoomId>,
    /// The spaces offered, in the core's order. A move never offers the current space.
    spaces: Vec<SpaceSummary>,
    /// Index in `spaces` of the chosen space.
    selected: Option<usize>,
    /// Whether the targets arrived.
    loaded: bool,
    /// The failure of the last request, if it failed.
    error: Option<ErrorKind>,
}

impl SpacePicker {
    /// A dialog for `room`, waiting for the answer to `request` (the targets).
    pub fn new(room: RoomId, mode: Mode, request: RequestId) -> Self {
        Self {
            room,
            mode,
            pending: Some(request),
            current: None,
            spaces: Vec::new(),
            selected: None,
            loaded: false,
            error: None,
        }
    }

    /// The request the dialog waits for, if any.
    pub fn pending(&self) -> Option<RequestId> {
        self.pending
    }

    /// The targets arrived: the spaces to offer, and the list's space when a move can leave it.
    pub fn set_targets(&mut self, current: Option<RoomId>, spaces: Vec<SpaceSummary>) {
        self.spaces = spaces
            .into_iter()
            .filter(|space| Some(&space.id) != current.as_ref() || self.mode == Mode::Add)
            .collect();
        self.current = current;
        self.loaded = true;
        self.pending = None;
        self.error = None;
    }

    /// The core failed the request in flight: the dialog stays open and shows the failure.
    pub fn fail(&mut self, kind: ErrorKind) {
        self.pending = None;
        self.error = Some(kind);
    }

    /// Chooses the space at `index` of the offered spaces.
    pub fn pick(&mut self, index: usize) {
        if index < self.spaces.len() {
            self.selected = Some(index);
        }
    }

    /// Whether the confirm button is enabled: the targets arrived, a space is chosen, and no
    /// request is in flight.
    pub fn can_confirm(&self) -> bool {
        self.loaded && self.pending.is_none() && self.selected.is_some()
    }

    /// Starts the move (or the add) of the room to the chosen space, as `request`. `None` when the
    /// dialog cannot confirm yet (see [`SpacePicker::can_confirm`]).
    pub fn confirm(&mut self, request: RequestId) -> Option<Command> {
        if !self.can_confirm() {
            return None;
        }
        let to = self.spaces.get(self.selected?)?.id.clone();
        let from = match self.mode {
            Mode::Move => self.current.clone(),
            Mode::Add => None,
        };
        self.pending = Some(request);
        self.error = None;
        Some(Command::Rooms(RoomsCmd::MoveToSpace {
            request,
            room: self.room.clone(),
            to,
            from,
        }))
    }
}

/// The dialog for `picker`. Its buttons: Cancel, then the action (Add or Move).
pub(super) fn dialog(picker: &SpacePicker) -> modal::Dialog<'_, app::Message> {
    let title = match picker.mode {
        Mode::Add => t!("w16-space-add-title"),
        Mode::Move => t!("w16-space-move-title"),
    };
    let action = match (picker.mode, &picker.current) {
        (Mode::Move, Some(_)) => t!("w16-space-move-action"),
        _ => t!("w16-space-add-action"),
    };
    let confirm = picker
        .can_confirm()
        .then_some(app::Message::RoomList(Message::ConfirmSpacePicker));
    let body = column_body(picker);
    modal::Dialog::new(title, body)
        .secondary(
            t!("w16-space-cancel"),
            Some(app::Message::RoomList(Message::CancelSpacePicker)),
        )
        .primary(action, confirm)
}

/// The body: the spaces as radio buttons, or the note, empty or loading state, then the failure.
fn column_body(picker: &SpacePicker) -> iced::Element<'_, app::Message> {
    use iced::widget::column;

    let mut body = column![].spacing(8);
    if picker.mode == Mode::Move && picker.loaded && picker.current.is_none() {
        body = body.push(text(t!("w16-space-not-in-list")));
    }
    if !picker.loaded {
        body = body.push(text(t!("w16-space-loading")));
    } else if picker.spaces.is_empty() {
        body = body.push(text(t!("w16-space-empty")));
    } else {
        let names: Vec<String> = picker
            .spaces
            .iter()
            .map(|space| streamer::name(&space.name).into_owned())
            .collect();
        let options: Vec<(usize, &str)> = names
            .iter()
            .enumerate()
            .map(|(index, name)| (index, name.as_str()))
            .collect();
        body = body.push(radio_group(&options, picker.selected, |index| {
            app::Message::RoomList(Message::PickSpace(index))
        }));
    }
    if let Some(kind) = &picker.error {
        let message = match kind {
            ErrorKind::Forbidden => t!("w16-space-error-forbidden"),
            _ => t!("w16-space-error"),
        };
        body = body.push(error_text(message));
    }
    body.into()
}
