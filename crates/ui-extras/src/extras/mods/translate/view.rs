//! What the Translate mod shows: under a message, in its dialog, and in the settings.

use core_api::extras::{TRANSLATE_LANGUAGES, TRANSLATE_MAX_CHARS};
use iced::widget::{column, row};
use iced::{Alignment, Length};

use super::*;
use crate::theme::{self, fonts, fonts::text};
use crate::widgets::button;
use crate::widgets::dropdown::dropdown;
use crate::widgets::error_text::error_text;
use crate::widgets::radio::radio_group;
use crate::widgets::rich_text::plain_selectable;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;
use crate::widgets::toggle::toggle;

/// The width of the language fields, in px.
const LANGUAGE_WIDTH: f32 = 280.0;

/// An option of a language field.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    code: &'static str,
    label: String,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// A field that chooses a language. `automatic` is the first option, for the empty code.
fn language_field<'a>(
    label: String,
    selected: &str,
    automatic: Option<String>,
    on_select: impl Fn(String) -> Message + 'a,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let mut choices: Vec<Choice> = automatic
        .map(|label| Choice { code: "", label })
        .into_iter()
        .collect();
    choices.extend(TRANSLATE_LANGUAGES.iter().map(|language| Choice {
        code: language.code,
        label: language.name.to_owned(),
    }));
    let selected = choices
        .iter()
        .find(|choice| choice.code == selected)
        .cloned();
    let field = dropdown(
        choices,
        selected,
        &t!("mod-translate-language-placeholder"),
        move |choice| on_select(choice.code.to_owned()),
    );
    column![
        text(label)
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_primary),
        iced::widget::container(field).max_width(LANGUAGE_WIDTH),
    ]
    .spacing(tokens.space.x1)
    .into()
}

/// The sentence that says what went wrong, and what to do.
fn problem_text(problem: Problem) -> String {
    let Problem::Known(failure) = problem else {
        return t!("mod-translate-error-other");
    };
    match failure {
        TranslateFailure::NotConfigured => t!("mod-translate-error-not-configured"),
        TranslateFailure::InvalidAddress => t!("mod-translate-error-invalid-address"),
        TranslateFailure::InsecureAddress => t!("mod-translate-error-insecure-address"),
        TranslateFailure::MissingModel => t!("mod-translate-error-missing-model"),
        TranslateFailure::MissingKey => t!("mod-translate-error-missing-key"),
        TranslateFailure::InvalidKey => t!("mod-translate-error-invalid-key"),
        TranslateFailure::BadKey => t!("mod-translate-error-bad-key"),
        TranslateFailure::Quota => t!("mod-translate-error-quota"),
        TranslateFailure::RateLimited => t!("mod-translate-error-rate-limited"),
        TranslateFailure::TooLong => {
            t!("mod-translate-error-too-long", max = TRANSLATE_MAX_CHARS)
        }
        TranslateFailure::NothingToTranslate => t!("mod-translate-error-nothing"),
        TranslateFailure::UnsupportedLanguage => t!("mod-translate-error-language"),
        TranslateFailure::Unreachable => t!("mod-translate-error-unreachable"),
        TranslateFailure::Timeout => t!("mod-translate-error-timeout"),
        TranslateFailure::WrongAddress => t!("mod-translate-error-wrong-address"),
        TranslateFailure::Server => t!("mod-translate-error-server"),
        TranslateFailure::UnexpectedAnswer => t!("mod-translate-error-answer"),
    }
}

/// What helps after a problem: the settings, another try, or nothing.
#[derive(PartialEq)]
enum Help {
    Settings,
    Retry,
    None,
}

fn help_for(problem: Problem) -> Help {
    let Problem::Known(failure) = problem else {
        return Help::Retry;
    };
    match failure {
        TranslateFailure::NotConfigured
        | TranslateFailure::InvalidAddress
        | TranslateFailure::InsecureAddress
        | TranslateFailure::MissingModel
        | TranslateFailure::MissingKey
        | TranslateFailure::InvalidKey
        | TranslateFailure::BadKey
        | TranslateFailure::UnsupportedLanguage
        | TranslateFailure::WrongAddress => Help::Settings,
        TranslateFailure::TooLong | TranslateFailure::NothingToTranslate => Help::None,
        TranslateFailure::Quota
        | TranslateFailure::RateLimited
        | TranslateFailure::Unreachable
        | TranslateFailure::Timeout
        | TranslateFailure::Server
        | TranslateFailure::UnexpectedAnswer => Help::Retry,
    }
}

/// Who translated, from which language when the server said it.
fn credit(done: &Translated, source: &TranslateText) -> String {
    let host = done.host.0.as_str();
    if done.text.0.trim() == source.0.trim() {
        return t!("mod-translate-same", host = host);
    }
    let from = done.source.as_deref().and_then(TranslateLanguage::find);
    match from {
        Some(language) => t!(
            "mod-translate-credit-from",
            host = host,
            language = language.name
        ),
        None => t!("mod-translate-credit", host = host),
    }
}

fn secondary<'a>(words: String, tokens: &Tokens) -> Element<'a, Message> {
    text(words)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .into()
}

fn body<'a>(words: String, tokens: &Tokens) -> Element<'a, Message> {
    text(words)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_primary)
        .into()
}

fn heading<'a>(words: String, tokens: &Tokens) -> Element<'a, Message> {
    text(words)
        .size(tokens.font.size_body_lg)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .into()
}

impl State {
    /// What shows under a message: its translation, or where it is. `None` without one.
    pub fn message_view(&self, room: &RoomId, event: &EventId) -> Option<Element<'_, Message>> {
        let entry = self.entry(room, event).filter(|entry| entry.shown)?;
        let tokens = theme::active();
        let space = &tokens.space;
        let link = |label: String, message: Message| button::link(&label, Some(message));
        let hide = Message::ShowOriginal(entry.room.clone(), entry.event.clone());
        let lines = match &entry.phase {
            Phase::Loading(_) => column![
                row![
                    secondary(t!("mod-translate-loading"), &tokens),
                    link(t!("mod-translate-cancel"), hide),
                ]
                .spacing(space.x3)
                .align_y(Alignment::Center)
            ],
            Phase::Consent(consent) => {
                let review = Message::Review(entry.room.clone(), entry.event.clone());
                let host = consent.host.0.as_str();
                column![
                    secondary(t!("mod-translate-waiting", host = host), &tokens),
                    row![
                        link(t!("mod-translate-review"), review),
                        link(t!("mod-translate-cancel"), hide),
                    ]
                    .spacing(space.x3),
                ]
            }
            Phase::Done(done) => column![
                plain_selectable(&done.text.0, tokens.colors.text_primary),
                row![
                    secondary(credit(done, &entry.source), &tokens),
                    link(t!("mod-translate-show-original"), hide),
                ]
                .spacing(space.x3)
                .align_y(Alignment::Center)
                .wrap(),
            ],
            Phase::Failed(problem) => {
                let retry = Message::Translate(
                    entry.room.clone(),
                    entry.event.clone(),
                    entry.source.clone(),
                );
                let help = match help_for(*problem) {
                    Help::Settings => Some(link(
                        t!("mod-translate-open-settings"),
                        Message::OpenSettings,
                    )),
                    Help::Retry => Some(link(t!("mod-translate-retry"), retry)),
                    Help::None => None,
                };
                let actions = row![]
                    .push(help)
                    .push(link(t!("mod-translate-dismiss"), hide))
                    .spacing(space.x3);
                let words = text(problem_text(*problem))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_critical_primary);
                column![words, actions]
            }
        };
        Some(lines.spacing(space.x1).width(Length::Fill).into())
    }

    /// The dialog: the question on the consent, else the draft.
    pub(super) fn dialog(&self, tokens: &Tokens) -> Element<'_, Message> {
        let content = match (&self.asking, &self.draft) {
            (Some((_, consent)), _) => consent_view(consent, tokens),
            (None, Some(draft)) => draft_view(draft, tokens),
            (None, None) => iced::widget::space().into(),
        };
        scroll::vertical(content).width(Length::Fill).into()
    }

    /// The settings page.
    pub(super) fn page_view(&self, tokens: &Tokens) -> Element<'_, Message> {
        let mut lines = column![secondary(t!("mod-translate-description"), tokens)]
            .spacing(tokens.space.x4)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill);
        lines = match &self.settings {
            None if self.failed => lines.push(error_text(t!("mod-translate-load-failed"))),
            None => lines.push(secondary(t!("mod-translate-settings-loading"), tokens)),
            Some(settings) => {
                let mut lines = lines
                    .push(self.service_form(settings, tokens))
                    .push(options_view(&settings.options, tokens));
                if self.failed {
                    lines = lines.push(error_text(t!("mod-translate-save-failed")));
                }
                lines
            }
        };
        scroll::vertical(lines).width(Length::Fill).into()
    }

    /// The service: its kind, its address, its model and its key, saved together.
    fn service_form(&self, settings: &TranslateSettings, tokens: &Tokens) -> Element<'_, Message> {
        let form = &self.form;
        let stored =
            settings.service.provider == form.provider && !settings.service.address.0.is_empty();
        let has_key = stored && settings.has_key;
        let problem = |of: &[TranslateFailure]| match form.problem {
            Some(Problem::Known(failure)) if of.contains(&failure) => {
                Some(problem_text(Problem::Known(failure)))
            }
            _ => None,
        };
        let (libre, deepl, openai) = (
            t!("mod-translate-provider-libretranslate"),
            t!("mod-translate-provider-deepl"),
            t!("mod-translate-provider-openai"),
        );
        let mut lines = column![
            heading(t!("mod-translate-service"), tokens),
            radio_group(
                &[
                    (TranslateProvider::LibreTranslate, libre.as_str()),
                    (TranslateProvider::DeepL, deepl.as_str()),
                    (TranslateProvider::OpenAiCompatible, openai.as_str()),
                ],
                Some(form.provider),
                Message::Provider,
            ),
        ]
        .spacing(tokens.space.x3);
        let openai = form.provider == TranslateProvider::OpenAiCompatible;
        if form.provider == TranslateProvider::DeepL {
            lines = lines.push(secondary(t!("mod-translate-deepl-help"), tokens));
        } else {
            let placeholder = if openai {
                "http://localhost:11434/v1"
            } else {
                "http://localhost:5000"
            };
            let field = text_field(
                Some(&t!("mod-translate-address")),
                &form.address.0,
                placeholder,
                |typed| Message::Address(TranslateAddress(typed)),
            )
            .on_submit(Message::Save);
            let wrong = problem(&[
                TranslateFailure::InvalidAddress,
                TranslateFailure::InsecureAddress,
            ]);
            lines = lines.push(match wrong {
                Some(words) => field.error(&words),
                None if openai => field.help(&t!("mod-translate-address-help-openai")),
                None => field.help(&t!("mod-translate-address-help")),
            });
        }
        if openai {
            let field = text_field(
                Some(&t!("mod-translate-model")),
                &form.model.0,
                &t!("mod-translate-model-placeholder"),
                |typed| Message::Model(TranslateAddress(typed)),
            )
            .on_submit(Message::Save);
            lines = lines.push(match problem(&[TranslateFailure::MissingModel]) {
                Some(words) => field.error(&words),
                None => field,
            });
        }
        let placeholder = if has_key {
            t!("mod-translate-key-stored")
        } else {
            String::new()
        };
        let key = text_field(
            Some(&if form.provider == TranslateProvider::DeepL {
                t!("mod-translate-key")
            } else {
                t!("mod-translate-key-optional")
            }),
            form.key.as_ref().map_or("", |key| key.0.as_str()),
            &placeholder,
            |typed| Message::Key(Secret(typed)),
        )
        .secure()
        .on_submit(Message::Save);
        let wrong = problem(&[TranslateFailure::MissingKey, TranslateFailure::InvalidKey]);
        lines = lines.push(match wrong {
            Some(words) => key.error(&words),
            None => key.help(&t!("mod-translate-key-help")),
        });
        let idle = form.saving.is_none();
        let mut actions = row![button::primary(
            &t!("mod-translate-save"),
            idle.then_some(Message::Save),
        )]
        .spacing(tokens.space.x2);
        if has_key && form.provider != TranslateProvider::DeepL {
            actions = actions.push(button::secondary(
                &t!("mod-translate-remove-key"),
                idle.then_some(Message::RemoveKey),
            ));
        }
        if stored {
            actions = actions.push(button::destructive_secondary(
                &t!("mod-translate-forget"),
                idle.then_some(Message::Forget),
            ));
        }
        lines = lines.push(actions.wrap());
        if form.saved {
            lines = lines.push(secondary(t!("mod-translate-saved"), tokens));
        }
        if form.problem == Some(Problem::Other) {
            lines = lines.push(error_text(t!("mod-translate-save-failed")));
        }
        lines.into()
    }
}

/// The languages, and where the mod shows.
fn options_view<'a>(options: &TranslateOptions, tokens: &Tokens) -> Element<'a, Message> {
    let app = TranslateLanguage::find(app_language()).map_or("", |language| language.name);
    column![
        heading(t!("mod-translate-languages"), tokens),
        language_field(
            t!("mod-translate-target"),
            &options.target,
            Some(t!("mod-translate-target-app", language = app)),
            Message::Target,
            tokens,
        ),
        language_field(
            t!("mod-translate-draft-target"),
            &options.draft_target,
            None,
            Message::DraftLanguage,
            tokens,
        ),
        heading(t!("mod-translate-places"), tokens),
        toggle(
            t!("mod-translate-place-menu"),
            options.message_menu,
            Some(Message::MessageMenu),
        ),
        toggle(
            t!("mod-translate-place-composer"),
            options.composer_button,
            Some(Message::ComposerButton),
        ),
    ]
    .spacing(tokens.space.x3)
    .into()
}

/// The question: the host, what it will read, and that nothing was sent yet.
fn consent_view<'a>(consent: &TranslateConsent, tokens: &Tokens) -> Element<'a, Message> {
    let host = consent.host.0.as_str();
    let (question, once) = if consent.encrypted {
        (
            t!("mod-translate-consent-encrypted", host = host),
            t!("mod-translate-consent-once"),
        )
    } else {
        (
            t!("mod-translate-consent-plain", host = host),
            t!("mod-translate-consent-once-plain"),
        )
    };
    column![body(question, tokens), secondary(once, tokens)]
        .spacing(tokens.space.x4)
        .width(Length::Fill)
        .push(
            row![
                button::primary(&t!("mod-translate-consent-agree"), Some(Message::Agree)),
                button::secondary(&t!("mod-translate-cancel"), Some(Message::Cancel)),
            ]
            .spacing(tokens.space.x2)
            .wrap(),
        )
        .into()
}

/// The draft, the language to translate it to, and its translation.
fn draft_view<'a>(draft: &Draft, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut lines = column![
        language_field(
            t!("mod-translate-draft-target"),
            &draft.target,
            None,
            Message::DraftTarget,
            tokens,
        ),
        secondary(t!("mod-translate-draft-original"), tokens),
        plain_selectable(&draft.source.0, colours.text_secondary),
    ]
    .spacing(tokens.space.x3)
    .width(Length::Fill);
    let mut actions = row![].spacing(tokens.space.x2);
    match &draft.phase {
        None => {
            let ready = !draft.target.is_empty();
            actions = actions.push(button::primary(
                &t!("mod-translate-entry"),
                ready.then_some(Message::TranslateDraft),
            ));
        }
        Some(Phase::Loading(_)) => {
            lines = lines.push(secondary(t!("mod-translate-loading"), tokens));
            actions = actions.push(button::primary(&t!("mod-translate-draft-replace"), None));
        }
        // The question was closed with the dialog, or is shown instead of this.
        Some(Phase::Consent(_)) => {
            actions = actions.push(button::primary(
                &t!("mod-translate-entry"),
                Some(Message::TranslateDraft),
            ));
        }
        Some(Phase::Done(done)) => {
            lines = lines
                .push(secondary(credit(done, &draft.source), tokens))
                .push(plain_selectable(&done.text.0, colours.text_primary))
                .push(secondary(t!("mod-translate-draft-note"), tokens));
            actions = actions.push(button::primary(
                &t!("mod-translate-draft-replace"),
                Some(Message::ReplaceDraft),
            ));
        }
        Some(Phase::Failed(problem)) => {
            lines = lines.push(error_text(problem_text(*problem)));
            actions = match help_for(*problem) {
                Help::Settings => actions.push(button::primary(
                    &t!("mod-translate-open-settings"),
                    Some(Message::OpenSettings),
                )),
                Help::Retry => actions.push(button::primary(
                    &t!("mod-translate-retry"),
                    Some(Message::TranslateDraft),
                )),
                Help::None => actions,
            };
        }
    }
    let cancel = button::secondary(&t!("mod-translate-cancel"), Some(Message::Cancel));
    lines.push(actions.push(cancel).wrap()).into()
}
