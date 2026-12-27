//! The Translate mod: sends the text of a message or of a draft to the translation service the
//! user set up. This is decrypted content leaving the device, so:
//!
//! - text leaves only through [`translate`], after the consent for this server (and for encrypted
//!   rooms) was given; the check is here and not only in the UI;
//! - the API key is stored with the server it was typed for, and is only read back for that one;
//! - a text, an address or a key is never logged, and nothing is kept: the UI holds the
//!   translations, in memory.
//!
//! The requests and the address rules are in [`service`].

use std::sync::Arc;

use matrix_sdk::EncryptionState;
use matrix_sdk::ruma::RoomId;
use serde::{Deserialize, Serialize};

use crate::api::extras::{
    FeatureId, Secret, TRANSLATE_MAX_CHARS, TranslateAddress, TranslateCmd, TranslateConsent,
    TranslateEvt, TranslateFailure, TranslateKey, TranslateLanguage, TranslateOptions,
    TranslateProvider, TranslateService, TranslateSettings, TranslateText,
};
use crate::api::{Area, Event, RequestId};
use crate::ctx::CoreCtx;
use crate::ports::SecretStore;

use super::super::error::ExtrasError;
use super::super::features::{self, StoreState};
use super::super::http;
use super::super::store::{ExtrasStore, ModSettings, feature_on};
use super::{Account, ModHooks};

mod service;
#[cfg(test)]
mod tests;

/// Where the settings are stored.
const SETTINGS: ModSettings<Stored> = ModSettings::new("mod.translate.settings");
/// The keyring entry of the API key, under the user ID. Its value is the server, a line break and
/// the key: see [`key_for`].
pub(in crate::extras) const KEY_NAME: &str = "mod-translate-key";

/// What is stored for the account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    /// The service, its address already checked.
    service: TranslateService,
    /// The other choices.
    options: TranslateOptions,
    /// What the user agreed to.
    consent: Consent,
}

/// What the user agreed to, for one server. Another server starts from nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Consent {
    /// The server, as [`service::server_id`] names it.
    server: TranslateAddress,
    /// Text may be sent to it.
    given: bool,
    /// Text of encrypted rooms too.
    encrypted: bool,
}

/// The state of the mod.
#[derive(Debug, Default)]
pub(in crate::extras) struct Mod {
    /// Held across a change or a read of the settings and its answer, so that the answers leave in
    /// the order the store changed. Never held across a request to the service.
    order: tokio::sync::Mutex<()>,
}

impl ModHooks for Mod {
    async fn login(&self, account: &Account) {
        let _order = self.order.lock().await;
        let secrets = Arc::clone(account.ctx.secrets());
        let user = account.user.clone();
        let read = move |store: &ExtrasStore| settings_now(store, secrets.as_ref(), &user);
        if let Some(settings) = account.read("translate settings", read).await {
            account.push(settings_event(None, settings));
        }
    }

    fn logout(&self, ctx: &CoreCtx) {
        ctx.emit(settings_event(None, TranslateSettings::default()));
    }
}

/// Why a command was not done.
#[derive(Debug)]
enum Refusal {
    /// A reason the user can act on.
    Failure(TranslateFailure),
    /// Nothing was sent: this consent is missing.
    Consent(TranslateConsent),
    /// The store, the keyring or the account.
    Error(ExtrasError),
}

impl From<ExtrasError> for Refusal {
    fn from(err: ExtrasError) -> Self {
        Self::Error(err)
    }
}

impl From<TranslateFailure> for Refusal {
    fn from(failure: TranslateFailure) -> Self {
        Self::Failure(failure)
    }
}

/// Handles a command of the mod.
pub(super) async fn handle(state: &Arc<StoreState>, cmd: TranslateCmd, ctx: &CoreCtx) {
    let (request, result) = match cmd {
        TranslateCmd::Translate {
            request,
            room,
            text,
            target,
            consent,
        } => {
            let result = translate(state, room.as_str(), &text, &target, consent, ctx).await;
            let event = result.map(|done| TranslateEvt::Translation {
                request,
                text: done.text,
                source: done.source,
                host: done.host,
            });
            (request, event.map(Event::from))
        }
        settings_cmd => {
            // The answer leaves with the lock held.
            let _order = state.mods.translate.order.lock().await;
            let (request, result) = change_settings(state, settings_cmd, ctx).await;
            let event = result.map(|settings| settings_event(Some(request), settings));
            answer(request, event, ctx);
            return;
        }
    };
    answer(request, result, ctx);
}

/// Emits the answer to a request: the event, or why there is none.
fn answer(request: RequestId, result: Result<Event, Refusal>, ctx: &CoreCtx) {
    match result {
        Ok(event) => ctx.emit(event),
        Err(Refusal::Failure(failure)) => {
            ctx.emit(TranslateEvt::Failed { request, failure }.into())
        }
        Err(Refusal::Consent(consent)) => {
            ctx.emit(TranslateEvt::ConsentNeeded { request, consent }.into());
        }
        Err(Refusal::Error(err)) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// The `Settings` event, answering `request` or pushed when it is `None`.
fn settings_event(request: Option<RequestId>, settings: TranslateSettings) -> Event {
    TranslateEvt::Settings { request, settings }.into()
}

/// Does a command that reads or changes the settings, and gives the settings after it.
async fn change_settings(
    state: &Arc<StoreState>,
    cmd: TranslateCmd,
    ctx: &CoreCtx,
) -> (RequestId, Result<TranslateSettings, Refusal>) {
    type Change =
        Box<dyn FnOnce(&ExtrasStore, &dyn SecretStore, &str) -> Result<(), Refusal> + Send>;
    let (request, change): (RequestId, Change) = match cmd {
        TranslateCmd::GetSettings { request } | TranslateCmd::Translate { request, .. } => {
            (request, Box::new(|_, _, _| Ok(())))
        }
        TranslateCmd::SetService {
            request,
            service,
            key,
        } => (
            request,
            Box::new(move |store, secrets, user| set_service(store, secrets, user, service, key)),
        ),
        TranslateCmd::ForgetService { request } => (
            request,
            Box::new(|store, secrets, user| {
                http::store_key(secrets, user, KEY_NAME, None)?;
                let options = SETTINGS.read(store)?.options;
                let stored = Stored {
                    options,
                    ..Stored::default()
                };
                Ok(SETTINGS.write(store, &stored)?)
            }),
        ),
        TranslateCmd::SetOptions { request, options } => (
            request,
            Box::new(move |store, _, _| {
                let known = |code: &str| code.is_empty() || TranslateLanguage::find(code).is_some();
                if !known(&options.target) || !known(&options.draft_target) {
                    return Err(TranslateFailure::UnsupportedLanguage.into());
                }
                let stored = SETTINGS.read(store)?;
                Ok(SETTINGS.write(store, &Stored { options, ..stored })?)
            }),
        ),
    };
    let result = features::for_account(state, ctx, move |store, secrets, user| {
        Ok(match change(store, secrets, user) {
            Ok(()) => Ok(settings_now(store, secrets, user)?),
            Err(refusal) => Err(refusal),
        })
    })
    .await;
    (
        request,
        result.unwrap_or_else(|err| Err(Refusal::Error(err))),
    )
}

/// Stores a service and its key. On another server the old key is deleted and the consents are
/// forgotten. The key is changed first: if the settings then cannot be written, the key is stored
/// for a server that is not the current one, and is not sent.
fn set_service(
    store: &ExtrasStore,
    secrets: &dyn SecretStore,
    user: &str,
    typed: TranslateService,
    key: TranslateKey,
) -> Result<(), Refusal> {
    let mut stored = SETTINGS.read(store)?;
    let old_server = service::server_id(&stored.service);
    // The key of the current server only: another one's is not read.
    let kept = key_for(secrets, user, &old_server)?;
    let (new_key, keep) = match key {
        TranslateKey::Set(key) if !key.0.trim().is_empty() => {
            (Some(service::checked_key(&key)?), false)
        }
        TranslateKey::Set(_) | TranslateKey::Keep => (kept, true),
        TranslateKey::Remove => (None, false),
    };
    // DeepL's host is told by the key, so its key is needed here. The one kept for another
    // provider is not a DeepL key.
    let deepl_key = new_key
        .as_ref()
        .filter(|_| !keep || stored.service.provider == TranslateProvider::DeepL);
    let checked = service::checked(typed, deepl_key)?;
    let server = service::server_id(&checked);
    let key = new_key.filter(|_| !keep || server == old_server);
    let entry = key.map(|key| Secret(format!("{server}\n{}", key.0)));
    http::store_key(secrets, user, KEY_NAME, entry)?;
    if stored.consent.server.0 != server {
        stored.consent = Consent::default();
    }
    stored.service = checked;
    Ok(SETTINGS.write(store, &stored)?)
}

/// The API key typed for `server`. A key stored for another server is not returned: this is what
/// keeps a key from ever being sent to a host it was not typed for.
fn key_for(
    secrets: &dyn SecretStore,
    user: &str,
    server: &str,
) -> Result<Option<Secret>, ExtrasError> {
    let entry = http::stored_key(secrets, user, KEY_NAME)?;
    Ok(entry.and_then(|entry| {
        let (owner, key) = entry.split_once('\n')?;
        (!server.is_empty() && owner == server).then(|| Secret(key.to_owned()))
    }))
}

/// The settings of the account. An unreadable keyring shows as no key: the settings still open.
fn settings_now(
    store: &ExtrasStore,
    secrets: &dyn SecretStore,
    user: &str,
) -> Result<TranslateSettings, ExtrasError> {
    let stored = SETTINGS.read(store)?;
    let key = key_for(secrets, user, &service::server_id(&stored.service)).unwrap_or_else(|err| {
        tracing::warn!(error = %err, "translation key unreadable");
        None
    });
    Ok(TranslateSettings {
        service: stored.service,
        options: stored.options,
        has_key: key.is_some(),
    })
}

/// Translates a text for the logged-in account. The only way text leaves the device: the feature
/// must be on, the service set up, and the consent for this server and this kind of room stored.
async fn translate(
    state: &Arc<StoreState>,
    room: &str,
    text: &TranslateText,
    target: &str,
    consent: Option<TranslateConsent>,
    ctx: &CoreCtx,
) -> Result<service::Translated, Refusal> {
    let owner = features::feature_owner(state, ctx, FeatureId::Translate).await?;
    let language = TranslateLanguage::find(target).ok_or(TranslateFailure::UnsupportedLanguage)?;
    if text.0.chars().count() > TRANSLATE_MAX_CHARS {
        return Err(TranslateFailure::TooLong.into());
    }
    let parts = service::Parts::of(&text.0).ok_or(TranslateFailure::NothingToTranslate)?;
    let encrypted = is_encrypted(room, ctx);
    let (service, key) = {
        let _order = state.mods.translate.order.lock().await;
        let asked_by = owner.clone();
        features::for_account(state, ctx, move |store, secrets, user| {
            // The text and the consent are the first account's: another one's service, which may
            // have logged in since, must not get them.
            if user != asked_by {
                return Err(ExtrasError::AccountChanged);
            }
            Ok(allowed(store, secrets, user, encrypted, consent))
        })
        .await??
    };
    features::still_owner(ctx, &owner)?;
    let proxy = ctx.config().proxy.as_deref();
    let translated = service::request(&service, key.as_ref(), &parts, language, proxy).await;
    // An answer for an account that left, or for a feature switched off meanwhile, is dropped.
    if features::feature_owner(state, ctx, FeatureId::Translate).await? != owner {
        return Err(ExtrasError::AccountChanged.into());
    }
    Ok(translated?)
}

/// The service to send to and its key, once the consent is stored: the one just given is stored
/// first, when it is for this server. Else the consent to ask for, and nothing may be sent.
fn allowed(
    store: &ExtrasStore,
    secrets: &dyn SecretStore,
    user: &str,
    encrypted: bool,
    given: Option<TranslateConsent>,
) -> Result<(TranslateService, Option<Secret>), Refusal> {
    // Read again with the settings: the feature may have been switched off since.
    if !store.with_conn(|conn| feature_on(conn, FeatureId::Translate))? {
        return Err(ExtrasError::FeatureOff.into());
    }
    let mut stored = SETTINGS.read(store)?;
    let server = service::server_id(&stored.service);
    if server.is_empty() {
        return Err(TranslateFailure::NotConfigured.into());
    }
    if stored.consent.server.0 != server {
        stored.consent = Consent {
            server: TranslateAddress(server.clone()),
            ..Consent::default()
        };
    }
    if let Some(given) = given.filter(|given| given.server.0 == server) {
        stored.consent.given = true;
        stored.consent.encrypted |= given.encrypted;
        SETTINGS.write(store, &stored)?;
    }
    if !stored.consent.given || (encrypted && !stored.consent.encrypted) {
        return Err(Refusal::Consent(TranslateConsent {
            host: service::host_of(&stored.service),
            server: TranslateAddress(server),
            encrypted,
        }));
    }
    let key = key_for(secrets, user, &server)?;
    if stored.service.provider == TranslateProvider::DeepL && key.is_none() {
        return Err(TranslateFailure::MissingKey.into());
    }
    Ok((stored.service, key))
}

/// Whether the text of `room` was encrypted. A room that is not known, or whose state is not, counts
/// as encrypted: the user is then asked rather than not.
fn is_encrypted(room: &str, ctx: &CoreCtx) -> bool {
    let state = RoomId::parse(room)
        .ok()
        .and_then(|id| ctx.client()?.get_room(&id))
        .map(|room| room.encryption_state());
    !matches!(state, Some(EncryptionState::NotEncrypted))
}
