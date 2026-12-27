//! The extras screen with a fake core behind it, for the pages of the mods: a page gives what the
//! core would answer to its own commands, and nothing else.

use std::collections::BTreeSet;

use core_api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId};
use iced::Element;
use ui::app;
use ui::screens::extras::{Intent, Message, SettingsPage, State, mods};

use crate::registry::{PageMsg, PageView};

/// The core's answers to the commands of the page's mod: the event, or `None` to leave the command
/// without an answer (a loading state). Reads and switches of the features are answered already.
type Answer = Box<dyn FnMut(ExtrasCmd) -> Option<Event>>;

/// A gallery page of the extras screen. The commands the screen queues are answered at once and
/// logged, and so are its intents.
pub struct FakeExtrasCore {
    state: State,
    features: BTreeSet<FeatureId>,
    answer: Answer,
    /// Whether the page shows the extras dialog instead of the settings.
    dialog: bool,
    log: Vec<String>,
}

impl FakeExtrasCore {
    /// The screen of an account that has `features` on, on the Features page.
    pub fn new(
        features: impl IntoIterator<Item = FeatureId>,
        answer: impl FnMut(ExtrasCmd) -> Option<Event> + 'static,
    ) -> Self {
        let mut page = Self {
            state: State::default(),
            features: features.into_iter().collect(),
            answer: Box::new(answer),
            dialog: false,
            log: Vec::new(),
        };
        page.state.init();
        page.settle();
        page
    }

    /// The state of the screen, for a page that draws the entries of its mod.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// The state of the screen, for a page that opens something its messages open with a task.
    pub fn state_mut(&mut self) -> &mut State {
        &mut self.state
    }

    /// Opens the settings page of a mod.
    pub fn open(&mut self, page: mods::Page) {
        self.apply(Message::SelectPage(SettingsPage::Mod(page)));
    }

    /// Gives an event the core pushes without a command, then answers what it queued.
    pub fn push(&mut self, event: &Event) {
        self.state.on_event(event);
        self.settle();
    }

    /// Applies a message of the screen or of a mod, then answers what it queued.
    pub fn apply(&mut self, message: impl Into<Message>) {
        let _ = self.state.update(message.into());
        self.settle();
    }

    /// Answers the queued commands until nothing is left: an answer can queue a command. An intent
    /// that opens or closes the extras dialog does so here too.
    fn settle(&mut self) {
        // The app makes the previews of the image editor with tasks: the gallery runs none.
        self.state.image_editor_mut().settle();
        loop {
            for intent in self.state.take_intents() {
                self.log.push(format!("intent: {intent:?}"));
                match intent {
                    Intent::OpenOverlay => self.dialog = true,
                    Intent::CloseOverlay => {
                        self.dialog = false;
                        self.state.overlay_closed();
                    }
                    _ => {}
                }
            }
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            for command in commands {
                self.log.push(format!("cmd: {command:?}"));
                if let Command::Extras(command) = command
                    && let Some(event) = self.answer(command)
                {
                    self.state.on_event(&event);
                }
            }
        }
    }

    fn answer(&mut self, command: ExtrasCmd) -> Option<Event> {
        let request = match command {
            ExtrasCmd::GetFeatures { request } => request,
            ExtrasCmd::SetFeature {
                request,
                feature,
                enabled,
            } => {
                if enabled {
                    self.features.insert(feature);
                } else {
                    self.features.remove(&feature);
                }
                request
            }
            command => return (self.answer)(command),
        };
        Some(Event::Extras(ExtrasEvt::Features {
            request: Some(request),
            enabled: self.features.iter().copied().collect(),
        }))
    }
}

/// The core's refusal of `request`.
pub fn refused(request: RequestId) -> Event {
    Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

impl PageView for FakeExtrasCore {
    fn view(&self) -> Element<'_, PageMsg> {
        if let Some(editor) = self.state.mods().image_editor.view() {
            // Over the whole window, as the app shows it.
            editor.map(|message| PageMsg::new(Message::from(message)))
        } else if self.dialog {
            self.state.overlay_view().map(PageMsg::new)
        } else {
            self.state.view().map(PageMsg::new)
        }
    }

    fn update(&mut self, msg: &PageMsg) {
        if let Some(app::Message::Extras(message)) = msg.downcast::<app::Message>() {
            self.apply(message.clone());
        } else if let Some(message) = msg.downcast::<Message>() {
            self.apply(message.clone());
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}
