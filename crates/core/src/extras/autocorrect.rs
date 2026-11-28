//! The Autocorrect feature (W10): spelling and grammar checks of the composer text by a LanguageTool
//! server. The settings and the ignored matches are in the extras store, the API key in the keyring.
//! Text is sent only while the feature is on for the account, and only to the server of the
//! settings. The handler in `mod.rs` only dispatches here.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;
use url::Url;

use crate::api::extras::{
    AUTOCORRECT_DEFAULT_LANGUAGE, AUTOCORRECT_DEFAULT_SERVER, AUTOCORRECT_MAX_CHARS,
    AUTOCORRECT_MIN_CHARS, AutocorrectIgnored, AutocorrectKind, AutocorrectMatch,
    AutocorrectSettings, ComposerText, FeatureId, Secret, ServerUrl, Username,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;
use crate::ports::SecretStore;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::gif::{self, ClientSlot};
use super::store::{ExtrasStore, keyring_error};

/// Store key of the server URL.
const KEY_SERVER: &str = "autocorrect.server_url";
/// Store key of the language.
const KEY_LANGUAGE: &str = "autocorrect.language";
/// Store key of the user name.
const KEY_USERNAME: &str = "autocorrect.username";
/// Store key of the native spellcheck switch.
const KEY_NATIVE_OFF: &str = "autocorrect.native_spellcheck_off";
/// The time one check may take: a long text is slow to check on a local server.
const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// The size of the largest answer of the server that is read.
const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;
/// The number of replacements kept per match.
const MAX_REPLACEMENTS: usize = 5;
/// The longest rule ID, in characters.
const MAX_RULE_CHARS: usize = 200;
/// The longest user name, in characters.
const MAX_USERNAME_CHARS: usize = 200;
/// The longest language code, in characters.
const MAX_LANGUAGE_CHARS: usize = 16;
/// The longest matched text that can be ignored, in characters.
const MAX_IGNORED_CHARS: usize = 500;

/// The client of a server on this machine. It never uses a system proxy: the text and the key go
/// in clear over http, and must not be handed to a proxy.
static LOCAL_CHECK_CLIENT: ClientSlot = ClientSlot::new(local_check_client);
/// The client of a remote server (https). It uses the system proxy, TLS protects the form.
static REMOTE_CHECK_CLIENT: ClientSlot = ClientSlot::new(remote_check_client);

/// The client of a server on this machine. The device proxy is never used.
fn local_check_client(_proxy: Option<&str>) -> Result<reqwest::Client, String> {
    check_client(true, None)
}

/// The client of a remote server, with the device proxy.
fn remote_check_client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    check_client(false, proxy)
}

/// Builds a check client: no redirect (the form never goes to another host), the [`CHECK_TIMEOUT`],
/// no proxy at all when `local`, otherwise the device `proxy` (see [`gif::with_proxy`]).
fn check_client(local: bool, proxy: Option<&str>) -> Result<reqwest::Client, String> {
    let user_agent = format!("{} ({})", brand::APP_NAME, brand::APP_URL);
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(CHECK_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    builder = if local {
        builder.no_proxy()
    } else {
        gif::with_proxy(builder, proxy)
    };
    builder.build().map_err(|err| err.without_url().to_string())
}

/// The settings the UI sends with [`ExtrasCmd::SetAutocorrectSettings`], before they are checked.
pub(super) struct SettingsInput {
    /// The server URL as typed.
    pub(super) server_url: ServerUrl,
    /// The language as typed.
    pub(super) language: String,
    /// The user name as typed.
    pub(super) username: Username,
    /// The native spellcheck switch.
    pub(super) native_spellcheck_off: bool,
}

/// Handles `ExtrasCmd::GetAutocorrectSettings`.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.autocorrect_order.lock().await;
    let result = for_account(state, ctx, |store, secrets, user_id| {
        settings_now(store, secrets, user_id)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetAutocorrectSettings`: checks the values, stores them in one transaction,
/// then answers with the settings. Nothing is stored when a value is refused.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    input: SettingsInput,
    ctx: &CoreCtx,
) {
    let _order = state.autocorrect_order.lock().await;
    let result = match normalized(input) {
        Ok(values) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                let native_off = if values.native_spellcheck_off {
                    "true"
                } else {
                    "false"
                };
                store.set_autocorrect_settings(&[
                    (KEY_SERVER, values.server_url.0.as_str()),
                    (KEY_LANGUAGE, values.language.as_str()),
                    (KEY_USERNAME, values.username.0.as_str()),
                    (KEY_NATIVE_OFF, native_off),
                ])?;
                settings_now(store, secrets, user_id)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetAutocorrectApiKey`: stores the trimmed key in the keyring, or deletes the
/// stored one when the key is missing or blank. Answers with the settings, which never show the key.
pub(super) async fn set_key(
    state: &Arc<StoreState>,
    request: RequestId,
    key: Option<Secret>,
    ctx: &CoreCtx,
) {
    let _order = state.autocorrect_order.lock().await;
    let key = key
        .map(|key| key.0.trim().to_owned())
        .filter(|key| !key.is_empty());
    let result = for_account(state, ctx, move |store, secrets, user_id| {
        let name = key_name(user_id);
        match &key {
            Some(key) => secrets.set(&name, key).map_err(keyring_error)?,
            None => secrets.delete(&name).map_err(keyring_error)?,
        }
        settings_now(store, secrets, user_id)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::IgnoreAutocorrectMatch`: stores the ignored match, then answers with the
/// settings.
pub(super) async fn ignore(
    state: &Arc<StoreState>,
    request: RequestId,
    rule: String,
    text: ComposerText,
    ctx: &CoreCtx,
) {
    let _order = state.autocorrect_order.lock().await;
    let result = match checked_ignored(&rule, &text) {
        Ok((rule, text)) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                store.ignore_autocorrect(&rule, &text)?;
                settings_now(store, secrets, user_id)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::EnableAutocorrectRule` and `ExtrasCmd::DisableAutocorrectRule`: answers with
/// the settings.
pub(super) async fn set_disabled(
    state: &Arc<StoreState>,
    request: RequestId,
    rule: String,
    disabled: bool,
    ctx: &CoreCtx,
) {
    let _order = state.autocorrect_order.lock().await;
    let result = match checked_rule(&rule) {
        Ok(rule) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                store.set_autocorrect_rule_disabled(&rule, disabled)?;
                settings_now(store, secrets, user_id)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::ClearAutocorrectIgnored`: removes every ignored match, then answers with the
/// settings.
pub(super) async fn clear_ignored(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.autocorrect_order.lock().await;
    let result = for_account(state, ctx, |store, secrets, user_id| {
        store.clear_autocorrect_ignored()?;
        settings_now(store, secrets, user_id)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::CheckText`: checks the text with the server of the settings, and answers
/// with the matches the settings allow. Refused with `FeatureOff` while the feature is off, and
/// nothing is sent then. When the account changes during the check, the answer is an `Other`
/// error ("account changed") and no match is given.
pub(super) async fn check(
    state: &Arc<StoreState>,
    request: RequestId,
    text: ComposerText,
    ctx: &CoreCtx,
) {
    match check_text(state, text, ctx).await {
        Ok(matches) => ctx.emit(Event::Extras(ExtrasEvt::AutocorrectMatches {
            request,
            matches,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// The check of one text, for the logged-in account. The text is sent only when the feature is on
/// and the text is of a checkable length. The key is read once, before the send. The ignored and
/// disabled lists are read again after the answer, so a match ignored meanwhile is dropped.
async fn check_text(
    state: &Arc<StoreState>,
    text: ComposerText,
    ctx: &CoreCtx,
) -> Result<Vec<AutocorrectMatch>, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let later = Arc::clone(&store);
    let secrets = Arc::clone(ctx.secrets());
    let user_id = owner.clone();
    let (settings, key) = features::blocking(move || {
        require_feature(&store)?;
        let key = read_key(secrets.as_ref(), &user_id);
        let settings = read_settings(&store, key.is_some())?;
        Ok((settings, key))
    })
    .await?;
    still_owner(ctx, &owner)?;
    if !should_check(&text.0) {
        return Ok(Vec::new());
    }
    let base = normalize_server(&settings.server_url.0)?;
    let body = check_body(
        &text.0,
        &settings.language,
        &settings.username.0,
        key.as_deref(),
    );
    let answer = send_check(&base, body, ctx.config().proxy.as_deref()).await?;
    still_owner(ctx, &owner)?;
    let text = text.0;
    let matches = features::blocking(move || {
        require_feature(&later)?;
        let settings = read_settings(&later, false)?;
        matches_of(&text, &answer, &settings)
    })
    .await?;
    still_owner(ctx, &owner)?;
    Ok(matches)
}

/// Fails with `FeatureOff` when Autocorrect is off for the account of `store`.
fn require_feature(store: &ExtrasStore) -> Result<(), ExtrasError> {
    if store.enabled_features()?.contains(&FeatureId::Autocorrect) {
        Ok(())
    } else {
        Err(ExtrasError::FeatureOff)
    }
}

/// Posts the form to `{base}/v2/check` and returns the body of the answer. A server on this
/// machine is reached without a proxy; a remote one through the device `proxy`. A redirect is not
/// followed, so it is an error status.
async fn send_check(base: &str, body: String, proxy: Option<&str>) -> Result<Vec<u8>, ExtrasError> {
    let client = if local_server(base) {
        LOCAL_CHECK_CLIENT.get(proxy)?
    } else {
        REMOTE_CHECK_CLIENT.get(proxy)?
    };
    let response = client
        .post(format!("{base}/v2/check"))
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(body)
        .send()
        .await
        .map_err(gif::network)?;
    gif::check_status(response.status())?;
    gif::read_capped(response, MAX_ANSWER_BYTES).await
}

/// Whether the normalized server URL `base` is on this machine.
fn local_server(base: &str) -> bool {
    Url::parse(base).is_ok_and(|url| is_loopback(&url))
}

/// The matches of a server answer, kept as the settings allow, with byte offsets into `text`.
fn matches_of(
    text: &str,
    answer: &[u8],
    settings: &AutocorrectSettings,
) -> Result<Vec<AutocorrectMatch>, ExtrasError> {
    let found = parse_matches(answer)?;
    Ok(select(text, found, settings))
}

/// The form of a check: the text, the language, and the user name and the key when they are set.
/// languagetool.org's premium API takes the key as `apiKey` next to `username`; a self-hosted
/// server (no user name) gets it as `token`, which compatible servers such as grammalocald read.
fn check_body(text: &str, language: &str, username: &str, key: Option<&str>) -> String {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("text", text)
        .append_pair("language", language);
    if !username.is_empty() {
        form.append_pair("username", username);
    }
    if let Some(key) = key {
        let field = if username.is_empty() {
            "token"
        } else {
            "apiKey"
        };
        form.append_pair(field, key);
    }
    form.finish()
}

/// A match of the server answer, before the filters of [`select`].
#[derive(Debug, PartialEq)]
struct Raw {
    /// The start, in UTF-16 code units as the server counts them.
    offset: usize,
    /// The length, in UTF-16 code units.
    length: usize,
    /// The rule ID.
    rule: String,
    /// Spelling or grammar.
    kind: AutocorrectKind,
    /// The explanation of the server.
    message: String,
    /// The first replacements of the server.
    replacements: Vec<String>,
}

/// The matches of a server answer. Malformed matches are skipped, and a missing list is an error.
/// The error never carries the answer.
fn parse_matches(bytes: &[u8]) -> Result<Vec<Raw>, ExtrasError> {
    let answer: Value = serde_json::from_slice(bytes)
        .map_err(|_| ExtrasError::CheckerAnswer("the answer is not JSON"))?;
    let items =
        answer
            .get("matches")
            .and_then(Value::as_array)
            .ok_or(ExtrasError::CheckerAnswer(
                "the answer has no list of matches",
            ))?;
    Ok(items.iter().filter_map(parse_match).collect())
}

/// One match of the server answer. `None` when its offset or length is missing or not a number.
fn parse_match(item: &Value) -> Option<Raw> {
    let offset = usize::try_from(item.get("offset")?.as_u64()?).ok()?;
    let length = usize::try_from(item.get("length")?.as_u64()?).ok()?;
    let rule = item.get("rule");
    let rule_id = rule
        .and_then(|rule| rule.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let issue_type = rule
        .and_then(|rule| rule.get("issueType"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let category = rule
        .and_then(|rule| rule.get("category"))
        .and_then(|category| category.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let message = item
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let replacements: Vec<String> = item
        .get("replacements")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(|value| value.get("value").and_then(Value::as_str))
                .take(MAX_REPLACEMENTS)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Some(Raw {
        offset,
        length,
        rule: rule_id.to_owned(),
        kind: classify(issue_type, category),
        message: message.to_owned(),
        replacements,
    })
}

/// Spelling when the issue type is `misspelling` or the category is `TYPOS`, grammar otherwise.
fn classify(issue_type: &str, category: &str) -> AutocorrectKind {
    if issue_type == "misspelling" || category == "TYPOS" {
        AutocorrectKind::Spelling
    } else {
        AutocorrectKind::Grammar
    }
}

/// The matches to show, with byte offsets into `text`, in order. Dropped: an empty match, a match
/// of a disabled rule, a match ignored for its rule and text, a match whose offsets do not fall on
/// characters of `text`, and a match that overlaps an earlier kept one (the first by start wins).
fn select(text: &str, found: Vec<Raw>, settings: &AutocorrectSettings) -> Vec<AutocorrectMatch> {
    let disabled: HashSet<&str> = settings.disabled_rules.iter().map(String::as_str).collect();
    let ignored: HashSet<(&str, &str)> = settings
        .ignored
        .iter()
        .map(|item| (item.rule.as_str(), item.text.0.as_str()))
        .collect();
    let mut kept: Vec<AutocorrectMatch> = found
        .into_iter()
        .filter_map(|raw| {
            if raw.length == 0 || disabled.contains(raw.rule.as_str()) {
                return None;
            }
            let start = utf16_to_byte(text, raw.offset)?;
            let end = utf16_to_byte(text, raw.offset.checked_add(raw.length)?)?;
            if end <= start || ignored.contains(&(raw.rule.as_str(), &text[start..end])) {
                return None;
            }
            Some(AutocorrectMatch {
                start,
                end,
                kind: raw.kind,
                rule: raw.rule,
                message: raw.message,
                replacements: raw.replacements,
            })
        })
        .collect();
    kept.sort_by_key(|found| found.start);
    let mut last_end: Option<usize> = None;
    kept.retain(|found| {
        if last_end.is_some_and(|last| found.start < last) {
            return false;
        }
        last_end = Some(found.end);
        true
    });
    kept
}

/// The byte offset in `text` of the UTF-16 offset `units`, the unit the server counts in. `None`
/// when the offset is past the end, or inside a character (a surrogate pair).
fn utf16_to_byte(text: &str, units: usize) -> Option<usize> {
    let mut seen = 0usize;
    for (byte, ch) in text.char_indices() {
        if seen == units {
            return Some(byte);
        }
        if seen > units {
            return None;
        }
        seen += ch.len_utf16();
    }
    (seen == units).then_some(text.len())
}

/// Whether a text is checked: 3 to 20 000 characters once trimmed, and not a slash command.
fn should_check(text: &str) -> bool {
    let trimmed = text.trim();
    text.chars().count() <= AUTOCORRECT_MAX_CHARS
        && trimmed.chars().count() >= AUTOCORRECT_MIN_CHARS
        && !text.trim_start().starts_with('/')
}

/// The server URL as the checks use it: no trailing `/`, no `/v2` path (the check adds it). Its
/// scheme is `https`, or `http` for a server on this machine only. No user name, password, query
/// or fragment.
fn normalize_server(raw: &str) -> Result<String, ExtrasError> {
    let trimmed = raw.trim();
    if trimmed.trim_matches('/').is_empty() {
        return Err(ExtrasError::InvalidAutocorrect("the server URL is empty"));
    }
    let mut url = Url::parse(trimmed)
        .map_err(|_| ExtrasError::InvalidAutocorrect("the server URL is not a URL"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ExtrasError::InvalidAutocorrect(
            "the server URL must not carry a user name or a password",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ExtrasError::InvalidAutocorrect(
            "the server URL must not have a query or a fragment",
        ));
    }
    match url.scheme() {
        "https" => {}
        "http" if is_loopback(&url) => {}
        "http" => {
            return Err(ExtrasError::InvalidAutocorrect(
                "only a server on this machine may use http://",
            ));
        }
        _ => {
            return Err(ExtrasError::InvalidAutocorrect(
                "the server URL must start with https:// or http://",
            ));
        }
    }
    let path = url.path().trim_end_matches('/');
    let path = path
        .strip_suffix("/v2")
        .unwrap_or(path)
        .trim_end_matches('/')
        .to_owned();
    url.set_path(&path);
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// Whether the host of `url` is this machine: `localhost`, a loopback address, or an IPv4-mapped
/// loopback address (`[::ffff:127.0.0.1]`). A name that only starts with them is not.
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => {
            address.is_loopback()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|mapped| mapped.is_loopback())
        }
        None => false,
    }
}

/// The language code: `auto` when empty, otherwise letters, digits, `-` or `_`.
fn normalize_language(raw: &str) -> Result<String, ExtrasError> {
    let language = raw.trim();
    if language.is_empty() {
        return Ok(AUTOCORRECT_DEFAULT_LANGUAGE.to_owned());
    }
    let valid = language.chars().count() <= MAX_LANGUAGE_CHARS
        && language
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    if valid {
        Ok(language.to_owned())
    } else {
        Err(ExtrasError::InvalidAutocorrect(
            "the language is not a language code",
        ))
    }
}

/// The settings with their values checked and trimmed.
fn normalized(input: SettingsInput) -> Result<SettingsInput, ExtrasError> {
    let server_url = normalize_server(&input.server_url.0)?;
    let language = normalize_language(&input.language)?;
    let username = input.username.0.trim().to_owned();
    if username.chars().count() > MAX_USERNAME_CHARS {
        return Err(ExtrasError::InvalidAutocorrect("the user name is too long"));
    }
    Ok(SettingsInput {
        server_url: ServerUrl(server_url),
        language,
        username: Username(username),
        native_spellcheck_off: input.native_spellcheck_off,
    })
}

/// A rule ID, trimmed: it must not be empty nor too long.
fn checked_rule(raw: &str) -> Result<String, ExtrasError> {
    let rule = raw.trim();
    if rule.is_empty() {
        Err(ExtrasError::InvalidAutocorrect("the rule ID is empty"))
    } else if rule.chars().count() > MAX_RULE_CHARS {
        Err(ExtrasError::InvalidAutocorrect("the rule ID is too long"))
    } else {
        Ok(rule.to_owned())
    }
}

/// The rule and the matched text of an ignored match: the text is kept as it is, it must not be
/// blank nor too long.
fn checked_ignored(rule: &str, text: &ComposerText) -> Result<(String, String), ExtrasError> {
    let rule = checked_rule(rule)?;
    if text.0.trim().is_empty() {
        Err(ExtrasError::InvalidAutocorrect("the ignored text is empty"))
    } else if text.0.chars().count() > MAX_IGNORED_CHARS {
        Err(ExtrasError::InvalidAutocorrect(
            "the ignored text is too long",
        ))
    } else {
        Ok((rule, text.0.clone()))
    }
}

/// The keyring entry of the LanguageTool key of `user_id`.
fn key_name(user_id: &str) -> String {
    format!("{user_id}/languagetool-api-key")
}

/// The API key of `user_id`, read once: `None` when none is stored, when it is empty, or when the
/// keyring cannot be read. An unreadable keyring means no key: a local server still checks. The
/// failure is logged at debug level, never with the key or the text.
fn read_key(secrets: &dyn SecretStore, user_id: &str) -> Option<String> {
    match secrets.get(&key_name(user_id)) {
        Ok(key) => key.filter(|key| !key.is_empty()),
        Err(err) => {
            tracing::debug!(error = %err, "LanguageTool key unreadable: checking without a key");
            None
        }
    }
}

/// The settings of the account, with the defaults for the values never stored. `has_api_key` is
/// given by the caller, who read the key once.
fn read_settings(
    store: &ExtrasStore,
    has_api_key: bool,
) -> Result<AutocorrectSettings, ExtrasError> {
    let server_url = store
        .autocorrect_setting(KEY_SERVER)?
        .unwrap_or_else(|| AUTOCORRECT_DEFAULT_SERVER.to_owned());
    let language = store
        .autocorrect_setting(KEY_LANGUAGE)?
        .unwrap_or_else(|| AUTOCORRECT_DEFAULT_LANGUAGE.to_owned());
    let username = store.autocorrect_setting(KEY_USERNAME)?.unwrap_or_default();
    let native_spellcheck_off = store
        .autocorrect_setting(KEY_NATIVE_OFF)?
        .is_some_and(|value| value == "true");
    let ignored = store
        .autocorrect_ignored()?
        .into_iter()
        .map(|(rule, text)| AutocorrectIgnored {
            rule,
            text: ComposerText(text),
        })
        .collect();
    let disabled_rules = store.autocorrect_disabled_rules()?;
    Ok(AutocorrectSettings {
        server_url: ServerUrl(server_url),
        language,
        username: Username(username),
        native_spellcheck_off,
        has_api_key,
        ignored,
        disabled_rules,
    })
}

/// The settings of the account, the key read from the keyring for `has_api_key` only: the key
/// itself never leaves the keyring.
fn settings_now(
    store: &ExtrasStore,
    secrets: &dyn SecretStore,
    user_id: &str,
) -> Result<AutocorrectSettings, ExtrasError> {
    read_settings(store, read_key(secrets, user_id).is_some())
}

/// Runs `f` on a blocking thread with the store and the keyring of the logged-in account. Fails
/// with `NoAccount` when nobody is logged in, and with `AccountChanged` when the account changed
/// during the work: the answer must not go to another account.
async fn for_account<T, F>(state: &Arc<StoreState>, ctx: &CoreCtx, f: F) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore, &dyn SecretStore, &str) -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let secrets = Arc::clone(ctx.secrets());
    let user_id = owner.clone();
    let value = features::blocking(move || f(&store, secrets.as_ref(), &user_id)).await?;
    still_owner(ctx, &owner)?;
    Ok(value)
}

/// Fails with `AccountChanged` when the logged-in account is no longer `owner`.
fn still_owner(ctx: &CoreCtx, owner: &str) -> Result<(), ExtrasError> {
    if features::logged_in_user(ctx).as_deref() == Some(owner) {
        Ok(())
    } else {
        Err(ExtrasError::AccountChanged)
    }
}

/// Emits the settings after a change or a read, or the error the UI can show.
fn answer(request: RequestId, result: Result<AutocorrectSettings, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(settings) => ctx.emit(Event::Extras(ExtrasEvt::AutocorrectSettings {
            request,
            settings,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::api::ErrorKind;
    use crate::api::ExtrasCmd;
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    /// The answer of a server that found `helo` (misspelled) in `helo world`.
    fn one_match() -> Value {
        json!({
            "matches": [{
                "message": "Possible spelling mistake found.",
                "offset": 0,
                "length": 4,
                "rule": {
                    "id": "MORFOLOGIK_RULE_EN_US",
                    "issueType": "misspelling",
                    "category": {"id": "TYPOS", "name": "Possible Typo"}
                },
                "replacements": [{"value": "hello"}, {"value": "help"}]
            }]
        })
    }

    /// Settings with no ignored matches and no disabled rules.
    fn settings(language: &str) -> AutocorrectSettings {
        AutocorrectSettings {
            server_url: ServerUrl(AUTOCORRECT_DEFAULT_SERVER.to_owned()),
            language: language.to_owned(),
            username: Username(String::new()),
            native_spellcheck_off: false,
            has_api_key: false,
            ignored: Vec::new(),
            disabled_rules: Vec::new(),
        }
    }

    /// A raw match of the given offset, length and rule, for the filters.
    fn raw(offset: usize, length: usize, rule: &str) -> Raw {
        Raw {
            offset,
            length,
            rule: rule.to_owned(),
            kind: AutocorrectKind::Grammar,
            message: String::new(),
            replacements: Vec::new(),
        }
    }

    /// One check of `text` at `base`: the form, the send, the answer.
    async fn check_at(
        base: &str,
        text: &str,
        key: Option<&str>,
        settings: &AutocorrectSettings,
    ) -> Result<Vec<AutocorrectMatch>, ExtrasError> {
        let body = check_body(text, &settings.language, &settings.username.0, key);
        let answer = send_check(base, body, None).await?;
        matches_of(text, &answer, settings)
    }

    #[test]
    fn normalize_server_strips_the_slash_and_the_v2_path() {
        assert_eq!(
            normalize_server("http://127.0.0.1:8091").unwrap(),
            "http://127.0.0.1:8091"
        );
        assert_eq!(
            normalize_server("http://127.0.0.1:8091/").unwrap(),
            "http://127.0.0.1:8091"
        );
        assert_eq!(
            normalize_server("  https://lt.example.org/v2/  ").unwrap(),
            "https://lt.example.org"
        );
        assert_eq!(
            normalize_server("https://lt.example.org/api/v2").unwrap(),
            "https://lt.example.org/api"
        );
    }

    #[test]
    fn normalize_server_takes_tabs_and_newlines_around_the_url_away() {
        assert_eq!(
            normalize_server("\thttp://127.0.0.1:8091/\n").unwrap(),
            "http://127.0.0.1:8091"
        );
    }

    #[test]
    fn normalize_server_refuses_an_empty_url() {
        assert!(matches!(
            normalize_server("  /  "),
            Err(ExtrasError::InvalidAutocorrect(_))
        ));
    }

    #[test]
    fn normalize_server_allows_http_only_on_this_machine() {
        assert!(normalize_server("http://localhost:8091").is_ok());
        assert!(normalize_server("http://[::1]:8091").is_ok());
        assert!(normalize_server("http://[::ffff:127.0.0.1]:8091").is_ok());
        assert!(matches!(
            normalize_server("http://lt.example.org"),
            Err(ExtrasError::InvalidAutocorrect(_))
        ));
        assert!(matches!(
            normalize_server("ftp://127.0.0.1"),
            Err(ExtrasError::InvalidAutocorrect(_))
        ));
    }

    #[test]
    fn http_is_refused_for_names_and_addresses_that_only_look_local() {
        for spoof in [
            "http://127.0.0.1.evil.com:8091",
            "http://localhost.evil.com:8091",
            "http://0.0.0.0:8091",
            "http://[::ffff:10.0.0.1]:8091",
        ] {
            assert!(
                matches!(
                    normalize_server(spoof),
                    Err(ExtrasError::InvalidAutocorrect(_))
                ),
                "{spoof} must not be taken for this machine"
            );
        }
    }

    #[test]
    fn normalize_server_refuses_credentials_and_queries() {
        assert!(normalize_server("https://user:pw@lt.example.org").is_err());
        assert!(normalize_server("https://lt.example.org/?key=1").is_err());
    }

    #[test]
    fn normalize_language_defaults_to_auto_and_checks_the_code() {
        assert_eq!(normalize_language("").unwrap(), "auto");
        assert_eq!(normalize_language(" en-US ").unwrap(), "en-US");
        assert!(normalize_language("fr; drop").is_err());
    }

    #[test]
    fn misspellings_and_typos_are_spelling_the_rest_is_grammar() {
        assert_eq!(classify("misspelling", ""), AutocorrectKind::Spelling);
        assert_eq!(classify("", "TYPOS"), AutocorrectKind::Spelling);
        assert_eq!(classify("grammar", "GRAMMAR"), AutocorrectKind::Grammar);
        assert_eq!(classify("", ""), AutocorrectKind::Grammar);
    }

    #[test]
    fn a_text_is_checked_between_three_and_twenty_thousand_characters() {
        assert!(should_check("hello there"));
        assert!(!should_check("hi"));
        assert!(!should_check("   "));
        assert!(!should_check("/shrug hello"));
        assert!(!should_check(&"a".repeat(AUTOCORRECT_MAX_CHARS + 1)));
        assert!(should_check(&"a".repeat(AUTOCORRECT_MAX_CHARS)));
    }

    #[test]
    fn utf16_offsets_map_to_byte_offsets_and_refuse_a_split_character() {
        // "a" is one unit and one byte; the emoji is two units and four bytes.
        let text = "a\u{1F600}b";
        assert_eq!(utf16_to_byte(text, 0), Some(0));
        assert_eq!(utf16_to_byte(text, 1), Some(1));
        assert_eq!(utf16_to_byte(text, 2), None, "inside the emoji");
        assert_eq!(utf16_to_byte(text, 3), Some(5));
        assert_eq!(utf16_to_byte(text, 4), Some(6));
        assert_eq!(utf16_to_byte(text, 5), None, "past the end");
    }

    #[test]
    fn select_keeps_the_match_with_byte_offsets_after_an_emoji() {
        let text = "\u{1F600} tes";
        // "tes" starts at unit 3 (emoji 2 units, space 1 unit).
        let found = vec![raw(3, 3, "FR_SPELL")];
        let kept = select(text, found, &settings("fr"));
        assert_eq!(kept.len(), 1);
        assert_eq!(&text[kept[0].start..kept[0].end], "tes");
    }

    #[test]
    fn select_drops_empty_disabled_ignored_and_out_of_range_matches() {
        let text = "Ceci est un tes. Il pleut teh pill.";
        let found = vec![
            raw(12, 3, "FR_SPELL"),
            raw(0, 4, "UPPERCASE"),
            raw(26, 3, "FR_SPELL"),
            raw(5, 0, "EMPTY"),
            raw(500, 2, "OUT"),
        ];
        let kept = select(text, found, &settings("fr"));
        let rules: Vec<&str> = kept.iter().map(|m| m.rule.as_str()).collect();
        assert_eq!(rules, ["UPPERCASE", "FR_SPELL", "FR_SPELL"]);

        let mut disabled = settings("fr");
        disabled.disabled_rules = vec!["UPPERCASE".to_owned()];
        let kept = select(
            text,
            vec![raw(12, 3, "FR_SPELL"), raw(0, 4, "UPPERCASE")],
            &disabled,
        );
        assert_eq!(kept.len(), 1);

        let mut ignored = settings("fr");
        ignored.ignored = vec![AutocorrectIgnored {
            rule: "FR_SPELL".to_owned(),
            text: ComposerText("tes".to_owned()),
        }];
        let kept = select(
            text,
            vec![raw(12, 3, "FR_SPELL"), raw(26, 3, "FR_SPELL")],
            &ignored,
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(
            kept[0].start, 26,
            "the ignored word for the same rule is dropped"
        );
    }

    #[test]
    fn select_drops_a_match_that_overlaps_an_earlier_one_and_keeps_the_first() {
        let text = "abcdefgh";
        // "abcde" (0..5) and "defg" (3..7) overlap: the one that starts first is kept.
        let found = vec![raw(3, 4, "LATER"), raw(0, 5, "FIRST"), raw(6, 2, "AFTER")];

        let kept = select(text, found, &settings("en"));

        let rules: Vec<&str> = kept.iter().map(|m| m.rule.as_str()).collect();
        assert_eq!(rules, ["FIRST", "AFTER"]);
    }

    #[test]
    fn parse_matches_reads_the_server_fields_and_skips_malformed_ones() {
        let mut answer = one_match();
        answer["matches"]
            .as_array_mut()
            .unwrap()
            .push(json!({"message": "no offset"}));
        let bytes = serde_json::to_vec(&answer).unwrap();

        let found = parse_matches(&bytes).unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0);
        assert_eq!(found[0].length, 4);
        assert_eq!(found[0].rule, "MORFOLOGIK_RULE_EN_US");
        assert_eq!(found[0].kind, AutocorrectKind::Spelling);
        assert_eq!(found[0].replacements, ["hello", "help"]);
    }

    #[test]
    fn parse_matches_refuses_an_answer_without_a_list() {
        assert!(matches!(
            parse_matches(b"{\"software\": {}}"),
            Err(ExtrasError::CheckerAnswer(_))
        ));
        assert!(matches!(
            parse_matches(b"<html>"),
            Err(ExtrasError::CheckerAnswer(_))
        ));
    }

    #[test]
    fn check_body_sends_the_user_name_and_the_key_only_when_set() {
        let bare = check_body("helo world", "auto", "", None);
        assert!(bare.contains("text=helo+world"), "{bare}");
        assert!(bare.contains("language=auto"), "{bare}");
        assert!(!bare.contains("username"), "{bare}");
        assert!(!bare.contains("apiKey"), "{bare}");

        let full = check_body("helo", "fr", "alice", Some("secret-key"));
        assert!(full.contains("username=alice"), "{full}");
        assert!(full.contains("apiKey=secret-key"), "{full}");

        // A self-hosted server (no user name) gets the key as `token`.
        let hosted = check_body("helo", "fr", "", Some("secret-key"));
        assert!(hosted.contains("token=secret-key"), "{hosted}");
        assert!(!hosted.contains("apiKey"), "{hosted}");
    }

    #[test]
    fn the_key_name_is_per_account() {
        assert_eq!(
            key_name("@alice:example.org"),
            "@alice:example.org/languagetool-api-key"
        );
    }

    #[tokio::test]
    async fn check_posts_the_text_and_reads_the_matches() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .and(body_string_contains("text=helo+world"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_match()))
            .mount(&server)
            .await;

        let matches = check_at(&server.uri(), "helo world", None, &settings("auto"))
            .await
            .unwrap();

        assert_eq!(matches.len(), 1);
        assert_eq!((matches[0].start, matches[0].end), (0, 4));
        assert_eq!(matches[0].kind, AutocorrectKind::Spelling);
        assert_eq!(matches[0].replacements, ["hello", "help"]);
    }

    #[tokio::test]
    async fn check_sends_the_key_when_one_is_set() {
        let server = MockServer::start().await;
        // Only a request with the key is answered: without it the server would answer 404.
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .and(body_string_contains("token=secret-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_match()))
            .mount(&server)
            .await;

        let matches = check_at(
            &server.uri(),
            "helo world",
            Some("secret-key"),
            &settings("auto"),
        )
        .await
        .unwrap();

        assert_eq!(matches.len(), 1);
    }

    #[tokio::test]
    async fn check_refuses_an_error_status() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let err = check_at(&server.uri(), "helo world", None, &settings("auto"))
            .await
            .unwrap_err();

        assert!(matches!(err, ExtrasError::Http(500)), "{err:?}");
    }

    #[tokio::test]
    async fn check_does_not_follow_a_redirect_to_another_host() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "http://example.invalid/"),
            )
            .mount(&server)
            .await;

        let err = send_check(&server.uri(), "text=helo".to_owned(), None)
            .await
            .unwrap_err();

        assert!(matches!(err, ExtrasError::Http(302)), "{err:?}");
    }

    #[tokio::test]
    async fn check_refuses_an_answer_over_the_cap() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .respond_with(
                ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_ANSWER_BYTES + 1]),
            )
            .mount(&server)
            .await;

        let err = send_check(&server.uri(), "text=helo".to_owned(), None)
            .await
            .unwrap_err();

        assert!(matches!(err, ExtrasError::TooLarge), "{err:?}");
    }

    #[tokio::test]
    async fn check_on_this_machine_never_uses_the_proxy() {
        // A device proxy is set, but the server is on loopback: the form goes to the server, and
        // the proxy (which expects no request, checked when it is dropped) gets none.
        let proxy = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&proxy)
            .await;
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"matches":[]}"#))
            .expect(1)
            .mount(&server)
            .await;

        let answer = send_check(&server.uri(), "text=helo".to_owned(), Some(&proxy.uri())).await;

        assert!(answer.is_ok(), "{answer:?}");
    }

    #[tokio::test]
    async fn a_non_json_answer_is_refused_and_its_body_is_not_in_the_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("<html>secret-body-text</html>"),
            )
            .mount(&server)
            .await;

        let err = check_at(&server.uri(), "helo world", None, &settings("auto"))
            .await
            .unwrap_err();

        assert!(matches!(err, ExtrasError::CheckerAnswer(_)), "{err:?}");
        let shown = format!("{err} {err:?}");
        assert!(!shown.contains("secret-body-text"), "{shown}");
    }

    /// A context in `dir` with the in-memory fakes of `test_util`.
    fn new_ctx(dir: &Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(test_util::test_config(dir), events), rx)
    }

    /// The answer to `request`: a settings or matches answer, or an error carrying the request.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::AutocorrectSettings { request: r, .. }) => *r == request,
            Event::Extras(ExtrasEvt::AutocorrectMatches { request: r, .. }) => *r == request,
            Event::Error {
                request: Some(r), ..
            } => *r == request,
            _ => false,
        })
        .await
    }

    /// Handles `cmd` and returns its answer.
    async fn send(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: ExtrasCmd,
        request: RequestId,
    ) -> Option<Event> {
        handler.handle(cmd, ctx).await;
        next_answer(rx, request).await
    }

    /// Turns the Autocorrect feature on for the logged-in account.
    async fn enable_autocorrect(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
    ) {
        let set = RequestId::next();
        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: set,
                    feature: FeatureId::Autocorrect,
                    enabled: true,
                },
                ctx,
            )
            .await;
        let answer = await_event(rx, Duration::from_secs(5), move |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::Features {
                    request: Some(r), ..
                }) if *r == set
            )
        })
        .await;
        assert!(answer.is_some(), "the feature was not set");
    }

    /// The settings command that points the account at `url`, answered to `request`.
    fn point_at(request: RequestId, url: &str) -> ExtrasCmd {
        ExtrasCmd::SetAutocorrectSettings {
            request,
            server_url: ServerUrl(url.to_owned()),
            language: "en-US".to_owned(),
            username: Username(String::new()),
            native_spellcheck_off: false,
        }
    }

    #[tokio::test]
    async fn check_text_is_refused_while_the_feature_is_off_and_sends_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let server_mock = MockServer::start().await;
        let server = MatrixMockServer::new().await;
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            point_at(set, &server_mock.uri()),
            set,
        )
        .await;
        assert!(matches!(
            answer,
            Some(Event::Extras(ExtrasEvt::AutocorrectSettings { .. }))
        ));

        let check = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::CheckText {
                request: check,
                text: ComposerText("helo world".to_owned()),
            },
            check,
        )
        .await;

        assert!(
            matches!(answer, Some(Event::Error { kind, .. }) if kind == ExtrasError::FeatureOff.kind())
        );
        assert!(
            server_mock
                .received_requests()
                .await
                .unwrap_or_default()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn check_text_answers_with_the_server_matches_and_drops_the_ignored_ones() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let server_mock = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_match()))
            .mount(&server_mock)
            .await;
        let server = MatrixMockServer::new().await;
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        enable_autocorrect(&handler, &ctx, &mut rx).await;
        let set = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            point_at(set, &server_mock.uri()),
            set,
        )
        .await;

        let check = RequestId::next();
        let first = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::CheckText {
                request: check,
                text: ComposerText("helo world".to_owned()),
            },
            check,
        )
        .await;
        let Some(Event::Extras(ExtrasEvt::AutocorrectMatches { matches, .. })) = first else {
            panic!("no matches answer: {first:?}");
        };
        assert_eq!(matches.len(), 1);

        let ignore = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::IgnoreAutocorrectMatch {
                request: ignore,
                rule: "MORFOLOGIK_RULE_EN_US".to_owned(),
                text: ComposerText("helo".to_owned()),
            },
            ignore,
        )
        .await;

        let again = RequestId::next();
        let second = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::CheckText {
                request: again,
                text: ComposerText("helo world".to_owned()),
            },
            again,
        )
        .await;
        let Some(Event::Extras(ExtrasEvt::AutocorrectMatches { matches, .. })) = second else {
            panic!("no matches answer: {second:?}");
        };
        assert!(matches.is_empty(), "the ignored match came back");
    }

    #[tokio::test]
    async fn an_account_switch_during_a_check_answers_account_changed_with_no_match() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let server_mock = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/check"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(one_match())
                    .set_delay(Duration::from_millis(300)),
            )
            .mount(&server_mock)
            .await;
        let server = MatrixMockServer::new().await;
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        enable_autocorrect(&handler, &ctx, &mut rx).await;
        let set = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            point_at(set, &server_mock.uri()),
            set,
        )
        .await;
        let other = server
            .client_builder()
            .logged_in_with_token(
                "token".to_owned(),
                matrix_sdk::ruma::OwnedUserId::try_from("@bob:localhost").unwrap(),
                matrix_sdk::ruma::OwnedDeviceId::from("BOBDEVICE"),
            )
            .build()
            .await;

        let check = RequestId::next();
        let command = ExtrasCmd::CheckText {
            request: check,
            text: ComposerText("helo world".to_owned()),
        };
        let switch = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            ctx.set_client(Some(other));
        };
        tokio::join!(handler.handle(command, &ctx), switch);

        match next_answer(&mut rx, check).await {
            Some(Event::Error { kind, .. }) => {
                assert_eq!(kind, ErrorKind::Other("account changed".to_owned()));
            }
            other => panic!("no account-changed error: {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_key_is_stored_in_the_keyring_and_only_its_presence_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let server = MatrixMockServer::new().await;
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();

        let read = RequestId::next();
        let defaults = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetAutocorrectSettings { request: read },
            read,
        )
        .await;
        let Some(Event::Extras(ExtrasEvt::AutocorrectSettings { settings, .. })) = defaults else {
            panic!("no settings answer: {defaults:?}");
        };
        assert_eq!(settings.server_url.0, AUTOCORRECT_DEFAULT_SERVER);
        assert_eq!(settings.language, "auto");
        assert!(!settings.has_api_key);

        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetAutocorrectApiKey {
                request: set,
                key: Some(Secret("lt-secret-key".to_owned())),
            },
            set,
        )
        .await;

        let Some(Event::Extras(ExtrasEvt::AutocorrectSettings { settings, .. })) = answer else {
            panic!("no settings answer: {answer:?}");
        };
        assert!(settings.has_api_key);
        let line = format!("{settings:?}");
        assert!(!line.contains("lt-secret-key"), "{line}");
        let owner = features::logged_in_user(&ctx).unwrap();
        let secrets = ctx.secrets();
        assert_eq!(
            secrets.get(&key_name(&owner)).unwrap().as_deref(),
            Some("lt-secret-key")
        );
    }

    #[tokio::test]
    async fn settings_with_an_unsafe_server_are_refused_and_nothing_is_stored() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let server = MatrixMockServer::new().await;
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();

        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            point_at(set, "http://lt.example.org"),
            set,
        )
        .await;

        assert!(matches!(answer, Some(Event::Error { .. })), "{answer:?}");
        let read = RequestId::next();
        let defaults = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetAutocorrectSettings { request: read },
            read,
        )
        .await;
        let Some(Event::Extras(ExtrasEvt::AutocorrectSettings { settings, .. })) = defaults else {
            panic!("no settings answer: {defaults:?}");
        };
        assert_eq!(settings.server_url.0, AUTOCORRECT_DEFAULT_SERVER);
    }
}
