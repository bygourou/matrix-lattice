//! The Image editor mod: the editor opened on a picture of the composer, and its settings.
//!
//! The mod changes an `image_edit::Edit`, plain data: the composer makes the edited file from it
//! (`widgets::composer::State::apply_edit`). Reading the picture and drawing the preview run on the
//! blocking pool. The picture never goes to the core from here.
//!
//! The app shows [`State::view`] over the whole window from [`Intent::OpenImageEditor`] to
//! [`Intent::CloseImageEditor`], and gives [`Intent::ApplyImageEdit`] to the composer.

use std::sync::Arc;

use core_api::extras::{ImageEditorCmd, ImageEditorEvt, ImageEditorSettings, ModEvt};
use core_api::{Area, Command, Event, ExtrasEvt, FeatureId, RequestId};
use iced::keyboard::{self, Key};
use iced::{Element, Task};

use super::super::Intent;
use super::super::autocorrect::ComposerSlot;
use super::UiMod;
use crate::image_edit::codec::{self, Opened, Preview, Refusal};
use crate::theme::Tokens;
use crate::widgets::composer::EditSource;
use crate::widgets::image_surface;

mod editor;
#[cfg(test)]
mod tests;
mod view;

use editor::{Editor, Made};
pub use editor::{Ratio, Thickness, ToolKind};
pub use view::PANEL;

/// State of the mod.
#[derive(Debug, Default)]
pub struct State {
    /// The settings, as the core last answered or as changed since. `None` until the first answer.
    settings: Option<ImageEditorSettings>,
    /// The last request sent, while its answer is awaited: only that answer applies.
    awaited: Option<RequestId>,
    /// Whether the last request failed.
    failed: bool,
    /// Whether the feature is on.
    on: bool,
    /// The picture open.
    session: Option<Session>,
    /// The number of the next session: a late answer cannot reach another picture.
    next: u64,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Requests of the mod to the app.
    intents: Vec<Intent>,
}

/// A picture open in the editor.
#[derive(Debug)]
struct Session {
    number: u64,
    /// The composer and the attachment it is from.
    slot: ComposerSlot,
    id: u64,
    source: EditSource,
    phase: Phase,
}

#[derive(Debug)]
enum Phase {
    /// The picture is being read.
    Opening,
    /// It cannot be edited.
    Refused(Refusal),
    /// It is shown.
    Open(Box<Editor>),
}

/// Messages of the mod.
#[derive(Clone, Debug)]
pub enum Message {
    /// The user switched the opening on a pasted picture.
    OpenOnPaste(bool),
    /// The user chose the tool the editor starts with: whether it pixelates.
    StartPixelated(bool),
    /// The user chose Edit on the attachment `.1` of a composer.
    Open(ComposerSlot, u64, EditSource),
    /// The picture of a session was read, with its first preview.
    Opened(u64, Result<Box<(Opened, Preview)>, Refusal>),
    /// A preview of a session was made.
    Previewed(u64, Result<Box<Made>, Refusal>),
    /// The user did something on the picture.
    Surface(image_surface::Event),
    /// The user chose a tool.
    Tool(ToolKind),
    /// The user chose a colour: its place in `theme::ink::INKS`.
    Ink(usize),
    /// The user chose how thick the lines are.
    Thickness(Thickness),
    /// The user chose the shape of the crop.
    Ratio(Ratio),
    /// The user chose to keep the whole picture.
    KeepAll,
    /// The user turned the picture left or right.
    RotateLeft,
    /// See [`Message::RotateLeft`].
    RotateRight,
    /// The user mirrored the picture, left to right or top to bottom.
    FlipAcross,
    /// See [`Message::FlipAcross`].
    FlipDown,
    /// The user took the last change back.
    Undo,
    /// The user made it again.
    Redo,
    /// The user went back to the picture as it was picked.
    Reset,
    /// The user ended the edits.
    Done,
    /// Escape, or the Cancel button: asks first when something would be lost.
    Leave,
    /// The user chose to lose the changes.
    Discard,
    /// The user chose to go on.
    KeepEditing,
}

impl UiMod for State {
    type Message = Message;
    const FEATURE: FeatureId = FeatureId::ImageEditor;
    const SETTINGS_PAGE: bool = true;

    fn feature_changed(&mut self, on: bool) {
        self.on = on;
        if on && self.settings.is_none() && self.awaited.is_none() {
            self.send(|request| ImageEditorCmd::GetSettings { request });
        }
        if !on {
            self.close();
        }
    }

    fn on_event(&mut self, event: &Event) {
        match event {
            Event::Extras(ExtrasEvt::Mod(ModEvt::ImageEditor(ImageEditorEvt::Settings {
                request,
                settings,
            }))) if *request == self.awaited => {
                self.awaited = None;
                self.settings = Some(settings.clone());
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.awaited == Some(*request) => {
                self.awaited = None;
                // A failed read is not tried again; a failed change shows the stored settings.
                if self.settings.take().is_some() {
                    self.send(|request| ImageEditorCmd::GetSettings { request });
                }
                self.failed = true;
            }
            _ => {}
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenOnPaste(on) => self.set(|settings| settings.open_on_paste = on),
            Message::StartPixelated(on) => self.set(|settings| settings.pixelate = on),
            Message::Open(slot, id, source) => return self.open(slot, id, source),
            Message::Opened(number, result) => {
                let pixelate = self.current_settings().pixelate;
                if let Some(session) = self.session_of(number) {
                    session.phase = match result {
                        Ok(read) => {
                            let (opened, preview) = *read;
                            let edit = session.source.edit.as_ref().clone();
                            Phase::Open(Box::new(Editor::new(opened, preview, edit, pixelate)))
                        }
                        Err(refusal) => Phase::Refused(refusal),
                    };
                }
            }
            Message::Previewed(number, result) => {
                let Some(session) = self.session_of(number) else {
                    return Task::none();
                };
                let Phase::Open(editor) = &mut session.phase else {
                    return Task::none();
                };
                match result {
                    Ok(made) => editor.previewed(*made),
                    // What is shown would no longer be what is sent.
                    Err(refusal) => session.phase = Phase::Refused(refusal),
                }
            }
            Message::Done => self.done(),
            Message::Leave => self.leave(),
            Message::Discard => self.close(),
            message => {
                if let Some(session) = &mut self.session
                    && let Phase::Open(editor) = &mut session.phase
                {
                    editor.update(message);
                }
            }
        }
        self.refresh()
    }

    fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    fn settings_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        self.page(tokens)
    }
}

impl State {
    /// Whether the feature is on: the pictures of the composers have an Edit button.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Whether the editor opens by itself on a pasted picture.
    pub fn opens_on_paste(&self) -> bool {
        self.on && self.current_settings().open_on_paste
    }

    /// The composer and the attachment of the picture open.
    pub fn target(&self) -> Option<(ComposerSlot, u64)> {
        self.session
            .as_ref()
            .map(|session| (session.slot, session.id))
    }

    /// Whether the picture open has changes that closing would lose.
    pub fn has_changes(&self) -> bool {
        matches!(
            self.session.as_ref().map(|session| &session.phase),
            Some(Phase::Open(editor)) if editor.is_changed()
        )
    }

    /// Closes the editor, whatever was changed: the picture stays as it was in the composer.
    pub fn close(&mut self) {
        if let Some(session) = self.session.take() {
            self.intents.push(Intent::CloseImageEditor(session.slot));
        }
    }

    /// Opens a picture at once, without the runtime the tasks need. For fixtures and tests.
    pub fn open_now(&mut self, source: EditSource) {
        let _ = self.open(ComposerSlot::Room, 0, source.clone());
        let result = read(&source);
        let number = self.next.wrapping_sub(1);
        let _ = self.update(Message::Opened(number, result));
        self.settle();
    }

    /// Makes the preview of the changes at once. For fixtures and tests.
    pub fn settle(&mut self) {
        if let Some(session) = &mut self.session
            && let Phase::Open(editor) = &mut session.phase
        {
            editor.settle(&session.source.original);
        }
    }

    fn current_settings(&self) -> ImageEditorSettings {
        self.settings.clone().unwrap_or_default()
    }

    fn session_of(&mut self, number: u64) -> Option<&mut Session> {
        self.session
            .as_mut()
            .filter(|session| session.number == number)
    }

    fn open(&mut self, slot: ComposerSlot, id: u64, source: EditSource) -> Task<Message> {
        if !self.on || self.session.is_some() {
            return Task::none();
        }
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        self.session = Some(Session {
            number,
            slot,
            id,
            source: source.clone(),
            phase: Phase::Opening,
        });
        self.intents.push(Intent::OpenImageEditor);
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || read(&source))
                    .await
                    .unwrap_or(Err(Refusal::Damaged))
            },
            move |result| Message::Opened(number, result),
        )
    }

    /// Gives the edits to the composer and closes. Nothing changed: the attachment stays as it is.
    fn done(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        if let Phase::Open(editor) = &session.phase
            && editor.is_changed()
        {
            self.intents.push(Intent::ApplyImageEdit {
                slot: session.slot,
                id: session.id,
                edit: Arc::new(editor.edit().clone()),
            });
        }
        self.close();
    }

    fn leave(&mut self) {
        match self.session.as_mut().map(|session| &mut session.phase) {
            // Escape on the question goes back to the picture: a second press loses nothing.
            Some(Phase::Open(editor)) if editor.is_asking() => editor.ask(false),
            Some(Phase::Open(editor)) if editor.is_changed() => editor.ask(true),
            _ => self.close(),
        }
    }

    /// Starts the preview of what changed, unless one is being made.
    fn refresh(&mut self) -> Task<Message> {
        let Some(session) = &mut self.session else {
            return Task::none();
        };
        match &mut session.phase {
            Phase::Open(editor) => editor.refresh(session.number, &session.source.original),
            _ => Task::none(),
        }
    }

    /// Changes the settings and stores them.
    fn set(&mut self, change: impl FnOnce(&mut ImageEditorSettings)) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        change(settings);
        let settings = settings.clone();
        self.send(|request| ImageEditorCmd::SetSettings { request, settings });
    }

    /// Queues a command, whose answer becomes the awaited one.
    fn send(&mut self, command: impl FnOnce(RequestId) -> ImageEditorCmd) {
        let request = RequestId::next();
        self.awaited = Some(request);
        self.failed = false;
        self.outbox.push(command(request).into());
    }
}

/// Reads a picture and makes its first preview.
fn read(source: &EditSource) -> Result<Box<(Opened, Preview)>, Refusal> {
    let bytes = source.original.data.as_slice();
    let opened = codec::open(bytes)?;
    let preview = codec::preview(&opened, bytes, &source.edit, false)?;
    Ok(Box::new((opened, preview)))
}

/// The keys of the editor, while it is open. A key a control took (Enter on a button) is not one,
/// except to take a change back.
pub fn key_shortcut(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    if modifiers.command() {
        return match key.as_ref() {
            Key::Character("z" | "Z") if modifiers.shift() => Some(Message::Redo),
            Key::Character("z" | "Z") => Some(Message::Undo),
            Key::Character("y" | "Y") => Some(Message::Redo),
            Key::Named(keyboard::key::Named::Enter) => Some(Message::Done),
            _ => None,
        };
    }
    if status == iced::event::Status::Captured || modifiers.alt() || modifiers.logo() {
        return None;
    }
    match key.as_ref() {
        Key::Named(keyboard::key::Named::Enter) => Some(Message::Done),
        Key::Character(key) => ToolKind::ALL
            .into_iter()
            .find(|tool| key.eq_ignore_ascii_case(tool.key()))
            .map(Message::Tool),
        _ => None,
    }
}
