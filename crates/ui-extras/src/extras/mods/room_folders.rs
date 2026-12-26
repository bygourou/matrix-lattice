//! The Room folders & labels mod: what the room list draws of the folders, the dialog (the folders
//! and labels of a room, or the editor of a folder) and the settings page. The room list shows the
//! folders above its filters (`room_list/folders.rs`), and the entries of its menus that open the dialog.
//!
//! Every list of the core replaces the one shown, whatever request it answers: they come in the
//! order the store changed.

use std::collections::{BTreeMap, HashMap};

use core_api::extras::{
    FOLDER_NAME_MAX_CHARS, FOLDERS_MAX, Folder, FolderChoice, FolderCount, FolderDraft, FolderFill,
    FolderId, FolderSpace, FolderText, LABEL_NAME_MAX_CHARS, Label, LabelId, ModEvt,
    RoomFoldersCmd, RoomFoldersEvt,
};
use core_api::{Area, Command, Event, ExtrasEvt, FeatureId, RequestId, RoomId};
use iced::widget::{Space, column, row};
use iced::{Alignment, Element, Length, Task};

use super::super::streamer;
use super::{Intent, Page, UiMod};
use crate::t;
use crate::theme::Tokens;
use crate::theme::fonts::{self, text};
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::dropdown::dropdown;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::error_text::error_text;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;
use crate::widgets::toggle::toggle;
use crate::widgets::tooltip::Position;

/// The folders and labels of one room.
#[derive(Debug)]
struct RoomPanel {
    room: RoomId,
    /// Its name, empty until the core answers.
    name: String,
    /// The folders it is in, `None` until the core answers.
    inside: Option<Vec<FolderId>>,
    /// The read of the two above, while its answer is awaited.
    reading: Option<RequestId>,
    /// The typed name of a new folder.
    new_folder: String,
    /// The typed name of a label.
    new_label: String,
    /// The last change, while its answer is awaited, and what was typed for it.
    changing: Option<(RequestId, Typed)>,
    failed: bool,
}

/// The field a change empties once it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Typed {
    Nothing,
    Folder,
    Label,
}

/// The editor of a folder.
#[derive(Debug, Default)]
struct Editor {
    /// The folder changed, `None` for a new one.
    folder: Option<FolderId>,
    name: String,
    fill: FolderFill,
    /// The rooms ticked (`true`) or unticked since the editor opened.
    edits: BTreeMap<RoomId, bool>,
    search: String,
    /// The rooms to choose from and the spaces, `None` until the core answers.
    choices: Option<Choices>,
    /// The last read of the choices, while its answer is awaited: only that answer applies.
    reading: Option<RequestId>,
    /// The save or the delete, while its answer is awaited.
    saving: Option<RequestId>,
    /// Whether the user is asked to confirm the delete.
    deleting: bool,
    failed: bool,
}

#[derive(Debug, Default)]
struct Choices {
    rooms: Vec<FolderChoice>,
    more: bool,
    spaces: Vec<FolderSpace>,
}

#[derive(Debug)]
enum Dialog {
    Room(RoomPanel),
    Edit(Box<Editor>),
}

/// State of the mod.
#[derive(Debug, Default)]
pub struct State {
    on: bool,
    /// The folders, in the user's order. `None` until the first list.
    folders: Option<Vec<Folder>>,
    /// The labels, by name.
    labels: Vec<Label>,
    /// The labels of the rooms that have some.
    labelled: HashMap<RoomId, Vec<LabelId>>,
    counts: HashMap<FolderId, FolderCount>,
    /// The last read of the list, or change made on the settings page, while its answer is awaited.
    awaited: Option<RequestId>,
    /// Whether that read or change failed.
    failed: bool,
    dialog: Option<Dialog>,
    /// The label renamed on the settings page, and its typed name.
    renaming: Option<(LabelId, String)>,
    /// The label whose delete the user is asked to confirm.
    deleting_label: Option<LabelId>,
    outbox: Vec<Command>,
    intents: Vec<Intent>,
}

/// A space of the editor's choice, or none.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceOption {
    space: Option<RoomId>,
    name: String,
}

impl std::fmt::Display for SpaceOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

/// Messages of the mod. The typed texts and the names are private: their `Debug` hides them.
#[derive(Clone, Debug)]
pub enum Message {
    /// Opens the dialog on the folders and labels of a room.
    OpenRoom(RoomId),
    /// Opens the dialog on the editor of a folder, `None` for a new one.
    Edit(Option<FolderId>),
    /// The user put the room of the dialog in a folder, or took it out.
    Put(FolderId, bool),
    /// The user typed the name of a new folder for the room.
    NewFolder(FolderText),
    /// The user chose to create it.
    CreateForRoom,
    /// The user put a label on the room of the dialog, or took it off.
    SetLabel(LabelId, bool),
    /// The user typed a label for the room.
    NewLabel(FolderText),
    /// The user chose to add it.
    AddLabel,
    /// The user typed the name of the folder.
    Name(FolderText),
    /// The user typed a search of the rooms.
    Search(FolderText),
    /// The user ticked a room, or unticked it.
    Tick(RoomId, bool),
    /// The user switched the direct messages.
    FillPeople(bool),
    /// The user chose the space.
    FillSpace(SpaceChoice),
    /// The user ticked a label that fills the folder.
    FillLabel(LabelId, bool),
    /// The user switched "only the unread rooms".
    UnreadOnly(bool),
    /// The user chose Save or Create folder.
    Save,
    /// The user chose Delete folder.
    Delete,
    /// The user confirmed it.
    ConfirmDelete,
    /// The user kept the folder.
    KeepFolder,
    /// The user closed the dialog.
    Close,
    /// The user moved a folder one place up (`true`) or down.
    Move(FolderId, bool),
    /// The user chose to rename a label.
    Rename(LabelId),
    /// The user typed its name.
    RenameInput(FolderText),
    /// The user saved it.
    RenameSave,
    /// The user gave up the rename or the delete of a label.
    LabelCancel,
    /// The user chose to delete a label.
    DeleteLabel(LabelId),
    /// The user confirmed it.
    ConfirmDeleteLabel(LabelId),
}

/// The space chosen in the editor, `None` for no space.
pub type SpaceChoice = Option<RoomId>;

impl UiMod for State {
    type Message = Message;
    const FEATURE: FeatureId = FeatureId::RoomFolders;
    const SETTINGS_PAGE: bool = true;

    fn feature_changed(&mut self, on: bool) {
        self.on = on;
        if on {
            self.send(|request| RoomFoldersCmd::List { request });
        } else if self.dialog.is_some() {
            self.intents.push(Intent::CloseOverlay);
        }
    }

    fn on_event(&mut self, event: &Event) {
        match event {
            Event::Extras(ExtrasEvt::Mod(ModEvt::RoomFolders(event))) => self.on_mod_event(event),
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.apply(message);
        Task::none()
    }

    fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    fn settings_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        self.settings(tokens)
    }

    fn dialog_title(&self) -> String {
        match &self.dialog {
            Some(Dialog::Edit(editor)) if editor.folder.is_some() => t!("mod-room-folders-edit"),
            Some(Dialog::Edit(_)) => t!("mod-room-folders-new"),
            Some(Dialog::Room(panel)) if !panel.name.is_empty() => t!(
                "mod-room-folders-room-title",
                room = streamer::name(&panel.name).into_owned()
            ),
            _ => t!("mod-room-folders-room-title-plain"),
        }
    }

    fn dialog_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let (body, actions) = match &self.dialog {
            Some(Dialog::Room(panel)) => (
                self.room_view(panel, tokens),
                button::primary(&t!("mod-room-folders-done"), Some(Message::Close)).into(),
            ),
            Some(Dialog::Edit(editor)) => (
                self.editor_view(editor, tokens),
                self.editor_actions(editor, tokens),
            ),
            None => return Space::new().into(),
        };
        let side = iced::Padding::ZERO.horizontal(tokens.space.x4);
        column![
            scroll::vertical(
                iced::widget::container(body)
                    .padding(side)
                    .width(Length::Fill)
            )
            .width(Length::Fill)
            .height(Length::Fill),
            iced::widget::container(actions).padding(side),
        ]
        .spacing(tokens.space.x4)
        .into()
    }

    fn dialog_closed(&mut self) {
        self.dialog = None;
    }
}

impl State {
    /// The folders, in the user's order. Empty while the feature is off.
    pub fn folders(&self) -> &[Folder] {
        self.folders
            .as_deref()
            .filter(|_| self.on)
            .unwrap_or_default()
    }

    /// Whether the feature is on and the folders are read: the room list shows its folder row.
    pub fn ready(&self) -> bool {
        self.on && self.folders.is_some()
    }

    /// A folder, while the feature is on.
    pub fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.folders().iter().find(|folder| folder.id == id)
    }

    /// The counts of a folder.
    pub fn count(&self, id: FolderId) -> Option<&FolderCount> {
        self.counts.get(&id)
    }

    /// Whether the account can have one more folder.
    pub fn can_add(&self) -> bool {
        self.folders().len() < FOLDERS_MAX as usize
    }

    fn on_mod_event(&mut self, event: &RoomFoldersEvt) {
        match event {
            RoomFoldersEvt::Folders {
                request,
                folders,
                labels,
                rooms,
            } => {
                let before = self.folders.replace(folders.clone()).unwrap_or_default();
                self.labels.clone_from(labels);
                self.labelled = rooms
                    .iter()
                    .map(|room| (room.room.clone(), room.labels.clone()))
                    .collect();
                if let Some(request) = request {
                    self.answered(*request, &before);
                }
            }
            RoomFoldersEvt::Counts { counts } => {
                self.counts = counts.iter().map(|count| (count.id, *count)).collect();
            }
            RoomFoldersEvt::RoomIn {
                request,
                name,
                folders,
                ..
            } => {
                if let Some(Dialog::Room(panel)) = &mut self.dialog
                    && panel.reading == Some(*request)
                {
                    panel.reading = None;
                    panel.name.clone_from(&name.0);
                    panel.inside = Some(folders.clone());
                }
            }
            RoomFoldersEvt::Choices {
                request,
                rooms,
                more,
                spaces,
            } => {
                if let Some(Dialog::Edit(editor)) = &mut self.dialog
                    && editor.reading == Some(*request)
                {
                    editor.reading = None;
                    editor.choices = Some(Choices {
                        rooms: rooms.clone(),
                        more: *more,
                        spaces: spaces.clone(),
                    });
                }
            }
        }
    }

    /// The core did what `request` asked. `before` are the folders before it.
    fn answered(&mut self, request: RequestId, before: &[Folder]) {
        if self.awaited == Some(request) {
            self.awaited = None;
            self.failed = false;
        }
        match &mut self.dialog {
            Some(Dialog::Room(panel)) => {
                if let Some((_, typed)) = panel.changing.take_if(|(of, _)| *of == request) {
                    match typed {
                        Typed::Nothing => {}
                        Typed::Folder => panel.new_folder.clear(),
                        Typed::Label => panel.new_label.clear(),
                    }
                    // A label can bring the room in a folder or take it out.
                    self.read_room();
                }
            }
            Some(Dialog::Edit(editor)) if editor.saving == Some(request) => {
                // A folder just created is shown.
                let created = self
                    .folders()
                    .iter()
                    .map(|folder| folder.id)
                    .find(|id| before.iter().all(|old| old.id != *id));
                self.intents.extend(created.map(Intent::ShowFolder));
                self.intents.push(Intent::CloseOverlay);
            }
            _ => {}
        }
    }

    fn on_error(&mut self, request: RequestId) {
        if self.awaited == Some(request) {
            self.awaited = None;
            self.failed = true;
        }
        match &mut self.dialog {
            Some(Dialog::Room(panel)) => {
                if panel.reading == Some(request) {
                    panel.reading = None;
                    panel.failed = true;
                }
                if panel.changing.take_if(|(of, _)| *of == request).is_some() {
                    // The ticks go back to what the core has.
                    self.read_room();
                    if let Some(Dialog::Room(panel)) = &mut self.dialog {
                        panel.failed = true;
                    }
                }
            }
            Some(Dialog::Edit(editor)) => {
                if editor.saving == Some(request) {
                    editor.saving = None;
                    editor.failed = true;
                }
                if editor.reading == Some(request) {
                    editor.reading = None;
                    editor.failed = true;
                }
            }
            None => {}
        }
    }

    fn apply(&mut self, message: Message) {
        match message {
            Message::OpenRoom(room) => {
                self.dialog = Some(Dialog::Room(RoomPanel {
                    room,
                    name: String::new(),
                    inside: None,
                    reading: None,
                    new_folder: String::new(),
                    new_label: String::new(),
                    changing: None,
                    failed: false,
                }));
                self.read_room();
                self.intents.push(Intent::OpenModDialog(Page::RoomFolders));
            }
            Message::Edit(folder) => {
                let known = folder.and_then(|id| self.folder(id));
                if folder.is_some() && known.is_none() {
                    return;
                }
                self.dialog = Some(Dialog::Edit(Box::new(Editor {
                    folder,
                    name: known.map(|known| known.name.0.clone()).unwrap_or_default(),
                    fill: known.map(|known| known.fill.clone()).unwrap_or_default(),
                    ..Editor::default()
                })));
                self.read_choices();
                self.intents.push(Intent::OpenModDialog(Page::RoomFolders));
            }
            Message::Close => self.intents.push(Intent::CloseOverlay),
            Message::Put(folder, inside) => {
                self.change_room(Typed::Nothing, |request, room| {
                    RoomFoldersCmd::PutInFolder {
                        request,
                        room,
                        folder,
                        inside,
                    }
                });
                if let Some(Dialog::Room(panel)) = &mut self.dialog
                    && let Some(folders) = &mut panel.inside
                {
                    folders.retain(|known| *known != folder);
                    if inside {
                        folders.push(folder);
                    }
                }
            }
            Message::CreateForRoom => {
                let Some(Dialog::Room(panel)) = &self.dialog else {
                    return;
                };
                if self.name_problem(&panel.new_folder, None).is_some() || !self.can_add() {
                    return;
                }
                let name = FolderText(panel.new_folder.clone());
                self.change_room(Typed::Folder, |request, room| RoomFoldersCmd::SaveFolder {
                    request,
                    folder: None,
                    draft: FolderDraft {
                        name,
                        add: vec![room],
                        ..FolderDraft::default()
                    },
                });
            }
            Message::SetLabel(label, on) => {
                self.change_room(Typed::Nothing, |request, room| RoomFoldersCmd::SetLabel {
                    request,
                    room,
                    label,
                    on,
                });
            }
            Message::AddLabel => {
                let Some(Dialog::Room(panel)) = &self.dialog else {
                    return;
                };
                if label_problem(&panel.new_label).is_some() {
                    return;
                }
                let name = FolderText(panel.new_label.clone());
                self.change_room(Typed::Label, |request, room| RoomFoldersCmd::AddLabel {
                    request,
                    room,
                    name,
                });
            }
            Message::NewFolder(name) => {
                if let Some(Dialog::Room(panel)) = &mut self.dialog {
                    panel.new_folder = name.0;
                }
            }
            Message::NewLabel(name) => {
                if let Some(Dialog::Room(panel)) = &mut self.dialog {
                    panel.new_label = name.0;
                }
            }
            Message::Name(name) => self.edit(|editor| editor.name = name.0),
            Message::Search(search) => {
                self.edit(|editor| editor.search = search.0);
                self.read_choices();
            }
            Message::Tick(room, on) => self.edit(|editor| {
                editor.edits.insert(room, on);
            }),
            Message::FillPeople(on) => self.edit(|editor| editor.fill.people = on),
            Message::FillSpace(space) => self.edit(|editor| editor.fill.space = space),
            Message::FillLabel(label, on) => self.edit(|editor| {
                editor.fill.labels.retain(|known| *known != label);
                if on {
                    editor.fill.labels.push(label);
                }
            }),
            Message::UnreadOnly(on) => self.edit(|editor| editor.fill.unread_only = on),
            Message::Save => self.save(),
            Message::Delete => {
                let Some(Dialog::Edit(editor)) = &self.dialog else {
                    return;
                };
                if self.loses_something(editor.folder) {
                    self.edit(|editor| editor.deleting = true);
                } else {
                    self.delete();
                }
            }
            Message::ConfirmDelete => self.delete(),
            Message::KeepFolder => self.edit(|editor| editor.deleting = false),
            Message::Move(folder, up) => self.send(|request| RoomFoldersCmd::MoveFolder {
                request,
                folder,
                up,
            }),
            Message::Rename(label) => {
                self.deleting_label = None;
                self.renaming = self
                    .labels
                    .iter()
                    .find(|known| known.id == label)
                    .map(|known| (label, known.name.0.clone()));
            }
            Message::RenameInput(name) => {
                if let Some((_, typed)) = &mut self.renaming {
                    *typed = name.0;
                }
            }
            Message::RenameSave => {
                if self.rename_problem().is_some() {
                    return;
                }
                if let Some((label, name)) = self.renaming.take() {
                    self.send(|request| RoomFoldersCmd::RenameLabel {
                        request,
                        label,
                        name: FolderText(name),
                    });
                }
            }
            Message::LabelCancel => {
                self.renaming = None;
                self.deleting_label = None;
            }
            Message::DeleteLabel(label) if self.rooms_with(label) > 0 => {
                self.renaming = None;
                self.deleting_label = Some(label);
            }
            Message::DeleteLabel(label) | Message::ConfirmDeleteLabel(label) => {
                self.deleting_label = None;
                self.send(|request| RoomFoldersCmd::DeleteLabel { request, label });
            }
        }
    }

    /// Sends a read of the list, or a change made on the settings page.
    fn send(&mut self, command: impl FnOnce(RequestId) -> RoomFoldersCmd) {
        let request = RequestId::next();
        self.awaited = Some(request);
        self.failed = false;
        self.outbox.push(command(request).into());
    }

    /// Asks what the room of the dialog is in.
    fn read_room(&mut self) {
        if let Some(Dialog::Room(panel)) = &mut self.dialog {
            let request = RequestId::next();
            panel.reading = Some(request);
            let room = panel.room.clone();
            self.outbox
                .push(RoomFoldersCmd::GetRoom { request, room }.into());
        }
    }

    /// Sends a change of the room of the dialog.
    fn change_room(
        &mut self,
        typed: Typed,
        command: impl FnOnce(RequestId, RoomId) -> RoomFoldersCmd,
    ) {
        if let Some(Dialog::Room(panel)) = &mut self.dialog {
            let request = RequestId::next();
            panel.changing = Some((request, typed));
            // An answer to an earlier read would show the room as it was.
            panel.reading = None;
            panel.failed = false;
            self.outbox
                .push(command(request, panel.room.clone()).into());
        }
    }

    fn edit(&mut self, change: impl FnOnce(&mut Editor)) {
        if let Some(Dialog::Edit(editor)) = &mut self.dialog {
            editor.failed = false;
            change(editor);
        }
    }

    /// Asks for the rooms that match the search of the editor.
    fn read_choices(&mut self) {
        if let Some(Dialog::Edit(editor)) = &mut self.dialog {
            let request = RequestId::next();
            editor.reading = Some(request);
            let command = RoomFoldersCmd::GetChoices {
                request,
                folder: editor.folder,
                search: FolderText(editor.search.clone()),
            };
            self.outbox.push(command.into());
        }
    }

    fn save(&mut self) {
        let Some(Dialog::Edit(editor)) = &self.dialog else {
            return;
        };
        if editor.saving.is_some() || self.name_problem(&editor.name, editor.folder).is_some() {
            return;
        }
        let rooms = |on: bool| {
            let edits = editor
                .edits
                .iter()
                .filter(move |(_, ticked)| **ticked == on);
            edits.map(|(room, _)| room.clone()).collect()
        };
        let (folder, draft) = (
            editor.folder,
            FolderDraft {
                name: FolderText(editor.name.clone()),
                fill: editor.fill.clone(),
                add: rooms(true),
                remove: rooms(false),
            },
        );
        self.send_edit(|request| RoomFoldersCmd::SaveFolder {
            request,
            folder,
            draft,
        });
    }

    fn delete(&mut self) {
        let Some(Dialog::Edit(editor)) = &self.dialog else {
            return;
        };
        if let Some(folder) = editor.folder.filter(|_| editor.saving.is_none()) {
            self.send_edit(|request| RoomFoldersCmd::DeleteFolder { request, folder });
        }
    }

    /// Sends what closes the editor once it is done.
    fn send_edit(&mut self, command: impl FnOnce(RequestId) -> RoomFoldersCmd) {
        let request = RequestId::next();
        self.edit(|editor| editor.saving = Some(request));
        self.outbox.push(command(request).into());
    }

    /// Whether deleting the folder loses more than its name.
    fn loses_something(&self, folder: Option<FolderId>) -> bool {
        let Some(folder) = folder.and_then(|id| self.folder(id)) else {
            return false;
        };
        // Without its counts the folder could hold anything.
        folder.fill != FolderFill::default()
            || self.count(folder.id).is_none_or(|count| count.rooms > 0)
    }

    fn rooms_with(&self, label: LabelId) -> usize {
        let rooms = self.labelled.values();
        rooms.filter(|labels| labels.contains(&label)).count()
    }

    /// Why `name` cannot be the name of the folder, `None` when it can. An empty name is refused
    /// without a text: the user did not type it yet.
    fn name_problem(&self, name: &str, folder: Option<FolderId>) -> Option<String> {
        let others = self
            .folders()
            .iter()
            .filter(|other| Some(other.id) != folder);
        problem(
            name,
            FOLDER_NAME_MAX_CHARS,
            others.map(|other| &other.name),
            || t!("mod-room-folders-name-taken"),
        )
    }

    fn rename_problem(&self) -> Option<String> {
        let (label, name) = self.renaming.as_ref()?;
        let others = self.labels.iter().filter(|other| other.id != *label);
        problem(
            name,
            LABEL_NAME_MAX_CHARS,
            others.map(|other| &other.name),
            || t!("mod-room-folders-label-taken"),
        )
    }

    fn room_view<'a>(&'a self, panel: &'a RoomPanel, tokens: &Tokens) -> Element<'a, Message> {
        let mut lines = column![].spacing(tokens.space.x3).width(Length::Fill);
        if panel.failed {
            lines = lines.push(error_text(t!("mod-room-folders-failed")));
        }
        let Some(inside) = &panel.inside else {
            if !panel.failed {
                lines = lines.push(note(tokens, t!("mod-room-folders-loading")));
            }
            return lines.into();
        };
        lines = lines.push(heading(tokens, t!("mod-room-folders-folders")));
        if self.folders().is_empty() {
            lines = lines.push(note(tokens, t!("mod-room-folders-first")));
        }
        for folder in self.folders() {
            let id = folder.id;
            lines = lines.push(checkbox(
                streamer::name(&folder.name.0),
                inside.contains(&id),
                Some(move |on| Message::Put(id, on)),
            ));
        }
        if self.can_add() {
            lines = lines.push(add_line(
                tokens,
                &t!("mod-room-folders-new-hint"),
                &t!("mod-room-folders-create"),
                &panel.new_folder,
                self.name_problem(&panel.new_folder, None),
                |typed| Message::NewFolder(FolderText(typed)),
                Message::CreateForRoom,
            ));
        }
        lines = lines
            .push(Space::new().height(tokens.space.x2))
            .push(heading(tokens, t!("mod-room-folders-labels")))
            .push(note(tokens, t!("mod-room-folders-labels-help")));
        let mine = self.labelled.get(&panel.room);
        for label in &self.labels {
            let id = label.id;
            lines = lines.push(checkbox(
                streamer::name(&label.name.0),
                mine.is_some_and(|mine| mine.contains(&id)),
                Some(move |on| Message::SetLabel(id, on)),
            ));
        }
        lines
            .push(add_line(
                tokens,
                &t!("mod-room-folders-label-hint"),
                &t!("mod-room-folders-label-add"),
                &panel.new_label,
                label_problem(&panel.new_label),
                |typed| Message::NewLabel(FolderText(typed)),
                Message::AddLabel,
            ))
            .into()
    }

    fn editor_view<'a>(&'a self, editor: &'a Editor, tokens: &Tokens) -> Element<'a, Message> {
        let name = t!("mod-room-folders-name");
        let mut name = text_field(
            Some(&name),
            &editor.name,
            &t!("mod-room-folders-name-hint"),
            |typed| Message::Name(FolderText(typed)),
        )
        .on_submit(Message::Save);
        if let Some(problem) = self
            .name_problem(&editor.name, editor.folder)
            .filter(|problem| !problem.is_empty())
        {
            name = name.error(&problem);
        }
        column![
            name,
            self.rooms_view(editor, tokens),
            self.fill_view(editor, tokens),
        ]
        .spacing(tokens.space.x6)
        .width(Length::Fill)
        .into()
    }

    /// The rooms to tick, found by name.
    fn rooms_view<'a>(&self, editor: &Editor, tokens: &Tokens) -> Element<'a, Message> {
        let title = t!("mod-room-folders-rooms");
        let mut lines = column![text_field(
            Some(&title),
            &editor.search,
            &t!("mod-room-folders-rooms-search"),
            |typed| Message::Search(FolderText(typed)),
        )]
        .spacing(tokens.space.x3)
        .width(Length::Fill);
        let Some(choices) = &editor.choices else {
            return if editor.failed {
                lines
            } else {
                lines.push(note(tokens, t!("mod-room-folders-loading")))
            }
            .into();
        };
        if choices.rooms.is_empty() {
            lines = lines.push(note(tokens, t!("mod-room-folders-no-match")));
        }
        for choice in &choices.rooms {
            let room = choice.room.clone();
            let ticked = editor.edits.get(&room).copied();
            lines = lines.push(checkbox(
                streamer::name(&choice.name.0),
                ticked.unwrap_or(choice.inside),
                Some(move |on| Message::Tick(room.clone(), on)),
            ));
        }
        if choices.more {
            lines = lines.push(note(tokens, t!("mod-room-folders-more")));
        }
        lines.into()
    }

    /// What fills the folder by itself. All of it is optional.
    fn fill_view<'a>(&self, editor: &Editor, tokens: &Tokens) -> Element<'a, Message> {
        let fill = &editor.fill;
        let mut lines = column![
            heading(tokens, t!("mod-room-folders-fill")),
            note(tokens, t!("mod-room-folders-fill-help")),
            toggle(
                t!("mod-room-folders-fill-people"),
                fill.people,
                Some(Message::FillPeople),
            ),
        ]
        .spacing(tokens.space.x3)
        .width(Length::Fill);
        let spaces = editor
            .choices
            .as_ref()
            .map(|choices| choices.spaces.as_slice())
            .unwrap_or_default();
        if !spaces.is_empty() || fill.space.is_some() {
            let mut options = vec![SpaceOption {
                space: None,
                name: t!("mod-room-folders-fill-no-space"),
            }];
            options.extend(spaces.iter().map(|space| SpaceOption {
                space: Some(space.space.clone()),
                name: streamer::name(&space.name.0).into_owned(),
            }));
            let chosen = options.iter().find(|option| option.space == fill.space);
            let chosen = chosen.cloned();
            lines = lines.push(
                row![
                    text(t!("mod-room-folders-fill-space"))
                        .size(tokens.font.size_body_md)
                        .color(tokens.colors.text_primary),
                    dropdown(
                        options,
                        chosen,
                        // A space the account left.
                        &t!("mod-room-folders-fill-space-gone"),
                        |option: SpaceOption| Message::FillSpace(option.space),
                    ),
                ]
                .spacing(tokens.space.x3)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(tokens.space.x2),
            );
        }
        if !self.labels.is_empty() {
            lines = lines.push(
                text(t!("mod-room-folders-fill-labels"))
                    .size(tokens.font.size_body_md)
                    .color(tokens.colors.text_primary),
            );
            for label in &self.labels {
                let id = label.id;
                lines = lines.push(checkbox(
                    streamer::name(&label.name.0),
                    fill.labels.contains(&id),
                    Some(move |on| Message::FillLabel(id, on)),
                ));
            }
        }
        lines
            .push(toggle(
                t!("mod-room-folders-unread-only"),
                fill.unread_only,
                Some(Message::UnreadOnly),
            ))
            .push(note(tokens, t!("mod-room-folders-unread-only-help")))
            .into()
    }

    fn editor_actions<'a>(&self, editor: &Editor, tokens: &Tokens) -> Element<'a, Message> {
        let idle = editor.saving.is_none();
        let mut lines = column![].spacing(tokens.space.x3).width(Length::Fill);
        if editor.failed {
            lines = lines.push(error_text(t!("mod-room-folders-failed")));
        }
        let actions = if editor.deleting {
            lines = lines.push(
                text(t!("mod-room-folders-delete-question"))
                    .size(tokens.font.size_body_md)
                    .color(tokens.colors.text_primary),
            );
            row![
                button::destructive_primary(
                    &t!("mod-room-folders-delete"),
                    idle.then_some(Message::ConfirmDelete),
                ),
                button::secondary(&t!("mod-room-folders-keep"), Some(Message::KeepFolder)),
            ]
        } else {
            let ready = idle && self.name_problem(&editor.name, editor.folder).is_none();
            let mut actions = row![
                button::primary(
                    &if editor.folder.is_some() {
                        t!("mod-room-folders-save")
                    } else {
                        t!("mod-room-folders-create")
                    },
                    ready.then_some(Message::Save),
                ),
                button::secondary(&t!("mod-room-folders-cancel"), Some(Message::Close)),
            ];
            if editor.folder.is_some() {
                actions = actions.push(button::destructive_secondary(
                    &t!("mod-room-folders-delete"),
                    idle.then_some(Message::Delete),
                ));
            }
            actions
        };
        lines
            .push(
                actions
                    .spacing(tokens.space.x2)
                    .wrap()
                    .vertical_spacing(tokens.space.x2),
            )
            .into()
    }

    fn settings(&self, tokens: &Tokens) -> Element<'_, Message> {
        let mut lines = column![note(tokens, t!("mod-room-folders-description"))]
            .spacing(tokens.space.x4)
            .width(Length::Fill);
        if self.failed {
            lines = lines.push(error_text(if self.folders.is_some() {
                t!("mod-room-folders-failed")
            } else {
                t!("mod-room-folders-unread")
            }));
        }
        let Some(folders) = &self.folders else {
            if !self.failed {
                lines = lines.push(note(tokens, t!("mod-room-folders-loading")));
            }
            return lines.into();
        };
        lines = lines.push(heading(tokens, t!("mod-room-folders-folders")));
        if folders.is_empty() {
            lines = lines.push(note(tokens, t!("mod-room-folders-none")));
        }
        for (place, folder) in folders.iter().enumerate() {
            lines = lines.push(self.folder_line(folder, place, folders.len(), tokens));
        }
        lines = lines.push(button::secondary(
            &t!("mod-room-folders-new"),
            self.can_add().then_some(Message::Edit(None)),
        ));
        if !self.can_add() {
            lines = lines.push(note(
                tokens,
                t!("mod-room-folders-full", count = FOLDERS_MAX.to_string()),
            ));
        }
        lines = lines
            .push(Space::new().height(tokens.space.x2))
            .push(heading(tokens, t!("mod-room-folders-labels")));
        if self.labels.is_empty() {
            lines = lines.push(note(tokens, t!("mod-room-folders-labels-none")));
        }
        for label in &self.labels {
            lines = lines.push(self.label_line(label, tokens));
        }
        lines.into()
    }

    /// A folder of the settings page: its name and how many rooms it holds, then its buttons.
    fn folder_line<'a>(
        &self,
        folder: &Folder,
        place: usize,
        len: usize,
        tokens: &Tokens,
    ) -> Element<'a, Message> {
        let id = folder.id;
        let name = streamer::name(&folder.name.0).into_owned();
        let rooms = self.count(id).map_or(0, |count| count.rooms);
        let move_button = |icon, label: String, up: bool, able: bool| {
            round_icon_button_labelled(
                icon,
                IconButtonSize::Medium,
                able.then_some(Message::Move(id, up)),
                &label,
                Position::Bottom,
            )
        };
        row![
            name_and_rooms(tokens, &name, rooms),
            move_button(
                Icon::ChevronUp,
                t!("mod-room-folders-up", name = name.as_str()),
                true,
                place > 0
            ),
            move_button(
                Icon::ChevronDown,
                t!("mod-room-folders-down", name = name.as_str()),
                false,
                place + 1 < len
            ),
            round_icon_button_labelled(
                Icon::Edit,
                IconButtonSize::Medium,
                Some(Message::Edit(Some(id))),
                &t!("mod-room-folders-edit-named", name = name.as_str()),
                Position::Bottom,
            ),
        ]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center)
        .into()
    }

    /// A label of the settings page: as [`Self::folder_line`], or its rename or its delete.
    fn label_line<'a>(&self, label: &Label, tokens: &Tokens) -> Element<'a, Message> {
        let id = label.id;
        let name = streamer::name(&label.name.0).into_owned();
        let rooms = self.rooms_with(id) as u64;
        if let Some((_, typed)) = self.renaming.as_ref().filter(|(of, _)| *of == id) {
            return column![
                add_line(
                    tokens,
                    &t!("mod-room-folders-label-hint"),
                    &t!("mod-room-folders-save"),
                    typed,
                    self.rename_problem(),
                    |typed| Message::RenameInput(FolderText(typed)),
                    Message::RenameSave,
                ),
                button::secondary(&t!("mod-room-folders-cancel"), Some(Message::LabelCancel)),
            ]
            .spacing(tokens.space.x2)
            .into();
        }
        if self.deleting_label == Some(id) {
            return column![
                text(t!(
                    "mod-room-folders-label-delete-question",
                    name = name,
                    count = rooms
                ))
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_primary),
                row![
                    button::destructive_primary(
                        &t!("mod-room-folders-label-delete"),
                        Some(Message::ConfirmDeleteLabel(id)),
                    ),
                    button::secondary(&t!("mod-room-folders-cancel"), Some(Message::LabelCancel)),
                ]
                .spacing(tokens.space.x2),
            ]
            .spacing(tokens.space.x2)
            .into();
        }
        row![
            name_and_rooms(tokens, &name, rooms),
            round_icon_button_labelled(
                Icon::Edit,
                IconButtonSize::Medium,
                Some(Message::Rename(id)),
                &t!("mod-room-folders-label-rename-named", name = name.as_str()),
                Position::Bottom,
            ),
            round_icon_button_labelled(
                Icon::Delete,
                IconButtonSize::Medium,
                Some(Message::DeleteLabel(id)),
                &t!("mod-room-folders-label-delete-named", name = name.as_str()),
                Position::Bottom,
            ),
        ]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center)
        .into()
    }
}

/// Why `name` is refused: empty (with an empty text), too long, or `taken`.
fn problem<'a>(
    name: &str,
    max_chars: u32,
    mut others: impl Iterator<Item = &'a FolderText>,
    taken: impl FnOnce() -> String,
) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return Some(String::new());
    }
    if name.chars().count() > max_chars as usize {
        return Some(t!(
            "mod-room-folders-name-long",
            count = max_chars.to_string()
        ));
    }
    let lower = name.to_lowercase();
    others
        .any(|other| other.0.to_lowercase() == lower)
        .then(taken)
}

/// Why `name` cannot be put on a room as a label. One that exists already can.
fn label_problem(name: &str) -> Option<String> {
    problem(name, LABEL_NAME_MAX_CHARS, std::iter::empty(), String::new)
}

/// A field and the button that takes what is typed. `problem` disables the button.
fn add_line<'a>(
    tokens: &Tokens,
    hint: &str,
    action: &str,
    typed: &str,
    problem: Option<String>,
    on_input: fn(String) -> Message,
    on_submit: Message,
) -> Element<'a, Message> {
    let mut field = text_field(None, typed, hint, on_input).on_submit(on_submit.clone());
    if let Some(problem) = problem.as_deref().filter(|problem| !problem.is_empty()) {
        field = field.error(problem);
    }
    row![
        Element::from(field),
        button::secondary(action, problem.is_none().then_some(on_submit)),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// A name on one line, with how many rooms are under it.
fn name_and_rooms<'a>(tokens: &Tokens, name: &str, rooms: u64) -> Element<'a, Message> {
    column![
        ellipsis(name)
            .emoji()
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_primary),
        note(tokens, t!("mod-room-folders-count", count = rooms)),
    ]
    .width(Length::Fill)
    .into()
}

fn heading<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .into()
}

fn note<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .into()
}

#[cfg(test)]
mod tests;
