//! Translate: a message or a draft, translated by the service the user set up. Nothing is sent
//! without a click, nor before the user confirmed the server the text goes to.

use super::*;

/// The longest text translated at once, in characters.
pub const TRANSLATE_MAX_CHARS: usize = 5000;

/// A type for what must not be logged: its `Debug` prints `<redacted>`.
macro_rules! hidden_text {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("<redacted>")
            }
        }
    };
}

hidden_text! {
    /// A text to translate, or its translation. A logged command or event never shows it.
    TranslateText
}
hidden_text! {
    /// The address, the host or the model of a translation service. A logged command or event
    /// never shows it.
    TranslateAddress
}

/// The kind of translation service.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TranslateProvider {
    /// A LibreTranslate server.
    #[default]
    LibreTranslate,
    /// DeepL. The key tells which of its two hosts serves the account.
    DeepL,
    /// A server with OpenAI's chat completions API: a hosted one, Ollama, llama.cpp.
    OpenAiCompatible,
}

/// A translation service. The default has no address: none is set up.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TranslateService {
    /// The kind of service.
    pub provider: TranslateProvider,
    /// The base address, `https://` unless the server is on this machine or the local network.
    /// Chosen by the core for DeepL. Empty when no service is set up.
    pub address: TranslateAddress,
    /// The model, for [`TranslateProvider::OpenAiCompatible`] only.
    pub model: TranslateAddress,
}

/// The choices that do not change where the text goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TranslateOptions {
    /// The language messages are translated to (a [`TRANSLATE_LANGUAGES`] code). Empty: the
    /// language of the app.
    pub target: String,
    /// The language drafts are translated to. Empty until the user chose one.
    pub draft_target: String,
    /// Whether the message menu has the entry.
    pub message_menu: bool,
    /// Whether the composer has the button.
    pub composer_button: bool,
}

impl Default for TranslateOptions {
    fn default() -> Self {
        Self {
            target: String::new(),
            draft_target: String::new(),
            message_menu: true,
            composer_button: true,
        }
    }
}

/// The settings of the account, as the UI shows them. The key itself is never in there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslateSettings {
    /// The service.
    pub service: TranslateService,
    /// The other choices.
    pub options: TranslateOptions,
    /// Whether an API key is stored for this service.
    pub has_key: bool,
}

/// What a change of the service does to the API key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranslateKey {
    /// Keeps the stored key, if the service stays on the same server. The key of another server is
    /// deleted, never sent to the new one.
    Keep,
    /// Deletes the stored key.
    Remove,
    /// Stores this key.
    Set(Secret),
}

/// The user's consent to send text to a server: asked by [`TranslateEvt::ConsentNeeded`], given by
/// sending it back in [`TranslateCmd::Translate`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslateConsent {
    /// The host the text goes to, to name it to the user.
    pub host: TranslateAddress,
    /// The server the consent is for: a consent for another one than the current is ignored.
    pub server: TranslateAddress,
    /// Whether the room is encrypted: the server then gets decrypted text.
    pub encrypted: bool,
}

/// Commands of the Translate mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TranslateCmd {
    /// Reads the settings: answered with [`TranslateEvt::Settings`].
    GetSettings {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the service and its key. Answered with [`TranslateEvt::Settings`], or
    /// [`TranslateEvt::Failed`] when a value is refused (nothing is stored then). A service on
    /// another server forgets the key and the consents of the old one.
    SetService {
        /// Correlates the answer.
        request: RequestId,
        /// The new service.
        service: TranslateService,
        /// What happens to the key.
        key: TranslateKey,
    },
    /// Forgets the service, its key and the consents. Answered with [`TranslateEvt::Settings`].
    ForgetService {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the other choices. Answered with [`TranslateEvt::Settings`].
    SetOptions {
        /// Correlates the answer.
        request: RequestId,
        /// The new choices.
        options: TranslateOptions,
    },
    /// Translates a text. Answered with [`TranslateEvt::Translation`], [`TranslateEvt::Failed`],
    /// or [`TranslateEvt::ConsentNeeded`]: nothing was sent then.
    Translate {
        /// Correlates the answer.
        request: RequestId,
        /// The room the text is from: whether it is encrypted decides the consent needed.
        room: RoomId,
        /// The text.
        text: TranslateText,
        /// The language to translate to, a [`TRANSLATE_LANGUAGES`] code.
        target: String,
        /// The consent the user just gave, if any. It is stored.
        consent: Option<TranslateConsent>,
    },
}

/// Events of the Translate mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TranslateEvt {
    /// The settings of the account. `request` is `None` when they are pushed: after login, and at
    /// logout with the defaults.
    Settings {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The settings.
        settings: TranslateSettings,
    },
    /// A translation. The text comes from the server: show it as plain text.
    Translation {
        /// The request being answered.
        request: RequestId,
        /// The translated text.
        text: TranslateText,
        /// The language the server found, a [`TRANSLATE_LANGUAGES`] code. `None` when it did not
        /// say, or named another one.
        source: Option<String>,
        /// The host that translated.
        host: TranslateAddress,
    },
    /// Nothing was sent: the user must first agree to send text to this server.
    ConsentNeeded {
        /// The request being answered.
        request: RequestId,
        /// The consent to ask for.
        consent: TranslateConsent,
    },
    /// The command failed for a reason the user can act on.
    Failed {
        /// The request being answered.
        request: RequestId,
        /// The reason.
        failure: TranslateFailure,
    },
}

/// Why a command of the mod failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranslateFailure {
    /// No service is set up.
    NotConfigured,
    /// The address is empty or not a web address.
    InvalidAddress,
    /// The address is `http://` on a server outside the local network.
    InsecureAddress,
    /// The service needs the name of a model.
    MissingModel,
    /// The service needs an API key.
    MissingKey,
    /// The API key holds characters a key cannot have.
    InvalidKey,
    /// The server refused the key, or asks for one.
    BadKey,
    /// The quota of the account at the service is used up.
    Quota,
    /// Too many requests in a short time.
    RateLimited,
    /// The text is over [`TRANSLATE_MAX_CHARS`], or over the limit of the server.
    TooLong,
    /// The text has nothing to translate: it is blank, or all code.
    NothingToTranslate,
    /// The service does not translate to or from this language.
    UnsupportedLanguage,
    /// The server could not be reached.
    Unreachable,
    /// The server took too long.
    Timeout,
    /// The server does not know this address or this model.
    WrongAddress,
    /// The server failed.
    Server,
    /// The server answered something else than a translation.
    UnexpectedAnswer,
}

/// A language of [`TRANSLATE_LANGUAGES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranslateLanguage {
    /// The code: the tag of the app's language when it has it.
    pub code: &'static str,
    /// The name of the language in itself.
    pub name: &'static str,
    /// The name in English.
    pub english_name: &'static str,
}

/// A row of [`TRANSLATE_LANGUAGES`].
const fn language(
    code: &'static str,
    name: &'static str,
    english_name: &'static str,
) -> TranslateLanguage {
    TranslateLanguage {
        code,
        name,
        english_name,
    }
}

/// The languages offered, by code. A service may not have all of them: it says so when asked.
pub const TRANSLATE_LANGUAGES: &[TranslateLanguage] = &[
    language("ar", "العربية", "Arabic"),
    language("bg", "Български", "Bulgarian"),
    language("bn", "বাংলা", "Bengali"),
    language("ca", "Català", "Catalan"),
    language("cs", "Čeština", "Czech"),
    language("cy", "Cymraeg", "Welsh"),
    language("da", "Dansk", "Danish"),
    language("de", "Deutsch", "German"),
    language("el", "Ελληνικά", "Greek"),
    language("en", "English", "English"),
    language("eo", "Esperanto", "Esperanto"),
    language("es", "Español", "Spanish"),
    language("et", "Eesti", "Estonian"),
    language("eu", "Euskara", "Basque"),
    language("fa", "فارسی", "Persian"),
    language("fi", "Suomi", "Finnish"),
    language("fr", "Français", "French"),
    language("ga", "Gaeilge", "Irish"),
    language("gl", "Galego", "Galician"),
    language("he", "עברית", "Hebrew"),
    language("hi", "हिन्दी", "Hindi"),
    language("hr", "Hrvatski", "Croatian"),
    language("hu", "Magyar", "Hungarian"),
    language("hy", "Հայերեն", "Armenian"),
    language("id", "Bahasa Indonesia", "Indonesian"),
    language("is", "Íslenska", "Icelandic"),
    language("it", "Italiano", "Italian"),
    language("ja", "日本語", "Japanese"),
    language("ka", "ქართული", "Georgian"),
    language("ko", "한국어", "Korean"),
    language("lo", "ລາວ", "Lao"),
    language("lt", "Lietuvių", "Lithuanian"),
    language("lv", "Latviešu", "Latvian"),
    language("mg", "Malagasy", "Malagasy"),
    language("ms", "Bahasa Melayu", "Malay"),
    language("nb", "Norsk bokmål", "Norwegian Bokmål"),
    language("nl", "Nederlands", "Dutch"),
    language("pl", "Polski", "Polish"),
    language("pt", "Português", "European Portuguese"),
    language("pt-BR", "Português (Brasil)", "Brazilian Portuguese"),
    language("ro", "Română", "Romanian"),
    language("ru", "Русский", "Russian"),
    language("sk", "Slovenčina", "Slovak"),
    language("sl", "Slovenščina", "Slovenian"),
    language("sq", "Shqip", "Albanian"),
    language("sr", "Српски", "Serbian"),
    language("sv", "Svenska", "Swedish"),
    language("th", "ไทย", "Thai"),
    language("tr", "Türkçe", "Turkish"),
    language("uk", "Українська", "Ukrainian"),
    language("ur", "اردو", "Urdu"),
    language("vi", "Tiếng Việt", "Vietnamese"),
    language("zh-Hans", "简体中文", "Simplified Chinese"),
    language("zh-Hant", "繁體中文", "Traditional Chinese"),
];

impl TranslateLanguage {
    /// The language with this code, whatever its case.
    pub fn find(code: &str) -> Option<&'static Self> {
        TRANSLATE_LANGUAGES
            .iter()
            .find(|language| language.code.eq_ignore_ascii_case(code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_shows_no_text_no_address_and_no_key() {
        let hidden = "hidden-value";
        let service = TranslateService {
            provider: TranslateProvider::OpenAiCompatible,
            address: TranslateAddress(hidden.to_owned()),
            model: TranslateAddress(hidden.to_owned()),
        };
        let consent = TranslateConsent {
            host: TranslateAddress(hidden.to_owned()),
            server: TranslateAddress(hidden.to_owned()),
            encrypted: true,
        };
        let request = RequestId::next();
        let shown = [
            format!(
                "{:?}",
                TranslateCmd::SetService {
                    request,
                    service: service.clone(),
                    key: TranslateKey::Set(Secret(hidden.to_owned())),
                }
            ),
            format!(
                "{:?}",
                TranslateCmd::Translate {
                    request,
                    room: RoomId::from("!room:example.org"),
                    text: TranslateText(hidden.to_owned()),
                    target: "fr".to_owned(),
                    consent: Some(consent.clone()),
                }
            ),
            format!(
                "{:?}",
                TranslateEvt::Settings {
                    request: None,
                    settings: TranslateSettings {
                        service,
                        ..TranslateSettings::default()
                    },
                }
            ),
            format!(
                "{:?}",
                TranslateEvt::Translation {
                    request,
                    text: TranslateText(hidden.to_owned()),
                    source: None,
                    host: TranslateAddress(hidden.to_owned()),
                }
            ),
            format!("{:?}", TranslateEvt::ConsentNeeded { request, consent }),
        ];
        for shown in shown {
            assert!(!shown.contains(hidden), "{shown}");
        }
    }

    #[test]
    fn languages_are_sorted_by_code_without_duplicates() {
        let codes: Vec<String> = TRANSLATE_LANGUAGES
            .iter()
            .map(|language| language.code.to_lowercase())
            .collect();
        let mut sorted = codes.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(codes, sorted);
        assert_eq!(
            TranslateLanguage::find("ZH-HANS").map(|language| language.code),
            Some("zh-Hans")
        );
    }
}
