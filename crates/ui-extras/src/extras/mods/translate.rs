//! The Translate mod: a message translated under itself, a draft translated in a dialog, and the
//! settings of the service.
//!
//! Text is sent on a click only. The core refuses to send it to a server the user did not agree to
//! and says so: the dialog then names the host and asks. The translations are kept in memory, with
//! the text they are of: [`State::message_changed`] drops one when its message is edited or
//! removed, and the reset at logout drops them all.
//!
//! What the user typed, the messages and the translations are in types whose `Debug` hides them.

use core_api::extras::{
    ModEvt, Secret, TranslateAddress, TranslateCmd, TranslateConsent, TranslateEvt,
    TranslateFailure, TranslateKey, TranslateLanguage, TranslateOptions, TranslateProvider,
    TranslateService, TranslateSettings, TranslateText,
};
use core_api::timeline::{EventItem, MessageKind, TimelineContent};
use core_api::{Area, Command, Event, EventId, ExtrasEvt, FeatureId, RequestId, RoomId};
use iced::{Element, Task};

use super::super::Intent;
use super::{Page, UiMod};
use crate::i18n;
use crate::t;
use crate::theme::Tokens;

#[cfg(test)]
mod tests;
mod view;

/// The most translations kept: past it, the oldest is dropped.
const MAX_KEPT: usize = 200;

/// The text of a message that can be translated: a text, an emote or a notice. The name of a file
/// is not one.
pub fn text_of(event: &EventItem) -> Option<&str> {
    match &event.content {
        TimelineContent::Message(message) => match message.kind {
            MessageKind::Text | MessageKind::Emote | MessageKind::Notice => Some(&message.body),
            _ => None,
        },
        _ => None,
    }
}

/// State of the mod.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the feature is on.
    on: bool,
    /// The settings, as the core last answered or as changed since. `None` until the first answer.
    settings: Option<TranslateSettings>,
    /// The last read or change of the settings: only its answer applies.
    latest: Option<RequestId>,
    /// Whether the last change of the options, or the read, failed.
    failed: bool,
    /// The form of the service.
    form: Form,
    /// The messages translated or being translated, oldest first.
    messages: Vec<Entry>,
    /// The draft of the dialog.
    draft: Option<Draft>,
    /// What the dialog asks a consent for.
    asking: Option<(Subject, TranslateConsent)>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Requests of the mod to the app.
    intents: Vec<Intent>,
}

/// The form of the service, as typed.
#[derive(Debug, Default)]
struct Form {
    provider: TranslateProvider,
    address: TranslateAddress,
    model: TranslateAddress,
    /// `None` while the field is empty: the stored key, if any, is then kept.
    key: Option<Secret>,
    /// Whether the user changed something since the settings were shown.
    edited: bool,
    /// The save awaiting its answer.
    saving: Option<RequestId>,
    /// Why the last save failed.
    problem: Option<Problem>,
    /// Whether the last save succeeded, until the next edit.
    saved: bool,
}

/// A message and its translation.
#[derive(Debug)]
struct Entry {
    room: RoomId,
    event: EventId,
    /// The text sent, to know when the message is edited.
    source: TranslateText,
    target: String,
    phase: Phase,
    /// Whether it shows under the message.
    shown: bool,
}

/// The draft of a composer and its translation, in the dialog.
#[derive(Debug)]
struct Draft {
    room: RoomId,
    thread: Option<EventId>,
    source: TranslateText,
    /// The language chosen, empty until one is.
    target: String,
    /// `None` until the user asks for it.
    phase: Option<Phase>,
}

/// Where a translation is.
#[derive(Debug)]
enum Phase {
    /// Its answer is awaited.
    Loading(RequestId),
    /// Nothing was sent: the user must agree first.
    Consent(TranslateConsent),
    /// Translated.
    Done(Translated),
    /// Failed.
    Failed(Problem),
}

/// A translation, as the core gave it.
#[derive(Clone, Debug)]
struct Translated {
    text: TranslateText,
    source: Option<String>,
    host: TranslateAddress,
}

/// Why something failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    /// A reason the user can act on.
    Known(TranslateFailure),
    /// The store, the keyring or the account.
    Other,
}

/// What a consent is for.
#[derive(Clone, Debug, PartialEq)]
enum Subject {
    Message(RoomId, EventId),
    Draft,
}

/// Messages of the mod.
#[derive(Clone, Debug)]
pub enum Message {
    /// The user chose Translate on a message whose text is this one, or Try again under it.
    Translate(RoomId, EventId, TranslateText),
    /// The user chose Show original, Cancel or Dismiss under a message.
    ShowOriginal(RoomId, EventId),
    /// The user chose to read the question on the consent again, under a message.
    Review(RoomId, EventId),
    /// The user agreed to send the text to the host of the dialog.
    Agree,
    /// The user closed the dialog by its Cancel button.
    Cancel,
    /// The user chose Translate in the composer of a room, or of a thread of it.
    OpenDraft(RoomId, Option<EventId>, TranslateText),
    /// The user chose the language of the draft.
    DraftTarget(String),
    /// The user chose Translate in the dialog.
    TranslateDraft,
    /// The user chose Replace my draft.
    ReplaceDraft,
    /// The user chose Open settings.
    OpenSettings,
    /// The user chose a provider in the form.
    Provider(TranslateProvider),
    /// The user typed the address.
    Address(TranslateAddress),
    /// The user typed the model.
    Model(TranslateAddress),
    /// The user typed the API key.
    Key(Secret),
    /// The user saved the form.
    Save,
    /// The user chose Remove key.
    RemoveKey,
    /// The user chose Remove this service.
    Forget,
    /// The user chose the language of the messages.
    Target(String),
    /// The user chose the language of the drafts, in the settings.
    DraftLanguage(String),
    /// The user switched the entry of the message menu.
    MessageMenu(bool),
    /// The user switched the button of the composer.
    ComposerButton(bool),
}

impl UiMod for State {
    type Message = Message;
    const FEATURE: FeatureId = FeatureId::Translate;
    const SETTINGS_PAGE: bool = true;

    /// Off: the translations go away, and the answers awaited are ignored.
    fn feature_changed(&mut self, on: bool) {
        self.on = on;
        if on {
            if self.settings.is_none() && self.latest.is_none() {
                self.change(|request| TranslateCmd::GetSettings { request });
            }
        } else {
            self.messages.clear();
            self.draft = None;
            self.asking = None;
        }
    }

    fn on_event(&mut self, event: &Event) {
        match event {
            Event::Extras(ExtrasEvt::Mod(ModEvt::Translate(event))) => self.on_answer(event),
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } => self.on_failure(*request, Problem::Other),
            _ => {}
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Translate(room, event, text) => self.translate_message(room, event, text),
            Message::ShowOriginal(room, event) => self.show_original(&room, &event),
            Message::Review(room, event) => {
                let consent = match self.entry(&room, &event).map(|entry| &entry.phase) {
                    Some(Phase::Consent(consent)) => consent.clone(),
                    _ => return Task::none(),
                };
                self.ask(Subject::Message(room, event), consent);
            }
            Message::Agree => self.agree(),
            Message::Cancel => self.intents.push(Intent::CloseOverlay),
            Message::OpenDraft(room, thread, source) => {
                if self.on && draft_ready(&source.0) {
                    self.open_draft(room, thread, source);
                }
            }
            Message::DraftTarget(target) => {
                if let Some(draft) = &mut self.draft {
                    draft.target.clone_from(&target);
                    draft.phase = None;
                    self.set_options(|options| options.draft_target = target);
                }
            }
            Message::TranslateDraft => self.send_draft(None),
            Message::ReplaceDraft => self.replace_draft(),
            Message::OpenSettings => {
                self.intents.push(Intent::CloseOverlay);
                self.intents.push(Intent::OpenModSettings(Page::Translate));
            }
            Message::Provider(provider) => self.choose_provider(provider),
            Message::Address(address) => {
                self.form.address = address;
                self.form.touched();
            }
            Message::Model(model) => {
                self.form.model = model;
                self.form.touched();
            }
            Message::Key(key) => {
                self.form.key = Some(key).filter(|key| !key.0.trim().is_empty());
                self.form.touched();
            }
            Message::Save => {
                let service = TranslateService {
                    provider: self.form.provider,
                    address: self.form.address.clone(),
                    model: self.form.model.clone(),
                };
                let key = match &self.form.key {
                    Some(key) => TranslateKey::Set(key.clone()),
                    None => TranslateKey::Keep,
                };
                if self.save(|request| TranslateCmd::SetService {
                    request,
                    service,
                    key,
                }) {
                    self.form.edited = false;
                }
            }
            Message::RemoveKey => {
                if let Some(settings) = &self.settings {
                    let service = settings.service.clone();
                    self.save(|request| TranslateCmd::SetService {
                        request,
                        service,
                        key: TranslateKey::Remove,
                    });
                }
            }
            Message::Forget => {
                if self.save(|request| TranslateCmd::ForgetService { request }) {
                    self.form.edited = false;
                }
            }
            Message::Target(target) => self.set_options(|options| options.target = target),
            Message::DraftLanguage(target) => {
                self.set_options(|options| options.draft_target = target);
            }
            Message::MessageMenu(on) => self.set_options(|options| options.message_menu = on),
            Message::ComposerButton(on) => {
                self.set_options(|options| options.composer_button = on);
            }
        }
        Task::none()
    }

    fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    fn settings_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        self.page_view(tokens)
    }

    fn dialog_title(&self) -> String {
        match &self.asking {
            Some((_, consent)) => t!(
                "mod-translate-consent-title",
                host = consent.host.0.as_str()
            ),
            None => t!("mod-translate-draft-title"),
        }
    }

    fn dialog_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        self.dialog(tokens)
    }

    /// Closed without an answer: the text is not sent, and nothing more is shown.
    fn dialog_closed(&mut self) {
        if let Some((Subject::Message(room, event), _)) = self.asking.take() {
            self.forget_message(&room, &event);
        }
        self.draft = None;
    }
}

impl Form {
    /// The form of the service stored.
    fn of(settings: &TranslateSettings) -> Self {
        let service = settings.service.clone();
        Self {
            provider: service.provider,
            address: service.address,
            model: service.model,
            ..Self::default()
        }
    }

    /// Notes an edit: the note of the last save goes away.
    fn touched(&mut self) {
        self.edited = true;
        self.saved = false;
        self.problem = None;
    }
}

/// Whether a draft can be translated: it has text, and is not a slash command.
pub fn draft_ready(text: &str) -> bool {
    let text = text.trim_start();
    !text.is_empty() && (!text.starts_with('/') || text.starts_with("//"))
}

/// The language of the app, English when no service has it.
fn app_language() -> &'static str {
    TranslateLanguage::find(i18n::current_language()).map_or("en", |language| language.code)
}

impl State {
    /// Whether the message menu has the entry.
    pub fn in_message_menu(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.options.message_menu)
    }

    /// Whether the composer has the button.
    pub fn in_composer(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.options.composer_button)
    }

    /// Whether something shows under the message.
    pub fn is_shown(&self, room: &RoomId, event: &EventId) -> bool {
        self.entry(room, event).is_some_and(|entry| entry.shown)
    }

    /// The messages of a room with a translation, asked or done: the app tells their current text
    /// with [`State::message_changed`].
    pub fn messages_in(&self, room: &RoomId) -> Vec<EventId> {
        self.messages
            .iter()
            .filter(|entry| entry.room == *room)
            .map(|entry| entry.event.clone())
            .collect()
    }

    /// Drops the translation of a message whose text is no longer the one translated: it was
    /// edited or removed (`None`).
    pub fn message_changed(&mut self, room: &RoomId, event: &EventId, text: Option<&str>) {
        let changed = self
            .entry(room, event)
            .is_some_and(|entry| text != Some(entry.source.0.as_str()));
        if !changed {
            return;
        }
        self.forget_message(room, event);
        let subject = Subject::Message(room.clone(), event.clone());
        if self.asking.as_ref().is_some_and(|(of, _)| *of == subject) {
            self.asking = None;
            self.intents.push(Intent::CloseOverlay);
        }
    }

    fn entry(&self, room: &RoomId, event: &EventId) -> Option<&Entry> {
        self.messages
            .iter()
            .find(|entry| entry.room == *room && entry.event == *event)
    }

    fn entry_mut(&mut self, room: &RoomId, event: &EventId) -> Option<&mut Entry> {
        self.messages
            .iter_mut()
            .find(|entry| entry.room == *room && entry.event == *event)
    }

    fn forget_message(&mut self, room: &RoomId, event: &EventId) {
        self.messages
            .retain(|entry| entry.room != *room || entry.event != *event);
    }

    /// The language messages are translated to.
    fn target(&self) -> String {
        match &self.settings {
            Some(settings) if !settings.options.target.is_empty() => {
                settings.options.target.clone()
            }
            _ => app_language().to_owned(),
        }
    }

    /// Shows the translation of a message: the one kept, else a new one. One request at a time per
    /// message.
    fn translate_message(&mut self, room: RoomId, event: EventId, source: TranslateText) {
        if !self.on {
            return;
        }
        let target = self.target();
        if let Some(entry) = self.entry_mut(&room, &event)
            && entry.source == source
            && entry.target == target
        {
            match entry.phase {
                Phase::Loading(_) => return,
                Phase::Done(_) => {
                    entry.shown = true;
                    return;
                }
                Phase::Consent(_) | Phase::Failed(_) => {}
            }
        }
        self.forget_message(&room, &event);
        let request = self.send(&room, &source, &target, None);
        if self.messages.len() >= MAX_KEPT {
            self.messages.remove(0);
        }
        self.messages.push(Entry {
            room,
            event,
            source,
            target,
            phase: Phase::Loading(request),
            shown: true,
        });
    }

    /// Hides a translation, which is kept; anything else under the message is dropped, and the
    /// answer awaited is then ignored.
    fn show_original(&mut self, room: &RoomId, event: &EventId) {
        match self.entry_mut(room, event) {
            Some(entry) if matches!(entry.phase, Phase::Done(_)) => entry.shown = false,
            _ => self.forget_message(room, event),
        }
    }

    /// Opens the dialog of the draft. The click asked for the translation: it starts at once when
    /// the language is known, from the settings or the last time.
    fn open_draft(&mut self, room: RoomId, thread: Option<EventId>, source: TranslateText) {
        let target = self
            .settings
            .as_ref()
            .map(|settings| settings.options.draft_target.clone())
            .unwrap_or_default();
        self.asking = None;
        self.draft = Some(Draft {
            room,
            thread,
            source,
            target,
            phase: None,
        });
        self.send_draft(None);
        self.intents.push(Intent::OpenModDialog(Page::Translate));
    }

    /// Asks for the translation of the draft, once a language is chosen.
    fn send_draft(&mut self, consent: Option<TranslateConsent>) {
        let Some(draft) = &self.draft else {
            return;
        };
        if draft.target.is_empty() || matches!(draft.phase, Some(Phase::Loading(_))) {
            return;
        }
        let (room, source, target) = (
            draft.room.clone(),
            draft.source.clone(),
            draft.target.clone(),
        );
        let request = self.send(&room, &source, &target, consent);
        if let Some(draft) = &mut self.draft {
            draft.phase = Some(Phase::Loading(request));
        }
    }

    /// Gives the translation to the composer in place of the draft, and closes the dialog.
    fn replace_draft(&mut self) {
        let Some(draft) = &self.draft else {
            return;
        };
        let Some(Phase::Done(done)) = &draft.phase else {
            return;
        };
        // The answer of a server must not turn a message into a command of the composer.
        let text = if done.text.0.starts_with('/') && !draft.source.0.starts_with('/') {
            format!("/{}", done.text.0)
        } else {
            done.text.0.clone()
        };
        self.intents.push(Intent::ReplaceDraft {
            room: draft.room.clone(),
            thread: draft.thread.clone(),
            old: draft.source.clone(),
            new: TranslateText(text),
        });
        self.intents.push(Intent::CloseOverlay);
    }

    /// Queues a translation.
    fn send(
        &mut self,
        room: &RoomId,
        text: &TranslateText,
        target: &str,
        consent: Option<TranslateConsent>,
    ) -> RequestId {
        let request = RequestId::next();
        let command = TranslateCmd::Translate {
            request,
            room: room.clone(),
            text: text.clone(),
            target: target.to_owned(),
            consent,
        };
        self.outbox.push(command.into());
        request
    }

    /// Asks the user to agree, in the dialog.
    fn ask(&mut self, subject: Subject, consent: TranslateConsent) {
        self.asking = Some((subject, consent));
        self.intents.push(Intent::OpenModDialog(Page::Translate));
    }

    /// The user agreed: the text is asked again, with the consent.
    fn agree(&mut self) {
        let Some((subject, consent)) = self.asking.take() else {
            return;
        };
        match subject {
            Subject::Draft => self.send_draft(Some(consent)),
            Subject::Message(room, event) => {
                self.intents.push(Intent::CloseOverlay);
                let Some(entry) = self.entry(&room, &event) else {
                    return;
                };
                let (source, target) = (entry.source.clone(), entry.target.clone());
                let request = self.send(&room, &source, &target, Some(consent));
                if let Some(entry) = self.entry_mut(&room, &event) {
                    entry.phase = Phase::Loading(request);
                }
            }
        }
    }

    /// The phase awaiting the answer to `request`, with what it is of. `None` for an answer that
    /// came too late: the message was edited, the dialog was closed, the account left.
    fn awaiting(&mut self, request: RequestId) -> Option<(Subject, &mut Phase)> {
        let awaits = |phase: &Phase| matches!(phase, Phase::Loading(sent) if *sent == request);
        if let Some(phase) = self.draft.as_mut().and_then(|draft| draft.phase.as_mut())
            && awaits(phase)
        {
            return Some((Subject::Draft, phase));
        }
        let entry = self
            .messages
            .iter_mut()
            .find(|entry| awaits(&entry.phase))?;
        let subject = Subject::Message(entry.room.clone(), entry.event.clone());
        Some((subject, &mut entry.phase))
    }

    fn on_answer(&mut self, event: &TranslateEvt) {
        match event {
            TranslateEvt::Settings { request, settings } => self.on_settings(*request, settings),
            TranslateEvt::Failed { request, failure } => {
                self.on_failure(*request, Problem::Known(*failure));
            }
            TranslateEvt::Translation {
                request,
                text,
                source,
                host,
            } => {
                if let Some((_, phase)) = self.awaiting(*request) {
                    *phase = Phase::Done(Translated {
                        text: text.clone(),
                        source: source.clone(),
                        host: host.clone(),
                    });
                }
            }
            TranslateEvt::ConsentNeeded { request, consent } => {
                let Some((subject, phase)) = self.awaiting(*request) else {
                    return;
                };
                *phase = Phase::Consent(consent.clone());
                // One question at a time: the others wait under their message.
                let busy =
                    self.asking.is_some() || (self.draft.is_some() && subject != Subject::Draft);
                if !busy {
                    self.ask(subject, consent.clone());
                }
            }
        }
    }

    fn on_settings(&mut self, request: Option<RequestId>, settings: &TranslateSettings) {
        let saved = request.is_some() && request == self.form.saving;
        if request.is_some() {
            if self.latest != request && !saved {
                return;
            }
        } else if self.latest.is_some() {
            // The answer awaited is newer than this push.
            return;
        }
        if saved && self.form.edited {
            // Typed on since the save: the form keeps what was typed.
            self.form.saving = None;
        } else if saved {
            self.form = Form::of(settings);
            self.form.saved = true;
        } else if !self.form.edited && self.form.saving.is_none() {
            let saved = self.form.saved;
            self.form = Form::of(settings);
            self.form.saved = saved;
        }
        if self.latest == request {
            self.latest = None;
            self.settings = Some(settings.clone());
        } else if let Some(shown) = &mut self.settings {
            // A change of the options is still awaited, and may have been stored before this save.
            shown.service = settings.service.clone();
            shown.has_key = settings.has_key;
        }
    }

    fn on_failure(&mut self, request: RequestId, problem: Problem) {
        if let Some((_, phase)) = self.awaiting(request) {
            *phase = Phase::Failed(problem);
            return;
        }
        let saving = self.form.saving == Some(request);
        if saving {
            self.form.saving = None;
            self.form.problem = Some(problem);
            // What was typed is not stored: it stays.
            self.form.edited = true;
        }
        if self.latest == Some(request) {
            self.latest = None;
            // A failed read is not tried again; after a failed change the stored settings show.
            if self.settings.is_some() {
                self.change(|request| TranslateCmd::GetSettings { request });
            }
            self.failed = !saving;
        }
    }

    /// Queues a read or a change of the settings, whose answer becomes the awaited one.
    fn change(&mut self, command: impl FnOnce(RequestId) -> TranslateCmd) -> RequestId {
        let request = RequestId::next();
        self.latest = Some(request);
        self.failed = false;
        self.outbox.push(command(request).into());
        request
    }

    /// Queues a change of the service, one at a time. Tells whether it did.
    fn save(&mut self, command: impl FnOnce(RequestId) -> TranslateCmd) -> bool {
        if self.settings.is_none() || self.form.saving.is_some() {
            return false;
        }
        self.form.saved = false;
        self.form.problem = None;
        self.form.saving = Some(self.change(command));
        true
    }

    /// Changes the options at once, and queues the change.
    fn set_options(&mut self, change: impl FnOnce(&mut TranslateOptions)) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        change(&mut settings.options);
        let options = settings.options.clone();
        self.change(|request| TranslateCmd::SetOptions { request, options });
    }

    /// Shows the form of another provider: the stored values for the stored one, else empty, so
    /// that a key typed for one service is never saved for another.
    fn choose_provider(&mut self, provider: TranslateProvider) {
        if self.form.provider == provider {
            return;
        }
        let stored = self
            .settings
            .as_ref()
            .filter(|settings| settings.service.provider == provider);
        let saving = self.form.saving;
        self.form = stored.map(Form::of).unwrap_or_default();
        self.form.provider = provider;
        self.form.saving = saving;
        self.form.touched();
    }
}
