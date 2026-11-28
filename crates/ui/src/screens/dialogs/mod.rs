//! Modal dialogs (W6). Each dialog has its own module; [`State`] holds them. The dialogs that
//! talk to the core are driven through the aggregators of [`State`]: one call for the commands
//! to send, one for the core's answers, one for how a dialog ended.

pub mod create_room;
pub mod devtools;
mod devtools_views;
pub mod explore_rooms;
pub mod export_chat;
pub mod feedback;
pub mod invite_unknown;
pub mod quick_switcher;
pub mod rageshake;
pub mod room_preview;
pub mod schedule;
pub mod scheduled_list;
pub mod share_room;
pub mod sign_out;
pub mod start_dm;

use iced::{Element, Task};
use lattice_core::api::{Command, Event};

/// A dialog that talks to the core: names the dialog a command or a failure belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The create-a-room dialog.
    CreateRoom,
    /// The start-chat dialog.
    StartDm,
    /// The explore-rooms dialog.
    ExploreRooms,
    /// The room preview of an alias link (F41a).
    RoomPreview,
    /// The share-room dialog (F54).
    ShareRoom,
    /// The developer tools dialog (F62b).
    Devtools,
    /// The feedback dialog (F64b).
    Feedback,
    /// The sign-out dialog (F64b).
    SignOut,
    /// The export chat dialog (W11).
    ExportChat,
    /// The schedule message dialog (W16.1).
    Schedule,
    /// The scheduled messages dialog (W16.1).
    ScheduledList,
}

/// How a dialog ended, for the app to act on.
#[derive(Debug, Clone, PartialEq)]
pub enum Finished {
    /// The create-a-room dialog ended.
    CreateRoom(create_room::Outcome),
    /// The start-chat dialog ended.
    StartDm(start_dm::Outcome),
    /// The explore-rooms dialog ended.
    ExploreRooms(explore_rooms::Outcome),
    /// The room preview ended.
    RoomPreview(room_preview::Outcome),
    /// The share-room dialog ended.
    ShareRoom(share_room::Outcome),
    /// The debug logs dialog ended.
    Rageshake(rageshake::Outcome),
    /// The developer tools dialog ended (F62c).
    Devtools(devtools::Outcome),
    /// The feedback dialog ended (F64b).
    Feedback(feedback::Outcome),
    /// The sign-out dialog ended (F64b).
    SignOut(sign_out::Outcome),
    /// The invite-anyway warning ended (W11).
    InviteUnknown(invite_unknown::Outcome),
    /// The export chat dialog ended (W11).
    ExportChat(export_chat::Outcome),
    /// The schedule message dialog ended (W16.1).
    Schedule(schedule::Outcome),
    /// The scheduled messages dialog ended (W16.1).
    ScheduledList(scheduled_list::Outcome),
}

/// Screen state: one field per dialog.
#[derive(Debug, Default)]
pub struct State {
    /// The Ctrl+K quick switcher (6.3b).
    pub quick_switcher: quick_switcher::State,
    /// The create-a-room dialog (F44a).
    pub create_room: create_room::State,
    /// The start-chat dialog (F44b).
    pub start_dm: start_dm::State,
    /// The explore-rooms dialog (F44c).
    pub explore_rooms: explore_rooms::State,
    /// The room preview of an alias link (F41a).
    pub room_preview: room_preview::State,
    /// The share-room dialog (F54).
    pub share_room: share_room::State,
    /// The debug logs dialog (M3).
    pub rageshake: rageshake::State,
    /// The developer tools dialog (F62b).
    pub devtools: devtools::State,
    /// The feedback dialog (F64b).
    pub feedback: feedback::State,
    /// The sign-out dialog (F64b).
    pub sign_out: sign_out::State,
    /// The invite-anyway warning of `/invite` (W11).
    pub invite_unknown: invite_unknown::State,
    /// The export chat dialog (W11).
    pub export_chat: export_chat::State,
    /// The schedule message dialog (W16.1).
    pub schedule: schedule::State,
    /// The scheduled messages dialog of the open room (W16.1).
    pub scheduled_list: scheduled_list::State,
}

/// Screen messages: one variant per dialog.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the quick switcher.
    QuickSwitcher(quick_switcher::Message),
    /// A message of the create-a-room dialog.
    CreateRoom(create_room::Message),
    /// A message of the start-chat dialog.
    StartDm(start_dm::Message),
    /// A message of the explore-rooms dialog.
    ExploreRooms(explore_rooms::Message),
    /// A message of the room preview.
    RoomPreview(room_preview::Message),
    /// A message of the share-room dialog.
    ShareRoom(share_room::Message),
    /// A message of the debug logs dialog.
    Rageshake(rageshake::Message),
    /// A message of the developer tools dialog.
    Devtools(devtools::Message),
    /// A message of the feedback dialog.
    Feedback(feedback::Message),
    /// A message of the sign-out dialog.
    SignOut(sign_out::Message),
    /// A message of the invite-anyway warning.
    InviteUnknown(invite_unknown::Message),
    /// A message of the export chat dialog.
    ExportChat(export_chat::Message),
    /// A message of the schedule message dialog.
    Schedule(schedule::Message),
    /// A message of the scheduled messages dialog.
    ScheduledList(scheduled_list::Message),
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::QuickSwitcher(m) => self.quick_switcher.update(m).map(Message::QuickSwitcher),
            Message::CreateRoom(m) => {
                self.create_room.update(m);
                Task::none()
            }
            Message::StartDm(m) => self.start_dm.update(m).map(Message::StartDm),
            Message::ExploreRooms(m) => self.explore_rooms.update(m).map(Message::ExploreRooms),
            Message::RoomPreview(m) => {
                self.room_preview.update(m);
                Task::none()
            }
            Message::ShareRoom(m) => {
                self.share_room.update(m);
                Task::none()
            }
            Message::Rageshake(m) => {
                self.rageshake.update(m);
                Task::none()
            }
            Message::Devtools(m) => {
                self.devtools.update(m);
                Task::none()
            }
            Message::Feedback(m) => {
                self.feedback.update(m);
                Task::none()
            }
            Message::SignOut(m) => {
                self.sign_out.update(m);
                Task::none()
            }
            Message::InviteUnknown(m) => {
                self.invite_unknown.update(m);
                Task::none()
            }
            Message::ExportChat(m) => {
                self.export_chat.update(m);
                Task::none()
            }
            Message::Schedule(m) => {
                self.schedule.update(m);
                Task::none()
            }
            Message::ScheduledList(m) => {
                self.scheduled_list.update(m);
                Task::none()
            }
        }
    }

    /// Takes the file name of the save dialog an export asked for, if one did.
    pub fn take_export_save(&mut self) -> Option<String> {
        self.export_chat.take_save_request()
    }

    /// Takes the text a dialog asked to copy to the clipboard, if one did.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.share_room
            .take_clipboard()
            .or_else(|| self.devtools.take_clipboard())
    }

    /// Takes the commands the dialogs queued, each with the dialog that queued it.
    pub fn take_outbox(&mut self) -> Vec<(Kind, Command)> {
        let mut outbox = Vec::new();
        outbox.extend(
            self.create_room
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::CreateRoom, command)),
        );
        outbox.extend(
            self.start_dm
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::StartDm, command)),
        );
        outbox.extend(
            self.explore_rooms
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::ExploreRooms, command)),
        );
        outbox.extend(
            self.room_preview
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::RoomPreview, command)),
        );
        outbox.extend(
            self.share_room
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::ShareRoom, command)),
        );
        outbox.extend(
            self.devtools
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::Devtools, command)),
        );
        outbox.extend(
            self.feedback
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::Feedback, command)),
        );
        outbox.extend(
            self.sign_out
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::SignOut, command)),
        );
        outbox.extend(
            self.export_chat
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::ExportChat, command)),
        );
        outbox.extend(
            self.schedule
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::Schedule, command)),
        );
        outbox.extend(
            self.scheduled_list
                .take_outbox()
                .into_iter()
                .map(|command| (Kind::ScheduledList, command)),
        );
        outbox
    }

    /// Gives a core answer to the dialogs. Each one takes only the answers to its own requests.
    pub fn on_event(&mut self, event: &Event) {
        self.create_room.on_event(event);
        self.start_dm.on_event(event);
        self.explore_rooms.on_event(event);
        self.room_preview.on_event(event);
        self.share_room.on_event(event);
        self.devtools.on_event(event);
        self.sign_out.on_event(event);
        self.export_chat.on_event(event);
        self.schedule.on_event(event);
        self.scheduled_list.on_event(event);
    }

    /// Tells the dialog that queued a command of `kind` that the command was not sent (no core
    /// is connected): the dialog stops waiting and shows its failure.
    pub fn send_failed(&mut self, kind: Kind) {
        match kind {
            Kind::CreateRoom => self.create_room.send_failed(),
            Kind::StartDm => self.start_dm.send_failed(),
            Kind::ExploreRooms => self.explore_rooms.send_failed(),
            Kind::RoomPreview => self.room_preview.send_failed(),
            Kind::ShareRoom => self.share_room.send_failed(),
            Kind::Devtools => self.devtools.send_failed(),
            Kind::SignOut => self.sign_out.send_failed(),
            Kind::ExportChat => self.export_chat.send_failed(),
            Kind::Schedule => self.schedule.send_failed(),
            Kind::ScheduledList => self.scheduled_list.send_failed(),
            // The feedback link is only a browser open: nothing waits for it.
            Kind::Feedback => {}
        }
    }

    /// Takes how a dialog ended, if one did.
    pub fn take_outcome(&mut self) -> Option<Finished> {
        if let Some(outcome) = self.create_room.take_outcome() {
            return Some(Finished::CreateRoom(outcome));
        }
        if let Some(outcome) = self.start_dm.take_outcome() {
            return Some(Finished::StartDm(outcome));
        }
        if let Some(outcome) = self.explore_rooms.take_outcome() {
            return Some(Finished::ExploreRooms(outcome));
        }
        if let Some(outcome) = self.room_preview.take_outcome() {
            return Some(Finished::RoomPreview(outcome));
        }
        if let Some(outcome) = self.rageshake.take_outcome() {
            return Some(Finished::Rageshake(outcome));
        }
        if let Some(outcome) = self.devtools.take_outcome() {
            return Some(Finished::Devtools(outcome));
        }
        if let Some(outcome) = self.feedback.take_outcome() {
            return Some(Finished::Feedback(outcome));
        }
        if let Some(outcome) = self.sign_out.take_outcome() {
            return Some(Finished::SignOut(outcome));
        }
        if let Some(outcome) = self.invite_unknown.take_outcome() {
            return Some(Finished::InviteUnknown(outcome));
        }
        if let Some(outcome) = self.export_chat.take_outcome() {
            return Some(Finished::ExportChat(outcome));
        }
        if let Some(outcome) = self.schedule.take_outcome() {
            return Some(Finished::Schedule(outcome));
        }
        if let Some(outcome) = self.scheduled_list.take_outcome() {
            return Some(Finished::ScheduledList(outcome));
        }
        self.share_room.take_outcome().map(Finished::ShareRoom)
    }

    /// Renders the open dialog's body (the app wraps it in a modal).
    pub fn view(&self) -> Element<'_, Message> {
        self.quick_switcher.view().map(Message::QuickSwitcher)
    }
}
