//! The Image editor mod: its settings page. TODO what else it shows.

use core_api::extras::{ModEvt, ImageEditorCmd, ImageEditorEvt, ImageEditorSettings};
use core_api::{Area, Command, Event, ExtrasEvt, FeatureId, RequestId};
use iced::widget::column;
use iced::{Element, Length, Task};

use super::UiMod;
use crate::t;
use crate::theme::Tokens;
use crate::theme::fonts::text;
use crate::widgets::toggle::toggle;

/// State of the mod. What the user typed must not show in a `Debug`: write it by hand then.
#[derive(Debug, Default)]
pub struct State {
    /// The settings, as the core last answered or as changed since. `None` until the first answer.
    settings: Option<ImageEditorSettings>,
    /// The last request sent, while its answer is awaited: only that answer applies.
    awaited: Option<RequestId>,
    /// Whether the last request failed.
    failed: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// Messages of the mod.
#[derive(Clone, Debug)]
pub enum Message {
    /// The user switched the example setting.
    ToggleExample(bool),
}

impl UiMod for State {
    type Message = Message;
    const FEATURE: FeatureId = FeatureId::ImageEditor;
    const SETTINGS_PAGE: bool = true;

    fn feature_changed(&mut self, on: bool) {
        if on && self.settings.is_none() && self.awaited.is_none() {
            self.send(|request| ImageEditorCmd::GetSettings { request });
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
            Message::ToggleExample(example) => {
                let settings = ImageEditorSettings { example };
                self.settings = Some(settings.clone());
                self.send(|request| ImageEditorCmd::SetSettings { request, settings });
            }
        }
        Task::none()
    }

    fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    fn settings_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let colours = &tokens.colors;
        let mut lines = column![
            text(t!("mod-image-editor-description"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary),
            toggle(
                t!("mod-image-editor-example"),
                self.settings.as_ref().is_some_and(|settings| settings.example),
                self.settings.as_ref().map(|_| Message::ToggleExample),
            ),
        ]
        .spacing(tokens.space.x4)
        .width(Length::Fill);
        if self.settings.is_none() && !self.failed {
            lines = lines.push(
                text(t!("mod-image-editor-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary),
            );
        }
        if self.failed {
            lines = lines.push(
                text(t!("mod-image-editor-failed"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_critical_primary),
            );
        }
        lines.into()
    }
}

impl State {
    /// Queues a command, whose answer becomes the awaited one.
    fn send(&mut self, command: impl FnOnce(RequestId) -> ImageEditorCmd) {
        let request = RequestId::next();
        self.awaited = Some(request);
        self.failed = false;
        self.outbox.push(command(request).into());
    }
}
