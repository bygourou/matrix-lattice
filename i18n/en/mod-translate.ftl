# Translate messages
mod-translate = Translate messages
mod-translate-description = Translate messages and drafts with a translation service you choose. The text goes to that service, and only when you click Translate.
mod-translate-entry = Translate
mod-translate-composer = Translate draft

## Under a message
mod-translate-loading = Translating…
mod-translate-credit = Translated by { $host }
mod-translate-credit-from = Translated by { $host } (original: { $language })
mod-translate-same = { $host } returned the same text: it may already be in your language.
mod-translate-show-original = Show original
mod-translate-cancel = Cancel
mod-translate-dismiss = Dismiss
mod-translate-retry = Try again
mod-translate-open-settings = Open settings
mod-translate-waiting = Nothing was sent. Agree to send text to { $host } first.
mod-translate-review = Review

## The dialog that asks for the consent
mod-translate-consent-title = Send text to { $host }?
mod-translate-consent-plain = The text you translate will be sent to { $host }, which can read it. Nothing has been sent yet.
mod-translate-consent-encrypted = This text is from an encrypted room. To translate it, the decrypted text will be sent to { $host }, which can read it. Nothing has been sent yet.
mod-translate-consent-once = If you agree, you won't be asked again for this server. Text is still only sent when you click Translate.
mod-translate-consent-once-plain = If you agree, you will only be asked again for this server the first time in an encrypted room. Text is still only sent when you click Translate.
mod-translate-consent-agree = Send and translate

## The dialog of the draft
mod-translate-draft-title = Translate draft
mod-translate-draft-original = Your draft
mod-translate-draft-replace = Replace my draft
mod-translate-draft-note = Mentions and formatting become plain text. Your draft is only replaced, not sent.
mod-translate-draft-changed = Your draft has changed since: it was not replaced.

## Settings
mod-translate-settings-loading = Loading…
mod-translate-load-failed = Couldn't load the translation settings.
mod-translate-save-failed = Couldn't save the change. Try again.
mod-translate-service = Translation service
mod-translate-provider-libretranslate = LibreTranslate
mod-translate-provider-deepl = DeepL
mod-translate-provider-openai = Language model (OpenAI-compatible, Ollama, llama.cpp)
mod-translate-deepl-help = Your DeepL key tells whether the free or the paid DeepL server is used.
mod-translate-address = Server address
mod-translate-address-help = Starts with https://. A server on this computer or your local network can use http://.
mod-translate-address-help-openai = The address before /chat/completions. Starts with https://, or http:// for a server on this computer or your local network.
mod-translate-model = Model
mod-translate-model-placeholder = The name of the model on the server
mod-translate-key = API key
mod-translate-key-optional = API key (if the server needs one)
mod-translate-key-stored = A key is saved
mod-translate-key-help = Kept in the keyring of this computer. Changing the server deletes the saved key.
mod-translate-save = Save
mod-translate-saved = Saved.
mod-translate-remove-key = Remove key
mod-translate-forget = Remove this service
mod-translate-languages = Languages
mod-translate-language-placeholder = Choose a language
mod-translate-target = Translate messages to
mod-translate-target-app = Language of the app ({ $language })
mod-translate-draft-target = Translate drafts to
mod-translate-places = Where to show it
mod-translate-place-menu = In the menu of a message
mod-translate-place-composer = Button in the message box

## Errors
mod-translate-error-not-configured = No translation service is set up yet.
mod-translate-error-invalid-address = Enter a full address, such as https://translate.example.org.
mod-translate-error-insecure-address = This server is not on your local network: its address must start with https://.
mod-translate-error-missing-model = Enter the name of the model.
mod-translate-error-missing-key = This service needs an API key.
mod-translate-error-invalid-key = This doesn't look like an API key: it has spaces or unusual characters.
mod-translate-error-bad-key = The service refused the API key, or needs one.
mod-translate-error-quota = Your quota at the translation service is used up.
mod-translate-error-rate-limited = Too many requests. Wait a moment and try again.
mod-translate-error-too-long = This text is too long to translate (at most { $max } characters, or less if the service says so).
mod-translate-error-nothing = There is no text to translate here.
mod-translate-error-language = The service can't translate this language.
mod-translate-error-unreachable = Couldn't reach the translation service.
mod-translate-error-timeout = The translation service took too long to answer.
mod-translate-error-wrong-address = The service doesn't know this address or this model. Check both in the settings.
mod-translate-error-server = The translation service had a problem.
mod-translate-error-answer = The translation service gave an answer that is not a translation.
mod-translate-error-other = Something went wrong. Try again.
